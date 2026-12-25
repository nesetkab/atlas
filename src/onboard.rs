use crate::app::App;
use crate::state::{Id, Session};
use crate::window::WindowKind;
use serde_json::{json, Value};
use std::cell::Cell;

thread_local! {
    static FIRST: Cell<bool> = const { Cell::new(false) };
    static SHOWN: Cell<bool> = const { Cell::new(false) };
}

pub fn init() {
    let forced = std::env::var("ATLAS_ONBOARDING").is_ok_and(|v| v == "1");
    FIRST.set(forced || !Session::path().exists());
}

pub fn on_ui(app: &mut App, win: Id, t: &str, _msg: &Value) -> bool {
    match t {
        "xHello" => {
            let normal = app.window(win).is_some_and(|w| w.kind == WindowKind::Normal);
            if FIRST.get() && normal && !SHOWN.get() {
                SHOWN.set(true);
                app.set_overlay(win, true);
                app.send_to(
                    win,
                    json!({
                        "type": "onboard",
                        "arc": crate::import::arc_sidebar_path().exists(),
                        "search": crate::searchimport::available(),
                        "isDefault": crate::pages::is_default_browser(),
                    }),
                );
            }
            crate::minip::resend(app, win);
        }
        "onboardDone" => {
            FIRST.set(false);
            app.request_save();
        }
        _ => return false,
    }
    true
}
