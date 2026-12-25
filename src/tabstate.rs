use crate::app::App;
use crate::state::Id;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::NSData;
use std::path::PathBuf;

fn dir() -> PathBuf {
    crate::util::data_dir().join("tabstate")
}

fn kept(app: &App, id: Id) -> bool {
    let little = app.windows.iter().any(|w| w.kind == crate::window::WindowKind::Little && w.active == Some(id));
    (little || app.session.locate(id).is_some()) && !app.is_private(id)
}

pub fn load(tab: Id, url: &str) -> Option<Retained<AnyObject>> {
    let bytes = std::fs::read(dir().join(tab.to_string())).ok()?;
    let split = bytes.iter().position(|b| *b == b'\n')?;
    if &bytes[..split] != url.as_bytes() {
        return None;
    }
    Some(Retained::into_super(Retained::into_super(NSData::with_bytes(&bytes[split + 1..]))))
}

pub fn save(app: &App) {
    let dir = dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let id = e.file_name().to_str().and_then(|n| n.parse::<Id>().ok());
            if !id.is_some_and(|id| kept(app, id)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    for (id, rt) in &app.runtime {
        if !kept(app, *id) {
            continue;
        }
        let Some(url) = app.session.tabs.get(id).map(|t| t.url.clone()) else { continue };
        let state = match &rt.webview {
            Some(wv) => unsafe { wv.interactionState() },
            None => rt.saved.as_ref().filter(|(u, _)| *u == url).map(|(_, s)| s.clone()),
        };
        let Some(data) = state.and_then(|s| s.downcast::<NSData>().ok()) else { continue };
        let mut out = url.into_bytes();
        out.push(b'\n');
        out.extend_from_slice(&data.to_vec());
        let _ = std::fs::write(dir.join(id.to_string()), out);
    }
}
