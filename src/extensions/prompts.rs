use super::{bridge, mtm, record, update_record};
use crate::util::{host_of, ns};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::Message;
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSApplication, NSImage, NSModalResponse, NSModalResponseAbort, NSWindow};
use objc2_foundation::{NSDate, NSSet, NSSize, NSString, NSURL};
use objc2_web_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;
use std::rc::Rc;

type Reply<T> = RcBlock<dyn Fn(NonNull<NSSet<T>>, *mut NSDate)>;

const ALL_HOSTS: [&str; 4] = ["<all_urls>", "*://*/*", "http://*/*", "https://*/*"];

pub fn describe_permission(p: &str) -> Option<&'static str> {
    Some(match p {
        "tabs" | "webNavigation" => "Read your browsing activity",
        "history" => "Read and change your browsing history",
        "bookmarks" => "Read and change your bookmarks",
        "cookies" => "Read and change cookies on sites it can access",
        "declarativeNetRequest" | "declarativeNetRequestWithHostAccess" => "Block and modify content on pages",
        "webRequest" | "webRequestBlocking" => "Observe and modify network requests",
        "scripting" => "Run scripts on sites it can access",
        "contextMenus" | "menus" => "Add items to context menus",
        "nativeMessaging" => "Talk to other apps on your Mac",
        "clipboardWrite" => "Change what you copy and paste",
        "clipboardRead" => "Read what you copy and paste",
        "notifications" => "Show notifications",
        "downloads" => "Manage your downloads",
        "management" => "Manage your other extensions",
        "privacy" => "Change privacy-related settings",
        "geolocation" => "Detect your location",
        _ => return None,
    })
}

pub fn describe_hosts(patterns: &[String]) -> Option<String> {
    if patterns.is_empty() {
        return None;
    }
    if patterns.iter().any(|p| ALL_HOSTS.contains(&p.as_str()) || p.contains("://*/")) {
        return Some("Read and change all your data on all websites".into());
    }
    let mut hosts: Vec<String> = patterns
        .iter()
        .map(|p| host_of(p).trim_start_matches("*.").to_string())
        .filter(|h| !h.is_empty() && h != "*")
        .collect();
    hosts.sort();
    hosts.dedup();
    match hosts.len() {
        0 => None,
        1 => Some(format!("Read and change your data on {}", hosts[0])),
        2 => Some(format!("Read and change your data on {} and {}", hosts[0], hosts[1])),
        n => Some(format!("Read and change your data on {}, {} and {} other sites", hosts[0], hosts[1], n - 2)),
    }
}

pub fn summary(perms: &[String], patterns: &[String]) -> String {
    let mut lines: Vec<String> = describe_hosts(patterns).into_iter().collect();
    for p in perms {
        if let Some(d) = describe_permission(p) {
            if !lines.iter().any(|l| l == d) {
                lines.push(d.to_string());
            }
        }
    }
    if lines.is_empty() {
        return "It doesn’t need any special permissions.".into();
    }
    format!("It will be able to:\n\n{}", lines.iter().map(|l| format!("•  {l}")).collect::<Vec<_>>().join("\n"))
}

thread_local! {
    static PENDING: RefCell<HashMap<String, Vec<Rc<dyn Fn(Option<bool>)>>>> = RefCell::new(HashMap::new());
}

pub fn ask(title: &str, body: &str, yes: &str, no: &str, icon: Option<Retained<NSImage>>, done: impl Fn(Option<bool>) + 'static) {
    let key = format!("{title}\n{body}");
    let first = PENDING.with(|p| {
        let mut p = p.borrow_mut();
        let list = p.entry(key.clone()).or_default();
        list.push(Rc::new(done));
        list.len() == 1
    });
    if !first {
        return;
    }
    let done = move |answer: Option<bool>| {
        for f in PENDING.with(|p| p.borrow_mut().remove(&key)).unwrap_or_default() {
            f(answer);
        }
    };
    let alert = NSAlert::new(mtm());
    alert.setMessageText(&ns(title));
    alert.setInformativeText(&ns(body));
    alert.addButtonWithTitle(&ns(yes));
    alert.addButtonWithTitle(&ns(no));
    if let Some(icon) = icon {
        unsafe { alert.setIcon(Some(&icon)) };
    }
    present(alert, Rc::new(done));
}

fn host() -> Option<Retained<NSWindow>> {
    let app = NSApplication::sharedApplication(mtm());
    bridge::ns_window_of(None)
        .or_else(|| app.mainWindow())
        .or_else(|| app.windows().iter().find(|w| w.isVisible() && w.parentWindow().is_none() && !w.isSheet()))
}

fn present(alert: Retained<NSAlert>, done: Rc<dyn Fn(Option<bool>)>) {
    match host() {
        Some(window) => {
            let block = RcBlock::new(move |r: NSModalResponse| done((r != NSModalResponseAbort).then_some(r == NSAlertFirstButtonReturn)));
            alert.beginSheetModalForWindow_completionHandler(&window, Some(&block));
            crate::quit::track(alert.window());
        }
        None => crate::hud::after(0.5, move || present(alert, done)),
    }
}

pub fn extension_icon(ext: &WKWebExtension) -> Option<Retained<NSImage>> {
    unsafe { ext.iconForSize(NSSize::new(64.0, 64.0)) }
}

fn ctx_id(ctx: &WKWebExtensionContext) -> String {
    unsafe { ctx.uniqueIdentifier() }.to_string()
}

fn ctx_name(ctx: &WKWebExtensionContext) -> String {
    unsafe { ctx.webExtension().displayName() }.map(|s| s.to_string()).unwrap_or_else(|| "This extension".into())
}

fn ctx_icon(ctx: &WKWebExtensionContext) -> Option<Retained<NSImage>> {
    extension_icon(&*unsafe { ctx.webExtension() })
}

fn reply<T: objc2::Message>(handler: &Reply<T>, items: &[Retained<T>]) {
    let refs: Vec<&T> = items.iter().map(|i| &**i).collect();
    let set = NSSet::from_slice(&refs);
    handler.call((NonNull::from(&*set), std::ptr::null_mut()));
}

pub fn permissions(ctx: &WKWebExtensionContext, perms: &NSSet<NSString>, handler: Reply<NSString>) {
    let id = ctx_id(ctx);
    let rec = record(&id).unwrap_or_default();
    let all: Vec<String> = perms.iter().map(|p| p.to_string()).collect();
    let known: Vec<String> = all.iter().filter(|p| rec.granted.contains(p)).cloned().collect();
    let unknown: Vec<String> = all.iter().filter(|p| !rec.granted.contains(p) && !rec.denied.contains(p)).cloned().collect();
    if unknown.is_empty() {
        reply(&handler, &known.iter().map(|p| ns(p)).collect::<Vec<_>>());
        return;
    }
    let title = format!("“{}” wants additional permissions", ctx_name(ctx));
    let body = summary(&unknown, &[]);
    ask(&title, &body, "Allow", "Don’t Allow", ctx_icon(ctx), move |answer| {
        let mut allowed = known.clone();
        let Some(ok) = answer else {
            reply(&handler, &allowed.iter().map(|p| ns(p)).collect::<Vec<_>>());
            return;
        };
        let unknown = unknown.clone();
        update_record(&id, |r| {
            if ok {
                remember(&mut r.granted, &unknown);
            } else {
                remember(&mut r.denied, &unknown);
            }
        });
        if ok {
            allowed.extend(unknown);
        }
        reply(&handler, &allowed.iter().map(|p| ns(p)).collect::<Vec<_>>());
    });
}

fn host_pattern(url: &NSURL) -> Option<String> {
    let host = url.host()?.to_string();
    (!host.is_empty()).then(|| format!("*://{host}/*"))
}

fn asked_for(ext: &WKWebExtension, url: &NSURL) -> bool {
    let requested = unsafe { ext.allRequestedMatchPatterns() };
    let optional = unsafe { ext.optionalPermissionMatchPatterns() };
    requested.iter().chain(optional.iter()).any(|p| unsafe { p.matchesURL(Some(url)) })
}

pub fn urls(ctx: &WKWebExtensionContext, urls: &NSSet<NSURL>, handler: Reply<NSURL>) {
    let id = ctx_id(ctx);
    let rec = record(&id).unwrap_or_default();
    let ext = unsafe { ctx.webExtension() };
    let all: Vec<(Retained<NSURL>, String)> = urls.iter().filter_map(|u| host_pattern(&u).map(|p| (u, p))).collect();
    let known: Vec<Retained<NSURL>> = all.iter().filter(|(_, p)| rec.granted_patterns.contains(p)).map(|(u, _)| u.clone()).collect();
    let unknown: Vec<(Retained<NSURL>, String)> = all
        .into_iter()
        .filter(|(u, p)| !rec.granted_patterns.contains(p) && !rec.denied_patterns.contains(p) && asked_for(&ext, u))
        .collect();
    if unknown.is_empty() {
        reply(&handler, &known);
        return;
    }
    let mut pats: Vec<String> = unknown.iter().map(|(_, p)| p.clone()).collect();
    pats.sort();
    pats.dedup();
    let title = format!("Allow “{}” to access this site?", ctx_name(ctx));
    let body = summary(&[], &pats);
    let ctx = ctx.retain();
    ask(&title, &body, "Allow", "Don’t Allow", ctx_icon(&ctx), move |answer| {
        let Some(ok) = answer else {
            reply(&handler, &known);
            return;
        };
        update_record(&id, |r| {
            if ok {
                remember(&mut r.granted_patterns, &pats);
            } else {
                remember(&mut r.denied_patterns, &pats);
            }
        });
        let mut allowed = known.clone();
        if ok {
            allowed.extend(unknown.iter().map(|(u, _)| u.clone()));
        } else {
            for p in &pats {
                if let Some(m) = unsafe { WKWebExtensionMatchPattern::matchPatternWithString(&ns(p), mtm()) } {
                    unsafe { ctx.setPermissionStatus_forMatchPattern(WKWebExtensionContextPermissionStatus::DeniedExplicitly, &m) };
                }
            }
        }
        reply(&handler, &allowed);
    });
}

fn remember(list: &mut Vec<String>, items: &[String]) {
    for item in items {
        if !list.contains(item) {
            list.push(item.clone());
        }
    }
}

pub fn patterns(ctx: &WKWebExtensionContext, patterns: &NSSet<WKWebExtensionMatchPattern>, handler: Reply<WKWebExtensionMatchPattern>) {
    let id = ctx_id(ctx);
    let rec = record(&id).unwrap_or_default();
    let all: Vec<Retained<WKWebExtensionMatchPattern>> = patterns.iter().collect();
    let s = |p: &WKWebExtensionMatchPattern| unsafe { p.string() }.to_string();
    let known: Vec<_> = all.iter().filter(|p| rec.granted_patterns.contains(&s(p))).cloned().collect();
    let unknown: Vec<_> = all.iter().filter(|p| !rec.granted_patterns.contains(&s(p)) && !rec.denied_patterns.contains(&s(p))).cloned().collect();
    if unknown.is_empty() {
        reply(&handler, &known);
        return;
    }
    let pats: Vec<String> = unknown.iter().map(|p| s(p)).collect();
    let title = format!("“{}” wants access to more websites", ctx_name(ctx));
    let body = summary(&[], &pats);
    ask(&title, &body, "Allow", "Don’t Allow", ctx_icon(ctx), move |answer| {
        let Some(ok) = answer else {
            reply(&handler, &known);
            return;
        };
        update_record(&id, |r| {
            if ok {
                remember(&mut r.granted_patterns, &pats);
            } else {
                remember(&mut r.denied_patterns, &pats);
            }
        });
        let mut allowed = known.clone();
        if ok {
            allowed.extend(unknown.iter().cloned());
        }
        reply(&handler, &allowed);
    });
}

pub fn confirm_remove(id: &str) {
    let Some(rec) = record(id) else { return };
    let icon = super::context(id).and_then(|c| ctx_icon(&c));
    let id = id.to_string();
    ask(
        &format!("Remove “{}”?", rec.name),
        "The extension and its saved data will be removed from Atlas.",
        "Remove",
        "Cancel",
        icon,
        move |answer| {
            if answer == Some(true) {
                super::remove(&id);
            }
        },
    );
}

pub fn requested(ext: &WKWebExtension) -> (Vec<String>, Vec<String>) {
    unsafe {
        let perms = ext.requestedPermissions().iter().map(|p| p.to_string()).collect();
        let pats = ext.allRequestedMatchPatterns().iter().map(|p| p.string().to_string()).collect();
        (perms, pats)
    }
}
