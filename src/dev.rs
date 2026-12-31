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
    if !background() {
        #[allow(deprecated)]
        nsapp.activateIgnoringOtherApps(true);
        w.window.makeKeyAndOrderFront(None);
    }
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

fn find_button(view: &objc2_app_kit::NSView, title: &str) -> Option<objc2::rc::Retained<objc2_app_kit::NSButton>> {
    for sub in view.subviews().to_vec() {
        if let Some(b) = sub.downcast_ref::<objc2_app_kit::NSButton>() {
            if b.title().to_string() == title {
                return Some(objc2::Message::retain(b));
            }
        }
        if let Some(found) = find_button(&sub, title) {
            return Some(found);
        }
    }
    None
}

fn press_sheet_button(app: &App, title: &str) {
    for w in &app.windows {
        let Some(sheet) = w.window.attachedSheet() else { continue };
        if let Some(b) = sheet.contentView().and_then(|v| find_button(&v, title)) {
            unsafe { b.performClick(None) };
            return;
        }
    }
    eprintln!("dev: no sheet button {title}");
}

fn key_equivalent(app: &App, key: &str, shift: bool) {
    let Some(w) = app.windows.iter().find(|w| w.is_key()).or(app.windows.first()) else { return };
    let mut flags = NSEventModifierFlags::Command;
    if shift {
        flags |= NSEventModifierFlags::Shift;
    }
    let chars = crate::util::ns(key);
    let Some(ev) = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown, NSPoint::new(0.0, 0.0), flags, 0.0, w.window.windowNumber(), None, &chars, &chars, false, 0,
    ) else {
        return;
    };
    let handled = w.window.performKeyEquivalent(&ev) || NSApplication::sharedApplication(app.mtm).mainMenu().is_some_and(|m| m.performKeyEquivalent(&ev));
    eprintln!("dev: keyEquiv {key} handled={handled}");
}

pub fn background() -> bool {
    std::env::var("ATLAS_BACKGROUND").is_ok()
}

pub fn pasteboard() -> objc2::rc::Retained<objc2_app_kit::NSPasteboard> {
    if background() {
        objc2_app_kit::NSPasteboard::pasteboardWithName(&crate::util::ns("dev.atlas.test"))
    } else {
        objc2_app_kit::NSPasteboard::generalPasteboard()
    }
}

thread_local! {
    static SHOOTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn hide(window: &objc2_app_kit::NSWindow) {
    window.setLevel(-2147483624);
    window.setAlphaValue(0.0);
    window.setIgnoresMouseEvents(true);
    if !window.isSheet() && window.parentWindow().is_none() {
        window.setFrameOrigin(NSPoint::new(-20000.0, -20000.0));
    }
}

pub fn park(window: &objc2_app_kit::NSWindow) {
    if background() {
        hide(window);
    }
}

fn hide_all(app: &App) {
    for w in NSApplication::sharedApplication(app.mtm).windows().iter() {
        if w.alphaValue() > 0.0 {
            hide(&w);
        }
    }
}

fn shot(app: &App, v: &Value, out: &str) {
    let w = match v["kind"].as_str() {
        Some(kind) => app.windows.iter().rev().find(|w| w.kind.name() == kind),
        None => app.windows.iter().find(|w| w.is_key()).or(app.windows.first()),
    };
    let Some(w) = w else { return };
    let num = w.window.windowNumber().to_string();
    if background() {
        SHOOTING.with(|s| s.set(true));
        for win in NSApplication::sharedApplication(app.mtm).windows().iter() {
            win.setAlphaValue(1.0);
        }
    }
    let out = out.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(900));
        let _ = std::process::Command::new("screencapture").args(["-x", "-o", "-l", &num, &out]).status();
        crate::search::on_main(Box::new(|| {
            crate::app::dispatch(crate::app::Event::Async(Box::new(|app| {
                SHOOTING.with(|s| s.set(false));
                if background() {
                    hide_all(app);
                }
            })))
        }));
    });
}

pub fn front(window: &objc2_app_kit::NSWindow) {
    if background() {
        hide(window);
        window.orderBack(None);
    } else {
        window.makeKeyAndOrderFront(None);
    }
}

pub fn poll(app: &mut App) {
    let Ok(path) = std::env::var("ATLAS_DEV") else { return };
    if background() && !SHOOTING.with(|s| s.get()) {
        hide_all(app);
    }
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
        } else if let Some(level) = v["pressure"].as_str() {
            crate::memory::respond(app, level == "critical", v["idle"].as_u64());
        } else if let (Some(choice), Some(w)) = (v["promptChoice"].as_u64(), win) {
            crate::prompt::finish(app, w, Some(choice as usize));
        } else if let Some(js) = v["tabEval"].as_str() {
            crate::content::dev_eval(app, v["tab"].as_u64().or(app.active_tab(win)), js, v["out"].as_str().map(String::from), v["world"].as_str() == Some("page"));
        } else if let Some(out) = v["windowId"].as_str() {
            let id = match v["kind"].as_str() {
                Some(kind) => app.windows.iter().rev().find(|w| w.kind.name() == kind).map(|w| w.window.windowNumber()).unwrap_or(0),
                None => win.and_then(|w| app.window(w)).map(|w| w.window.windowNumber()).unwrap_or(0),
            };
            let _ = std::fs::write(out, id.to_string());
        } else if v["quit"].as_bool() == Some(true) {
            crate::quit::quit(app.mtm);
        } else if let Some(out) = v["webPid"].as_str() {
            let tab = app.active_tab(app.target_window());
            if let Some(wv) = tab.and_then(|t| app.runtime.get(&t)).and_then(|rt| rt.webview.clone()) {
                if wv.respondsToSelector(objc2::sel!(_webProcessIdentifier)) {
                    let pid: i32 = unsafe { objc2::msg_send![&*wv, _webProcessIdentifier] };
                    let _ = std::fs::write(out, pid.to_string());
                }
            }
        } else if let Some(out) = v["floatSnap"].as_str() {
            crate::floatplayer::dev_snapshot(out.to_string());
        } else if let Some(out) = v["shot"].as_str() {
            shot(app, &v, out);
        } else if let Some(out) = v["hit"].as_str() {
            if let Some(w) = app.windows.first() {
                let p = w.root.convertPoint_toView(NSPoint::new(v["x"].as_f64().unwrap_or(0.0), v["y"].as_f64().unwrap_or(0.0)), None);
                let frame = w.window.contentView().and_then(|c| unsafe { c.superview() });
                let hit = frame.and_then(|f| f.hitTest(f.convertPoint_fromView(p, None)));
                let name = hit.map(|h| h.class().name().to_string_lossy().to_string()).unwrap_or_default();
                let _ = std::fs::write(out, name);
            }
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
        } else if let Some(key) = v["keyEquiv"].as_str() {
            key_equivalent(app, key, v["shift"].as_bool().unwrap_or(false));
        } else if let Some(action) = v["sendAction"].as_str() {
            if let Some(r) = app.windows.iter().find(|w| w.is_key()).or(app.windows.first()).and_then(|w| w.window.firstResponder()) {
                let sel = objc2::runtime::Sel::register(&std::ffi::CString::new(action).unwrap_or_default());
                eprintln!("dev: sendAction {action} handled={}", unsafe { r.tryToPerform_with(sel, None) });
            }
        } else if let Some(title) = v["sheet"].as_str() {
            press_sheet_button(app, title);
        } else if v.get("pdf").is_some() {
            crate::pdfedit::dev(app, &v);
        } else if let Some(out) = v["dumpState"].as_str() {
            let _ = std::fs::write(out, serde_json::to_string_pretty(&app.session).unwrap_or_default());
        } else if let Some(out) = v["savePage"].as_str() {
            if let (Some(t), Some(w)) = (app.active_tab(win), win) {
                crate::savepage::dev_export(app, t, v["format"].as_u64().unwrap_or(0) as usize, out.into(), w);
            }
        } else if let Some(mode) = v["menuOpen"].as_str() {
            use crate::ctxmenu::OpenIn;
            let mode = match mode { "window" => OpenIn::Window, "split" => OpenIn::Split, "little" => OpenIn::Little, "private" => OpenIn::Private, _ => OpenIn::Tab };
            crate::ctxmenu::set_pending(mode);
        } else if v["extUpdates"].as_bool() == Some(true) {
            crate::extensions::install::check_updates();
        } else if let Some(list) = v["openUrls"].as_array() {
            let urls: Vec<String> = list.iter().filter_map(|u| u.as_str().map(String::from)).collect();
            crate::app::dispatch(crate::app::Event::OpenUrls(urls));
        } else if let Some(out) = v["tabMenu"].as_str() {
            if let Some(t) = v["tab"].as_u64().or(app.active_tab(win)) {
                let _ = std::fs::write(out, crate::sidebar::dev_tab_menu(app, t).to_string());
            }
        } else if let Some(out) = v["menus"].as_str() {
            let _ = std::fs::write(out, crate::menu::dump(app.mtm).to_string());
        } else if let Some(out) = v["windows"].as_str() {
            let list: Vec<_> = app.windows.iter().map(|w| serde_json::json!({ "id": w.id, "kind": w.kind.name(), "visible": w.window.isVisible(), "mini": w.window.isMiniaturized() })).collect();
            let _ = std::fs::write(out, serde_json::to_string(&list).unwrap_or_default());
        }
    }
}
