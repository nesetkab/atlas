use objc2::rc::Retained;
use objc2_foundation::{NSString, NSURL};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

pub fn nsurl(s: &str) -> Option<Retained<NSURL>> {
    NSURL::URLWithString(&ns(s))
}

pub fn url_string(url: Option<Retained<NSURL>>) -> String {
    url.and_then(|u| u.absoluteString())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn user_home() -> std::path::PathBuf {
    let home = std::env::var("ATLAS_HOME").or_else(|_| std::env::var("HOME")).unwrap_or_else(|_| "/tmp".into());
    std::path::PathBuf::from(home)
}

pub fn data_dir() -> std::path::PathBuf {
    let dir = match std::env::var("ATLAS_DATA_DIR") {
        Ok(d) => std::path::PathBuf::from(d),
        Err(_) => {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
            std::path::Path::new(&home).join("Library/Application Support/Atlas")
        }
    };
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    let host = host.rsplit_once('@').map(|(_, h)| h).unwrap_or(host);
    host.strip_prefix("www.").unwrap_or(host)
}

pub fn looks_like_url(input: &str) -> bool {
    let s = input.trim();
    if s.contains(char::is_whitespace) {
        return false;
    }
    if s.contains("://") || s.starts_with("about:") || s.starts_with("atlas:") || s.starts_with("data:") {
        return true;
    }
    if s.starts_with("localhost") {
        return true;
    }
    let host = s.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    match host.rsplit_once('.') {
        Some((name, tld)) => !name.is_empty() && tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()),
        None => false,
    }
}

pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn resolve_input(input: &str, search_template: &str) -> String {
    let s = input.trim();
    if looks_like_url(s) {
        if s.contains("://") || s.starts_with("about:") || s.starts_with("data:") || s.starts_with("atlas:") {
            s.to_string()
        } else if s.starts_with("localhost") || s.split(['/', ':']).next().is_some_and(|h| h.parse::<std::net::Ipv4Addr>().is_ok()) {
            format!("http://{s}")
        } else {
            format!("https://{s}")
        }
    } else {
        search_template.replace("%s", &percent_encode(s))
    }
}

#[link(name = "System", kind = "dylib")]
unsafe extern "C" {
    static _dispatch_main_q: std::ffi::c_void;
    fn dispatch_async_f(queue: *const std::ffi::c_void, context: *mut std::ffi::c_void, work: extern "C" fn(*mut std::ffi::c_void));
}

pub type MainJob = Box<dyn FnOnce() + Send>;

extern "C" fn run_job(ctx: *mut std::ffi::c_void) {
    let job = unsafe { Box::from_raw(ctx as *mut MainJob) };
    job();
}

pub fn on_main(job: MainJob) {
    let ctx = Box::into_raw(Box::new(job)) as *mut std::ffi::c_void;
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, ctx, run_job) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_detection() {
        assert!(looks_like_url("google.com"));
        assert!(looks_like_url("https://x.y/z"));
        assert!(looks_like_url("localhost:3000"));
        assert!(looks_like_url("192.168.1.1/admin"));
        assert!(!looks_like_url("hello world"));
        assert!(!looks_like_url("rust"));
        assert!(!looks_like_url("v1.2"));
        assert_eq!(resolve_input("rust lang", "https://s/?q=%s"), "https://s/?q=rust+lang");
        assert_eq!(resolve_input("arc.net", "x"), "https://arc.net");
        assert_eq!(host_of("https://www.google.com/search?q=1"), "google.com");
    }
}
