#![allow(deprecated)]

use crate::app::{dispatch, App, Event};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, NSObject, NSObjectProtocol};
use objc2::{msg_send, sel, ClassType, MainThreadMarker, MainThreadOnly};
use objc2_web_kit::WKProcessPool;
use std::ffi::c_void;

const WARN: usize = 0x2;
const CRITICAL: usize = 0x4;

#[repr(C)]
struct Opaque {
    _p: [u8; 0],
}

unsafe extern "C" {
    static _dispatch_source_type_memorypressure: Opaque;
    static _dispatch_main_q: Opaque;
    fn dispatch_source_create(kind: *const Opaque, handle: usize, mask: usize, queue: *const Opaque) -> *mut c_void;
    fn dispatch_source_set_event_handler_f(source: *mut c_void, handler: extern "C" fn(*mut c_void));
    fn dispatch_set_context(object: *mut c_void, context: *mut c_void);
    fn dispatch_source_get_data(source: *mut c_void) -> usize;
    fn dispatch_resume(object: *mut c_void);
    fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
}

extern "C" fn on_pressure(source: *mut c_void) {
    let level = unsafe { dispatch_source_get_data(source) };
    if level & (WARN | CRITICAL) == 0 {
        return;
    }
    let critical = level & CRITICAL != 0;
    dispatch(Event::Async(Box::new(move |app: &mut App| respond(app, critical, None))));
}

pub fn respond(app: &mut App, critical: bool, idle: Option<u64>) {
    let (wait, keep) = if critical { (120, 3) } else { (600, 6) };
    let n = app.hibernate_idle(std::time::Duration::from_secs(idle.unwrap_or(wait)), keep, !critical);
    relieve();
    eprintln!("memory pressure {}: hibernated {n} idle tabs", if critical { "critical" } else { "warn" });
    let quiet = LAST_NOTE.with(|l| l.get().is_some_and(|t: std::time::Instant| t.elapsed().as_secs() < 600));
    if n > 0 && !quiet {
        LAST_NOTE.with(|l| l.set(Some(std::time::Instant::now())));
        if let Some(win) = app.target_window() {
            let text = if n == 1 { "Your Mac is low on memory, so Atlas put 1 tab to sleep".to_string() } else { format!("Your Mac is low on memory, so Atlas put {n} tabs to sleep") };
            crate::hud::toast_for(app, win, &text, 3.5);
        }
    }
}

thread_local! {
    static LAST_NOTE: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

pub fn watch() {
    unsafe {
        let source = dispatch_source_create(&_dispatch_source_type_memorypressure, 0, WARN | CRITICAL, &_dispatch_main_q);
        if source.is_null() {
            return;
        }
        dispatch_set_context(source, source);
        dispatch_source_set_event_handler_f(source, on_pressure);
        dispatch_resume(source);
    }
}

pub fn relieve() {
    unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
}

thread_local! {
    static POOL: std::cell::OnceCell<Retained<WKProcessPool>> = const { std::cell::OnceCell::new() };
}

pub fn process_pool(mtm: MainThreadMarker) -> Retained<WKProcessPool> {
    POOL.with(|p| p.get_or_init(|| build_pool(mtm)).clone())
}

fn build_pool(mtm: MainThreadMarker) -> Retained<WKProcessPool> {
    let Some(cls) = AnyClass::get(c"_WKProcessPoolConfiguration") else { return unsafe { WKProcessPool::new(mtm) } };
    let config: Retained<NSObject> = unsafe { msg_send![cls, new] };
    unsafe {
        if config.respondsToSelector(sel!(setPrewarmsProcessesAutomatically:)) {
            let _: () = msg_send![&*config, setPrewarmsProcessesAutomatically: false];
        }
        if config.respondsToSelector(sel!(setUsesWebProcessCache:)) {
            let _: () = msg_send![&*config, setUsesWebProcessCache: false];
        }
        if config.respondsToSelector(sel!(setSuspendsWebProcessesAggressivelyOnMemoryPressure:)) {
            let _: () = msg_send![&*config, setSuspendsWebProcessesAggressivelyOnMemoryPressure: true];
        }
        let alloc = WKProcessPool::alloc(mtm);
        if WKProcessPool::class().responds_to(sel!(_initWithConfiguration:)) {
            msg_send![alloc, _initWithConfiguration: &*config]
        } else {
            msg_send![alloc, init]
        }
    }
}
