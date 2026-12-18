use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{ffi, sel};
use objc2_foundation::NSData;

fn key() -> Retained<NSData> {
    NSData::with_bytes(&crate::tab::web_crypto_master_key())
}

unsafe extern "C-unwind" fn key_sync(_this: *mut AnyObject, _cmd: Sel, _webview: *mut AnyObject) -> *mut NSData {
    eprintln!("[webcrypto-probe] sync");
    Retained::autorelease_return(key())
}

unsafe extern "C-unwind" fn key_async(_this: *mut AnyObject, _cmd: Sel, _webview: *mut AnyObject, handler: *mut DynBlock<dyn Fn(*mut NSData)>) {
    eprintln!("[webcrypto-probe] async");
    let data = key();
    if let Some(h) = unsafe { handler.as_ref() } {
        h.call((Retained::as_ptr(&data) as *mut NSData,));
    }
}

pub fn install() {
    type Sync = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> *mut NSData;
    type Async = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut DynBlock<dyn Fn(*mut NSData)>);
    for name in [c"_WKWebExtensionContextDelegate", c"_WKWebExtensionActionWebViewDelegate"] {
        unsafe {
            let cls = ffi::objc_getClass(name.as_ptr()) as *mut AnyClass;
            if cls.is_null() {
                continue;
            }
            let sync = std::mem::transmute::<Sync, Imp>(key_sync);
            let async_ = std::mem::transmute::<Async, Imp>(key_async);
            ffi::class_addMethod(cls, sel!(_webCryptoMasterKeyForWebView:), sync, c"@@:@".as_ptr());
            ffi::class_addMethod(cls, sel!(_webCryptoMasterKeyForWebView:completionHandler:), async_, c"v@:@@?".as_ptr());
            eprintln!("[webcrypto-probe] installed {:?} {}", name, ffi::class_respondsToSelector(cls, sel!(_webCryptoMasterKeyForWebView:completionHandler:)).as_bool());
        }
    }
}
