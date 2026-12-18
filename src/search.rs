use crate::app::App;
use crate::state::Id;
use serde_json::json;

pub fn query(app: &mut App, win: Id, q: &str, seq: u64) {
    let hits = crate::history::search(q, 8);
    app.send_to(win, json!({ "type": "results", "seq": seq, "q": q, "history": hits, "suggestions": [] }));
}
