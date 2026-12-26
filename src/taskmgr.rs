use crate::app::App;
use crate::state::Id;
use objc2::msg_send;
use objc2::runtime::NSObjectProtocol;
use serde_json::{json, Value};

#[repr(C)]
#[derive(Default)]
struct RusageInfoV0 {
    uuid: [u8; 16],
    user_time: u64,
    system_time: u64,
    pkg_idle_wkups: u64,
    interrupt_wkups: u64,
    pageins: u64,
    wired_size: u64,
    resident_size: u64,
    phys_footprint: u64,
    proc_start_abstime: u64,
    proc_exit_abstime: u64,
}

#[link(name = "proc")]
unsafe extern "C" {
    fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut RusageInfoV0) -> i32;
}

pub fn footprint(pid: i32) -> Option<u64> {
    let mut info = RusageInfoV0::default();
    (unsafe { proc_pid_rusage(pid, 0, &mut info) } == 0).then_some(info.phys_footprint)
}

fn web_pid(wv: &objc2_web_kit::WKWebView) -> Option<i32> {
    if !wv.respondsToSelector(objc2::sel!(_webProcessIdentifier)) {
        return None;
    }
    let pid: i32 = unsafe { msg_send![wv, _webProcessIdentifier] };
    (pid > 0).then_some(pid)
}

fn mb(bytes: u64) -> f64 {
    (bytes as f64 / 1_048_576.0 * 10.0).round() / 10.0
}

pub fn snapshot(app: &App) -> Value {
    let mut rows: Vec<Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut tabs_total = 0u64;
    for (id, rt) in &app.runtime {
        let (Some(wv), Some(t)) = (rt.webview.as_ref(), app.session.tabs.get(id)) else { continue };
        let pid = web_pid(wv);
        let bytes = pid.filter(|p| seen.insert(*p)).and_then(footprint).unwrap_or(0);
        tabs_total += bytes;
        let shown = app.windows.iter().any(|w| w.shown_tabs().contains(id));
        rows.push(json!({
            "id": id,
            "title": t.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| if t.title.is_empty() { t.url.clone() } else { t.title.clone() }),
            "host": if t.url.starts_with("atlas:") { "Atlas" } else { crate::util::host_of(&t.url) },
            "mb": mb(bytes),
            "shared": bytes == 0 && pid.is_some(),
            "shown": shown,
            "audio": rt.busy(),
        }));
    }
    rows.sort_by(|a, b| b["mb"].as_f64().partial_cmp(&a["mb"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
    let app_bytes = footprint(std::process::id() as i32).unwrap_or(0);
    let sleeping = app.session.tabs.keys().filter(|id| !app.runtime.get(id).is_some_and(|r| r.webview.is_some())).count();
    json!({ "type": "memory", "rows": rows, "app": mb(app_bytes), "tabs": mb(tabs_total), "sleeping": sleeping })
}

pub fn page_op(app: &mut App, tab: Id, op: &str, p: &Value) {
    match op {
        "get" => crate::pages::send_to_tab(app, tab, snapshot(app)),
        "sleep" => {
            if let Some(id) = p["id"].as_u64().filter(|id| !app.windows.iter().any(|w| w.shown_tabs().contains(id))) {
                app.unload_tab(id);
                app.mark_full();
            }
            crate::pages::send_to_tab(app, tab, snapshot(app));
        }
        _ => {}
    }
}
