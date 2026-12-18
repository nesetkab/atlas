use crate::app::App;
use crate::state::{Id, Session};
use crate::window::BrowserWindow;
use serde_json::Value;

pub fn init() {
    crate::spaces::init();
    crate::content::init();
    crate::views::init();
    crate::extensions::init();
}

pub fn on_ui(app: &mut App, win: Id, t: &str, msg: &Value) {
    let _ = crate::spaces::on_ui(app, win, t, msg)
        || crate::content::on_ui(app, win, t, msg)
        || crate::views::on_ui(app, win, t, msg)
        || crate::extensions::on_ui(app, win, t, msg)
        || crate::pages::on_ui(app, win, t, msg);
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, arg: &Value) {
    let _ = crate::import::command(app, win, name, arg)
        || crate::spaces::command(app, win, name, arg)
        || crate::content::command(app, win, name, arg)
        || crate::views::command(app, win, name, arg)
        || crate::extensions::command(app, win, name, arg)
        || crate::pages::command(app, win, name, arg);
}

pub fn strip_ephemeral(_s: &mut Session) {}

pub fn on_special_window_closed(_app: &mut App, _w: &BrowserWindow) {}
