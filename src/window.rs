use crate::app::{dispatch, Event, WindowEvent};
use crate::chrome::ChromeView;
use crate::state::Id;
use crate::util::ns;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSView, NSWindow, NSWindowDelegate, NSWindowOrderingMode,
    NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
use objc2_web_kit::WKWebView;
use std::cell::Cell;

pub const MARGIN: f64 = 8.0;
pub const GAP: f64 = 8.0;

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
}

pub struct BrowserWindow {
    pub id: Id,
    pub kind: WindowKind,
    pub window: Retained<NSWindow>,
    pub root: Retained<RootView>,
    pub chrome: Retained<ChromeView>,
    _delegate: Retained<WindowDelegate>,
    pub space: Id,
    pub active: Option<Id>,
    pub split: Vec<Id>,
    pub sidebar_visible: bool,
    pub sidebar_peek: bool,
    pub overlay: bool,
    pub ready: bool,
    pub fullscreen: bool,
    pub mounted: Vec<(Id, Retained<WKWebView>)>,
}

impl BrowserWindow {
    pub fn new(id: Id, kind: WindowKind, space: Id, frame: Option<NSRect>, mtm: MainThreadMarker) -> Self {
        let size = match kind {
            WindowKind::Little => NSSize::new(520.0, 640.0),
            _ => NSSize::new(1360.0, 860.0),
        };
        let rect = frame.unwrap_or(NSRect::new(NSPoint::new(120.0, 120.0), size));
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
            WindowKind::Normal => "Atlas",
        }));
        window.setMinSize(NSSize::new(480.0, 360.0));
        window.setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
        if frame.is_none() && kind == WindowKind::Normal {
            window.center();
        }
        let root: Retained<RootView> = unsafe { msg_send![RootView::alloc(mtm), initWithFrame: rect] };
        root.setAutoresizesSubviews(true);
        window.setContentView(Some(&root));
        let hash = match kind {
            WindowKind::Little => "#little",
            WindowKind::Incognito => "#incognito",
            WindowKind::Normal => "",
        };
        let chrome = ChromeView::new(id, mtm, hash);
        chrome.setFrame(root.bounds());
        chrome.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        root.addSubview(&chrome);
        let delegate: Retained<WindowDelegate> =
            unsafe { msg_send![super(WindowDelegate::alloc(mtm).set_ivars(WindowDelegateIvars { window: Cell::new(id) })), init] };
        window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        if kind == WindowKind::Normal {
            window.setFrameAutosaveName(&ns("AtlasMainWindow"));
        }
        BrowserWindow {
            id,
            kind,
            window,
            root,
            chrome,
            _delegate: delegate,
            space,
            active: None,
            split: Vec::new(),
            sidebar_visible: kind != WindowKind::Little,
            sidebar_peek: false,
            overlay: false,
            ready: false,
            fullscreen: false,
            mounted: Vec::new(),
        }
    }

    pub fn content_rect(&self, sidebar_width: f64, sidebar_right: bool) -> NSRect {
        let b = self.root.bounds();
        let (w, h) = (b.size.width, b.size.height);
        let top = match self.kind {
            WindowKind::Little => 38.0,
            _ => MARGIN,
        };
        let side = if self.sidebar_visible { sidebar_width } else { MARGIN };
        let x = if sidebar_right { MARGIN } else { side };
        NSRect::new(NSPoint::new(x, top), NSSize::new((w - side - MARGIN).max(100.0), (h - top - MARGIN).max(100.0)))
    }

    pub fn visible_tabs(&self) -> Vec<Id> {
        if self.split.len() > 1 && self.active.is_some_and(|a| self.split.contains(&a)) {
            self.split.clone()
        } else {
            self.active.into_iter().collect()
        }
    }

    pub fn tab_frames(&self, sidebar_width: f64, sidebar_right: bool) -> Vec<(Id, NSRect)> {
        let rect = self.content_rect(sidebar_width, sidebar_right);
        let tabs = self.visible_tabs();
        let n = tabs.len().max(1) as f64;
        let each = (rect.size.width - GAP * (n - 1.0)) / n;
        tabs.into_iter()
            .enumerate()
            .map(|(i, id)| {
                let x = rect.origin.x + i as f64 * (each + GAP);
                (id, NSRect::new(NSPoint::new(x, rect.origin.y), NSSize::new(each, rect.size.height)))
            })
            .collect()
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
        for (id, frame, wv) in frames {
            wv.setFrame(*frame);
            let attached = unsafe { wv.superview() }.is_some_and(|s| std::ptr::eq(&*s, &**self.root as &NSView));
            if !attached {
                self.root.addSubview_positioned_relativeTo(wv, NSWindowOrderingMode::Above, Some(&self.chrome));
            }
            if !self.mounted.iter().any(|(m, _)| m == id) {
                self.mounted.push((*id, wv.clone()));
            }
        }
        if self.overlay {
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

    pub fn set_overlay(&mut self, on: bool) {
        if self.overlay == on {
            return;
        }
        self.overlay = on;
        if on {
            self.raise_chrome();
            self.window.makeFirstResponder(Some(&self.chrome));
        } else {
            self.root.addSubview_positioned_relativeTo(&self.chrome, NSWindowOrderingMode::Below, None);
            self.focus_content();
        }
    }

    fn raise_chrome(&self) {
        self.root.addSubview_positioned_relativeTo(&self.chrome, NSWindowOrderingMode::Above, None);
    }

    pub fn focus_content(&self) {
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
