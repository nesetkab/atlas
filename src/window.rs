use crate::app::{dispatch, Event, WindowEvent};
use crate::backdrop::{Backdrop, Card};
use crate::chrome::ChromeView;
use crate::state::Id;
use crate::util::ns;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSAutoresizingMaskOptions, NSBackingStoreType, NSBezierPath, NSColor, NSCursor, NSEvent,
    NSTrackingArea, NSTrackingAreaOptions, NSView, NSWindow, NSWindowDelegate, NSWindowButton, NSWindowOrderingMode, NSWindowStyleMask,
    NSWindowTitleVisibility,
};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
use objc2_web_kit::WKWebView;
use std::cell::Cell;

pub const MARGIN: f64 = 8.0;
pub const GAP: f64 = 8.0;
pub const LITTLE_BAR: f64 = 40.0;
pub const POPUP_BAR: f64 = 30.0;
pub const MIN_PANE: f64 = 160.0;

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

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn did_enter_fullscreen(&self, _n: &NSNotification) {
            dispatch(Event::Window { window: self.ivars().window.get(), ev: WindowEvent::Fullscreen(true) });
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn did_exit_fullscreen(&self, _n: &NSNotification) {
            dispatch(Event::Window { window: self.ivars().window.get(), ev: WindowEvent::Fullscreen(false) });
        }
    }
);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WindowKind {
    Normal,
    Incognito,
    Little,
    Popup,
}

impl WindowKind {
    pub fn name(self) -> &'static str {
        match self {
            WindowKind::Normal => "normal",
            WindowKind::Incognito => "incognito",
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
    pub private: bool,
    pub peek: Option<crate::views::Peek>,
    dividers: Vec<Retained<SplitDivider>>,
    pub sidebar_visible: bool,
    pub overlay: bool,
    pub lingering: bool,
    pub linger_ticket: u64,
    pub ready: bool,
    pub fullscreen: bool,
    pub mounted: Vec<(Id, Retained<WKWebView>)>,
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
        window.setTitlebarAppearsTransparent(true);
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        window.setTitle(&ns(match kind {
            WindowKind::Incognito => "Atlas Incognito",
            WindowKind::Little => "Little Atlas",
            WindowKind::Popup | WindowKind::Normal => "Atlas",
        }));
        window.setMinSize(match kind {
            WindowKind::Little | WindowKind::Popup => NSSize::new(320.0, 280.0),
            _ => NSSize::new(480.0, 360.0),
        });
        window.setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
        if kind == WindowKind::Incognito {
            window.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
        }
        match frame {
            Some(f) => window.setFrame_display(f, false),
            None => window.center(),
        }
        let root: Retained<RootView> = unsafe { msg_send![RootView::alloc(mtm), initWithFrame: rect] };
        root.setAutoresizesSubviews(true);
        window.setContentView(Some(&root));
        let hash = match kind {
            WindowKind::Little => "#little",
            WindowKind::Incognito => "#incognito",
            WindowKind::Popup => "#popup",
            WindowKind::Normal => "",
        };
        let backdrop = Backdrop::new(root.bounds(), kind == WindowKind::Popup, mtm);
        root.addSubview(&backdrop.view);
        show(&window, &backdrop, root.bounds());
        let chrome = ChromeView::new(id, mtm, hash);
        chrome.setFrame(root.bounds());
        chrome.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        root.addSubview(&chrome);
        let delegate: Retained<WindowDelegate> =
            unsafe { msg_send![super(WindowDelegate::alloc(mtm).set_ivars(WindowDelegateIvars { window: Cell::new(id) })), init] };
        window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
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
            private: kind == WindowKind::Incognito,
            peek: None,
            dividers: Vec::new(),
            sidebar_visible: matches!(kind, WindowKind::Normal | WindowKind::Incognito),
            overlay: false,
            lingering: false,
            linger_ticket: 0,
            ready: false,
            fullscreen: false,
            mounted: Vec::new(),
        }
    }

    pub fn content_rect(&self, sidebar_width: f64, sidebar_right: bool) -> NSRect {
        content_rect_in(self.kind, self.root.bounds(), self.sidebar_visible, sidebar_width, sidebar_right)
    }

    pub fn is_split(&self) -> bool {
        self.split.len() > 1 && self.active.is_some_and(|a| self.split.contains(&a))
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
        for (id, frame, wv) in frames {
            wv.setFrame(*frame);
            if let Some(layer) = wv.layer() {
                layer.setCornerRadius(radius);
            }
            let attached = unsafe { wv.superview() }.is_some_and(|s| std::ptr::eq(&*s, &**self.root as &NSView));
            if !attached {
                self.root.addSubview_positioned_relativeTo(wv, NSWindowOrderingMode::Above, Some(&self.chrome));
            }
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

    pub fn place_traffic_lights(&self, sidebar_width: f64, sidebar_right: bool) {
        let buttons = [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton];
        let shift = if sidebar_right && self.sidebar_visible && self.kind == WindowKind::Normal {
            self.root.bounds().size.width - sidebar_width - 2.0
        } else {
            0.0
        };
        TRAFFIC_X.with(|cell| {
            for (i, kind) in buttons.into_iter().enumerate() {
                let Some(button) = self.window.standardWindowButton(kind) else { continue };
                let mut origin = button.frame().origin;
                let base = {
                    let mut known = cell.borrow_mut();
                    *known[i].get_or_insert(origin.x)
                };
                let x = base + shift;
                if (origin.x - x).abs() > 0.5 {
                    origin.x = x;
                    button.setFrameOrigin(origin);
                }
            }
        });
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
}

thread_local! {
    static TRAFFIC_X: std::cell::RefCell<[Option<f64>; 3]> = const { std::cell::RefCell::new([None; 3]) };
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
