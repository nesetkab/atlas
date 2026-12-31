use crate::app::{dispatch, Event, TabEvent};
use crate::scheme::SchemeHandler;
use crate::state::Id;
use crate::util::{ns, nsurl, url_string};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::NSEventModifierFlags;
use objc2_foundation::{NSDictionary, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURLRequest, NSUUID};
use objc2_web_kit::*;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;

pub const PRIVATE_STORE: &str = "private";

const OBSERVED: &[&str] = &["title", "URL", "estimatedProgress", "loading", "canGoBack", "canGoForward", "cameraCaptureState", "microphoneCaptureState"];

const TAB_SCRIPT: &str = include_str!("ui/tab.js");
const JSON_SCRIPT: &str = include_str!("ui/json.js");
const YT_SCRIPT: &str = include_str!("ui/ytads.js");
const PW_SCRIPT: &str = include_str!("ui/pw.js");

pub struct TabDelegateIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasTabDelegate"]
    #[ivars = TabDelegateIvars]
    pub struct TabDelegate;

    unsafe impl NSObjectProtocol for TabDelegate {}

    impl TabDelegate {
        #[unsafe(method(_webViewDidRequestPointerLock:completionHandler:))]
        fn pointer_lock(&self, webview: &WKWebView, handler: &block2::DynBlock<dyn Fn(objc2::runtime::Bool)>) {
            crate::dialogs::pointer_lock(webview, handler);
        }

        #[unsafe(method(_webViewDidLosePointerLock:))]
        fn pointer_unlocked(&self, _webview: &WKWebView) {
            crate::dialogs::pointer_unlocked();
        }

        #[unsafe(method_id(_webCryptoMasterKeyForWebView:))]
        fn web_crypto_key(&self, _webview: &WKWebView) -> Option<Retained<objc2_foundation::NSData>> {
            Some(objc2_foundation::NSData::with_bytes(&web_crypto_master_key()))
        }

        #[unsafe(method(_webCryptoMasterKeyForWebView:completionHandler:))]
        fn web_crypto_key_async(&self, _webview: &WKWebView, handler: &block2::DynBlock<dyn Fn(*mut objc2_foundation::NSData)>) {
            let data = objc2_foundation::NSData::with_bytes(&web_crypto_master_key());
            handler.call((Retained::as_ptr(&data) as *mut objc2_foundation::NSData,));
        }

        #[unsafe(method(_webView:requestGeolocationPermissionForOrigin:initiatedByFrame:decisionHandler:))]
        fn geolocation_origin(&self, webview: &WKWebView, _origin: &WKSecurityOrigin, _frame: &WKFrameInfo, handler: &block2::DynBlock<dyn Fn(WKPermissionDecision)>) {
            let decision = if tab_for(webview).is_some() { WKPermissionDecision::Prompt } else { WKPermissionDecision::Deny };
            handler.call((decision,));
        }

        #[unsafe(method(_webView:requestGeolocationPermissionForFrame:decisionHandler:))]
        fn geolocation_frame(&self, webview: &WKWebView, frame: &WKFrameInfo, handler: &block2::DynBlock<dyn Fn(objc2::runtime::Bool)>) {
            crate::dialogs::geolocation(webview, unsafe { frame.securityOrigin().host() }.to_string(), handler.copy());
        }

        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe(&self, key: Option<&NSString>, object: Option<&AnyObject>, _change: Option<&NSDictionary>, _ctx: *mut c_void) {
            let (Some(key), Some(object)) = (key, object) else { return };
            let Some(webview) = object.downcast_ref::<WKWebView>() else {
                if key.to_string() == "effectiveAppearance" {
                    dispatch(Event::Async(Box::new(|app| {
                        for w in &app.windows {
                            w.sync_appearance();
                        }
                        crate::pdfedit::restyle(app);
                    })));
                }
                return;
            };
            let Some(tab) = tab_for(webview) else { return };
            let ev = unsafe {
                match key.to_string().as_str() {
                    "title" => TabEvent::Title(webview.title().map(|t| t.to_string()).unwrap_or_default()),
                    "URL" => TabEvent::Url(url_string(webview.URL())),
                    "estimatedProgress" => TabEvent::Progress(webview.estimatedProgress()),
                    "loading" => TabEvent::Loading(webview.isLoading()),
                    "cameraCaptureState" | "microphoneCaptureState" => TabEvent::Capture { camera: webview.cameraCaptureState().0 as u8, mic: webview.microphoneCaptureState().0 as u8 },
                    _ => TabEvent::History { back: webview.canGoBack(), forward: webview.canGoForward() },
                }
            };
            dispatch(Event::Tab { tab, ev });
        }
    }

    unsafe impl WKNavigationDelegate for TabDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_action(&self, webview: &WKWebView, action: &WKNavigationAction, handler: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>) {
            let tab = tab_for(webview);
            unsafe {
                let url = url_string(action.request().URL());
                let flags = action.modifierFlags();
                let main_frame = action.targetFrame().is_some_and(|f| f.isMainFrame());
                let is_link = action.navigationType() == WKNavigationType::LinkActivated;
                if action.shouldPerformDownload() {
                    handler.call((WKNavigationActionPolicy::Download,));
                    return;
                }
                if let (Some(tab), Some(token)) = (tab, url.strip_prefix("atlas://proceed/")) {
                    handler.call((WKNavigationActionPolicy::Cancel,));
                    let token = token.to_string();
                    dispatch(Event::Async(Box::new(move |app| crate::trust::proceed(app, tab, &token))));
                    return;
                }
                if let Some(tab) = tab {
                    let cmd = flags.contains(NSEventModifierFlags::Command);
                    let middle = action.buttonNumber() == 4;
                    if is_link && (cmd || middle) {
                        handler.call((WKNavigationActionPolicy::Cancel,));
                        let foreground = flags.contains(NSEventModifierFlags::Shift);
                        dispatch(Event::Tab { tab, ev: TabEvent::OpenUrl { url, foreground } });
                        return;
                    }
                    if main_frame {
                        if let Some(doc) = crate::docedit::intercept_navigation(&url) {
                            handler.call((WKNavigationActionPolicy::Cancel,));
                            dispatch(Event::Async(Box::new(move |app| app.navigate(tab, &doc))));
                            return;
                        }
                    }
                    if main_frame && is_external_scheme(&url) {
                        handler.call((WKNavigationActionPolicy::Cancel,));
                        let site = url_string(webview.URL());
                        let gesture: bool = action.respondsToSelector(objc2::sel!(_isUserInitiated)) && {
                            let b: objc2::runtime::Bool = msg_send![action, _isUserInitiated];
                            b.as_bool()
                        };
                        let clicked = is_link || gesture;
                        dispatch(Event::Async(Box::new(move |app| crate::applinks::open(app, tab, &site, &url, clicked))));
                        return;
                    }
                    if main_frame && is_link && crate::views::link_wants_peek(tab, &url, flags.contains(NSEventModifierFlags::Shift)) {
                        handler.call((WKNavigationActionPolicy::Cancel,));
                        dispatch(Event::Async(Box::new(move |app| crate::views::peek_from_tab(app, tab, &url))));
                        return;
                    }
                }
                handler.call((WKNavigationActionPolicy::Allow,));
            }
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(&self, webview: &WKWebView, response: &WKNavigationResponse, handler: &block2::DynBlock<dyn Fn(WKNavigationResponsePolicy)>) {
            unsafe {
                let resp = response.response();
                if response.isForMainFrame() {
                    crate::pdfedit::note_response(webview, resp.MIMEType().map(|m| m.to_string()));
                }
                let http = resp.downcast_ref::<objc2_foundation::NSHTTPURLResponse>();
                let failed = http.is_some_and(|r| r.statusCode() >= 400);
                let attachment = http
                    .and_then(|r| r.valueForHTTPHeaderField(&ns("Content-Disposition")))
                    .is_some_and(|v| v.to_string().trim_start().to_ascii_lowercase().starts_with("attachment"));
                let policy = if !failed && (attachment || (response.isForMainFrame() && !response.canShowMIMEType())) {
                    WKNavigationResponsePolicy::Download
                } else {
                    WKNavigationResponsePolicy::Allow
                };
                handler.call((policy,));
            }
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_download(&self, webview: &WKWebView, _action: &WKNavigationAction, download: &WKDownload) {
            crate::downloads::begin(download);
            dispatch(Event::DownloadsChanged);
            close_if_blank(webview);
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_download(&self, webview: &WKWebView, _response: &WKNavigationResponse, download: &WKDownload) {
            crate::downloads::begin(download);
            dispatch(Event::DownloadsChanged);
            close_if_blank(webview);
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, webview: &WKWebView, _nav: Option<&WKNavigation>) {
            if let Some(tab) = tab_for(webview) {
                dispatch(Event::Tab { tab, ev: TabEvent::Finished });
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(&self, webview: &WKWebView, _nav: Option<&WKNavigation>, error: &objc2_foundation::NSError) {
            if let Some(tab) = tab_for(webview) {
                let code = error.code();
                if code != -999 && code != 102 && code != 204 {
                    let message = error.localizedDescription().to_string();
                    let url = error
                        .userInfo()
                        .objectForKey(&ns("NSErrorFailingURLStringKey"))
                        .and_then(|o| o.downcast::<NSString>().ok())
                        .map(|s| s.to_string())
                        .or_else(|| {
                            let url = error.userInfo().objectForKey(&ns("NSErrorFailingURLKey"))?.downcast::<objc2_foundation::NSURL>().ok()?;
                            Some(crate::util::url_string(Some(url)))
                        })
                        .unwrap_or_default();
                    crate::trust::note_failure(&url, code, error);
                    dispatch(Event::Tab { tab, ev: TabEvent::Failed { message, url, code } });
                }
            }
        }

        #[unsafe(method(webView:didReceiveAuthenticationChallenge:completionHandler:))]
        fn auth_challenge(&self, webview: &WKWebView, challenge: &objc2_foundation::NSURLAuthenticationChallenge, handler: &block2::DynBlock<dyn Fn(objc2_foundation::NSURLSessionAuthChallengeDisposition, *mut objc2_foundation::NSURLCredential)>) {
            crate::trust::challenge(webview, challenge, handler);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn crashed(&self, webview: &WKWebView) {
            if let Some(tab) = tab_for(webview) {
                dispatch(Event::Tab { tab, ev: TabEvent::Crashed });
            }
        }
    }

    unsafe impl WKUIDelegate for TabDelegate {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_webview(&self, webview: &WKWebView, config: &WKWebViewConfiguration, action: &WKNavigationAction, features: &WKWindowFeatures) -> Option<Retained<WKWebView>> {
            create_webview_for(webview, config, action, features)
        }

        #[unsafe(method(webViewDidClose:))]
        fn did_close(&self, webview: &WKWebView) {
            if let Some(tab) = tab_for(webview) {
                dispatch(Event::Tab { tab, ev: TabEvent::CloseRequested });
            }
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn open_panel(&self, webview: &WKWebView, params: &WKOpenPanelParameters, _frame: &WKFrameInfo, handler: &block2::DynBlock<dyn Fn(*mut objc2_foundation::NSArray<objc2_foundation::NSURL>)>) {
            crate::dialogs::open_panel(webview, params, handler);
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(&self, webview: &WKWebView, message: &NSString, frame: &WKFrameInfo, handler: &block2::DynBlock<dyn Fn()>) {
            crate::dialogs::alert(webview, message, frame, handler);
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(&self, webview: &WKWebView, message: &NSString, frame: &WKFrameInfo, handler: &block2::DynBlock<dyn Fn(objc2::runtime::Bool)>) {
            crate::dialogs::confirm(webview, message, frame, handler);
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn prompt(&self, webview: &WKWebView, prompt: &NSString, default: Option<&NSString>, frame: &WKFrameInfo, handler: &block2::DynBlock<dyn Fn(*mut NSString)>) {
            crate::dialogs::prompt(webview, prompt, default, frame, handler);
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn media_permission(&self, webview: &WKWebView, origin: &WKSecurityOrigin, _frame: &WKFrameInfo, kind: WKMediaCaptureType, handler: &block2::DynBlock<dyn Fn(WKPermissionDecision)>) {
            crate::mediaperm::request(webview, origin, kind, handler);
        }
    }

    unsafe impl WKScriptMessageHandler for TabDelegate {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive(&self, _ucc: &WKUserContentController, message: &WKScriptMessage) {
            unsafe {
                let Some(webview) = message.webView() else { return };
                let Some(tab) = tab_for(&webview) else { return };
                let body = message.body();
                let Some(text) = body.downcast_ref::<NSString>() else { return };
                if message.name().to_string() == "atlasNotify" {
                    crate::notify::on_message(&webview, tab, &text.to_string());
                    return;
                }
                let Ok(msg) = serde_json::from_str::<TabScriptMsg>(&text.to_string()) else { return };
                let name = message.name().to_string();
                if name == "atlasInternal" {
                    let origin = message.frameInfo().securityOrigin();
                    if origin.protocol().to_string() != "atlas" {
                        return;
                    }
                }
                let ev = match msg {
                    TabScriptMsg::Favicon { url } => TabEvent::Favicon(url),
                    TabScriptMsg::Audio { playing } => TabEvent::Audio(playing),
                    TabScriptMsg::Dirty { on } => TabEvent::Dirty(on),
                    TabScriptMsg::Hover { url } => TabEvent::Hover(url),
                    TabScriptMsg::Extra { payload } => {
                        if name != "atlasTab" {
                            return;
                        }
                        dispatch(Event::Async(Box::new(move |app| crate::features::on_tab_message(app, tab, &payload))));
                        return;
                    }
                    TabScriptMsg::Pw { mut payload } => {
                        if name != "atlasTab" {
                            return;
                        }
                        let frame = message.frameInfo();
                        if !matches!(frame.securityOrigin().protocol().to_string().as_str(), "http" | "https") {
                            return;
                        }
                        payload["frameHost"] = frame.securityOrigin().host().to_string().into();
                        dispatch(Event::Async(Box::new(move |app| crate::passwords::on_tab(app, tab, &frame, payload))));
                        return;
                    }
                    TabScriptMsg::Internal { payload } => {
                        if name != "atlasInternal" {
                            return;
                        }
                        TabEvent::Internal(payload)
                    }
                };
                dispatch(Event::Tab { tab, ev });
            }
        }
    }

    unsafe impl WKDownloadDelegate for TabDelegate {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn download_destination(&self, download: &WKDownload, _response: &objc2_foundation::NSURLResponse, filename: &NSString, handler: &block2::DynBlock<dyn Fn(*mut objc2_foundation::NSURL)>) {
            crate::downloads::decide_destination(download, filename, handler);
        }

        #[unsafe(method(downloadDidFinish:))]
        fn download_finished(&self, download: &WKDownload) {
            crate::downloads::finished(download);
        }

        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn download_failed(&self, download: &WKDownload, error: &objc2_foundation::NSError, _resume: Option<&objc2_foundation::NSData>) {
            crate::downloads::failed(download, error);
        }
    }
);

pub fn web_crypto_master_key() -> Vec<u8> {
    let path = crate::util::data_dir().join("webcrypto.key");
    if let Ok(bytes) = std::fs::read(&path) {
        if bytes.len() == 16 {
            return bytes;
        }
    }
    let mut key = vec![0u8; 16];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = f.read_exact(&mut key);
    }
    let _ = std::fs::write(&path, &key);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    key
}

fn create_webview_for(webview: &WKWebView, config: &WKWebViewConfiguration, action: &WKNavigationAction, features: &WKWindowFeatures) -> Option<Retained<WKWebView>> {
    let opener = tab_for(webview)?;
    let url = unsafe { url_string(action.request().URL()) };
    let size = unsafe { (features.width().map(|n| n.doubleValue()), features.height().map(|n| n.doubleValue())) };
    let popup = size.0.is_some() || size.1.is_some() || wants_popup(features);
    let pending = crate::ctxmenu::take_pending();
    if is_external_scheme(&url) {
        let site = unsafe { url_string(webview.URL()) };
        dispatch(Event::Async(Box::new(move |app| crate::applinks::open(app, opener, &site, &url, true))));
        return None;
    }
    if let Some(mode) = pending {
        let private = unsafe { !config.websiteDataStore().isPersistent() };
        if mode == crate::ctxmenu::OpenIn::Little && !private {
            dispatch(Event::Async(Box::new(move |app| {
                crate::views::open_little(app, &url);
            })));
            return None;
        }
        if mode == crate::ctxmenu::OpenIn::Private {
            dispatch(Event::Async(Box::new(move |app| {
                let win = crate::views::normal_window(app);
                app.open_private_tab(win, &url);
            })));
            return None;
        }
        return crate::app::create_menu_tab(opener, config, url, mode);
    }
    if !popup {
        let shift = unsafe { action.modifierFlags() }.contains(NSEventModifierFlags::Shift);
        if crate::views::link_wants_peek(opener, &url, shift) {
            dispatch(Event::Async(Box::new(move |app| crate::views::peek_from_tab(app, opener, &url))));
            return None;
        }
    }
    let position = unsafe { (features.x().map(|n| n.doubleValue()), features.y().map(|n| n.doubleValue())) };
    if let (true, Some(x), Some(y)) = (popup, position.0, position.1) {
        crate::views::request_popup_position(x, y);
    }
    crate::app::create_popup_tab(opener, config, url, popup.then_some(size))
}

fn wants_popup(features: &WKWindowFeatures) -> bool {
    if !features.respondsToSelector(objc2::sel!(_wantsPopup)) {
        return false;
    }
    let wants: objc2::runtime::Bool = unsafe { msg_send![features, _wantsPopup] };
    wants.as_bool()
}

#[derive(serde::Deserialize)]
#[serde(tag = "t", rename_all = "camelCase")]
enum TabScriptMsg {
    Favicon { url: String },
    Audio { playing: bool },
    Dirty { on: bool },
    Hover { url: String },
    Extra { payload: serde_json::Value },
    Internal { payload: serde_json::Value },
    Pw { payload: serde_json::Value },
}

struct Shared {
    delegate: Retained<TabDelegate>,
    content: Retained<WKUserContentController>,
    scheme: Retained<SchemeHandler>,
    stores: RefCell<HashMap<String, Retained<WKWebsiteDataStore>>>,
}

thread_local! {
    static SHARED: OnceCell<Shared> = const { OnceCell::new() };
    static WEBVIEWS: RefCell<HashMap<usize, Id>> = RefCell::new(HashMap::new());
    static CONTENT_SIZE: std::cell::Cell<(f64, f64)> = const { std::cell::Cell::new((1100.0, 760.0)) };
}

fn key(webview: &WKWebView) -> usize {
    webview as *const WKWebView as usize
}

fn close_if_blank(webview: &WKWebView) {
    let Some(tab) = tab_for(webview) else { return };
    if unsafe { webview.backForwardList().currentItem() }.is_some() {
        return;
    }
    dispatch(Event::Async(Box::new(move |app| {
        let opener = match app.session.locate(tab) {
            Some(crate::state::Location::Unpinned { space, index }) if index > 0 => app.session.space(space).and_then(|s| s.unpinned.get(index - 1).copied()),
            _ => None,
        };
        let shown: Vec<Id> = app.windows.iter().filter(|w| w.active == Some(tab)).map(|w| w.id).collect();
        app.close_tab(tab);
        app.session.closed.retain(|(d, _)| d.id != tab);
        app.session.archived.retain(|t| t.id != tab);
        if let Some(p) = opener {
            for w in shown {
                app.select_tab(w, p);
            }
        }
    })));
}

pub fn tab_for(webview: &WKWebView) -> Option<Id> {
    WEBVIEWS.with(|w| w.borrow().get(&key(webview)).copied())
}

fn with_shared<R>(f: impl FnOnce(&Shared) -> R) -> R {
    SHARED.with(|s| {
        let shared = s.get_or_init(|| {
            let mtm = MainThreadMarker::new().unwrap();
            let delegate: Retained<TabDelegate> = unsafe { msg_send![super(TabDelegate::alloc(mtm).set_ivars(TabDelegateIvars)), init] };
            let content = unsafe { WKUserContentController::new(mtm) };
            unsafe {
                let world = WKContentWorld::worldWithName(&ns("atlas"), mtm);
                let script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                    WKUserScript::alloc(mtm),
                    &ns(TAB_SCRIPT),
                    WKUserScriptInjectionTime::AtDocumentEnd,
                    true,
                    &world,
                );
                content.addUserScript(&script);
                let json_script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                    WKUserScript::alloc(mtm),
                    &ns(JSON_SCRIPT),
                    WKUserScriptInjectionTime::AtDocumentEnd,
                    true,
                    &world,
                );
                content.addUserScript(&json_script);
                let yt_script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                    WKUserScript::alloc(mtm),
                    &ns(YT_SCRIPT),
                    WKUserScriptInjectionTime::AtDocumentStart,
                    true,
                    &world,
                );
                content.addUserScript(&yt_script);
                let pw_script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                    WKUserScript::alloc(mtm),
                    &ns(PW_SCRIPT),
                    WKUserScriptInjectionTime::AtDocumentEnd,
                    false,
                    &world,
                );
                content.addUserScript(&pw_script);
                content.addScriptMessageHandler_contentWorld_name(ProtocolObject::from_ref(&*delegate), &world, &ns("atlasTab"));
                content.addScriptMessageHandler_contentWorld_name(
                    ProtocolObject::from_ref(&*delegate),
                    &WKContentWorld::pageWorld(mtm),
                    &ns("atlasInternal"),
                );
                content.addScriptMessageHandler_contentWorld_name(ProtocolObject::from_ref(&*delegate), &WKContentWorld::pageWorld(mtm), &ns("atlasNotify"));
                crate::notify::install(&content, mtm);
                crate::darken::install(&content, mtm);
                let _: () = msg_send![&*objc2_app_kit::NSApplication::sharedApplication(mtm), addObserver: &*delegate, forKeyPath: &*ns("effectiveAppearance"), options: 0usize, context: std::ptr::null_mut::<c_void>()];
            }
            Shared { delegate, content, scheme: SchemeHandler::new(mtm), stores: RefCell::new(HashMap::new()) }
        });
        f(shared)
    })
}

pub fn replace_user_script(slot: &'static std::thread::LocalKey<RefCell<Option<Retained<WKUserScript>>>>, script: Retained<WKUserScript>) {
    let content = user_content();
    let can_remove = content.respondsToSelector(objc2::sel!(_removeUserScript:));
    if let Some(old) = slot.with(|s| s.borrow_mut().take()) {
        if can_remove {
            let _: () = unsafe { msg_send![&*content, _removeUserScript: &*old] };
        }
    }
    unsafe { content.addUserScript(&script) };
    slot.with(|s| *s.borrow_mut() = Some(script));
}

pub fn user_content() -> Retained<WKUserContentController> {
    with_shared(|s| s.content.clone())
}

pub fn scheme_handler() -> Retained<SchemeHandler> {
    with_shared(|s| s.scheme.clone())
}

pub fn data_store(store: Option<&str>, mtm: MainThreadMarker) -> Retained<WKWebsiteDataStore> {
    with_shared(|s| {
        let key = store.unwrap_or("default").to_string();
        if let Some(existing) = s.stores.borrow().get(&key) {
            return existing.clone();
        }
        let ds = unsafe {
            match store {
                None => WKWebsiteDataStore::defaultDataStore(mtm),
                Some(PRIVATE_STORE) => WKWebsiteDataStore::nonPersistentDataStore(mtm),
                Some(uuid) => match NSUUID::from_string(&ns(uuid)) {
                    Some(id) => WKWebsiteDataStore::dataStoreForIdentifier(&id, mtm),
                    None => WKWebsiteDataStore::defaultDataStore(mtm),
                },
            }
        };
        s.stores.borrow_mut().insert(key, ds.clone());
        ds
    })
}

pub fn wipe_store(key: &str, mtm: MainThreadMarker) {
    let Some(ds) = with_shared(|s| s.stores.borrow_mut().remove(key)) else { return };
    unsafe {
        let types = WKWebsiteDataStore::allWebsiteDataTypes(mtm);
        let block = block2::RcBlock::new(|| {});
        ds.removeDataOfTypes_modifiedSince_completionHandler(&types, &objc2_foundation::NSDate::distantPast(), &block);
    }
}

thread_local! {
    static BLOCK_AUTOPLAY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn set_block_autoplay(on: bool) {
    BLOCK_AUTOPLAY.set(on);
}

pub fn new_configuration(store: &WKWebsiteDataStore, mtm: MainThreadMarker) -> Retained<WKWebViewConfiguration> {
    unsafe {
        let config = WKWebViewConfiguration::new(mtm);
        if BLOCK_AUTOPLAY.get() {
            config.setMediaTypesRequiringUserActionForPlayback(WKAudiovisualMediaTypes::Audio);
        }
        config.setUserContentController(&user_content());
        config.setWebsiteDataStore(store);
        #[allow(deprecated)]
        config.setProcessPool(&crate::memory::process_pool(mtm));
        config.setApplicationNameForUserAgent(Some(&ns("Version/26.0 Safari/605.1.15")));
        config.setURLSchemeHandler_forURLScheme(Some(ProtocolObject::from_ref(&*scheme_handler())), &ns("atlas"));
        if store.isPersistent() {
            crate::extensions::configure(&config);
        }
        let prefs = config.preferences();
        prefs.setElementFullscreenEnabled(!crate::dev::background());
        prefs.setTabFocusesLinks(false);
        prefs.setFraudulentWebsiteWarningEnabled(true);
        if prefs.respondsToSelector(objc2::sel!(_setAllowsPictureInPictureMediaPlayback:)) {
            let _: () = msg_send![&*prefs, _setAllowsPictureInPictureMediaPlayback: true];
        }
        config.setUpgradeKnownHostsToHTTPS(true);
        let _: () = msg_send![&*prefs, setValue: &*objc2_foundation::NSNumber::new_bool(true), forKey: &*ns("developerExtrasEnabled")];
        config
    }
}

pub fn note_content_size(size: NSSize) {
    if size.width >= 320.0 && size.height >= 240.0 {
        CONTENT_SIZE.with(|c| c.set((size.width, size.height)));
    }
}

pub fn make_webview(tab: Id, config: &WKWebViewConfiguration, mtm: MainThreadMarker) -> Retained<WKWebView> {
    let (w, h) = CONTENT_SIZE.with(|c| c.get());
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h));
    let webview: Retained<crate::ctxmenu::TabWebView> = unsafe { msg_send![crate::ctxmenu::TabWebView::alloc(mtm), initWithFrame: frame, configuration: config] };
    let webview = Retained::into_super(webview);
    unsafe {
        webview.setAllowsBackForwardNavigationGestures(true);
        webview.setAllowsMagnification(true);
        if crate::dev::background() {
            crate::content::apply_mute(&webview, true);
        }
        webview.setInspectable(true);
        webview.setWantsLayer(true);
        if let Some(layer) = webview.layer() {
            layer.setCornerRadius(8.0);
            layer.setMasksToBounds(true);
        }
    }
    attach(&webview, tab);
    webview
}

pub fn attach(webview: &WKWebView, tab: Id) {
    WEBVIEWS.with(|w| w.borrow_mut().insert(key(webview), tab));
    with_shared(|s| unsafe {
        webview.setNavigationDelegate(Some(ProtocolObject::from_ref(&*s.delegate)));
        webview.setUIDelegate(Some(ProtocolObject::from_ref(&*s.delegate)));
        for k in OBSERVED {
            let _: () = msg_send![webview, addObserver: &*s.delegate, forKeyPath: &*ns(k), options: 0usize, context: std::ptr::null_mut::<c_void>()];
        }
    });
}

pub fn destroy(webview: &WKWebView) {
    let known = WEBVIEWS.with(|w| w.borrow_mut().remove(&key(webview)).is_some());
    unsafe {
        if known {
            with_shared(|s| {
                for k in OBSERVED {
                    let _: () = msg_send![webview, removeObserver: &*s.delegate, forKeyPath: &*ns(k)];
                }
            });
        }
        webview.stopLoading();
        webview.setNavigationDelegate(None);
        webview.setUIDelegate(None);
        webview.removeFromSuperview();
    }
}

const BLOCKED_PORTS: [i64; 80] = [
    1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101, 102, 103, 104, 109, 110, 111, 113, 115, 117, 119, 123, 135, 137, 139,
    143, 161, 179, 389, 427, 465, 512, 513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601, 636, 989, 990, 993, 995, 1719, 1720, 1723, 2049,
    3659, 4045, 5060, 5061, 6000, 6566, 6665, 6666, 6667, 6668, 6669, 6697, 10080,
];

fn blocked_port(u: &objc2_foundation::NSURL) -> bool {
    let web = u.scheme().is_some_and(|s| matches!(s.to_string().as_str(), "http" | "https"));
    let port = u.port().map(|p| p.integerValue() as i64);
    web && port.is_some_and(|p| p != 0 && BLOCKED_PORTS.contains(&p))
}

pub fn load(webview: &WKWebView, url: &str) {
    let Some(u) = nsurl(url) else { return };
    if blocked_port(&u) {
        if let Some(tab) = tab_for(webview) {
            let message = "Atlas doesn't open pages on this port because it's reserved for other kinds of services.".to_string();
            dispatch(Event::Tab { tab, ev: TabEvent::Failed { message, url: url.to_string(), code: 103 } });
        }
        return;
    }
    unsafe {
        if u.isFileURL() {
            let dir = u.URLByDeletingLastPathComponent().unwrap_or_else(|| u.clone());
            webview.loadFileURL_allowingReadAccessToURL(&u, &dir);
        } else {
            webview.loadRequest(&NSURLRequest::requestWithURL(&u));
        }
    }
}

pub fn download_delegate() -> Retained<ProtocolObject<dyn WKDownloadDelegate>> {
    with_shared(|s| ProtocolObject::from_retained(s.delegate.clone()))
}

pub fn eval(webview: &WKWebView, js: &str) {
    unsafe { webview.evaluateJavaScript_completionHandler(&ns(js), None) };
}

pub fn eval_in_atlas_world(webview: &WKWebView, js: &str) {
    let mtm = MainThreadMarker::new().unwrap();
    unsafe {
        let world = WKContentWorld::worldWithName(&ns("atlas"), mtm);
        webview.evaluateJavaScript_inFrame_inContentWorld_completionHandler(&ns(js), None, &world, None);
    }
}

fn is_external_scheme(url: &str) -> bool {
    let scheme = url.split(':').next().unwrap_or("").to_ascii_lowercase();
    !matches!(scheme.as_str(), "http" | "https" | "about" | "data" | "blob" | "file" | "atlas" | "javascript" | "webkit-extension" | "")
}

