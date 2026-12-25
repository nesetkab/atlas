use crate::app::App;
use crate::state::Id;
use crate::util::{host_of, ns};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_web_kit::{WKContentWorld, WKUserContentController, WKUserScript, WKUserScriptInjectionTime};
use serde_json::json;

const SCRIPT: &str = include_str!("ui/darken.js");

thread_local! {
    static STATE: std::cell::RefCell<Option<objc2::rc::Retained<WKUserScript>>> = const { std::cell::RefCell::new(None) };
}

fn state_js(sites: &[String]) -> String {
    format!("window.__atlasDark && window.__atlasDark({});", json!(sites))
}

fn script(source: &str, mtm: MainThreadMarker) -> objc2::rc::Retained<WKUserScript> {
    unsafe {
        WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
            WKUserScript::alloc(mtm),
            &ns(source),
            WKUserScriptInjectionTime::AtDocumentStart,
            true,
            &WKContentWorld::worldWithName(&ns("atlas"), mtm),
        )
    }
}

pub fn install(content: &WKUserContentController, mtm: MainThreadMarker) {
    unsafe { content.addUserScript(&script(SCRIPT, mtm)) };
}

pub fn sync(app: &App) {
    if !app.session.settings.dark_sites.is_empty() {
        crate::tab::replace_user_script(&STATE, script(&state_js(&app.session.settings.dark_sites), app.mtm));
    }
}

pub fn is_dark(app: &App, url: &str) -> bool {
    let host = host_of(url);
    !host.is_empty() && app.session.settings.dark_sites.iter().any(|h| h == host)
}

pub fn toggle(app: &mut App, win: Id, tab: Id) {
    let Some(url) = app.session.tabs.get(&tab).map(|t| t.url.clone()).filter(|u| u.starts_with("http")) else { return };
    if app.is_private(tab) {
        crate::hud::toast(app, win, "Private tabs can't darken sites");
        return;
    }
    let host = host_of(&url).to_string();
    let on = !is_dark(app, &url);
    let sites = &mut app.session.settings.dark_sites;
    if on {
        sites.push(host.clone());
    } else {
        sites.retain(|h| *h != host);
    }
    let sites = sites.clone();
    app.request_save();
    let js = state_js(&sites);
    crate::tab::replace_user_script(&STATE, script(&js, app.mtm));
    for wv in app.runtime.values().filter_map(|r| r.webview.clone()) {
        crate::tab::eval_in_atlas_world(&wv, &js);
    }
    crate::hud::toast(app, win, &if on { format!("Darkened {host}") } else { format!("{host} back to normal") });
    app.mark_full();
}
