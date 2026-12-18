use crate::app::App;
use crate::state::{Id, Session};
use crate::window::BrowserWindow;
use serde_json::Value;

pub fn init() {}

pub fn on_ui(_app: &mut App, _win: Id, _t: &str, _msg: &Value) {}

pub fn command(_app: &mut App, _win: Option<Id>, _name: &str, _arg: &Value) {}

pub fn strip_ephemeral(_s: &mut Session) {}

pub fn on_special_window_closed(_app: &mut App, _w: &BrowserWindow) {}
