use crate::app::{dispatch, App, Event};
use crate::hud::{label, raise, HudView, Style};
use crate::state::Id;
use crate::util::ns;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSButton, NSColor, NSControl, NSControlTextEditingDelegate, NSEventModifierFlags, NSFocusRingType, NSFont,
    NSFontWeightMedium, NSFontWeightRegular, NSImage, NSImageSymbolConfiguration, NSTextAlignment, NSTextField, NSTextFieldDelegate,
    NSTextView,
};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

const FIND_JS: &str = include_str!("ui/find.js");
const WIDTH: f64 = 372.0;
const HEIGHT: f64 = 38.0;

pub struct FindIvars {
    window: Cell<Id>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasFindDelegate"]
    #[ivars = FindIvars]
    pub struct FindDelegate;

    unsafe impl NSObjectProtocol for FindDelegate {}

    unsafe impl NSControlTextEditingDelegate for FindDelegate {
        #[unsafe(method(controlTextDidChange:))]
        fn text_changed(&self, n: &NSNotification) {
            let Some(obj) = n.object() else { return };
            let Some(field) = obj.downcast_ref::<NSTextField>() else { return };
            let q = field.stringValue().to_string();
            dispatch(Event::Ui { window: self.ivars().window.get(), msg: json!({ "t": "findQuery", "q": q }) });
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn do_command(&self, _control: &NSControl, _tv: &NSTextView, command: Sel) -> bool {
            handle_command(self.ivars().window.get(), command)
        }
    }

    unsafe impl NSTextFieldDelegate for FindDelegate {}

    impl FindDelegate {
        #[unsafe(method(findNext:))]
        fn next(&self, _sender: Option<&AnyObject>) {
            dispatch(Event::Ui { window: self.ivars().window.get(), msg: json!({ "t": "findStep", "dir": 1 }) });
        }

        #[unsafe(method(findPrev:))]
        fn prev(&self, _sender: Option<&AnyObject>) {
            dispatch(Event::Ui { window: self.ivars().window.get(), msg: json!({ "t": "findStep", "dir": -1 }) });
        }

        #[unsafe(method(findClose:))]
        fn close(&self, _sender: Option<&AnyObject>) {
            dispatch(Event::Ui { window: self.ivars().window.get(), msg: json!({ "t": "findClose" }) });
        }
    }
);

fn handle_command(win: Id, command: Sel) -> bool {
    if command == sel!(insertNewline:) {
        let mtm = MainThreadMarker::new().unwrap();
        let shift = NSApplication::sharedApplication(mtm)
            .currentEvent()
            .is_some_and(|e| e.modifierFlags().contains(NSEventModifierFlags::Shift));
        dispatch(Event::Ui { window: win, msg: json!({ "t": "findStep", "dir": if shift { -1 } else { 1 } }) });
        true
    } else if command == sel!(cancelOperation:) {
        dispatch(Event::Ui { window: win, msg: json!({ "t": "findClose" }) });
        true
    } else {
        false
    }
}

struct Bar {
    view: Retained<HudView>,
    field: Retained<NSTextField>,
    count: Retained<NSTextField>,
    _delegate: Retained<FindDelegate>,
    tab: Option<Id>,
    open: bool,
    seq: u64,
}

thread_local! {
    static BARS: RefCell<HashMap<Id, Bar>> = RefCell::new(HashMap::new());
    static QUERY: RefCell<String> = const { RefCell::new(String::new()) };
}

fn button(symbol: &str, tip: &str, action: Sel, target: &FindDelegate, mtm: MainThreadMarker) -> Retained<NSButton> {
    let config = NSImageSymbolConfiguration::configurationWithPointSize_weight(12.0, unsafe { NSFontWeightMedium });
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(symbol), Some(&ns(tip)))
        .and_then(|i| i.imageWithSymbolConfiguration(&config))
        .unwrap_or_else(|| NSImage::new());
    let b = unsafe { NSButton::buttonWithImage_target_action(&image, Some(target as &AnyObject), Some(action), mtm) };
    b.setBordered(false);
    b.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    b.setToolTip(Some(&ns(tip)));
    b.setRefusesFirstResponder(true);
    b
}

fn create(win: Id, mtm: MainThreadMarker) -> Bar {
    let view = HudView::new(Style::Panel, mtm);
    view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH, HEIGHT)));
    let delegate: Retained<FindDelegate> =
        unsafe { msg_send![super(FindDelegate::alloc(mtm).set_ivars(FindIvars { window: Cell::new(win) })), init] };
    let field = NSTextField::new(mtm);
    field.setBezeled(false);
    field.setBordered(false);
    field.setDrawsBackground(false);
    field.setFocusRingType(NSFocusRingType::None);
    field.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe { NSFontWeightRegular })));
    field.setPlaceholderString(Some(&ns("Find on page")));
    field.setUsesSingleLineMode(true);
    unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
    let fh = field.sizeThatFits(NSSize::new(200.0, 100.0)).height.ceil();
    field.setFrame(NSRect::new(NSPoint::new(12.0, ((HEIGHT - fh) / 2.0).floor()), NSSize::new(206.0, fh)));
    view.addSubview(&field);
    let count = label("", 11.5, false, mtm);
    count.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(11.5, unsafe { NSFontWeightRegular })));
    count.setTextColor(Some(&NSColor::tertiaryLabelColor()));
    count.setAlignment(NSTextAlignment::Right);
    let ch = count.sizeThatFits(NSSize::new(100.0, 100.0)).height.ceil().max(14.0);
    count.setFrame(NSRect::new(NSPoint::new(222.0, ((HEIGHT - ch) / 2.0).floor()), NSSize::new(70.0, ch)));
    view.addSubview(&count);
    let items = [
        ("chevron.up", "Previous match", sel!(findPrev:)),
        ("chevron.down", "Next match", sel!(findNext:)),
        ("xmark", "Close", sel!(findClose:)),
    ];
    for (i, (symbol, tip, action)) in items.into_iter().enumerate() {
        let b = button(symbol, tip, action, &delegate, mtm);
        b.setFrame(NSRect::new(NSPoint::new(298.0 + i as f64 * 24.0, (HEIGHT - 24.0) / 2.0), NSSize::new(24.0, 24.0)));
        view.addSubview(&b);
    }
    view.setHidden(true);
    Bar { view, field, count, _delegate: delegate, tab: None, open: false, seq: 0 }
}

fn with_bar<R>(win: Id, f: impl FnOnce(&mut Bar) -> R) -> Option<R> {
    BARS.with(|b| b.borrow_mut().get_mut(&win).map(f))
}

pub fn is_open(win: Id) -> bool {
    with_bar(win, |b| b.open).unwrap_or(false)
}

pub fn layout(app: &App, win: Id) {
    let Some(w) = app.window(win) else { return };
    let rect = w.content_rect(app.session.settings.sidebar_width, app.session.settings.sidebar_right);
    let active = w.active;
    let frame = w
        .tab_frames(app.session.settings.sidebar_width, app.session.settings.sidebar_right)
        .into_iter()
        .find(|(t, _)| Some(*t) == active)
        .map(|(_, f)| f)
        .unwrap_or(rect);
    with_bar(win, |bar| {
        if bar.open {
            bar.view.setFrameOrigin(NSPoint::new(frame.origin.x + frame.size.width - WIDTH - 12.0, frame.origin.y + 12.0));
        }
    });
}

pub fn open(app: &mut App, win: Id) {
    let Some(tab) = app.active_tab(Some(win)) else { return };
    let mtm = app.mtm;
    BARS.with(|b| {
        b.borrow_mut().retain(|id, _| app.window(*id).is_some());
        b.borrow_mut().entry(win).or_insert_with(|| create(win, mtm));
    });
    let was_open = is_open(win);
    let query = QUERY.with(|q| q.borrow().clone());
    with_bar(win, |bar| {
        bar.open = true;
        bar.tab = Some(tab);
        if !was_open {
            bar.field.setStringValue(&ns(&query));
            bar.count.setStringValue(&ns(""));
        }
        bar.view.setHidden(false);
        bar.view.setAlphaValue(1.0);
    });
    layout(app, win);
    if let Some(w) = app.window(win) {
        with_bar(win, |bar| {
            raise(w, &bar.view);
            if !was_open {
                crate::hud::rise(&bar.view, -6.0, crate::hud::BASE);
            }
            w.window.makeFirstResponder(Some(&bar.field));
            unsafe { bar.field.selectText(None) };
        });
    }
    if !was_open && !query.is_empty() {
        search(app, win, &query);
    } else if !was_open {
        seed_from_selection(app, win, tab);
    }
}

fn seed_from_selection(app: &App, win: Id, tab: Id) {
    let Some(wv) = app.runtime.get(&tab).and_then(|r| r.webview.clone()) else { return };
    let js = format!("{FIND_JS};atlasFind.selection()");
    crate::content::eval_atlas(&wv, &js, move |res| {
        let Some(s) = res.filter(|s| !s.is_empty()) else { return };
        dispatch(Event::Async(Box::new(move |app: &mut App| {
            if with_bar(win, |b| b.open && b.field.stringValue().to_string().is_empty()).unwrap_or(false) {
                with_bar(win, |b| {
                    b.field.setStringValue(&ns(&s));
                    unsafe { b.field.selectText(None) };
                });
                search(app, win, &s);
            }
        })));
    });
}

pub fn search(app: &App, win: Id, q: &str) {
    QUERY.with(|cell| *cell.borrow_mut() = q.to_string());
    with_bar(win, |b| {
        if b.field.stringValue().to_string() != q {
            b.field.setStringValue(&ns(q));
        }
    });
    run(app, win, format!("atlasFind.run({})", json!(q)));
}

pub fn step(app: &mut App, win: Id, dir: i32) {
    if !is_open(win) {
        open(app, win);
    }
    let q = with_bar(win, |b| b.field.stringValue().to_string()).unwrap_or_default();
    if q.is_empty() {
        return;
    }
    run(app, win, format!("atlasFind.go({}, {dir})", json!(q)));
}

fn showing_pdf(wv: &objc2_web_kit::WKWebView) -> bool {
    if !wv.respondsToSelector(objc2::sel!(_isDisplayingPDF)) {
        return false;
    }
    let on: objc2::runtime::Bool = unsafe { objc2::msg_send![wv, _isDisplayingPDF] };
    on.as_bool()
}

fn native_find(wv: &objc2_web_kit::WKWebView, win: Id, q: &str, backwards: bool) {
    let mtm = MainThreadMarker::new().unwrap();
    let config = unsafe { objc2_web_kit::WKFindConfiguration::new(mtm) };
    unsafe {
        config.setBackwards(backwards);
        config.setWraps(true);
        config.setCaseSensitive(false);
    }
    let block = block2::RcBlock::new(move |result: std::ptr::NonNull<objc2_web_kit::WKFindResult>| {
        let found = unsafe { result.as_ref().matchFound() };
        with_bar(win, |b| {
            let empty = b.field.stringValue().to_string().is_empty();
            b.count.setStringValue(&ns(if empty { "" } else if found { "Found" } else { "No matches" }));
            let color = if !found && !empty { NSColor::systemRedColor() } else { NSColor::tertiaryLabelColor() };
            b.count.setTextColor(Some(&color));
        });
    });
    unsafe { wv.findString_withConfiguration_completionHandler(&ns(q), Some(&config), &block) };
}

fn run(app: &App, win: Id, call: String) {
    let Some(tab) = with_bar(win, |b| b.tab).flatten() else { return };
    let Some(wv) = app.runtime.get(&tab).and_then(|r| r.webview.clone()) else { return };
    if showing_pdf(&wv) {
        let q = with_bar(win, |b| b.field.stringValue().to_string()).unwrap_or_default();
        if !q.is_empty() {
            native_find(&wv, win, &q, call.contains(", -1)"));
        }
        return;
    }
    let Some(seq) = with_bar(win, |b| {
        b.seq += 1;
        b.seq
    }) else {
        return;
    };
    let source = format!("{FIND_JS};{call}");
    crate::content::eval_atlas(&wv, &source, move |res| {
        let Some(text) = res else { return };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return };
        let count = v["count"].as_i64().unwrap_or(0);
        let index = v["index"].as_i64().unwrap_or(-1);
        with_bar(win, |b| {
            if b.seq != seq || !b.open {
                return;
            }
            let q = b.field.stringValue().to_string();
            let label = if q.is_empty() {
                String::new()
            } else if count == 0 {
                "No matches".to_string()
            } else {
                format!("{} of {}{}", index + 1, count, if count >= 5000 { "+" } else { "" })
            };
            b.count.setStringValue(&ns(&label));
            let color = if count == 0 && !q.is_empty() { NSColor::systemRedColor() } else { NSColor::tertiaryLabelColor() };
            b.count.setTextColor(Some(&color));
        });
    });
}

pub fn close(app: &mut App, win: Id, refocus: bool) {
    let Some(tab) = with_bar(win, |b| {
        let t = b.tab.take();
        if b.open {
            b.open = false;
            crate::hud::fade(&b.view, 0.0, crate::hud::FAST);
            crate::hud::after(crate::hud::FAST + 0.01, move || {
                with_bar(win, |b| {
                    if !b.open {
                        b.view.setHidden(true);
                    }
                });
            });
        }
        t
    })
    .flatten() else {
        return;
    };
    if let Some(wv) = app.runtime.get(&tab).and_then(|r| r.webview.clone()) {
        crate::content::eval_atlas(&wv, "window.atlasFind ? atlasFind.clear() : ''", |_| {});
    }
    if refocus {
        if let Some(w) = app.window(win) {
            w.focus_content();
        }
    }
}
