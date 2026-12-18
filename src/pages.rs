pub fn asset(path: &str) -> Option<(&'static [u8], &'static str)> {
    Some(match path {
        "newtab" | "newtab/" => (include_bytes!("ui/pages/newtab.html"), "text/html"),
        _ => return None,
    })
}

pub fn dynamic(_path: &str) -> Option<(Vec<u8>, &'static str)> {
    None
}

pub fn handle_internal(_app: &mut crate::app::App, _tab: crate::state::Id, _payload: serde_json::Value) {}
