use crate::searchimport::{ns_cookie, Cookie};
use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_foundation::{NSArray, NSHTTPCookie};
use std::ptr::NonNull;

fn path() -> std::path::PathBuf {
    crate::util::data_dir().join("session-cookies.enc")
}

fn to_cookie(c: &NSHTTPCookie) -> Cookie {
    Cookie {
        domain: c.domain().to_string(),
        name: c.name().to_string(),
        path: c.path().to_string(),
        value: c.value().to_string(),
        expires: None,
        secure: c.isSecure(),
        http_only: c.isHTTPOnly(),
        same_site: c.sameSitePolicy().map(|p| p.to_string().to_lowercase()),
    }
}

pub fn snapshot(mtm: MainThreadMarker) {
    let store = unsafe { crate::tab::data_store(None, mtm).httpCookieStore() };
    let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
        let list: Vec<Cookie> = unsafe { cookies.as_ref() }.iter().filter(|c| c.isSessionOnly()).map(|c| to_cookie(&c)).collect();
        std::thread::spawn(move || {
            let Ok(json) = serde_json::to_vec(&list) else { return };
            let Some(blob) = crate::passwords::seal(&json) else { return };
            let tmp = path().with_extension("tmp");
            if std::fs::write(&tmp, blob).is_ok() {
                crate::passwords::set_owner_only(&tmp);
                let _ = std::fs::rename(&tmp, path());
            }
        });
    });
    unsafe { store.getAllCookies(&block) };
}

pub fn restore(mtm: MainThreadMarker) {
    let Some(list) = std::fs::read(path())
        .ok()
        .and_then(|b| crate::passwords::unseal(&b))
        .and_then(|plain| serde_json::from_slice::<Vec<Cookie>>(&plain).ok())
    else {
        return;
    };
    let store = unsafe { crate::tab::data_store(None, mtm).httpCookieStore() };
    for c in &list {
        if let Some(cookie) = ns_cookie(c) {
            unsafe { store.setCookie_completionHandler(&cookie, None) };
        }
    }
}
