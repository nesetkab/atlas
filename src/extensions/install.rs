use super::{activate, add_record, arg_id, controller, ensure_controller, error_text, extensions_dir, mtm, prompts, record, store_id, ui, with, Record};
use crate::app::{dispatch, App, Event};
use crate::state::Id;
use crate::util::{ns, nsurl};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel};
use objc2_foundation::{NSData, NSError, NSHTTPURLResponse, NSURLRequest, NSURLResponse, NSURLSession, NSURL};
use objc2_web_kit::WKWebExtension;
use serde_json::Value;
use crate::util::on_main;
use std::path::{Path, PathBuf};


pub fn crx_to_zip(b: &[u8]) -> Option<&[u8]> {
    if b.starts_with(b"PK\x03\x04") {
        return Some(b);
    }
    if b.len() < 16 || &b[0..4] != b"Cr24" {
        return None;
    }
    let word = |at: usize| b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize);
    let start = match word(4)? {
        2 => 16 + word(8)? + word(12)?,
        3 => 12 + word(8)?,
        _ => return None,
    };
    b.get(start..).filter(|z| z.starts_with(b"PK"))
}

pub fn chrome_id(key: &str) -> Option<String> {
    let der = NSData::initWithBase64EncodedString_options(NSData::alloc(), &ns(key.trim()), objc2_foundation::NSDataBase64DecodingOptions::IgnoreUnknownCharacters)?.to_vec();
    let digest = crate::searchimport::sha256(&der);
    Some(digest[..16].iter().flat_map(|b| [b >> 4, b & 0xf]).map(|n| (b'a' + n) as char).collect())
}

fn manifest_key(dir: &str) -> Option<String> {
    let text = std::fs::read_to_string(Path::new(dir).join("manifest.json")).ok()?;
    let manifest: Value = serde_json::from_str(&text).ok()?;
    manifest["key"].as_str().map(String::from)
}

fn unpacked_id(path: &str) -> String {
    if let Some(id) = manifest_key(path).as_deref().and_then(chrome_id) {
        return id;
    }
    unpacked_hash(path)
}

fn unpacked_hash(path: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut out = String::with_capacity(32);
    for seed in 0..2u8 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        seed.hash(&mut h);
        path.hash(&mut h);
        let v = h.finish();
        for i in 0..16 {
            out.push((b'a' + ((v >> (i * 4)) & 0xf) as u8) as char);
        }
    }
    out
}

pub fn load_unpacked(app: &mut App, win: Option<Id>, path: Option<&str>) {
    if let Some(p) = path {
        install_dir(PathBuf::from(p), "unpacked".into(), unpacked_id(p), true);
        return;
    }
    let panel = NSOpenPanel::openPanel(mtm());
    panel.setCanChooseDirectories(true);
    panel.setCanChooseFiles(false);
    panel.setAllowsMultipleSelection(false);
    panel.setPrompt(Some(&ns("Load Extension")));
    panel.setMessage(Some(&ns("Choose an unpacked extension folder (the one containing manifest.json).")));
    let p = panel.clone();
    let block = RcBlock::new(move |r: NSModalResponse| {
        if r != NSModalResponseOK {
            return;
        }
        let Some(dir) = p.URL().and_then(|u| u.path()).map(|s| s.to_string()) else { return };
        let id = unpacked_id(&dir);
        install_dir(PathBuf::from(&dir), "unpacked".into(), id, false);
    });
    match win.and_then(|w| app.window(w)).map(|w| w.window.clone()) {
        Some(window) => panel.beginSheetModalForWindow_completionHandler(&window, &block),
        None => panel.beginWithCompletionHandler(&block),
    }
}

pub fn from_store(app: &mut App, win: Option<Id>, arg: &Value) {
    let active = win.and_then(|w| app.active_tab(Some(w))).and_then(|t| app.session.tabs.get(&t)).map(|t| t.url.clone());
    let id = arg_id(arg).or_else(|| active.as_deref().and_then(store_id));
    let trust = arg["trust"].as_bool().unwrap_or(false);
    let Some(id) = id else {
        ui::toast("Open an extension in the Chrome Web Store first");
        return;
    };
    if record(&id).is_some() {
        ui::toast("This extension is already in Atlas");
        return;
    }
    if !with(|s| s.installing.insert(id.clone())) {
        return;
    }
    ui::toast("Downloading extension…");
    ui::schedule_push();
    download(id, trust);
}

fn fail(id: String, message: String) {
    eprintln!("[extensions] install {id} failed: {message}");
    with(|s| s.installing.remove(&id));
    ui::toast(&message);
    ui::schedule_push();
}

pub fn prodversion(now_ms: u64) -> String {
    let major = 143 + now_ms.saturating_sub(1_764_633_600_000) / 2_419_200_000;
    format!("{major}.0.0.0")
}

fn download(id: String, trust: bool) {
    let version = prodversion(crate::util::now_ms());
    let url = format!(
        "https://clients2.google.com/service/update2/crx?response=redirect&prodversion={version}&acceptformat=crx2,crx3&x=id%3D{id}%26uc"
    );
    let Some(u) = nsurl(&url) else { return };
    let request = NSURLRequest::requestWithURL(&u);
    let handler = RcBlock::new(move |data: *mut NSData, resp: *mut NSURLResponse, err: *mut NSError| {
        let id = id.clone();
        let status = unsafe { resp.as_ref() }.and_then(|r| r.downcast_ref::<NSHTTPURLResponse>()).map(|r| r.statusCode()).unwrap_or(0);
        let result = match unsafe { data.as_ref() } {
            Some(d) if err.is_null() && status == 200 => unpack(&id, &d.to_vec()),
            _ if !err.is_null() => Err(error_text(err)),
            _ => Err("This extension isn’t available to download".into()),
        };
        on_main(Box::new(move || match result {
            Ok(dir) => dispatch(Event::Async(Box::new(move |_app| {
                with(|s| s.installing.remove(&id));
                install_dir(dir, "store".into(), id, trust);
            }))),
            Err(e) => fail(id, e),
        }));
    });
    let session = NSURLSession::sharedSession();
    let task = unsafe { session.dataTaskWithRequest_completionHandler(&request, &handler) };
    task.resume();
}

fn unpack(id: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    unpack_to(id, bytes, extensions_dir().join(id))
}

fn unpack_to(id: &str, bytes: &[u8], dest: PathBuf) -> Result<PathBuf, String> {
    let zip = crx_to_zip(bytes).ok_or("The download wasn’t a valid extension package")?;
    let root = extensions_dir();
    let tmp = root.join(format!(".{id}.zip"));
    std::fs::write(&tmp, zip).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let status = std::process::Command::new("/usr/bin/ditto").arg("-x").arg("-k").arg(&tmp).arg(&dest).status();
    let _ = std::fs::remove_file(&tmp);
    match status {
        Ok(s) if s.success() && dest.join("manifest.json").exists() => Ok(dest),
        _ => {
            let _ = std::fs::remove_dir_all(&dest);
            Err("Couldn’t unpack the extension".into())
        }
    }
}

pub fn newer(candidate: &str, current: &str) -> bool {
    let parts = |v: &str| v.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (a, b) = (parts(candidate), parts(current));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

fn update_attr(xml: &str, name: &str) -> Option<String> {
    let tag = &xml[xml.find("<updatecheck")?..];
    let tag = &tag[..tag.find('>')?];
    let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    Some(tag[at..at + tag[at..].find('"')?].replace("&amp;", "&"))
}

pub fn check_updates() {
    for rec in super::records().into_iter().filter(|r| r.source == "store" && r.enabled) {
        check_one(rec.id, rec.version, rec.held);
    }
    crate::hud::after(24.0 * 3600.0, check_updates);
}

fn fetch_bytes(url: &str, done: impl Fn(Option<Vec<u8>>) + 'static) {
    let Some(u) = nsurl(url) else { return };
    let request = NSURLRequest::requestWithURL(&u);
    let handler = RcBlock::new(move |data: *mut NSData, resp: *mut NSURLResponse, err: *mut NSError| {
        let ok = unsafe { resp.as_ref() }.and_then(|r| r.downcast_ref::<NSHTTPURLResponse>()).is_some_and(|r| r.statusCode() == 200);
        done(unsafe { data.as_ref() }.filter(|_| ok && err.is_null()).map(|d| d.to_vec()));
    });
    unsafe { NSURLSession::sharedSession().dataTaskWithRequest_completionHandler(&request, &handler) }.resume();
}

fn check_one(id: String, version: String, held: String) {
    let chrome = prodversion(crate::util::now_ms());
    let url = format!("https://clients2.google.com/service/update2/crx?response=updatecheck&acceptformat=crx2,crx3&prodversion={chrome}&x=id%3D{id}%26v%3D{version}%26uc");
    fetch_bytes(&url, move |body| {
        let Some(xml) = body.map(|b| String::from_utf8_lossy(&b).into_owned()) else { return };
        let (Some(latest), Some(codebase)) = (update_attr(&xml, "version"), update_attr(&xml, "codebase")) else { return };
        if update_attr(&xml, "status").as_deref() != Some("ok") || !newer(&latest, &version) || latest == held {
            return;
        }
        let id = id.clone();
        fetch_bytes(&codebase, move |crx| {
            let Some(crx) = crx else { return };
            let staged = extensions_dir().join(format!(".{id}.update"));
            let _ = std::fs::remove_dir_all(&staged);
            if unpack_to(&id, &crx, staged.clone()).is_err() {
                return;
            }
            let (id, latest) = (id.clone(), latest.clone());
            on_main(Box::new(move || swap(&id, &staged, &latest)));
        });
    });
}

fn swap(id: &str, staged: &Path, version: &str) {
    let Some(rec) = record(id) else { return };
    let dest = PathBuf::from(&rec.path);
    if !dest.starts_with(extensions_dir()) {
        let _ = std::fs::remove_dir_all(staged);
        return;
    }
    let backup = extensions_dir().join(format!(".{id}.previous"));
    let _ = std::fs::remove_dir_all(&backup);
    super::unload(id);
    if std::fs::rename(&dest, &backup).is_err() || std::fs::rename(staged, &dest).is_err() {
        let _ = std::fs::rename(&backup, &dest);
        let _ = std::fs::remove_dir_all(staged);
        super::load(id, None);
        return;
    }
    let new = version.to_string();
    super::update_record(id, |r| r.version = new.clone());
    let (id, old) = (id.to_string(), rec.version);
    let key = id.clone();
    super::load(
        &key,
        Some(Box::new(move |result| {
            let (id, dest, backup, old, new) = (id.clone(), dest.clone(), backup.clone(), old.clone(), new.clone());
            crate::hud::after(8.0, move || settle(&id, &dest, &backup, &old, &new, result.is_ok()));
        })),
    );
}

fn settle(id: &str, dest: &Path, backup: &Path, old: &str, new: &str, loaded: bool) {
    if record(id).is_none() || (loaded && !super::background_failed(id)) {
        let _ = std::fs::remove_dir_all(backup);
        eprintln!("[extensions] updated {id} to {new}");
        return;
    }
    eprintln!("[extensions] {id} {new} didn’t start, keeping {old}");
    super::unload(id);
    let _ = std::fs::remove_dir_all(dest);
    if std::fs::rename(backup, dest).is_err() {
        return;
    }
    let (old, new) = (old.to_string(), new.to_string());
    super::update_record(id, |r| {
        r.version = old;
        r.held = new;
    });
    super::load(id, None);
}

fn discard(dir: &Path, source: &str) {
    if source == "store" && dir.starts_with(extensions_dir()) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

pub fn import_copy(src: &Path, id: &str) -> bool {
    if record(id).is_some() || with(|s| s.installing.contains(id)) {
        return false;
    }
    let dest = extensions_dir().join(id);
    if crate::searchimport::copy_dir(src, &dest).is_err() {
        let _ = std::fs::remove_dir_all(&dest);
        return false;
    }
    install_dir(dest, "store".into(), id.to_string(), true);
    true
}

fn install_dir(dir: PathBuf, source: String, id: String, trust: bool) {
    if record(&id).is_some() {
        ui::toast("This extension is already in Atlas");
        return;
    }
    let url = NSURL::fileURLWithPath_isDirectory(&ns(&dir.to_string_lossy()), true);
    let block = RcBlock::new(move |ext: *mut WKWebExtension, err: *mut NSError| {
        let Some(ext) = (unsafe { Retained::retain(ext) }) else {
            discard(&dir, &source);
            fail(id.clone(), format!("Couldn’t load extension: {}", error_text(err)));
            return;
        };
        let name = unsafe { ext.displayName() }.map(|s| s.to_string()).unwrap_or_else(|| "Extension".into());
        let (perms, pats) = prompts::requested(&ext);
        let rec = Record {
            id: id.clone(),
            path: dir.to_string_lossy().into_owned(),
            source: source.clone(),
            name: name.clone(),
            enabled: true,
            pinned: true,
            granted: perms.clone(),
            granted_patterns: pats.clone(),
            ..Default::default()
        };
        if trust {
            finish(rec, &ext);
            return;
        }
        let (dir, source, ext2) = (dir.clone(), source.clone(), ext.clone());
        prompts::ask(
            &format!("Add “{name}” to Atlas?"),
            &prompts::summary(&perms, &pats),
            "Add Extension",
            "Cancel",
            prompts::extension_icon(&ext),
            move |answer| {
                if answer == Some(true) {
                    finish(rec.clone(), &ext2);
                } else {
                    discard(&dir, &source);
                    ui::schedule_push();
                }
            },
        );
    });
    unsafe { WKWebExtension::extensionWithResourceBaseURL_completionHandler(&url, &block, mtm()) };
}

fn finish(rec: Record, ext: &WKWebExtension) {
    let id = rec.id.clone();
    let name = rec.name.clone();
    add_record(rec);
    let fresh = controller().is_none();
    ensure_controller();
    if fresh {
        dispatch(Event::Async(Box::new(|app| {
            let loaded: Vec<Id> = app.runtime.iter().filter(|(_, r)| r.webview.is_some()).map(|(id, _)| *id).collect();
            for t in loaded {
                app.unload_tab(t);
            }
            app.mark_full();
        })));
    }
    match activate(&id, ext) {
        Ok(()) => ui::toast(&format!("Added {name}")),
        Err(e) => ui::toast(&format!("{name} couldn’t start: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_update_xml() {
        assert!(newer("1.17.0", "1.16.0"));
        assert!(newer("5.0.219", "5.0.218"));
        assert!(!newer("1.16.0", "1.16.0"));
        assert!(!newer("1.9", "1.10"));
        let xml = r#"<gupdate><app appid="x" status="ok"><updatecheck codebase="https://example.com/x.crx?a=1&amp;b=2" fp="1" hash="" size="9" status="ok" version="2.0.1"/></app></gupdate>"#;
        assert_eq!(update_attr(xml, "version").as_deref(), Some("2.0.1"));
        assert_eq!(update_attr(xml, "codebase").as_deref(), Some("https://example.com/x.crx?a=1&b=2"));
        assert_eq!(update_attr(xml, "status").as_deref(), Some("ok"));
        assert_eq!(prodversion(0), "143.0.0.0");
        assert_eq!(prodversion(1_764_633_600_000 + 13 * 2_419_200_000), "156.0.0.0");
    }

    #[test]
    fn chrome_ids() {
        let key = "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAtVt9tTARyz+OoLW9OAZRFWdqNcTTaFGqNd84PFLq0N+HpDEjRc5RHzeBkw1rjSCPL6Wvlm48MgtWSDCWwBtsmvYhCsbAodaEyRBngPGcRYN0j/BK3iaQT9CQu/EuVugSaIehizrp5JdEAyV9FUjlm3N72KnZngxnt6/07/zwI1uSTUgWrUYwgKjStS9UVNGqlGT6TFde25Q1RyysU8AtbW003QqbqsgAhXI+WQ8+OE3F26nQp4aNYk7LUn0iXhRHjKpSaJo3xbC9gHxgzGlkiVpafHdmC5sxH9DVSN45OqaxXTPtzTakoWwkVFl+MKn16t6tzzSoWRZNddyY7CPInwIDAQAB";
        assert_eq!(chrome_id(key).as_deref(), Some("bfbcdjkeonepklbmjjghoddpahhhnimp"));
    }

    #[test]
    fn strips_crx_headers() {
        let mut v3 = b"Cr24".to_vec();
        v3.extend(3u32.to_le_bytes());
        v3.extend(4u32.to_le_bytes());
        v3.extend([9, 9, 9, 9]);
        v3.extend(b"PK\x03\x04rest");
        assert_eq!(crx_to_zip(&v3), Some(&b"PK\x03\x04rest"[..]));
        let mut v2 = b"Cr24".to_vec();
        v2.extend(2u32.to_le_bytes());
        v2.extend(2u32.to_le_bytes());
        v2.extend(1u32.to_le_bytes());
        v2.extend([1, 1, 2]);
        v2.extend(b"PK\x03\x04z");
        assert_eq!(crx_to_zip(&v2), Some(&b"PK\x03\x04z"[..]));
        assert_eq!(crx_to_zip(b"PK\x03\x04plain"), Some(&b"PK\x03\x04plain"[..]));
        assert_eq!(crx_to_zip(b"nope"), None);
        let id = unpacked_id("/tmp/x");
        assert_eq!(id.len(), 32);
        assert!(id.bytes().all(|b| (b'a'..=b'p').contains(&b)));
        assert_eq!(id, unpacked_id("/tmp/x"));
    }
}
