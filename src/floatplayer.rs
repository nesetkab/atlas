use crate::app::{dispatch, App, Event};
use crate::state::Id;
use crate::util::ns;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSButton, NSColor, NSEvent, NSFontWeightSemibold, NSImage, NSImageSymbolConfiguration, NSPanel, NSScreen,
    NSTrackingArea, NSTrackingAreaOptions, NSView, NSWindowCollectionBehavior, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_foundation::{NSNotification, NSObjectProtocol, NSPoint, NSRect, NSSize};
use objc2_web_kit::WKWebView;
use std::cell::{Cell, RefCell};

const BAR: f64 = 36.0;
const RADIUS: f64 = 6.0;
const MIN_WIDTH: f64 = 160.0;
const DEFAULT_WIDTH: f64 = 400.0;

const STYLE: &str = "html.atlas-float, html.atlas-float body { overflow: hidden !important; }\
html.atlas-float [data-atlas-float-up] { transform: none !important; filter: none !important; contain: none !important; perspective: none !important; will-change: auto !important; }\
html.atlas-float [data-atlas-float] { position: fixed !important; inset: 0 !important; width: 100vw !important; height: 100vh !important; max-width: none !important; max-height: none !important; margin: 0 !important; transform: none !important; border-radius: 0 !important; z-index: 2147483647 !important; background: #000 !important; object-fit: contain !important; }\
html.atlas-float [data-atlas-float] video[data-atlas-float-video] { position: absolute !important; inset: 0 !important; width: 100% !important; height: 100% !important; object-fit: contain !important; }\
html.atlas-float [data-atlas-float] .ytp-chrome-bottom { width: calc(100% - 24px) !important; left: 12px !important; }";

const ENTER_JS: &str = r#"(() => {
  const vids = [...document.querySelectorAll('video')].filter((v) => v.readyState > 0 && v.videoWidth > 0);
  const area = (v) => { const r = v.getBoundingClientRect(); return r.width * r.height; };
  const playing = vids.filter((v) => !v.paused && !v.ended);
  const pool = (playing.length ? playing : vids).sort((a, b) => area(b) - area(a));
  const v = pool[0];
  if (!v) return 'none';
  if (AUTO && (!playing.length || v.muted)) return 'none';
  if (!document.getElementById('atlas-float-style')) {
    const s = document.createElement('style');
    s.id = 'atlas-float-style';
    s.textContent = STYLE;
    (document.head || document.documentElement).append(s);
  }
  const root = v.closest('#movie_player, .html5-video-player') || v;
  root.setAttribute('data-atlas-float', '');
  v.setAttribute('data-atlas-float-video', '');
  for (let e = root.parentElement; e && e !== document.documentElement; e = e.parentElement) e.setAttribute('data-atlas-float-up', '');
  document.documentElement.classList.add('atlas-float');
  window.dispatchEvent(new Event('resize'));
  return JSON.stringify({ w: v.videoWidth, h: v.videoHeight });
})()"#;

const EXIT_JS: &str = r#"(() => {
  document.documentElement.classList.remove('atlas-float');
  const v = document.querySelector('video[data-atlas-float-video]');
  if (v && PAUSE) v.pause();
  for (const a of ['data-atlas-float', 'data-atlas-float-video', 'data-atlas-float-up']) document.querySelectorAll(`[${a}]`).forEach((e) => e.removeAttribute(a));
  window.dispatchEvent(new Event('resize'));
  return 'ok';
})()"#;

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasFloatPanel"]
    pub struct FloatPanel;

    impl FloatPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }
    }
);

pub struct HoverIvars {
    buttons: RefCell<Vec<Retained<NSButton>>>,
    shown: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasFloatHover"]
    #[ivars = HoverIvars]
    pub struct HoverView;

    impl HoverView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> *mut NSView {
            let hit: *mut NSView = unsafe { msg_send![super(self), hitTest: point] };
            if hit.is_null() {
                return hit;
            }
            if !std::ptr::eq(hit, self as *const HoverView as *const NSView) {
                return hit;
            }
            let local = self.convertPoint_fromView(point, unsafe { self.superview() }.as_deref());
            if local.y <= BAR {
                hit
            } else {
                std::ptr::null_mut()
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if event.clickCount() == 2 {
                dispatch(Event::Async(Box::new(back)));
                return;
            }
            if let Some(w) = self.window() {
                w.performWindowDragWithEvent(event);
            }
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            self.show_controls(true);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.show_controls(false);
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            for area in self.trackingAreas().iter() {
                self.removeTrackingArea(&area);
            }
            let options = NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::ActiveAlways | NSTrackingAreaOptions::InVisibleRect;
            let area = unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), self.bounds(), options, Some(self), None) };
            self.addTrackingArea(&area);
            let _: () = unsafe { msg_send![super(self), updateTrackingAreas] };
        }

        #[unsafe(method(floatClose:))]
        fn close_clicked(&self, _sender: Option<&AnyObject>) {
            dispatch(Event::Async(Box::new(|app: &mut App| close(app, true))));
        }

        #[unsafe(method(floatBack:))]
        fn back_clicked(&self, _sender: Option<&AnyObject>) {
            dispatch(Event::Async(Box::new(back)));
        }
    }

    unsafe impl NSObjectProtocol for HoverView {}

    unsafe impl NSWindowDelegate for HoverView {
        #[unsafe(method(windowDidMove:))]
        fn did_move(&self, _n: &NSNotification) {
            dispatch(Event::Async(Box::new(remember)));
        }

        #[unsafe(method(windowDidEndLiveResize:))]
        fn did_resize(&self, _n: &NSNotification) {
            dispatch(Event::Async(Box::new(remember)));
        }
    }
);

impl HoverView {
    fn show_controls(&self, on: bool) {
        if self.ivars().shown.replace(on) == on {
            return;
        }
        for b in self.ivars().buttons.borrow().iter() {
            crate::hud::fade(b, if on { 1.0 } else { 0.0 }, crate::hud::FAST);
        }
    }

    fn layout_buttons(&self) {
        let w = self.bounds().size.width;
        let buttons = self.ivars().buttons.borrow();
        if let Some(close) = buttons.first() {
            close.setFrame(NSRect::new(NSPoint::new(8.0, 8.0), NSSize::new(22.0, 22.0)));
        }
        if let Some(back) = buttons.get(1) {
            back.setFrame(NSRect::new(NSPoint::new(w - 30.0, 8.0), NSSize::new(22.0, 22.0)));
        }
    }
}

struct Float {
    panel: Retained<FloatPanel>,
    hover: Retained<HoverView>,
    tab: Option<Id>,
    win: Id,
    webview: Option<Retained<WKWebView>>,
}

thread_local! {
    static FLOAT: RefCell<Option<Float>> = const { RefCell::new(None) };
}

pub fn tab() -> Option<Id> {
    FLOAT.with(|f| f.borrow().as_ref().and_then(|f| f.tab))
}

fn button(symbol: &str, tip: &str, action: objc2::runtime::Sel, target: &HoverView, mtm: MainThreadMarker) -> Retained<NSButton> {
    let config = NSImageSymbolConfiguration::configurationWithPointSize_weight(10.0, unsafe { NSFontWeightSemibold });
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(symbol), Some(&ns(tip)))
        .and_then(|i| i.imageWithSymbolConfiguration(&config))
        .unwrap_or_else(NSImage::new);
    let b = unsafe { NSButton::buttonWithImage_target_action(&image, Some(target as &AnyObject), Some(action), mtm) };
    b.setBordered(false);
    b.setContentTintColor(Some(&NSColor::whiteColor()));
    b.setToolTip(Some(&ns(tip)));
    b.setRefusesFirstResponder(true);
    b.setWantsLayer(true);
    if let Some(layer) = b.layer() {
        layer.setCornerRadius(11.0);
        layer.setBackgroundColor(Some(&NSColor::blackColor().colorWithAlphaComponent(0.55).CGColor()));
    }
    b.setAlphaValue(0.0);
    b
}

fn create(mtm: MainThreadMarker) -> (Retained<FloatPanel>, Retained<HoverView>) {
    let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::Resizable | NSWindowStyleMask::NonactivatingPanel;
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(DEFAULT_WIDTH, DEFAULT_WIDTH * 9.0 / 16.0));
    let panel: Retained<FloatPanel> =
        unsafe { msg_send![FloatPanel::alloc(mtm), initWithContentRect: frame, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false] };
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setFloatingPanel(true);
    panel.setHidesOnDeactivate(false);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);
    panel.setMinSize(NSSize::new(MIN_WIDTH, MIN_WIDTH * 9.0 / 16.0));
    panel.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary);
    let content = NSView::new(mtm);
    content.setWantsLayer(true);
    if let Some(layer) = content.layer() {
        layer.setCornerRadius(RADIUS);
        layer.setMasksToBounds(true);
        layer.setBackgroundColor(Some(&NSColor::blackColor().CGColor()));
    }
    panel.setContentView(Some(&content));
    let hover: Retained<HoverView> = unsafe { msg_send![super(HoverView::alloc(mtm).set_ivars(HoverIvars { buttons: RefCell::new(Vec::new()), shown: Cell::new(false) })), init] };
    hover.setFrame(content.bounds());
    hover.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
    let close = button("xmark", "Close", sel!(floatClose:), &hover, mtm);
    let back = button("arrow.up.left.and.arrow.down.right", "Back to Tab", sel!(floatBack:), &hover, mtm);
    back.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
    hover.addSubview(&close);
    hover.addSubview(&back);
    *hover.ivars().buttons.borrow_mut() = vec![close, back];
    hover.layout_buttons();
    content.addSubview(&hover);
    panel.setDelegate(Some(ProtocolObject::from_ref(&*hover)));
    (panel, hover)
}

fn initial_frame(app: &App, ratio: f64) -> NSRect {
    if let Some([x, y, w]) = app.session.settings.float_frame {
        let w = w.max(MIN_WIDTH);
        let frame = NSRect::new(NSPoint::new(x, y), NSSize::new(w, (w / ratio).round()));
        if crate::views::on_screen(frame, app.mtm) {
            return frame;
        }
    }
    let screen = NSScreen::mainScreen(app.mtm).map(|s| s.visibleFrame()).unwrap_or(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1440.0, 900.0)));
    let h = (DEFAULT_WIDTH / ratio).round();
    NSRect::new(NSPoint::new(screen.origin.x + screen.size.width - DEFAULT_WIDTH - 16.0, screen.origin.y + 16.0), NSSize::new(DEFAULT_WIDTH, h))
}

fn remember(app: &mut App) {
    let Some(f) = FLOAT.with(|f| f.borrow().as_ref().filter(|f| f.tab.is_some()).map(|f| f.panel.frame())) else { return };
    if crate::dev::background() && f.origin.x < -10000.0 {
        return;
    }
    app.session.settings.float_frame = Some([f.origin.x, f.origin.y, f.size.width]);
    app.request_save();
}

pub fn toggle(app: &mut App, win: Id, tab: Id) {
    if self::tab() == Some(tab) {
        close(app, false);
        return;
    }
    open(app, win, tab, false);
}

pub fn open(app: &mut App, win: Id, tab: Id, auto: bool) {
    let Some(wv) = app.runtime.get(&tab).and_then(|r| r.webview.clone()) else { return };
    let js = ENTER_JS.replace("AUTO", if auto { "true" } else { "false" }).replace("STYLE", &serde_json::to_string(STYLE).unwrap_or_default());
    crate::content::eval_atlas(&wv, &js, move |res| {
        let res = res.unwrap_or_default();
        if res == "none" || res.is_empty() {
            if !auto {
                dispatch(Event::Async(Box::new(move |app: &mut App| crate::hud::toast(app, win, "No video on this page"))));
            }
            return;
        }
        let v: serde_json::Value = serde_json::from_str(&res).unwrap_or_default();
        let (w, h) = (v["w"].as_f64().unwrap_or(16.0), v["h"].as_f64().unwrap_or(9.0));
        let ratio = if w > 0.0 && h > 0.0 { (w / h).clamp(0.3, 4.0) } else { 16.0 / 9.0 };
        dispatch(Event::Async(Box::new(move |app: &mut App| place(app, win, tab, ratio, auto))));
    });
}

fn place(app: &mut App, win: Id, tab: Id, ratio: f64, auto: bool) {
    let Some(wv) = app.runtime.get(&tab).and_then(|r| r.webview.clone()) else { return };
    let showing = app.windows.iter().find(|w| w.shown_tabs().contains(&tab)).map(|w| (w.id, w.space));
    if auto && showing.is_some() {
        crate::content::eval_atlas(&wv, &EXIT_JS.replace("PAUSE", "false"), |_| {});
        return;
    }
    if self::tab().is_some_and(|t| t != tab) {
        close(app, true);
    }
    for w in app.windows.iter_mut() {
        w.unmount(tab);
    }
    let mtm = app.mtm;
    let fresh = FLOAT.with(|f| f.borrow().is_none());
    if fresh {
        let (panel, hover) = create(mtm);
        FLOAT.with(|f| *f.borrow_mut() = Some(Float { panel, hover, tab: None, win, webview: None }));
    }
    let frame = initial_frame(app, ratio);
    FLOAT.with(|f| {
        let mut f = f.borrow_mut();
        let Some(f) = f.as_mut() else { return };
        let was_open = f.tab.is_some();
        f.tab = Some(tab);
        f.win = win;
        f.webview = Some(wv.clone());
        f.panel.setContentAspectRatio(NSSize::new(ratio, 1.0));
        if !was_open {
            f.panel.setFrame_display(frame, true);
        }
        let Some(content) = f.panel.contentView() else { return };
        wv.removeFromSuperview();
        wv.setFrame(content.bounds());
        wv.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        if let Some(layer) = wv.layer() {
            layer.setCornerRadius(0.0);
        }
        content.addSubview_positioned_relativeTo(&wv, objc2_app_kit::NSWindowOrderingMode::Below, Some(&f.hover));
        f.hover.layout_buttons();
        f.panel.setAlphaValue(1.0);
        f.panel.orderFrontRegardless();
        crate::dev::park(&f.panel);
    });
    if let Some((w, space)) = showing {
        let skip: std::collections::HashSet<Id> = app.windows.iter().flat_map(|w| w.shown_tabs()).collect();
        match app.session.last_used(space, &skip) {
            Some(next) => app.select_tab(w, next),
            None => app.layout(w),
        }
    }
}

pub fn close(app: &mut App, pause: bool) {
    remember(app);
    let taken = FLOAT.with(|f| {
        let mut f = f.borrow_mut();
        let f = f.as_mut()?;
        f.panel.orderOut(None);
        f.hover.show_controls(false);
        let wv = f.webview.take();
        f.tab.take().zip(wv)
    });
    let Some((_, wv)) = taken else { return };
    wv.removeFromSuperview();
    crate::content::eval_atlas(&wv, &EXIT_JS.replace("PAUSE", if pause { "true" } else { "false" }), |_| {});
}

pub fn release(app: &mut App, tab: Id) {
    if self::tab() == Some(tab) {
        close(app, false);
    }
}

fn back(app: &mut App) {
    let Some((tab, win)) = FLOAT.with(|f| f.borrow().as_ref().and_then(|f| f.tab.map(|t| (t, f.win)))) else { return };
    close(app, false);
    let win = if app.window(win).is_some() { win } else { app.target_window().unwrap_or(win) };
    app.select_tab(win, tab);
    if let Some(w) = app.window(win) {
        crate::dev::front(&w.window);
        if !crate::dev::background() {
            #[allow(deprecated)]
            objc2_app_kit::NSApplication::sharedApplication(app.mtm).activateIgnoringOtherApps(true);
        }
    }
}


pub fn dev_snapshot(out: String) {
    let Some(wv) = FLOAT.with(|f| f.borrow().as_ref().and_then(|f| f.webview.clone())) else { return };
    let mtm = wv.mtm();
    let size = wv.bounds().size;
    eprintln!("float: {}x{} frame={:?}", size.width, size.height, FLOAT.with(|f| f.borrow().as_ref().map(|f| f.panel.frame().size)));
    unsafe {
        let config = objc2_web_kit::WKSnapshotConfiguration::new(mtm);
        config.setAfterScreenUpdates(true);
        let block = block2::RcBlock::new(move |img: *mut NSImage, _err: *mut objc2_foundation::NSError| {
            let Some(img) = img.as_ref() else { return };
            let Some(tiff) = img.TIFFRepresentation() else { return };
            let Some(rep) = objc2_app_kit::NSBitmapImageRep::initWithData(objc2_app_kit::NSBitmapImageRep::alloc(), &tiff) else { return };
            let props: Retained<objc2_foundation::NSDictionary<_, AnyObject>> = objc2_foundation::NSDictionary::new();
            if let Some(png) = rep.representationUsingType_properties(objc2_app_kit::NSBitmapImageFileType::PNG, &props) {
                let _ = std::fs::write(&out, png.to_vec());
            }
        });
        wv.takeSnapshotWithConfiguration_completionHandler(Some(&config), &block);
    }
}
