mod bridge;
mod crypto;
pub mod install;
mod native;
mod prompts;
mod ui;

use crate::app::App;
use crate::state::Id;
use crate::util::{data_dir, ns};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSError, NSURL, NSUUID};
use objc2_web_kit::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    pub path: String,
    pub source: String,
    pub name: String,
    pub version: String,
    pub enabled: bool,
    pub pinned: bool,
    pub granted: Vec<String>,
    pub granted_patterns: Vec<String>,
    pub denied: Vec<String>,
    pub denied_patterns: Vec<String>,
    pub held: String,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Saved {
    storage: String,
    extensions: Vec<Record>,
}

#[derive(Default)]
struct State {
    saved: Saved,
    controller: Option<Retained<WKWebExtensionController>>,
    delegate: Option<Retained<bridge::ControllerDelegate>>,
    contexts: HashMap<String, Retained<WKWebExtensionContext>>,
    load_started: bool,
    installing: HashSet<String>,
    anchor: Option<(Id, [f64; 4])>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn mtm() -> MainThreadMarker {
    MainThreadMarker::new().expect("main thread")
}

fn path() -> std::path::PathBuf {
    data_dir().join("extensions.json")
}

pub fn extensions_dir() -> std::path::PathBuf {
    let dir = data_dir().join("extensions");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn save() {
    let text = with(|s| serde_json::to_string_pretty(&s.saved).unwrap_or_default());
    let _ = std::fs::write(path(), text);
}

pub fn records() -> Vec<Record> {
    with(|s| s.saved.extensions.clone())
}

fn record(id: &str) -> Option<Record> {
    with(|s| s.saved.extensions.iter().find(|r| r.id == id).cloned())
}

fn update_record(id: &str, f: impl FnOnce(&mut Record)) {
    with(|s| {
        if let Some(r) = s.saved.extensions.iter_mut().find(|r| r.id == id) {
            f(r);
        }
    });
    save();
}

fn context(id: &str) -> Option<Retained<WKWebExtensionContext>> {
    with(|s| s.contexts.get(id).cloned())
}

fn controller() -> Option<Retained<WKWebExtensionController>> {
    with(|s| s.controller.clone())
}

pub fn init() {
    let saved: Saved = std::fs::read_to_string(path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let any = saved.extensions.iter().any(|r| r.enabled);
    with(|s| s.saved = saved);
    if any {
        ensure_controller();
    }
}

fn ensure_controller() -> Retained<WKWebExtensionController> {
    if let Some(c) = controller() {
        return c;
    }
    let mtm = mtm();
    crypto::install();
    let storage = with(|s| {
        if NSUUID::from_string(&ns(&s.saved.storage)).is_none() {
            s.saved.storage = NSUUID::new().UUIDString().to_string();
        }
        s.saved.storage.clone()
    });
    save();
    let uuid = NSUUID::from_string(&ns(&storage)).unwrap_or_else(NSUUID::new);
    let controller = unsafe {
        let config = WKWebExtensionControllerConfiguration::configurationWithIdentifier(&uuid, mtm);
        WKWebExtensionController::initWithConfiguration(WKWebExtensionController::alloc(mtm), &config)
    };
    let delegate = bridge::ControllerDelegate::new(mtm);
    unsafe { controller.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
    with(|s| {
        s.controller = Some(controller.clone());
        s.delegate = Some(delegate);
    });
    bridge::reset();
    controller
}

pub fn configure(config: &WKWebViewConfiguration) {
    if let Some(c) = controller() {
        unsafe { config.setWebExtensionController(Some(&c)) };
    }
}

pub fn is_extension_url(url: &str) -> bool {
    url.starts_with("webkit-extension://")
}

pub fn page_configuration(url: &str) -> Option<Retained<WKWebViewConfiguration>> {
    if !is_extension_url(url) {
        return None;
    }
    let c = controller()?;
    let u = crate::util::nsurl(url)?;
    let ctx = unsafe { c.extensionContextForURL(&u) }?;
    unsafe { ctx.webViewConfiguration() }
}

pub fn sync(app: &App) {
    let c = controller();
    bridge::sync(app, c.as_deref());
    if c.is_some() {
        let start = !with(|s| s.load_started) && app.windows.iter().any(|w| w.ready);
        if start {
            with(|s| s.load_started = true);
            schedule_initial_load();
        }
    }
    ui::push(app);
}

fn schedule_initial_load() {
    let ids: Vec<String> = records().into_iter().filter(|r| r.enabled).map(|r| r.id).collect();
    crate::hud::after(0.05, move || load_in_turn(ids));
}

fn website_data_dir() -> Option<std::path::PathBuf> {
    let home = std::env::var("HOME").ok()?;
    let name = objc2_foundation::NSBundle::mainBundle().bundleIdentifier().map(|s| s.to_string()).or_else(|| std::env::current_exe().ok()?.file_name().map(|n| n.to_string_lossy().into_owned()))?;
    Some(std::path::PathBuf::from(home).join("Library/WebKit").join(name).join("WebsiteData/Default"))
}

pub fn reset_background_workers() {
    let Some(root) = website_data_dir() else { return };
    let Ok(tops) = std::fs::read_dir(&root) else { return };
    for top in tops.flatten() {
        let Ok(frames) = std::fs::read_dir(top.path()) else { continue };
        for frame in frames.flatten() {
            let dir = frame.path();
            let extension = std::fs::read(dir.join("origin")).is_ok_and(|bytes| bytes.windows(16).any(|w| w == b"webkit-extension"));
            if extension && dir.join("ServiceWorkers").is_dir() {
                let _ = std::fs::remove_dir_all(dir.join("ServiceWorkers"));
            }
        }
    }
}

fn load_in_turn(mut ids: Vec<String>) {
    if ids.is_empty() {
        return;
    }
    let id = ids.remove(0);
    let rest = std::cell::RefCell::new(Some(ids));
    load(
        &id,
        Some(Box::new(move |_| {
            if let Some(ids) = rest.borrow_mut().take() {
                crate::hud::after(0.15, move || load_in_turn(ids));
            }
        })),
    );
}

fn load(id: &str, after: Option<Box<dyn Fn(Result<(), String>)>>) {
    let rec = match record(id) {
        Some(rec) if context(id).is_none() => rec,
        _ => {
            if let Some(after) = after {
                after(Ok(()));
            }
            return;
        }
    };
    let url = NSURL::fileURLWithPath_isDirectory(&ns(&rec.path), true);
    let id = id.to_string();
    let block = RcBlock::new(move |ext: *mut WKWebExtension, err: *mut NSError| {
        let result = match unsafe { Retained::retain(ext) } {
            Some(ext) => activate(&id, &ext),
            None => Err(error_text(err)),
        };
        if let Err(e) = &result {
            eprintln!("[extensions] failed to load {id}: {e}");
        }
        if let Some(after) = &after {
            after(result);
        }
    });
    unsafe { WKWebExtension::extensionWithResourceBaseURL_completionHandler(&url, &block, mtm()) };
}

fn describe(e: &NSError) -> String {
    let text: Option<Retained<objc2_foundation::NSString>> = unsafe { objc2::msg_send![e, description] };
    text.map(|t| t.to_string()).unwrap_or_default()
}

fn error_text(err: *mut NSError) -> String {
    unsafe { err.as_ref() }.map(describe).unwrap_or_else(|| "unknown error".into())
}

fn activate(id: &str, ext: &WKWebExtension) -> Result<(), String> {
    let controller = ensure_controller();
    let rec = record(id).ok_or("missing record")?;
    let ctx = unsafe { WKWebExtensionContext::initForExtension(WKWebExtensionContext::alloc(mtm()), ext) };
    unsafe {
        ctx.setUniqueIdentifier(&ns(id));
        if let Some(base) = crate::util::nsurl(&format!("webkit-extension://{id}/")) {
            ctx.setBaseURL(&base);
        }
        ctx.setInspectable(true);
        for e in ext.errors().iter() {
            eprintln!("[extensions] {id}: {}", describe(&e));
        }
    }
    apply_permissions(&ctx, &rec);
    unsafe { controller.loadExtensionContext_error(&ctx) }.map_err(|e| describe(&e))?;
    let name = unsafe { ext.displayName() }.map(|n| n.to_string()).unwrap_or_default();
    let version = unsafe { ext.displayVersion() }.map(|n| n.to_string()).unwrap_or_default();
    update_record(id, |r| {
        if !name.is_empty() {
            r.name = name;
        }
        r.version = version;
    });
    with(|s| s.contexts.insert(id.to_string(), ctx));
    ui::invalidate(id);
    let prefix = format!("webkit-extension://{id}/");
    crate::app::dispatch(crate::app::Event::Async(Box::new(move |app| {
        let stale: Vec<Id> = app
            .runtime
            .iter()
            .filter(|(t, r)| r.webview.is_some() && app.session.tabs.get(t).is_some_and(|d| d.url.starts_with(&prefix)))
            .map(|(t, _)| *t)
            .collect();
        for t in stale {
            app.unload_tab(t);
        }
        app.mark_full();
        sync(app);
    })));
    Ok(())
}

fn apply_permissions(ctx: &WKWebExtensionContext, rec: &Record) {
    let mtm = mtm();
    unsafe {
        for p in &rec.granted {
            ctx.setPermissionStatus_forPermission(WKWebExtensionContextPermissionStatus::GrantedExplicitly, &ns(p));
        }
        for p in &rec.denied {
            ctx.setPermissionStatus_forPermission(WKWebExtensionContextPermissionStatus::DeniedExplicitly, &ns(p));
        }
        for p in &rec.granted_patterns {
            if let Some(m) = WKWebExtensionMatchPattern::matchPatternWithString(&ns(p), mtm) {
                ctx.setPermissionStatus_forMatchPattern(WKWebExtensionContextPermissionStatus::GrantedExplicitly, &m);
            }
        }
        for p in &rec.denied_patterns {
            if let Some(m) = WKWebExtensionMatchPattern::matchPatternWithString(&ns(p), mtm) {
                ctx.setPermissionStatus_forMatchPattern(WKWebExtensionContextPermissionStatus::DeniedExplicitly, &m);
            }
        }
    }
}

fn unload(id: &str) {
    let ctx = with(|s| s.contexts.remove(id));
    if let (Some(ctx), Some(c)) = (ctx, controller()) {
        let _ = unsafe { c.unloadExtensionContext_error(&ctx) };
    }
    ui::invalidate(id);
}

fn background_failed(id: &str) -> bool {
    let failed = format!("WKWebExtensionContextErrorDomain Code={}", WKWebExtensionContextError::BackgroundContentFailedToLoad.0);
    context(id).is_some_and(|c| unsafe { c.errors() }.iter().any(|e| describe(&e).contains(&failed)))
}

fn refresh() {
    crate::app::dispatch(crate::app::Event::Async(Box::new(|app| sync(app))));
}

fn add_record(rec: Record) {
    with(|s| {
        s.saved.extensions.retain(|r| r.id != rec.id);
        s.saved.extensions.push(rec);
    });
    save();
}

fn set_enabled(id: &str, on: bool) {
    update_record(id, |r| r.enabled = on);
    if on {
        ensure_controller();
        load(id, None);
    } else {
        unload(id);
    }
    refresh();
}

fn remove_data(id: &str) {
    let c = ensure_controller();
    let id = id.to_string();
    let types = unsafe { WKWebExtensionController::allExtensionDataTypes(mtm()) };
    let (c2, types2) = (c.clone(), types.clone());
    let block = RcBlock::new(move |records: std::ptr::NonNull<objc2_foundation::NSArray<WKWebExtensionDataRecord>>| {
        let mine: Vec<Retained<WKWebExtensionDataRecord>> =
            unsafe { records.as_ref() }.iter().filter(|r| unsafe { r.uniqueIdentifier() }.to_string() == id).collect();
        if !mine.is_empty() {
            let list = objc2_foundation::NSArray::from_retained_slice(&mine);
            unsafe { c2.removeDataOfTypes_fromDataRecords_completionHandler(&types2, &list, &RcBlock::new(|| {})) };
        }
    });
    unsafe { c.fetchDataRecordsOfTypes_completionHandler(&types, &block) };
}

fn remove(id: &str) {
    let Some(rec) = record(id) else { return };
    unload(id);
    remove_data(id);
    with(|s| s.saved.extensions.retain(|r| r.id != id));
    save();
    if rec.source == "store" {
        let dir = extensions_dir().join(&rec.id);
        if dir.starts_with(extensions_dir()) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
    refresh();
}

fn arg_id(arg: &Value) -> Option<String> {
    arg.as_str().map(str::to_string).or(arg["id"].as_str().map(str::to_string))
}

pub fn on_ui(app: &mut App, win: Id, t: &str, msg: &Value) -> bool {
    let rect = serde_json::from_value::<[f64; 4]>(msg["rect"].clone()).ok();
    if let Some(r) = rect {
        with(|s| s.anchor = Some((win, r)));
    }
    match t {
        "extAction" => {
            if let Some(id) = msg["id"].as_str() {
                bridge::perform_action(app, win, id);
            }
        }
        "extMenu" => ui::show_menu(app, win, msg["id"].as_str(), rect),
        "extHello" => ui::resend(win),
        _ => return false,
    }
    true
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, arg: &Value) -> bool {
    match name {
        "extLoadUnpacked" => install::load_unpacked(app, win, arg.as_str()),
        "extInstallStore" => install::from_store(app, win, arg),
        "extDebug" => {
            for (id, ctx) in with(|s| s.contexts.clone()) {
                unsafe {
                    for e in ctx.errors().iter() {
                        eprintln!("[extensions] {id}: {}", describe(&e));
                    }
                }
            }
        }
        "extGetMore" => {
            if let Some(w) = win {
                app.open_in_new_tab(w, "https://chromewebstore.google.com/category/extensions", true);
            }
        }
        "extMenu" => {
            if let Some(w) = win {
                ui::show_menu(app, w, None, None);
            }
        }
        "extRun" => {
            if let (Some(w), Some(id)) = (win, arg_id(arg)) {
                bridge::perform_action(app, w, &id);
            }
        }
        "extToggle" => {
            if let Some(id) = arg_id(arg) {
                let on = record(&id).is_some_and(|r| !r.enabled);
                set_enabled(&id, on);
            }
        }
        "extPin" => {
            if let Some(id) = arg_id(arg) {
                update_record(&id, |r| r.pinned = !r.pinned);
                ui::push(app);
            }
        }
        "extOptions" => {
            if let (Some(w), Some(id)) = (win, arg_id(arg)) {
                if let Some(url) = context(&id).and_then(|c| unsafe { c.optionsPageURL() }) {
                    let url = crate::util::url_string(Some(url));
                    app.open_in_new_tab(w, &url, true);
                }
            }
        }
        "extRemove" => {
            if let Some(id) = arg_id(arg) {
                if arg["confirm"].as_bool() == Some(false) {
                    remove(&id);
                } else {
                    prompts::confirm_remove(&id);
                }
            }
        }
        _ => return false,
    }
    true
}

pub fn store_id(url: &str) -> Option<String> {
    let host = crate::util::host_of(url);
    let ok = host == "chromewebstore.google.com" || (host == "chrome.google.com" && url.contains("/webstore/"));
    if !ok {
        return None;
    }
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let path = rest.split(['?', '#']).next().unwrap_or(rest);
    let mut parts = path.split('/');
    parts.find(|p| *p == "detail")?;
    parts.find(|p| p.len() == 32 && p.bytes().all(|b| (b'a'..=b'p').contains(&b))).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_store_ids() {
        assert_eq!(
            store_id("https://chromewebstore.google.com/detail/dark-reader/eimadpbcbfnmbkopoojfekhnkhdbieeh?hl=en").as_deref(),
            Some("eimadpbcbfnmbkopoojfekhnkhdbieeh")
        );
        assert_eq!(
            store_id("https://chromewebstore.google.com/detail/eimadpbcbfnmbkopoojfekhnkhdbieeh").as_deref(),
            Some("eimadpbcbfnmbkopoojfekhnkhdbieeh")
        );
        assert_eq!(
            store_id("https://chrome.google.com/webstore/detail/x/ddkjiahejlhfcafbddmgiahcphecmpfh").as_deref(),
            Some("ddkjiahejlhfcafbddmgiahcphecmpfh")
        );
        assert_eq!(store_id("https://chromewebstore.google.com/category/extensions"), None);
        assert_eq!(store_id("https://example.com/detail/eimadpbcbfnmbkopoojfekhnkhdbieeh"), None);
    }
}
