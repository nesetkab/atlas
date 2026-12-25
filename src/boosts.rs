use crate::app::App;
use crate::state::Id;
use crate::util::{data_dir, host_of, now_ms, ns};
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_web_kit::{WKContentWorld, WKUserScript, WKUserScriptInjectionTime};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;

const ZAP_JS: &str = include_str!("ui/zap.js");

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Boost {
    pub host: String,
    pub enabled: bool,
    pub css: String,
    pub js: String,
    pub font: String,
    pub color: String,
    pub zaps: Vec<String>,
    pub created: u64,
    pub updated: u64,
}

thread_local! {
    static BOOSTS: RefCell<Vec<Boost>> = const { RefCell::new(Vec::new()) };
    static SCRIPTS: RefCell<Vec<Retained<WKUserScript>>> = const { RefCell::new(Vec::new()) };
    static ZAPPING: RefCell<Option<Id>> = const { RefCell::new(None) };
}

fn path() -> std::path::PathBuf {
    data_dir().join("boosts.json")
}

pub fn init() {
    let mut list: Vec<Boost> = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    for b in &mut list {
        b.host = site_of(&b.host).to_string();
    }
    BOOSTS.with(|b| *b.borrow_mut() = list);
    install_scripts();
}

pub fn all() -> Vec<Boost> {
    BOOSTS.with(|b| b.borrow().clone())
}

pub fn get(host: &str) -> Option<Boost> {
    BOOSTS.with(|b| b.borrow().iter().find(|x| x.host == host).cloned())
}

fn save() {
    let list = all();
    let target = path();
    std::thread::spawn(move || {
        if let Ok(bytes) = serde_json::to_vec_pretty(&list) {
            let tmp = target.with_extension("json.tmp");
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &target);
            }
        }
    });
}

fn font_family(font: &str) -> Option<String> {
    Some(match font {
        "" => return None,
        "serif" => "ui-serif, \"New York\", Georgia, serif".into(),
        "sans" => "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", system-ui, sans-serif".into(),
        "mono" => "ui-monospace, \"SF Mono\", Menlo, monospace".into(),
        "rounded" => "ui-rounded, \"SF Pro Rounded\", -apple-system, sans-serif".into(),
        other => format!("\"{}\"", other.replace(['"', '\\', ';', '{', '}'], "")),
    })
}

pub fn css_for(b: &Boost) -> String {
    let mut out = String::new();
    if let Some(f) = font_family(&b.font) {
        out.push_str(&format!(
            "body, body :not(pre):not(code):not(kbd):not(samp):not(i):not(svg):not(svg *):not([class*=\"icon\"]):not([class*=\"Icon\"]):not([class*=\"material\"]) {{ font-family: {f} !important; }}\n"
        ));
    }
    match b.color.as_str() {
        "dark" => out.push_str(
            "html { filter: invert(1) hue-rotate(180deg) !important; background: #fff !important; }\nimg, video, picture, canvas, iframe, embed, object, svg image, [style*=\"background-image\"] { filter: invert(1) hue-rotate(180deg) !important; }\n",
        ),
        "sepia" => out.push_str("html { filter: sepia(0.45) saturate(0.9) brightness(0.97) !important; }\n"),
        "mono" => out.push_str("html { filter: grayscale(1) !important; }\n"),
        "dim" => out.push_str("html { filter: brightness(0.86) contrast(0.96) !important; }\n"),
        _ => {}
    }
    for z in &b.zaps {
        out.push_str(&format!("{z} {{ display: none !important; }}\n"));
    }
    out.push_str(&b.css);
    out
}

fn css_script() -> String {
    let map: serde_json::Map<String, Value> = all().iter().filter(|b| b.enabled).map(|b| (b.host.clone(), Value::from(css_for(b)))).collect();
    let data = Value::Object(map).to_string().replace("</", "<\\/");
    format!(
        r#"(() => {{
  if (window.top !== window) return;
  const B = {data};
  const h = location.hostname.replace(/^www\./, '');
  let css = '';
  for (const k in B) if (h === k || h.endsWith('.' + k)) {{ css = B[k]; break; }}
  let el = document.getElementById('atlas-boost-style');
  if (!css) {{ if (el) el.remove(); return; }}
  if (!el) {{
    el = document.createElement('style');
    el.id = 'atlas-boost-style';
    const keep = () => {{ if (el.isConnected && el !== document.documentElement.lastElementChild) document.documentElement.appendChild(el); }};
    document.addEventListener('DOMContentLoaded', keep, {{ once: true }});
    addEventListener('load', keep, {{ once: true }});
  }}
  el.textContent = css;
  if (!el.isConnected) document.documentElement.appendChild(el);
}})();"#
    )
}

fn js_script(b: &Boost) -> String {
    let host = Value::from(b.host.clone()).to_string();
    format!(
        "(() => {{\n  if (window.top !== window) return;\n  const h = location.hostname.replace(/^www\\./, '');\n  const k = {host};\n  if (h !== k && !h.endsWith('.' + k)) return;\n  try {{\n{}\n  }} catch (e) {{ console.error('[Atlas Boost]', e); }}\n}})();",
        b.js
    )
}

fn install_scripts() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let content = crate::tab::user_content();
    let old: Vec<Retained<WKUserScript>> = SCRIPTS.with(|s| std::mem::take(&mut *s.borrow_mut()));
    let can_remove = content.respondsToSelector(sel!(_removeUserScript:));
    for s in &old {
        if can_remove {
            let _: () = unsafe { msg_send![&*content, _removeUserScript: &**s] };
        }
    }
    let mut fresh = Vec::new();
    unsafe {
        let atlas = WKContentWorld::worldWithName(&ns("atlas"), mtm);
        let page = WKContentWorld::pageWorld(mtm);
        let css = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
            WKUserScript::alloc(mtm),
            &ns(&css_script()),
            WKUserScriptInjectionTime::AtDocumentStart,
            true,
            &atlas,
        );
        content.addUserScript(&css);
        fresh.push(css);
        for b in all().iter().filter(|b| b.enabled && !b.js.trim().is_empty()) {
            let js = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                WKUserScript::alloc(mtm),
                &ns(&js_script(b)),
                WKUserScriptInjectionTime::AtDocumentEnd,
                true,
                &page,
            );
            content.addUserScript(&js);
            fresh.push(js);
        }
    }
    SCRIPTS.with(|s| *s.borrow_mut() = fresh);
}

fn apply_live(app: &App) {
    let src = css_script();
    for rt in app.runtime.values() {
        if let Some(wv) = &rt.webview {
            crate::tab::eval_in_atlas_world(wv, &src);
        }
    }
}

fn run_js_live(app: &App, b: &Boost) {
    if !b.enabled || b.js.trim().is_empty() {
        return;
    }
    let src = js_script(b);
    for (id, rt) in &app.runtime {
        let matches = app.session.tabs.get(id).is_some_and(|t| host_matches(site_of(&t.url), &b.host));
        if let (true, Some(wv)) = (matches, &rt.webview) {
            crate::tab::eval(wv, &src);
        }
    }
}

fn site_of(url: &str) -> &str {
    let h = host_of(url);
    match h.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|c| c.is_ascii_digit()) && (!name.contains(':') || name.ends_with(']')) => name,
        _ => h,
    }
}

pub fn host_matches(h: &str, host: &str) -> bool {
    !host.is_empty() && (h == host || h.ends_with(&format!(".{host}")))
}

pub fn boost_for_url(url: &str) -> Option<Boost> {
    let h = site_of(url);
    BOOSTS.with(|b| b.borrow().iter().find(|x| host_matches(h, &x.host)).cloned())
}

fn changed(app: &App) {
    save();
    install_scripts();
    apply_live(app);
    push(app);
}

fn update(app: &App, host: &str, f: impl FnOnce(&mut Boost)) -> Option<Boost> {
    let after = BOOSTS.with(|b| {
        let mut list = b.borrow_mut();
        let idx = match list.iter().position(|x| x.host == host) {
            Some(i) => i,
            None => {
                let now = now_ms();
                list.push(Boost { host: host.to_string(), enabled: true, created: now, ..Default::default() });
                list.len() - 1
            }
        };
        f(&mut list[idx]);
        list[idx].updated = now_ms();
        list[idx].clone()
    });
    changed(app);
    Some(after)
}

fn remove(app: &App, host: &str) {
    BOOSTS.with(|b| b.borrow_mut().retain(|x| x.host != host));
    changed(app);
}

fn site_host(app: &App, tab: Option<Id>) -> Option<String> {
    let url = tab.and_then(|t| app.session.tabs.get(&t)).map(|t| t.url.clone())?;
    if !url.starts_with("http") {
        return None;
    }
    let h = site_of(&url).to_string();
    (!h.is_empty()).then_some(h)
}

fn editor_payload(app: &App, win: Id) -> Value {
    let tab = app.active_tab(Some(win));
    let host = site_host(app, tab);
    let url = tab.and_then(|t| app.session.tabs.get(&t)).map(|t| t.url.clone()).unwrap_or_default();
    let boost = host.as_deref().map(|h| boost_for_url(&url).unwrap_or(Boost { host: h.to_string(), ..Default::default() }));
    json!({ "type": "boost", "host": host, "boost": boost, "favicon": tab.and_then(|t| app.session.tabs.get(&t)).and_then(|t| t.favicon.clone()) })
}

fn push(app: &App) {
    let list = all();
    for w in &app.windows {
        if w.ready {
            let tab = app.active_tab(Some(w.id));
            let url = tab.and_then(|t| app.session.tabs.get(&t)).map(|t| t.url.clone()).unwrap_or_default();
            let cur = boost_for_url(&url);
            w.chrome.send(&json!({ "type": "boostState", "boost": cur, "count": list.len() }).to_string());
        }
    }
    crate::pages::broadcast(app, "atlas://boosts", json!({ "type": "boosts", "boosts": list }));
}

fn toast(app: &App, win: Id, text: &str) {
    app.send_to(win, json!({ "type": "toast", "text": text }));
}

pub fn on_ui(app: &mut App, win: Id, t: &str, msg: &Value) -> bool {
    match t {
        "boostSet" => {
            let Some(host) = msg["host"].as_str().map(str::to_string) else { return true };
            let patch = msg["patch"].clone();
            update(app, &host, |b| {
                if let Some(v) = patch["enabled"].as_bool() {
                    b.enabled = v;
                }
                if let Some(v) = patch["css"].as_str() {
                    b.css = v.to_string();
                }
                if let Some(v) = patch["js"].as_str() {
                    b.js = v.to_string();
                }
                if let Some(v) = patch["font"].as_str() {
                    b.font = v.to_string();
                }
                if let Some(v) = patch["color"].as_str() {
                    b.color = v.to_string();
                }
                if let Ok(v) = serde_json::from_value::<Vec<String>>(patch["zaps"].clone()) {
                    b.zaps = v;
                }
            });
        }
        "boostRunJs" => {
            if let Some(b) = msg["host"].as_str().and_then(get) {
                run_js_live(app, &b);
            }
        }
        "boostDelete" => {
            if let Some(host) = msg["host"].as_str() {
                remove(app, host);
                toast(app, win, "Boost deleted");
            }
        }
        "boostZap" => {
            zap(app, win);
        }
        "boostOpenList" => {
            crate::pages::open_page(app, win, "atlas://boosts");
        }
        _ => return false,
    }
    true
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, _arg: &Value) -> bool {
    let Some(win) = win else { return false };
    let active = app.active_tab(Some(win));
    match name {
        "newBoost" | "editBoost" => match site_host(app, active) {
            Some(_) => {
                app.set_overlay(win, true);
                app.send_to(win, editor_payload(app, win));
            }
            None => toast(app, win, "Boosts work on websites only"),
        },
        "toggleBoost" => {
            let url = active.and_then(|t| app.session.tabs.get(&t)).map(|t| t.url.clone()).unwrap_or_default();
            match boost_for_url(&url) {
                Some(b) => {
                    let on = !b.enabled;
                    update(app, &b.host, |x| x.enabled = on);
                    if !b.js.trim().is_empty() {
                        if let Some(wv) = active.and_then(|t| app.runtime.get(&t)).and_then(|r| r.webview.clone()) {
                            unsafe { wv.reload() };
                        }
                    }
                    toast(app, win, &format!("Boost {} for {}", if on { "on" } else { "off" }, b.host));
                }
                None => toast(app, win, "No Boost for this site"),
            }
        }
        "zap" => zap(app, win),
        "unzap" => {
            let url = active.and_then(|t| app.session.tabs.get(&t)).map(|t| t.url.clone()).unwrap_or_default();
            match boost_for_url(&url).filter(|b| !b.zaps.is_empty()) {
                Some(b) => {
                    update(app, &b.host, |x| {
                        x.zaps.pop();
                    });
                    if let Some(wv) = active.and_then(|t| app.runtime.get(&t)).and_then(|r| r.webview.clone()) {
                        crate::tab::eval_in_atlas_world(&wv, "window.__atlasZapUndo && __atlasZapUndo()");
                    }
                    toast(app, win, "Restored last zapped element");
                }
                None => toast(app, win, "Nothing to restore"),
            }
        }
        "boosts" => crate::pages::open_page(app, win, "atlas://boosts"),
        _ => return false,
    }
    true
}

fn zap(app: &mut App, win: Id) {
    let active = app.active_tab(Some(win));
    let (Some(tab), Some(_)) = (active, site_host(app, active)) else {
        toast(app, win, "Zap works on websites only");
        return;
    };
    let Some(wv) = app.runtime.get(&tab).and_then(|r| r.webview.clone()) else { return };
    app.set_overlay(win, false);
    app.send_to(win, json!({ "type": "boostClose" }));
    if let Some(w) = app.window(win) {
        w.window.makeFirstResponder(Some(&wv));
    }
    ZAPPING.with(|z| *z.borrow_mut() = Some(tab));
    crate::tab::eval_in_atlas_world(&wv, ZAP_JS);
}

pub fn on_tab_message(app: &mut App, tab: Id, msg: &Value) {
    let url = app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
    let win = app.windows.iter().find(|w| w.visible_tabs().contains(&tab)).map(|w| w.id);
    match msg["kind"].as_str().unwrap_or("") {
        "zapStart" => {
            if let Some(w) = win {
                toast(app, w, "Click elements to zap them. Esc when done");
            }
        }
        "zap" => {
            let Some(sel) = msg["sel"].as_str().map(str::to_string) else { return };
            let host = boost_for_url(&url).map(|b| b.host).unwrap_or_else(|| site_of(&url).to_string());
            if host.is_empty() {
                return;
            }
            update(app, &host, |b| {
                b.enabled = true;
                if !b.zaps.contains(&sel) {
                    b.zaps.push(sel);
                }
            });
        }
        "unzap" => {
            let Some(sel) = msg["sel"].as_str() else { return };
            if let Some(b) = boost_for_url(&url) {
                update(app, &b.host, |x| x.zaps.retain(|z| z != sel));
            }
        }
        "zapEnd" => {
            ZAPPING.with(|z| *z.borrow_mut() = None);
            let n = boost_for_url(&url).map(|b| b.zaps.len()).unwrap_or(0);
            if let Some(w) = win {
                if n > 0 {
                    toast(app, w, &format!("{n} element{} hidden on this site", if n == 1 { "" } else { "s" }));
                }
            }
        }
        _ => crate::minip::on_tab_message(app, tab, msg),
    }
}

pub fn page_op(app: &mut App, op: &str, p: &Value) {
    match op {
        "set" => {
            let msg = json!({ "host": p["host"], "patch": p["patch"] });
            if let Some(win) = app.windows.first().map(|w| w.id) {
                on_ui(app, win, "boostSet", &msg);
            }
        }
        "delete" => {
            if let Some(host) = p["host"].as_str() {
                remove(app, host);
            }
        }
        "create" => {
            let raw = p["host"].as_str().unwrap_or("").trim().to_lowercase();
            let host = site_of(&raw).to_string();
            if !host.contains('.') {
                return;
            }
            update(app, &host, |b| b.enabled = true);
        }
        _ => {}
    }
    push(app);
}

#[cfg(test)]
mod tests {
    use super::site_of;

    #[test]
    fn site_drops_port() {
        assert_eq!(site_of("http://127.0.0.1:8765/a"), "127.0.0.1");
        assert_eq!(site_of("https://www.example.com/x"), "example.com");
        assert_eq!(site_of("http://[::1]:3000/"), "[::1]");
        assert_eq!(site_of("localhost:3000"), "localhost");
    }
}
