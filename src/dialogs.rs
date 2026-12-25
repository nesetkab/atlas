use crate::util::ns;
use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2::{MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSModalResponse, NSModalResponseOK, NSOpenPanel, NSTextField};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString, NSURL};
use objc2_web_kit::*;

fn host_label(frame: &WKFrameInfo) -> String {
    unsafe {
        let origin = frame.securityOrigin();
        let host = origin.host().to_string();
        if host.is_empty() { "This page".into() } else { host }
    }
}

fn make_alert(mtm: MainThreadMarker, title: &str, body: &str) -> Retained<NSAlert> {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&ns(title));
    alert.setInformativeText(&ns(body));
    alert
}

pub fn host_window(webview: &WKWebView) -> Option<Retained<objc2_app_kit::NSWindow>> {
    let mtm = MainThreadMarker::new().unwrap();
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    webview
        .window()
        .or_else(|| app.keyWindow())
        .or_else(|| app.mainWindow())
        .or_else(|| app.windows().iter().find(|w| w.isVisible() && w.attachedSheet().is_none()))
}

fn present(webview: &WKWebView, alert: &NSAlert, done: impl Fn(NSModalResponse) + 'static) {
    match host_window(webview) {
        Some(window) => {
            let block = RcBlock::new(done);
            alert.beginSheetModalForWindow_completionHandler(&window, Some(&block));
        }
        None => done(alert.runModal()),
    }
}

pub fn alert(webview: &WKWebView, message: &NSString, frame: &WKFrameInfo, handler: &DynBlock<dyn Fn()>) {
    let mtm = MainThreadMarker::new().unwrap();
    let alert = make_alert(mtm, &format!("{} says", host_label(frame)), &message.to_string());
    alert.addButtonWithTitle(&ns("OK"));
    let handler = handler.copy();
    present(webview, &alert, move |_| handler.call(()));
}

pub fn confirm(webview: &WKWebView, message: &NSString, frame: &WKFrameInfo, handler: &DynBlock<dyn Fn(Bool)>) {
    let mtm = MainThreadMarker::new().unwrap();
    let alert = make_alert(mtm, &format!("{} says", host_label(frame)), &message.to_string());
    alert.addButtonWithTitle(&ns("OK"));
    alert.addButtonWithTitle(&ns("Cancel"));
    let handler = handler.copy();
    present(webview, &alert, move |r| handler.call((Bool::new(r == NSAlertFirstButtonReturn),)));
}

pub fn prompt(webview: &WKWebView, prompt: &NSString, default: Option<&NSString>, frame: &WKFrameInfo, handler: &DynBlock<dyn Fn(*mut NSString)>) {
    let mtm = MainThreadMarker::new().unwrap();
    let alert = make_alert(mtm, &format!("{} says", host_label(frame)), &prompt.to_string());
    alert.addButtonWithTitle(&ns("OK"));
    alert.addButtonWithTitle(&ns("Cancel"));
    let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(280.0, 24.0)));
    if let Some(d) = default {
        field.setStringValue(d);
    }
    alert.setAccessoryView(Some(&field));
    let handler = handler.copy();
    present(webview, &alert, move |r| {
        if r == NSAlertFirstButtonReturn {
            let value = field.stringValue();
            handler.call((Retained::as_ptr(&value) as *mut NSString,));
        } else {
            handler.call((std::ptr::null_mut(),));
        }
    });
}

pub fn open_panel(webview: &WKWebView, params: &WKOpenPanelParameters, handler: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>) {
    let mtm = MainThreadMarker::new().unwrap();
    let panel = NSOpenPanel::openPanel(mtm);
    unsafe {
        panel.setAllowsMultipleSelection(params.allowsMultipleSelection());
        panel.setCanChooseDirectories(params.allowsDirectories());
    }
    panel.setCanChooseFiles(true);
    let handler = handler.copy();
    let p = panel.clone();
    let done = RcBlock::new(move |r: NSModalResponse| {
        if r == NSModalResponseOK {
            let urls = p.URLs();
            handler.call((Retained::as_ptr(&urls) as *mut NSArray<NSURL>,));
        } else {
            handler.call((std::ptr::null_mut(),));
        }
    });
    match host_window(webview) {
        Some(w) => panel.beginSheetModalForWindow_completionHandler(&w, &done),
        None => {
            let r = panel.runModal();
            done.call((r,));
        }
    }
}

pub fn open_file(window: Option<&objc2_app_kit::NSWindow>, mtm: MainThreadMarker, done: impl Fn(Vec<String>) + 'static) {
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseFiles(true);
    panel.setCanChooseDirectories(false);
    panel.setAllowsMultipleSelection(true);
    let p = panel.clone();
    let block = RcBlock::new(move |r: NSModalResponse| {
        if r == NSModalResponseOK {
            done(p.URLs().iter().filter_map(|u| u.absoluteString().map(|s| s.to_string())).collect());
        }
    });
    match window {
        Some(w) => panel.beginSheetModalForWindow_completionHandler(w, &block),
        None => panel.beginWithCompletionHandler(&block),
    }
}

pub fn media_permission(webview: &WKWebView, origin: &WKSecurityOrigin, kind: WKMediaCaptureType, handler: &DynBlock<dyn Fn(WKPermissionDecision)>) {
    let mtm = MainThreadMarker::new().unwrap();
    let what = match kind {
        WKMediaCaptureType::Camera => "your camera",
        WKMediaCaptureType::Microphone => "your microphone",
        _ => "your camera and microphone",
    };
    let host = unsafe { origin.host().to_string() };
    let alert = make_alert(mtm, &format!("Allow {host} to use {what}?"), "Atlas will ask again the next time this site wants access.");
    alert.addButtonWithTitle(&ns("Allow"));
    alert.addButtonWithTitle(&ns("Don't Allow"));
    let handler = handler.copy();
    present(webview, &alert, move |r| {
        let d = if r == NSAlertFirstButtonReturn { WKPermissionDecision::Grant } else { WKPermissionDecision::Deny };
        handler.call((d,));
    });
}

pub fn confirm_window(app: &crate::app::App, win: crate::state::Id, title: &str, body: &str, ok: &str, done: impl Fn(&mut crate::app::App) + 'static) {
    let Some(w) = app.window(win) else { return };
    let alert = make_alert(app.mtm, title, body);
    alert.addButtonWithTitle(&ns(ok));
    alert.addButtonWithTitle(&ns("Cancel"));
    let done = std::rc::Rc::new(done);
    let block = RcBlock::new(move |r: NSModalResponse| {
        if r == NSAlertFirstButtonReturn {
            let done = done.clone();
            crate::app::dispatch(crate::app::Event::Async(Box::new(move |app| done(app))));
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&w.window, Some(&block));
}

thread_local! {
    static GEO: std::cell::RefCell<std::collections::HashMap<String, bool>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

pub fn geolocation(webview: &WKWebView, host: String, handler: RcBlock<dyn Fn(Bool)>) {
    if let Some(allowed) = GEO.with(|g| g.borrow().get(&host).copied()) {
        handler.call((Bool::new(allowed),));
        return;
    }
    let Some(tab) = crate::tab::tab_for(webview) else {
        handler.call((Bool::NO,));
        return;
    };
    crate::app::dispatch(crate::app::Event::Async(Box::new(move |app| {
        let Some(win) = app.windows.iter().find(|w| w.visible_tabs().contains(&tab)).map(|w| w.id) else {
            handler.call((Bool::NO,));
            return;
        };
        let label = if host.is_empty() { "This page".to_string() } else { host.clone() };
        let title = format!("Allow {label} to use your location?");
        let spec = crate::prompt::Spec {
            key: format!("geo:{tab}:{host}"),
            symbol: "location.fill",
            title: &title,
            detail: "The site will see your approximate location until you quit Atlas.",
            buttons: &["Allow", "Don\u{2019}t Allow"],
        };
        crate::prompt::show(app, win, tab, spec, move |_, choice| {
            let allowed = choice == Some(0);
            if choice.is_some() {
                GEO.with(|g| g.borrow_mut().insert(host.clone(), allowed));
            }
            handler.call((Bool::new(allowed),));
        });
    })));
}

thread_local! {
    static ESC_MONITOR: std::cell::RefCell<Option<Retained<objc2::runtime::AnyObject>>> = const { std::cell::RefCell::new(None) };
}

pub fn pointer_lock(webview: &WKWebView, handler: &DynBlock<dyn Fn(Bool)>) {
    let mtm = MainThreadMarker::new().unwrap();
    let active = objc2_app_kit::NSApplication::sharedApplication(mtm).isActive();
    let key = webview.window().is_some_and(|w| w.isKeyWindow());
    let allow = active && key;
    handler.call((Bool::new(allow),));
    if !allow {
        return;
    }
    let wv = webview.retain();
    let block = RcBlock::new(move |event: std::ptr::NonNull<objc2_app_kit::NSEvent>| -> *mut objc2_app_kit::NSEvent {
        if unsafe { event.as_ref() }.keyCode() == 53 {
            unsafe { wv.evaluateJavaScript_completionHandler(&ns("document.exitPointerLock()"), None) };
            pointer_unlocked();
        }
        event.as_ptr()
    });
    let monitor = unsafe { objc2_app_kit::NSEvent::addLocalMonitorForEventsMatchingMask_handler(objc2_app_kit::NSEventMask::KeyDown, &block) };
    pointer_unlocked();
    ESC_MONITOR.with(|m| *m.borrow_mut() = monitor);
    if let Some(tab) = crate::tab::tab_for(webview) {
        crate::app::dispatch(crate::app::Event::Async(Box::new(move |app| {
            if let Some(win) = app.windows.iter().find(|w| w.visible_tabs().contains(&tab)).map(|w| w.id) {
                crate::hud::toast(app, win, "Press Esc to show your cursor");
            }
        })));
    }
}

pub fn pointer_unlocked() {
    if let Some(monitor) = ESC_MONITOR.with(|m| m.borrow_mut().take()) {
        unsafe { objc2_app_kit::NSEvent::removeMonitor(&monitor) };
    }
}
