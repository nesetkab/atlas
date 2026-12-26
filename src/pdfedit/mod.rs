mod bar;
mod sign;
mod thumbs;
pub mod view;

use crate::app::{dispatch, App, Event, TabEvent};
use crate::state::{Id, Location};
use crate::util::ns;
use bar::{Bar, FindBar, BAR};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, AllocAnyThread, DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSApplication, NSAutoresizingMaskOptions, NSColor, NSEventModifierFlags, NSView};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSError, NSHTTPCookie, NSMutableURLRequest, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSPoint, NSRect,
    NSSize, NSString, NSStringCompareOptions, NSURLResponse, NSURLSession, NSURL,
};
use objc2_pdf_kit::{PDFAnnotation, PDFDisplayMode, PDFDocument, PDFPage, PDFSelection, PDFView, PDFViewDelegate};
use objc2_web_kit::WKWebView;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
pub(crate) use view::symbol;
use view::{Canvas, EditorRoot, Target};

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
    (Tool::Select, "cursorarrow", "Select text, links and forms"),
    (Tool::Highlight, "highlighter", "Highlight text"),
    (Tool::Underline, "underline", "Underline text"),
    (Tool::Strike, "strikethrough", "Strike through text"),
    (Tool::Pen, "pencil", "Draw"),
    (Tool::Text, "character.textbox", "Text box"),
    (Tool::Note, "note.text", "Note"),
    (Tool::Sign, "signature", "Signature"),
];

const THUMBS: f64 = 148.0;

pub enum Op {
    Add(Retained<PDFPage>, Retained<PDFAnnotation>),
    Remove(Retained<PDFPage>, Retained<PDFAnnotation>),
    Bounds(Retained<PDFAnnotation>, NSRect, NSRect),
    Replace(Retained<PDFPage>, Retained<PDFAnnotation>, Retained<PDFAnnotation>),
    Text(Retained<PDFAnnotation>, (String, NSRect), (String, NSRect)),
    Color(Retained<PDFAnnotation>, Retained<NSColor>, Retained<NSColor>),
    Font(Retained<PDFAnnotation>, (f64, NSRect), (f64, NSRect)),
    Rotate(Retained<PDFPage>, isize),
    DeletePage(Retained<PDFPage>, usize),
    Group(Vec<Op>),
}

struct Editor {
    root: Retained<EditorRoot>,
    canvas: Retained<Canvas>,
    thumbs: Option<thumbs::Strip>,
    bg: Retained<NSColor>,
    bar: Bar,
    find: FindBar,
    _target: Retained<Target>,
    _links: Retained<LinkDelegate>,
    doc: Retained<PDFDocument>,
    path: Option<PathBuf>,
    url: String,
    name: String,
    saved_to: Option<PathBuf>,
    dirty: bool,
    undo: Vec<Op>,
    redo: Vec<Op>,
    show_thumbs: bool,
    two_up: bool,
    matches: Vec<Retained<PDFSelection>>,
    current: usize,
    observers: Vec<Retained<AnyObject>>,
    placed: Cell<bool>,
}

impl Drop for Editor {
    fn drop(&mut self) {
        for o in self.observers.drain(..) {
            unsafe { NSNotificationCenter::defaultCenter().removeObserver(&o) };
        }
    }
}

thread_local! {
    static EDITORS: RefCell<HashMap<Id, Editor>> = RefCell::new(HashMap::new());
    static PDF_TABS: RefCell<HashSet<Id>> = RefCell::new(HashSet::new());
    static PENDING: RefCell<HashSet<Id>> = RefCell::new(HashSet::new());
    static LOADING: RefCell<HashSet<Id>> = RefCell::new(HashSet::new());
}

pub struct LinkIvars {
    tab: Cell<Id>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasPdfLinks"]
    #[ivars = LinkIvars]
    pub struct LinkDelegate;

    unsafe impl NSObjectProtocol for LinkDelegate {}

    unsafe impl PDFViewDelegate for LinkDelegate {
        #[unsafe(method(PDFViewWillClickOnLink:withURL:))]
        fn will_click(&self, _sender: &PDFView, url: &NSURL) {
            let Some(target) = url.absoluteString().map(|s| s.to_string()) else { return };
            let tab = self.ivars().tab.get();
            let cmd = NSApplication::sharedApplication(self.mtm()).currentEvent().is_some_and(|e| e.modifierFlags().contains(NSEventModifierFlags::Command));
            dispatch(Event::Async(Box::new(move |app| follow_link(app, tab, &target, cmd))));
        }
    }
);

fn follow_link(app: &mut App, tab: Id, url: &str, new_tab: bool) {
    if new_tab {
        dispatch(Event::Tab { tab, ev: TabEvent::OpenUrl { url: url.to_string(), foreground: false } });
        return;
    }
    let page = app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
    if url.starts_with("http") || (url.starts_with("file:") && page.starts_with("file:")) {
        app.navigate(tab, url);
    } else if !url.starts_with("file:") {
        crate::applinks::open(app, tab, &page, url, true);
    }
}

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
        if b[i] == b'%' && i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            let hex = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
            out.push(hex(b[i + 1]) << 4 | hex(b[i + 2]));
            i += 3;
            continue;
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

fn hidden(tab: Id) -> bool {
    active(tab) || PENDING.with(|p| p.borrow().contains(&tab))
}

pub fn note_response(webview: &WKWebView, mime: Option<String>) {
    let Some(tab) = crate::tab::tab_for(webview) else { return };
    let pdf = mime.is_some_and(|m| m.eq_ignore_ascii_case("application/pdf"));
    PDF_TABS.with(|p| if pdf { p.borrow_mut().insert(tab) } else { p.borrow_mut().remove(&tab) });
    PENDING.with(|p| if pdf { p.borrow_mut().insert(tab) } else { p.borrow_mut().remove(&tab) });
    dispatch(Event::Async(Box::new(move |app| relayout(app, tab))));
}

fn relayout(app: &mut App, tab: Id) {
    let wins: Vec<Id> = app.windows.iter().filter(|w| w.mounted.iter().any(|(t, _)| *t == tab)).map(|w| w.id).collect();
    for w in wins {
        layout(app, w);
    }
}

fn displaying_pdf(wv: &WKWebView) -> bool {
    let sel = objc2::sel!(_isDisplayingPDF);
    wv.respondsToSelector(sel) && unsafe { msg_send![wv, _isDisplayingPDF] }
}

pub fn on_tab(app: &mut App, tab: Id, ev: &TabEvent) {
    match ev {
        TabEvent::Url(url) => {
            let shown = with(tab, |e| e.url.clone());
            if shown.is_some_and(|s| !url.is_empty() && *url != s) {
                let dirty = with(tab, |e| e.dirty).unwrap_or(false);
                if dirty {
                    toast(app, tab, "Left the PDF with unsaved annotations");
                }
                close(app, tab);
            }
        }
        TabEvent::Finished => {
            let wv = app.runtime.get(&tab).and_then(|r| r.webview.clone());
            let pdf = wv.as_deref().is_some_and(displaying_pdf) || PDF_TABS.with(|p| p.borrow().contains(&tab));
            if pdf {
                PDF_TABS.with(|p| p.borrow_mut().insert(tab));
                if !active(tab) {
                    auto_open(app, tab);
                }
            } else if PENDING.with(|p| p.borrow_mut().remove(&tab)) {
                relayout(app, tab);
            }
        }
        TabEvent::Failed { .. } | TabEvent::Crashed => {
            if PENDING.with(|p| p.borrow_mut().remove(&tab)) {
                relayout(app, tab);
            }
        }
        _ => {}
    }
}

pub fn tick(app: &mut App) {
    let gone: Vec<Id> = EDITORS.with(|e| {
        e.borrow()
            .iter()
            .filter(|(t, ed)| !app.session.tabs.contains_key(t) || (!ed.dirty && app.runtime.get(t).is_none_or(|r| r.webview.is_none())))
            .map(|(t, _)| *t)
            .collect()
    });
    for t in gone {
        close(app, t);
    }
    PDF_TABS.with(|p| p.borrow_mut().retain(|t| app.session.tabs.contains_key(t)));
    PENDING.with(|p| p.borrow_mut().retain(|t| app.runtime.get(t).is_some_and(|r| r.webview.is_some())));
}

pub fn layout(app: &App, win: Id) {
    let Some(w) = app.window(win) else { return };
    let mounted: Vec<(Id, Retained<WKWebView>)> = w.mounted.clone();
    let visible = w.visible_tabs();
    for (tab, wv) in &mounted {
        let hide = hidden(*tab);
        if wv.isHidden() != hide {
            wv.setHidden(hide);
        }
    }
    EDITORS.with(|e| {
        for (tab, ed) in e.borrow().iter() {
            let shown = mounted.iter().find(|(id, _)| id == tab && visible.contains(id));
            match shown {
                Some((_, wv)) => {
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
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, _arg: &serde_json::Value) -> bool {
    let Some(win) = win else { return false };
    match name {
        "editPdf" => edit(app, win),
        _ => return false,
    }
    true
}

pub fn intercept(app: &mut App, win: Option<Id>, name: &str) -> bool {
    let shown = |t: &Id| with(*t, |e| e.root.window().is_some()).unwrap_or(false);
    let Some(tab) = app.active_tab(win).filter(shown) else { return false };
    let Some(c) = canvas(tab) else { return false };
    match name {
        "zoomIn" => unsafe { c.zoomIn(None) },
        "zoomOut" => unsafe { c.zoomOut(None) },
        "zoomReset" => unsafe { c.setAutoScales(true) },
        "save" => save(app, tab, false),
        "print" => print(&c),
        "find" => open_find(tab),
        "findNext" => step(tab, 1),
        "findPrev" => step(tab, -1),
        "reload" | "hardReload" => {
            if with(tab, |e| e.dirty).unwrap_or(false) {
                toast(app, tab, "Save or undo your annotations before reloading");
                return true;
            }
            close(app, tab);
            PENDING.with(|p| p.borrow_mut().insert(tab));
            return false;
        }
        _ => return false,
    }
    true
}

fn print(c: &Canvas) {
    let info = objc2_app_kit::NSPrintInfo::sharedPrintInfo();
    unsafe { c.printWithInfo_autoRotate(&info, true) };
}

pub fn edit(app: &mut App, win: Id) {
    let Some(tab) = app.active_tab(Some(win)) else { return };
    if let Some(c) = canvas(tab) {
        if let Some(w) = app.window(win) {
            w.window.makeFirstResponder(Some(&c));
        }
        return;
    }
    if !is_pdf(app, tab) {
        crate::hud::toast(app, win, "This tab isn't showing a PDF");
        return;
    }
    auto_open(app, tab);
}

fn auto_open(app: &mut App, tab: Id) {
    if active(tab) || LOADING.with(|l| l.borrow().contains(&tab)) {
        return;
    }
    let url = app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
    if let Some(path) = file_path(&url).filter(|p| p.exists()) {
        let doc = NSURL::fileURLWithPath(&ns(&path.to_string_lossy()));
        match unsafe { PDFDocument::initWithURL(PDFDocument::alloc(), &doc) } {
            Some(d) => start(app, tab, d, Some(path)),
            None => give_up(app, tab),
        }
        return;
    }
    LOADING.with(|l| l.borrow_mut().insert(tab));
    PENDING.with(|p| p.borrow_mut().insert(tab));
    relayout(app, tab);
    let wv = app.runtime.get(&tab).and_then(|r| r.webview.clone());
    let sel = objc2::sel!(_getMainResourceDataWithCompletionHandler:);
    match wv.filter(|w| w.respondsToSelector(sel)) {
        Some(wv) => {
            let url = url.clone();
            let cell = Cell::new(Some(url));
            let block = RcBlock::new(move |data: *mut NSData, _err: *mut NSError| {
                let Some(url) = cell.take() else { return };
                let bytes = (!data.is_null()).then(|| unsafe { (*data).to_vec() }).filter(|b| is_pdf_bytes(b));
                dispatch(Event::Async(Box::new(move |app| match bytes {
                    Some(b) => fetched(app, tab, Some(b)),
                    None if url.starts_with("http") => fetch(app, tab, &url),
                    None => fetched(app, tab, None),
                })));
            });
            let _: () = unsafe { msg_send![&*wv, _getMainResourceDataWithCompletionHandler: &*block] };
        }
        None if url.starts_with("http") => fetch(app, tab, &url),
        None => fetched(app, tab, None),
    }
}

fn give_up(app: &mut App, tab: Id) {
    LOADING.with(|l| l.borrow_mut().remove(&tab));
    PENDING.with(|p| p.borrow_mut().remove(&tab));
    relayout(app, tab);
}

fn is_pdf_bytes(b: &[u8]) -> bool {
    b.windows(5).take(1024).any(|w| w == b"%PDF-")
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
    let doc = bytes.filter(|b| is_pdf_bytes(b)).and_then(|b| unsafe { PDFDocument::initWithData(PDFDocument::alloc(), &NSData::with_bytes(&b)) });
    match doc {
        Some(d) => start(app, tab, d, None),
        None => give_up(app, tab),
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

fn observe(name: &'static objc2_foundation::NSNotificationName, canvas: &Canvas, tab: Id) -> Retained<AnyObject> {
    let block = RcBlock::new(move |_n: NonNull<NSNotification>| {
        dispatch(Event::Async(Box::new(move |_app| sync_bar(tab))));
    });
    let token = unsafe { NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(Some(name), Some(canvas), None, &block) };
    unsafe { Retained::cast_unchecked(token) }
}

fn start(app: &mut App, tab: Id, doc: Retained<PDFDocument>, path: Option<PathBuf>) {
    let mtm = app.mtm;
    LOADING.with(|l| l.borrow_mut().remove(&tab));
    if unsafe { doc.isLocked() } {
        give_up(app, tab);
        return;
    }
    let name = file_name(app, tab, path.as_deref());
    if let Some(t) = app.session.tabs.get_mut(&tab).filter(|t| t.title.is_empty()) {
        t.title = name.clone();
    }
    let root = EditorRoot::new(tab, mtm);
    let dark = is_dark(app);
    let (bg, panel) = colors(dark);
    let canvas = Canvas::new(tab, NSRect::new(NSPoint::new(0.0, BAR), NSSize::new(600.0, 600.0)), mtm);
    let links: Retained<LinkDelegate> = unsafe { msg_send![super(LinkDelegate::alloc(mtm).set_ivars(LinkIvars { tab: Cell::new(tab) })), init] };
    unsafe {
        canvas.setDocument(Some(&doc));
        canvas.setDisplayMode(PDFDisplayMode::SinglePageContinuous);
        canvas.setDisplaysPageBreaks(true);
        canvas.setBackgroundColor(&bg);
        canvas.setDelegate(Some(ProtocolObject::from_ref(&*links)));
    }
    let target = Target::new(tab, mtm);
    let web = path.is_none();
    let bar = bar::build(tab, &target, &panel, web, mtm);
    let find = bar::build_find(tab, &target, &panel, mtm);
    root.addSubview(&bar.view);
    root.addSubview(&canvas);
    root.addSubview(&find.view);
    let observers = unsafe {
        vec![
            observe(objc2_pdf_kit::PDFViewScaleChangedNotification, &canvas, tab),
            observe(objc2_pdf_kit::PDFViewPageChangedNotification, &canvas, tab),
        ]
    };
    let editor = Editor {
        root,
        canvas: canvas.clone(),
        thumbs: None,
        bg,
        bar,
        find,
        _target: target,
        _links: links,
        doc,
        path,
        url: app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default(),
        name,
        saved_to: None,
        dirty: false,
        undo: Vec::new(),
        redo: Vec::new(),
        show_thumbs: false,
        two_up: false,
        matches: Vec::new(),
        current: 0,
        observers,
        placed: Cell::new(false),
    };
    paint(&editor, dark);
    EDITORS.with(|e| e.borrow_mut().insert(tab, editor));
    PENDING.with(|p| p.borrow_mut().remove(&tab));
    let wins: Vec<Id> = app.windows.iter().filter(|w| w.visible_tabs().contains(&tab)).map(|w| w.id).collect();
    for w in wins {
        layout(app, w);
        if let Some(bw) = app.window(w) {
            if !bw.overlay {
                bw.window.makeFirstResponder(Some(&canvas));
            }
        }
    }
    sync_bar(tab);
    app.mark_tab(tab);
}

fn place(e: &Editor, frame: NSRect) {
    e.root.setFrame(frame);
    let (w, h) = (frame.size.width, frame.size.height);
    bar::place(&e.bar, w);
    let side = if e.show_thumbs { THUMBS } else { 0.0 };
    if let Some(t) = &e.thumbs {
        t.scroll.setFrame(NSRect::new(NSPoint::new(0.0, BAR), NSSize::new(THUMBS, (h - BAR).max(0.0))));
        t.scroll.setHidden(!e.show_thumbs);
        thumbs::layout(t, &e.doc);
    }
    e.canvas.setFrame(NSRect::new(NSPoint::new(side, BAR), NSSize::new((w - side).max(0.0), (h - BAR).max(0.0))));
    e.canvas.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
    let fs = e.find.view.frame().size;
    e.find.view.setFrame(NSRect::new(NSPoint::new(w - fs.width - 12.0, BAR + 10.0), fs));
    if !e.placed.replace(true) {
        unsafe {
            e.canvas.setAutoScales(true);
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

fn is_dark(app: &App) -> bool {
    app.windows.first().is_some_and(|w| crate::hud::is_dark(&w.backdrop.view))
}

fn colors(dark: bool) -> (Retained<NSColor>, Retained<NSColor>) {
    if dark {
        (NSColor::colorWithSRGBRed_green_blue_alpha(0.094, 0.078, 0.125, 1.0), NSColor::colorWithSRGBRed_green_blue_alpha(0.133, 0.102, 0.18, 1.0))
    } else {
        (NSColor::colorWithSRGBRed_green_blue_alpha(0.95, 0.94, 0.97, 1.0), NSColor::whiteColor())
    }
}

fn paint(e: &Editor, dark: bool) {
    use objc2_app_kit::NSAppearanceCustomization;
    let look = objc2_app_kit::NSAppearance::appearanceNamed(unsafe { if dark { objc2_app_kit::NSAppearanceNameDarkAqua } else { objc2_app_kit::NSAppearanceNameAqua } });
    e.root.setAppearance(look.as_deref());
    let (_, panel) = colors(dark);
    if let Some(l) = e.root.layer() {
        l.setBackgroundColor(Some(&panel.CGColor()));
    }
    unsafe { e.canvas.setBackgroundColor(&e.bg) };
    if let Some(t) = &e.thumbs {
        thumbs::set_background(t, &e.bg);
    }
    bar::paint(&e.bar, &e.find, &panel, dark);
}

pub fn restyle(app: &App) {
    let dark = is_dark(app);
    let tabs: Vec<Id> = EDITORS.with(|eds| {
        let mut eds = eds.borrow_mut();
        for e in eds.values_mut() {
            e.bg = colors(dark).0;
            paint(e, dark);
        }
        eds.keys().copied().collect()
    });
    for t in tabs {
        sync_bar(t);
    }
}

fn sync_bar(tab: Id) {
    with(tab, |e| {
        let tool = e.canvas.ivars().tool.get();
        let color = e.canvas.color_for(tool);
        for (i, b) in e.bar.tools.iter().enumerate() {
            bar::set_on(b, i == tool as usize);
        }
        let editing = e.canvas.ivars().edit.borrow().as_ref().is_some_and(|x| view::is_free_text(&x.annot));
        let picked = e.canvas.ivars().selected.borrow().as_ref().and_then(|(a, _)| view::swatch_index(a));
        let color = if editing { e.canvas.color_for(Tool::Text) } else { picked.unwrap_or(color) };
        let show = editing || bar::tool_shows_colors(tool) || e.canvas.ivars().selected.borrow().is_some();
        e.bar.color.ivars().value.set(color);
        e.bar.color.setHidden(!show || e.bar.squeezed.get());
        e.bar.color.setNeedsDisplay(true);
        let size = e.canvas.text_size_now();
        e.bar.size.setHidden(size.is_none() || e.bar.squeezed.get());
        if let Some(sz) = size {
            e.bar.size.ivars().value.set(sz.round() as usize);
        }
        e.bar.size.setNeedsDisplay(true);
        e.bar.undo.setEnabled(!e.undo.is_empty());
        e.bar.redo.setEnabled(!e.redo.is_empty());
        bar::set_on(&e.bar.thumbs, e.show_thumbs);
        bar::set_on(&e.bar.layout, e.two_up);
        bar::set_on(&e.bar.find, !e.find.view.isHidden());
        let pct = (unsafe { e.canvas.scaleFactor() } * 100.0).round();
        e.bar.zoom.setStringValue(&ns(&format!("{pct}%")));
        let count = unsafe { e.doc.pageCount() };
        let current = unsafe { e.canvas.currentPage() }.map(|p| unsafe { e.doc.indexForPage(&p) } + 1).unwrap_or(1);
        if let Some(t) = &mut e.thumbs {
            thumbs::select(t, current - 1);
        }
        let editing = e.bar.page.currentEditor().is_some();
        if !editing {
            e.bar.page.setStringValue(&ns(&current.to_string()));
        }
        e.bar.pages.setStringValue(&ns(&format!("/ {count}")));
        let web = e.path.is_none();
        let title = if web { "Download" } else { "Save" };
        bar::set_primary(&e.bar.save, title, web || e.dirty);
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
    changed(tab, &op);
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
            Op::Font(a, before, after) => {
                let (size, r) = if forward { after } else { before };
                a.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize(*size)));
                a.setBounds(*r);
            }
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

fn refresh_pages(tab: Id) {
    with(tab, |e| {
        unsafe { e.canvas.layoutDocumentView() };
        if let Some(t) = &mut e.thumbs {
            thumbs::reload(t, &e.doc, &e._target, objc2::MainThreadMarker::new().unwrap());
        }
    });
    fill_thumbs(tab);
    sync_bar(tab);
}

fn fill_thumbs(tab: Id) {
    let more = with(tab, |e| {
        let doc = e.doc.clone();
        e.thumbs.as_mut().is_some_and(|t| thumbs::fill_more(t, &doc))
    });
    if more == Some(true) {
        crate::hud::after(0.0, move || fill_thumbs(tab));
    }
}

fn op_pages(op: &Op, out: &mut Vec<Retained<PDFPage>>) {
    let annot_page = |a: &PDFAnnotation| unsafe { a.page() };
    match op {
        Op::Add(p, _) | Op::Remove(p, _) | Op::Replace(p, _, _) => out.push(p.clone()),
        Op::Bounds(a, ..) | Op::Text(a, ..) | Op::Color(a, ..) | Op::Font(a, ..) => out.extend(annot_page(a)),
        Op::Rotate(..) | Op::DeletePage(..) => {}
        Op::Group(ops) => ops.iter().for_each(|o| op_pages(o, out)),
    }
}

fn redraw_thumbs(tab: Id, pages: Vec<Retained<PDFPage>>) {
    crate::hud::after(0.05, move || {
        with(tab, |e| {
            let Some(t) = &e.thumbs else { return };
            for p in &pages {
                let i = unsafe { e.doc.indexForPage(p) };
                if i < unsafe { e.doc.pageCount() } && i < t.filled {
                    thumbs::render(t, &e.doc, i);
                }
            }
        });
    });
}

fn changed(tab: Id, op: &Op) {
    if matches!(op, Op::Rotate(..) | Op::DeletePage(..)) || matches!(op, Op::Group(ops) if ops.iter().any(|o| matches!(o, Op::Rotate(..) | Op::DeletePage(..)))) {
        refresh_pages(tab);
    } else {
        let mut pages = Vec::new();
        op_pages(op, &mut pages);
        redraw_thumbs(tab, pages);
    }
}

fn undo(tab: Id, back: bool) {
    let Some(c) = canvas(tab) else { return };
    c.commit_edit();
    c.deselect();
    let pages = with(tab, |e| {
        let op = if back { e.undo.pop() } else { e.redo.pop() };
        let op = op?;
        apply(&e.doc, &op, !back);
        let structural = matches!(op, Op::Rotate(..) | Op::DeletePage(..) | Op::Group(_));
        let mut pages = Vec::new();
        op_pages(&op, &mut pages);
        if back {
            e.redo.push(op);
        } else {
            e.undo.push(op);
        }
        e.dirty = true;
        unsafe { e.canvas.layoutDocumentView() };
        Some((structural, pages))
    })
    .flatten();
    match pages {
        Some((true, _)) => refresh_pages(tab),
        Some((false, pages)) => redraw_thumbs(tab, pages),
        None => {}
    }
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
        10..=17 => {
            c.set_color((tag - 10) as usize);
            sync_bar(tab);
        }
        101..=199 => {
            c.set_text_size((tag - 100) as f64);
            sync_bar(tab);
        }
        bar::ROTATE => {
            c.commit_edit();
            if let Some(p) = unsafe { c.currentPage() } {
                unsafe { p.setRotation((p.rotation() + 90).rem_euclid(360)) };
                record(tab, Op::Rotate(p, 90));
            }
        }
        bar::DELETE_PAGE => delete_page(app, tab, &c),
        bar::THUMBS_TOGGLE => {
            let mtm = app.mtm;
            with(tab, |e| {
                e.show_thumbs = !e.show_thumbs;
                if e.thumbs.is_none() {
                    let mut t = thumbs::build(&e.bg, mtm);
                    e.root.addSubview(&t.scroll);
                    thumbs::reload(&mut t, &e.doc, &e._target, mtm);
                    e.thumbs = Some(t);
                }
                place(e, e.root.frame());
            });
            fill_thumbs(tab);
            sync_bar(tab);
        }
        bar::ZOOM_OUT => unsafe { c.zoomOut(None) },
        bar::ZOOM_IN => unsafe { c.zoomIn(None) },
        bar::UNDO => undo(tab, true),
        bar::REDO => undo(tab, false),
        bar::SAVE => save(app, tab, false),
        bar::FIND => {
            if with(tab, |e| e.find.view.isHidden()).unwrap_or(true) {
                open_find(tab);
            } else {
                close_find(tab);
            }
        }
        bar::FIND_NEXT => step(tab, 1),
        bar::FIND_PREV => step(tab, -1),
        bar::FIND_CLOSE => close_find(tab),
        bar::LAYOUT => {
            with(tab, |e| {
                e.two_up = !e.two_up;
                unsafe {
                    e.canvas.setDisplayMode(if e.two_up { PDFDisplayMode::TwoUpContinuous } else { PDFDisplayMode::SinglePageContinuous });
                    e.canvas.setAutoScales(true);
                }
            });
            sync_bar(tab);
        }
        bar::PRINT => print(&c),
        bar::PREVIEW => open_in_preview(app, tab),
        t if t >= thumbs::PAGE => {
            with(tab, |e| {
                if let Some(p) = unsafe { e.doc.pageAtIndex((t - thumbs::PAGE) as usize) } {
                    unsafe { e.canvas.goToPage(&p) };
                }
            });
            sync_bar(tab);
        }
        bar::PAGE_JUMP => {
            with(tab, |e| {
                let n = e.bar.page.stringValue().to_string().trim().parse::<usize>().unwrap_or(0);
                let count = unsafe { e.doc.pageCount() };
                if n >= 1 && n <= count {
                    if let Some(p) = unsafe { e.doc.pageAtIndex(n - 1) } {
                        unsafe { e.canvas.goToPage(&p) };
                    }
                }
                if let Some(w) = e.canvas.window() {
                    w.makeFirstResponder(Some(&e.canvas));
                }
            });
            sync_bar(tab);
        }
        _ => {}
    }
}

fn open_find(tab: Id) {
    with(tab, |e| {
        e.find.view.setHidden(false);
        if let Some(w) = e.canvas.window() {
            w.makeFirstResponder(Some(&e.find.field));
        }
        if let Some(ed) = e.find.field.currentEditor() {
            unsafe { ed.selectAll(None) };
        }
    });
    sync_bar(tab);
}

fn close_find(tab: Id) {
    with(tab, |e| {
        e.find.view.setHidden(true);
        e.matches.clear();
        unsafe { e.canvas.setHighlightedSelections(None) };
        if let Some(w) = e.canvas.window() {
            w.makeFirstResponder(Some(&e.canvas));
        }
    });
    sync_bar(tab);
}

pub fn find_query(tab: Id, q: &str) {
    with(tab, |e| {
        e.matches = if q.trim().is_empty() {
            Vec::new()
        } else {
            unsafe { e.doc.findString_withOptions(&ns(q), NSStringCompareOptions::CaseInsensitiveSearch) }.to_vec()
        };
        e.current = 0;
        let hl = NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 0.85, 0.2, 0.55);
        for m in &e.matches {
            unsafe { m.setColor(Some(&hl)) };
        }
        let list = NSArray::from_retained_slice(&e.matches);
        unsafe { e.canvas.setHighlightedSelections(if e.matches.is_empty() { None } else { Some(&list) }) };
    });
    show_match(tab);
}

fn step(tab: Id, delta: isize) {
    if with(tab, |e| e.find.view.isHidden()).unwrap_or(true) {
        open_find(tab);
        return;
    }
    with(tab, |e| {
        let n = e.matches.len() as isize;
        if n > 0 {
            e.current = (e.current as isize + delta).rem_euclid(n) as usize;
        }
    });
    show_match(tab);
}

fn show_match(tab: Id) {
    with(tab, |e| {
        let text = e.find.field.stringValue().to_string();
        let label = match e.matches.len() {
            0 if text.trim().is_empty() => String::new(),
            0 => "No matches".into(),
            n => format!("{} of {n}", e.current + 1),
        };
        e.find.count.setStringValue(&ns(&label));
        if let Some(m) = e.matches.get(e.current) {
            unsafe {
                e.canvas.goToSelection(m);
                e.canvas.setCurrentSelection_animate(Some(m), true);
            }
        }
    });
    sync_bar(tab);
}

fn open_in_preview(app: &mut App, tab: Id) {
    let Some((path, data, name)) = with(tab, |e| (e.path.clone().or(e.saved_to.clone()).filter(|_| !e.dirty), unsafe { e.doc.dataRepresentation() }.map(|d| d.to_vec()), e.name.clone())) else {
        return;
    };
    let file = match path {
        Some(p) => p,
        None => {
            let dir = crate::util::data_dir().join("preview");
            let _ = std::fs::create_dir_all(&dir);
            let p = dir.join(&name);
            if data.is_none_or(|d| std::fs::write(&p, d).is_err()) {
                toast(app, tab, "Couldn't hand this PDF to Preview");
                return;
            }
            p
        }
    };
    let _ = std::process::Command::new("/usr/bin/open").arg("-a").arg("Preview").arg(&file).spawn();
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

pub fn save(app: &mut App, tab: Id, then_close: bool) {
    let Some(c) = canvas(tab) else { return };
    c.commit_edit();
    let Some((data, target, is_new)) = with(tab, |e| {
        let data = unsafe { e.doc.dataRepresentation() }.map(|d| d.to_vec());
        let (target, is_new) = match (&e.path, &e.saved_to) {
            (Some(p), _) => (p.clone(), false),
            (None, Some(p)) if p.exists() => (p.clone(), false),
            _ => {
                (unique_in(&crate::util::user_home().join("Downloads"), &e.name), true)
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
        toast(app, tab, &format!("Updated {name} in Downloads"));
    }
    if then_close {
        close(app, tab);
        app.close_tab(tab);
    }
}

pub fn unsaved() -> Vec<Id> {
    let tabs: Vec<Id> = EDITORS.with(|e| e.borrow().keys().copied().collect());
    for t in &tabs {
        if let Some(c) = canvas(*t) {
            c.commit_edit();
        }
    }
    tabs.into_iter().filter(|t| with(*t, |e| e.dirty).unwrap_or(false)).collect()
}

pub fn guard_close(app: &mut App, tab: Id) -> bool {
    if let Some(c) = canvas(tab) {
        c.commit_edit();
    }
    match with(tab, |e| e.dirty) {
        Some(true) => {
            ask(app, tab);
            true
        }
        Some(false) => {
            close(app, tab);
            false
        }
        None => false,
    }
}

fn ask(app: &mut App, tab: Id) {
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
                save(app, tab, true);
            } else if resp == NSAlertSecondButtonReturn {
                with(tab, |e| e.dirty = false);
                mark_runtime(app, tab, false);
                close(app, tab);
                app.close_tab(tab);
            }
        })));
    });
    alert.beginSheetModalForWindow_completionHandler(&w, Some(&block));
}

pub fn close(app: &mut App, tab: Id) {
    let Some(ed) = EDITORS.with(|e| e.borrow_mut().remove(&tab)) else { return };
    ed.canvas.commit_edit();
    ed.root.removeFromSuperview();
    unsafe {
        ed.canvas.setDelegate(None);
        ed.canvas.setDocument(None);
    }
    drop(ed);
    mark_runtime(app, tab, false);
    let wins: Vec<Id> = app.windows.iter().filter(|w| w.mounted.iter().any(|(t, _)| *t == tab)).map(|w| w.id).collect();
    for w in wins {
        layout(app, w);
    }
    crate::memory::relieve();
    crate::hud::after(2.0, crate::memory::relieve);
}

pub fn open_path(app: &mut App, win: Id, path: &str) {
    let url = NSURL::fileURLWithPath(&ns(path));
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
    PDF_TABS.with(|p| p.borrow_mut().insert(tab));
    PENDING.with(|p| p.borrow_mut().insert(tab));
    app.select_tab(win, tab);
    auto_open(app, tab);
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
    if op == "jump" {
        with(tab, |e| e.bar.page.setStringValue(&ns(&v["page"].as_u64().unwrap_or(1).to_string())));
        action(app, tab, bar::PAGE_JUMP);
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
        "knobdrag" => {
            let Some(start) = c.knob_point() else { return };
            let Some(window) = c.window() else { return };
            let num = window.windowNumber();
            let (dx, dy) = (v["dx"].as_f64().unwrap_or(0.0), v["dy"].as_f64().unwrap_or(0.0));
            use objc2_app_kit::NSEventType as T;
            let make = |t, p: NSPoint| {
                objc2_app_kit::NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                    t, p, objc2_app_kit::NSEventModifierFlags::empty(), 0.0, num, None, 0, 1, 1.0,
                )
            };
            let end = NSPoint::new(start.x + dx, start.y - dy);
            let mid = NSPoint::new(start.x + dx / 2.0, start.y - dy / 2.0);
            if let (Some(d), Some(m), Some(e), Some(u)) = (make(T::LeftMouseDown, start), make(T::LeftMouseDragged, mid), make(T::LeftMouseDragged, end), make(T::LeftMouseUp, end)) {
                unsafe {
                    let _: () = msg_send![&*c, mouseDown: &*d];
                    let _: () = msg_send![&*c, mouseDragged: &*m];
                    let _: () = msg_send![&*c, mouseDragged: &*e];
                    let _: () = msg_send![&*c, mouseUp: &*u];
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
        assert_eq!(percent_decode("%a\u{e9}%41%+1"), "%a\u{e9}A%+1");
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
