use crate::app::App;
use objc2_app_kit::{NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSEvent, NSEventModifierFlags, NSEventType};
use objc2_foundation::{NSObjectProtocol, NSPoint};
use serde_json::Value;

fn post_mouse(app: &App, v: &Value, action: &str) {
    let w = match v["kind"].as_str() {
        Some(kind) => app.windows.iter().rev().find(|w| w.kind.name() == kind),
        None => app.windows.iter().find(|w| w.is_key()).or(app.windows.first()),
    };
    let Some(w) = w else { return };
    let num = w.window.windowNumber();
    let mut flags = NSEventModifierFlags::empty();
    for (key, flag) in [("shift", NSEventModifierFlags::Shift), ("cmd", NSEventModifierFlags::Command), ("alt", NSEventModifierFlags::Option), ("ctrl", NSEventModifierFlags::Control)] {
        if v[key].as_bool().unwrap_or(false) {
            flags |= flag;
        }
    }
    let nsapp = NSApplication::sharedApplication(app.mtm);
    #[allow(deprecated)]
    nsapp.activateIgnoringOtherApps(true);
    w.window.makeKeyAndOrderFront(None);
    if action == "escape" || action == "key" {
        let (chars, code) = if action == "escape" { ("\u{1b}".to_string(), 53) } else { (v["chars"].as_str().unwrap_or("").to_string(), v["code"].as_u64().unwrap_or(0) as u16) };
        for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
            let ev = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind, NSPoint::new(0.0, 0.0), flags, 0.0, num, None, &crate::util::ns(&chars), &crate::util::ns(&chars), false, code,
            );
            if let Some(ev) = ev {
                nsapp.postEvent_atStart(&ev, false);
            }
        }
        return;
    }
    let path: Vec<(f64, f64)> = match v["path"].as_array() {
        Some(p) => p.iter().filter_map(|q| Some((q[0].as_f64()?, q[1].as_f64()?))).collect(),
        None => vec![(v["x"].as_f64().unwrap_or(0.0), v["y"].as_f64().unwrap_or(0.0))],
    };
    let n = path.len();
    for (i, (x, y)) in path.into_iter().enumerate() {
        let p = w.root.convertPoint_toView(NSPoint::new(x, y), None);
        let kinds: &[NSEventType] = if action == "move" {
            &[NSEventType::MouseMoved]
        } else if action == "middle" {
            &[NSEventType::OtherMouseDown, NSEventType::OtherMouseUp]
        } else if action == "right" {
            &[NSEventType::RightMouseDown, NSEventType::RightMouseUp]
        } else if n == 1 {
            &[NSEventType::LeftMouseDown, NSEventType::LeftMouseUp]
        } else if i == 0 {
            &[NSEventType::LeftMouseDown]
        } else if i + 1 == n {
            &[NSEventType::LeftMouseDragged, NSEventType::LeftMouseUp]
        } else {
            &[NSEventType::LeftMouseDragged]
        };
        for k in kinds {
            let ev = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                *k, p, flags, 0.0, num, None, 0, 1, 1.0,
            );
            if let Some(ev) = ev {
                nsapp.postEvent_atStart(&ev, false);
            }
        }
    }
}

fn web_pid(wv: &objc2_web_kit::WKWebView) -> i32 {
    let sel = objc2::sel!(_webProcessIdentifier);
    if !wv.respondsToSelector(sel) {
        return 0;
    }
    unsafe { objc2::msg_send![wv, _webProcessIdentifier] }
}

fn process_map(app: &App) -> String {
    let mut out = String::new();
    for w in &app.windows {
        out += &format!("{} chrome-{}\n", web_pid(&w.chrome), w.id);
    }
    for (id, rt) in &app.runtime {
        if let Some(wv) = &rt.webview {
            out += &format!("{} tab-{id}\n", web_pid(wv));
        }
    }
    out + &crate::bench::report()
}

pub fn background() -> bool {
    std::env::var("ATLAS_BACKGROUND").is_ok()
}

pub fn front(window: &objc2_app_kit::NSWindow) {
    if background() {
        window.orderBack(None);
    } else {
        window.makeKeyAndOrderFront(None);
    }
}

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
            let target = v["kind"].as_str().and_then(|k| app.windows.iter().rev().find(|w| w.kind.name() == k)).or(app.window(w));
            if let Some(bw) = target {
                bw.chrome.eval_js(js);
            }
        } else if let Some(js) = v["tabEval"].as_str() {
            crate::content::dev_eval(app, v["tab"].as_u64().or(app.active_tab(win)), js, v["out"].as_str().map(String::from), v["world"].as_str() == Some("page"));
        } else if let Some(out) = v["windowId"].as_str() {
            let id = match v["kind"].as_str() {
                Some(kind) => app.windows.iter().rev().find(|w| w.kind.name() == kind).map(|w| w.window.windowNumber()).unwrap_or(0),
                None => win.and_then(|w| app.window(w)).map(|w| w.window.windowNumber()).unwrap_or(0),
            };
            let _ = std::fs::write(out, id.to_string());
        } else if let Some(action) = v["mouse"].as_str() {
            post_mouse(app, &v, action);
        } else if let Some(out) = v["pids"].as_str() {
            let _ = std::fs::write(out, process_map(app));
        } else if let Some(mode) = v["appearance"].as_str() {
            let name = match mode {
                "light" => Some(unsafe { NSAppearanceNameAqua }),
                "dark" => Some(unsafe { NSAppearanceNameDarkAqua }),
                _ => None,
            };
            NSApplication::sharedApplication(app.mtm).setAppearance(name.and_then(NSAppearance::appearanceNamed).as_deref());
        } else if let Some(out) = v["lights"].as_str() {
            let rows: Vec<Value> = app.windows.iter().map(|w| w.lights_debug()).collect();
            let _ = std::fs::write(out, Value::Array(rows).to_string());
        } else if v.get("pdf").is_some() {
            crate::pdfedit::dev(app, &v);
        } else if let Some(out) = v["dumpState"].as_str() {
            let _ = std::fs::write(out, serde_json::to_string_pretty(&app.session).unwrap_or_default());
        }
    }
}
