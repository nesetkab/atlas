use crate::app::App;
use crate::state::Id;
use serde_json::Value;

pub fn asset(path: &str) -> Option<(&'static [u8], &'static str)> {
    Some(match path {
        "newtab" | "newtab/" => (include_bytes!("ui/pages/newtab.html"), "text/html"),
        _ => return None,
    })
}

pub fn dynamic(_path: &str) -> Option<(Vec<u8>, &'static str)> {
    None
}

pub fn handle_internal(_app: &mut App, _tab: Id, _payload: Value) {}

pub fn on_ui(_app: &mut App, _win: Id, _t: &str, _msg: &Value) -> bool {
    false
}

pub fn command(_app: &mut App, _win: Option<Id>, _name: &str, _arg: &Value) -> bool {
    false
}
