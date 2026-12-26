use crate::app::{dispatch, App, Event};
use crate::state::Id;
use crate::util::{data_dir, ns};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly, Message};
use objc2_foundation::{NSArray, NSBundle, NSError};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use objc2_web_kit::{WKContentWorld, WKUserScript, WKUserScriptInjectionTime, WKWebView};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};

const SCRIPT: &str = include_str!("ui/notify.js");

#[derive(Clone, Copy, PartialEq)]
enum Perm {
    Granted,
    Denied,
}

thread_local! {
    static PERMS: RefCell<Option<BTreeMap<String, bool>>> = const { RefCell::new(None) };
    static SENT: RefCell<VecDeque<(String, (Id, u64))>> = const { RefCell::new(VecDeque::new()) };
    static DELEGATE: RefCell<Option<Retained<NotifyDelegate>>> = const { RefCell::new(None) };
    static AUTHORIZED: Cell<bool> = const { Cell::new(false) };
    static STATE_SCRIPT: RefCell<Option<Retained<WKUserScript>>> = const { RefCell::new(None) };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasNotifyDelegate"]
    struct NotifyDelegate;

    unsafe impl NSObjectProtocol for NotifyDelegate {}

    unsafe impl UNUserNotificationCenterDelegate for NotifyDelegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(&self, _center: &UNUserNotificationCenter, _n: &UNNotification, handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
            handler.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(&self, _center: &UNUserNotificationCenter, response: &UNNotificationResponse, handler: &block2::DynBlock<dyn Fn()>) {
            let ident = response.notification().request().identifier().to_string();
            dispatch(Event::Async(Box::new(move |app| clicked(app, &ident))));
            handler.call(());
        }
    }
);

fn path() -> std::path::PathBuf {
    data_dir().join("notifications.json")
}

fn with_perms<R>(f: impl FnOnce(&mut BTreeMap<String, bool>) -> R) -> R {
    PERMS.with(|p| {
        let mut p = p.borrow_mut();
        let map = p.get_or_insert_with(|| std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
        f(map)
    })
}

fn perm(origin: &str) -> Option<Perm> {
    with_perms(|m| m.get(origin).map(|&g| if g { Perm::Granted } else { Perm::Denied }))
}

fn state_js() -> String {
    with_perms(|m| {
        let map: BTreeMap<&String, &str> = m.iter().map(|(k, &v)| (k, if v { "granted" } else { "denied" })).collect();
        format!("window.__atlasNotifyPerm && window.__atlasNotifyPerm({});", json!(map))
    })
}

fn set_perm(origin: &str, granted: Option<bool>, mtm: MainThreadMarker) {
    with_perms(|m| {
        match granted {
            Some(g) => m.insert(origin.to_string(), g),
            None => m.remove(origin),
        };
        let _ = std::fs::write(path(), serde_json::to_vec_pretty(m).unwrap_or_default());
    });
    add_script(&state_js(), mtm);
}

fn add_script(source: &str, mtm: MainThreadMarker) {
    let script = unsafe {
        WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
            WKUserScript::alloc(mtm),
            &ns(source),
            WKUserScriptInjectionTime::AtDocumentStart,
            true,
            &WKContentWorld::pageWorld(mtm),
        )
    };
    crate::tab::replace_user_script(&STATE_SCRIPT, script);
}

pub fn install(content: &objc2_web_kit::WKUserContentController, mtm: MainThreadMarker) {
    let source = format!("{SCRIPT}\n{}", state_js());
    let script = unsafe {
        WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
            WKUserScript::alloc(mtm),
            &ns(&source),
            WKUserScriptInjectionTime::AtDocumentStart,
            true,
            &WKContentWorld::pageWorld(mtm),
        )
    };
    unsafe { content.addUserScript(&script) };
}

fn center() -> Option<Retained<UNUserNotificationCenter>> {
    NSBundle::mainBundle().bundleIdentifier()?;
    Some(UNUserNotificationCenter::currentNotificationCenter())
}

pub fn init(mtm: MainThreadMarker) {
    let Some(center) = center() else { return };
    let delegate: Retained<NotifyDelegate> = unsafe { msg_send![NotifyDelegate::alloc(mtm), init] };
    center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    DELEGATE.with(|d| *d.borrow_mut() = Some(delegate));
}

fn authorize() {
    let Some(center) = center() else { return };
    if AUTHORIZED.with(|a| a.replace(true)) {
        return;
    }
    let block = RcBlock::new(|_ok: Bool, _err: *mut NSError| {});
    center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound | UNAuthorizationOptions::Badge, &block);
}

fn origin_of(webview: &WKWebView) -> Option<String> {
    let url = unsafe { webview.URL() }?;
    let scheme = url.scheme()?.to_string();
    let host = url.host()?.to_string();
    if scheme != "https" && !(scheme == "http" && (host == "localhost" || host == "127.0.0.1")) {
        return None;
    }
    Some(match url.port() {
        Some(p) => format!("{scheme}://{host}:{}", p.integerValue()),
        None => format!("{scheme}://{host}"),
    })
}

fn reply(webview: &WKWebView, id: u64, kind: &str, value: &str) {
    let js = format!("window.__atlasNotifyEvent && window.__atlasNotifyEvent({id}, {}, {})", json!(kind), json!(value));
    let mtm = MainThreadMarker::new().unwrap();
    unsafe { webview.evaluateJavaScript_inFrame_inContentWorld_completionHandler(&ns(&js), None, &WKContentWorld::pageWorld(mtm), None) };
}

pub fn on_message(webview: &WKWebView, tab: Id, text: &str) {
    let Ok(msg) = serde_json::from_str::<Value>(text) else { return };
    let id = msg["id"].as_u64().unwrap_or(0);
    let Some(origin) = origin_of(webview) else {
        reply(webview, id, "permission", "denied");
        return;
    };
    let private = unsafe { !webview.configuration().websiteDataStore().isPersistent() };
    match msg["op"].as_str().unwrap_or("") {
        "request" => {
            if private {
                reply(webview, id, "permission", "denied");
                return;
            }
            match perm(&origin) {
                Some(Perm::Granted) => {
                    authorize();
                    reply(webview, id, "permission", "granted");
                }
                Some(Perm::Denied) => reply(webview, id, "permission", "denied"),
                None => ask(webview, tab, origin, id),
            }
        }
        "show" if !private && perm(&origin) == Some(Perm::Granted) => {
            let title = msg["title"].as_str().unwrap_or("").chars().take(200).collect::<String>();
            let body = msg["body"].as_str().unwrap_or("").chars().take(1000).collect::<String>();
            let tag = msg["tag"].as_str().unwrap_or("");
            let host = crate::util::host_of(&origin).to_string();
            let ident = if tag.is_empty() { format!("{origin}#{tab}.{id}.{}", crate::util::now_ms()) } else { format!("{origin}#tag:{tag}") };
            SENT.with(|s| remember(&mut s.borrow_mut(), ident.clone(), (tab, id)));
            authorize();
            post(&ident, &title, &host, &body);
        }
        "close" => {
            let ident = SENT.with(|s| s.borrow().iter().rev().find(|(_, v)| *v == (tab, id)).map(|(k, _)| k.clone()));
            if let (Some(ident), Some(center)) = (ident, center()) {
                center.removeDeliveredNotificationsWithIdentifiers(&NSArray::from_retained_slice(&[ns(&ident)]));
            }
        }
        _ => {}
    }
}

const KEEP_SENT: usize = 200;

fn remember(sent: &mut VecDeque<(String, (Id, u64))>, ident: String, value: (Id, u64)) {
    sent.retain(|(k, _)| *k != ident);
    sent.push_back((ident, value));
    while sent.len() > KEEP_SENT {
        sent.pop_front();
    }
}

fn post(ident: &str, title: &str, host: &str, body: &str) {
    let Some(center) = center() else {
        eprintln!("notify: {host}: {title} — {body}");
        return;
    };
    let content = UNMutableNotificationContent::new();
    content.setTitle(&ns(if title.is_empty() { host } else { title }));
    if !title.is_empty() {
        content.setSubtitle(&ns(host));
    }
    content.setBody(&ns(body));
    content.setSound(Some(&UNNotificationSound::defaultSound()));
    content.setThreadIdentifier(&ns(host));
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&ns(ident), &content, None);
    center.addNotificationRequest_withCompletionHandler(&request, None);
}

fn ask(webview: &WKWebView, tab: Id, origin: String, id: u64) {
    let wv = webview.retain();
    dispatch(Event::Async(Box::new(move |app| {
        let Some(win) = app.windows.iter().find(|w| w.visible_tabs().contains(&tab)).map(|w| w.id) else {
            reply(&wv, id, "permission", "default");
            return;
        };
        let host = crate::util::host_of(&origin).to_string();
        let title = format!("Allow {host} to send notifications?");
        let spec = crate::prompt::Spec {
            key: format!("notify:{tab}:{origin}"),
            symbol: "bell.fill",
            title: &title,
            detail: "You can turn them off again in Settings.",
            buttons: &["Allow", "Don\u{2019}t Allow"],
        };
        crate::prompt::show(app, win, tab, spec, move |app, choice| {
            let Some(choice) = choice else {
                reply(&wv, id, "permission", "default");
                return;
            };
            let granted = choice == 0;
            set_perm(&origin, Some(granted), app.mtm);
            if granted {
                authorize();
            }
            reply(&wv, id, "permission", if granted { "granted" } else { "denied" });
        });
    })));
}

pub fn download_done(name: &str, path: &str) {
    let mtm = MainThreadMarker::new().unwrap();
    if crate::dev::background() || objc2_app_kit::NSApplication::sharedApplication(mtm).isActive() {
        return;
    }
    let Some(center) = center() else { return };
    authorize();
    let content = UNMutableNotificationContent::new();
    content.setTitle(&ns("Download finished"));
    content.setBody(&ns(name));
    content.setThreadIdentifier(&ns("downloads"));
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&ns(&format!("download:{path}")), &content, None);
    center.addNotificationRequest_withCompletionHandler(&request, None);
}

fn clicked(app: &mut App, ident: &str) {
    if let Some(path) = ident.strip_prefix("download:") {
        let url = objc2_foundation::NSURL::fileURLWithPath(&ns(path));
        objc2_app_kit::NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
        return;
    }
    let Some((tab, id)) = SENT.with(|s| s.borrow().iter().find(|(k, _)| k == ident).map(|(_, v)| *v)) else { return };
    if !app.session.tabs.contains_key(&tab) {
        return;
    }
    let win = app.windows.iter().find(|w| w.visible_tabs().contains(&tab)).map(|w| w.id).or_else(|| app.target_window());
    let Some(win) = win else { return };
    app.select_tab(win, tab);
    if let Some(w) = app.window(win) {
        w.window.makeKeyAndOrderFront(None);
    }
    if !crate::dev::background() {
        #[allow(deprecated)]
        objc2_app_kit::NSApplication::sharedApplication(app.mtm).activateIgnoringOtherApps(true);
    }
    if let Some(wv) = app.runtime.get(&tab).and_then(|rt| rt.webview.clone()) {
        reply(&wv, id, "click", "");
    }
}

pub fn sites() -> Vec<(String, bool)> {
    with_perms(|m| m.iter().map(|(k, &v)| (k.clone(), v)).collect())
}

pub fn forget(origin: &str, mtm: MainThreadMarker) {
    set_perm(origin, None, mtm);
}

pub fn allows_url(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else { return false };
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    perm(&format!("{scheme}://{host}")) == Some(Perm::Granted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sent_notifications_stay_bounded() {
        let mut sent = VecDeque::new();
        for i in 0..KEEP_SENT as u64 + 50 {
            remember(&mut sent, format!("https://a.com#1.{i}"), (1, i));
        }
        remember(&mut sent, "https://a.com#tag:x".into(), (1, 1));
        remember(&mut sent, "https://a.com#tag:x".into(), (1, 2));
        assert_eq!(sent.len(), KEEP_SENT);
        assert_eq!(sent.back(), Some(&("https://a.com#tag:x".to_string(), (1, 2))));
    }
}
