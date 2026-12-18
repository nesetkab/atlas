use crate::app::{dispatch, App, Event};
use crate::state::Id;
use crate::util::{data_dir, ns};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_foundation::{NSArray, NSError, NSString, NSURL};
use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore};
use std::cell::RefCell;
use std::hash::{Hash, Hasher};

const RULES: &str = include_str!("blocker.json");
const PREFIX: &str = "atlas-block-";

#[derive(Default)]
struct State {
    wanted: Option<String>,
    applied: Option<(String, Retained<WKContentRuleList>)>,
    pending: Option<String>,
    reload: Vec<Id>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    static STORE: RefCell<Option<Retained<WKContentRuleListStore>>> = const { RefCell::new(None) };
}

fn store(mtm: MainThreadMarker) -> Option<Retained<WKContentRuleListStore>> {
    STORE.with(|s| {
        let mut s = s.borrow_mut();
        if s.is_none() {
            let dir = data_dir().join("ContentRules");
            let _ = std::fs::create_dir_all(&dir);
            let url = NSURL::fileURLWithPath_isDirectory(&ns(&dir.to_string_lossy()), true);
            *s = unsafe { WKContentRuleListStore::storeWithURL(Some(&url), mtm) };
        }
        s.clone()
    })
}

pub fn normalize_host(host: &str) -> String {
    host.trim().trim_start_matches("www.").to_ascii_lowercase()
}

fn identifier(allow: &[String]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    RULES.hash(&mut h);
    allow.hash(&mut h);
    format!("{PREFIX}{:016x}", h.finish())
}

fn encoded(allow: &[String]) -> String {
    if allow.is_empty() {
        return RULES.to_string();
    }
    let body = RULES.trim_end().strip_suffix(']').unwrap_or(RULES);
    let domains: Vec<String> = allow.iter().map(|d| format!("*{d}")).collect();
    let rule = serde_json::json!({
        "trigger": { "url-filter": ".*", "if-domain": domains },
        "action": { "type": "ignore-previous-rules" },
    });
    format!("{body},\n{rule}\n]")
}

pub fn sync(app: &mut App) {
    let settings = &app.session.settings;
    let mut allow = settings.block_allowlist.clone();
    allow.sort();
    allow.dedup();
    let wanted = settings.block_ads.then(|| identifier(&allow));
    let changed = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.wanted == wanted {
            return false;
        }
        s.wanted = wanted.clone();
        true
    });
    if !changed {
        return;
    }
    let Some(id) = wanted else {
        remove_applied();
        reload_pending();
        return;
    };
    if STATE.with(|s| s.borrow().applied.as_ref().is_some_and(|(a, _)| *a == id)) {
        reload_pending();
        return;
    }
    let Some(store) = store(app.mtm) else { return };
    STATE.with(|s| s.borrow_mut().pending = Some(id.clone()));
    let lookup_id = id.clone();
    let block = RcBlock::new(move |list: *mut WKContentRuleList, _err: *mut NSError| {
        let found = unsafe { Retained::retain(list) };
        let id = lookup_id.clone();
        let allow = allow.clone();
        dispatch(Event::Async(Box::new(move |app: &mut App| match found {
            Some(list) => apply(id, list),
            None => compile(app.mtm, id, &allow),
        })));
    });
    unsafe { store.lookUpContentRuleListForIdentifier_completionHandler(Some(&ns(&id)), Some(&block)) };
}

fn compile(mtm: MainThreadMarker, id: String, allow: &[String]) {
    let Some(store) = store(mtm) else { return };
    let json = encoded(allow);
    let started = std::time::Instant::now();
    let cid = id.clone();
    let block = RcBlock::new(move |list: *mut WKContentRuleList, err: *mut NSError| {
        let list = unsafe { Retained::retain(list) };
        if let Some(e) = unsafe { err.as_ref() } {
            eprintln!("blocker: compile failed: {}", e.localizedDescription());
        }
        let id = cid.clone();
        let ms = started.elapsed().as_millis();
        dispatch(Event::Async(Box::new(move |_app: &mut App| {
            if let Some(list) = list {
                eprintln!("blocker: compiled {id} in {ms}ms");
                apply(id.clone(), list);
                cleanup(id);
            } else {
                STATE.with(|s| s.borrow_mut().pending = None);
            }
        })));
    });
    unsafe {
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(Some(&ns(&id)), Some(&ns(&json)), Some(&block))
    };
}

fn apply(id: String, list: Retained<WKContentRuleList>) {
    let still_wanted = STATE.with(|s| s.borrow().wanted.as_deref() == Some(&id));
    if !still_wanted {
        return;
    }
    remove_applied();
    unsafe { crate::tab::user_content().addContentRuleList(&list) };
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.applied = Some((id, list));
        s.pending = None;
    });
    reload_pending();
}

fn remove_applied() {
    if let Some((_, list)) = STATE.with(|s| s.borrow_mut().applied.take()) {
        unsafe { crate::tab::user_content().removeContentRuleList(&list) };
    }
}

fn reload_pending() {
    let tabs = STATE.with(|s| std::mem::take(&mut s.borrow_mut().reload));
    if tabs.is_empty() {
        return;
    }
    dispatch(Event::Async(Box::new(move |app: &mut App| {
        for t in tabs {
            if let Some(wv) = app.runtime.get(&t).and_then(|r| r.webview.clone()) {
                unsafe { wv.reload() };
            }
        }
    })));
}

fn cleanup(keep: String) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(st) = store(mtm) else { return };
    let block = RcBlock::new(move |ids: *mut NSArray<NSString>| {
        let Some(ids) = (unsafe { ids.as_ref() }) else { return };
        let Some(mtm) = MainThreadMarker::new() else { return };
        let Some(store) = store(mtm) else { return };
        for id in ids.iter() {
            let s = id.to_string();
            if s.starts_with(PREFIX) && s != keep {
                let done = RcBlock::new(|_e: *mut NSError| {});
                unsafe { store.removeContentRuleListForIdentifier_completionHandler(Some(&id), Some(&done)) };
            }
        }
    });
    unsafe { st.getAvailableContentRuleListIdentifiers(Some(&block)) };
}

pub fn toggle_site(app: &mut App, tab: Id, host: &str) -> bool {
    let host = normalize_host(host);
    if host.is_empty() {
        return false;
    }
    let list = &mut app.session.settings.block_allowlist;
    let allowed = if let Some(i) = list.iter().position(|d| *d == host) {
        list.remove(i);
        false
    } else {
        list.push(host);
        true
    };
    STATE.with(|s| s.borrow_mut().reload.push(tab));
    app.mark_full();
    sync(app);
    allowed
}
