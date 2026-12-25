use crate::app::{dispatch, App, Event};
use crate::menu::{CMD, CTRL, OPT};
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::null_mut;

#[repr(C)]
struct EventTypeSpec {
    class: u32,
    kind: u32,
}

#[repr(C)]
struct HotKeyId {
    signature: u32,
    id: u32,
}

type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(target: *mut c_void, handler: Handler, count: usize, list: *const EventTypeSpec, data: *mut c_void, out: *mut *mut c_void) -> i32;
    fn RegisterEventHotKey(code: u32, mods: u32, id: HotKeyId, target: *mut c_void, options: u32, out: *mut *mut c_void) -> i32;
    fn UnregisterEventHotKey(key: *mut c_void) -> i32;
}

const CMD_KEY: u32 = 1 << 8;
const OPT_KEY: u32 = 1 << 11;
const CTRL_KEY: u32 = 1 << 12;

pub struct Choice {
    pub name: &'static str,
    code: u32,
    mods: u32,
    pub key: &'static str,
    pub menu_mods: u8,
}

pub const CHOICES: &[Choice] = &[
    Choice { name: "ctrl-opt-l", code: 37, mods: CTRL_KEY | OPT_KEY, key: "l", menu_mods: CTRL | OPT },
    Choice { name: "opt-cmd-l", code: 37, mods: OPT_KEY | CMD_KEY, key: "l", menu_mods: OPT | CMD },
    Choice { name: "ctrl-cmd-l", code: 37, mods: CTRL_KEY | CMD_KEY, key: "l", menu_mods: CTRL | CMD },
];

thread_local! {
    static KEY: Cell<*mut c_void> = const { Cell::new(null_mut()) };
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    static OK: Cell<bool> = const { Cell::new(true) };
}

extern "C" fn pressed(_call: *mut c_void, _event: *mut c_void, _data: *mut c_void) -> i32 {
    dispatch(Event::Async(Box::new(crate::views::toggle_little)));
    0
}

pub fn choice(name: &str) -> Option<&'static Choice> {
    CHOICES.iter().find(|c| c.name == name)
}

pub fn ok() -> bool {
    OK.get()
}

pub fn sync(app: &App) {
    let current = choice(&app.session.settings.little_hotkey);
    match current {
        Some(c) => crate::menu::set_key("toggleLittle", c.key, c.menu_mods),
        None => crate::menu::set_key("toggleLittle", "", 0),
    }
    if crate::dev::background() {
        return;
    }
    let old = KEY.replace(null_mut());
    if !old.is_null() {
        unsafe { UnregisterEventHotKey(old) };
    }
    let Some(c) = current else {
        OK.set(true);
        return;
    };
    unsafe {
        let target = GetApplicationEventTarget();
        if !INSTALLED.replace(true) {
            let spec = EventTypeSpec { class: u32::from_be_bytes(*b"keyb"), kind: 5 };
            InstallEventHandler(target, pressed, 1, &spec, null_mut(), null_mut());
        }
        let mut key = null_mut();
        let id = HotKeyId { signature: u32::from_be_bytes(*b"ATLS"), id: 1 };
        let status = RegisterEventHotKey(c.code, c.mods, id, target, 0, &mut key);
        OK.set(status == 0);
        if status == 0 {
            KEY.set(key);
        } else {
            eprintln!("hotkey: {} is taken ({status})", c.name);
        }
    }
}
