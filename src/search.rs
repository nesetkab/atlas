use crate::app::{App, Event};
use crate::state::Id;
use crate::util::{nsurl, percent_encode};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2_foundation::{
    NSData, NSError, NSURLRequest, NSURLRequestCachePolicy, NSURLResponse, NSURLSession, NSURLSessionConfiguration,
    NSURLSessionDataTask,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;

#[derive(Serialize, Clone, Copy)]
pub struct Engine {
    pub id: &'static str,
    pub name: &'static str,
    pub search: &'static str,
    pub suggest: &'static str,
}

pub const ENGINES: [Engine; 7] = [
    Engine {
        id: "google",
        name: "Google",
        search: "https://www.google.com/search?q=%s",
        suggest: "https://suggestqueries.google.com/complete/search?client=firefox&ie=utf-8&oe=utf-8&q=%s",
    },
    Engine {
        id: "duckduckgo",
        name: "DuckDuckGo",
        search: "https://duckduckgo.com/?q=%s",
        suggest: "https://duckduckgo.com/ac/?type=list&q=%s",
    },
    Engine {
        id: "bing",
        name: "Bing",
        search: "https://www.bing.com/search?q=%s",
        suggest: "https://api.bing.com/osjson.aspx?query=%s",
    },
    Engine {
        id: "kagi",
        name: "Kagi",
        search: "https://kagi.com/search?q=%s",
        suggest: "https://kagi.com/api/autosuggest?q=%s",
    },
    Engine {
        id: "brave",
        name: "Brave",
        search: "https://search.brave.com/search?q=%s",
        suggest: "https://search.brave.com/api/suggest?q=%s",
    },
    Engine {
        id: "perplexity",
        name: "Perplexity",
        search: "https://www.perplexity.ai/search?q=%s",
        suggest: "https://duckduckgo.com/ac/?type=list&q=%s",
    },
    Engine {
        id: "ecosia",
        name: "Ecosia",
        search: "https://www.ecosia.org/search?q=%s",
        suggest: "https://ac.ecosia.org/autocomplete?type=list&q=%s",
    },
];

pub fn engine(setting: &str) -> Engine {
    ENGINES
        .iter()
        .find(|e| e.id == setting || e.search == setting)
        .copied()
        .unwrap_or(ENGINES[0])
}

pub fn template(setting: &str) -> String {
    if setting.contains("%s") {
        setting.to_string()
    } else {
        engine(setting).search.to_string()
    }
}

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn DCSCopyTextDefinition(dictionary: *const std::ffi::c_void, text: *const std::ffi::c_void, range: CFRange) -> *const std::ffi::c_void;
}

#[repr(C)]
struct CFRange {
    location: isize,
    length: isize,
}

pub fn define(word: &str) -> Option<String> {
    let word = word.trim();
    if word.is_empty() || word.len() > 60 {
        return None;
    }
    let text = crate::util::ns(word);
    let len = text.length() as isize;
    let result = unsafe { DCSCopyTextDefinition(std::ptr::null(), objc2::rc::Retained::as_ptr(&text).cast(), CFRange { location: 0, length: len }) };
    if result.is_null() {
        return None;
    }
    let def: objc2::rc::Retained<objc2_foundation::NSString> = unsafe { objc2::rc::Retained::from_raw(result as *mut objc2_foundation::NSString) }?;
    let full = def.to_string();
    let body = full.splitn(3, '|').nth(2).unwrap_or(&full);
    let flat = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = flat.chars().take(220).collect();
    Some(if flat.chars().count() > 220 { format!("{short}…") } else { short })
}

pub fn query(app: &mut App, win: Id, q: &str, seq: u64) {
    let hits = crate::history::search(q, 8);
    let inline = crate::history::inline(q.trim_start());
    let lower = q.trim_start().to_lowercase();
    let definition = lower.strip_prefix("define ").and_then(define);
    app.send_to(win, json!({ "type": "results", "seq": seq, "q": q, "history": hits, "inline": inline, "definition": definition }));
}

thread_local! {
    static SESSION: RefCell<Option<Retained<NSURLSession>>> = const { RefCell::new(None) };
    static PENDING: RefCell<HashMap<Id, (u64, Retained<NSURLSessionDataTask>)>> = RefCell::new(HashMap::new());
}

fn session() -> Retained<NSURLSession> {
    SESSION.with(|s| {
        s.borrow_mut()
            .get_or_insert_with(|| {
                let config = NSURLSessionConfiguration::ephemeralSessionConfiguration();
                config.setTimeoutIntervalForRequest(2.5);
                config.setTimeoutIntervalForResource(4.0);
                NSURLSession::sessionWithConfiguration(&config)
            })
            .clone()
    })
}

pub fn cancel(win: Id) {
    if let Some((_, task)) = PENDING.with(|p| p.borrow_mut().remove(&win)) {
        task.cancel();
    }
}

pub fn suggest(app: &mut App, win: Id, q: &str, seq: u64) {
    cancel(win);
    let q = q.trim();
    let settings = &app.session.settings;
    if !settings.search_suggestions || q.is_empty() || q.len() > 200 || q.contains("://") {
        return;
    }
    let url = engine(&settings.search_engine).suggest.replace("%s", &percent_encode(q));
    let Some(url) = nsurl(&url) else { return };
    let request = NSURLRequest::requestWithURL_cachePolicy_timeoutInterval(
        &url,
        NSURLRequestCachePolicy::ReturnCacheDataElseLoad,
        2.5,
    );
    let query = q.to_string();
    let handler = RcBlock::new(move |data: *mut NSData, _resp: *mut NSURLResponse, err: *mut NSError| {
        if !err.is_null() || data.is_null() {
            return;
        }
        let bytes = unsafe { (*data).to_vec() };
        let list = parse(&bytes);
        let query = query.clone();
        on_main(Box::new(move || {
            crate::app::dispatch(Event::Async(Box::new(move |app| deliver(app, win, seq, &query, list))));
        }));
    });
    let task = unsafe { session().dataTaskWithRequest_completionHandler(&request, &handler) };
    task.resume();
    PENDING.with(|p| p.borrow_mut().insert(win, (seq, task)));
}

fn deliver(app: &mut App, win: Id, seq: u64, q: &str, list: Vec<String>) {
    let current = PENDING.with(|p| p.borrow().get(&win).map(|(s, _)| *s));
    if current != Some(seq) {
        return;
    }
    PENDING.with(|p| p.borrow_mut().remove(&win));
    app.send_to(win, json!({ "type": "results", "seq": seq, "q": q, "suggestions": list }));
}

fn parse(bytes: &[u8]) -> Vec<String> {
    let Ok(v) = serde_json::from_slice::<Value>(bytes) else { return Vec::new() };
    let items = match &v {
        Value::Array(a) => match a.get(1) {
            Some(Value::Array(list)) => list.clone(),
            _ => a.clone(),
        },
        _ => Vec::new(),
    };
    items
        .iter()
        .filter_map(|i| match i {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => o.get("phrase").and_then(|p| p.as_str()).map(String::from),
            _ => None,
        })
        .filter(|s| !s.is_empty())
        .take(6)
        .collect()
}

#[link(name = "System", kind = "dylib")]
unsafe extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
}

pub type MainJob = Box<dyn FnOnce() + Send>;

extern "C" fn run_job(ctx: *mut c_void) {
    let job = unsafe { Box::from_raw(ctx as *mut MainJob) };
    job();
}

pub fn on_main(job: MainJob) {
    let ctx = Box::into_raw(Box::new(job)) as *mut c_void;
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, ctx, run_job) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defines_words() {
        assert!(define("serendipity").is_some_and(|d| d.to_lowercase().contains("chance") || d.len() > 20));
        assert!(define("").is_none());
    }

    #[test]
    fn parses_suggestion_formats() {
        assert_eq!(parse(br#"["rust",["rust lang","rust book"]]"#), vec!["rust lang", "rust book"]);
        assert_eq!(parse(br#"[{"phrase":"cats"},{"phrase":"cats movie"}]"#), vec!["cats", "cats movie"]);
        assert!(parse(b"nope").is_empty());
        assert_eq!(template("bing"), "https://www.bing.com/search?q=%s");
        assert_eq!(template("https://x.y/?q=%s"), "https://x.y/?q=%s");
        assert_eq!(engine("https://www.google.com/search?q=%s").id, "google");
    }
}
