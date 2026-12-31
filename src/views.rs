use crate::app::{dispatch, App, Event};
use crate::state::{Id, Location, SavedLittle, SavedWindow};
use crate::util::{host_of, ns};
use crate::window::{BrowserWindow, RootView, WindowKind, GAP, MIN_PANE, POPUP_BAR};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSApplication, NSBezelStyle,
    NSBezierPath, NSButton, NSCellImagePosition, NSColor, NSEvent, NSEventMask, NSEventModifierFlags, NSFont, NSFontWeightMedium,
    NSImage, NSImageSymbolConfiguration, NSLineBreakMode, NSScreen, NSTextField, NSView, NSWorkspace,
};
use objc2_foundation::{NSBundle, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ptr::NonNull;
use std::rc::Rc;
use std::time::Instant;

const PEEK_HEADER: f64 = 38.0;
const MAX_PANES: usize = 4;

thread_local! {
    static MONITORS: RefCell<Vec<Retained<AnyObject>>> = const { RefCell::new(Vec::new()) };
    static PICK: RefCell<HashMap<Id, Option<Instant>>> = RefCell::new(HashMap::new());
    static HOVER: RefCell<Option<(Id, String)>> = const { RefCell::new(None) };
    static TARGET: RefCell<Option<Retained<PeekTarget>>> = const { RefCell::new(None) };
}

define_class!(
    #[unsafe(super(NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasPeekBackdrop"]
    #[ivars = Cell<Id>]
    pub struct PeekBackdrop;

    impl PeekBackdrop {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn can_move_window(&self) -> bool {
            false
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            let win = self.ivars().get();
            dispatch(Event::Async(Box::new(move |app| {
                close_peek(app, win);
            })));
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            NSColor::colorWithWhite_alpha(0.0, 0.24).setFill();
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(self.bounds(), 8.0, 8.0).fill();
        }
    }
);

define_class!(
    #[unsafe(super(NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasPeekHeader"]
    pub struct PeekHeader;

    impl PeekHeader {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn can_move_window(&self) -> bool {
            false
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {}

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let b = self.bounds();
            NSColor::windowBackgroundColor().setFill();
            NSBezierPath::fillRect(b);
            NSColor::separatorColor().setFill();
            NSBezierPath::fillRect(NSRect::new(NSPoint::new(0.0, b.size.height - 1.0), NSSize::new(b.size.width, 1.0)));
        }
    }
);

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasPeekTarget"]
    pub struct PeekTarget;

    unsafe impl NSObjectProtocol for PeekTarget {}

    impl PeekTarget {
        #[unsafe(method(peekOpen:))]
        fn peek_open(&self, sender: &NSButton) {
            let win = sender.tag() as Id;
            dispatch(Event::Async(Box::new(move |app| peek_to_tab(app, win))));
        }

        #[unsafe(method(peekClose:))]
        fn peek_close(&self, sender: &NSButton) {
            let win = sender.tag() as Id;
            dispatch(Event::Async(Box::new(move |app| {
                close_peek(app, win);
            })));
        }
    }
);

fn target(mtm: MainThreadMarker) -> Retained<PeekTarget> {
    TARGET.with(|t| t.borrow_mut().get_or_insert_with(|| unsafe { msg_send![PeekTarget::alloc(mtm), init] }).clone())
}

fn symbol(name: &str, size: f64) -> Option<Retained<NSImage>> {
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(name), None)?;
    let config = NSImageSymbolConfiguration::configurationWithPointSize_weight(size, unsafe { NSFontWeightMedium });
    image.imageWithSymbolConfiguration(&config)
}

pub struct Peek {
    pub tab: Id,
    pub webview: Retained<WKWebView>,
    backdrop: Retained<PeekBackdrop>,
    card: Retained<RootView>,
    clip: Retained<RootView>,
    header: Retained<PeekHeader>,
    label: Retained<NSTextField>,
    open: Retained<NSButton>,
    close: Retained<NSButton>,
}

impl Peek {
    fn new(win: Id, tab: Id, webview: Retained<WKWebView>, mtm: MainThreadMarker) -> Self {
        let backdrop: Retained<PeekBackdrop> = unsafe { msg_send![super(PeekBackdrop::alloc(mtm).set_ivars(Cell::new(win))), initWithFrame: NSRect::ZERO] };
        let card: Retained<RootView> = unsafe { msg_send![RootView::alloc(mtm), initWithFrame: NSRect::ZERO] };
        card.setWantsLayer(true);
        let shadow = objc2_app_kit::NSShadow::new();
        shadow.setShadowColor(Some(&NSColor::colorWithWhite_alpha(0.0, 0.32)));
        shadow.setShadowBlurRadius(28.0);
        shadow.setShadowOffset(NSSize::new(0.0, -8.0));
        card.setShadow(Some(&shadow));
        let clip: Retained<RootView> = unsafe { msg_send![RootView::alloc(mtm), initWithFrame: NSRect::ZERO] };
        clip.setWantsLayer(true);
        if let Some(layer) = clip.layer() {
            layer.setCornerRadius(10.0);
            layer.setMasksToBounds(true);
        }
        card.addSubview(&clip);
        let header: Retained<PeekHeader> = unsafe { msg_send![PeekHeader::alloc(mtm), initWithFrame: NSRect::ZERO] };
        clip.addSubview(&header);
        let label = NSTextField::labelWithString(&ns(""), mtm);
        label.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe { NSFontWeightMedium })));
        label.setTextColor(Some(&NSColor::secondaryLabelColor()));
        label.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        header.addSubview(&label);
        let t = target(mtm);
        let open = match symbol("arrow.up.left.and.arrow.down.right", 11.0) {
            Some(img) => unsafe { NSButton::buttonWithTitle_image_target_action(&ns("Open as Tab"), &img, Some(&t), Some(sel!(peekOpen:)), mtm) },
            None => unsafe { NSButton::buttonWithTitle_target_action(&ns("Open as Tab"), Some(&t), Some(sel!(peekOpen:)), mtm) },
        };
        let close = match symbol("xmark", 11.0) {
            Some(img) => unsafe { NSButton::buttonWithImage_target_action(&img, Some(&t), Some(sel!(peekClose:)), mtm) },
            None => unsafe { NSButton::buttonWithTitle_target_action(&ns("Close"), Some(&t), Some(sel!(peekClose:)), mtm) },
        };
        for b in [&open, &close] {
            b.setBezelStyle(NSBezelStyle::AccessoryBarAction);
            b.setShowsBorderOnlyWhileMouseInside(true);
            b.setTag(win as isize);
            b.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe { NSFontWeightMedium })));
            b.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
            header.addSubview(b);
        }
        open.setImagePosition(NSCellImagePosition::ImageLeading);
        open.setToolTip(Some(&ns("Open as Tab")));
        close.setToolTip(Some(&ns("Close (Esc)")));
        if let Some(layer) = webview.layer() {
            layer.setCornerRadius(0.0);
        }
        webview.removeFromSuperview();
        crate::window::follow_system(&webview);
        clip.addSubview(&webview);
        Peek { tab, webview, backdrop, card, clip, header, label, open, close }
    }

    fn layout(&self, content: NSRect) {
        self.backdrop.setFrame(content);
        let ix = (content.size.width * 0.06).max(18.0).round();
        let iy = (content.size.height * 0.05).max(14.0).round();
        let size = NSSize::new(content.size.width - ix * 2.0, content.size.height - iy * 2.0);
        self.card.setFrame(NSRect::new(NSPoint::new(content.origin.x + ix, content.origin.y + iy), size));
        self.clip.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), size));
        self.header.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(size.width, PEEK_HEADER)));
        self.webview.setFrame(NSRect::new(NSPoint::new(0.0, PEEK_HEADER), NSSize::new(size.width, size.height - PEEK_HEADER)));
        let close = NSSize::new(26.0, 24.0);
        let cx = size.width - 8.0 - close.width;
        let by = ((PEEK_HEADER - 1.0 - close.height) / 2.0).round();
        self.close.setFrame(NSRect::new(NSPoint::new(cx, by), close));
        let ow = self.open.fittingSize().width.max(90.0) + 6.0;
        let ox = cx - 4.0 - ow;
        self.open.setFrame(NSRect::new(NSPoint::new(ox, by), NSSize::new(ow, close.height)));
        let lh = 16.0;
        self.label.setFrame(NSRect::new(NSPoint::new(14.0, ((PEEK_HEADER - 1.0 - lh) / 2.0).round()), NSSize::new((ox - 24.0).max(40.0), lh)));
    }

    fn attach(&self, root: &RootView) {
        root.addSubview(&self.backdrop);
        root.addSubview(&self.card);
    }

    fn animate_in(&self) {
        self.backdrop.setAlphaValue(0.0);
        self.card.setAlphaValue(0.0);
        let frame = self.card.frame();
        if !crate::hud::reduce_motion() {
            self.card.setFrameOrigin(NSPoint::new(frame.origin.x, frame.origin.y + 14.0));
        }
        crate::hud::animate(crate::hud::BASE, || {
            self.backdrop.animator().setAlphaValue(1.0);
            self.card.animator().setAlphaValue(1.0);
            self.card.animator().setFrameOrigin(frame.origin);
        });
    }

    fn animate_out(self, done: impl FnOnce() + 'static) {
        crate::hud::animate(crate::hud::FAST, || {
            self.backdrop.animator().setAlphaValue(0.0);
            self.card.animator().setAlphaValue(0.0);
        });
        crate::hud::after(crate::hud::FAST + 0.01, move || {
            self.remove();
            done();
        });
    }

    fn remove(&self) {
        self.backdrop.removeFromSuperview();
        self.card.removeFromSuperview();
        self.webview.removeFromSuperview();
    }

    fn set_url(&self, url: &str) {
        let host = host_of(url);
        self.label.setStringValue(&ns(if host.is_empty() { url } else { host }));
    }
}

pub fn init() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let _ = mtm;
    let mouse = RcBlock::new(|ev: NonNull<NSEvent>| -> *mut NSEvent {
        let event = unsafe { ev.as_ref() };
        let num = event.windowNumber();
        let point = event.locationInWindow();
        dispatch(Event::Async(Box::new(move |app| focus_pane_at(app, num, point))));
        ev.as_ptr()
    });
    let keys = RcBlock::new(|ev: NonNull<NSEvent>| -> *mut NSEvent {
        let event = unsafe { ev.as_ref() };
        let mods = event.modifierFlags() & NSEventModifierFlags::DeviceIndependentFlagsMask;
        if event.keyCode() != 53 || !mods.is_empty() {
            return ev.as_ptr();
        }
        let num = event.windowNumber();
        let handled = Rc::new(Cell::new(false));
        let h = handled.clone();
        dispatch(Event::Async(Box::new(move |app| {
            let win = app.windows.iter().find(|w| w.window.windowNumber() == num && w.peek.is_some() && !w.overlay).map(|w| w.id);
            if let Some(win) = win {
                h.set(close_peek(app, win));
            }
        })));
        if handled.get() { std::ptr::null_mut() } else { ev.as_ptr() }
    });
    MONITORS.with(|m| {
        let mut m = m.borrow_mut();
        unsafe {
            m.extend(NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::LeftMouseDown, &mouse));
            m.extend(NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &keys));
        }
    });
}

pub fn on_ui(app: &mut App, win: Id, t: &str, msg: &Value) -> bool {
    match t {
        "littleToMain" => little_to_main(app, win),
        "devLog" => eprintln!("DEVLOG {win} {}", msg["v"]),
        "peekOpenTab" => peek_to_tab(app, win),
        "splitRemove" => {
            if let Some(id) = msg["id"].as_u64() {
                split_remove(app, win, id);
            }
        }
        _ => return false,
    }
    true
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, arg: &Value) -> bool {
    match name {
        "littleArc" => {
            let url = arg.as_str().map(|s| app.resolve(s)).unwrap_or_default();
            open_little(app, &url);
            return true;
        }
        "toggleLittle" => {
            toggle_little(app);
            return true;
        }
        "makeWebApp" => {
            if let (Some(w), Some(t)) = (win, app.active_tab(win)) {
                crate::webapps::create(app, w, t);
            }
            return true;
        }
        "toggleOnTop" => {
            if let Some(w) = win.and_then(|w| app.window(w)) {
                let on = w.window.level() == 0;
                w.window.setLevel(if on { 3 } else { 0 });
                let id = w.id;
                crate::hud::toast(app, id, if on { "Window stays on top" } else { "Window no longer on top" });
                app.mark_full();
            }
            return true;
        }
        "openFile" => {
            match win.filter(|w| app.window(*w).is_some_and(|w| w.kind == WindowKind::Little)) {
                Some(w) => little_to_main(app, w),
                None => open_file(app, win),
            }
            return true;
        }
        "quit" => {
            let repeat = NSApplication::sharedApplication(app.mtm).currentEvent().is_some_and(|e| e.r#type() == objc2_app_kit::NSEventType::KeyDown && e.isARepeat());
            if repeat {
                return true;
            }
            let target = win.or_else(|| app.target_window());
            let pressed = QUIT_PRESSED.get().is_some_and(|t| t.elapsed().as_secs_f64() < 2.0);
            match target.filter(|_| app.session.settings.confirm_quit && !pressed) {
                Some(w) => {
                    QUIT_PRESSED.set(Some(std::time::Instant::now()));
                    crate::hud::toast(app, w, "Press \u{2318}Q again to quit");
                }
                None => crate::quit::quit(app.mtm),
            }
            return true;
        }
        "setDefaultBrowser" => {
            set_default_browser(app, win);
            return true;
        }
        "toggleLittleExternal" => {
            let on = !app.session.settings.little_arc_external;
            app.session.settings.little_arc_external = on;
            app.mark_full();
            if let Some(w) = win {
                let text = if on { "Links from other apps open in Little Atlas" } else { "Links from other apps open in a new tab" };
                app.send_to(w, json!({ "type": "toast", "text": text }));
            }
            return true;
        }
        _ => {}
    }
    let Some(win) = win else { return false };
    match name {
        "splitView" => split_view(app, win, arg.as_u64()),
        "closeSplit" => close_split(app, win),
        "splitOrientation" => {
            if let Some(w) = app.window_mut(win) {
                w.split_vertical = !w.split_vertical;
            }
            app.layout(win);
            app.mark_full();
        }
        "equalizeSplit" => equalize_split(app, win),
        "peek" => {
            let url = arg.as_str().map(|s| app.resolve(s)).or_else(|| HOVER.with(|h| h.borrow().as_ref().map(|(_, u)| u.clone())));
            match url {
                Some(url) => open_peek(app, win, &url),
                None => app.send_to(win, json!({ "type": "toast", "text": "Shift-click a link to open it in Peek" })),
            }
        }
        "closePeek" => {
            close_peek(app, win);
        }
        "peekToTab" => peek_to_tab(app, win),
        "littleToMain" => little_to_main(app, win),
        _ => return false,
    }
    true
}

pub fn intercept_ui(app: &mut App, win: Id, t: &str, msg: &Value) -> bool {
    let Some(kind) = app.window(win).map(|w| w.kind) else { return false };
    match t {
        "overlay" => {
            if !msg["on"].as_bool().unwrap_or(false) {
                PICK.with(|p| {
                    if let Some(v) = p.borrow_mut().get_mut(&win) {
                        v.get_or_insert_with(Instant::now);
                    }
                });
            }
            false
        }
        "selectTab" | "navigate" => {
            if take_pick(win) {
                pick_into_split(app, win, t, msg);
                return true;
            }
            let new_tab = msg["newTab"].as_bool().unwrap_or(false) && !little_is_empty(app, win);
            if kind == WindowKind::Little && t == "navigate" && !new_tab {
                let input = msg["input"].as_str().unwrap_or("").trim().to_string();
                let Some(tab) = app.window(win).and_then(|w| w.active) else { return false };
                if !input.is_empty() {
                    let url = app.resolve_nav(&input, msg);
                    app.navigate(tab, &url);
                }
                app.set_overlay(win, false);
                if let Some(w) = app.window(win) {
                    w.focus_content();
                }
                return true;
            }
            false
        }
        _ => false,
    }
}

fn take_pick(win: Id) -> bool {
    PICK.with(|p| match p.borrow_mut().remove(&win) {
        Some(None) => true,
        Some(Some(t)) => t.elapsed().as_millis() < 800,
        None => false,
    })
}

fn pick_into_split(app: &mut App, win: Id, t: &str, msg: &Value) {
    let tab = if t == "selectTab" {
        msg["id"].as_u64()
    } else {
        let input = msg["input"].as_str().unwrap_or("").trim().to_string();
        if input.is_empty() {
            None
        } else {
            let url = app.resolve_nav(&input, msg);
            let loc = split_insert_location(app, win);
            Some(app.create_tab(win, &url, loc))
        }
    };
    app.set_overlay(win, false);
    if let Some(tab) = tab {
        split_add(app, win, tab);
    }
}

fn split_insert_location(app: &App, win: Id) -> Option<Location> {
    let active = app.window(win)?.active?;
    match app.session.locate(active)? {
        Location::Unpinned { space, index } => Some(Location::Unpinned { space, index: index + 1 }),
        _ => None,
    }
}

pub fn note_hover(tab: Id, url: &str) {
    HOVER.with(|h| *h.borrow_mut() = if url.is_empty() { None } else { Some((tab, url.to_string())) });
}

fn split_members(w: &BrowserWindow) -> Vec<Id> {
    if w.is_split() {
        w.split.clone()
    } else {
        w.active.into_iter().collect()
    }
}

fn split_view(app: &mut App, win: Id, with: Option<Id>) {
    let Some(w) = app.window(win) else { return };
    if w.kind != WindowKind::Normal {
        return;
    }
    let Some(active) = w.active else {
        app.command(Some(win), "newTab", &Value::Null);
        return;
    };
    let members = split_members(w);
    if members.len() >= MAX_PANES {
        app.send_to(win, json!({ "type": "toast", "text": "Split View holds up to 4 tabs" }));
        return;
    }
    let busy: HashSet<Id> = app.windows.iter().filter(|o| o.id != win).flat_map(|o| o.shown_tabs()).collect();
    let next = with.or_else(|| {
        let order = app.session.space_tab_order(w.space);
        let start = order.iter().position(|t| *t == *members.last().unwrap_or(&active)).map_or(0, |p| p + 1);
        order.into_iter().skip(start).find(|t| *t != active && !members.contains(t) && !busy.contains(t))
    });
    match next {
        Some(tab) => split_add(app, win, tab),
        None => {
            PICK.with(|p| p.borrow_mut().insert(win, None));
            app.set_overlay(win, true);
            app.send_to(win, json!({ "type": "palette", "mode": "new" }));
            app.send_to(win, json!({ "type": "splitPick" }));
        }
    }
}

fn split_add(app: &mut App, win: Id, tab: Id) {
    let Some(w) = app.window_mut(win) else { return };
    let mut members = split_members(w);
    if !members.contains(&tab) {
        if members.len() >= MAX_PANES {
            return;
        }
        members.push(tab);
        w.split_ratios.clear();
    }
    w.split = if members.len() > 1 { members } else { Vec::new() };
    app.select_tab(win, tab);
}

fn split_remove(app: &mut App, win: Id, tab: Id) {
    let Some(w) = app.window_mut(win) else { return };
    if !w.split.contains(&tab) {
        return;
    }
    let rest = w.split.iter().copied().find(|t| *t != tab);
    w.drop_from_split(tab);
    let next = if w.active == Some(tab) { rest } else { w.active };
    match next {
        Some(t) => app.select_tab(win, t),
        None => {
            app.layout(win);
            app.mark_full();
        }
    }
}

fn close_split(app: &mut App, win: Id) {
    if let Some(w) = app.window_mut(win) {
        w.split.clear();
        w.split_ratios.clear();
    }
    app.layout(win);
    app.mark_full();
}

pub fn equalize_split(app: &mut App, win: Id) {
    if let Some(w) = app.window_mut(win) {
        w.split_ratios.clear();
    }
    app.layout(win);
    app.send_window(win);
    app.request_save();
}

pub fn drag_divider(app: &mut App, win: Id, index: usize, coord: f64) {
    let (sw, right) = (app.session.settings.sidebar_width, app.session.settings.sidebar_right);
    let Some(w) = app.window_mut(win) else { return };
    let frames = w.tab_frames(sw, right);
    let n = frames.len();
    if index + 1 >= n {
        return;
    }
    let (a, b) = (frames[index].1, frames[index + 1].1);
    let (start, end) = if w.split_vertical {
        (a.origin.y, b.origin.y + b.size.height)
    } else {
        (a.origin.x, b.origin.x + b.size.width)
    };
    let total = end - start - GAP;
    if total < MIN_PANE * 2.0 {
        return;
    }
    let first = (coord - start - GAP / 2.0).clamp(MIN_PANE, total - MIN_PANE);
    let mut ratios = w.pane_ratios(n);
    let pair = ratios[index] + ratios[index + 1];
    ratios[index] = pair * first / total;
    ratios[index + 1] = pair - ratios[index];
    w.split_ratios = ratios;
    app.layout(win);
    app.send_window(win);
}

fn focus_pane_at(app: &mut App, num: isize, point: NSPoint) {
    let (sw, right) = (app.session.settings.sidebar_width, app.session.settings.sidebar_right);
    let Some(w) = app.windows.iter().find(|w| w.window.windowNumber() == num) else { return };
    if !w.is_split() || w.overlay || w.peek.is_some() {
        return;
    }
    let p = w.root.convertPoint_fromView(point, None);
    let hit = w.tab_frames(sw, right).into_iter().find(|(_, f)| {
        p.x >= f.origin.x && p.x <= f.origin.x + f.size.width && p.y >= f.origin.y && p.y <= f.origin.y + f.size.height
    });
    if let Some((tab, _)) = hit {
        if w.active != Some(tab) {
            let win = w.id;
            app.select_tab(win, tab);
        }
    }
}

pub fn after_layout(w: &mut BrowserWindow, content: NSRect, dividers_added: bool) {
    if let Some(peek) = &w.peek {
        peek.layout(content);
        if dividers_added {
            peek.attach(&w.root);
        }
    }
    if w.overlay || w.lingering {
        w.raise_chrome();
    }
}

fn site_of(url: &str) -> String {
    let host = host_of(url).split(':').next().unwrap_or("").to_ascii_lowercase();
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() <= 2 {
        return host;
    }
    let n = parts.len();
    let take = if parts[n - 1].len() == 2 && matches!(parts[n - 2], "co" | "com" | "org" | "net" | "ac" | "gov" | "edu") { 3 } else { 2 };
    parts[n.saturating_sub(take)..].join(".")
}

pub fn link_wants_peek(tab: Id, url: &str, shift: bool) -> bool {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return false;
    }
    crate::app::with_app(|app| {
        let Some(w) = app.windows.iter().find(|w| w.shown_tabs().contains(&tab)) else { return false };
        if w.kind != WindowKind::Normal || w.peek.as_ref().is_some_and(|p| p.tab == tab) {
            return false;
        }
        if shift {
            return true;
        }
        let current = app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
        app.session.is_pinned(tab) && !current.is_empty() && site_of(&current) != site_of(url)
    })
    .unwrap_or(false)
}

pub fn peek_from_tab(app: &mut App, tab: Id, url: &str) {
    let win = app.windows.iter().find(|w| w.shown_tabs().contains(&tab)).map(|w| w.id);
    if let Some(win) = win {
        open_peek(app, win, url);
    }
}

pub fn open_peek(app: &mut App, win: Id, url: &str) {
    let Some(w) = app.window(win) else { return };
    if w.kind != WindowKind::Normal {
        return;
    }
    if let Some(tab) = w.peek.as_ref().map(|p| p.tab) {
        app.navigate(tab, url);
        return;
    }
    if w.overlay {
        app.set_overlay(win, false);
    }
    crate::hud::hide_hover(app, win);
    let private = app.window(win).and_then(|w| w.active).is_some_and(|t| app.is_private(t));
    let tab = app.session.new_tab(url);
    app.set_private(tab, private);
    let Some(webview) = app.ensure_webview(tab, win) else {
        app.session.tabs.remove(&tab);
        return;
    };
    let (sw, right) = (app.session.settings.sidebar_width, app.session.settings.sidebar_right);
    let mtm = app.mtm;
    let Some(w) = app.window_mut(win) else { return };
    let peek = Peek::new(win, tab, webview, mtm);
    peek.layout(w.content_rect(sw, right));
    peek.set_url(url);
    peek.attach(&w.root);
    peek.animate_in();
    w.peek = Some(peek);
    w.focus_content();
    app.mark_full();
}

pub fn close_peek(app: &mut App, win: Id) -> bool {
    let Some(peek) = app.window_mut(win).and_then(|w| w.peek.take()) else { return false };
    let tab = peek.tab;
    peek.animate_out(move || dispatch(Event::Async(Box::new(move |app| discard_tab(app, tab)))));
    if let Some(w) = app.window(win) {
        w.focus_content();
    }
    app.mark_full();
    true
}

pub fn peek_to_tab(app: &mut App, win: Id) {
    let Some(w) = app.window_mut(win) else { return };
    let Some(peek) = w.peek.take() else { return };
    let space = w.space;
    peek.remove();
    app.session.attach(peek.tab, &Location::Unpinned { space, index: 0 });
    app.select_tab(win, peek.tab);
}

pub fn tab_url_changed(app: &App, tab: Id) {
    let Some(url) = app.session.tabs.get(&tab).map(|t| t.url.as_str()) else { return };
    for w in &app.windows {
        if let Some(p) = w.peek.as_ref().filter(|p| p.tab == tab) {
            p.set_url(url);
        }
    }
}

fn discard_tab(app: &mut App, tab: Id) {
    if app.session.locate(tab).is_some() {
        return;
    }
    app.unload_tab(tab);
    app.runtime.remove(&tab);
    app.session.tabs.remove(&tab);
    app.wipe_private_if_unused();
}

pub fn close_unplaced(app: &mut App, tab: Id) {
    let peek = app.windows.iter().find(|w| w.peek.as_ref().is_some_and(|p| p.tab == tab)).map(|w| w.id);
    if let Some(win) = peek {
        close_peek(app, win);
        return;
    }
    let host = app.windows.iter().find(|w| matches!(w.kind, WindowKind::Little | WindowKind::Popup) && w.active == Some(tab));
    if let Some(w) = host {
        w.window.close();
    }
}

pub fn normal_window(app: &mut App) -> Id {
    let ordered = NSApplication::sharedApplication(app.mtm).orderedWindows();
    for nw in ordered.iter() {
        let num = nw.windowNumber();
        if let Some(w) = app.windows.iter().find(|w| w.kind == WindowKind::Normal && w.window.windowNumber() == num) {
            return w.id;
        }
    }
    if let Some(w) = app.windows.iter().rev().find(|w| w.kind == WindowKind::Normal) {
        return w.id;
    }
    let space = app.session.main_space();
    app.open_window(WindowKind::Normal, space)
}

pub fn route_select(app: &mut App, win: Id, tab: Id) -> Id {
    let kind = app.window(win).map(|w| w.kind);
    let target = if app.session.locate(tab).is_none() {
        app.windows.iter().find(|w| w.shown_tabs().contains(&tab)).map(|w| w.id)
    } else if kind != Some(WindowKind::Normal) {
        Some(normal_window(app))
    } else {
        None
    };
    match target {
        Some(t) if t != win => {
            if let Some(w) = app.window(t) {
                w.window.makeKeyAndOrderFront(None);
            }
            if kind == Some(WindowKind::Little) && little_is_empty(app, win) {
                if let Some(w) = app.window(win) {
                    w.window.close();
                }
            }
            t
        }
        _ => win,
    }
}

fn little_is_empty(app: &App, win: Id) -> bool {
    let Some(tab) = app.window(win).and_then(|w| w.active) else { return true };
    app.session.tabs.get(&tab).is_none_or(|t| t.url.is_empty() || t.url == "about:blank" || t.url.starts_with("atlas://newtab"))
}

pub fn before_select(app: &mut App, win: Id, tab: Id) {
    let open = app.window(win).and_then(|w| w.peek.as_ref()).is_some_and(|p| p.tab != tab);
    if open {
        close_peek(app, win);
    }
}

pub fn cascade_frame(app: &App, kind: WindowKind) -> Option<NSRect> {
    let base = app
        .windows
        .iter()
        .filter(|w| w.kind == kind)
        .find(|w| w.is_key())
        .or_else(|| app.windows.iter().rev().find(|w| w.kind == kind))?;
    let f = base.window.frame();
    Some(NSRect::new(NSPoint::new(f.origin.x + 26.0, f.origin.y - 26.0), f.size))
}

pub fn on_screen(frame: NSRect, mtm: MainThreadMarker) -> bool {
    NSScreen::screens(mtm).iter().any(|s| {
        let v = s.visibleFrame();
        let w = (frame.origin.x + frame.size.width).min(v.origin.x + v.size.width) - frame.origin.x.max(v.origin.x);
        let h = (frame.origin.y + frame.size.height).min(v.origin.y + v.size.height) - frame.origin.y.max(v.origin.y);
        w > 120.0 && h > 120.0
    })
}

pub fn saved_windows(app: &App) -> Vec<SavedWindow> {
    let mut list: Vec<&BrowserWindow> = app.windows.iter().filter(|w| w.kind == WindowKind::Normal).collect();
    list.sort_by_key(|w| w.is_key() || Some(w.id) == app.key_window);
    list.into_iter().map(saved_window).collect()
}

pub fn saved_windows_from(w: &BrowserWindow) -> Vec<SavedWindow> {
    vec![saved_window(w)]
}

fn saved_window(w: &BrowserWindow) -> SavedWindow {
    let f = w.window.frame();
    SavedWindow {
        frame: [f.origin.x, f.origin.y, f.size.width, f.size.height],
        space: w.space,
        active: w.active,
        split: w.split.clone(),
        ratios: w.split_ratios.clone(),
        vertical: w.split_vertical,
        sidebar_visible: w.sidebar_visible,
    }
}

pub fn saved_little(app: &App) -> Vec<SavedLittle> {
    app.windows
        .iter()
        .filter(|w| w.kind == WindowKind::Little)
        .filter_map(|w| {
            let t = app.session.tabs.get(&w.active?)?;
            if t.private || t.url.is_empty() || t.url == "about:blank" {
                return None;
            }
            let f = w.window.frame();
            let hidden = !w.window.isVisible() || w.window.isMiniaturized();
            let on_top = w.window.level() > 0;
            Some(SavedLittle { frame: [f.origin.x, f.origin.y, f.size.width, f.size.height], tab: t.clone(), hidden, on_top })
        })
        .collect()
}

pub fn restore_little(app: &mut App) {
    for saved in std::mem::take(&mut app.session.little) {
        let mut tab = saved.tab;
        if app.session.tabs.contains_key(&tab.id) || tab.id == 0 {
            tab.id = app.session.alloc_id();
        }
        let id = tab.id;
        app.session.tabs.insert(id, tab);
        let f = saved.frame;
        let frame = NSRect::new(NSPoint::new(f[0], f[1]), NSSize::new(f[2], f[3]));
        let frame = (f[2] >= 300.0 && f[3] >= 240.0 && on_screen(frame, app.mtm)).then_some(frame);
        let space = app.session.main_space();
        let win = app.open_window_shown(WindowKind::Little, space, frame, !saved.hidden);
        if let Some(w) = app.window_mut(win) {
            w.active = Some(id);
        }
        app.layout(win);
        if let Some(w) = app.window(win).filter(|_| saved.on_top) {
            w.window.setLevel(3);
        }
        LAST_LITTLE.set(Some(win));
    }
}

pub fn restore_windows(app: &mut App) -> Option<Id> {
    let saved = std::mem::take(&mut app.session.windows);
    let mut last = None;
    for sw in saved {
        if app.session.space(sw.space).is_none() {
            continue;
        }
        let frame = NSRect::new(NSPoint::new(sw.frame[0], sw.frame[1]), NSSize::new(sw.frame[2], sw.frame[3]));
        let frame = (sw.frame[2] >= 300.0 && sw.frame[3] >= 240.0 && on_screen(frame, app.mtm)).then_some(frame);
        let win = app.open_window_with(WindowKind::Normal, sw.space, frame);
        let exists = |t: &Id| app.session.tabs.contains_key(t) && app.session.locate(*t).is_some();
        let split: Vec<Id> = sw.split.iter().copied().filter(exists).collect();
        let active = sw.active.filter(exists).or(app.session.space(sw.space).and_then(|s| s.last_tab).filter(exists));
        let taken: HashSet<Id> = app.windows.iter().filter(|w| w.id != win).flat_map(|w| w.visible_tabs()).collect();
        let active = active.filter(|t| !taken.contains(t));
        if let Some(w) = app.window_mut(win) {
            w.sidebar_visible = sw.sidebar_visible;
            w.split_vertical = sw.vertical;
            if split.len() > 1 && split.len() == sw.split.len() {
                w.split = split;
                w.split_ratios = sw.ratios;
            }
        }
        match active {
            Some(t) => app.select_tab(win, t),
            None => app.layout(win),
        }
        last = Some(win);
    }
    last
}

thread_local! {
    static QUIT_PRESSED: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
    static LAST_LITTLE: Cell<Option<Id>> = const { Cell::new(None) };
    static SUMMONED_FROM: RefCell<Option<Retained<objc2_app_kit::NSRunningApplication>>> = const { RefCell::new(None) };
}

pub fn hidden_little(app: &App) -> bool {
    app.windows.iter().any(|w| w.kind == WindowKind::Little && (!w.window.isVisible() || w.window.isMiniaturized()))
}

pub fn toggle_little(app: &mut App) {
    let nsapp = NSApplication::sharedApplication(app.mtm);
    let little = |w: &&BrowserWindow| w.kind == WindowKind::Little;
    let front = app.windows.iter().filter(little).find(|w| w.window.isVisible() && !w.window.isMiniaturized() && (w.window.isKeyWindow() || crate::dev::background())).map(|w| w.id);
    if let Some(win) = front.filter(|_| nsapp.isActive() || crate::dev::background()) {
        hide_little(app, win);
        return;
    }
    if !nsapp.isActive() {
        let me = std::process::id() as i32;
        let prev = NSWorkspace::sharedWorkspace().frontmostApplication().filter(|a| a.processIdentifier() != me);
        SUMMONED_FROM.with(|s| *s.borrow_mut() = prev);
    }
    let last = LAST_LITTLE.get().filter(|id| app.window(*id).is_some_and(|w| w.kind == WindowKind::Little));
    let win = match last.or_else(|| app.windows.iter().filter(little).last().map(|w| w.id)) {
        Some(win) => win,
        None => open_little(app, ""),
    };
    LAST_LITTLE.set(Some(win));
    if let Some(w) = app.window(win) {
        if w.window.isMiniaturized() {
            w.window.deminiaturize(None);
        }
        w.window.makeKeyAndOrderFront(None);
    }
    if !crate::dev::background() {
        #[allow(deprecated)]
        nsapp.activateIgnoringOtherApps(true);
    }
}

fn hide_little(app: &mut App, win: Id) {
    LAST_LITTLE.set(Some(win));
    let Some(w) = app.window(win) else { return };
    w.window.orderOut(None);
    if let Some(prev) = SUMMONED_FROM.with(|s| s.borrow_mut().take()).filter(|p| !p.isTerminated()) {
        prev.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::empty());
        return;
    }
    let next = app.windows.iter().find(|w| w.id != win && w.window.isVisible() && !w.window.isMiniaturized());
    match next {
        Some(next) => next.window.makeKeyAndOrderFront(None),
        None => NSApplication::sharedApplication(app.mtm).hide(None),
    }
}

fn little_hint(app: &mut App, win: Id) {
    let Some(choice) = crate::hotkey::choice(&app.session.settings.little_hotkey) else { return };
    if app.session.settings.little_hints >= 3 || !crate::hotkey::ok() {
        return;
    }
    app.session.settings.little_hints += 1;
    app.request_save();
    let keys = crate::pages::key_label(choice.key, crate::menu::flags(choice.menu_mods));
    let text = format!("{keys} hides or brings back Little Atlas from any app");
    crate::hud::after(0.8, move || {
        dispatch(Event::Async(Box::new(move |app: &mut App| crate::hud::toast_for(app, win, &text, 4.5))));
    });
}

pub fn open_little(app: &mut App, url: &str) -> Id {
    let frame = cascade_frame(app, WindowKind::Little);
    open_little_at(app, url, frame)
}

pub fn frame_if_visible(f: [f64; 4], mtm: MainThreadMarker) -> Option<NSRect> {
    let frame = NSRect::new(NSPoint::new(f[0], f[1]), NSSize::new(f[2], f[3]));
    (f[2] >= 300.0 && f[3] >= 240.0 && on_screen(frame, mtm)).then_some(frame)
}

pub fn open_little_at(app: &mut App, url: &str, frame: Option<NSRect>) -> Id {
    let space = app.session.main_space();
    let win = app.open_window_with(WindowKind::Little, space, frame);
    let tab = app.session.new_tab(url);
    if let Some(w) = app.window_mut(win) {
        w.active = Some(tab);
    }
    app.layout(win);
    app.mark_full();
    LAST_LITTLE.set(Some(win));
    little_hint(app, win);
    win
}

fn open_file(app: &App, win: Option<Id>) {
    let window = win.and_then(|w| app.window(w)).filter(|w| w.kind == WindowKind::Normal).map(|w| w.window.clone());
    crate::dialogs::open_file(window.as_deref(), app.mtm, |urls| {
        dispatch(Event::Async(Box::new(move |app| {
            let win = normal_window(app);
            for url in &urls {
                app.open_in_new_tab(win, url, true);
            }
            if let Some(w) = app.window(win) {
                w.window.makeKeyAndOrderFront(None);
            }
        })));
    });
}

fn little_to_main(app: &mut App, win: Id) {
    let Some(w) = app.window(win).filter(|w| w.kind == WindowKind::Little) else { return };
    let Some(tab) = w.active else { return };
    let main = normal_window(app);
    let Some(space) = app.window(main).map(|w| w.space) else { return };
    if app.session.locate(tab).is_none() {
        app.session.attach(tab, &Location::Unpinned { space, index: 0 });
    }
    if let Some(w) = app.window_mut(win) {
        w.active = None;
    }
    app.select_tab(main, tab);
    if let Some(w) = app.window(main) {
        w.window.makeKeyAndOrderFront(None);
    }
    if let Some(w) = app.window(win) {
        w.window.close();
    }
}

thread_local! {
    static POPUP_POSITION: Cell<Option<(f64, f64)>> = const { Cell::new(None) };
}

pub fn request_popup_position(x: f64, y: f64) {
    POPUP_POSITION.set(Some((x, y)));
}

fn requested_frame(w: f64, h: f64, mtm: MainThreadMarker) -> Option<NSRect> {
    let (x, y) = POPUP_POSITION.take()?;
    let top = NSScreen::screens(mtm).iter().next()?.frame();
    let frame = NSRect::new(NSPoint::new(x.round(), (top.origin.y + top.size.height - y - h).round()), NSSize::new(w, h));
    on_screen(frame, mtm).then_some(frame)
}

pub fn open_popup_window(app: &mut App, opener: Id, config: &WKWebViewConfiguration, url: &str, size: (Option<f64>, Option<f64>)) -> Option<Retained<WKWebView>> {
    let parent = app.windows.iter().find(|w| w.shown_tabs().contains(&opener)).or(app.windows.first());
    let (space, pf) = match parent {
        Some(p) => (p.space, Some(p.window.frame())),
        None => (app.session.main_space(), None),
    };
    let w = size.0.unwrap_or(500.0).clamp(320.0, 1400.0);
    let h = size.1.unwrap_or(620.0).clamp(240.0, 1000.0) + POPUP_BAR;
    let centered = pf.map(|f| {
        NSRect::new(
            NSPoint::new((f.origin.x + (f.size.width - w) / 2.0).round(), (f.origin.y + (f.size.height - h) / 2.0 + 40.0).round()),
            NSSize::new(w, h),
        )
    });
    let frame = requested_frame(w, h, app.mtm).or(centered);
    let win = app.open_window_with(WindowKind::Popup, space, frame);
    let tab = app.session.new_tab(url);
    let private = app.is_private(opener);
    app.set_private(tab, private);
    let webview = crate::tab::make_webview(tab, config, app.mtm);
    app.runtime.entry(tab).or_default().webview = Some(webview.clone());
    if let Some(bw) = app.window_mut(win) {
        bw.active = Some(tab);
    }
    app.layout(win);
    app.mark_full();
    Some(webview)
}

pub fn window_closed(app: &mut App, w: &BrowserWindow) {
    if let Some(peek) = &w.peek {
        peek.remove();
        discard_tab(app, peek.tab);
    }
    PICK.with(|p| p.borrow_mut().remove(&w.id));
}

pub fn special_window_closed(app: &mut App, w: &BrowserWindow) {
    match w.kind {
        WindowKind::Little | WindowKind::Popup => {
            crate::webapps::remember(app, w);
            for t in w.visible_tabs() {
                let remember = w.kind == WindowKind::Little && !app.is_private(t) && app.session.locate(t).is_none();
                if let Some(data) = app.session.tabs.get(&t).filter(|d| remember && d.url.starts_with("http")).cloned() {
                    let space = app.session.main_space();
                    app.session.closed.insert(0, (data, Location::Unpinned { space, index: 0 }));
                    app.session.closed.truncate(50);
                }
                discard_tab(app, t);
            }
            app.mark_full();
        }
        WindowKind::Normal => {}
    }
}

pub fn window_extra(app: &App, w: &BrowserWindow) -> Value {
    let (sw, right) = (app.session.settings.sidebar_width, app.session.settings.sidebar_right);
    let panes: Vec<Value> = if w.is_split() {
        w.tab_frames(sw, right).into_iter().map(|(id, f)| json!([id, f.origin.x, f.origin.y, f.size.width, f.size.height])).collect()
    } else {
        Vec::new()
    };
    json!({
        "panes": panes,
        "splitVertical": w.split_vertical,
        "splitRatios": w.split_ratios,
        "peek": w.peek.as_ref().map(|p| p.tab),
    })
}

fn set_default_browser(app: &mut App, win: Option<Id>) {
    let url = NSBundle::mainBundle().bundleURL();
    let bundled = url.path().is_some_and(|p| p.to_string().ends_with(".app"));
    if !bundled {
        if let Some(w) = win {
            app.send_to(w, json!({ "type": "toast", "text": "Run Atlas.app to set it as the default browser" }));
        }
        return;
    }
    let ws = NSWorkspace::sharedWorkspace();
    let https = url.clone();
    let done = RcBlock::new(move |_err: *mut objc2_foundation::NSError| {
        NSWorkspace::sharedWorkspace().setDefaultApplicationAtURL_toOpenURLsWithScheme_completionHandler(&https, &ns("https"), None);
    });
    ws.setDefaultApplicationAtURL_toOpenURLsWithScheme_completionHandler(&url, &ns("http"), Some(&done));
}
