use crate::util::{ns, url_string};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AllocAnyThread, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSData, NSDictionary, NSHTTPURLResponse, NSObject, NSObjectProtocol};
use objc2_web_kit::{WKURLSchemeHandler, WKURLSchemeTask, WKWebView};

pub fn asset(path: &str) -> Option<(&'static [u8], &'static str)> {
    let path = path.trim_start_matches('/');
    let path = path.split(['?', '#']).next().unwrap_or(path);
    Some(match path {
        "ui/index.html" | "ui/" | "ui" => (include_bytes!("ui/index.html"), "text/html"),
        "ui/app.css" => (include_bytes!("ui/app.css"), "text/css"),
        "ui/palette.css" => (include_bytes!("ui/palette.css"), "text/css"),
        "ui/motion.css" => (include_bytes!("ui/motion.css"), "text/css"),
        "ui/core.js" => (include_bytes!("ui/core.js"), "text/javascript"),
        "ui/sidebar.js" => (include_bytes!("ui/sidebar.js"), "text/javascript"),
        "ui/palette.js" => (include_bytes!("ui/palette.js"), "text/javascript"),
        "ui/views.js" => (include_bytes!("ui/views.js"), "text/javascript"),
        "ui/views.css" => (include_bytes!("ui/views.css"), "text/css"),
        "ui/extensions.js" => (include_bytes!("ui/extensions.js"), "text/javascript"),
        "ui/extensions.css" => (include_bytes!("ui/extensions.css"), "text/css"),
        "ui/extras.js" => (include_bytes!("ui/extras.js"), "text/javascript"),
        "ui/extras.css" => (include_bytes!("ui/extras.css"), "text/css"),
        "ui/passwords.js" => (include_bytes!("ui/passwords.js"), "text/javascript"),
        "ui/downloads.js" => (include_bytes!("ui/downloads.js"), "text/javascript"),
        "ui/passwords.css" => (include_bytes!("ui/passwords.css"), "text/css"),
        "ui/library.js" => (include_bytes!("ui/library.js"), "text/javascript"),
        "ui/library.css" => (include_bytes!("ui/library.css"), "text/css"),
        "ui/grain-light.png" => (include_bytes!("ui/grain-light.png"), "image/png"),
        "ui/grain-dark.png" => (include_bytes!("ui/grain-dark.png"), "image/png"),
        p => return crate::pages::asset(p),
    })
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasSchemeHandler"]
    pub struct SchemeHandler;

    unsafe impl NSObjectProtocol for SchemeHandler {}

    unsafe impl WKURLSchemeHandler for SchemeHandler {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start(&self, webview: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            unsafe {
                let request = task.request();
                let url = request.URL();
                let full = url_string(url.clone());
                let rest = full.strip_prefix("atlas://").unwrap_or("");
                if rest.starts_with("thumb?") && webview.downcast_ref::<crate::chrome::ChromeView>().is_some() {
                    crate::library::thumb(task, rest);
                    return;
                }
                let (status, body, mime): (isize, std::borrow::Cow<'static, [u8]>, &str) = match asset(rest) {
                    Some((bytes, mime)) => (200, bytes.into(), mime),
                    None => match crate::content::dynamic(rest).or_else(|| crate::pages::dynamic(rest)) {
                        Some((bytes, mime)) => (200, bytes.into(), mime),
                        None => (404, b"Not found".as_slice().into(), "text/plain"),
                    },
                };
                let Some(url) = url else { return };
                let headers = NSDictionary::from_retained_objects(
                    &[&*ns("Content-Type"), &*ns("Cache-Control")],
                    &[ns(&format!("{mime}; charset=utf-8")), ns("no-cache")],
                );
                let response = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
                    NSHTTPURLResponse::alloc(),
                    &url,
                    status,
                    Some(&ns("HTTP/1.1")),
                    Some(&headers),
                );
                let Some(response) = response else { return };
                task.didReceiveResponse(&response);
                task.didReceiveData(&NSData::with_bytes(&body));
                task.didFinish();
            }
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop(&self, _webview: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            crate::library::stop(task);
        }
    }
);

impl SchemeHandler {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        unsafe { msg_send![Self::alloc(mtm), init] }
    }
}
