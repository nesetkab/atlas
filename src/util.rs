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

const FILE_EXTENSIONS: &[&str] = &[
    "js", "mjs", "cjs", "jsx", "ts", "tsx", "html", "htm", "css", "scss", "json", "txt", "yml", "yaml", "toml", "lock", "exe", "dll", "dmg", "png", "jpg", "jpeg",
    "gif", "svg", "webp", "heic", "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "csv", "cpp", "hpp", "php", "vue", "sql", "ini", "cfg", "conf", "tmp", "tar",
];

fn scheme_url(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once("://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && !host.contains(char::is_whitespace)
}

pub fn looks_like_url(input: &str) -> bool {
    let s = input.trim();
    if scheme_url(s) {
        return true;
    }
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
        Some((name, tld)) => {
            !name.is_empty() && tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()) && (s.len() > host.len() || !FILE_EXTENSIONS.contains(&tld.to_ascii_lowercase().as_str()))
        }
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
        if scheme_url(s) {
            s.chars().filter(|c| !matches!(c, '\n' | '\r' | '\t')).collect::<String>().replace(' ', "%20")
        } else if s.contains("://") || s.starts_with("about:") || s.starts_with("data:") || s.starts_with("atlas:") {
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

const TRACKERS: [&str; 16] = ["fbclid", "gclid", "dclid", "gbraid", "wbraid", "msclkid", "mc_cid", "mc_eid", "igshid", "yclid", "_hsenc", "_hsmi", "mkt_tok", "ref_src", "twclid", "ttclid"];

fn tracking_param(host: &str, key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    if key.starts_with("utm_") || TRACKERS.contains(&key.as_str()) {
        return true;
    }
    let share_si = ["youtube.com", "youtu.be", "open.spotify.com", "music.youtube.com"].iter().any(|h| host == *h || host.ends_with(&format!(".{h}")));
    share_si && key == "si"
}

pub fn clean_url(url: &str) -> String {
    let (base, fragment) = match url.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (url, None),
    };
    let Some((path, query)) = base.split_once('?').filter(|_| url.starts_with("http")) else { return url.to_string() };
    let host = host_of(path);
    let params: Vec<&str> = query.split('&').collect();
    let kept: Vec<&str> = params.iter().copied().filter(|p| !p.is_empty() && !tracking_param(host, p.split('=').next().unwrap_or(""))).collect();
    if kept.len() == params.iter().filter(|p| !p.is_empty()).count() {
        return url.to_string();
    }
    let mut out = path.to_string();
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out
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
        assert!(!looks_like_url("node.js"));
        assert!(!looks_like_url("index.html"));
        assert!(looks_like_url("nodejs.org"));
        assert!(looks_like_url("example.com:8080"));
        assert!(!looks_like_url("what is https://x.com"));
        assert_eq!(resolve_input("https://x.com/a b?q=c d", "x"), "https://x.com/a%20b?q=c%20d");
        assert_eq!(resolve_input("rust lang", "https://s/?q=%s"), "https://s/?q=rust+lang");
        assert_eq!(resolve_input("arc.net", "x"), "https://arc.net");
        assert_eq!(host_of("https://www.google.com/search?q=1"), "google.com");
        assert_eq!(clean_url("https://a.com/p?utm_source=x&id=3&fbclid=y#top"), "https://a.com/p?id=3#top");
        assert_eq!(clean_url("https://youtu.be/abc?si=xyz&t=10"), "https://youtu.be/abc?t=10");
        assert_eq!(clean_url("https://other.com/?si=keep"), "https://other.com/?si=keep");
        assert_eq!(clean_url("https://a.com/p?utm_medium=z"), "https://a.com/p");
        assert_eq!(clean_url("https://a.com/p"), "https://a.com/p");
        assert_eq!(clean_url("https://a.com/p?a=1&&b=2&"), "https://a.com/p?a=1&&b=2&");
        assert_eq!(clean_url("https://a.com/search?q=x&"), "https://a.com/search?q=x&");
        assert_eq!(clean_url("data:text/html,<a href='?utm_source=1'>x</a>"), "data:text/html,<a href='?utm_source=1'>x</a>");
    }
}
