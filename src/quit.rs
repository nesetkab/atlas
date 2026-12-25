use crate::app::{dispatch, App, Event};
use crate::util::ns;
use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSApplication, NSModalResponseAbort, NSWindow};
use std::cell::{Cell, RefCell};

thread_local! {
    static ALLOWED: Cell<bool> = const { Cell::new(false) };
    static ASKING: Cell<bool> = const { Cell::new(false) };
    static PROMPTS: RefCell<Vec<Retained<NSWindow>>> = const { RefCell::new(Vec::new()) };
}

pub fn track(sheet: Retained<NSWindow>) {
    PROMPTS.with(|p| p.borrow_mut().push(sheet));
}

pub fn quit(mtm: MainThreadMarker) {
    let open: Vec<_> = PROMPTS.with(|p| {
        let mut p = p.borrow_mut();
        p.retain(|s| s.isVisible() || s.sheetParent().is_some());
        p.iter().filter_map(|s| s.sheetParent().map(|parent| (parent, s.clone()))).collect()
    });
    if open.is_empty() {
        let nsapp = NSApplication::sharedApplication(mtm);
        let _: () = unsafe { msg_send![&nsapp, performSelector: objc2::sel!(terminate:), withObject: Option::<&objc2::runtime::AnyObject>::None, afterDelay: 0.0f64] };
        return;
    }
    for (parent, sheet) in open {
        parent.endSheet_returnCode(&sheet, NSModalResponseAbort);
    }
    crate::hud::after(0.1, move || quit(mtm));
}

pub fn allowed() -> bool {
    ALLOWED.with(|a| a.get())
}

pub fn request() {
    if !ASKING.with(|a| a.get()) {
        dispatch(Event::Async(Box::new(confirm)));
    }
}

fn terminate(app: &App) {
    ALLOWED.with(|a| a.set(true));
    let nsapp = NSApplication::sharedApplication(app.mtm);
    let _: () = unsafe { msg_send![&nsapp, performSelector: objc2::sel!(terminate:), withObject: Option::<&objc2::runtime::AnyObject>::None, afterDelay: 0.0f64] };
}

fn confirm(app: &mut App) {
    let tabs = crate::features::unsaved(app);
    let Some(&first) = tabs.first() else {
        if crate::downloads::active() {
            confirm_downloads(app);
        } else {
            terminate(app);
        }
        return;
    };
    let title = match tabs.len() {
        1 => {
            let name = app.session.tabs.get(&first).map(|t| t.title.trim_start_matches("• ").to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| "this document".into());
            format!("You have unsaved changes in “{name}”.")
        }
        n => format!("You have unsaved changes in {n} documents."),
    };
    let alert = NSAlert::new(app.mtm);
    alert.setMessageText(&ns(&title));
    alert.setInformativeText(&ns("If you quit now, your changes will be lost."));
    alert.addButtonWithTitle(&ns("Review Changes"));
    alert.addButtonWithTitle(&ns("Quit Anyway"));
    alert.addButtonWithTitle(&ns("Cancel"));
    ASKING.with(|a| a.set(true));
    let block = RcBlock::new(move |resp: isize| {
        ASKING.with(|a| a.set(false));
        dispatch(Event::Async(Box::new(move |app| {
            if resp == NSAlertFirstButtonReturn {
                if let Some(w) = app.target_window() {
                    app.select_tab(w, first);
                }
            } else if resp == NSAlertSecondButtonReturn {
                terminate(app);
            }
        })));
    });
    show(app, &alert, &block);
}

fn confirm_downloads(app: &mut App) {
    let n = crate::downloads::list().iter().filter(|d| d.state == "starting" || d.state == "downloading").count();
    let title = if n > 1 { format!("{n} downloads are in progress.") } else { "A download is in progress.".to_string() };
    let alert = NSAlert::new(app.mtm);
    alert.setMessageText(&ns(&title));
    alert.setInformativeText(&ns("If you quit now, unfinished downloads will be cancelled."));
    alert.addButtonWithTitle(&ns("Quit Anyway"));
    alert.addButtonWithTitle(&ns("Cancel"));
    ASKING.with(|a| a.set(true));
    let block = RcBlock::new(move |resp: isize| {
        ASKING.with(|a| a.set(false));
        if resp == NSAlertFirstButtonReturn {
            dispatch(Event::Async(Box::new(|app| terminate(app))));
        }
    });
    show(app, &alert, &block);
}

fn show(app: &App, alert: &NSAlert, block: &RcBlock<dyn Fn(isize)>) {
    match app.target_window().and_then(|w| app.window(w)).map(|w| w.window.clone()) {
        Some(w) => alert.beginSheetModalForWindow_completionHandler(&w, Some(block)),
        None => {
            let resp = alert.runModal();
            block.call((resp,));
        }
    }
}
