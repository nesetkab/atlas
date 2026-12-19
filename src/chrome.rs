use crate::app::{dispatch, Event};
use crate::state::Id;
use crate::util::{ns, nsurl};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSEvent, NSView};
use objc2_foundation::{NSNumber, NSObject, NSObjectProtocol, NSPoint, NSRect, NSString, NSURLRequest};
use objc2_web_kit::*;
use std::cell::{Cell, RefCell};

pub struct ChromeIvars {
    pub window: Cell<Id>,
    pub drag_rects: RefCell<Vec<[f64; 4]>>,
    pub drag_holes: RefCell<Vec<[f64; 4]>>,
    pub drag_off: Cell<bool>,
}

define_class!(
    #[unsafe(super(WKWebView, NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasChromeView"]
    #[ivars = ChromeIvars]
    pub struct ChromeView;

    impl ChromeView {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if self.in_drag_region(event) {
                if let Some(window) = self.window() {
                    if event.clickCount() == 2 {
                        window.performZoom(None);
                    } else {
                        window.performWindowDragWithEvent(event);
                    }
                    return;
                }
            }
            unsafe { msg_send![super(self), mouseDown: event] }
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(acceptsPreviewPanelControl:))]
        fn accepts_preview(&self, _panel: &AnyObject) -> bool {
            crate::library::ql_wanted()
        }

        #[unsafe(method(beginPreviewPanelControl:))]
        fn begin_preview(&self, panel: &AnyObject) {
            crate::library::ql_begin(panel, self.mtm());
        }

        #[unsafe(method(endPreviewPanelControl:))]
        fn end_preview(&self, panel: &AnyObject) {
            crate::library::ql_end(panel);
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn can_move_window(&self) -> bool {
            false
        }
    }
);

impl ChromeView {
    fn in_drag_region(&self, event: &NSEvent) -> bool {
        let p = self.convertPoint_fromView(event.locationInWindow(), None);
        let h = self.bounds().size.height;
        let y = if self.isFlipped() { p.y } else { h - p.y };
        if self.ivars().drag_off.get() {
            return false;
        }
        let hit = |r: &[f64; 4]| p.x >= r[0] && p.x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3];
        self.ivars().drag_rects.borrow().iter().any(hit) && !self.ivars().drag_holes.borrow().iter().any(hit)
    }

    pub fn set_drag_suspended(&self, off: bool) {
        self.ivars().drag_off.set(off);
    }

    pub fn set_drag_rects(&self, rects: Vec<[f64; 4]>, holes: Vec<[f64; 4]>) {
        *self.ivars().drag_rects.borrow_mut() = rects;
        *self.ivars().drag_holes.borrow_mut() = holes;
    }

    pub fn window_id(&self) -> Id {
        self.ivars().window.get()
    }

    pub fn eval_js(&self, js: &str) {
        unsafe { self.evaluateJavaScript_completionHandler(&ns(js), None) };
    }

    pub fn send(&self, json: &str) {
        let js = format!("window.atlas&&atlas.recv({json})");
        unsafe { self.evaluateJavaScript_completionHandler(&ns(&js), None) };
    }

    pub fn new(window: Id, mtm: MainThreadMarker, hash: &str) -> Retained<Self> {
        let config = unsafe { WKWebViewConfiguration::new(mtm) };
        unsafe {
            let ucc = WKUserContentController::new(mtm);
            ucc.addScriptMessageHandler_name(ProtocolObject::from_ref(&*handler()), &ns("atlas"));
            config.setUserContentController(&ucc);
            config.setURLSchemeHandler_forURLScheme(Some(ProtocolObject::from_ref(&*crate::tab::scheme_handler())), &ns("atlas"));
            config.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
            #[allow(deprecated)]
            config.setProcessPool(&crate::memory::process_pool(mtm));
            let _: () = msg_send![&*config.preferences(), setValue: &*NSNumber::new_bool(true), forKey: &*ns("developerExtrasEnabled")];
        }
        let this = Self::alloc(mtm).set_ivars(ChromeIvars { window: Cell::new(window), drag_rects: RefCell::new(Vec::new()), drag_holes: RefCell::new(Vec::new()), drag_off: Cell::new(false) });
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), objc2_foundation::NSSize::new(1200.0, 800.0));
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame, configuration: &*config] };
        unsafe {
            let _: () = msg_send![&*this, setValue: &*NSNumber::new_bool(false), forKey: &*ns("drawsBackground")];
            this.setInspectable(true);
            this.setAllowsBackForwardNavigationGestures(false);
            this.setAllowsMagnification(false);
            this.setNavigationDelegate(Some(ProtocolObject::from_ref(&*handler())));
            let url = format!("atlas://ui/index.html{hash}");
            if let Some(u) = nsurl(&url) {
                this.loadRequest(&NSURLRequest::requestWithURL(&u));
            }
        }
        this
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasChromeHandler"]
    pub struct ChromeHandler;

    unsafe impl NSObjectProtocol for ChromeHandler {}

    unsafe impl WKNavigationDelegate for ChromeHandler {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_action(&self, webview: &WKWebView, action: &WKNavigationAction, handler: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>) {
            let url = unsafe { crate::util::url_string(action.request().URL()) };
            if url.starts_with("atlas://ui/") {
                handler.call((WKNavigationActionPolicy::Allow,));
                return;
            }
            handler.call((WKNavigationActionPolicy::Cancel,));
            let Some(win) = webview.downcast_ref::<ChromeView>().map(|c| c.window_id()) else { return };
            if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("file://") {
                dispatch(Event::Async(Box::new(move |app| {
                    app.open_in_new_tab(win, &url, true);
                })));
            }
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn crashed(&self, webview: &WKWebView) {
            unsafe { webview.reload() };
        }
    }

    unsafe impl WKScriptMessageHandler for ChromeHandler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive(&self, _ucc: &WKUserContentController, message: &WKScriptMessage) {
            unsafe {
                let Some(webview) = message.webView() else { return };
                let Some(chrome) = webview.downcast_ref::<ChromeView>() else { return };
                let body = message.body();
                let Some(text) = body.downcast_ref::<NSString>() else { return };
                match serde_json::from_str::<serde_json::Value>(&text.to_string()) {
                    Ok(msg) => dispatch(Event::Ui { window: chrome.window_id(), msg }),
                    Err(e) => eprintln!("bad ui message: {e}"),
                }
            }
        }
    }
);

thread_local! {
    static HANDLER: std::cell::OnceCell<Retained<ChromeHandler>> = const { std::cell::OnceCell::new() };
}

fn handler() -> Retained<ChromeHandler> {
    HANDLER.with(|h| {
        h.get_or_init(|| {
            let mtm = MainThreadMarker::new().unwrap();
            unsafe { msg_send![ChromeHandler::alloc(mtm), init] }
        })
        .clone()
    })
}
