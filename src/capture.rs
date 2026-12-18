use crate::app::{dispatch, App, Event};
use crate::state::Id;
use crate::util::ns;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::AllocAnyThread;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeTIFF};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSDate, NSDateFormatter, NSDictionary, NSError};
use objc2_web_kit::{WKSnapshotConfiguration, WKWebView};
use serde_json::{json, Value};

pub fn on_ui(app: &mut App, win: Id, t: &str, msg: &Value) -> bool {
    match t {
        "captureRect" => {
            app.set_overlay(win, false);
            let rect = serde_json::from_value::<[f64; 4]>(msg["rect"].clone()).ok();
            snapshot(app, win, rect);
        }
        "captureCancel" => {
            app.set_overlay(win, false);
            if let Some(w) = app.window(win) {
                w.focus_content();
            }
        }
        _ => return false,
    }
    true
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, _arg: &Value) -> bool {
    let Some(win) = win else { return false };
    match name {
        "capture" => {
            if app.active_tab(Some(win)).is_none() {
                return true;
            }
            app.set_overlay(win, true);
            app.send_to(win, json!({ "type": "capture" }));
        }
        "captureVisible" => snapshot(app, win, None),
        _ => return false,
    }
    true
}

fn pane_for(app: &App, win: Id, rect: Option<[f64; 4]>) -> Option<(Retained<WKWebView>, CGRect)> {
    let w = app.window(win)?;
    let active = app.active_tab(Some(win))?;
    let panes: Vec<(Id, Retained<WKWebView>)> = w.mounted.clone();
    let pick = |id: Id| panes.iter().find(|(t, _)| *t == id).map(|(_, wv)| wv.clone());
    let peek = w.peek.as_ref().map(|p| p.webview.clone());
    match rect {
        None => {
            let wv = peek.or_else(|| pick(active))?;
            let b = wv.bounds();
            Some((wv, CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(b.size.width, b.size.height))))
        }
        Some([x, y, rw, rh]) => {
            let (cx, cy) = (x + rw / 2.0, y + rh / 2.0);
            let candidates = peek.into_iter().chain(panes.iter().map(|(_, wv)| wv.clone()));
            for wv in candidates {
                let f = wv.frame();
                if cx >= f.origin.x && cx <= f.origin.x + f.size.width && cy >= f.origin.y && cy <= f.origin.y + f.size.height {
                    let lx = (x - f.origin.x).max(0.0);
                    let ly = (y - f.origin.y).max(0.0);
                    let lw = rw.min(f.size.width - lx);
                    let lh = rh.min(f.size.height - ly);
                    return Some((wv, CGRect::new(CGPoint::new(lx, ly), CGSize::new(lw, lh))));
                }
            }
            None
        }
    }
}

fn snapshot(app: &App, win: Id, rect: Option<[f64; 4]>) {
    let Some((wv, r)) = pane_for(app, win, rect) else {
        app.send_to(win, json!({ "type": "toast", "text": "Nothing to capture here" }));
        return;
    };
    if r.size.width < 2.0 || r.size.height < 2.0 {
        return;
    }
    let mtm = app.mtm;
    unsafe {
        let config = WKSnapshotConfiguration::new(mtm);
        config.setRect(r);
        config.setAfterScreenUpdates(true);
        let block = RcBlock::new(move |img: *mut NSImage, err: *mut NSError| {
            if let Some(e) = err.as_ref() {
                eprintln!("capture: {}", e.localizedDescription());
            }
            let Some(img) = img.as_ref() else { return };
            let ok = deliver(img);
            dispatch(Event::Async(Box::new(move |app: &mut App| {
                let text = if ok { "Capture copied and saved to Downloads" } else { "Couldn't save capture" };
                app.send_to(win, json!({ "type": "toast", "text": text }));
            })));
        });
        wv.takeSnapshotWithConfiguration_completionHandler(Some(&config), &block);
    }
}

fn deliver(img: &NSImage) -> bool {
    let Some(tiff) = img.TIFFRepresentation() else { return false };
    let Some(rep) = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &tiff) else { return false };
    let props: Retained<NSDictionary<_, objc2::runtime::AnyObject>> = NSDictionary::new();
    let Some(png) = (unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props) }) else { return false };
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    unsafe {
        pb.setData_forType(Some(&png), NSPasteboardTypePNG);
        pb.setData_forType(Some(&tiff), NSPasteboardTypeTIFF);
    }
    let bytes = png.to_vec();
    let name = format!("Atlas Capture {}.png", stamp());
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let dir = std::path::Path::new(&home).join("Downloads");
    std::thread::spawn(move || {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join(name), bytes);
    });
    true
}

fn stamp() -> String {
    let f = NSDateFormatter::new();
    f.setDateFormat(Some(&ns("yyyy-MM-dd 'at' HH.mm.ss")));
    f.stringFromDate(&NSDate::now()).to_string()
}
