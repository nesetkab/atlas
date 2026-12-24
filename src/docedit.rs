use crate::app::{dispatch, App, Event};
use crate::hud::{raise, HudView, Style};
use crate::state::Id;
use crate::util::{ns, percent_encode};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSButton, NSColor, NSFont, NSFontWeightMedium, NSModalResponseOK, NSSavePanel};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSURL};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

thread_local! {
    static DIRTY: RefCell<HashSet<Id>> = RefCell::new(HashSet::new());
    static CLOSING: RefCell<HashSet<Id>> = RefCell::new(HashSet::new());
    static NEW_PATHS: RefCell<HashMap<Id, PathBuf>> = RefCell::new(HashMap::new());
    static OFFERS: RefCell<HashMap<Id, Offer>> = RefCell::new(HashMap::new());
}

pub fn is_doc_url(url: &str) -> bool {
    url == "atlas://doc" || url.starts_with("atlas://doc?") || url.starts_with("atlas://doc/")
}

pub fn url_for(path: &Path) -> String {
    format!("atlas://doc?path={}", percent_encode(&path.to_string_lossy()))
}

fn query_path(url: &str) -> Option<PathBuf> {
    let q = url.split_once('?')?.1.split('#').next()?;
    q.split('&').find_map(|kv| kv.strip_prefix("path=")).map(|v| PathBuf::from(crate::pdfedit::percent_decode(&v.replace('+', " "))))
}

fn tab_path(app: &App, tab: Id) -> Option<PathBuf> {
    let url = app.session.tabs.get(&tab).map(|t| t.url.clone())?;
    NEW_PATHS.with(|n| n.borrow().get(&tab).cloned()).or_else(|| query_path(&url))
}

pub fn is_docx(path: &str) -> bool {
    path.to_lowercase().ends_with(".docx")
}

fn display_name(path: Option<&Path>) -> String {
    path.and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled.docx".into())
}

fn window_of(app: &App, tab: Id) -> Option<Id> {
    app.windows.iter().find(|w| w.visible_tabs().contains(&tab)).map(|w| w.id).or(app.target_window())
}

fn toast(app: &App, tab: Id, text: &str) {
    if let Some(w) = window_of(app, tab) {
        crate::hud::toast(app, w, text);
    }
}

pub fn open_path(app: &mut App, win: Id, path: &str) {
    let url = url_for(Path::new(path));
    crate::pages::open_page(app, win, &url);
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, _arg: &Value) -> bool {
    let Some(win) = win else { return false };
    match name {
        "newDocument" => {
            let id = crate::util::now_ms();
            app.open_in_new_tab(win, &format!("atlas://doc?new={id}"), true);
            true
        }
        _ => false,
    }
}

pub fn intercept(app: &mut App, win: Option<Id>, name: &str) -> bool {
    let Some(tab) = app.active_tab(win) else { return false };
    let doc = app.session.tabs.get(&tab).is_some_and(|t| is_doc_url(&t.url));
    if !doc {
        return false;
    }
    match name {
        "save" => crate::pages::send_to_tab(app, tab, json!({ "type": "save" })),
        "print" => return false,
        _ => return false,
    }
    true
}

pub fn page_op(app: &mut App, tab: Id, op: &str, p: &Value) {
    match op {
        "load" => load(app, tab),
        "dirty" => set_dirty(app, tab, p["on"].as_bool().unwrap_or(false)),
        "save" => save(app, tab, p["model"].clone()),
        _ => {}
    }
}

fn set_dirty(app: &mut App, tab: Id, on: bool) {
    DIRTY.with(|d| if on { d.borrow_mut().insert(tab) } else { d.borrow_mut().remove(&tab) });
    if let Some(rt) = app.runtime.get_mut(&tab) {
        rt.dirty = on;
    }
}

fn load(app: &mut App, tab: Id) {
    let path = tab_path(app, tab);
    let Some(path) = path else {
        crate::pages::send_to_tab(app, tab, json!({ "type": "doc", "html": "<p><br></p>", "css": "", "name": "Untitled.docx", "isNew": true, "page": { "width": 612.0, "left": 72.0, "right": 72.0, "top": 72.0 } }));
        return;
    };
    let name = display_name(Some(&path));
    if !is_docx(&path.to_string_lossy()) {
        crate::pages::send_to_tab(app, tab, json!({ "type": "error", "message": "Only .docx files can be edited in Atlas." }));
        return;
    }
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let result = std::fs::read(&path).map_err(|e| format!("Couldn't open {name}: {e}")).and_then(|b| crate::docx::read(&b));
        let ms = started.elapsed().as_millis();
        let msg = match result {
            Ok(doc) => json!({ "type": "doc", "html": doc.html, "css": doc.css, "page": doc.page, "name": name, "path": path.to_string_lossy(), "ms": ms }),
            Err(e) => json!({ "type": "error", "message": e }),
        };
        crate::search::on_main(Box::new(move || {
            dispatch(Event::Async(Box::new(move |app| crate::pages::send_to_tab(app, tab, msg))));
        }));
    });
}

fn save(app: &mut App, tab: Id, model: Value) {
    match tab_path(app, tab) {
        Some(path) => write(tab, path, model, false),
        None => ask_path(app, tab, model),
    }
}

fn write(tab: Id, path: PathBuf, model: Value, fresh: bool) {
    std::thread::spawn(move || {
        let original = if fresh { None } else { std::fs::read(&path).ok() };
        let result = crate::docx::write(original.as_deref(), &model).and_then(|bytes| {
            let tmp = path.with_extension("docx.atlas-tmp");
            std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, &path)).map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                e.to_string()
            })
        });
        crate::search::on_main(Box::new(move || {
            dispatch(Event::Async(Box::new(move |app| saved(app, tab, path, result))));
        }));
    });
}

fn saved(app: &mut App, tab: Id, path: PathBuf, result: Result<(), String>) {
    let name = display_name(Some(&path));
    match result {
        Ok(()) => {
            set_dirty(app, tab, false);
            crate::pages::send_to_tab(app, tab, json!({ "type": "saved", "name": name, "url": url_for(&path) }));
            toast(app, tab, &format!("Saved {name}"));
            if CLOSING.with(|c| c.borrow_mut().remove(&tab)) {
                app.close_tab(tab);
            }
        }
        Err(e) => {
            CLOSING.with(|c| c.borrow_mut().remove(&tab));
            crate::pages::send_to_tab(app, tab, json!({ "type": "saveFailed", "message": e }));
            toast(app, tab, &format!("Couldn't save {name}"));
        }
    }
}

fn ask_path(app: &mut App, tab: Id, model: Value) {
    let Some(window) = window_of(app, tab).and_then(|w| app.window(w)).map(|w| w.window.clone()) else { return };
    let panel = NSSavePanel::savePanel(app.mtm);
    panel.setNameFieldStringValue(&ns(&title_name(&model)));
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&ns(&format!("{home}/Documents")))));
    panel.setCanCreateDirectories(true);
    let p = panel.clone();
    let model = RefCell::new(Some(model));
    let block = RcBlock::new(move |resp: isize| {
        let Some(model) = model.borrow_mut().take() else { return };
        if resp != NSModalResponseOK {
            CLOSING.with(|c| c.borrow_mut().remove(&tab));
            return;
        }
        let Some(mut path) = p.URL().and_then(|u| u.path()).map(|s| PathBuf::from(s.to_string())) else { return };
        if !is_docx(&path.to_string_lossy()) {
            path.set_extension("docx");
        }
        NEW_PATHS.with(|n| n.borrow_mut().insert(tab, path.clone()));
        write(tab, path, model, true);
    });
    panel.beginSheetModalForWindow_completionHandler(&window, &block);
}

fn title_name(model: &Value) -> String {
    let first = model["blocks"]
        .as_array()
        .and_then(|b| b.iter().find_map(|b| b["runs"].as_array().map(|r| r.iter().filter_map(|x| x["text"].as_str()).collect::<String>())))
        .unwrap_or_default();
    let clean: String = first.chars().filter(|c| !matches!(c, '/' | ':' | '\\' | '\n' | '\t')).take(60).collect();
    let clean = clean.trim();
    if clean.is_empty() { "Untitled.docx".into() } else { format!("{clean}.docx") }
}

pub fn on_url(tab: Id, url: &str) {
    if !is_doc_url(url) {
        DIRTY.with(|d| d.borrow_mut().remove(&tab));
        NEW_PATHS.with(|n| n.borrow_mut().remove(&tab));
    }
}

pub fn tick(app: &App) {
    DIRTY.with(|d| d.borrow_mut().retain(|t| app.session.tabs.contains_key(t)));
    NEW_PATHS.with(|n| n.borrow_mut().retain(|t, _| app.session.tabs.contains_key(t)));
}

pub fn unsaved() -> Vec<Id> {
    DIRTY.with(|d| d.borrow().iter().copied().collect())
}

pub fn guard_close(app: &mut App, tab: Id) -> bool {
    if !DIRTY.with(|d| d.borrow().contains(&tab)) {
        return false;
    }
    let Some(window) = window_of(app, tab).and_then(|w| app.window(w)).map(|w| w.window.clone()) else { return false };
    if let Some(w) = window_of(app, tab) {
        app.select_tab(w, tab);
    }
    let name = tab_path(app, tab).map(|p| display_name(Some(&p))).unwrap_or_else(|| "Untitled.docx".into());
    let alert = NSAlert::new(app.mtm);
    alert.setMessageText(&ns(&format!("Save changes to “{name}”?")));
    alert.setInformativeText(&ns("Your changes will be lost if you don't save them."));
    alert.addButtonWithTitle(&ns("Save"));
    alert.addButtonWithTitle(&ns("Don't Save"));
    alert.addButtonWithTitle(&ns("Cancel"));
    let block = RcBlock::new(move |resp: isize| {
        dispatch(Event::Async(Box::new(move |app| {
            if resp == NSAlertFirstButtonReturn {
                CLOSING.with(|c| c.borrow_mut().insert(tab));
                crate::pages::send_to_tab(app, tab, json!({ "type": "save" }));
            } else if resp == NSAlertSecondButtonReturn {
                set_dirty(app, tab, false);
                app.close_tab(tab);
            }
        })));
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&block));
    true
}

pub fn intercept_navigation(url: &str) -> Option<String> {
    let path = crate::pdfedit::file_path(url)?;
    is_docx(&path.to_string_lossy()).then(|| url_for(&path))
}

struct Offer {
    view: Retained<HudView>,
    _target: Retained<OfferTarget>,
    serial: u64,
}

pub struct OfferIvars {
    win: Cell<Id>,
    path: RefCell<String>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasOpenOfferTarget"]
    #[ivars = OfferIvars]
    pub struct OfferTarget;

    unsafe impl NSObjectProtocol for OfferTarget {}

    impl OfferTarget {
        #[unsafe(method(openOffer:))]
        fn open(&self, _s: Option<&AnyObject>) {
            let win = self.ivars().win.get();
            let path = self.ivars().path.borrow().clone();
            dispatch(Event::Async(Box::new(move |app| {
                hide_offer(win);
                open_in_atlas(app, win, &path);
            })));
        }
    }
);

pub fn open_in_atlas(app: &mut App, win: Id, path: &str) {
    if is_docx(path) {
        open_path(app, win, path);
    } else if path.to_lowercase().ends_with(".pdf") {
        crate::pdfedit::open_path(app, win, path);
    }
}

fn hide_offer(win: Id) {
    OFFERS.with(|o| {
        if let Some(offer) = o.borrow_mut().remove(&win) {
            offer.view.removeFromSuperview();
        }
    });
}

pub fn offer(app: &App, path: &str) {
    let lower = path.to_lowercase();
    if !lower.ends_with(".docx") && !lower.ends_with(".pdf") {
        return;
    }
    let Some(win) = app.target_window() else { return };
    let Some(w) = app.window(win) else { return };
    hide_offer(win);
    let mtm = app.mtm;
    let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let view = HudView::new(Style::Panel, mtm);
    if let Some(light) = objc2_app_kit::NSAppearance::appearanceNamed(unsafe { objc2_app_kit::NSAppearanceNameAqua }) {
        use objc2_app_kit::NSAppearanceCustomization;
        view.setAppearance(Some(&light));
    }
    let target: Retained<OfferTarget> =
        unsafe { msg_send![super(OfferTarget::alloc(mtm).set_ivars(OfferIvars { win: Cell::new(win), path: RefCell::new(path.to_string()) })), init] };
    let title = format!("Open “{name}” in Atlas");
    let b = button(&title, &target, mtm);
    let fit = b.fittingSize();
    let rect = w.content_rect(app.session.settings.sidebar_width, app.session.settings.sidebar_right);
    let width = (fit.width + 26.0).ceil().min(rect.size.width - 40.0);
    let h = 32.0;
    view.setFrame(NSRect::new(NSPoint::new(rect.origin.x + rect.size.width - width - 14.0, rect.origin.y + rect.size.height - h - 56.0), NSSize::new(width, h)));
    b.setFrame(NSRect::new(NSPoint::new(10.0, 0.0), NSSize::new(width - 20.0, h)));
    view.addSubview(&b);
    raise(w, &view);
    let serial = crate::util::now_ms();
    OFFERS.with(|o| o.borrow_mut().insert(win, Offer { view, _target: target, serial }));
    crate::hud::after(9.0, move || {
        OFFERS.with(|o| {
            let mut o = o.borrow_mut();
            if o.get(&win).is_some_and(|x| x.serial == serial) {
                if let Some(x) = o.remove(&win) {
                    x.view.removeFromSuperview();
                }
            }
        })
    });
}

fn button(title: &str, target: &OfferTarget, mtm: MainThreadMarker) -> Retained<NSButton> {
    let image = crate::pdfedit::symbol("doc.text", "Open in Atlas", 11.0);
    let b = unsafe { NSButton::buttonWithTitle_image_target_action(&ns(title), &image, Some(target as &AnyObject), Some(sel!(openOffer:)), mtm) };
    b.setBordered(false);
    b.setImagePosition(objc2_app_kit::NSCellImagePosition::ImageLeading);
    b.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe { NSFontWeightMedium })));
    b.setContentTintColor(Some(&NSColor::labelColor()));
    b.setRefusesFirstResponder(true);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_doc_urls() {
        let p = PathBuf::from("/Users/a/My Report (v2).docx");
        let url = url_for(&p);
        assert!(is_doc_url(&url));
        assert_eq!(query_path(&url), Some(p));
        assert_eq!(intercept_navigation("file:///tmp/a%20b.docx"), Some(url_for(Path::new("/tmp/a b.docx"))));
        assert_eq!(intercept_navigation("file:///tmp/a.pdf"), None);
        assert_eq!(title_name(&json!({ "blocks": [{ "runs": [{ "text": "Q3: Plan" }] }] })), "Q3 Plan.docx");
    }
}
