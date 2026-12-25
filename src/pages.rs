use crate::app::{dispatch, App, Event};
use crate::state::{Id, Location};
use crate::util::{data_dir, now_ms};
use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSWorkspace};
use objc2_foundation::{NSDate, NSSet, NSString};
use objc2_web_kit::WKWebsiteDataStore;
use serde_json::{json, Value};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

const NOTE_HTML: &str = include_str!("ui/pages/note.html");
const CACHE_TYPES: [&str; 4] =
    ["WKWebsiteDataTypeDiskCache", "WKWebsiteDataTypeMemoryCache", "WKWebsiteDataTypeFetchCache", "WKWebsiteDataTypeOfflineWebApplicationCache"];

pub fn asset(path: &str) -> Option<(&'static [u8], &'static str)> {
    Some(match path.trim_end_matches('/') {
        "newtab" => (include_bytes!("ui/pages/newtab.html"), "text/html"),
        "settings" => (include_bytes!("ui/pages/settings.html"), "text/html"),
        "history" => (include_bytes!("ui/pages/history.html"), "text/html"),
        "library" => (include_bytes!("ui/pages/library.html"), "text/html"),
        "boosts" => (include_bytes!("ui/pages/boosts.html"), "text/html"),
        "atc" => (include_bytes!("ui/pages/atc.html"), "text/html"),
        "memory" => (include_bytes!("ui/pages/memory.html"), "text/html"),
        "doc" => (include_bytes!("ui/pages/doc.html"), "text/html"),
        "pages/pages.css" => (include_bytes!("ui/pages/pages.css"), "text/css"),
        "pages/pages.js" => (include_bytes!("ui/pages/pages.js"), "text/javascript"),
        _ => return None,
    })
}

pub fn dynamic(path: &str) -> Option<(Vec<u8>, &'static str)> {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let id = path.strip_prefix("note/")?.trim_end_matches('/');
    let body = note_path(id).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    Some((NOTE_HTML.replacen("<!--NOTE-->", &body, 1).into_bytes(), "text/html"))
}

fn note_path(id: &str) -> Option<PathBuf> {
    let valid = !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    valid.then(|| data_dir().join("notes").join(format!("{id}.html")))
}

pub fn send_to_tab(app: &App, tab: Id, value: Value) {
    send(app, tab, value);
}

fn send(app: &App, tab: Id, value: Value) {
    if let Some(wv) = app.runtime.get(&tab).and_then(|r| r.webview.as_ref()) {
        crate::tab::eval(wv, &format!("window.atlasPage&&atlasPage.recv({value})"));
    }
}

pub fn broadcast(app: &App, prefix: &str, value: Value) {
    for (id, t) in &app.session.tabs {
        if t.url.starts_with(prefix) {
            send(app, *id, value.clone());
        }
    }
}

pub fn downloads_changed(app: &App) {
    broadcast(app, "atlas://library", json!({ "type": "downloads", "items": crate::downloads::list() }));
}

fn window_of(app: &App, tab: Id) -> Option<Id> {
    app.windows
        .iter()
        .find(|w| w.visible_tabs().contains(&tab))
        .or_else(|| app.windows.iter().find(|w| w.is_key()))
        .or(app.windows.first())
        .map(|w| w.id)
}

pub fn open_page(app: &mut App, win: Id, url: &str) {
    let base = url.split('#').next().unwrap_or(url);
    let existing = app.session.all_placed_tabs().into_iter().find(|t| {
        app.session.tabs.get(t).is_some_and(|d| d.url.split('#').next().unwrap_or("").trim_end_matches('/') == base)
    });
    match existing {
        Some(tab) => {
            if app.session.tabs.get(&tab).is_some_and(|d| d.url != url) && url.contains('#') {
                app.navigate(tab, url);
            }
            app.select_tab(win, tab);
        }
        None => {
            app.open_in_new_tab(win, url, true);
        }
    }
}

fn new_note_id() -> String {
    let n = now_ms();
    let mut s = String::new();
    let mut v = n;
    while v > 0 {
        let d = (v % 36) as u32;
        s.insert(0, char::from_digit(d, 36).unwrap_or('0'));
        v /= 36;
    }
    s
}

pub fn on_ui(_app: &mut App, _win: Id, _t: &str, _msg: &Value) -> bool {
    false
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, arg: &Value) -> bool {
    let Some(win) = win else { return false };
    let url = match name {
        "settings" => match arg.as_str() {
            Some(section) if !section.is_empty() => format!("atlas://settings#{section}"),
            _ => "atlas://settings".to_string(),
        },
        "shortcuts" => "atlas://settings#shortcuts".into(),
        "history" => "atlas://history".into(),
        "tabMemory" => "atlas://memory".into(),
        "downloads" => "atlas://library#downloads".into(),
        "archive" => "atlas://library#archive".into(),
        "newNote" => {
            app.open_in_new_tab(win, &format!("atlas://note/{}", new_note_id()), true);
            return true;
        }
        _ => return false,
    };
    open_page(app, win, &url);
    true
}

pub fn handle_internal(app: &mut App, tab: Id, payload: Value) {
    let op = payload["op"].as_str().unwrap_or("");
    let url = app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
    let page = url.strip_prefix("atlas://").unwrap_or("").split(['/', '#', '?']).next().unwrap_or("").to_string();
    if op == "open" {
        open_url(app, tab, &payload);
        return;
    }
    match page.as_str() {
        "settings" => settings_op(app, tab, op, &payload),
        "history" => history_op(app, tab, op, &payload),
        "library" => library_op(app, tab, op, &payload),
        "note" if op == "save" => save_note(&payload),
        "boosts" => crate::boosts::page_op(app, op, &payload),
        "atc" => crate::atc::page_op(app, tab, op, &payload),
        "memory" => crate::taskmgr::page_op(app, tab, op, &payload),
        "doc" => crate::docedit::page_op(app, tab, op, &payload),
        _ => {}
    }
}

fn build_label() -> String {
    let build = objc2_foundation::NSBundle::mainBundle()
        .objectForInfoDictionaryKey(&crate::util::ns("CFBundleVersion"))
        .and_then(|v| v.downcast::<objc2_foundation::NSString>().ok())
        .map(|v| v.to_string());
    match build {
        Some(b) => format!("{} (build {b})", env!("CARGO_PKG_VERSION")),
        None => env!("CARGO_PKG_VERSION").to_string(),
    }
}

pub fn settings_state(app: &App) -> Value {
    json!({
        "type": "settings",
        "settings": app.session.settings,
        "engines": crate::search::ENGINES,
        "shortcuts": shortcuts(app.mtm),
        "version": build_label(),
        "isDefault": is_default_browser(),
        "arc": crate::import::arc_sidebar_path().exists(),
        "searchApp": crate::searchimport::available(),
        "notifications": crate::notify::sites(),
        "hotkeyOk": crate::hotkey::ok(),
        "media": crate::mediaperm::sites(),
    })
}

fn settings_op(app: &mut App, tab: Id, op: &str, p: &Value) {
    if op.starts_with("pw") && crate::passwords::page_op(app, tab, op, p) {
        return;
    }
    match op {
        "get" => send(app, tab, settings_state(app)),
        "mediaForget" => {
            if let Some(origin) = p["origin"].as_str() {
                crate::mediaperm::forget(origin);
            }
            broadcast(app, "atlas://settings", settings_state(app));
        }
        "notifyForget" => {
            if let Some(origin) = p["origin"].as_str() {
                crate::notify::forget(origin, app.mtm);
            }
            broadcast(app, "atlas://settings", settings_state(app));
        }
        "set" => {
            let Some(key) = p["key"].as_str() else { return };
            let mut v = serde_json::to_value(&app.session.settings).unwrap_or_default();
            if v.get(key).is_none() {
                return;
            }
            v[key] = p["value"].clone();
            if let Ok(s) = serde_json::from_value(v) {
                app.session.settings = s;
                if key == "littleHotkey" {
                    crate::hotkey::sync(app);
                }
                crate::downloads::set_ask(app.session.settings.ask_downloads);
                crate::tab::set_block_autoplay(app.session.settings.block_autoplay);
                if key == "darkenAll" {
                    crate::darken::push(app);
                }
                app.mark_full();
                broadcast(app, "atlas://settings", settings_state(app));
            }
        }
        "command" if p["name"].as_str() == Some("importSearch") => {
            let text = crate::searchimport::run(app);
            send(app, tab, settings_state(app));
            send(app, tab, json!({ "type": "imported", "text": text }));
        }
        "command" => {
            let name = p["name"].as_str().unwrap_or("").to_string();
            let win = window_of(app, tab);
            app.command(win, &name, &p["arg"]);
            if name == "importArc" {
                if let Some(w) = win {
                    app.select_tab(w, tab);
                }
            }
            send(app, tab, settings_state(app));
        }
        "clearData" => clear_data(app, tab, p),
        _ => {}
    }
}

fn clear_data(app: &mut App, tab: Id, p: &Value) {
    let range = p["range"].as_u64().unwrap_or(0);
    let since = if range == 0 { 0 } else { now_ms().saturating_sub(range) };
    if p["history"].as_bool().unwrap_or(false) {
        if since == 0 {
            crate::history::clear_all();
        } else {
            crate::history::clear_since(since);
        }
    }
    let site = p["site"].as_bool().unwrap_or(false);
    let cache = p["cache"].as_bool().unwrap_or(false);
    if !site && !cache {
        send(app, tab, json!({ "type": "cleared" }));
        return;
    }
    let mtm = app.mtm;
    let all = unsafe { WKWebsiteDataStore::allWebsiteDataTypes(mtm) };
    let types: Vec<_> = all
        .iter()
        .filter(|t| {
            let c = CACHE_TYPES.contains(&t.to_string().as_str());
            (c && cache) || (!c && site)
        })
        .collect();
    let set: objc2::rc::Retained<NSSet<NSString>> = NSSet::from_retained_slice(&types);
    let date = NSDate::dateWithTimeIntervalSince1970(since as f64 / 1000.0);
    let mut stores: Vec<Option<String>> = app.session.profiles.iter().map(|p| p.store.clone()).collect();
    stores.dedup();
    let pending = Rc::new(Cell::new(stores.len()));
    for store in stores {
        let ds = crate::tab::data_store(store.as_deref(), mtm);
        let pending = pending.clone();
        let block = RcBlock::new(move || {
            pending.set(pending.get() - 1);
            if pending.get() == 0 {
                dispatch(Event::Async(Box::new(move |app: &mut App| {
                    if site {
                        crate::sessioncookies::snapshot(app.mtm);
                    }
                    send(app, tab, json!({ "type": "cleared" }));
                })));
            }
        });
        unsafe { ds.removeDataOfTypes_modifiedSince_completionHandler(&set, &date, &block) };
    }
}

pub fn is_default_browser() -> bool {
    let Some(probe) = crate::util::nsurl("https://example.com") else { return false };
    let ws = NSWorkspace::sharedWorkspace();
    let Some(handler) = ws.URLForApplicationToOpenURL(&probe) else { return false };
    let ours = objc2_foundation::NSBundle::mainBundle().bundleURL();
    handler.path().map(|p| p.to_string()) == ours.path().map(|p| p.to_string())
}

pub fn key_label(key: &str, mods: NSEventModifierFlags) -> String {
    let mut out = String::new();
    for (flag, sym) in [
        (NSEventModifierFlags::Control, "⌃"),
        (NSEventModifierFlags::Option, "⌥"),
        (NSEventModifierFlags::Shift, "⇧"),
        (NSEventModifierFlags::Command, "⌘"),
    ] {
        if mods.contains(flag) {
            out.push_str(sym);
        }
    }
    let k = match key {
        "\u{F700}" => "↑".to_string(),
        "\u{F701}" => "↓".to_string(),
        "\u{F702}" => "←".to_string(),
        "\u{F703}" => "→".to_string(),
        "\t" => "⇥".to_string(),
        " " => "Space".to_string(),
        "\r" => "↩".to_string(),
        k => k.to_uppercase(),
    };
    out + &k
}

fn shortcuts(mtm: MainThreadMarker) -> Vec<Value> {
    let Some(bar) = NSApplication::sharedApplication(mtm).mainMenu() else { return Vec::new() };
    let mut groups = Vec::new();
    for top in bar.itemArray().iter() {
        let Some(menu) = top.submenu() else { continue };
        let mut items: Vec<(String, Vec<String>)> = Vec::new();
        for item in menu.itemArray().iter() {
            let key = item.keyEquivalent().to_string();
            let mods = item.keyEquivalentModifierMask();
            if item.isSeparatorItem() || key.is_empty() || mods.contains(NSEventModifierFlags::Function) || item.isHidden() {
                continue;
            }
            let title = item.title().to_string().trim().trim_end_matches('…').to_string();
            let label = key_label(&key, mods);
            match items.iter_mut().find(|(t, _)| *t == title) {
                Some((_, keys)) => keys.push(label),
                None => items.push((title, vec![label])),
            }
        }
        if !items.is_empty() {
            let items: Vec<Value> = items.into_iter().map(|(title, keys)| json!({ "title": title, "keys": keys })).collect();
            groups.push(json!({ "menu": menu.title().to_string(), "items": items }));
        }
    }
    groups
}

fn history_op(app: &mut App, tab: Id, op: &str, p: &Value) {
    match op {
        "list" => {
            let q = p["q"].as_str().unwrap_or("").trim().to_string();
            let offset = p["offset"].as_u64().unwrap_or(0) as usize;
            let limit = p["limit"].as_u64().unwrap_or(100).min(500) as usize;
            let items = if q.is_empty() { crate::history::recent(limit, offset) } else if offset == 0 { crate::history::search(&q, 300) } else { Vec::new() };
            let done = !q.is_empty() || items.len() < limit;
            send(app, tab, json!({ "type": "history", "q": q, "offset": offset, "items": items, "done": done }));
        }
        "delete" => {
            if let Some(url) = p["url"].as_str() {
                crate::history::delete_url(url);
            }
        }
        "clear" => {
            match p["range"].as_u64().unwrap_or(0) {
                0 => crate::history::clear_all(),
                r => crate::history::clear_since(now_ms().saturating_sub(r)),
            }
            send(app, tab, json!({ "type": "reload" }));
        }
        _ => {}
    }
}

fn open_url(app: &mut App, tab: Id, p: &Value) {
    let Some(url) = p["url"].as_str().filter(|u| !u.is_empty()) else { return };
    let Some(win) = window_of(app, tab) else { return };
    let background = p["background"].as_bool().unwrap_or(false);
    let loc = match app.session.locate(tab) {
        Some(Location::Unpinned { space, index }) => Some(Location::Unpinned { space, index: index + 1 }),
        _ => None,
    };
    let id = app.create_tab(win, url, loc);
    if background {
        app.mark_full();
    } else {
        app.select_tab(win, id);
    }
}

fn archive_state(app: &App) -> Value {
    json!({ "type": "archive", "items": app.session.archived })
}

fn is_empty_note(url: &str) -> bool {
    url.strip_prefix("atlas://note/").and_then(note_path).is_some_and(|p| !p.exists())
}

fn library_op(app: &mut App, tab: Id, op: &str, p: &Value) {
    let id = p["id"].as_u64();
    match op {
        "get" => {
            app.session.archived.retain(|t| !is_empty_note(&t.url));
            send(app, tab, json!({ "type": "downloads", "items": crate::downloads::list() }));
            app.broadcast(json!({ "type": "downloads", "items": crate::downloads::list() }));
            send(app, tab, archive_state(app));
        }
        "openDownload" => {
            let pdf = crate::downloads::list().into_iter().find(|d| Some(d.id) == id).map(|d| d.path).filter(|p| p.to_lowercase().ends_with(".pdf"));
            match (pdf, window_of(app, tab)) {
                (Some(path), Some(win)) => crate::pdfedit::open_path(app, win, &path),
                _ => id.into_iter().for_each(crate::downloads::open),
            }
        }
        "revealDownload" => id.into_iter().for_each(crate::downloads::reveal),
        "cancelDownload" => id.into_iter().for_each(crate::downloads::cancel),
        "clearDownloads" => {
            crate::downloads::clear_finished();
            downloads_changed(app);
        }
        "restore" => {
            let Some(pos) = app.session.archived.iter().position(|t| Some(t.id) == id) else { return };
            let Some(win) = window_of(app, tab) else { return };
            let mut data = app.session.archived.remove(pos);
            app.session.closed.retain(|(d, _)| d.id != data.id);
            let new_id = app.session.alloc_id();
            let now = now_ms();
            data.id = new_id;
            data.last_active = now;
            data.pinned_url = None;
            let space = app.window(win).map(|w| w.space).unwrap_or(app.session.main_space());
            app.session.tabs.insert(new_id, data);
            app.session.attach(new_id, &Location::Unpinned { space, index: 0 });
            app.mark_full();
            if !p["background"].as_bool().unwrap_or(false) {
                app.select_tab(win, new_id);
            }
            broadcast(app, "atlas://library", archive_state(app));
        }
        "deleteArchived" => {
            app.session.archived.retain(|t| Some(t.id) != id);
            app.mark_full();
            broadcast(app, "atlas://library", archive_state(app));
        }
        "clearArchive" => {
            app.session.archived.clear();
            app.mark_full();
            broadcast(app, "atlas://library", archive_state(app));
        }
        _ => {}
    }
}

fn save_note(p: &Value) {
    let Some(path) = p["id"].as_str().and_then(note_path) else { return };
    let html = p["html"].as_str().unwrap_or("");
    if html.trim().is_empty() {
        let _ = std::fs::remove_file(&path);
        return;
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("html.tmp");
    if std::fs::write(&tmp, html).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}
