use crate::app::App;
use serde_json::Value;

pub fn poll(app: &mut App) {
    let Ok(path) = std::env::var("ATLAS_DEV") else { return };
    let Ok(text) = std::fs::read_to_string(&path) else { return };
    if text.trim().is_empty() {
        return;
    }
    let _ = std::fs::write(&path, "");
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            eprintln!("dev: bad line {line}");
            continue;
        };
        let win = app.windows.iter().find(|w| w.is_key()).or(app.windows.first()).map(|w| w.id);
        if let Some(name) = v["cmd"].as_str() {
            app.command(win, name, &v["arg"]);
        } else if let (Some(url), Some(w)) = (v["open"].as_str(), win) {
            let url = app.resolve(url);
            app.open_in_new_tab(w, &url, true);
        } else if let (Some(msg), Some(w)) = (v.get("ui"), win) {
            app.dev_ui(w, msg.clone());
        } else if let (Some(js), Some(w)) = (v["chromeEval"].as_str(), win) {
            if let Some(bw) = app.window(w) {
                bw.chrome.eval_js(js);
            }
        } else if let Some(js) = v["tabEval"].as_str() {
            crate::content::dev_eval(app, v["tab"].as_u64().or(app.active_tab(win)), js, v["out"].as_str().map(String::from), v["world"].as_str() == Some("page"));
        } else if let Some(out) = v["windowId"].as_str() {
            let id = win.and_then(|w| app.window(w)).map(|w| w.window.windowNumber()).unwrap_or(0);
            let _ = std::fs::write(out, id.to_string());
        } else if let Some(out) = v["dumpState"].as_str() {
            let _ = std::fs::write(out, serde_json::to_string_pretty(&app.session).unwrap_or_default());
        }
    }
}
