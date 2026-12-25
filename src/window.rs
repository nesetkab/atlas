use crate::app::{dispatch, Event, WindowEvent};
use crate::backdrop::{Backdrop, Card};
use crate::chrome::ChromeView;
use crate::state::Id;
use crate::util::ns;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAppearanceCustomization, NSApplication, NSAutoresizingMaskOptions, NSBackingStoreType, NSBezierPath, NSButton, NSColor, NSCursor, NSEvent,
    NSTrackingArea, NSTrackingAreaOptions, NSView, NSViewFrameDidChangeNotification, NSWindow, NSWindowDelegate, NSWindowAnimationBehavior, NSWindowButton, NSWindowOrderingMode, NSWindowStyleMask,
    NSWindowTitleVisibility,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
use objc2_web_kit::WKWebView;
use std::cell::Cell;
use std::ptr::NonNull;

pub const MARGIN: f64 = 8.0;
pub const GAP: f64 = 8.0;
pub const LITTLE_BAR: f64 = 40.0;
pub const POPUP_BAR: f64 = 30.0;
pub const MIN_PANE: f64 = 160.0;
pub const TOPBAR: f64 = 40.0;
const LIGHTS_INSET: f64 = 6.0;
const LIGHTS_PAD: f64 = 8.0;
const LIGHTS_GAP: f64 = 12.0;
const LIGHTS: [NSWindowButton; 3] = [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton];

define_class!(
    #[unsafe(super(NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasRootView"]
    pub struct RootView;

    impl RootView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

pub struct DividerIvars {
    window: Cell<Id>,
    index: Cell<usize>,
    vertical: Cell<bool>,
    hot: Cell<bool>,
    dragging: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasSplitDivider"]
    #[ivars = DividerIvars]
    pub struct SplitDivider;

    impl SplitDivider {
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

        #[unsafe(method(resetCursorRects))]
        #[allow(deprecated)]
        fn reset_cursor_rects(&self) {
            let cursor = if self.ivars().vertical.get() { NSCursor::resizeUpDownCursor() } else { NSCursor::resizeLeftRightCursor() };
            self.addCursorRect_cursor(self.bounds(), &cursor);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            self.ivars().hot.set(true);
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.ivars().hot.set(false);
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if event.clickCount() == 2 {
                let win = self.ivars().window.get();
                dispatch(Event::Async(Box::new(move |app| crate::views::equalize_split(app, win))));
                return;
            }
            self.ivars().dragging.set(true);
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let Some(parent) = (unsafe { self.superview() }) else { return };
            let p = parent.convertPoint_fromView(event.locationInWindow(), None);
            let coord = if self.ivars().vertical.get() { p.y } else { p.x };
            let (win, index) = (self.ivars().window.get(), self.ivars().index.get());
            dispatch(Event::Async(Box::new(move |app| crate::views::drag_divider(app, win, index, coord))));
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            self.ivars().dragging.set(false);
            self.setNeedsDisplay(true);
            dispatch(Event::Async(Box::new(|app| app.mark_full())));
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            if !self.ivars().hot.get() && !self.ivars().dragging.get() {
                return;
            }
            let b = self.bounds();
            let (w, h) = if self.ivars().vertical.get() { (36.0, 3.0) } else { (3.0, 36.0) };
            let r = NSRect::new(NSPoint::new(b.origin.x + (b.size.width - w) / 2.0, b.origin.y + (b.size.height - h) / 2.0), NSSize::new(w, h));
            let alpha = if self.ivars().dragging.get() { 0.5 } else { 0.28 };
            NSColor::labelColor().colorWithAlphaComponent(alpha).setFill();
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, 1.5, 1.5).fill();
        }
    }
);

impl SplitDivider {
    fn new(window: Id, mtm: MainThreadMarker) -> Retained<Self> {
        let ivars = DividerIvars {
            window: Cell::new(window),
            index: Cell::new(0),
            vertical: Cell::new(false),
            hot: Cell::new(false),
            dragging: Cell::new(false),
        };
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(ivars)), initWithFrame: NSRect::ZERO] };
        let options = NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::ActiveInKeyWindow | NSTrackingAreaOptions::InVisibleRect;
        let area = unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), NSRect::ZERO, options, Some(&this), None) };
        this.addTrackingArea(&area);
        this
    }

    fn configure(&self, index: usize, vertical: bool, frame: NSRect) {
        let changed = self.ivars().vertical.replace(vertical) != vertical;
        self.ivars().index.set(index);
        self.setFrame(frame);
        if changed {
            if let Some(w) = self.window() {
                w.invalidateCursorRectsForView(self);
            }
        }
    }
}

pub struct WindowDelegateIvars {
    window: Cell<Id>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasWindowDelegate"]
    #[ivars = WindowDelegateIvars]
    pub struct WindowDelegate;

    unsafe impl NSObjectProtocol for WindowDelegate {}

    unsafe impl NSWindowDelegate for WindowDelegate {
        #[unsafe(method(windowDidResize:))]
        fn did_resize(&self, _n: &NSNotification) {
            dispatch(Event::Window { window: self.ivars().window.get(), ev: WindowEvent::Resized });
        }

        #[unsafe(method(windowDidMove:))]
        fn did_move(&self, _n: &NSNotification) {
            dispatch(Event::Async(Box::new(|app| app.request_save())));
        }

        #[unsafe(method(windowWillClose:))]
        fn will_close(&self, _n: &NSNotification) {
            dispatch(Event::Window { window: self.ivars().window.get(), ev: WindowEvent::Closed });
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn did_become_key(&self, _n: &NSNotification) {
            dispatch(Event::Window { window: self.ivars().window.get(), ev: WindowEvent::Focused });
        }

        #[unsafe(method(windowDidResignKey:))]
        fn did_resign_key(&self, _n: &NSNotification) {
            dispatch(Event::Window { window: self.ivars().window.get(), ev: WindowEvent::Lights });
        }

        #[unsafe(method(windowWillEnterFullScreen:))]
        fn will_enter_fullscreen(&self, _n: &NSNotification) {
            dispatch(Event::Window { window: self.ivars().window.get(), ev: WindowEvent::Fullscreen(Fullscreen::Entering) });
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn did_enter_fullscreen(&self, _n: &NSNotification) {
            dispatch(Event::Window { window: self.ivars().window.get(), ev: WindowEvent::Fullscreen(Fullscreen::On) });
        }

        #[unsafe(method(windowDidFailToEnterFullScreen:))]
        fn fail_enter_fullscreen(&self, _n: &NSWindow) {
            dispatch(Event::Window { window: self.ivars().window.get(), ev: WindowEvent::Fullscreen(Fullscreen::Off) });
        }

        #[unsafe(method(windowWillExitFullScreen:))]
        fn will_exit_fullscreen(&self, _n: &NSNotification) {
            dispatch(Event::Window { window: self.ivars().window.get(), ev: WindowEvent::Fullscreen(Fullscreen::Exiting) });
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn did_exit_fullscreen(&self, _n: &NSNotification) {
            dispatch(Event::Window { window: self.ivars().window.get(), ev: WindowEvent::Fullscreen(Fullscreen::Off) });
        }

        #[unsafe(method(windowDidFailToExitFullScreen:))]
        fn fail_exit_fullscreen(&self, _n: &NSWindow) {
            dispatch(Event::Window { window: self.ivars().window.get(), ev: WindowEvent::Fullscreen(Fullscreen::On) });
        }
    }
);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fullscreen {
    Off,
    Entering,
    On,
    Exiting,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WindowKind {
    Normal,
    Little,
    Popup,
}

impl WindowKind {
    pub fn name(self) -> &'static str {
        match self {
            WindowKind::Normal => "normal",
            WindowKind::Little => "little",
            WindowKind::Popup => "popup",
        }
    }
}

pub struct BrowserWindow {
    pub id: Id,
    pub kind: WindowKind,
    pub window: Retained<NSWindow>,
    pub root: Retained<RootView>,
    pub chrome: Retained<ChromeView>,
    pub backdrop: Backdrop,
    _delegate: Retained<WindowDelegate>,
    pub space: Id,
    pub active: Option<Id>,
    pub split: Vec<Id>,
    pub split_ratios: Vec<f64>,
    pub split_vertical: bool,
    pub peek: Option<crate::views::Peek>,
    dividers: Vec<Retained<SplitDivider>>,
    pub sidebar_visible: bool,
    pub overlay: bool,
    pub lingering: bool,
    pub linger_ticket: u64,
    pub ready: bool,
    pub fullscreen: Fullscreen,
    pub peek_sidebar: bool,
    pub palette: bool,
    lights_observer: Option<Retained<AnyObject>>,
    pub mounted: Vec<(Id, Retained<WKWebView>)>,
    pub top: Option<crate::topurl::TopUrl>,
}

impl BrowserWindow {
    pub fn new(id: Id, kind: WindowKind, space: Id, frame: Option<NSRect>, mtm: MainThreadMarker, show: impl FnOnce(&NSWindow, &Backdrop, NSRect)) -> Self {
        let size = match kind {
            WindowKind::Little => NSSize::new(520.0, 640.0),
            WindowKind::Popup => NSSize::new(500.0, 640.0),
            _ => NSSize::new(1360.0, 860.0),
        };
        let rect = NSRect::new(NSPoint::new(120.0, 120.0), size);
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable
            | NSWindowStyleMask::FullSizeContentView;
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), rect, style, NSBackingStoreType::Buffered, false)
        };
        unsafe { window.setReleasedWhenClosed(false) };
        if kind != WindowKind::Normal {
            window.setAnimationBehavior(NSWindowAnimationBehavior::DocumentWindow);
        }
        window.setTitlebarAppearsTransparent(true);
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        window.setTitle(&ns(match kind {
            WindowKind::Little => "Little Atlas",
            WindowKind::Popup | WindowKind::Normal => "Atlas",
        }));
        window.setMinSize(match kind {
            WindowKind::Little | WindowKind::Popup => NSSize::new(320.0, 280.0),
            _ => NSSize::new(480.0, 360.0),
        });
        match frame {
            Some(f) => window.setFrame_display(f, false),
            None => window.center(),
        }
        let root: Retained<RootView> = unsafe { msg_send![RootView::alloc(mtm), initWithFrame: rect] };
        root.setAutoresizesSubviews(true);
        window.setContentView(Some(&root));
        let hash = match kind {
            WindowKind::Little => "#little",
            WindowKind::Popup => "#popup",
            WindowKind::Normal => "",
        };
        let backdrop = Backdrop::new(root.bounds(), kind == WindowKind::Popup, mtm);
        paint_window(&window, backdrop.tone());
        root.addSubview(&backdrop.view);
        show(&window, &backdrop, root.bounds());
        let chrome = ChromeView::new(id, mtm, hash);
        chrome.setFrame(root.bounds());
        chrome.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        root.addSubview(&chrome);
        let delegate: Retained<WindowDelegate> =
            unsafe { msg_send![super(WindowDelegate::alloc(mtm).set_ivars(WindowDelegateIvars { window: Cell::new(id) })), init] };
        window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        let lights_observer = observe_lights(&window, id);
        let top = (kind == WindowKind::Normal).then(|| crate::topurl::TopUrl::new(&root, &backdrop.view, mtm));
        BrowserWindow {
            id,
            kind,
            window,
            root,
            chrome,
            backdrop,
            _delegate: delegate,
            space,
            active: None,
            split: Vec::new(),
            split_ratios: Vec::new(),
            split_vertical: false,
            peek: None,
            dividers: Vec::new(),
            sidebar_visible: kind == WindowKind::Normal,
            overlay: false,
            lingering: false,
            linger_ticket: 0,
            ready: false,
            fullscreen: Fullscreen::Off,
            peek_sidebar: false,
            palette: false,
            lights_observer,
            mounted: Vec::new(),
            top,
        }
    }

    pub fn is_fullscreen(&self) -> bool {
        matches!(self.fullscreen, Fullscreen::Entering | Fullscreen::On)
    }

    pub fn content_rect(&self, sidebar_width: f64, sidebar_right: bool) -> NSRect {
        let r = content_rect_in(self.kind, self.root.bounds(), self.sidebar_visible, sidebar_width, sidebar_right);
        if self.has_topbar() {
            let grow = TOPBAR - r.origin.y;
            return NSRect::new(NSPoint::new(r.origin.x, TOPBAR), NSSize::new(r.size.width, (r.size.height - grow).max(100.0)));
        }
        r
    }

    fn has_topbar(&self) -> bool {
        self.kind == WindowKind::Normal && !self.sidebar_visible && self.fullscreen == Fullscreen::On
    }

    pub fn top_strip(&self, sidebar_width: f64, sidebar_right: bool) -> Option<NSRect> {
        if !self.has_topbar() {
            return None;
        }
        let c = self.content_rect(sidebar_width, sidebar_right);
        Some(NSRect::new(NSPoint::new(c.origin.x, 0.0), NSSize::new(c.size.width, c.origin.y)))
    }

    pub fn is_split(&self) -> bool {
        self.split.len() > 1 && self.active.is_some_and(|a| self.split.contains(&a))
    }

    pub fn drop_from_split(&mut self, tab: Id) {
        let Some(i) = self.split.iter().position(|t| *t == tab) else { return };
        self.split.remove(i);
        if self.split_ratios.len() > i {
            self.split_ratios.remove(i);
        }
        if self.split.len() < 2 {
            self.split.clear();
            self.split_ratios.clear();
        }
    }

    pub fn visible_tabs(&self) -> Vec<Id> {
        if self.is_split() {
            self.split.clone()
        } else {
            self.active.into_iter().collect()
        }
    }

    pub fn shown_tabs(&self) -> Vec<Id> {
        let mut tabs = self.visible_tabs();
        tabs.extend(self.peek.as_ref().map(|p| p.tab));
        tabs
    }

    pub fn pane_ratios(&self, n: usize) -> Vec<f64> {
        let n = n.max(1);
        let sum: f64 = self.split_ratios.iter().sum();
        if self.split_ratios.len() == n && sum > 0.0 && self.split_ratios.iter().all(|r| *r > 0.0) {
            self.split_ratios.iter().map(|r| r / sum).collect()
        } else {
            vec![1.0 / n as f64; n]
        }
    }

    pub fn tab_frames(&self, sidebar_width: f64, sidebar_right: bool) -> Vec<(Id, NSRect)> {
        let rect = self.content_rect(sidebar_width, sidebar_right);
        let tabs = self.visible_tabs();
        let n = tabs.len().max(1);
        let ratios = self.pane_ratios(n);
        let vertical = self.split_vertical && n > 1;
        let length = if vertical { rect.size.height } else { rect.size.width };
        let avail = length - GAP * (n as f64 - 1.0);
        let mut start = 0.0;
        tabs.into_iter()
            .enumerate()
            .map(|(i, id)| {
                let end = if i + 1 == n { length } else { start + avail * ratios[i] };
                let (a, b) = (f64::round(start), f64::round(end));
                start = end + GAP;
                let frame = if vertical {
                    NSRect::new(NSPoint::new(rect.origin.x, rect.origin.y + a), NSSize::new(rect.size.width, b - a))
                } else {
                    NSRect::new(NSPoint::new(rect.origin.x + a, rect.origin.y), NSSize::new(b - a, rect.size.height))
                };
                (id, frame)
            })
            .collect()
    }

    pub fn sync_dividers(&mut self, frames: &[(Id, NSRect)], mtm: MainThreadMarker) -> bool {
        let need = frames.len().saturating_sub(1);
        while self.dividers.len() > need {
            if let Some(d) = self.dividers.pop() {
                d.removeFromSuperview();
            }
        }
        let mut added = false;
        while self.dividers.len() < need {
            let d = SplitDivider::new(self.id, mtm);
            self.root.addSubview(&d);
            self.dividers.push(d);
            added = true;
        }
        let vertical = self.split_vertical;
        for (i, d) in self.dividers.iter().enumerate() {
            let (a, b) = (frames[i].1, frames[i + 1].1);
            let gap = if vertical {
                let y = a.origin.y + a.size.height;
                NSRect::new(NSPoint::new(a.origin.x, y), NSSize::new(a.size.width, b.origin.y - y))
            } else {
                let x = a.origin.x + a.size.width;
                NSRect::new(NSPoint::new(x, a.origin.y), NSSize::new(b.origin.x - x, a.size.height))
            };
            d.configure(i, vertical, gap);
        }
        added
    }

    pub fn mount(&mut self, frames: &[(Id, NSRect, Retained<WKWebView>)]) {
        let keep: Vec<Id> = frames.iter().map(|f| f.0).collect();
        self.mounted.retain(|(id, wv)| {
            if keep.contains(id) {
                true
            } else {
                wv.removeFromSuperview();
                false
            }
        });
        let radius = if self.kind == WindowKind::Popup { 0.0 } else { 8.0 };
        let staying = !self.mounted.is_empty();
        if self.kind == WindowKind::Normal && frames.len() == 1 {
            crate::tab::note_content_size(frames[0].1.size);
        }
        for (id, frame, wv) in frames {
            let elsewhere = wv.window().is_some_and(|w| !w.contentView().is_some_and(|v| v.isKindOfClass(<RootView as objc2::ClassType>::class())));
            if elsewhere {
                if !self.mounted.iter().any(|(m, _)| m == id) {
                    self.mounted.push((*id, wv.clone()));
                }
                continue;
            }
            wv.setFrame(*frame);
            if let Some(layer) = wv.layer() {
                layer.setCornerRadius(radius);
            }
            let attached = unsafe { wv.superview() }.is_some_and(|s| std::ptr::eq(&*s, &**self.root as &NSView));
            if !attached {
                self.root.addSubview_positioned_relativeTo(wv, NSWindowOrderingMode::Above, Some(&self.chrome));
                if staying && frames.len() > 1 {
                    wv.setAlphaValue(0.0);
                    crate::hud::fade(wv, 1.0, 0.2);
                }
            }
            follow_system(wv);
            if !self.mounted.iter().any(|(m, _)| m == id) {
                self.mounted.push((*id, wv.clone()));
            }
        }
        if self.overlay || self.lingering {
            self.raise_chrome();
        }
    }

    pub fn unmount(&mut self, tab: Id) {
        self.mounted.retain(|(id, wv)| {
            if *id == tab {
                wv.removeFromSuperview();
                false
            } else {
                true
            }
        });
    }

    pub fn chrome_frame(&self, sidebar_width: f64, sidebar_right: bool) -> NSRect {
        let b = self.root.bounds();
        let (w, h) = (b.size.width, b.size.height);
        if self.overlay || self.lingering || self.visible_tabs().is_empty() {
            return b;
        }
        match self.kind {
            WindowKind::Little => NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, LITTLE_BAR + 2.0)),
            WindowKind::Popup => NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, POPUP_BAR + 2.0)),
            _ => {
                let width = if self.sidebar_visible { sidebar_width + 4.0 } else { 10.0 };
                let x = if sidebar_right { w - width } else { 0.0 };
                NSRect::new(NSPoint::new(x, 0.0), NSSize::new(width, h))
            }
        }
    }

    pub fn place_chrome(&self, sidebar_width: f64, sidebar_right: bool) {
        let frame = self.chrome_frame(sidebar_width, sidebar_right);
        let b = self.root.bounds();
        let mut mask = NSAutoresizingMaskOptions::empty();
        if frame.size.width == b.size.width {
            mask |= NSAutoresizingMaskOptions::ViewWidthSizable;
        } else if frame.origin.x > 0.0 {
            mask |= NSAutoresizingMaskOptions::ViewMinXMargin;
        }
        if frame.size.height == b.size.height {
            mask |= NSAutoresizingMaskOptions::ViewHeightSizable;
        }
        self.chrome.setAutoresizingMask(mask);
        if self.chrome.frame() != frame {
            self.chrome.setFrame(frame);
        }
        self.place_traffic_lights(sidebar_width, sidebar_right);
    }

    fn lights_anchor(&self, sidebar_width: f64, sidebar_right: bool) -> Option<(Option<f64>, f64)> {
        let w = self.root.bounds().size.width;
        match self.kind {
            WindowKind::Little => Some((None, LITTLE_BAR / 2.0)),
            WindowKind::Popup => Some((None, POPUP_BAR / 2.0)),
            _ if self.sidebar_visible => {
                let left = if sidebar_right { w - sidebar_width + 6.0 } else { MARGIN };
                Some((Some(left + LIGHTS_INSET), TOPBAR / 2.0))
            }
            _ if self.peek_sidebar => {
                let left = if sidebar_right { w - sidebar_width } else { MARGIN * 2.0 };
                Some((Some(left + LIGHTS_INSET), MARGIN + TOPBAR / 2.0))
            }
            _ => None,
        }
    }

    pub fn lights_width(&self) -> f64 {
        let buttons = self.light_buttons();
        let Some(base) = native_lights(&buttons) else { return 0.0 };
        let last = buttons.last().map(|b| b.frame().size.width).unwrap_or(0.0);
        (base[2] - base[0] + last + LIGHTS_GAP).round()
    }

    pub fn lights_debug(&self) -> serde_json::Value {
        let rects: Vec<serde_json::Value> = self
            .light_buttons()
            .iter()
            .map(|b| {
                let r = self.root.convertRect_fromView(b.bounds(), Some(b));
                serde_json::json!({ "x": r.origin.x, "y": r.origin.y, "w": r.size.width, "h": r.size.height, "hidden": b.isHidden(), "alpha": b.alphaValue() })
            })
            .collect();
        serde_json::json!({ "id": self.id, "kind": self.kind.name(), "fullscreen": format!("{:?}", self.fullscreen), "lights": rects })
    }

    fn light_buttons(&self) -> Vec<Retained<NSButton>> {
        LIGHTS.iter().filter_map(|k| self.window.standardWindowButton(*k)).collect()
    }

    pub fn place_traffic_lights(&self, sidebar_width: f64, sidebar_right: bool) {
        let buttons = self.light_buttons();
        if buttons.len() != LIGHTS.len() {
            return;
        }
        let moving = matches!(self.fullscreen, Fullscreen::Entering | Fullscreen::Exiting);
        let container = unsafe { buttons[0].superview() }.and_then(|bar| unsafe { bar.superview() });
        if let Some(c) = &container {
            let full = moving || self.fullscreen == Fullscreen::On;
            for sub in c.subviews().to_vec() {
                if sub.class().name().to_string_lossy().contains("TitlebarDecoration") && sub.isHidden() == full {
                    sub.setHidden(!full);
                }
            }
        }
        if moving || self.fullscreen == Fullscreen::On {
            if let Some(c) = &container {
                if let Some(width) = unsafe { c.superview() }.map(|p| p.bounds().size.width) {
                    let f = c.frame();
                    if f.origin.x != 0.0 || f.size.width != width {
                        c.setFrame(NSRect::new(NSPoint::new(0.0, f.origin.y), NSSize::new(width, f.size.height)));
                    }
                }
            }
        }
        if self.fullscreen == Fullscreen::On {
            for b in &buttons {
                if b.isHidden() {
                    b.setHidden(false);
                }
                b.setAlphaValue(1.0);
            }
            return;
        }
        let anchor = if moving { None } else { self.lights_anchor(sidebar_width, sidebar_right) };
        let Some((x, cy)) = anchor else {
            for b in &buttons {
                if !b.isHidden() {
                    b.setHidden(true);
                }
            }
            if let Some(c) = container.filter(|_| !moving) {
                let f = c.frame();
                if f.size.width != 0.0 {
                    c.setFrame(NSRect::new(f.origin, NSSize::new(0.0, f.size.height)));
                }
            }
            return;
        };
        let Some(base) = native_lights(&buttons) else { return };
        let Some(bar) = (unsafe { buttons[0].superview() }) else { return };
        let size = buttons[0].frame().size;
        let x_root = x.unwrap_or(base[0]);
        let span = base[2] - base[0] + size.width;
        if let Some(container) = unsafe { bar.superview() } {
            let need = (cy + size.height / 2.0 + 4.0).ceil();
            let f = container.frame();
            let height = f.size.height.max(need);
            let parent = unsafe { container.superview() };
            let flipped = parent.as_ref().is_some_and(|p| p.isFlipped());
            let y = if flipped { f.origin.y } else { f.origin.y + f.size.height - height };
            let left = parent.as_ref().map_or(x_root, |p| p.convertPoint_fromView(NSPoint::new(x_root, 0.0), Some(&self.root)).x) - LIGHTS_PAD;
            let want = NSRect::new(NSPoint::new(left.round(), y), NSSize::new((span + LIGHTS_PAD * 2.0).round(), height));
            if f != want {
                container.setFrame(want);
            }
        }
        let center = bar.convertPoint_fromView(NSPoint::new(0.0, cy), Some(&self.root));
        let x0 = Some(bar.convertPoint_fromView(NSPoint::new(x_root, cy), Some(&self.root)).x);
        for (i, b) in buttons.iter().enumerate() {
            let frame = b.frame();
            let ox = x0.map(|x0| x0 + base[i] - base[0]).unwrap_or(base[i]);
            let origin = NSPoint::new(ox.round(), (center.y - frame.size.height / 2.0).round());
            if (frame.origin.x - origin.x).abs() > 0.1 || (frame.origin.y - origin.y).abs() > 0.1 {
                b.setFrameOrigin(origin);
            }
            if b.isHidden() {
                b.setAlphaValue(0.0);
                b.setHidden(false);
                b.animator().setAlphaValue(1.0);
            }
        }
    }

    pub fn layout_backdrop(&self, frames: &[(Id, NSRect)], content: NSRect) {
        let split = self.is_split();
        let cards = if frames.is_empty() {
            vec![Card { rect: content, active: false }]
        } else {
            frames.iter().map(|(id, rect)| Card { rect: *rect, active: split && self.active == Some(*id) }).collect()
        };
        self.backdrop.layout(cards);
    }

    pub fn set_overlay(&mut self, on: bool) {
        if self.overlay == on {
            return;
        }
        self.overlay = on;
        self.chrome.set_drag_suspended(on);
        self.lingering = false;
        self.linger_ticket += 1;
        if on {
            self.raise_chrome();
            self.window.makeFirstResponder(Some(&self.chrome));
        } else {
            self.root.addSubview_positioned_relativeTo(&self.chrome, NSWindowOrderingMode::Above, Some(&self.backdrop.view));
            self.focus_content();
        }
    }

    pub fn linger(&mut self) {
        self.lingering = true;
        self.raise_chrome();
    }

    pub fn settle(&mut self) {
        if !self.lingering || self.overlay {
            return;
        }
        self.lingering = false;
        self.root.addSubview_positioned_relativeTo(&self.chrome, NSWindowOrderingMode::Above, Some(&self.backdrop.view));
    }

    pub fn raise_chrome(&self) {
        self.root.addSubview_positioned_relativeTo(&self.chrome, NSWindowOrderingMode::Above, None);
    }

    pub fn focus_content(&self) {
        if let Some(peek) = &self.peek {
            self.window.makeFirstResponder(Some(&peek.webview));
            return;
        }
        if let Some(active) = self.active {
            if let Some(view) = crate::pdfedit::focus_view(active) {
                self.window.makeFirstResponder(Some(&view));
                return;
            }
            if let Some((_, wv)) = self.mounted.iter().find(|(id, _)| *id == active) {
                self.window.makeFirstResponder(Some(wv));
                return;
            }
        }
        self.window.makeFirstResponder(Some(&self.chrome));
    }

    pub fn is_key(&self) -> bool {
        self.window.isKeyWindow()
    }

    pub fn sync_appearance(&self) {
        if self.backdrop.sync_appearance() {
            paint_window(&self.window, self.backdrop.tone());
        }
        self.sync_content_appearance();
    }

    pub fn sync_content_appearance(&self) {
        for (_, wv) in &self.mounted {
            follow_system(wv);
        }
        if let Some(peek) = &self.peek {
            follow_system(&peek.webview);
        }
    }
}

fn paint_window(window: &NSWindow, tone: crate::backdrop::Tone) {
    let [r, g, b] = crate::backdrop::palette(tone).base[0];
    window.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(r / 255.0, g / 255.0, b / 255.0, 1.0)));
}

pub fn follow_system(view: &NSView) {
    let look = NSApplication::sharedApplication(view.mtm()).effectiveAppearance();
    if view.appearance().is_none_or(|a| a.name() != look.name()) {
        view.setAppearance(Some(&look));
    }
}

thread_local! {
    static NATIVE_LIGHTS: Cell<Option<[f64; 3]>> = const { Cell::new(None) };
}

fn native_lights(buttons: &[Retained<NSButton>]) -> Option<[f64; 3]> {
    if let Some(known) = NATIVE_LIGHTS.get() {
        return Some(known);
    }
    if buttons.len() != LIGHTS.len() {
        return None;
    }
    let base = [buttons[0].frame().origin.x, buttons[1].frame().origin.x, buttons[2].frame().origin.x];
    NATIVE_LIGHTS.set(Some(base));
    Some(base)
}

fn observe_lights(window: &NSWindow, id: Id) -> Option<Retained<AnyObject>> {
    let button = window.standardWindowButton(NSWindowButton::CloseButton)?;
    button.setPostsFrameChangedNotifications(true);
    let block = RcBlock::new(move |_n: NonNull<NSNotification>| {
        dispatch(Event::Window { window: id, ev: WindowEvent::Lights });
    });
    let token = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSViewFrameDidChangeNotification),
            Some(&button),
            None,
            &block,
        )
    };
    Some(unsafe { Retained::cast_unchecked(token) })
}

impl Drop for BrowserWindow {
    fn drop(&mut self) {
        if let Some(token) = self.lights_observer.take() {
            unsafe { NSNotificationCenter::defaultCenter().removeObserver(&token) };
        }
    }
}

pub fn content_rect_in(kind: WindowKind, b: NSRect, sidebar_visible: bool, sidebar_width: f64, sidebar_right: bool) -> NSRect {
    let (w, h) = (b.size.width, b.size.height);
    if kind == WindowKind::Popup {
        return NSRect::new(NSPoint::new(0.0, POPUP_BAR), NSSize::new(w, (h - POPUP_BAR).max(100.0)));
    }
    let top = match kind {
        WindowKind::Little => LITTLE_BAR,
        _ => MARGIN,
    };
    let side = if sidebar_visible { sidebar_width } else { MARGIN };
    let x = if sidebar_right { MARGIN } else { side };
    NSRect::new(NSPoint::new(x, top), NSSize::new((w - side - MARGIN).max(100.0), (h - top - MARGIN).max(100.0)))
}
