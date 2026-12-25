use crate::app::{dispatch, App, Event};
use crate::util::{data_dir, ns};
use block2::{DynBlock, RcBlock};
use objc2::AnyThread;
use objc2_foundation::{NSNumber, NSString, NSUserDefaults};
use objc2_web_kit::{WKMediaCaptureType, WKPermissionDecision, WKSecurityOrigin, WKWebView};
use std::cell::RefCell;
use std::collections::BTreeMap;

thread_local! {
    static PERMS: RefCell<Option<BTreeMap<String, bool>>> = const { RefCell::new(None) };
}

fn path() -> std::path::PathBuf {
    data_dir().join("media.json")
}

fn with<R>(f: impl FnOnce(&mut BTreeMap<String, bool>) -> R) -> R {
    PERMS.with(|p| {
        let mut p = p.borrow_mut();
        let map = p.get_or_insert_with(|| std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
        f(map)
    })
}

fn store(map: &BTreeMap<String, bool>) {
    let _ = std::fs::write(path(), serde_json::to_vec_pretty(map).unwrap_or_default());
}

fn kind_index(kind: WKMediaCaptureType) -> u8 {
    match kind {
        WKMediaCaptureType::Camera => 0,
        WKMediaCaptureType::Microphone => 1,
        _ => 2,
    }
}

pub fn origin_string(scheme: &str, host: &str, port: isize) -> String {
    let default = (scheme == "https" && port == 443) || (scheme == "http" && port == 80);
    if port <= 0 || default { format!("{scheme}://{host}") } else { format!("{scheme}://{host}:{port}") }
}

fn decision(origin: &str, kind: u8) -> Option<bool> {
    with(|m| {
        if let Some(&v) = m.get(&format!("{origin}|{kind}")).or_else(|| m.get(&format!("{origin}|2"))) {
            return Some(v);
        }
        if kind == 2 {
            let cam = m.get(&format!("{origin}|0")).copied();
            let mic = m.get(&format!("{origin}|1")).copied();
            return match (cam, mic) {
                (Some(true), Some(true)) => Some(true),
                (Some(false), _) | (_, Some(false)) => Some(false),
                _ => None,
            };
        }
        None
    })
}

fn remember(origin: &str, kind: u8, allowed: bool) {
    with(|m| {
        if let Some(both) = m.remove(&format!("{origin}|2")) {
            for k in [0, 1] {
                m.entry(format!("{origin}|{k}")).or_insert(both);
            }
        }
        let kinds: &[u8] = if kind == 2 { &[0, 1] } else { &[kind] };
        for k in kinds {
            m.insert(format!("{origin}|{k}"), allowed);
        }
        store(m);
    });
}

pub fn request(webview: &WKWebView, origin: &WKSecurityOrigin, kind: WKMediaCaptureType, handler: &DynBlock<dyn Fn(WKPermissionDecision)>) {
    let site = unsafe { origin_string(&origin.protocol().to_string(), &origin.host().to_string(), origin.port()) };
    let private = unsafe { !webview.configuration().websiteDataStore().isPersistent() };
    let k = kind_index(kind);
    if !private {
        if let Some(allowed) = decision(&site, k) {
            handler.call((if allowed { WKPermissionDecision::Grant } else { WKPermissionDecision::Deny },));
            return;
        }
    }
    let Some(tab) = crate::tab::tab_for(webview) else {
        handler.call((WKPermissionDecision::Deny,));
        return;
    };
    let handler = handler.copy();
    dispatch(Event::Async(Box::new(move |app: &mut App| ask(app, tab, site, k, private, handler))));
}

fn ask(app: &mut App, tab: crate::state::Id, site: String, kind: u8, private: bool, handler: RcBlock<dyn Fn(WKPermissionDecision)>) {
    let Some(win) = app.windows.iter().find(|w| w.visible_tabs().contains(&tab)).map(|w| w.id) else {
        handler.call((WKPermissionDecision::Deny,));
        return;
    };
    let what = ["your camera", "your microphone", "your camera and microphone"][kind as usize];
    let symbol = ["video.fill", "mic.fill", "video.fill"][kind as usize];
    let host = crate::util::host_of(&site).to_string();
    let title = format!("Allow {host} to use {what}?");
    let detail = if private { "Atlas will ask again next time in private tabs." } else { "Atlas remembers this. You can change it in Settings." };
    let spec = crate::prompt::Spec { key: format!("media:{tab}:{kind}"), symbol, title: &title, detail, buttons: &["Allow", "Don\u{2019}t Allow"] };
    crate::prompt::show(app, win, tab, spec, move |app, choice| {
        let allowed = choice == Some(0);
        if !private && choice.is_some() {
            remember(&site, kind, allowed);
            crate::pages::broadcast(app, "atlas://settings", crate::pages::settings_state(app));
        }
        handler.call((if allowed { WKPermissionDecision::Grant } else { WKPermissionDecision::Deny },));
    });
}

pub fn sites() -> Vec<(String, u8, bool)> {
    with(|m| {
        m.iter()
            .filter_map(|(k, &v)| {
                let (origin, kind) = k.rsplit_once('|')?;
                Some((origin.to_string(), kind.parse().ok()?, v))
            })
            .collect()
    })
}

pub fn forget(origin: &str) {
    with(|m| {
        m.retain(|k, _| k.rsplit_once('|').is_none_or(|(o, _)| o != origin));
        store(m);
    });
}

pub fn import_from_search() {
    if path().exists() {
        return;
    }
    let Some(defaults) = NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(&ns("com.officecommun.search"))) else { return };
    let all = defaults.dictionaryRepresentation();
    let mut found = BTreeMap::new();
    for key in all.allKeys().iter() {
        let key = key.to_string();
        let Some(rest) = key.strip_prefix("capture.") else { continue };
        let Some((origin, kind)) = rest.rsplit_once('|') else { continue };
        let Ok(kind) = kind.parse::<u8>() else { continue };
        let Some(value) = all.objectForKey(&NSString::from_str(&key)) else { continue };
        let Some(n) = value.downcast_ref::<NSNumber>() else { continue };
        let (scheme, host) = origin.split_once("://").unwrap_or(("https", origin));
        let (host, port) = match host.rsplit_once(':') {
            Some((h, p)) => (h, p.parse().unwrap_or(0)),
            None => (host, 0),
        };
        found.insert(format!("{}|{kind}", origin_string(scheme, host, port)), n.boolValue());
    }
    with(|m| {
        *m = found;
        store(m);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins() {
        assert_eq!(origin_string("https", "teams.microsoft.com", 443), "https://teams.microsoft.com");
        assert_eq!(origin_string("https", "a.com", 0), "https://a.com");
        assert_eq!(origin_string("http", "localhost", 8080), "http://localhost:8080");
    }
}
