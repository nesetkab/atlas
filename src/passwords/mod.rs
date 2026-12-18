use crate::app::App;
use crate::state::Id;
use crate::util::{data_dir, host_of};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::io::Read;

mod crypto;

#[derive(Serialize, Deserialize, Clone)]
struct Record {
    id: u64,
    host: String,
    username: String,
    password: String,
    created: u64,
}

#[derive(Serialize, Deserialize, Default)]
struct Store {
    next: u64,
    records: Vec<Record>,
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

fn set_owner_only(path: &std::path::Path) {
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
    let _ = std::fs::write(store_path(), blob);
    set_owner_only(&store_path());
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

fn host_matches(record: &str, host: &str) -> bool {
    record == host || host.ends_with(&format!(".{record}")) || record.ends_with(&format!(".{host}"))
}

fn accounts_for(host: &str) -> Vec<(u64, String)> {
    with_store(|s| {
        s.records
            .iter()
            .filter(|r| host_matches(&r.host, host))
            .map(|r| (r.id, r.username.clone()))
            .collect()
    })
}

fn credential(id: u64) -> Option<(String, String)> {
    with_store(|s| {
        s.records
            .iter()
            .find(|r| r.id == id)
            .map(|r| (r.username.clone(), r.password.clone()))
    })
}

fn save(host: &str, username: &str, password: &str) {
    with_store(|s| {
        if let Some(r) = s
            .records
            .iter_mut()
            .find(|r| r.host == host && r.username == username)
        {
            r.password = password.to_string();
        } else {
            let id = s.next;
            s.next += 1;
            s.records.push(Record {
                id,
                host: host.to_string(),
                username: username.to_string(),
                password: password.to_string(),
                created: crate::util::now_ms(),
            });
        }
        write_store(s);
    });
}

fn webview(app: &App, tab: Id) -> Option<objc2::rc::Retained<objc2_web_kit::WKWebView>> {
    app.runtime.get(&tab).and_then(|r| r.webview.clone())
}

fn reply(app: &App, tab: Id, value: Value) {
    let Some(wv) = webview(app, tab) else { return };
    let js = format!("window.__atlasPwRecv && window.__atlasPwRecv({value})");
    crate::content::eval_atlas(&wv, &js, |_| {});
}

pub fn on_tab(app: &mut App, tab: Id, payload: Value) {
    let op = payload["op"].as_str().unwrap_or("");
    let req = payload["reqId"].clone();
    match op {
        "query" => {
            let host = host_of(payload["host"].as_str().unwrap_or("")).to_string();
            let items: Vec<Value> = accounts_for(&host)
                .into_iter()
                .map(|(id, username)| json!({ "id": id, "username": username }))
                .collect();
            reply(app, tab, json!({ "reqId": req, "op": "accounts", "items": items }));
        }
        "fill" => {
            let id = payload["id"].as_u64().unwrap_or(u64::MAX);
            if let Some((username, password)) = credential(id) {
                reply(
                    app,
                    tab,
                    json!({ "reqId": req, "op": "credential", "username": username, "password": password }),
                );
            }
        }
        "save" => {
            let host = host_of(payload["host"].as_str().unwrap_or("")).to_string();
            let username = payload["username"].as_str().unwrap_or("");
            let password = payload["password"].as_str().unwrap_or("");
            if !host.is_empty() && !username.is_empty() && !password.is_empty() {
                save(&host, username, password);
            }
        }
        _ => {}
    }
}

pub fn on_ui(app: &mut App, win: Id, t: &str, msg: &Value) -> bool {
    match t {
        "pwCopy" => {
            let id = msg["id"].as_u64().unwrap_or(u64::MAX);
            let field = msg["field"].as_str().unwrap_or("password");
            if let Some((username, password)) = credential(id) {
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
    let host = app
        .active_tab(Some(win))
        .and_then(|t| app.session.tabs.get(&t))
        .map(|t| host_of(&t.url).split(':').next().unwrap_or_default().to_string())
        .unwrap_or_default();
    let items: Vec<Value> = accounts_for(&host)
        .into_iter()
        .map(|(id, username)| json!({ "id": id, "username": username }))
        .collect();
    app.send_to(win, json!({ "type": "passwords", "host": host, "accounts": items }));
    true
}
