use crate::app::{dispatch, App, Event};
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
    dispatch(Event::Async(Box::new(move |app: &mut App| {
        app.hibernate_background();
        relieve();
        eprintln!("memory pressure {}: hibernated background tabs", if level & CRITICAL != 0 { "critical" } else { "warn" });
    })));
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
