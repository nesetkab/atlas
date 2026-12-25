use crate::app::App;
use crate::state::Id;
use crate::util::{data_dir, host_of};
use objc2_web_kit::{WKContentWorld, WKFrameInfo};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::io::Read;

mod crypto;
mod csv;

#[derive(Serialize, Deserialize, Clone)]
struct Record {
    id: u64,
    host: String,
    username: String,
    password: String,
    created: u64,
    #[serde(default)]
    updated: u64,
}

#[derive(Serialize, Deserialize, Default)]
struct Store {
    next: u64,
    records: Vec<Record>,
    #[serde(default)]
    never: Vec<String>,
}

thread_local! {
    static STORE: RefCell<Option<Store>> = const { RefCell::new(None) };
}

pub fn init() {}

fn store_path() -> std::path::PathBuf {
    data_dir().join("passwords.enc")
}

fn key_path() -> std::path::PathBuf {
    data_dir().join("passwords.key")
}

fn load_key() -> [u8; 32] {
    if let Ok(bytes) = std::fs::read(key_path()) {
        if bytes.len() == 32 {
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return key;
        }
    }
    let mut key = [0u8; 32];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = f.read_exact(&mut key);
    }
    let _ = std::fs::write(key_path(), key);
    set_owner_only(&key_path());
    key
}

pub fn seal(plain: &[u8]) -> Option<Vec<u8>> {
    crypto::encrypt(&load_key(), plain)
}

pub fn unseal(blob: &[u8]) -> Option<Vec<u8>> {
    crypto::decrypt(&load_key(), blob)
}

pub fn set_owner_only(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

fn read_store() -> Store {
    let key = load_key();
    let Ok(blob) = std::fs::read(store_path()) else { return Store::default() };
    let Some(plain) = crypto::decrypt(&key, &blob) else { return Store::default() };
    serde_json::from_slice(&plain).unwrap_or_default()
}

fn write_store(store: &Store) {
    let key = load_key();
    let Ok(plain) = serde_json::to_vec(store) else { return };
    let Some(blob) = crypto::encrypt(&key, &plain) else { return };
    let tmp = store_path().with_extension("enc.tmp");
    if std::fs::write(&tmp, blob).is_ok() {
        set_owner_only(&tmp);
        let _ = std::fs::rename(&tmp, store_path());
    }
}

fn with_store<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    STORE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = Some(read_store());
        }
        f(slot.as_mut().unwrap())
    })
}

fn clean_host(raw: &str) -> String {
    let h = host_of(raw.trim());
    h.split(':').next().unwrap_or(h).trim_end_matches('.').to_ascii_lowercase()
}

fn host_matches(record: &str, host: &str) -> bool {
    !record.is_empty() && !host.is_empty() && (record == host || host.ends_with(&format!(".{record}")) || record.ends_with(&format!(".{host}")))
}

fn accounts_for(host: &str) -> Vec<(u64, String)> {
    with_store(|s| s.records.iter().filter(|r| host_matches(&r.host, host)).map(|r| (r.id, r.username.clone())).collect())
}

fn credential(id: u64) -> Option<(String, String, String)> {
    with_store(|s| s.records.iter().find(|r| r.id == id).map(|r| (r.host.clone(), r.username.clone(), r.password.clone())))
}

fn upsert(s: &mut Store, host: &str, username: &str, password: &str) -> bool {
    let now = crate::util::now_ms();
    if let Some(r) = s.records.iter_mut().find(|r| r.host == host && r.username == username) {
        if r.password == password {
            return false;
        }
        r.password = password.to_string();
        r.updated = now;
        return true;
    }
    let id = s.next.max(s.records.iter().map(|r| r.id + 1).max().unwrap_or(0));
    s.next = id + 1;
    s.records.push(Record { id, host: host.to_string(), username: username.to_string(), password: password.to_string(), created: now, updated: now });
    true
}

fn save(host: &str, username: &str, password: &str) {
    with_store(|s| {
        if upsert(s, host, username, password) {
            write_store(s);
        }
    });
}

enum Offer {
    Ignore,
    Save,
    Update,
}

fn classify(host: &str, username: &str, password: &str) -> Offer {
    with_store(|s| {
        if s.never.iter().any(|n| n == host) {
            return Offer::Ignore;
        }
        match s.records.iter().find(|r| r.host == host && r.username == username) {
            Some(r) if r.password == password => Offer::Ignore,
            Some(_) => Offer::Update,
            None => Offer::Save,
        }
    })
}

fn webview(app: &App, tab: Id) -> Option<objc2::rc::Retained<objc2_web_kit::WKWebView>> {
    app.runtime.get(&tab).and_then(|r| r.webview.clone())
}

fn reply(app: &App, tab: Id, frame: &WKFrameInfo, value: Value) {
    let Some(wv) = webview(app, tab) else { return };
    let js = format!("window.__atlasPwRecv && window.__atlasPwRecv({value})");
    unsafe {
        let world = WKContentWorld::worldWithName(&crate::util::ns("atlas"), app.mtm);
        wv.evaluateJavaScript_inFrame_inContentWorld_completionHandler(&crate::util::ns(&js), Some(frame), &world, None);
    }
}

fn window_for_tab(app: &App, tab: Id) -> Option<Id> {
    app.windows.iter().find(|w| w.visible_tabs().contains(&tab)).map(|w| w.id)
}

fn offer(app: &mut App, tab: Id, host: String, username: String, password: String) {
    if app.is_private(tab) {
        return;
    }
    let kind = classify(&host, &username, &password);
    if matches!(kind, Offer::Ignore) {
        return;
    }
    let key = format!("pw:{tab}:{host}:{username}");
    if crate::prompt::is_showing(&key) {
        return;
    }
    let Some(win) = window_for_tab(app, tab) else { return };
    let (title, detail, buttons): (String, String, &[&str]) = match kind {
        Offer::Update => (format!("Update password for {host}?"), format!("Atlas will replace the saved password for {username}."), &["Update", "Not Now"]),
        _ => (format!("Save password for {host}?"), format!("Atlas will fill it in for {username} next time."), &["Save", "Never for This Site", "Not Now"]),
    };
    let update = matches!(kind, Offer::Update);
    let spec = crate::prompt::Spec { key, symbol: "key.fill", title: &title, detail: &detail, buttons };
    crate::prompt::show(app, win, tab, spec, move |app, choice| match (update, choice) {
        (_, Some(0)) => {
            save(&host, &username, &password);
            crate::hud::toast(app, win, if update { "Password updated" } else { "Password saved" });
            crate::pages::broadcast(app, "atlas://settings", list_state(""));
        }
        (false, Some(1)) => {
            with_store(|s| {
                if !s.never.contains(&host) {
                    s.never.push(host.clone());
                    s.never.sort();
                    write_store(s);
                }
            });
            crate::pages::broadcast(app, "atlas://settings", list_state(""));
        }
        _ => {}
    });
}

pub fn on_tab(app: &mut App, tab: Id, frame: &WKFrameInfo, payload: Value) {
    let op = payload["op"].as_str().unwrap_or("");
    let req = payload["reqId"].clone();
    let host = clean_host(payload["frameHost"].as_str().unwrap_or(""));
    match op {
        "query" => {
            let items: Vec<Value> = accounts_for(&host).into_iter().map(|(id, username)| json!({ "id": id, "username": username })).collect();
            reply(app, tab, frame, json!({ "reqId": req, "op": "accounts", "items": items }));
        }
        "fill" => {
            let id = payload["id"].as_u64().unwrap_or(u64::MAX);
            if let Some((_, username, password)) = credential(id).filter(|(h, _, _)| host_matches(h, &host)) {
                reply(app, tab, frame, json!({ "reqId": req, "op": "credential", "username": username, "password": password }));
            }
        }
        "save" | "offer" => {
            let username = payload["username"].as_str().unwrap_or("").trim().to_string();
            let password = payload["password"].as_str().unwrap_or("").to_string();
            if !host.is_empty() && !username.is_empty() && !password.is_empty() && password.len() < 1024 && username.len() < 512 {
                offer(app, tab, host, username, password);
            }
        }
        _ => {}
    }
}

fn list_state(q: &str) -> Value {
    let q = q.trim().to_lowercase();
    with_store(|s| {
        let mut items: Vec<&Record> = s
            .records
            .iter()
            .filter(|r| q.is_empty() || r.host.to_lowercase().contains(&q) || r.username.to_lowercase().contains(&q))
            .collect();
        items.sort_by(|a, b| a.host.cmp(&b.host).then(a.username.cmp(&b.username)));
        let items: Vec<Value> =
            items.into_iter().map(|r| json!({ "id": r.id, "host": r.host, "username": r.username, "updated": r.updated.max(r.created) })).collect();
        json!({ "type": "passwords", "items": items, "total": s.records.len(), "never": s.never })
    })
}

fn page_window(app: &App, tab: Id) -> Option<Id> {
    window_for_tab(app, tab).or_else(|| app.windows.iter().find(|w| w.is_key()).map(|w| w.id))
}

pub fn page_op(app: &mut App, tab: Id, op: &str, p: &Value) -> bool {
    let send = |app: &App, v: Value| crate::pages::send_to_tab(app, tab, v);
    let id = p["id"].as_u64().unwrap_or(u64::MAX);
    match op {
        "pwList" => send(app, list_state(p["q"].as_str().unwrap_or(""))),
        "pwReveal" => {
            let Some((host, username, _)) = credential(id) else { return true };
            let Some(win) = page_window(app, tab) else { return true };
            let body = format!("The password for {username} on {host} will be visible on screen.");
            crate::dialogs::confirm_window(app, win, "Show this password?", &body, "Show", move |app| {
                if let Some((_, _, password)) = credential(id) {
                    crate::pages::send_to_tab(app, tab, json!({ "type": "pwRevealed", "id": id, "password": password }));
                }
            });
        }
        "pwCopy" => {
            if let Some((_, username, password)) = credential(id) {
                let field = p["field"].as_str().unwrap_or("password");
                app.copy_text(if field == "username" { &username } else { &password });
                if let Some(win) = page_window(app, tab) {
                    crate::hud::toast(app, win, if field == "username" { "Username copied" } else { "Password copied" });
                }
            }
        }
        "pwUpdate" => {
            let host = clean_host(p["host"].as_str().unwrap_or(""));
            let username = p["username"].as_str().unwrap_or("").trim().to_string();
            let password = p["password"].as_str().map(String::from);
            if host.is_empty() || username.is_empty() || password.as_deref() == Some("") {
                send(app, json!({ "type": "pwError", "text": "Website, username and password can't be empty." }));
                return true;
            }
            let ok = with_store(|s| {
                if s.records.iter().any(|r| r.id != id && r.host == host && r.username == username) {
                    return false;
                }
                let Some(r) = s.records.iter_mut().find(|r| r.id == id) else { return false };
                r.host = host;
                r.username = username;
                if let Some(pw) = password {
                    r.password = pw;
                }
                r.updated = crate::util::now_ms();
                write_store(s);
                true
            });
            if !ok {
                send(app, json!({ "type": "pwError", "text": "A password for that account already exists." }));
            }
            send(app, list_state(""));
        }
        "pwAdd" => {
            let host = clean_host(p["host"].as_str().unwrap_or(""));
            let username = p["username"].as_str().unwrap_or("").trim().to_string();
            let password = p["password"].as_str().unwrap_or("").to_string();
            if host.is_empty() || username.is_empty() || password.is_empty() {
                send(app, json!({ "type": "pwError", "text": "Website, username and password can't be empty." }));
                return true;
            }
            save(&host, &username, &password);
            send(app, list_state(""));
        }
        "pwDelete" => {
            let Some((host, username, _)) = credential(id) else { return true };
            let Some(win) = page_window(app, tab) else { return true };
            let body = format!("The saved password for {username} on {host} will be removed. This can't be undone.");
            crate::dialogs::confirm_window(app, win, "Delete this password?", &body, "Delete", move |app| {
                with_store(|s| {
                    s.records.retain(|r| r.id != id);
                    write_store(s);
                });
                crate::pages::broadcast(app, "atlas://settings", list_state(""));
            });
        }
        "pwNeverRemove" => {
            let host = p["host"].as_str().unwrap_or("").to_string();
            with_store(|s| {
                s.never.retain(|h| *h != host);
                write_store(s);
            });
            send(app, list_state(""));
        }
        "pwImport" => {
            let text = p["csv"].as_str().unwrap_or("");
            let (added, updated, skipped) = import_csv(text);
            send(app, json!({ "type": "pwImported", "added": added, "updated": updated, "skipped": skipped }));
            send(app, list_state(""));
        }
        _ => return false,
    }
    true
}

fn import_csv(text: &str) -> (usize, usize, usize) {
    let Some(entries) = csv::credentials(text) else { return (0, 0, 0) };
    let (mut added, mut updated, mut skipped) = (0, 0, 0);
    with_store(|s| {
        for (url, username, password) in entries {
            let host = clean_host(&url);
            if host.is_empty() || password.is_empty() {
                skipped += 1;
                continue;
            }
            let existed = s.records.iter().any(|r| r.host == host && r.username == username);
            if upsert(s, &host, &username, &password) {
                if existed {
                    updated += 1;
                } else {
                    added += 1;
                }
            } else {
                skipped += 1;
            }
        }
        write_store(s);
    });
    (added, updated, skipped)
}

pub fn on_ui(app: &mut App, win: Id, t: &str, msg: &Value) -> bool {
    match t {
        "pwCopy" => {
            let id = msg["id"].as_u64().unwrap_or(u64::MAX);
            let field = msg["field"].as_str().unwrap_or("password");
            if let Some((_, username, password)) = credential(id) {
                let text = if field == "username" { username } else { password };
                app.copy_text(&text);
                let label = if field == "username" { "Username copied" } else { "Password copied" };
                app.send_to(win, json!({ "type": "toast", "text": label }));
            }
            true
        }
        _ => false,
    }
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, _arg: &Value) -> bool {
    if name != "passwords" {
        return false;
    }
    let Some(win) = win else { return true };
    let host = app.active_tab(Some(win)).and_then(|t| app.session.tabs.get(&t)).map(|t| clean_host(&t.url)).unwrap_or_default();
    let items: Vec<Value> = accounts_for(&host).into_iter().map(|(id, username)| json!({ "id": id, "username": username })).collect();
    app.send_to(win, json!({ "type": "passwords", "host": host, "accounts": items }));
    true
}
