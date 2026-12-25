use crate::app::{dispatch, App, Event};
use crate::state::Id;
use crate::util::{ns, on_main};
use block2::RcBlock;
use objc2::MainThreadOnly;
use objc2_app_kit::{NSModalResponseOK, NSPopUpButton, NSSavePanel, NSTextField, NSView};
use objc2_foundation::{NSData, NSError, NSPoint, NSRect, NSSize, NSURL};
use objc2_web_kit::WKWebView;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;

const FORMATS: [(&str, &str); 3] = [("Web Archive", "webarchive"), ("PDF", "pdf"), ("Page Source", "html")];

thread_local! {
    static LAST: Cell<usize> = const { Cell::new(0) };
}

pub fn file_name(title: &str, url: &str) -> String {
    let base = if title.trim().is_empty() { crate::util::host_of(url) } else { title };
    let clean: String = base.chars().map(|c| if matches!(c, '/' | ':' | '\\' | '\n' | '\r' | '\t') { '-' } else { c }).take(80).collect();
    let clean = clean.trim().trim_start_matches('.').trim();
    if clean.is_empty() { "Page".into() } else { clean.to_string() }
}

pub fn with_extension(path: PathBuf, ext: &str) -> PathBuf {
    let known = path.extension().and_then(|e| e.to_str()).is_some_and(|e| FORMATS.iter().any(|(_, x)| x.eq_ignore_ascii_case(e)));
    if known {
        path.with_extension(ext)
    } else {
        let mut s = path.into_os_string();
        s.push(format!(".{ext}"));
        PathBuf::from(s)
    }
}

fn free_path(path: &std::path::Path) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
    (1..).map(|i| path.with_file_name(format!("{stem} ({i}).{ext}"))).find(|p| !p.exists()).unwrap_or_else(|| path.to_path_buf())
}

pub fn save(app: &App, win: Id, tab: Id) {
    let Some(webview) = app.runtime.get(&tab).and_then(|r| r.webview.clone()) else { return };
    let Some(window) = app.window(win).map(|w| w.window.clone()) else { return };
    let Some(data) = app.session.tabs.get(&tab) else { return };
    let mtm = app.mtm;
    let panel = NSSavePanel::savePanel(mtm);
    panel.setNameFieldStringValue(&ns(&file_name(data.name.as_deref().unwrap_or(&data.title), &data.url)));
    let downloads = crate::util::user_home().join("Downloads");
    panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&ns(&downloads.to_string_lossy()))));
    panel.setCanCreateDirectories(true);
    let accessory = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(300.0, 44.0)));
    let label = NSTextField::labelWithString(&ns("Format:"), mtm);
    label.setFrame(NSRect::new(NSPoint::new(40.0, 13.0), NSSize::new(60.0, 18.0)));
    let popup = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), NSRect::new(NSPoint::new(104.0, 8.0), NSSize::new(160.0, 26.0)), false);
    for (name, _) in FORMATS {
        popup.addItemWithTitle(&ns(name));
    }
    popup.selectItemAtIndex(LAST.get() as isize);
    accessory.addSubview(&label);
    accessory.addSubview(&popup);
    panel.setAccessoryView(Some(&accessory));
    let p = panel.clone();
    let pending = RefCell::new(Some(webview));
    let block = RcBlock::new(move |resp: isize| {
        let Some(webview) = pending.borrow_mut().take() else { return };
        if resp != NSModalResponseOK {
            return;
        }
        let Some(path) = p.URL().and_then(|u| u.path()).map(|s| PathBuf::from(s.to_string())) else { return };
        let index = popup.indexOfSelectedItem().clamp(0, FORMATS.len() as isize - 1) as usize;
        LAST.set(index);
        let chosen = path.clone();
        let path = with_extension(path, FORMATS[index].1);
        let path = if path != chosen && path.exists() { free_path(&path) } else { path };
        export(&webview, index, path, win);
    });
    panel.beginSheetModalForWindow_completionHandler(&window, &block);
}

fn export(webview: &WKWebView, format: usize, path: PathBuf, win: Id) {
    let deliver = move |bytes: Option<Vec<u8>>| {
        let Some(bytes) = bytes else {
            report(win, "Couldn't save this page".into());
            return;
        };
        std::thread::spawn(move || {
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let text = match std::fs::write(&path, bytes) {
                Ok(()) => format!("Saved {name}"),
                Err(_) => format!("Couldn't save {name}"),
            };
            on_main(Box::new(move || report(win, text)));
        });
    };
    match format {
        2 => {
            let js = "(document.doctype ? new XMLSerializer().serializeToString(document.doctype) + '\\n' : '') + document.documentElement.outerHTML";
            crate::content::eval_in(webview, js, false, move |html| deliver(html.map(String::into_bytes)));
        }
        _ => {
            let cell = Cell::new(Some(deliver));
            let block = RcBlock::new(move |data: *mut NSData, _err: *mut NSError| {
                if let Some(f) = cell.take() {
                    f(unsafe { data.as_ref() }.map(|d| d.to_vec()));
                }
            });
            unsafe {
                if format == 1 {
                    webview.createPDFWithConfiguration_completionHandler(None, &block);
                } else {
                    webview.createWebArchiveDataWithCompletionHandler(&block);
                }
            }
        }
    }
}

fn report(win: Id, text: String) {
    dispatch(Event::Async(Box::new(move |app: &mut App| crate::hud::toast(app, win, &text))));
}

pub fn dev_export(app: &App, tab: Id, format: usize, path: PathBuf, win: Id) {
    if let Some(webview) = app.runtime.get(&tab).and_then(|r| r.webview.clone()) {
        export(&webview, format, path, win);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(file_name("A/B: c", "https://x.com"), "A-B- c");
        assert_eq!(file_name("  ", "https://www.x.com/p"), "x.com");
        assert_eq!(with_extension(PathBuf::from("/d/Page"), "pdf"), PathBuf::from("/d/Page.pdf"));
        assert_eq!(with_extension(PathBuf::from("/d/Page.webarchive"), "html"), PathBuf::from("/d/Page.html"));
        assert_eq!(with_extension(PathBuf::from("/d/v1.2 notes"), "pdf"), PathBuf::from("/d/v1.2 notes.pdf"));
        let dir = std::env::temp_dir().join(format!("atlas-save-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let taken = dir.join("Page.pdf");
        let _ = std::fs::write(&taken, b"x");
        assert_eq!(free_path(&taken), dir.join("Page (1).pdf"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
