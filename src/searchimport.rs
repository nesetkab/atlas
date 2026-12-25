use crate::app::App;
use crate::state::{Folder, Id, Node, Session};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadMarker;
use objc2_foundation::{NSBundle, NSDate, NSDictionary, NSHTTPCookie, NSString};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const MAC_EPOCH: f64 = 978_307_200.0;
const BUNDLE: &str = "com.officecommun.search";
const PENDING: &str = "import-search-sitedata";

fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
}

fn support() -> PathBuf {
    home().join("Library/Application Support/Search")
}

pub fn available() -> bool {
    support().join("session.json").exists() || home().join(format!("Library/HTTPStorages/{BUNDLE}.binarycookies")).exists()
}

#[derive(Default)]
pub struct Summary {
    pub tabs: usize,
    pub history: usize,
    pub cookies: usize,
    pub extensions: usize,
}

const SKIP_EXTENSIONS: [&str; 1] = ["claude4arc"];

fn import_extensions() -> usize {
    let dir = support().join("Extensions");
    let list = std::fs::read(dir.join("installed.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or(Value::Null);
    let mut n = 0;
    for e in list.as_array().into_iter().flatten() {
        let (Some(id), name) = (e["id"].as_str(), e["name"].as_str().unwrap_or("")) else { continue };
        if e["enabled"].as_bool() == Some(false) || SKIP_EXTENSIONS.contains(&name) || !id.chars().all(|c| c.is_ascii_lowercase()) {
            continue;
        }
        let src = dir.join(id);
        if src.join("manifest.json").exists() && crate::extensions::install::import_copy(&src, id) {
            n += 1;
        }
    }
    n
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Cookie {
    pub domain: String,
    pub name: String,
    pub path: String,
    pub value: String,
    pub expires: Option<f64>,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: Option<String>,
}

fn u32_le(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

fn u32_be(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

fn f64_le(b: &[u8], i: usize) -> Option<f64> {
    Some(f64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?))
}

fn cstr(b: &[u8], start: usize) -> Option<String> {
    let rest = b.get(start..)?;
    let end = rest.iter().position(|c| *c == 0)?;
    Some(String::from_utf8_lossy(&rest[..end]).into_owned())
}

fn parse_cookie(c: &[u8]) -> Option<Cookie> {
    let flags = u32_le(c, 8)?;
    let field = |at: usize| u32_le(c, at).and_then(|o| cstr(c, o as usize));
    Some(Cookie {
        domain: field(16)?,
        name: field(20)?,
        path: field(24)?,
        value: field(28)?,
        expires: f64_le(c, 40),
        secure: flags & 1 != 0,
        http_only: flags & 4 != 0,
        same_site: None,
    })
}

pub fn parse_binary_cookies(b: &[u8]) -> Vec<Cookie> {
    let mut out = Vec::new();
    if b.get(0..4) != Some(b"cook") {
        return out;
    }
    let Some(pages) = u32_be(b, 4) else { return out };
    let sizes: Vec<usize> = (0..pages as usize).filter_map(|i| u32_be(b, 8 + i * 4).map(|s| s as usize)).collect();
    let mut at = 8 + pages as usize * 4;
    for size in sizes {
        let Some(page) = b.get(at..at + size) else { break };
        at += size;
        let count = u32_le(page, 4).unwrap_or(0) as usize;
        for k in 0..count {
            let Some(off) = u32_le(page, 8 + k * 4).map(|o| o as usize) else { break };
            let Some(len) = u32_le(page, off).map(|l| l as usize) else { continue };
            if let Some(cookie) = page.get(off..off + len).and_then(parse_cookie) {
                out.push(cookie);
            }
        }
    }
    out
}

fn session_cookies(v: &Value) -> Vec<Cookie> {
    v["cookies"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|c| {
                    Some(Cookie {
                        domain: c["domain"].as_str()?.to_string(),
                        name: c["name"].as_str()?.to_string(),
                        path: c["path"].as_str().unwrap_or("/").to_string(),
                        value: c["value"].as_str()?.to_string(),
                        expires: None,
                        secure: c["secure"].as_bool().unwrap_or(false),
                        http_only: c["httpOnly"].as_bool().unwrap_or(false),
                        same_site: c["sameSite"].as_str().map(String::from),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn ns_cookie(c: &Cookie) -> Option<Retained<NSHTTPCookie>> {
    let mut keys: Vec<Retained<NSString>> = Vec::new();
    let mut vals: Vec<Retained<AnyObject>> = Vec::new();
    let mut put = |k: &str, v: Retained<AnyObject>| {
        keys.push(crate::util::ns(k));
        vals.push(v);
    };
    let s = |x: &str| -> Retained<AnyObject> { Retained::into_super(Retained::into_super(crate::util::ns(x))) };
    put("Domain", s(&c.domain));
    put("Name", s(&c.name));
    put("Path", s(&c.path));
    put("Value", s(&c.value));
    if let Some(t) = c.expires {
        put("Expires", Retained::into_super(Retained::into_super(NSDate::dateWithTimeIntervalSinceReferenceDate(t))));
    }
    if c.secure {
        put("Secure", s("TRUE"));
    }
    if c.http_only {
        put("HttpOnly", s("TRUE"));
    }
    match c.same_site.as_deref() {
        Some("lax") => put("SameSite", s("lax")),
        Some("strict") => put("SameSite", s("strict")),
        _ => {}
    }
    let key_refs: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
    let dict = NSDictionary::from_retained_objects(&key_refs, &vals);
    unsafe { NSHTTPCookie::cookieWithProperties(&dict) }
}

fn import_cookies(mtm: MainThreadMarker) -> usize {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0) - MAC_EPOCH;
    let mut list: Vec<Cookie> = std::fs::read(home().join(format!("Library/HTTPStorages/{BUNDLE}.binarycookies")))
        .map(|b| parse_binary_cookies(&b))
        .unwrap_or_default()
        .into_iter()
        .filter(|c| c.expires.is_none_or(|e| e > now))
        .collect();
    if let Some(v) = std::fs::read(support().join("session-cookies-default.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
        list.extend(session_cookies(&v));
    }
    let store = unsafe { crate::tab::data_store(None, mtm).httpCookieStore() };
    let mut n = 0;
    for c in &list {
        if let Some(cookie) = ns_cookie(c) {
            unsafe { store.setCookie_completionHandler(&cookie, None) };
            n += 1;
        }
    }
    n
}

pub struct Visit {
    pub url: String,
    pub title: String,
    pub count: u64,
    pub last_ms: u64,
}

fn history_entries(v: &Value) -> Vec<Visit> {
    v.as_array()
        .map(|list| {
            list.iter()
                .filter_map(|h| {
                    let url = h["url"].as_str()?.to_string();
                    let last = h["last"].as_f64()?;
                    Some(Visit {
                        url,
                        title: h["title"].as_str().unwrap_or("").to_string(),
                        count: h["count"].as_u64().unwrap_or(1).max(1),
                        last_ms: ((last + MAC_EPOCH) * 1000.0) as u64,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn read_json(name: &str) -> Value {
    std::fs::read(support().join(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

fn known_urls(session: &Session) -> HashSet<String> {
    session.tabs.values().flat_map(|t| [t.url.clone()].into_iter().chain(t.pinned_url.clone())).map(|u| crate::history::bare(&u).to_lowercase()).collect()
}

pub fn import_tabs(session: &mut Session, pins: &Value, folders: &Value, open: &Value) -> usize {
    let mut known = known_urls(session);
    let mut fresh = |session: &mut Session, url: &str, title: &str, pinned: bool| -> Option<Id> {
        let key = crate::history::bare(url).to_lowercase();
        if url.is_empty() || !known.insert(key) {
            return None;
        }
        let id = session.new_tab(url);
        if let Some(t) = session.tabs.get_mut(&id) {
            t.title = title.to_string();
            if pinned {
                t.pinned_url = Some(url.to_string());
            }
        }
        Some(id)
    };
    let mut count = 0;
    let mut nodes: Vec<Node> = Vec::new();
    let folder_list: Vec<&Value> = folders.as_object().map(|o| o.values().flat_map(|v| v.as_array().into_iter().flatten()).collect()).unwrap_or_default();
    let pin_list: Vec<&Value> = pins.as_object().map(|o| o.values().flat_map(|v| v.as_array().into_iter().flatten()).collect()).unwrap_or_default();
    let mut placed: HashSet<String> = HashSet::new();
    for p in &pin_list {
        let folder = p["folder"].as_str().map(String::from);
        match folder {
            Some(f) if folder_list.iter().any(|x| x["id"].as_str() == Some(&f)) => {
                if !placed.insert(f.clone()) {
                    continue;
                }
                let info = folder_list.iter().find(|x| x["id"].as_str() == Some(&f));
                let mut children = Vec::new();
                for q in pin_list.iter().filter(|q| q["folder"].as_str() == Some(&f)) {
                    if let Some(id) = fresh(session, q["home"].as_str().unwrap_or(""), q["title"].as_str().unwrap_or(""), true) {
                        children.push(Node::Tab { id });
                        count += 1;
                    }
                }
                if !children.is_empty() {
                    let id = session.alloc_id();
                    let name = info.and_then(|x| x["name"].as_str()).unwrap_or("Folder").to_string();
                    let open = !info.and_then(|x| x["collapsed"].as_bool()).unwrap_or(false);
                    nodes.push(Node::Folder(Folder { id, name, open, children, ..Default::default() }));
                }
            }
            _ => {
                if let Some(id) = fresh(session, p["home"].as_str().unwrap_or(""), p["title"].as_str().unwrap_or(""), true) {
                    nodes.push(Node::Tab { id });
                    count += 1;
                }
            }
        }
    }
    let mut loose = Vec::new();
    for t in open["tabs"].as_array().into_iter().flatten() {
        if t["pinID"].as_str().is_some() || t["listed"].as_bool() == Some(false) {
            continue;
        }
        if let Some(id) = fresh(session, t["url"].as_str().unwrap_or(""), t["title"].as_str().unwrap_or(""), false) {
            loose.push(id);
            count += 1;
        }
    }
    let target = session.main_space();
    if let Some(space) = session.space_mut(target) {
        space.pinned.extend(nodes);
        space.unpinned.extend(loose);
    }
    count
}

pub fn import(app: &mut App) -> Result<Summary, String> {
    if !available() {
        return Err("Search isn't installed or has no data".into());
    }
    let tabs = import_tabs(&mut app.session, &read_json("pins.json"), &read_json("pin-folders.json"), &read_json("session.json"));
    let history = crate::history::import(&history_entries(&read_json("history.json")));
    let cookies = import_cookies(app.mtm);
    let extensions = import_extensions();
    let src = home().join(format!("Library/WebKit/{BUNDLE}/WebsiteData/Default"));
    if src.join("salt").exists() {
        let _ = std::fs::write(crate::util::data_dir().join(PENDING), src.to_string_lossy().as_bytes());
    }
    app.mark_full();
    Ok(Summary { tabs, history, cookies, extensions })
}

pub fn run(app: &mut App) -> String {
    match import(app) {
        Ok(s) => format!(
            "Imported {} tabs, {} history items, {} cookies and {} extensions. Restart Atlas to finish bringing over site logins.",
            s.tabs, s.history, s.cookies, s.extensions
        ),
        Err(e) => e,
    }
}

pub fn command(app: &mut App, win: Option<Id>, name: &str) -> bool {
    if name != "importSearch" {
        return false;
    }
    let text = run(app);
    if let Some(w) = win.or(app.target_window()) {
        crate::hud::toast(app, w, &text);
    }
    true
}

fn webkit_name() -> String {
    NSBundle::mainBundle()
        .bundleIdentifier()
        .map(|s| s.to_string())
        .or_else(|| std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())))
        .unwrap_or_else(|| "atlas".into())
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut digest = [0u8; 32];
    unsafe { CC_SHA256(data.as_ptr().cast(), data.len() as u32, digest.as_mut_ptr()) };
    digest
}

unsafe extern "C" {
    fn CC_SHA256(data: *const std::ffi::c_void, len: u32, md: *mut u8) -> *mut u8;
}

fn base64url(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 2);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| acc | (*b as u32) << (16 - 8 * i));
        for k in 0..chunk.len() + 1 {
            out.push(ABC[(n >> (18 - 6 * k) & 63) as usize] as char);
        }
    }
    out
}

fn hash_origin(origin: &str, salt: &[u8]) -> String {
    let mut data = origin.as_bytes().to_vec();
    data.extend_from_slice(salt);
    let mut digest = [0u8; 32];
    unsafe { CC_SHA256(data.as_ptr().cast(), data.len() as u32, digest.as_mut_ptr()) };
    base64url(&digest)
}

fn read_str(b: &[u8], i: &mut usize) -> Option<String> {
    let n = u32_le(b, *i)? as usize;
    let latin = *b.get(*i + 4)? == 1;
    *i += 5;
    let s = if latin {
        let raw = b.get(*i..*i + n)?;
        *i += n;
        raw.iter().map(|c| *c as char).collect()
    } else {
        let raw = b.get(*i..*i + 2 * n)?;
        *i += 2 * n;
        String::from_utf16_lossy(&raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
    };
    Some(s)
}

fn read_origin(b: &[u8], i: &mut usize) -> Option<String> {
    let scheme = read_str(b, i)?;
    let host = read_str(b, i)?;
    let has_port = *b.get(*i)? != 0;
    *i += 1;
    let port = if has_port {
        let p = u16::from_le_bytes(b.get(*i..*i + 2)?.try_into().ok()?);
        *i += 2;
        format!(":{p}")
    } else {
        String::new()
    };
    Some(format!("{scheme}://{host}{port}"))
}

pub fn parse_origin_file(b: &[u8]) -> Option<(String, String)> {
    let mut i = 0;
    let top = read_origin(b, &mut i)?;
    let client = read_origin(b, &mut i)?;
    (i == b.len()).then_some((top, client))
}

pub fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &dest)?;
        } else {
            std::fs::copy(entry.path(), dest)?;
        }
    }
    Ok(())
}

pub fn merge_site_data(src: &Path, dst: &Path) -> usize {
    let Ok(src_salt) = std::fs::read(src.join("salt")) else { return 0 };
    let _ = std::fs::create_dir_all(dst);
    let dst_salt = match std::fs::read(dst.join("salt")) {
        Ok(s) => s,
        Err(_) => {
            if std::fs::write(dst.join("salt"), &src_salt).is_err() {
                return 0;
            }
            src_salt.clone()
        }
    };
    let mut merged = 0;
    let Ok(tops) = std::fs::read_dir(src) else { return 0 };
    for top in tops.flatten().filter(|e| e.path().is_dir()) {
        let Ok(clients) = std::fs::read_dir(top.path()) else { continue };
        for client in clients.flatten().filter(|e| e.path().is_dir()) {
            let Some((t, c)) = std::fs::read(client.path().join("origin")).ok().and_then(|b| parse_origin_file(&b)) else { continue };
            if hash_origin(&t, &src_salt) != top.file_name().to_string_lossy() || hash_origin(&c, &src_salt) != client.file_name().to_string_lossy() {
                continue;
            }
            let dest = dst.join(hash_origin(&t, &dst_salt)).join(hash_origin(&c, &dst_salt));
            if dest.exists() {
                continue;
            }
            if copy_dir(&client.path(), &dest).is_ok() {
                merged += 1;
            } else {
                let _ = std::fs::remove_dir_all(&dest);
            }
        }
    }
    merged
}

pub fn finish_pending() {
    let marker = crate::util::data_dir().join(PENDING);
    let Ok(src) = std::fs::read_to_string(&marker) else { return };
    let _ = std::fs::remove_file(&marker);
    let dst = home().join(format!("Library/WebKit/{}/WebsiteData/Default", webkit_name()));
    let n = merge_site_data(Path::new(src.trim()), &dst);
    eprintln!("import: merged site data for {n} origins");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie_record(domain: &str, name: &str, path: &str, value: &str, flags: u32, expires: f64) -> Vec<u8> {
        let header = 56usize;
        let mut strings = Vec::new();
        let mut offsets = Vec::new();
        for s in [domain, name, path, value] {
            offsets.push((header + strings.len()) as u32);
            strings.extend_from_slice(s.as_bytes());
            strings.push(0);
        }
        let size = (header + strings.len()) as u32;
        let mut c = Vec::new();
        c.extend_from_slice(&size.to_le_bytes());
        c.extend_from_slice(&1u32.to_le_bytes());
        c.extend_from_slice(&flags.to_le_bytes());
        c.extend_from_slice(&0u32.to_le_bytes());
        for o in offsets {
            c.extend_from_slice(&o.to_le_bytes());
        }
        c.extend_from_slice(&0u64.to_le_bytes());
        c.extend_from_slice(&expires.to_le_bytes());
        c.extend_from_slice(&0f64.to_le_bytes());
        c.extend_from_slice(&strings);
        c
    }

    #[test]
    fn parses_binary_cookies() {
        let a = cookie_record(".example.com", "sid", "/", "abc", 5, 900_000_000.0);
        let b = cookie_record("example.org", "pref", "/x", "1", 0, 800_000_000.0);
        let mut page = Vec::new();
        page.extend_from_slice(&0x100u32.to_be_bytes());
        page.extend_from_slice(&2u32.to_le_bytes());
        let base = 4 + 4 + 8 + 4;
        page.extend_from_slice(&(base as u32).to_le_bytes());
        page.extend_from_slice(&((base + a.len()) as u32).to_le_bytes());
        page.extend_from_slice(&0u32.to_le_bytes());
        page.extend_from_slice(&a);
        page.extend_from_slice(&b);
        let mut file = b"cook".to_vec();
        file.extend_from_slice(&1u32.to_be_bytes());
        file.extend_from_slice(&(page.len() as u32).to_be_bytes());
        file.extend_from_slice(&page);
        let list = parse_binary_cookies(&file);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].domain, ".example.com");
        assert_eq!(list[0].value, "abc");
        assert!(list[0].secure && list[0].http_only);
        assert_eq!(list[0].expires, Some(900_000_000.0));
        assert_eq!(list[1].path, "/x");
        assert!(!list[1].secure);
    }

    #[test]
    fn parses_origin_files() {
        let mut b = Vec::new();
        for (scheme, host, port) in [("https", "www.wikipedia.org", None), ("http", "localhost", Some(3000u16))] {
            for s in [scheme, host] {
                b.extend_from_slice(&(s.len() as u32).to_le_bytes());
                b.push(1);
                b.extend_from_slice(s.as_bytes());
            }
            match port {
                Some(p) => {
                    b.push(1);
                    b.extend_from_slice(&p.to_le_bytes());
                }
                None => b.push(0),
            }
        }
        assert_eq!(parse_origin_file(&b), Some(("https://www.wikipedia.org".into(), "http://localhost:3000".into())));
    }

    #[test]
    fn hashes_like_webkit() {
        let salt = [0xe2, 0xbd, 0xd7, 0x4b, 0x38, 0xc0, 0x57, 0xa5];
        assert_eq!(hash_origin("https://www.wikipedia.org", &salt), "2lFaY-uDR0AqpCmhz7V60dEqYJ8BpMaIf6pCAMrkI78");
    }

    #[test]
    fn imports_pins_folders_and_tabs_once() {
        let mut s = Session::load_from_bytes(b"{}");
        let pins = serde_json::json!({ "sp": [
            { "id": "a", "home": "https://a.com/", "title": "A", "folder": null },
            { "id": "b", "home": "https://b.com/", "title": "B", "folder": "f" },
            { "id": "c", "home": "https://c.com/", "title": "C", "folder": "f" }
        ]});
        let folders = serde_json::json!({ "sp": [{ "id": "f", "name": "Work", "collapsed": true }] });
        let open = serde_json::json!({ "tabs": [
            { "url": "https://a.com/", "title": "A", "pinID": "a" },
            { "url": "https://d.com/", "title": "D" },
            { "url": "https://d.com/", "title": "D again" }
        ]});
        assert_eq!(import_tabs(&mut s, &pins, &folders, &open), 4);
        assert_eq!(import_tabs(&mut s, &pins, &folders, &open), 0);
        let space = s.space(s.main_space()).unwrap();
        assert_eq!(space.unpinned.len(), 1);
        assert!(space.pinned.iter().any(|n| matches!(n, Node::Folder(f) if f.name == "Work" && !f.open && f.children.len() == 2)));
    }
}
