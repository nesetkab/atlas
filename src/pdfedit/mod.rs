mod sign;
mod view;

use crate::app::{dispatch, App, Event, TabEvent};
use crate::hud::{label, raise, HudView, Style};
use crate::state::{Id, Location};
use crate::util::ns;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSAutoresizingMaskOptions, NSButton, NSColor, NSFont, NSCellImagePosition, NSFontWeightMedium,
    NSTextAlignment, NSTextField, NSView,
};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSError, NSHTTPCookie, NSMutableURLRequest, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURLResponse, NSURLSession};
use objc2_pdf_kit::{PDFAnnotation, PDFDisplayMode, PDFDocument, PDFPage, PDFThumbnailView};
use objc2_web_kit::WKWebView;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
pub(crate) use view::symbol;
use view::{Canvas, EditorRoot, Swatch, Target};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select = 0,
    Highlight,
    Underline,
    Strike,
    Pen,
    Text,
    Note,
    Sign,
}

const TOOLS: [(Tool, &str, &str); 8] = [
    (Tool::Select, "cursorarrow", "Select, move and fill forms"),
    (Tool::Highlight, "highlighter", "Highlight text"),
    (Tool::Underline, "underline", "Underline text"),
    (Tool::Strike, "strikethrough", "Strike through text"),
    (Tool::Pen, "pencil", "Draw"),
    (Tool::Text, "character.textbox", "Text box"),
    (Tool::Note, "note.text", "Note"),
    (Tool::Sign, "signature", "Signature"),
];

const BAR: f64 = 44.0;
const THUMBS: f64 = 148.0;

const ROTATE: isize = 20;
const DELETE_PAGE: isize = 21;
const THUMBS_TOGGLE: isize = 22;
const ZOOM_OUT: isize = 23;
const ZOOM_IN: isize = 24;
const UNDO: isize = 25;
const REDO: isize = 26;
const SAVE: isize = 30;
const DONE: isize = 31;

pub enum Op {
    Add(Retained<PDFPage>, Retained<PDFAnnotation>),
    Remove(Retained<PDFPage>, Retained<PDFAnnotation>),
    Bounds(Retained<PDFAnnotation>, NSRect, NSRect),
    Replace(Retained<PDFPage>, Retained<PDFAnnotation>, Retained<PDFAnnotation>),
    Text(Retained<PDFAnnotation>, (String, NSRect), (String, NSRect)),
    Color(Retained<PDFAnnotation>, Retained<NSColor>, Retained<NSColor>),
    Rotate(Retained<PDFPage>, isize),
    DeletePage(Retained<PDFPage>, usize),
    Group(Vec<Op>),
}

struct Bar {
    view: Retained<NSView>,
    line: Retained<NSView>,
    tools: Vec<Retained<NSButton>>,
    swatches: Vec<Retained<Swatch>>,
    name: Retained<NSTextField>,
    zoom: Retained<NSTextField>,
    thumbs: Retained<NSButton>,
    undo: Retained<NSButton>,
    redo: Retained<NSButton>,
    right: Vec<(Retained<NSView>, f64, f64)>,
}

struct Editor {
    root: Retained<EditorRoot>,
    canvas: Retained<Canvas>,
    thumbs: Option<Retained<PDFThumbnailView>>,
    bg: Retained<NSColor>,
    bar: Bar,
    _target: Retained<Target>,
    doc: Retained<PDFDocument>,
    path: Option<PathBuf>,
    name: String,
    saved_to: Option<PathBuf>,
    dirty: bool,
    undo: Vec<Op>,
    redo: Vec<Op>,
    show_thumbs: bool,
    observer: Option<Retained<AnyObject>>,
    reload: bool,
    placed: Cell<bool>,
}

impl Drop for Editor {
    fn drop(&mut self) {
        if let Some(o) = self.observer.take() {
            unsafe { NSNotificationCenter::defaultCenter().removeObserver(&o) };
        }
    }
}

struct Pill {
    view: Retained<HudView>,
    _target: Retained<PillTarget>,
}

thread_local! {
    static EDITORS: RefCell<HashMap<Id, Editor>> = RefCell::new(HashMap::new());
    static PDF_TABS: RefCell<HashSet<Id>> = RefCell::new(HashSet::new());
    static PILLS: RefCell<HashMap<Id, Pill>> = RefCell::new(HashMap::new());
    static LOADING: RefCell<HashSet<Id>> = RefCell::new(HashSet::new());
}

pub struct PillIvars {
    win: Cell<Id>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasPdfPillTarget"]
    #[ivars = PillIvars]
    pub struct PillTarget;

    unsafe impl NSObjectProtocol for PillTarget {}

    impl PillTarget {
        #[unsafe(method(editPdf:))]
        fn edit(&self, _s: Option<&AnyObject>) {
            let win = self.ivars().win.get();
            dispatch(Event::Async(Box::new(move |app| edit(app, win))));
        }
    }
);

fn with<R>(tab: Id, f: impl FnOnce(&mut Editor) -> R) -> Option<R> {
    EDITORS.with(|e| e.borrow_mut().get_mut(&tab).map(f))
}

pub fn active(tab: Id) -> bool {
    EDITORS.with(|e| e.borrow().contains_key(&tab))
}

pub(crate) fn canvas(tab: Id) -> Option<Retained<Canvas>> {
    with(tab, |e| e.canvas.clone())
}

pub fn focus_view(tab: Id) -> Option<Retained<NSView>> {
    with(tab, |e| Retained::into_super(Retained::into_super(e.canvas.clone())))
}

fn toast(app: &App, tab: Id, text: &str) {
    if let Some(w) = app.windows.iter().find(|w| w.visible_tabs().contains(&tab)).map(|w| w.id).or(app.target_window()) {
        crate::hud::toast(app, w, text);
    }
}

pub fn file_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    Some(PathBuf::from(percent_decode(rest)))
}

pub(crate) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn looks_pdf(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or(url).to_lowercase();
    path.ends_with(".pdf")
}

pub fn is_pdf(app: &App, tab: Id) -> bool {
    let failed = app.runtime.get(&tab).is_some_and(|r| r.error.is_some());
    !failed && (PDF_TABS.with(|p| p.borrow().contains(&tab)) || app.session.tabs.get(&tab).is_some_and(|t| looks_pdf(&t.url) && file_path(&t.url).is_some_and(|p| p.exists())))
}

pub fn note_response(webview: &WKWebView, mime: Option<String>) {
    let Some(tab) = crate::tab::tab_for(webview) else { return };
    let pdf = mime.is_some_and(|m| m.eq_ignore_ascii_case("application/pdf"));
    let changed = PDF_TABS.with(|p| if pdf { p.borrow_mut().insert(tab) } else { p.borrow_mut().remove(&tab) });
    if changed {
        dispatch(Event::Async(Box::new(|app| refresh_pills(app))));
    }
}

pub fn on_tab(app: &mut App, tab: Id, ev: &TabEvent) {
    if let TabEvent::Url(url) = ev {
        let editing = with(tab, |e| e.path.clone());
        if let Some(path) = editing {
            let same = path.as_ref().is_some_and(|p| file_path(url).as_deref() == Some(p.as_path()));
            let was = app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
            if !same && !url.is_empty() && url != &was {
                close(app, tab);
            }
        }
        if !looks_pdf(url) && !url.starts_with("http") {
            PDF_TABS.with(|p| p.borrow_mut().remove(&tab));
        }
        refresh_pills(app);
    }
}

fn refresh_pills(app: &App) {
    for w in &app.windows {
        layout_pill(app, w.id);
    }
}

pub fn tick(app: &mut App) {
    let gone: Vec<Id> = EDITORS.with(|e| e.borrow().keys().copied().filter(|t| !app.session.tabs.contains_key(t)).collect());
    for t in gone {
        drop_editor(app, t);
    }
    PDF_TABS.with(|p| p.borrow_mut().retain(|t| app.session.tabs.contains_key(t)));
}

pub fn layout(app: &App, win: Id) {
    let Some(w) = app.window(win) else { return };
    let mounted: Vec<(Id, Retained<WKWebView>)> = w.mounted.clone();
    let visible = w.visible_tabs();
    EDITORS.with(|e| {
        for (tab, ed) in e.borrow().iter() {
            let shown = mounted.iter().find(|(id, _)| id == tab && visible.contains(id));
            match shown {
                Some((_, wv)) => {
                    wv.setHidden(true);
                    let frame = wv.frame();
                    let attached = unsafe { ed.root.superview() }.is_some_and(|s| std::ptr::eq(&*s, &**w.root as &NSView));
                    let order = if w.overlay { objc2_app_kit::NSWindowOrderingMode::Below } else { objc2_app_kit::NSWindowOrderingMode::Above };
                    let anchor: &NSView = if w.overlay { &w.chrome } else { wv };
                    if !attached || w.overlay {
                        w.root.addSubview_positioned_relativeTo(&ed.root, order, Some(anchor));
                    }
                    if ed.root.frame() != frame {
                        place(ed, frame);
                    }
                }
                None => {
                    let here = unsafe { ed.root.superview() }.is_some_and(|s| std::ptr::eq(&*s, &**w.root as &NSView));
                    if here {
                        ed.root.removeFromSuperview();
                    }
                }
            }
        }
    });
    layout_pill(app, win);
}

fn layout_pill(app: &App, win: Id) {
    let Some(w) = app.window(win) else { return };
    let target = w.active.filter(|t| is_pdf(app, *t) && !active(*t) && w.kind != crate::window::WindowKind::Popup);
    let frame = target.and_then(|t| w.mounted.iter().find(|(id, _)| *id == t)).map(|(_, wv)| wv.frame());
    PILLS.with(|p| {
        let mut pills = p.borrow_mut();
        let Some(frame) = frame else {
            if let Some(pill) = pills.get(&win) {
                pill.view.setHidden(true);
            }
            return;
        };
        let pill = pills.entry(win).or_insert_with(|| make_pill(win, app.mtm));
        let size = pill.view.frame().size;
        pill.view.setFrame(NSRect::new(NSPoint::new(frame.origin.x + frame.size.width - size.width - 14.0, frame.origin.y + 12.0), size));
        raise(w, &pill.view);
        pill.view.setHidden(false);
    });
}

fn make_pill(win: Id, mtm: MainThreadMarker) -> Pill {
    let view = HudView::new(Style::Panel, mtm);
    if let Some(light) = objc2_app_kit::NSAppearance::appearanceNamed(unsafe { objc2_app_kit::NSAppearanceNameAqua }) {
        use objc2_app_kit::NSAppearanceCustomization;
        view.setAppearance(Some(&light));
    }
    let target: Retained<PillTarget> = unsafe { msg_send![super(PillTarget::alloc(mtm).set_ivars(PillIvars { win: Cell::new(win) })), init] };
    let b = unsafe { NSButton::buttonWithTitle_image_target_action(&ns("Edit PDF"), &view::symbol("pencil", "Edit PDF", 11.0), Some(&*target as &AnyObject), Some(sel!(editPdf:)), mtm) };
    b.setBordered(false);
    b.setImagePosition(NSCellImagePosition::ImageLeading);
    b.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe { NSFontWeightMedium })));
    b.setContentTintColor(Some(&NSColor::labelColor()));
    b.setToolTip(Some(&ns("Annotate, sign and fill this PDF")));
    b.setRefusesFirstResponder(true);
    let fit = b.fittingSize();
    let (w, h) = ((fit.width + 26.0).ceil(), 30.0);
    view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h)));
    b.setFrame(NSRect::new(NSPoint::new(10.0, 0.0), NSSize::new(w - 20.0, h)));
    view.addSubview(&b);
    view.setHidden(true);
    Pill { view, _target: target }
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, _arg: &serde_json::Value) -> bool {
    let Some(win) = win else { return false };
    match name {
        "editPdf" => edit(app, win),
        "closePdfEditor" => {
            if let Some(t) = app.active_tab(Some(win)).filter(|t| active(*t)) {
                done(app, t);
            }
        }
        _ => return false,
    }
    true
}

pub fn intercept(app: &mut App, win: Option<Id>, name: &str) -> bool {
    let Some(tab) = app.active_tab(win).filter(|t| active(*t)) else { return false };
    let Some(c) = canvas(tab) else { return false };
    match name {
        "zoomIn" => unsafe { c.zoomIn(None) },
        "zoomOut" => unsafe { c.zoomOut(None) },
        "zoomReset" => unsafe { c.setScaleFactor(1.0) },
        "save" => save(app, tab, None),
        "print" => unsafe {
            let info = objc2_app_kit::NSPrintInfo::sharedPrintInfo();
            c.printWithInfo_autoRotate(&info, true);
        },
        "find" | "reload" | "hardReload" => {}
        _ => return false,
    }
    true
}

pub fn edit(app: &mut App, win: Id) {
    let Some(tab) = app.active_tab(Some(win)) else { return };
    if active(tab) {
        if let Some(c) = canvas(tab) {
            if let Some(w) = app.window(win) {
                w.window.makeFirstResponder(Some(&c));
            }
        }
        return;
    }
    if !is_pdf(app, tab) {
        crate::hud::toast(app, win, "This tab isn't showing a PDF");
        return;
    }
    let url = app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
    if let Some(path) = file_path(&url) {
        let doc = objc2_foundation::NSURL::fileURLWithPath(&ns(&path.to_string_lossy()));
        match unsafe { PDFDocument::initWithURL(PDFDocument::alloc(), &doc) } {
            Some(d) => start(app, tab, d, Some(path)),
            None => crate::hud::toast(app, win, "Couldn't open this PDF"),
        }
        return;
    }
    if !url.starts_with("http") {
        crate::hud::toast(app, win, "This PDF can't be edited");
        return;
    }
    if LOADING.with(|l| !l.borrow_mut().insert(tab)) {
        return;
    }
    crate::hud::toast(app, win, "Opening editor…");
    fetch(app, tab, &url);
}

fn fetch(app: &App, tab: Id, url: &str) {
    let Some(u) = crate::util::nsurl(url) else { return };
    let wv = app.runtime.get(&tab).and_then(|r| r.webview.clone());
    let request = NSMutableURLRequest::requestWithURL(&u);
    let send = move |request: Retained<NSMutableURLRequest>| {
        let handler = RcBlock::new(move |data: *mut NSData, _resp: *mut NSURLResponse, err: *mut NSError| {
            let bytes = if err.is_null() && !data.is_null() { Some(unsafe { (*data).to_vec() }) } else { None };
            crate::search::on_main(Box::new(move || {
                dispatch(Event::Async(Box::new(move |app| fetched(app, tab, bytes))));
            }));
        });
        let task = unsafe { NSURLSession::sharedSession().dataTaskWithRequest_completionHandler(&request, &handler) };
        task.resume();
    };
    let Some(wv) = wv else {
        send(request);
        return;
    };
    let store = unsafe { wv.configuration().websiteDataStore().httpCookieStore() };
    let host = crate::util::host_of(url).to_string();
    let cell = Cell::new(Some((send, request)));
    let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
        let Some((send, request)) = cell.take() else { return };
        let list: Vec<Retained<NSHTTPCookie>> = unsafe { cookies.as_ref() }
            .to_vec()
            .into_iter()
            .filter(|c| {
                let d = c.domain().to_string();
                let d = d.trim_start_matches('.');
                host == d || host.ends_with(&format!(".{d}")) || format!("www.{host}") == d
            })
            .collect();
        if !list.is_empty() {
            let headers: Retained<NSDictionary<NSString, NSString>> = NSHTTPCookie::requestHeaderFieldsWithCookies(&NSArray::from_retained_slice(&list));
            request.setAllHTTPHeaderFields(Some(&headers));
        }
        send(request);
    });
    unsafe { store.getAllCookies(&block) };
}

fn fetched(app: &mut App, tab: Id, bytes: Option<Vec<u8>>) {
    LOADING.with(|l| l.borrow_mut().remove(&tab));
    if !app.session.tabs.contains_key(&tab) || active(tab) {
        return;
    }
    let doc = bytes.filter(|b| b.starts_with(b"%PDF") || b.windows(5).take(1024).any(|w| w == b"%PDF-")).and_then(|b| unsafe { PDFDocument::initWithData(PDFDocument::alloc(), &NSData::with_bytes(&b)) });
    match doc {
        Some(d) => start(app, tab, d, None),
        None => toast(app, tab, "Couldn't download this PDF for editing"),
    }
}

fn file_name(app: &App, tab: Id, path: Option<&Path>) -> String {
    if let Some(n) = path.and_then(|p| p.file_name()) {
        return n.to_string_lossy().into_owned();
    }
    let url = app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
    let last = url.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("");
    let last = percent_decode(last);
    let clean: String = last.chars().filter(|c| !matches!(c, '/' | ':' | '\\')).collect();
    if clean.is_empty() {
        "Document.pdf".into()
    } else if clean.to_lowercase().ends_with(".pdf") {
        clean
    } else {
        format!("{clean}.pdf")
    }
}

fn start(app: &mut App, tab: Id, doc: Retained<PDFDocument>, path: Option<PathBuf>) {
    let mtm = app.mtm;
    if unsafe { doc.isLocked() } {
        toast(app, tab, "This PDF is password protected");
        return;
    }
    let name = file_name(app, tab, path.as_deref());
    let root = EditorRoot::new(tab, mtm);
    let dark = app.windows.first().is_some_and(|w| crate::hud::is_dark(&w.backdrop.view));
    if let Some(look) = objc2_app_kit::NSAppearance::appearanceNamed(unsafe { if dark { objc2_app_kit::NSAppearanceNameDarkAqua } else { objc2_app_kit::NSAppearanceNameAqua } }) {
        use objc2_app_kit::NSAppearanceCustomization;
        root.setAppearance(Some(&look));
    }
    let bg = if dark { NSColor::colorWithSRGBRed_green_blue_alpha(0.12, 0.1, 0.11, 1.0) } else { NSColor::colorWithSRGBRed_green_blue_alpha(0.955, 0.945, 0.95, 1.0) };
    let panel = if dark { NSColor::colorWithSRGBRed_green_blue_alpha(0.17, 0.13, 0.15, 1.0) } else { NSColor::whiteColor() };
    if let Some(l) = root.layer() {
        l.setBackgroundColor(Some(&panel.CGColor()));
    }
    let canvas = Canvas::new(tab, NSRect::new(NSPoint::new(0.0, BAR), NSSize::new(600.0, 600.0)), mtm);
    unsafe {
        canvas.setDocument(Some(&doc));
        canvas.setDisplayMode(PDFDisplayMode::SinglePageContinuous);
        canvas.setDisplaysPageBreaks(true);
        canvas.setAutoScales(false);
        canvas.setBackgroundColor(&bg);
    }
    let target = Target::new(tab, mtm);
    let bar = build_bar(tab, &target, &name, &panel, mtm);
    root.addSubview(&bar.view);
    root.addSubview(&canvas);
    let block = RcBlock::new(move |_n: NonNull<NSNotification>| {
        dispatch(Event::Async(Box::new(move |_app| sync_bar(tab))));
    });
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(Some(objc2_pdf_kit::PDFViewScaleChangedNotification), Some(&canvas), None, &block)
    };
    let editor = Editor {
        root,
        canvas: canvas.clone(),
        thumbs: None,
        bg,
        bar,
        _target: target,
        doc,
        path,
        name,
        saved_to: None,
        dirty: false,
        undo: Vec::new(),
        redo: Vec::new(),
        show_thumbs: false,
        observer: Some(unsafe { Retained::cast_unchecked(observer) }),
        reload: false,
        placed: Cell::new(false),
    };
    EDITORS.with(|e| e.borrow_mut().insert(tab, editor));
    let wins: Vec<Id> = app.windows.iter().filter(|w| w.visible_tabs().contains(&tab)).map(|w| w.id).collect();
    for w in wins {
        layout(app, w);
        if let Some(bw) = app.window(w) {
            bw.window.makeFirstResponder(Some(&canvas));
        }
    }
    sync_bar(tab);
    app.mark_tab(tab);
}

fn build_bar(tab: Id, target: &Target, name: &str, panel: &NSColor, mtm: MainThreadMarker) -> Bar {
    let view = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(800.0, BAR)));
    view.setWantsLayer(true);
    if let Some(l) = view.layer() {
        l.setBackgroundColor(Some(&panel.CGColor()));
    }
    let line = NSView::initWithFrame(NSView::alloc(mtm), NSRect::ZERO);
    line.setWantsLayer(true);
    if let Some(l) = line.layer() {
        l.setBackgroundColor(Some(&NSColor::separatorColor().CGColor()));
    }
    view.addSubview(&line);
    let tools: Vec<Retained<NSButton>> = TOOLS.iter().map(|(t, sym, tip)| view::icon_button(sym, tip, *t as isize, target, mtm)).collect();
    for b in &tools {
        view.addSubview(b);
    }
    let swatches: Vec<Retained<Swatch>> = (0..view::SWATCHES.len()).map(|i| Swatch::new(tab, i, mtm)).collect();
    for s in &swatches {
        view.addSubview(s);
    }
    let thumbs = view::icon_button("sidebar.left", "Page thumbnails", THUMBS_TOGGLE, target, mtm);
    view.addSubview(&thumbs);
    let name_label = label(name, 12.5, true, mtm);
    name_label.setTextColor(Some(&NSColor::labelColor()));
    view.addSubview(&name_label);
    let zoom = label("100%", 11.5, false, mtm);
    zoom.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(11.5, unsafe { objc2_app_kit::NSFontWeightRegular })));
    zoom.setTextColor(Some(&NSColor::secondaryLabelColor()));
    zoom.setAlignment(NSTextAlignment::Center);
    let undo = view::icon_button("arrow.uturn.backward", "Undo ⌘Z", UNDO, target, mtm);
    let redo = view::icon_button("arrow.uturn.forward", "Redo ⇧⌘Z", REDO, target, mtm);
    let right: Vec<(Retained<NSView>, f64, f64)> = vec![
        (Retained::into_super(Retained::into_super(view::icon_button("rotate.right", "Rotate page", ROTATE, target, mtm))), 28.0, 0.0),
        (Retained::into_super(Retained::into_super(view::icon_button("trash", "Delete page", DELETE_PAGE, target, mtm))), 28.0, 14.0),
        (Retained::into_super(Retained::into_super(view::icon_button("minus.magnifyingglass", "Zoom out", ZOOM_OUT, target, mtm))), 28.0, 0.0),
        (Retained::into_super(Retained::into_super(zoom.clone())), 46.0, 0.0),
        (Retained::into_super(Retained::into_super(view::icon_button("plus.magnifyingglass", "Zoom in", ZOOM_IN, target, mtm))), 28.0, 14.0),
        (Retained::into_super(Retained::into_super(undo.clone())), 28.0, 0.0),
        (Retained::into_super(Retained::into_super(redo.clone())), 28.0, 14.0),
        (Retained::into_super(Retained::into_super(view::text_button("Save", SAVE, true, target, mtm))), 58.0, 6.0),
        (Retained::into_super(Retained::into_super(view::text_button("Done", DONE, false, target, mtm))), 56.0, 0.0),
    ];
    for (v, _, _) in &right {
        view.addSubview(v);
    }
    Bar { view, line, tools, swatches, name: name_label, zoom, thumbs, undo, redo, right }
}

fn place(e: &Editor, frame: NSRect) {
    e.root.setFrame(frame);
    let (w, h) = (frame.size.width, frame.size.height);
    e.bar.view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, BAR)));
    e.bar.line.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, 1.0)));
    let side = if e.show_thumbs { THUMBS } else { 0.0 };
    if let Some(t) = &e.thumbs {
        t.setFrame(NSRect::new(NSPoint::new(0.0, BAR), NSSize::new(THUMBS, (h - BAR).max(0.0))));
        t.setHidden(!e.show_thumbs);
    }
    e.canvas.setFrame(NSRect::new(NSPoint::new(side, BAR), NSSize::new((w - side).max(0.0), (h - BAR).max(0.0))));
    e.canvas.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
    place_bar(&e.bar, w);
    if !e.placed.replace(true) {
        unsafe {
            let fit = e.canvas.scaleFactorForSizeToFit();
            e.canvas.setScaleFactor(if fit > 0.0 { fit.min(1.25) } else { 1.0 });
            e.canvas.layoutDocumentView();
        }
        scroll_top(&e.canvas);
        let c = e.canvas.clone();
        crate::hud::after(0.05, move || scroll_top(&c));
        crate::hud::after(1.5, crate::memory::relieve);
    }
    e.canvas.refresh_selbox(None);
}

fn scroll_top(c: &Canvas) {
    for sv in c.subviews().to_vec() {
        let Some(scroll) = sv.downcast_ref::<objc2_app_kit::NSScrollView>() else { continue };
        let (Some(doc), clip) = (scroll.documentView(), scroll.contentView()) else { continue };
        let b = clip.bounds();
        let y = if doc.isFlipped() { 0.0 } else { (doc.frame().size.height - b.size.height).max(0.0) };
        clip.scrollToPoint(NSPoint::new(b.origin.x, y));
        scroll.reflectScrolledClipView(&clip);
    }
}

fn place_bar(bar: &Bar, w: f64) {
    let y = (BAR - 28.0) / 2.0;
    bar.thumbs.setFrame(NSRect::new(NSPoint::new(10.0, y), NSSize::new(28.0, 28.0)));
    let mut x = w - 10.0;
    let mut right_start = x;
    let narrow = w < 900.0;
    for (v, width, gap) in bar.right.iter().rev() {
        let hide = narrow && *width == 46.0;
        x -= width;
        v.setFrame(NSRect::new(NSPoint::new(x, if *width == 46.0 { y + 6.0 } else { y }), NSSize::new(*width, if *width == 46.0 { 16.0 } else { 28.0 })));
        v.setHidden(hide);
        x -= gap + 2.0;
        right_start = x;
    }
    let tools_w = bar.tools.len() as f64 * 30.0 + 12.0 + bar.swatches.len() as f64 * 22.0;
    let left_end = 46.0;
    let mut cx = ((w - tools_w) / 2.0).max(left_end + 8.0);
    if cx + tools_w > right_start - 8.0 {
        cx = (right_start - 8.0 - tools_w).max(left_end);
    }
    for (i, b) in bar.tools.iter().enumerate() {
        b.setFrame(NSRect::new(NSPoint::new(cx + i as f64 * 30.0, y), NSSize::new(28.0, 28.0)));
    }
    let sx = cx + bar.tools.len() as f64 * 30.0 + 12.0;
    for (i, s) in bar.swatches.iter().enumerate() {
        s.setFrame(NSRect::new(NSPoint::new(sx + i as f64 * 22.0, y + 3.0), NSSize::new(22.0, 22.0)));
    }
    let name_w = (cx - left_end - 14.0).max(0.0);
    bar.name.setHidden(name_w < 60.0);
    let lh = bar.name.fittingSize().height.ceil();
    bar.name.setFrame(NSRect::new(NSPoint::new(left_end, ((BAR - lh) / 2.0).floor()), NSSize::new(name_w, lh)));
}

fn sync_bar(tab: Id) {
    with(tab, |e| {
        let tool = e.canvas.ivars().tool.get();
        let color = e.canvas.color_for(tool);
        let on = NSColor::colorWithSRGBRed_green_blue_alpha(0.8, 0.37, 0.53, 0.14).CGColor();
        for (i, b) in e.bar.tools.iter().enumerate() {
            let sel = i == tool as usize;
            if let Some(l) = b.layer() {
                l.setBackgroundColor(if sel { Some(&on) } else { None });
            }
            b.setContentTintColor(Some(&*if sel { view::accent() } else { NSColor::secondaryLabelColor() }));
        }
        let show_swatches = tool != Tool::Select || e.canvas.ivars().selected.borrow().is_some();
        for (i, s) in e.bar.swatches.iter().enumerate() {
            s.ivars().on.set(i == color);
            s.setHidden(!show_swatches);
            s.setNeedsDisplay(true);
        }
        e.bar.undo.setEnabled(!e.undo.is_empty());
        e.bar.redo.setEnabled(!e.redo.is_empty());
        if let Some(l) = e.bar.thumbs.layer() {
            l.setBackgroundColor(if e.show_thumbs { Some(&on) } else { None });
        }
        let pct = (unsafe { e.canvas.scaleFactor() } * 100.0).round();
        e.bar.zoom.setStringValue(&ns(&format!("{pct}%")));
        let title = if e.dirty { format!("{}  •", e.name) } else { e.name.clone() };
        e.bar.name.setStringValue(&ns(&title));
    });
}

fn set_tool(tab: Id, tool: Tool) {
    if let Some(c) = canvas(tab) {
        c.set_tool(tool);
    }
}

fn apply_color(a: &PDFAnnotation, color: &NSColor) {
    unsafe {
        if view::is_free_text(a) {
            a.setFontColor(Some(color));
        } else if a.r#type().is_some_and(|t| t.to_string().contains("Highlight")) {
            a.setColor(&color.blendedColorWithFraction_ofColor(0.35, &NSColor::whiteColor()).unwrap_or_else(|| objc2::Message::retain(color)));
        } else {
            a.setColor(color);
        }
    }
}

fn record(tab: Id, op: Op) {
    with(tab, |e| {
        e.undo.push(op);
        e.redo.clear();
        e.dirty = true;
    });
    sync_bar(tab);
    dispatch(Event::Async(Box::new(move |app| mark_runtime(app, tab, true))));
}

fn mark_dirty(tab: Id) {
    with(tab, |e| e.dirty = true);
    sync_bar(tab);
    dispatch(Event::Async(Box::new(move |app| mark_runtime(app, tab, true))));
}

fn mark_runtime(app: &mut App, tab: Id, dirty: bool) {
    if let Some(rt) = app.runtime.get_mut(&tab) {
        rt.dirty = dirty;
    }
}

fn can_undo(tab: Id, undo: bool) -> bool {
    with(tab, |e| if undo { !e.undo.is_empty() } else { !e.redo.is_empty() }).unwrap_or(false)
}

fn apply(doc: &PDFDocument, op: &Op, forward: bool) {
    unsafe {
        match op {
            Op::Add(p, a) => {
                if forward {
                    p.addAnnotation(a)
                } else {
                    p.removeAnnotation(a)
                }
            }
            Op::Remove(p, a) => {
                if forward {
                    p.removeAnnotation(a)
                } else {
                    p.addAnnotation(a)
                }
            }
            Op::Bounds(a, before, after) => a.setBounds(if forward { *after } else { *before }),
            Op::Replace(p, old, new) => {
                let (out, inn) = if forward { (old, new) } else { (new, old) };
                p.removeAnnotation(out);
                p.addAnnotation(inn);
            }
            Op::Text(a, before, after) => {
                let (s, r) = if forward { after } else { before };
                a.setContents(Some(&ns(s)));
                a.setBounds(*r);
            }
            Op::Color(a, before, after) => apply_color(a, if forward { after } else { before }),
            Op::Rotate(p, d) => p.setRotation((p.rotation() + if forward { *d } else { -*d }).rem_euclid(360)),
            Op::DeletePage(p, i) => {
                if forward {
                    doc.removePageAtIndex(*i)
                } else {
                    doc.insertPage_atIndex(p, *i)
                }
            }
            Op::Group(ops) => {
                if forward {
                    ops.iter().for_each(|o| apply(doc, o, true));
                } else {
                    ops.iter().rev().for_each(|o| apply(doc, o, false));
                }
            }
        }
    }
}

fn refresh_pages(e: &Editor) {
    unsafe {
        e.canvas.layoutDocumentView();
        if let Some(t) = &e.thumbs {
            t.setPDFView(None);
            t.setPDFView(Some(&e.canvas));
        }
    }
}

fn undo(tab: Id, back: bool) {
    let Some(c) = canvas(tab) else { return };
    c.commit_edit();
    c.deselect();
    with(tab, |e| {
        let op = if back { e.undo.pop() } else { e.redo.pop() };
        let Some(op) = op else { return };
        apply(&e.doc, &op, !back);
        if back {
            e.redo.push(op);
        } else {
            e.undo.push(op);
        }
        e.dirty = true;
        refresh_pages(e);
    });
    sync_bar(tab);
}

pub fn action(app: &mut App, tab: Id, tag: isize) {
    let Some(c) = canvas(tab) else { return };
    match tag {
        0..=7 => {
            let tool = TOOLS[tag as usize].0;
            if tool == Tool::Sign && (c.ivars().tool.get() == Tool::Sign || sign::load().is_none()) {
                sign::open_pad(app, tab);
                return;
            }
            c.set_tool(tool);
            if tool == Tool::Sign {
                toast(app, tab, "Click where your signature should go. Click Sign again to redraw it.");
            }
        }
        10..=14 => {
            c.set_color((tag - 10) as usize);
            sync_bar(tab);
        }
        ROTATE => {
            c.commit_edit();
            let page = unsafe { c.currentPage() };
            if let Some(p) = page {
                unsafe { p.setRotation((p.rotation() + 90).rem_euclid(360)) };
                record(tab, Op::Rotate(p, 90));
                with(tab, |e| refresh_pages(e));
            }
        }
        DELETE_PAGE => delete_page(app, tab, &c),
        THUMBS_TOGGLE => {
            let mtm = app.mtm;
            with(tab, |e| {
                e.show_thumbs = !e.show_thumbs;
                if e.thumbs.is_none() {
                    let t = unsafe { PDFThumbnailView::new(mtm) };
                    unsafe {
                        t.setPDFView(Some(&e.canvas));
                        t.setThumbnailSize(NSSize::new(96.0, 124.0));
                        t.setBackgroundColor(Some(&e.bg));
                    }
                    e.root.addSubview(&t);
                    e.thumbs = Some(t);
                }
                place(e, e.root.frame());
            });
            sync_bar(tab);
        }
        ZOOM_OUT => unsafe { c.zoomOut(None) },
        ZOOM_IN => unsafe { c.zoomIn(None) },
        UNDO => undo(tab, true),
        REDO => undo(tab, false),
        SAVE => save(app, tab, None),
        DONE => done(app, tab),
        _ => {}
    }
}

fn delete_page(app: &mut App, tab: Id, c: &Canvas) {
    c.commit_edit();
    c.deselect();
    let info = with(tab, |e| {
        let count = unsafe { e.doc.pageCount() };
        let page = unsafe { e.canvas.currentPage() };
        (count, page.map(|p| (unsafe { e.doc.indexForPage(&p) }, p)))
    });
    let Some((count, Some((index, page)))) = info else { return };
    if count <= 1 {
        toast(app, tab, "A PDF needs at least one page");
        return;
    }
    with(tab, |e| unsafe { e.doc.removePageAtIndex(index) });
    record(tab, Op::DeletePage(page, index));
    with(tab, |e| refresh_pages(e));
    toast(app, tab, &format!("Deleted page {}", index + 1));
}

fn unique_in(dir: &Path, name: &str) -> PathBuf {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    let mut p = dir.join(name);
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{stem} {n}{ext}"));
        n += 1;
    }
    p
}

pub enum After {
    Close,
    CloseTab,
}

pub fn save(app: &mut App, tab: Id, after: Option<After>) {
    let Some(c) = canvas(tab) else { return };
    c.commit_edit();
    let Some((data, target, is_new)) = with(tab, |e| {
        let data = unsafe { e.doc.dataRepresentation() }.map(|d| d.to_vec());
        let (target, is_new) = match (&e.path, &e.saved_to) {
            (Some(p), _) => (p.clone(), false),
            (None, Some(p)) => (p.clone(), false),
            (None, None) => {
                let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
                (unique_in(&Path::new(&home).join("Downloads"), &e.name), true)
            }
        };
        (data, target, is_new)
    }) else {
        return;
    };
    let Some(data) = data else {
        toast(app, tab, "Couldn't save this PDF");
        return;
    };
    let tmp = target.with_extension("pdf.atlas-tmp");
    let ok = std::fs::write(&tmp, &data).and_then(|_| std::fs::rename(&tmp, &target)).is_ok();
    if !ok {
        let _ = std::fs::remove_file(&tmp);
        toast(app, tab, "Couldn't save. Check that the file isn't read only.");
        return;
    }
    let local = with(tab, |e| {
        e.dirty = false;
        e.reload = true;
        if e.path.is_none() {
            e.saved_to = Some(target.clone());
        }
        e.path.is_some()
    })
    .unwrap_or(false);
    mark_runtime(app, tab, false);
    sync_bar(tab);
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if local {
        toast(app, tab, &format!("Saved {name}"));
    } else if is_new {
        toast(app, tab, &format!("Saved to Downloads as {name}"));
        dispatch(Event::DownloadsChanged);
    } else {
        toast(app, tab, &format!("Saved {name} in Downloads"));
    }
    match after {
        Some(After::Close) => close(app, tab),
        Some(After::CloseTab) => {
            close(app, tab);
            app.close_tab(tab);
        }
        None => {}
    }
}

fn done(app: &mut App, tab: Id) {
    if let Some(c) = canvas(tab) {
        c.commit_edit();
    }
    if with(tab, |e| e.dirty).unwrap_or(false) {
        ask(app, tab, false);
        return;
    }
    close(app, tab);
}

pub fn guard_close(app: &mut App, tab: Id) -> bool {
    if let Some(c) = canvas(tab) {
        c.commit_edit();
    }
    match with(tab, |e| e.dirty) {
        Some(true) => {
            ask(app, tab, true);
            true
        }
        Some(false) => {
            close(app, tab);
            false
        }
        None => false,
    }
}

fn ask(app: &mut App, tab: Id, closing_tab: bool) {
    let Some(w) = app.windows.iter().find(|w| w.visible_tabs().contains(&tab)).map(|w| w.window.clone()) else {
        close(app, tab);
        return;
    };
    let name = with(tab, |e| e.name.clone()).unwrap_or_default();
    let alert = NSAlert::new(app.mtm);
    alert.setMessageText(&ns(&format!("Save changes to “{name}”?")));
    alert.setInformativeText(&ns("Your annotations will be lost if you don't save them."));
    alert.addButtonWithTitle(&ns("Save"));
    alert.addButtonWithTitle(&ns("Don't Save"));
    alert.addButtonWithTitle(&ns("Cancel"));
    let block = RcBlock::new(move |resp: isize| {
        dispatch(Event::Async(Box::new(move |app| {
            if resp == NSAlertFirstButtonReturn {
                save(app, tab, Some(if closing_tab { After::CloseTab } else { After::Close }));
            } else if resp == NSAlertSecondButtonReturn {
                with(tab, |e| e.dirty = false);
                mark_runtime(app, tab, false);
                close(app, tab);
                if closing_tab {
                    app.close_tab(tab);
                }
            }
        })));
    });
    alert.beginSheetModalForWindow_completionHandler(&w, Some(&block));
}

fn drop_editor(app: &mut App, tab: Id) -> Option<Editor> {
    let ed = EDITORS.with(|e| e.borrow_mut().remove(&tab))?;
    ed.canvas.commit_edit();
    ed.root.removeFromSuperview();
    unsafe {
        if let Some(t) = &ed.thumbs {
            t.setPDFView(None);
        }
        ed.canvas.setDocument(None);
    }
    mark_runtime(app, tab, false);
    Some(ed)
}

pub fn close(app: &mut App, tab: Id) {
    let Some(ed) = drop_editor(app, tab) else { return };
    let wv = app.runtime.get(&tab).and_then(|r| r.webview.clone());
    if let Some(wv) = &wv {
        wv.setHidden(false);
    }
    match (&ed.path, &ed.saved_to) {
        (None, Some(saved)) => {
            let url = objc2_foundation::NSURL::fileURLWithPath(&ns(&saved.to_string_lossy()));
            if let Some(u) = url.absoluteString() {
                app.navigate(tab, &u.to_string());
            }
        }
        _ if ed.reload => {
            if let Some(wv) = &wv {
                unsafe { wv.reloadFromOrigin() };
            }
        }
        _ => {}
    }
    drop(ed);
    let wins: Vec<Id> = app.windows.iter().filter(|w| w.visible_tabs().contains(&tab)).map(|w| w.id).collect();
    for w in wins {
        app.layout(w);
        if let Some(bw) = app.window(w) {
            bw.focus_content();
        }
    }
    crate::memory::relieve();
    crate::hud::after(2.0, crate::memory::relieve);
}

pub fn open_path(app: &mut App, win: Id, path: &str) {
    let url = objc2_foundation::NSURL::fileURLWithPath(&ns(path));
    let Some(u) = url.absoluteString().map(|s| s.to_string()) else { return };
    let existing = app.session.all_placed_tabs().into_iter().find(|t| app.session.tabs.get(t).is_some_and(|d| d.url == u));
    let tab = match existing {
        Some(t) => t,
        None => {
            let loc = app.active_tab(Some(win)).and_then(|a| match app.session.locate(a) {
                Some(Location::Unpinned { space, index }) => Some(Location::Unpinned { space, index: index + 1 }),
                _ => None,
            });
            app.create_tab(win, &u, loc)
        }
    };
    app.select_tab(win, tab);
    PDF_TABS.with(|p| p.borrow_mut().insert(tab));
    edit(app, win);
}

pub fn dev(app: &mut App, v: &serde_json::Value) {
    let win = app.target_window();
    let Some(tab) = v["tab"].as_u64().or(app.active_tab(win)) else { return };
    let op = v["pdf"].as_str().unwrap_or("");
    let out = v["out"].as_str().map(String::from);
    if op == "edit" {
        if let Some(w) = win {
            edit(app, w);
        }
        return;
    }
    if op == "action" {
        action(app, tab, v["arg"].as_i64().unwrap_or(0) as isize);
        return;
    }
    if op == "offer" {
        crate::docedit::offer(app, v["path"].as_str().unwrap_or(""));
        return;
    }
    if op == "openIn" {
        if let Some(w) = win {
            crate::docedit::open_in_atlas(app, w, v["path"].as_str().unwrap_or(""));
        }
        return;
    }
    if op == "pad" {
        let strokes: Vec<Vec<NSPoint>> = v["strokes"]
            .as_array()
            .map(|a| a.iter().map(|s| s.as_array().map(|p| p.iter().map(|q| NSPoint::new(q[0].as_f64().unwrap_or(0.0), q[1].as_f64().unwrap_or(0.0))).collect()).unwrap_or_default()).collect())
            .unwrap_or_default();
        sign::dev_draw(strokes, v["save"].as_bool().unwrap_or(false));
        return;
    }
    let Some(c) = canvas(tab) else { return };
    let doc = with(tab, |e| e.doc.clone());
    let Some(doc) = doc else { return };
    let page_of = |i: u64| unsafe { doc.pageAtIndex(i as usize) };
    match op {
        "down" | "drag" | "up" | "click" => {
            let Some(page) = page_of(v["page"].as_u64().unwrap_or(0)) else { return };
            let pt = NSPoint::new(v["x"].as_f64().unwrap_or(0.0), v["y"].as_f64().unwrap_or(0.0));
            let vp = unsafe { c.convertPoint_fromPage(pt, &page) };
            let loc = c.convertPoint_toView(vp, None);
            let Some(window) = c.window() else { return };
            let num = window.windowNumber();
            let clicks = v["clicks"].as_i64().unwrap_or(1) as isize;
            let make = |t| {
                objc2_app_kit::NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                    t,
                    loc,
                    objc2_app_kit::NSEventModifierFlags::empty(),
                    0.0,
                    num,
                    None,
                    0,
                    clicks,
                    1.0,
                )
            };
            use objc2_app_kit::NSEventType as T;
            match op {
                "down" => {
                    if let Some(e) = make(T::LeftMouseDown) {
                        let _: () = unsafe { msg_send![&*c, mouseDown: &*e] };
                    }
                }
                "drag" => {
                    if let Some(e) = make(T::LeftMouseDragged) {
                        let _: () = unsafe { msg_send![&*c, mouseDragged: &*e] };
                    }
                }
                "up" => {
                    if let Some(e) = make(T::LeftMouseUp) {
                        let _: () = unsafe { msg_send![&*c, mouseUp: &*e] };
                    }
                }
                _ => {
                    if let (Some(d), Some(u)) = (make(T::LeftMouseDown), make(T::LeftMouseUp)) {
                        objc2_app_kit::NSApplication::sharedApplication(app.mtm).postEvent_atStart(&u, false);
                        let _: () = unsafe { msg_send![&*c, mouseDown: &*d] };
                    }
                }
            }
        }
        "select" => {
            let Some(page) = page_of(v["page"].as_u64().unwrap_or(0)) else { return };
            let range = objc2_foundation::NSRange::new(v["from"].as_u64().unwrap_or(0) as usize, v["len"].as_u64().unwrap_or(10) as usize);
            if let Some(sel) = unsafe { page.selectionForRange(range) } {
                unsafe { c.setCurrentSelection(Some(&sel)) };
                c.apply_markup();
            }
        }
        "type" => {
            let text = v["text"].as_str().unwrap_or("");
            if let Some(r) = c.window().and_then(|w| w.firstResponder()) {
                let _: () = unsafe { msg_send![&*r, insertText: &*ns(text)] };
            }
        }
        "probe" => {
            for sv in c.subviews().to_vec() {
                let name = sv.class().name().to_str().unwrap_or("").to_string();
                eprintln!("PROBE sub {name} frame {:?}", sv.frame());
                if let Some(sc) = sv.downcast_ref::<objc2_app_kit::NSScrollView>() {
                    eprintln!("PROBE insets {:?} auto {} clip {:?} doc {:?}", sc.contentInsets(), sc.automaticallyAdjustsContentInsets(), sc.contentView().bounds(), sc.documentView().map(|d| d.frame()));
                }
            }
        }
        "commit" => {
            c.commit_edit();
            if let Some(w) = c.window() {
                w.makeFirstResponder(Some(&c));
            }
        }
        "key" => {
            let code = v["code"].as_u64().unwrap_or(51) as u16;
            let chars = ns(v["chars"].as_str().unwrap_or("\u{8}"));
            let num = c.window().map(|w| w.windowNumber()).unwrap_or(0);
            let ev = objc2_app_kit::NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                objc2_app_kit::NSEventType::KeyDown, NSPoint::new(0.0, 0.0), objc2_app_kit::NSEventModifierFlags::empty(), 0.0, num, None, &chars, &chars, false, code,
            );
            if let Some(ev) = ev {
                let _: () = unsafe { msg_send![&*c, keyDown: &*ev] };
            }
        }
        "dump" => {
            let mut pages = Vec::new();
            for i in 0..unsafe { doc.pageCount() } {
                let Some(p) = (unsafe { doc.pageAtIndex(i) }) else { continue };
                let annots: Vec<serde_json::Value> = unsafe { p.annotations() }
                    .to_vec()
                    .iter()
                    .map(|a| unsafe {
                        let b = a.bounds();
                        serde_json::json!({
                            "type": a.r#type().map(|t| t.to_string()),
                            "bounds": [b.origin.x.round(), b.origin.y.round(), b.size.width.round(), b.size.height.round()],
                            "contents": a.contents().map(|t| t.to_string()),
                            "value": a.widgetStringValue().map(|t| t.to_string()),
                        })
                    })
                    .collect();
                pages.push(serde_json::json!({ "rotation": unsafe { p.rotation() }, "annotations": annots }));
            }
            let state = with(tab, |e| serde_json::json!({ "dirty": e.dirty, "undo": e.undo.len(), "redo": e.redo.len(), "tool": c.ivars().tool.get() as u8, "scale": unsafe { c.scaleFactor() } }));
            if let Some(out) = out {
                let _ = std::fs::write(out, serde_json::json!({ "pages": pages, "state": state }).to_string());
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_file_urls() {
        assert_eq!(file_path("file:///Users/a/My%20Doc.pdf"), Some(PathBuf::from("/Users/a/My Doc.pdf")));
        assert_eq!(file_path("https://x.com/a.pdf"), None);
        assert!(looks_pdf("https://x.com/a.PDF?x=1"));
        assert!(!looks_pdf("https://x.com/a.html"));
    }

    #[test]
    fn picks_free_names() {
        let dir = std::env::temp_dir().join(format!("atlas-pdf-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.pdf"), b"x").unwrap();
        assert_eq!(unique_in(&dir, "a.pdf"), dir.join("a 2.pdf"));
        assert_eq!(unique_in(&dir, "b.pdf"), dir.join("b.pdf"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
