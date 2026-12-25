use crate::app::{dispatch, Event};
use crate::util::now_ms;
use block2::DynBlock;
use objc2::rc::Retained;
use objc2::Message;
use objc2_foundation::NSProgressReporting;

use objc2_foundation::{NSError, NSString, NSURL};
use objc2_web_kit::WKDownload;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub id: u64,
    pub filename: String,
    pub path: String,
    pub source: String,
    pub progress: f64,
    pub state: String,
    pub started: u64,
    #[serde(default, skip_deserializing)]
    pub missing: bool,
    #[serde(skip)]
    handle: Option<Retained<WKDownload>>,
    #[serde(skip)]
    private: bool,
}

thread_local! {
    static ITEMS: RefCell<Vec<DownloadItem>> = RefCell::new(load());
    static NEXT: std::cell::Cell<u64> = std::cell::Cell::new(ITEMS.with(|i| i.borrow().iter().map(|d| d.id).max().unwrap_or(0)) + 1);
}

fn store_path() -> PathBuf {
    crate::util::data_dir().join("downloads.json")
}

fn load() -> Vec<DownloadItem> {
    std::fs::read(store_path())
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<DownloadItem>>(&b).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d.state == "done" || d.state == "failed" || d.state == "cancelled")
        .collect()
}

fn persist() {
    let items: Vec<DownloadItem> = ITEMS.with(|i| i.borrow().iter().filter(|d| d.handle.is_none() && !d.private).take(200).cloned().collect());
    if let Ok(json) = serde_json::to_vec(&items) {
        let _ = std::fs::write(store_path(), json);
    }
}

fn ptr(d: &WKDownload) -> *const WKDownload {
    d as *const WKDownload
}

pub fn begin(download: &WKDownload) {
    unsafe { download.setDelegate(Some(&*crate::tab::download_delegate())) };
    let source = unsafe { download.originalRequest().and_then(|r| r.URL()) };
    let private = unsafe { download.webView() }.is_some_and(|wv| unsafe { !wv.configuration().websiteDataStore().isPersistent() });
    let id = NEXT.with(|n| {
        let v = n.get();
        n.set(v + 1);
        v
    });
    ITEMS.with(|items| {
        items.borrow_mut().insert(
            0,
            DownloadItem {
                id,
                filename: String::new(),
                path: String::new(),
                source: crate::util::url_string(source),
                progress: 0.0,
                state: "starting".into(),
                started: now_ms(),
                missing: false,
                handle: Some(download.retain()),
                private,
            },
        )
    });
}

fn downloads_dir() -> PathBuf {
    crate::util::user_home().join("Downloads")
}

fn unique_path(name: &str) -> PathBuf {
    let dir = downloads_dir();
    let _ = std::fs::create_dir_all(&dir);
    let clean: String = name.chars().map(|c| if c == '/' || c == ':' { '_' } else { c }).collect();
    let clean = if clean.trim().is_empty() { "download".to_string() } else { clean };
    let candidate = dir.join(&clean);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, ext) = match clean.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (clean.clone(), String::new()),
    };
    (1..)
        .map(|i| dir.join(format!("{stem} ({i}){ext}")))
        .find(|p| !p.exists())
        .unwrap()
}

thread_local! {
    static ASK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LAST_DIR: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

pub fn set_ask(on: bool) {
    ASK.set(on);
}

pub fn decide_destination(download: &WKDownload, filename: &NSString, handler: &DynBlock<dyn Fn(*mut NSURL)>) {
    if ASK.get() && !crate::dev::background() {
        ask_destination(download, filename.to_string(), handler.copy());
        return;
    }
    let path = unique_path(&filename.to_string());
    start(download, path, handler);
}

fn ask_destination(download: &WKDownload, name: String, handler: block2::RcBlock<dyn Fn(*mut NSURL)>) {
    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    let panel = objc2_app_kit::NSSavePanel::savePanel(mtm);
    panel.setNameFieldStringValue(&crate::util::ns(&name));
    let dir = LAST_DIR.with(|d| d.borrow().clone()).unwrap_or_else(downloads_dir);
    panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&crate::util::ns(&dir.to_string_lossy()))));
    panel.setCanCreateDirectories(true);
    let p = panel.clone();
    let window = unsafe { download.webView() }.and_then(|wv| wv.window());
    let download = download.retain();
    let done = block2::RcBlock::new(move |resp: isize| {
        let chosen = (resp == objc2_app_kit::NSModalResponseOK).then(|| p.URL().and_then(|u| u.path())).flatten();
        match chosen {
            Some(path) => {
                let path = PathBuf::from(path.to_string());
                LAST_DIR.with(|d| *d.borrow_mut() = path.parent().map(PathBuf::from));
                let _ = std::fs::remove_file(&path);
                start(&download, path, &handler);
            }
            None => handler.call((std::ptr::null_mut(),)),
        }
    });
    match window {
        Some(w) => panel.beginSheetModalForWindow_completionHandler(&w, &done),
        None => panel.beginWithCompletionHandler(&done),
    }
}

fn start(download: &WKDownload, path: PathBuf, handler: &DynBlock<dyn Fn(*mut NSURL)>) {
    let url = NSURL::fileURLWithPath(&crate::util::ns(&path.to_string_lossy()));
    ITEMS.with(|items| {
        if let Some(item) = items.borrow_mut().iter_mut().find(|i| i.handle.as_ref().is_some_and(|h| ptr(h) == ptr(download))) {
            item.filename = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
            item.path = path.to_string_lossy().to_string();
            item.state = "downloading".into();
        }
    });
    handler.call((Retained::as_ptr(&url) as *mut NSURL,));
    dispatch(Event::DownloadsChanged);
    if let Some(name) = path.file_name() {
        notify(format!("Downloading {}", name.to_string_lossy()));
    }
}

fn notify(text: String) {
    dispatch(Event::Async(Box::new(move |app| {
        let win = app.windows.iter().find(|w| w.is_key()).or(app.windows.first()).map(|w| w.id);
        if let Some(win) = win {
            crate::hud::toast(app, win, &text);
        }
    })));
}

fn set_state(download: &WKDownload, state: &str) -> Option<String> {
    let name = ITEMS.with(|items| {
        let mut items = items.borrow_mut();
        let item = items.iter_mut().find(|i| i.handle.as_ref().is_some_and(|h| ptr(h) == ptr(download)))?;
        item.state = state.into();
        if state == "done" {
            item.progress = 1.0;
        }
        item.handle = None;
        if state != "done" && !item.path.is_empty() {
            let _ = std::fs::remove_file(&item.path);
        }
        Some(item.filename.clone())
    });
    persist();
    dispatch(Event::DownloadsChanged);
    name
}

pub fn finished(download: &WKDownload) {
    let path = ITEMS.with(|items| items.borrow().iter().find(|i| i.handle.as_ref().is_some_and(|h| ptr(h) == ptr(download))).map(|i| i.path.clone()));
    if let Some(name) = set_state(download, "done") {
        notify(format!("Downloaded {name}"));
        if let Some(path) = path.as_ref().filter(|p| !p.is_empty()) {
            crate::notify::download_done(&name, path);
        }
        if let Some(path) = path.filter(|p| !p.is_empty()) {
            dispatch(Event::Async(Box::new(move |app| crate::docedit::offer(app, &path))));
        }
    }
}

pub fn failed(download: &WKDownload, error: &NSError) {
    if error.code() == -999 {
        set_state(download, "cancelled");
        return;
    }
    if let Some(name) = set_state(download, "failed") {
        notify(format!("Download failed: {name}"));
    }
}

pub fn poll_progress() -> bool {
    ITEMS.with(|items| {
        let mut changed = false;
        for item in items.borrow_mut().iter_mut() {
            if let Some(h) = &item.handle {
                let p = h.progress().fractionCompleted();
                if (p - item.progress).abs() > 0.005 {
                    item.progress = p;
                    changed = true;
                }
            }
        }
        changed
    })
}

pub fn active() -> bool {
    ITEMS.with(|items| items.borrow().iter().any(|i| i.handle.is_some()))
}

pub fn sync_badge(mtm: objc2::MainThreadMarker) {
    if crate::dev::background() {
        return;
    }
    let n = ITEMS.with(|items| items.borrow().iter().filter(|i| i.handle.is_some() && !i.private).count());
    let label = (n > 0).then(|| crate::util::ns(&n.to_string()));
    objc2_app_kit::NSApplication::sharedApplication(mtm).dockTile().setBadgeLabel(label.as_deref());
}

pub fn cancel(id: u64) {
    let handle = ITEMS.with(|items| items.borrow().iter().find(|i| i.id == id).and_then(|i| i.handle.clone()));
    if let Some(h) = handle {
        unsafe { h.cancel(None) };
        set_state(&h, "cancelled");
    }
}

pub fn cancel_all() {
    let ids: Vec<u64> = ITEMS.with(|items| items.borrow().iter().filter(|i| i.handle.is_some()).map(|i| i.id).collect());
    ids.into_iter().for_each(cancel);
}

pub fn clear_finished() {
    ITEMS.with(|items| items.borrow_mut().retain(|i| i.handle.is_some()));
    persist();
}

pub fn list() -> Vec<DownloadItem> {
    let mut items = ITEMS.with(|items| items.borrow().clone());
    for d in items.iter_mut().filter(|d| d.state == "done") {
        d.missing = !std::path::Path::new(&d.path).exists();
    }
    items
}

pub fn reveal(id: u64) {
    let path = ITEMS.with(|items| items.borrow().iter().find(|i| i.id == id).map(|i| i.path.clone()));
    if let Some(path) = path.filter(|p| !p.is_empty()) {
        let url = NSURL::fileURLWithPath(&crate::util::ns(&path));
        let ws = objc2_app_kit::NSWorkspace::sharedWorkspace();
        ws.activateFileViewerSelectingURLs(&objc2_foundation::NSArray::from_retained_slice(&[url]));
    }
}

pub fn open(id: u64) {
    let path = ITEMS.with(|items| items.borrow().iter().find(|i| i.id == id).map(|i| i.path.clone()));
    if let Some(path) = path.filter(|p| !p.is_empty()) {
        let url = NSURL::fileURLWithPath(&crate::util::ns(&path));
        objc2_app_kit::NSWorkspace::sharedWorkspace().openURL(&url);
    }
}
