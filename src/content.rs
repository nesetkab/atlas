use crate::app::App;
use crate::state::Id;
use serde_json::Value;

pub fn init() {}

pub fn on_ui(_app: &mut App, _win: Id, _t: &str, _msg: &Value) -> bool {
    false
}

pub fn command(_app: &mut App, _win: Option<Id>, _name: &str, _arg: &Value) -> bool {
    false
}
