use crate::app::{dispatch, App, Event};
use crate::state::Id;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ptr::NonNull;

struct Switch {
    win: Id,
    tabs: Vec<Id>,
    index: usize,
}

thread_local! {
    static ORDER: RefCell<HashMap<Id, Vec<Id>>> = RefCell::new(HashMap::new());
    static ACTIVE: RefCell<Option<Switch>> = const { RefCell::new(None) };
    static ON: Cell<bool> = const { Cell::new(false) };
    static MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

pub fn init() {
    let block = RcBlock::new(|ev: NonNull<NSEvent>| -> *mut NSEvent {
        let event = unsafe { ev.as_ref() };
        if event.r#type() == objc2_app_kit::NSEventType::KeyDown && event.keyCode() == 48 {
            let flags = event.modifierFlags();
            if flags.contains(NSEventModifierFlags::Control) && !flags.contains(NSEventModifierFlags::Command) {
                let name = if flags.contains(NSEventModifierFlags::Shift) { "mruPrev" } else { "mruNext" };
                dispatch(Event::Command { name: name.into(), arg: Value::from("hold") });
                return std::ptr::null_mut();
            }
            return ev.as_ptr();
        }
        if ON.get() {
            let flags = event.modifierFlags();
            if !flags.contains(NSEventModifierFlags::Control) {
                ON.set(false);
                dispatch(Event::Command { name: "mruCommit".into(), arg: Value::Null });
            }
        }
        ev.as_ptr()
    });
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::FlagsChanged | NSEventMask::KeyDown, &block) };
    MONITOR.with(|m| *m.borrow_mut() = monitor);
}

pub fn on_select(app: &mut App, win: Id, tab: Id) {
    if ACTIVE.with(|a| a.borrow().is_some()) {
        return;
    }
    let tabs = &app.session.tabs;
    ORDER.with(|o| {
        let mut o = o.borrow_mut();
        let list = o.entry(win).or_default();
        list.retain(|t| *t != tab && tabs.contains_key(t));
        list.insert(0, tab);
        list.truncate(64);
    });
}

fn list_for(app: &App, win: Id) -> Vec<Id> {
    let Some(w) = app.window(win) else { return Vec::new() };
    let private = crate::views::private_tabs(app);
    let mut list: Vec<Id> = ORDER.with(|o| o.borrow().get(&win).cloned().unwrap_or_default());
    if let Some(a) = w.active {
        list.retain(|t| *t != a);
        list.insert(0, a);
    }
    let space_order = app.session.space_tab_order(w.space);
    for t in space_order {
        if !list.contains(&t) {
            list.push(t);
        }
    }
    list.retain(|t| app.session.tabs.contains_key(t) && crate::views::window_sees(app, w, *t, &private));
    list.truncate(12);
    list
}

fn tab_info(app: &App, id: Id) -> Value {
    let t = app.session.tabs.get(&id);
    json!({
        "id": id,
        "title": t.map(|t| t.title.clone()).unwrap_or_default(),
        "url": t.map(|t| t.url.clone()).unwrap_or_default(),
        "favicon": t.and_then(|t| t.favicon.clone()),
        "audio": app.runtime.get(&id).is_some_and(|r| r.audio),
    })
}

fn send(app: &App) {
    ACTIVE.with(|a| {
        if let Some(s) = a.borrow().as_ref() {
            let tabs: Vec<Value> = s.tabs.iter().map(|t| tab_info(app, *t)).collect();
            app.send_to(s.win, json!({ "type": "mru", "tabs": tabs, "index": s.index }));
        }
    });
}

fn step(app: &mut App, win: Id, delta: i64, hold: bool) {
    let running = ACTIVE.with(|a| a.borrow().as_ref().map(|s| s.win));
    if running.is_some_and(|w| w != win) {
        finish(app, false);
    }
    if running == Some(win) {
        ACTIVE.with(|a| {
            if let Some(s) = a.borrow_mut().as_mut() {
                let n = s.tabs.len() as i64;
                s.index = ((s.index as i64 + delta).rem_euclid(n)) as usize;
            }
        });
        send(app);
        return;
    }
    let tabs = list_for(app, win);
    if tabs.len() < 2 {
        return;
    }
    let index = if delta > 0 { 1 } else { tabs.len() - 1 };
    let held = hold || NSEvent::modifierFlags_class().contains(NSEventModifierFlags::Control);
    if !held {
        let t = tabs[index];
        app.select_tab(win, t);
        return;
    }
    ACTIVE.with(|a| *a.borrow_mut() = Some(Switch { win, tabs, index }));
    ON.set(true);
    app.set_overlay(win, true);
    send(app);
}

fn finish(app: &mut App, commit: bool) {
    ON.set(false);
    let Some(s) = ACTIVE.with(|a| a.borrow_mut().take()) else { return };
    app.send_to(s.win, json!({ "type": "mru", "tabs": null }));
    app.set_overlay(s.win, false);
    if commit {
        if let Some(t) = s.tabs.get(s.index).copied().filter(|t| app.session.tabs.contains_key(t)) {
            app.select_tab(s.win, t);
        }
    } else if let Some(w) = app.window(s.win) {
        w.focus_content();
    }
}

pub fn on_ui(app: &mut App, _win: Id, t: &str, msg: &Value) -> bool {
    match t {
        "mruPick" => {
            if let Some(i) = msg["index"].as_u64() {
                ACTIVE.with(|a| {
                    if let Some(s) = a.borrow_mut().as_mut() {
                        s.index = (i as usize).min(s.tabs.len().saturating_sub(1));
                    }
                });
            }
            finish(app, true);
        }
        "mruCancel" => finish(app, false),
        _ => return false,
    }
    true
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, arg: &Value) -> bool {
    match name {
        "mruNext" | "mruPrev" => {
            let win = ACTIVE.with(|a| a.borrow().as_ref().map(|s| s.win)).or(win);
            if let Some(w) = win {
                step(app, w, if name == "mruNext" { 1 } else { -1 }, arg == "hold");
            }
        }
        "mruCommit" => finish(app, true),
        _ => return false,
    }
    true
}
