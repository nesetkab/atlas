use crate::app::{dispatch, App, Event};
use crate::state::{Id, Location, SavedWindow, Space, Theme};
use crate::util::{host_of, ns};
use crate::window::{BrowserWindow, RootView, WindowKind, GAP, MIN_PANE, POPUP_BAR};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAnimationContext, NSAnimatablePropertyContainer, NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSApplication, NSBezelStyle,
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
        self.card.setFrameOrigin(NSPoint::new(frame.origin.x, frame.origin.y + 14.0));
        NSAnimationContext::beginGrouping();
        let ctx = NSAnimationContext::currentContext();
        ctx.setDuration(0.18);
        self.backdrop.animator().setAlphaValue(1.0);
        self.card.animator().setAlphaValue(1.0);
        self.card.animator().setFrameOrigin(frame.origin);
        NSAnimationContext::endGrouping();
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
        "newIncognito" => {
            new_incognito(app);
            return true;
        }
        "littleArc" => {
            let url = arg.as_str().map(|s| app.resolve(s)).unwrap_or_default();
            open_little(app, &url);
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
            if kind == WindowKind::Little && t == "navigate" {
                let input = msg["input"].as_str().unwrap_or("").trim().to_string();
                let Some(tab) = app.window(win).and_then(|w| w.active) else { return false };
                if !input.is_empty() {
                    let url = app.resolve(&input);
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
        "dragRects" if kind == WindowKind::Little => {
            let top = crate::window::LITTLE_BAR;
            let mut rects = serde_json::from_value::<Vec<[f64; 4]>>(msg["rects"].clone()).unwrap_or_default();
            rects.retain(|r| !(r[1] <= 0.5 && (r[3] - top).abs() < 0.5));
            if let Some(w) = app.window(win) {
                w.chrome.set_drag_rects(rects);
            }
            true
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
            let url = app.resolve(&input);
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
    if !matches!(w.kind, WindowKind::Normal | WindowKind::Incognito) {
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
        let pos = order.iter().position(|t| *t == *members.last().unwrap_or(&active))?;
        order.into_iter().skip(pos + 1).find(|t| !members.contains(t) && !busy.contains(t))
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
    let Some(i) = w.split.iter().position(|t| *t == tab) else { return };
    w.split.remove(i);
    if w.split_ratios.len() > i {
        w.split_ratios.remove(i);
    }
    if w.split.len() < 2 {
        w.split.clear();
        w.split_ratios.clear();
    }
    let next = if w.active == Some(tab) { w.split.first().copied() } else { w.active };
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
    if w.overlay {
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
        if !matches!(w.kind, WindowKind::Normal | WindowKind::Incognito) || w.peek.as_ref().is_some_and(|p| p.tab == tab) {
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
    if !matches!(w.kind, WindowKind::Normal | WindowKind::Incognito) {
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
    let tab = app.session.new_tab(url);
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
    peek.remove();
    discard_tab(app, peek.tab);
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

pub fn normal_space(app: &App) -> Id {
    let s = &app.session;
    if s.space(s.active_space).is_some_and(|x| !x.ephemeral) {
        return s.active_space;
    }
    s.spaces.iter().find(|x| !x.ephemeral).map(|x| x.id).unwrap_or(s.active_space)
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
    let space = normal_space(app);
    app.open_window(WindowKind::Normal, space)
}

pub fn route_select(app: &mut App, win: Id, tab: Id) -> Id {
    let kind = app.window(win).map(|w| w.kind);
    let space = app.session.space_of_tab(tab);
    let ephemeral = space.filter(|s| app.session.space(*s).is_some_and(|x| x.ephemeral));
    let target = if let Some(s) = ephemeral {
        app.windows.iter().find(|w| w.kind == WindowKind::Incognito && w.space == s).map(|w| w.id)
    } else if app.session.locate(tab).is_none() {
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
            t
        }
        _ => win,
    }
}

pub fn before_select(app: &mut App, win: Id, tab: Id) {
    let open = app.window(win).and_then(|w| w.peek.as_ref()).is_some_and(|p| p.tab != tab);
    if open {
        close_peek(app, win);
    }
}

pub fn can_switch_space(app: &App, win: Id, space: Id) -> bool {
    app.window(win).is_some_and(|w| w.kind == WindowKind::Normal) && app.session.space(space).is_some_and(|s| !s.ephemeral)
}

pub fn cascade_frame(app: &App, kind: WindowKind) -> Option<NSRect> {
    let same = |k: WindowKind| match kind {
        WindowKind::Normal | WindowKind::Incognito => matches!(k, WindowKind::Normal | WindowKind::Incognito),
        _ => k == kind,
    };
    let base = app
        .windows
        .iter()
        .filter(|w| same(w.kind))
        .find(|w| w.is_key())
        .or_else(|| app.windows.iter().rev().find(|w| same(w.kind)))?;
    let f = base.window.frame();
    Some(NSRect::new(NSPoint::new(f.origin.x + 26.0, f.origin.y - 26.0), f.size))
}

fn on_screen(frame: NSRect, mtm: MainThreadMarker) -> bool {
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

pub fn restore_windows(app: &mut App) -> Option<Id> {
    let saved = std::mem::take(&mut app.session.windows);
    let mut last = None;
    for sw in saved {
        if !app.session.space(sw.space).is_some_and(|s| !s.ephemeral) {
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

pub fn open_little(app: &mut App, url: &str) -> Id {
    let space = normal_space(app);
    let frame = cascade_frame(app, WindowKind::Little);
    let win = app.open_window_with(WindowKind::Little, space, frame);
    let tab = app.session.new_tab(url);
    if let Some(w) = app.window_mut(win) {
        w.active = Some(tab);
    }
    app.layout(win);
    app.mark_full();
    win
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

pub fn new_incognito(app: &mut App) -> Id {
    let profile = app.session.profiles.first().map(|p| p.id).unwrap_or(0);
    let id = app.session.alloc_id();
    app.session.spaces.push(Space {
        id,
        name: "Incognito".into(),
        icon: String::new(),
        theme: Theme { color: "#3a3c42".into(), secondary: Some("#26272b".into()), mode: "dark".into(), intensity: 0.7 },
        profile,
        ephemeral: true,
        ..Default::default()
    });
    let frame = cascade_frame(app, WindowKind::Incognito);
    let win = app.open_window_with(WindowKind::Incognito, id, frame);
    app.mark_full();
    win
}

pub fn incognito_store(app: &App, tab: Id, win: Id) -> Option<String> {
    let space = app.session.space_of_tab(tab).filter(|s| app.session.space(*s).is_some_and(|x| x.ephemeral));
    let w = app.window(win)?;
    if let Some(s) = space {
        return Some(format!("ephemeral-{s}"));
    }
    w.private.then(|| format!("ephemeral-{}", w.space))
}

pub fn open_popup_window(app: &mut App, opener: Id, config: &WKWebViewConfiguration, url: &str, size: (Option<f64>, Option<f64>)) -> Option<Retained<WKWebView>> {
    let parent = app.windows.iter().find(|w| w.shown_tabs().contains(&opener)).or(app.windows.first());
    let (private, space, pf) = match parent {
        Some(p) => (p.private, p.space, Some(p.window.frame())),
        None => (false, normal_space(app), None),
    };
    let w = size.0.unwrap_or(500.0).clamp(320.0, 1400.0);
    let h = size.1.unwrap_or(620.0).clamp(240.0, 1000.0) + POPUP_BAR;
    let frame = pf.map(|f| {
        NSRect::new(
            NSPoint::new((f.origin.x + (f.size.width - w) / 2.0).round(), (f.origin.y + (f.size.height - h) / 2.0 + 40.0).round()),
            NSSize::new(w, h),
        )
    });
    let win = app.open_window_with(WindowKind::Popup, space, frame);
    let tab = app.session.new_tab(url);
    let webview = crate::tab::make_webview(tab, config, app.mtm);
    app.runtime.entry(tab).or_default().webview = Some(webview.clone());
    if let Some(bw) = app.window_mut(win) {
        bw.private = private;
        bw.active = Some(tab);
        if private {
            bw.window.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
        }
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
        WindowKind::Incognito => {
            let space = w.space;
            let still_open = app.windows.iter().any(|o| o.kind == WindowKind::Incognito && o.space == space);
            if still_open {
                return;
            }
            let tabs: Vec<Id> = app.session.space(space).map(|s| {
                let mut out = s.unpinned.clone();
                crate::state::collect_nodes(&s.pinned, &mut out);
                out
            }).unwrap_or_default();
            for t in tabs {
                app.unload_tab(t);
                app.runtime.remove(&t);
                app.session.tabs.remove(&t);
            }
            app.session.spaces.retain(|s| s.id != space);
            app.session.closed.retain(|(_, loc)| !matches!(loc, Location::Unpinned { space: s, .. } | Location::Pinned { space: s, .. } if *s == space));
            if app.session.active_space == space {
                app.session.active_space = normal_space(app);
            }
            crate::tab::drop_store(&format!("ephemeral-{space}"));
            app.mark_full();
        }
        WindowKind::Little | WindowKind::Popup => {
            for t in w.visible_tabs() {
                discard_tab(app, t);
            }
            app.mark_full();
        }
        WindowKind::Normal => {}
    }
}

pub fn private_tabs(app: &App) -> HashSet<Id> {
    let mut out = HashSet::new();
    for s in app.session.spaces.iter().filter(|s| s.ephemeral) {
        out.extend(s.unpinned.iter().copied());
        let mut pinned = Vec::new();
        crate::state::collect_nodes(&s.pinned, &mut pinned);
        out.extend(pinned);
    }
    for w in app.windows.iter().filter(|w| w.private) {
        out.extend(w.shown_tabs());
    }
    out
}

pub fn window_sees(app: &App, w: &BrowserWindow, tab: Id, private: &HashSet<Id>) -> bool {
    if w.private {
        app.session.space_of_tab(tab) == Some(w.space) || w.shown_tabs().contains(&tab)
    } else {
        !private.contains(&tab)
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
        "private": w.private,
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
