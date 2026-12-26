use crate::app::{dispatch, App, Event, TabEvent};
use crate::state::{Id, Location, Settings};
use crate::util::{host_of, ns, nsurl};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{msg_send, sel, AnyThread, MainThreadMarker};
use objc2_app_kit::{NSPrintInfo, NSPrintingPaginationMode, NSSharingServicePicker};
use objc2_foundation::{NSArray, NSError, NSNumber, NSPoint, NSRect, NSRectEdge, NSSize, NSString};
use objc2_web_kit::{WKContentWorld, WKMediaCaptureState, WKWebView};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const READER_JS: &str = include_str!("ui/reader.js");
const ERROR_HTML: &str = include_str!("ui/pages/error.html");

const PIP_JS: &str = r#"(() => {
  if (document.pictureInPictureElement) { document.exitPictureInPicture(); return 'exit'; }
  const vids = [...document.querySelectorAll('video')].filter((v) => v.readyState > 0 && v.videoWidth > 0);
  const inPip = vids.find((v) => v.webkitPresentationMode === 'picture-in-picture');
  if (inPip) { inPip.webkitSetPresentationMode('inline'); return 'exit'; }
  const area = (v) => { const r = v.getBoundingClientRect(); return r.width * r.height; };
  const playing = vids.filter((v) => !v.paused && !v.ended);
  const pool = (playing.length ? playing : vids).sort((a, b) => area(b) - area(a));
  const v = pool[0];
  if (!v) return 'none';
  if (AUTO && (!playing.length || v.muted)) return 'none';
  v.disablePictureInPicture = false;
  const fallback = () => { if (v.webkitSetPresentationMode) v.webkitSetPresentationMode('picture-in-picture'); };
  if (v.requestPictureInPicture) v.requestPictureInPicture().catch(fallback); else fallback();
  if (AUTO) window.__atlasAutoPip = true;
  return 'enter';
})()"#;

const UNPIP_JS: &str = r#"(() => {
  if (!window.__atlasAutoPip) return '';
  window.__atlasAutoPip = false;
  const vids = [...document.querySelectorAll('video')].filter((v) => v === document.pictureInPictureElement || v.webkitPresentationMode === 'picture-in-picture');
  const playing = vids.filter((v) => !v.paused);
  if (document.pictureInPictureElement) document.exitPictureInPicture();
  for (const v of vids) if (v.webkitPresentationMode === 'picture-in-picture') v.webkitSetPresentationMode('inline');
  setTimeout(() => playing.forEach((v) => v.paused && v.play().catch(() => {})), 400);
  return 'exit';
})()"#;

const SOURCE_JS: &str = "(document.doctype ? new XMLSerializer().serializeToString(document.doctype) + '\\n' : '') + document.documentElement.outerHTML";

pub fn init() {
    crate::app::with_app(crate::blocker::sync);
}

pub fn tick(app: &mut App) {
    crate::blocker::sync(app);
}

fn to_string(obj: *mut AnyObject) -> Option<String> {
    let obj = unsafe { obj.as_ref() }?;
    if let Some(s) = obj.downcast_ref::<NSString>() {
        return Some(s.to_string());
    }
    if let Some(n) = obj.downcast_ref::<NSNumber>() {
        return Some(n.stringValue().to_string());
    }
    None
}

pub fn eval_in(webview: &WKWebView, js: &str, page_world: bool, f: impl FnOnce(Option<String>) + 'static) {
    let mtm = MainThreadMarker::new().unwrap();
    let cell = std::cell::Cell::new(Some(f));
    let block = RcBlock::new(move |res: *mut AnyObject, err: *mut NSError| {
        if let Some(e) = unsafe { err.as_ref() } {
            eprintln!("eval: {}", e.localizedDescription());
        }
        if let Some(f) = cell.take() {
            f(to_string(res));
        }
    });
    unsafe {
        let world = if page_world { WKContentWorld::pageWorld(mtm) } else { WKContentWorld::worldWithName(&ns("atlas"), mtm) };
        webview.evaluateJavaScript_inFrame_inContentWorld_completionHandler(&ns(js), None, &world, Some(&block));
    }
}

pub fn eval_atlas(webview: &WKWebView, js: &str, f: impl FnOnce(Option<String>) + 'static) {
    eval_in(webview, js, false, f);
}

pub fn dev_eval(app: &App, tab: Option<Id>, js: &str, out: Option<String>, page_world: bool) {
    let Some(wv) = tab.and_then(|t| webview(app, t)) else { return };
    eval_in(&wv, js, page_world, move |res| {
        let text = res.unwrap_or_default();
        match out {
            Some(path) => {
                let _ = std::fs::write(path, text);
            }
            None => eprintln!("tabEval: {text}"),
        }
    });
}

fn webview(app: &App, tab: Id) -> Option<Retained<WKWebView>> {
    app.runtime.get(&tab).and_then(|r| r.webview.clone())
}

pub fn toast(app: &App, win: Id, text: &str) {
    crate::hud::toast(app, win, text);
}

pub fn on_ui(app: &mut App, win: Id, t: &str, msg: &Value) -> bool {
    match t {
        "findQuery" => crate::find::search(app, win, msg["q"].as_str().unwrap_or("")),
        "findStep" => crate::find::step(app, win, msg["dir"].as_i64().unwrap_or(1) as i32),
        "findClose" => crate::find::close(app, win, true),
        _ => return false,
    }
    true
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, arg: &Value) -> bool {
    let Some(win) = win else { return false };
    let active = app.active_tab(Some(win));
    match name {
        "find" => crate::find::open(app, win),
        "findNext" => crate::find::step(app, win, 1),
        "findPrev" => crate::find::step(app, win, -1),
        "muteTab" => {
            if let Some(t) = arg.as_u64().or(active) {
                let muted = !app.runtime.get(&t).is_some_and(|r| r.muted);
                set_muted(app, t, muted);
                if Some(t) == active {
                    toast(app, win, if muted { "Tab muted" } else { "Tab unmuted" });
                }
            }
        }
        "pip" => {
            if let Some(t) = active {
                pip(app, win, t);
            }
        }
        "reader" => {
            if let Some(t) = active {
                reader(app, win, t);
            }
        }
        "print" => {
            if let Some(t) = active {
                print(app, win, t);
            }
        }
        "summarizePage" => crate::ai::ask(app, win, None),
        "tidyTitles" => crate::ai::tidy_titles(app, win),
        "askPage" => match arg.as_str().filter(|q| !q.trim().is_empty()) {
            Some(q) => crate::ai::ask(app, win, Some(q.to_string())),
            None => crate::ai::open(app, win),
        },
        "muteOthers" => {
            let keep = arg.as_u64().or(active);
            let playing: Vec<Id> = app.runtime.iter().filter(|(t, r)| Some(**t) != keep && r.audio && !r.muted).map(|(t, _)| *t).collect();
            for t in &playing {
                set_muted(app, *t, true);
            }
            let text = match playing.len() {
                0 => "No other tabs are playing sound".to_string(),
                1 => "Muted 1 other tab".to_string(),
                n => format!("Muted {n} other tabs"),
            };
            toast(app, win, &text);
        }
        "clearSiteData" => {
            if let Some(t) = arg.as_u64().or(active) {
                clear_site_data(app, win, t);
            }
        }
        "toggleDarken" => {
            if let Some(t) = arg.as_u64().or(active) {
                crate::darken::toggle(app, win, t);
            }
        }
        "toggleCapture" => {
            if let Some(t) = arg.as_u64().or(active) {
                toggle_capture(app, t);
            }
        }
        "share" => {
            if let Some(t) = active {
                share(app, win, t);
            }
        }
        "save" => {
            let web = |t: &Id| app.session.tabs.get(t).is_some_and(|d| d.url.starts_with("http") || d.url.starts_with("file:"));
            if let Some(t) = active.filter(web) {
                crate::savepage::save(app, win, t);
            }
        }
        "inspector" => {
            if let Some(wv) = active.and_then(|t| webview(app, t)) {
                inspector(&wv);
            }
        }
        "viewSource" => {
            if let Some(t) = active {
                view_source(app, win, t);
            }
        }
        "copyUrlMarkdown" => {
            if let Some(data) = active.and_then(|t| app.session.tabs.get(&t)) {
                let title = if data.title.is_empty() { data.url.clone() } else { data.title.clone() };
                let title = title.replace('[', "\\[").replace(']', "\\]");
                let url = crate::util::clean_url(&data.url).replace('(', "%28").replace(')', "%29");
                app.copy_text(&format!("[{title}]({url})"));
                toast(app, win, "Copied link as Markdown");
            }
        }
        "toggleBlocking" => {
            if let Some(t) = active {
                let host = app.session.tabs.get(&t).map(|d| host_of(&d.url).to_string()).unwrap_or_default();
                if host.is_empty() || !app.session.tabs[&t].url.starts_with("http") {
                    return true;
                }
                let allowed = crate::blocker::toggle_site(app, t, &host);
                let text = if allowed { format!("Blocking off for {host}") } else { format!("Blocking on for {host}") };
                toast(app, win, &text);
            }
        }
        "toggleAdBlocking" => {
            app.session.settings.block_ads = !app.session.settings.block_ads;
            app.mark_full();
            crate::blocker::sync(app);
            let text = if app.session.settings.block_ads { "Ad and tracker blocking on" } else { "Ad and tracker blocking off" };
            toast(app, win, text);
        }
        "toggleAutoPip" => {
            app.session.settings.auto_pip = !app.session.settings.auto_pip;
            app.mark_full();
            toast(app, win, if app.session.settings.auto_pip { "Auto Picture in Picture on" } else { "Auto Picture in Picture off" });
        }
        "zoomIn" | "zoomOut" | "zoomReset" => {
            if let Some(t) = active {
                zoom(app, win, t, name);
            }
        }
        _ => return false,
    }
    true
}

pub fn set_muted(app: &mut App, tab: Id, muted: bool) {
    if let Some(rt) = app.runtime.get_mut(&tab) {
        rt.muted = muted;
    } else {
        app.runtime.entry(tab).or_default().muted = muted;
    }
    if let Some(wv) = webview(app, tab) {
        apply_mute(&wv, muted);
    }
    app.mark_tab(tab);
}

pub fn apply_mute(wv: &WKWebView, muted: bool) {
    if wv.respondsToSelector(sel!(_setPageMuted:)) {
        let _: () = unsafe { msg_send![wv, _setPageMuted: if muted { 1usize } else { 0usize }] };
    }
    eval_atlas(wv, &format!("window.atlasMute && atlasMute({muted})"), |_| {});
}

fn pip(app: &App, win: Id, tab: Id) {
    if crate::dev::background() {
        eprintln!("pip: skipped in background mode");
        return;
    }
    let Some(wv) = webview(app, tab) else { return };
    eval_atlas(&wv, &PIP_JS.replace("AUTO", "false"), move |res| {
        if res.as_deref() == Some("none") {
            dispatch(Event::Async(Box::new(move |app: &mut App| toast(app, win, "No video on this page"))));
        }
    });
}

fn reader(app: &App, win: Id, tab: Id) {
    let Some(wv) = webview(app, tab) else { return };
    eval_atlas(&wv, &format!("{READER_JS};atlasReader.toggle()"), move |res| {
        if res.as_deref() == Some("none") {
            dispatch(Event::Async(Box::new(move |app: &mut App| toast(app, win, "Reader isn't available for this page"))));
        }
    });
}

fn print(app: &App, win: Id, tab: Id) {
    let (Some(wv), Some(w)) = (webview(app, tab), app.window(win)) else { return };
    let info = NSPrintInfo::sharedPrintInfo();
    info.setHorizontalPagination(NSPrintingPaginationMode::Fit);
    info.setVerticalPagination(NSPrintingPaginationMode::Automatic);
    info.setHorizontallyCentered(false);
    info.setVerticallyCentered(false);
    unsafe {
        let op = wv.printOperationWithPrintInfo(&info);
        op.setShowsPrintPanel(true);
        op.setShowsProgressPanel(true);
        if let Some(view) = op.view() {
            view.setFrame(wv.bounds());
        }
        op.runOperationModalForWindow_delegate_didRunSelector_contextInfo(&w.window, None, None, std::ptr::null_mut());
    }
}

fn clear_site_data(app: &App, win: Id, tab: Id) {
    let Some(wv) = webview(app, tab) else { return };
    let Some(url) = app.session.tabs.get(&tab).map(|t| t.url.clone()).filter(|u| u.starts_with("http")) else { return };
    let host = crate::util::nsurl(&url).and_then(|u| u.host()).map(|h| h.to_string().to_lowercase()).unwrap_or_default();
    let mtm = app.mtm;
    let store = unsafe { wv.configuration().websiteDataStore() };
    let types = unsafe { objc2_web_kit::WKWebsiteDataStore::allWebsiteDataTypes(mtm) };
    let (s2, t2) = (store.clone(), types.clone());
    let block = RcBlock::new(move |records: std::ptr::NonNull<NSArray<objc2_web_kit::WKWebsiteDataRecord>>| {
        let records = unsafe { records.as_ref() };
        let owns = |name: &str| host == name || host.ends_with(&format!(".{name}"));
        let site = records.iter().map(|r| unsafe { r.displayName() }.to_string()).filter(|n| owns(n)).max_by_key(|n| n.len()).unwrap_or_else(|| host.clone());
        let matching: Vec<_> = records.iter().filter(|r| unsafe { r.displayName() }.to_string() == site).collect();
        let list = NSArray::from_retained_slice(&matching);
        let wv = wv.clone();
        let done = RcBlock::new(move || {
            unsafe { wv.reload() };
            let text = format!("Cleared data for {site}");
            dispatch(Event::Async(Box::new(move |app: &mut App| toast(app, win, &text))));
        });
        unsafe { s2.removeDataOfTypes_forDataRecords_completionHandler(&t2, &list, &done) };
    });
    unsafe { store.fetchDataRecordsOfTypes_completionHandler(&types, &block) };
}

fn toggle_capture(app: &App, tab: Id) {
    let Some(wv) = webview(app, tab) else { return };
    unsafe {
        let (camera, mic) = (wv.cameraCaptureState(), wv.microphoneCaptureState());
        let live = camera == WKMediaCaptureState::Active || mic == WKMediaCaptureState::Active;
        let next = if live { WKMediaCaptureState::Muted } else { WKMediaCaptureState::Active };
        if camera != WKMediaCaptureState::None {
            wv.setCameraCaptureState_completionHandler(next, None);
        }
        if mic != WKMediaCaptureState::None {
            wv.setMicrophoneCaptureState_completionHandler(next, None);
        }
    }
}

fn share(app: &App, win: Id, tab: Id) {
    let (Some(w), Some(data)) = (app.window(win), app.session.tabs.get(&tab)) else { return };
    if !data.url.starts_with("http") {
        return;
    }
    let Some(url) = nsurl(&data.url) else { return };
    let items = NSArray::from_retained_slice(&[Retained::into_super(Retained::into_super(url))]);
    let picker = unsafe { NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items) };
    let bounds = w.root.bounds();
    let (sw, right) = (app.session.settings.sidebar_width, app.session.settings.sidebar_right);
    let rect = if w.kind == crate::window::WindowKind::Normal && w.sidebar_visible {
        let x = if right { bounds.size.width - sw } else { 0.0 };
        NSRect::new(NSPoint::new(x + 12.0, 44.0), NSSize::new(sw - 24.0, 32.0))
    } else {
        let c = w.content_rect(sw, right);
        NSRect::new(NSPoint::new(c.origin.x + c.size.width / 2.0 - 20.0, c.origin.y), NSSize::new(40.0, 1.0))
    };
    picker.showRelativeToRect_ofView_preferredEdge(rect, &w.root, NSRectEdge::MaxY);
}

fn inspector(wv: &WKWebView) {
    if !wv.respondsToSelector(sel!(_inspector)) {
        return;
    }
    let inspector: Option<Retained<AnyObject>> = unsafe { msg_send![wv, _inspector] };
    let Some(i) = inspector else { return };
    let responds = |s| -> bool { unsafe { msg_send![&*i, respondsToSelector: s] } };
    if responds(sel!(show)) {
        let _: () = unsafe { msg_send![&*i, show] };
    }
    if responds(sel!(detach)) {
        crate::hud::after(0.4, move || {
            let _: () = unsafe { msg_send![&*i, detach] };
            dispatch(Event::Async(Box::new(|app: &mut App| app.mark_full())));
        });
    }
}

fn view_source(app: &App, win: Id, tab: Id) {
    let Some(wv) = webview(app, tab) else { return };
    let url = app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
    eval_atlas(&wv, SOURCE_JS, move |res| {
        let Some(html) = res else { return };
        let id = crate::source::store(&url, html);
        dispatch(Event::Async(Box::new(move |app: &mut App| {
            let loc = match app.session.locate(tab) {
                Some(Location::Unpinned { space, index }) => Some(Location::Unpinned { space, index: index + 1 }),
                _ => None,
            };
            let new = app.create_tab(win, &format!("atlas://source/{id}"), loc);
            app.select_tab(win, new);
        })));
    });
}

pub fn dynamic(path: &str) -> Option<(Vec<u8>, &'static str)> {
    let id = path.strip_prefix("source/")?.split(['?', '#']).next()?.parse::<u64>().ok()?;
    Some((crate::source::page(id).into_bytes(), "text/html"))
}

pub fn site_zoom(settings: &Settings, url: &str) -> f64 {
    let host = host_of(url);
    if host.is_empty() {
        return 1.0;
    }
    settings.site_zoom.get(host).copied().unwrap_or(1.0)
}

fn zoom(app: &mut App, win: Id, tab: Id, name: &str) {
    let Some(wv) = webview(app, tab) else { return };
    let cur = unsafe { wv.pageZoom() };
    let steps = [0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
    let next = match name {
        "zoomIn" => steps.iter().copied().find(|s| *s > cur + 0.01).unwrap_or(3.0),
        "zoomOut" => steps.iter().rev().copied().find(|s| *s < cur - 0.01).unwrap_or(0.5),
        _ => 1.0,
    };
    unsafe { wv.setPageZoom(next) };
    if let Some(rt) = app.runtime.get_mut(&tab) {
        rt.zoom = next;
    }
    let url = app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
    let host = host_of(&url).to_string();
    if !host.is_empty() && url.starts_with("http") && !app.is_private(tab) {
        if (next - 1.0).abs() < 0.001 {
            app.session.settings.site_zoom.remove(&host);
        } else {
            app.session.settings.site_zoom.insert(host.clone(), next);
        }
        let same: Vec<(Id, String)> = app.session.tabs.iter().filter(|(id, t)| **id != tab && host_of(&t.url) == host).map(|(id, t)| (*id, t.url.clone())).collect();
        for (t, u) in same {
            apply_site_zoom(app, t, &u);
        }
        app.mark_full();
    }
    toast(app, win, &format!("Zoom {}%", (next * 100.0).round()));
}

fn apply_site_zoom(app: &mut App, tab: Id, url: &str) {
    let z = site_zoom(&app.session.settings, url);
    let Some(wv) = webview(app, tab) else { return };
    if (unsafe { wv.pageZoom() } - z).abs() > 0.001 {
        unsafe { wv.setPageZoom(z) };
    }
    if let Some(rt) = app.runtime.get_mut(&tab) {
        rt.zoom = z;
    }
}

pub fn on_tab(app: &mut App, tab: Id, ev: &TabEvent) -> bool {
    match ev {
        TabEvent::Url(url) if !url.is_empty() => {
            let old = app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
            let ratio = webview(app, tab).map(|w| unsafe { w.pageZoom() }).unwrap_or(1.0);
            let drift = !app.is_private(tab) && (ratio - site_zoom(&app.session.settings, url)).abs() > 0.001;
            if host_of(&old) != host_of(url) || drift {
                apply_site_zoom(app, tab, url);
            }
            if old.split('#').next() != url.split('#').next() {
                crate::ai::on_navigate(app, tab);
            }
            false
        }
        TabEvent::Finished => {
            if app.runtime.get(&tab).is_some_and(|r| r.muted) {
                if let Some(wv) = webview(app, tab) {
                    apply_mute(&wv, true);
                }
            }
            false
        }
        TabEvent::Failed { message, url, code } => {
            if let Some(wv) = webview(app, tab) {
                let target = if url.is_empty() { app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default() } else { url.clone() };
                if !target.is_empty() && !target.starts_with("about:") {
                    show_error(tab, &wv, &target, *code, message);
                }
            }
            false
        }
        TabEvent::Crashed => {
            let visible = app.windows.iter().any(|w| w.visible_tabs().contains(&tab));
            if visible {
                let url = app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
                let again = RECENT_CRASH.with(|c| c.borrow_mut().insert(tab, Instant::now())).is_some_and(|t| t.elapsed() < Duration::from_secs(30));
                if let Some(wv) = webview(app, tab) {
                    if again || url.is_empty() {
                        show_error(tab, &wv, &url, CRASH, "");
                    } else {
                        unsafe { wv.reload() };
                    }
                }
            } else {
                app.unload_tab(tab);
            }
            if let Some(rt) = app.runtime.get_mut(&tab) {
                rt.crashed = !visible;
                rt.audio = false;
            }
            app.mark_tab(tab);
            true
        }
        _ => false,
    }
}

const CRASH: isize = isize::MIN;

thread_local! {
    static RECENT_CRASH: RefCell<HashMap<Id, Instant>> = RefCell::new(HashMap::new());
    static ERROR_TITLE: RefCell<HashMap<Id, (String, String)>> = RefCell::new(HashMap::new());
}

pub fn is_error_page(tab: Id, url: &str, title: &str) -> bool {
    ERROR_TITLE.with(|e| {
        let mut e = e.borrow_mut();
        let hit = e.get(&tab).is_some_and(|(u, t)| t == title || (title.is_empty() && u == url));
        if !hit && !title.is_empty() {
            e.remove(&tab);
        }
        hit
    })
}

const ICON_OFFLINE: &str = r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M3 3l18 18"/><path d="M8.5 16.5a5 5 0 0 1 7 0"/><path d="M5 12.9a10 10 0 0 1 4.2-2.6"/><path d="M14.8 10.3A10 10 0 0 1 19 12.9"/><path d="M2 9.3a15 15 0 0 1 4.2-2.7"/><path d="M10.7 5.1A15 15 0 0 1 22 9.3"/><circle cx="12" cy="20" r=".6" fill="currentColor"/></svg>"#;
const ICON_PAGE: &str = r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M3 12h18"/><path d="M12 3a14 14 0 0 1 0 18"/><path d="M12 3a14 14 0 0 0 0 18"/></svg>"#;
const ICON_LOCK: &str = r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><rect x="5" y="10.5" width="14" height="10" rx="2"/><path d="M8 10.5V7.5a4 4 0 0 1 8 0v3"/><path d="M12 14.5v2.5"/></svg>"#;
const ICON_CRASH: &str = r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/><path d="M10 12.5l4 4M14 12.5l-4 4"/></svg>"#;

fn describe(code: isize, host: &str, message: &str) -> (&'static str, String, String) {
    match code {
        CRASH => (ICON_CRASH, "This page crashed".into(), "Something went wrong while displaying this page. Try loading it again.".into()),
        103 => (ICON_LOCK, "This port isn't allowed".into(), format!("Browsers don't open {host} because that port is reserved for services like email or file sharing.")),
        -1009 => (ICON_OFFLINE, "You're offline".into(), "Atlas can't open this page because your Mac isn't connected to the internet.".into()),
        -1003 => (ICON_PAGE, "Can't find this site".into(), format!("The server for {host} couldn't be found. Check the address for typos, or try again in a moment.")),
        -1004 => (ICON_PAGE, "Can't connect to the server".into(), format!("{host} refused the connection or isn't responding.")),
        -1001 => (ICON_PAGE, "This site took too long to respond".into(), format!("{host} didn't respond in time. It may be down or overloaded.")),
        -1005 => (ICON_OFFLINE, "The connection was lost".into(), "The network connection dropped while the page was loading.".into()),
        -1100 => (ICON_PAGE, "File not found".into(), "The file at this address doesn't exist.".into()),
        -1002 => (ICON_PAGE, "Unsupported address".into(), "Atlas can't open addresses of this type.".into()),
        -1206..=-1200 => (
            ICON_LOCK,
            "This connection isn't private".into(),
            format!("Atlas couldn't verify the identity of {host}. Someone may be impersonating the site to steal your information."),
        ),
        _ => (ICON_PAGE, "Can't open this page".into(), if message.is_empty() { "Something went wrong while loading this page.".into() } else { message.to_string() }),
    }
}

fn show_error(tab: Id, wv: &WKWebView, url: &str, code: isize, message: &str) {
    let host = host_of(url).to_string();
    let host = if host.is_empty() { "this site".to_string() } else { host };
    let (icon, heading, body) = describe(code, &host, message);
    ERROR_TITLE.with(|e| e.borrow_mut().insert(tab, (url.to_string(), heading.to_string())));
    let esc = crate::source::escape;
    let target = json!(url).to_string().replace("</", "<\\/");
    let code_text = if code == CRASH { String::from("Web content process terminated") } else { format!("Error {code}") };
    let extra = if crate::trust::bypassable(code) {
        crate::trust::token_for(url)
            .map(|t| format!(r#"<details class="more"><summary>Details</summary><p>The certificate for {} isn't valid. Only continue if you understand the risk and trust this network.</p><a class="proceed" href="{}">Visit this site anyway</a></details>"#, crate::source::escape(&host), crate::trust::proceed_url(&t)))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let html = ERROR_HTML
        .replace("{{title}}", &esc(&heading))
        .replace("{{icon}}", icon)
        .replace("{{heading}}", &esc(&heading))
        .replace("{{message}}", &esc(&body))
        .replace("{{url}}", &esc(url))
        .replace("{{code}}", &esc(&code_text))
        .replace("{{extra}}", &extra)
        .replace("{{target}}", &target);
    let Some(base) = nsurl(url) else {
        unsafe { wv.loadHTMLString_baseURL(&ns(&html), None) };
        return;
    };
    if wv.respondsToSelector(sel!(_loadAlternateHTMLString:baseURL:forUnreachableURL:)) {
        let _: () = unsafe { msg_send![wv, _loadAlternateHTMLString: &*ns(&html), baseURL: &*base, forUnreachableURL: &*base] };
    } else {
        unsafe { wv.loadHTMLString_baseURL(&ns(&html), Some(&base)) };
    }
}

pub fn on_select(app: &mut App, win: Id, prev: Option<Id>, next: Id) {
    if prev == Some(next) {
        return;
    }
    if crate::find::is_open(win) {
        crate::find::close(app, win, false);
    }
    if crate::ai::is_open(win) {
        crate::ai::close(app, win);
    }
    crate::prompt::on_select(app, win, next);
    crate::trust::on_select(next);
    crate::hud::hide_hover(app, win);
    let Some(w) = app.window(win) else { return };
    let staying = if w.split.contains(&next) { w.split.clone() } else { vec![next] };
    let mut shown = w.visible_tabs();
    if let Some(p) = prev.filter(|p| !shown.contains(p)) {
        shown.push(p);
    }
    for t in shown.into_iter().filter(|t| !staying.contains(t)) {
        let playing = app.runtime.get(&t).is_some_and(|r| r.audio && !r.muted);
        if app.session.settings.auto_pip && playing && !crate::dev::background() {
            if let Some(wv) = webview(app, t) {
                eval_atlas(&wv, &PIP_JS.replace("AUTO", "true"), |_| {});
            }
        }
    }
    for t in staying {
        if let Some(wv) = webview(app, t) {
            eval_atlas(&wv, UNPIP_JS, |_| {});
        }
    }
}

pub fn on_layout(app: &App, win: Id) {
    crate::find::layout(app, win);
    crate::ai::layout(app, win);
    crate::prompt::layout(app, win);
    crate::pdfedit::layout(app, win);
}
