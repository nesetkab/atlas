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

fn state_js(settings: &crate::state::Settings) -> String {
    let state = json!({ "sites": settings.dark_sites, "all": settings.darken_all, "exclude": settings.dark_exclude });
    format!("window.__atlasDark && window.__atlasDark({state});")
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
    let s = &app.session.settings;
    if !s.dark_sites.is_empty() || s.darken_all {
        crate::tab::replace_user_script(&STATE, script(&state_js(s), app.mtm));
    }
}

pub fn is_dark(app: &App, url: &str) -> bool {
    let host = host_of(url);
    let s = &app.session.settings;
    !host.is_empty() && (s.dark_sites.iter().any(|h| h == host) || (s.darken_all && !s.dark_exclude.iter().any(|h| h == host)))
}

pub fn push(app: &App) {
    let js = state_js(&app.session.settings);
    crate::tab::replace_user_script(&STATE, script(&js, app.mtm));
    for wv in app.runtime.values().filter_map(|r| r.webview.clone()) {
        crate::tab::eval_in_atlas_world(&wv, &js);
    }
}

pub fn toggle(app: &mut App, win: Id, tab: Id) {
    let Some(url) = app.session.tabs.get(&tab).map(|t| t.url.clone()).filter(|u| u.starts_with("http")) else { return };
    if app.is_private(tab) {
        crate::hud::toast(app, win, "Private tabs can't darken sites");
        return;
    }
    let host = host_of(&url).to_string();
    let on = !is_dark(app, &url);
    let settings = &mut app.session.settings;
    if on {
        settings.dark_exclude.retain(|h| *h != host);
        if !settings.darken_all {
            settings.dark_sites.push(host.clone());
        }
    } else {
        settings.dark_sites.retain(|h| *h != host);
        if settings.darken_all {
            settings.dark_exclude.push(host.clone());
        }
    }
    app.request_save();
    push(app);
    crate::hud::toast(app, win, &if on { format!("Darkened {host}") } else { format!("{host} back to normal") });
    app.mark_full();
}
