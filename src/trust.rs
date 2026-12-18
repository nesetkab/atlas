use crate::app::App;
use crate::state::Id;
use crate::util::{host_of, ns};
use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{msg_send, sel, ClassType, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSModalResponse, NSSecureTextField, NSTextField, NSView};
use objc2_foundation::{
    NSArray, NSError, NSPoint, NSRect, NSSize, NSURLAuthenticationChallenge, NSURLAuthenticationMethodDefault,
    NSURLAuthenticationMethodHTTPBasic, NSURLAuthenticationMethodHTTPDigest, NSURLAuthenticationMethodNTLM, NSURLAuthenticationMethodServerTrust,
    NSURLCredential, NSURLCredentialPersistence, NSURLProtectionSpace, NSURLSessionAuthChallengeDisposition,
};
use objc2_web_kit::WKWebView;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecTrustCopyCertificateChain(trust: *const c_void) -> *const c_void;
    fn SecCertificateCopyData(cert: *const c_void) -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, idx: isize) -> *const c_void;
    fn CFDataGetLength(data: *const c_void) -> isize;
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn CFRelease(cf: *const c_void);
}

struct Pending {
    host: String,
    der: Vec<u8>,
    url: String,
}

thread_local! {
    static AUTH: RefCell<HashMap<Id, Vec<AuthAsk>>> = RefCell::new(HashMap::new());
    static TRUSTED: RefCell<HashMap<String, Vec<Vec<u8>>>> = RefCell::new(HashMap::new());
    static PENDING: RefCell<HashMap<String, Pending>> = RefCell::new(HashMap::new());
}

fn cert_der(cert: *const c_void) -> Option<Vec<u8>> {
    if cert.is_null() {
        return None;
    }
    unsafe {
        let data = SecCertificateCopyData(cert);
        if data.is_null() {
            return None;
        }
        let len = CFDataGetLength(data).max(0) as usize;
        let bytes = std::slice::from_raw_parts(CFDataGetBytePtr(data), len).to_vec();
        CFRelease(data);
        Some(bytes)
    }
}

fn leaf_from_trust(trust: *const c_void) -> Option<Vec<u8>> {
    if trust.is_null() {
        return None;
    }
    unsafe {
        let chain = SecTrustCopyCertificateChain(trust);
        if chain.is_null() {
            return None;
        }
        let der = if CFArrayGetCount(chain) > 0 { cert_der(CFArrayGetValueAtIndex(chain, 0)) } else { None };
        CFRelease(chain);
        der
    }
}

fn leaf_from_error(error: &NSError) -> Option<Vec<u8>> {
    let info = error.userInfo();
    if let Some(chain) = info.objectForKey(&ns("NSErrorPeerCertificateChainKey")) {
        if let Some(arr) = chain.downcast_ref::<NSArray>() {
            if let Some(first) = arr.firstObject() {
                return cert_der(Retained::as_ptr(&first) as *const c_void);
            }
        }
    }
    let trust = info.objectForKey(&ns("NSURLErrorFailingURLPeerTrustErrorKey"))?;
    leaf_from_trust(Retained::as_ptr(&trust) as *const c_void)
}

fn token() -> String {
    let mut bytes = [0u8; 16];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = f.read_exact(&mut bytes);
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn clean_host(url: &str) -> String {
    let h = host_of(url);
    h.split(':').next().unwrap_or(h).to_ascii_lowercase()
}

pub fn bypassable(code: isize) -> bool {
    (-1205..=-1200).contains(&code)
}

pub fn note_failure(url: &str, code: isize, error: &NSError) -> Option<String> {
    if !bypassable(code) || !url.starts_with("https://") {
        return None;
    }
    let der = leaf_from_error(error)?;
    let host = clean_host(url);
    let t = token();
    PENDING.with(|p| {
        let mut p = p.borrow_mut();
        p.retain(|_, v| v.host != host);
        p.insert(t.clone(), Pending { host, der, url: url.to_string() });
    });
    Some(t)
}

pub fn token_for(url: &str) -> Option<String> {
    let host = clean_host(url);
    PENDING.with(|p| p.borrow().iter().find(|(_, v)| v.host == host).map(|(k, _)| k.clone()))
}

pub fn proceed(app: &mut App, tab: Id, token: &str) {
    let Some(pending) = PENDING.with(|p| p.borrow_mut().remove(token)) else { return };
    TRUSTED.with(|t| t.borrow_mut().entry(pending.host.clone()).or_default().push(pending.der));
    app.navigate(tab, &pending.url);
}

fn is_trusted(host: &str, der: &[u8]) -> bool {
    TRUSTED.with(|t| t.borrow().get(host).is_some_and(|v| v.iter().any(|d| d == der)))
}

fn raw_id(obj: *const c_void, sel: Sel) -> *mut AnyObject {
    let f: unsafe extern "C-unwind" fn(*const c_void, Sel) -> *mut AnyObject = unsafe { std::mem::transmute(objc2::ffi::objc_msgSend as *const ()) };
    unsafe { f(obj, sel) }
}

fn raw_int(obj: *const c_void, sel: Sel) -> isize {
    let f: unsafe extern "C-unwind" fn(*const c_void, Sel) -> isize = unsafe { std::mem::transmute(objc2::ffi::objc_msgSend as *const ()) };
    unsafe { f(obj, sel) }
}

pub fn challenge(webview: &WKWebView, challenge: &NSURLAuthenticationChallenge, handler: &DynBlock<dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential)>) {
    let ch = challenge as *const NSURLAuthenticationChallenge as *const c_void;
    let space_ptr = raw_id(ch, sel!(protectionSpace)) as *const NSURLProtectionSpace;
    let Some(space) = (unsafe { space_ptr.as_ref() }) else {
        handler.call((NSURLSessionAuthChallengeDisposition::PerformDefaultHandling, std::ptr::null_mut()));
        return;
    };
    let method = space.authenticationMethod().to_string();
    let host = space.host().to_string().to_ascii_lowercase();
    if method == unsafe { NSURLAuthenticationMethodServerTrust }.to_string() {
        let trust = raw_id(space as *const NSURLProtectionSpace as *const c_void, sel!(serverTrust)) as *const c_void;
        if leaf_from_trust(trust).is_some_and(|d| is_trusted(&host, &d)) {
            let f: unsafe extern "C-unwind" fn(*const c_void, Sel, *const c_void) -> *mut AnyObject =
                unsafe { std::mem::transmute(objc2::ffi::objc_msgSend as *const ()) };
            let cred = unsafe { f(NSURLCredential::class() as *const _ as *const c_void, sel!(credentialForTrust:), trust) };
            handler.call((NSURLSessionAuthChallengeDisposition::UseCredential, cred as *mut NSURLCredential));
        } else {
            handler.call((NSURLSessionAuthChallengeDisposition::PerformDefaultHandling, std::ptr::null_mut()));
        }
        return;
    }
    let interactive = unsafe {
        [NSURLAuthenticationMethodHTTPBasic, NSURLAuthenticationMethodHTTPDigest, NSURLAuthenticationMethodNTLM, NSURLAuthenticationMethodDefault]
            .iter()
            .any(|m| m.to_string() == method)
    };
    if !interactive {
        handler.call((NSURLSessionAuthChallengeDisposition::PerformDefaultHandling, std::ptr::null_mut()));
        return;
    }
    let failed = raw_int(ch, sel!(previousFailureCount)) > 0;
    let realm = space.realm().map(|r| r.to_string()).unwrap_or_default();
    let proposed = unsafe { (raw_id(ch, sel!(proposedCredential)) as *const NSURLCredential).as_ref() }
        .and_then(|c| c.user())
        .map(|u| u.to_string())
        .unwrap_or_default();
    let handler = handler.copy();
    let Some(tab) = crate::tab::tab_for(webview) else {
        handler.call((NSURLSessionAuthChallengeDisposition::PerformDefaultHandling, std::ptr::null_mut()));
        return;
    };
    let wv = webview.retain();
    let ask = AuthAsk { webview: wv, host, realm, user: proposed, failed, handler };
    crate::app::dispatch(crate::app::Event::Async(Box::new(move |app| {
        if app.windows.iter().any(|w| w.visible_tabs().contains(&tab)) {
            ask.show();
        } else {
            AUTH.with(|a| a.borrow_mut().entry(tab).or_default().push(ask));
        }
    })));
}

struct AuthAsk {
    webview: Retained<WKWebView>,
    host: String,
    realm: String,
    user: String,
    failed: bool,
    handler: RcBlock<dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential)>,
}

impl AuthAsk {
    fn show(self) {
        auth_sheet(&self.webview, &self.host, &self.realm, &self.user, self.failed, self.handler);
    }
}

pub fn on_select(tab: Id) {
    let asks = AUTH.with(|a| a.borrow_mut().remove(&tab)).unwrap_or_default();
    for ask in asks {
        ask.show();
    }
}

fn auth_sheet(webview: &WKWebView, host: &str, realm: &str, user: &str, failed: bool, handler: RcBlock<dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential)>) {
    let mtm = MainThreadMarker::new().unwrap();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&ns(&format!("Log in to {host}")));
    let mut info = if realm.is_empty() { format!("{host} requires a username and password.") } else { format!("{host} requires a username and password for “{realm}”.") };
    if failed {
        info = format!("The username or password was incorrect. {info}");
    }
    if host_is_insecure(webview) {
        info.push_str(" Your login information will be sent without encryption.");
    }
    alert.setInformativeText(&ns(&info));
    alert.addButtonWithTitle(&ns("Log In"));
    alert.addButtonWithTitle(&ns("Cancel"));
    let w = 260.0;
    let container = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, 56.0)));
    let user_field = NSTextField::initWithFrame(NSTextField::alloc(mtm), NSRect::new(NSPoint::new(0.0, 30.0), NSSize::new(w, 24.0)));
    user_field.setPlaceholderString(Some(&ns("Username")));
    user_field.setStringValue(&ns(user));
    let pass_field: Retained<NSSecureTextField> =
        unsafe { msg_send![NSSecureTextField::alloc(mtm), initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, 24.0))] };
    pass_field.setPlaceholderString(Some(&ns("Password")));
    container.addSubview(&user_field);
    container.addSubview(&pass_field);
    unsafe { user_field.setNextKeyView(Some(&pass_field)) };
    unsafe { pass_field.setNextKeyView(Some(&user_field)) };
    alert.setAccessoryView(Some(&container));
    let done = {
        let user_field = user_field.clone();
        let pass_field = pass_field.clone();
        move |r: NSModalResponse| {
            if r == NSAlertFirstButtonReturn {
                let cred = NSURLCredential::credentialWithUser_password_persistence(
                    &user_field.stringValue(),
                    &pass_field.stringValue(),
                    NSURLCredentialPersistence::ForSession,
                );
                handler.call((NSURLSessionAuthChallengeDisposition::UseCredential, Retained::as_ptr(&cred) as *mut NSURLCredential));
            } else {
                handler.call((NSURLSessionAuthChallengeDisposition::PerformDefaultHandling, std::ptr::null_mut()));
            }
        }
    };
    match crate::dialogs::host_window(webview) {
        Some(window) => {
            let block = RcBlock::new(done);
            alert.beginSheetModalForWindow_completionHandler(&window, Some(&block));
            if let Some(sheet) = window.attachedSheet() {
                let target: &objc2_app_kit::NSResponder = if user.is_empty() { &user_field } else { &pass_field };
                sheet.makeFirstResponder(Some(target));
            }
        }
        None => done(alert.runModal()),
    }
}

fn host_is_insecure(webview: &WKWebView) -> bool {
    unsafe { webview.URL() }.and_then(|u| u.scheme()).is_some_and(|s| s.to_string() == "http")
}

pub fn proceed_url(token: &str) -> String {
    format!("atlas://proceed/{token}")
}
