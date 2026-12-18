use crate::app::{dispatch, Event};
use crate::util::now_ms;
use block2::DynBlock;
use objc2::rc::Retained;
use objc2::Message;
use objc2_foundation::NSProgressReporting;

use objc2_foundation::{NSError, NSString, NSURL};
use objc2_web_kit::WKDownload;
use serde::Serialize;
use std::cell::RefCell;
use std::path::PathBuf;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub id: u64,
    pub filename: String,
    pub path: String,
    pub source: String,
    pub progress: f64,
    pub state: String,
    pub started: u64,
    #[serde(skip)]
    handle: Option<Retained<WKDownload>>,
}

thread_local! {
    static ITEMS: RefCell<Vec<DownloadItem>> = const { RefCell::new(Vec::new()) };
    static NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
}

fn ptr(d: &WKDownload) -> *const WKDownload {
    d as *const WKDownload
}

pub fn begin(download: &WKDownload) {
    unsafe { download.setDelegate(Some(&*crate::tab::download_delegate())) };
    let source = unsafe { download.originalRequest().and_then(|r| r.URL()) };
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
                handle: Some(download.retain()),
            },
        )
    });
}

fn downloads_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join("Downloads")
}

fn unique_path(name: &str) -> PathBuf {
    let dir = downloads_dir();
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

pub fn decide_destination(download: &WKDownload, filename: &NSString, handler: &DynBlock<dyn Fn(*mut NSURL)>) {
    let path = unique_path(&filename.to_string());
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
}

fn set_state(download: &WKDownload, state: &str) {
    ITEMS.with(|items| {
        if let Some(item) = items.borrow_mut().iter_mut().find(|i| i.handle.as_ref().is_some_and(|h| ptr(h) == ptr(download))) {
            item.state = state.into();
            if state == "done" {
                item.progress = 1.0;
            }
            item.handle = None;
        }
    });
    dispatch(Event::DownloadsChanged);
}

pub fn finished(download: &WKDownload) {
    set_state(download, "done");
}

pub fn failed(download: &WKDownload, _error: &NSError) {
    set_state(download, "failed");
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

pub fn cancel(id: u64) {
    let handle = ITEMS.with(|items| items.borrow().iter().find(|i| i.id == id).and_then(|i| i.handle.clone()));
    if let Some(h) = handle {
        unsafe { h.cancel(None) };
        set_state(&h, "cancelled");
    }
}

pub fn clear_finished() {
    ITEMS.with(|items| items.borrow_mut().retain(|i| i.handle.is_some()));
}

pub fn list() -> Vec<DownloadItem> {
    ITEMS.with(|items| items.borrow().clone())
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
