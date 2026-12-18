use crate::app::App;
use crate::state::{Folder, Id, Node, Profile, Session, Space, Theme};
use crate::util::now_ms;
use serde_json::Value;
use std::collections::HashMap;

pub fn arc_sidebar_path() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    std::path::Path::new(&home).join("Library/Application Support/Arc/StorableSidebar.json")
}

pub struct Summary {
    pub spaces: usize,
    pub tabs: usize,
    pub favorites: usize,
}

struct Item {
    kind: Kind,
    title: Option<String>,
    children: Vec<String>,
}

enum Kind {
    Tab { url: String, title: String },
    Folder,
    Container,
    Other,
}

fn pairs(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten().filter(|v| v.is_object())
}

fn channel(c: &Value, k: &str) -> f64 {
    c[k].as_f64().unwrap_or(0.0).clamp(0.0, 1.0)
}

fn hex(c: &Value) -> Option<String> {
    if !c.is_object() {
        return None;
    }
    let to = |v: f64| (v * 255.0).round() as u8;
    Some(format!("#{:02x}{:02x}{:02x}", to(channel(c, "red")), to(channel(c, "green")), to(channel(c, "blue"))))
}

fn find_key<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(m) => m.get(key).or_else(|| m.values().find_map(|x| find_key(x, key))),
        Value::Array(a) => a.iter().find_map(|x| find_key(x, key)),
        _ => None,
    }
}

fn theme_of(space: &Value) -> Theme {
    let info = &space["customInfo"]["windowTheme"];
    let base = find_key(info, "baseColors").and_then(|b| b.as_array()).cloned().unwrap_or_default();
    let mode = match find_key(info, "translucencyStyle").and_then(|s| s.as_str()) {
        Some("dark") => "dark",
        Some("light") => "light",
        _ => "auto",
    };
    let intensity = find_key(info, "intensityFactor").and_then(|v| v.as_f64()).unwrap_or(0.6) as f32;
    Theme {
        color: base.first().and_then(hex).unwrap_or_else(|| Theme::default().color),
        secondary: base.get(1).and_then(hex),
        mode: mode.into(),
        intensity: intensity.clamp(0.1, 1.0),
    }
}

fn icon_of(space: &Value, name: &str) -> String {
    let icon = &space["customInfo"]["iconType"];
    if let Some(e) = icon["emoji_v2"].as_str().or(icon["emoji"].as_str()) {
        return e.to_string();
    }
    name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "S".into())
}

fn parse_items(main: &Value) -> HashMap<String, Item> {
    let mut items = HashMap::new();
    for v in pairs(&main["items"]) {
        let Some(id) = v["id"].as_str() else { continue };
        let data = &v["data"];
        let kind = if let Some(tab) = data.get("tab") {
            Kind::Tab {
                url: tab["savedURL"].as_str().unwrap_or("").to_string(),
                title: tab["savedTitle"].as_str().unwrap_or("").to_string(),
            }
        } else if data.get("list").is_some() {
            Kind::Folder
        } else if data.get("itemContainer").is_some() {
            Kind::Container
        } else {
            Kind::Other
        };
        let children = v["childrenIds"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(String::from)).collect();
        items.insert(id.to_string(), Item { kind, title: v["title"].as_str().map(String::from), children });
    }
    items
}

struct Builder<'a> {
    session: &'a mut Session,
    items: &'a HashMap<String, Item>,
    tabs: usize,
}

impl Builder<'_> {
    fn tab(&mut self, id: &str) -> Option<Id> {
        let item = self.items.get(id)?;
        let Kind::Tab { url, title } = &item.kind else { return None };
        if url.is_empty() {
            return None;
        }
        let tid = self.session.new_tab(url);
        let t = self.session.tabs.get_mut(&tid)?;
        t.title = item.title.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| title.clone());
        t.last_active = now_ms();
        self.tabs += 1;
        Some(tid)
    }

    fn nodes(&mut self, ids: &[String], pinned: bool) -> Vec<Node> {
        let mut out = Vec::new();
        for id in ids {
            let Some(item) = self.items.get(id) else { continue };
            match item.kind {
                Kind::Tab { .. } => {
                    if let Some(tid) = self.tab(id) {
                        if pinned {
                            let url = self.session.tabs.get(&tid).map(|t| t.url.clone());
                            if let Some(t) = self.session.tabs.get_mut(&tid) {
                                t.pinned_url = url;
                            }
                        }
                        out.push(Node::Tab { id: tid });
                    }
                }
                Kind::Folder => {
                    let children = item.children.clone();
                    let name = item.title.clone().unwrap_or_else(|| "Folder".into());
                    let fid = self.session.alloc_id();
                    let kids = self.nodes(&children, pinned);
                    out.push(Node::Folder(Folder { id: fid, name, open: false, children: kids }));
                }
                _ => {}
            }
        }
        out
    }

    fn flat_tabs(&mut self, ids: &[String], out: &mut Vec<Id>) {
        for id in ids {
            let Some(item) = self.items.get(id) else { continue };
            match item.kind {
                Kind::Tab { .. } => out.extend(self.tab(id)),
                Kind::Folder => {
                    let children = item.children.clone();
                    self.flat_tabs(&children, out);
                }
                _ => {}
            }
        }
    }
}

fn container_children<'a>(items: &'a HashMap<String, Item>, id: Option<&str>) -> &'a [String] {
    id.and_then(|i| items.get(i)).map(|i| i.children.as_slice()).unwrap_or(&[])
}

pub fn import_arc_json(session: &mut Session, root: &Value) -> Result<Summary, String> {
    let main = root["sidebar"]["containers"]
        .as_array()
        .and_then(|c| c.iter().find(|x| x.get("spaces").is_some()))
        .ok_or("no Arc sidebar data found")?;
    let items = parse_items(main);
    let only_empty_default = session.spaces.len() == 1
        && session.spaces[0].pinned.is_empty()
        && session.spaces[0].unpinned.is_empty()
        && session.favorites.is_empty();
    let mut b = Builder { session, items: &items, tabs: 0 };
    let mut profile_ids: HashMap<String, Id> = HashMap::new();
    let mut new_spaces = Vec::new();
    for sp in pairs(&main["spaces"]) {
        let name = sp["title"].as_str().filter(|s| !s.is_empty()).unwrap_or("Space").to_string();
        let ids = sp["containerIDs"].as_array().cloned().unwrap_or_default();
        let mut pinned_c = None;
        let mut unpinned_c = None;
        for w in ids.windows(2) {
            match w[0].as_str() {
                Some("pinned") => pinned_c = w[1].as_str().map(String::from),
                Some("unpinned") => unpinned_c = w[1].as_str().map(String::from),
                _ => {}
            }
        }
        let profile = match sp["profile"].get("custom") {
            Some(c) => {
                let key = find_key(c, "directoryBasename").and_then(|v| v.as_str()).unwrap_or("custom").to_string();
                match profile_ids.get(&key) {
                    Some(id) => *id,
                    None => {
                        let id = b.session.alloc_id();
                        let store = uuid_v4();
                        b.session.profiles.push(Profile { id, name: key.clone(), store: Some(store) });
                        profile_ids.insert(key, id);
                        id
                    }
                }
            }
            None => b.session.profiles[0].id,
        };
        let pinned_ids = container_children(&items, pinned_c.as_deref()).to_vec();
        let unpinned_ids = container_children(&items, unpinned_c.as_deref()).to_vec();
        let pinned = b.nodes(&pinned_ids, true);
        let mut unpinned = Vec::new();
        b.flat_tabs(&unpinned_ids, &mut unpinned);
        let id = b.session.alloc_id();
        new_spaces.push(Space {
            id,
            icon: icon_of(sp, &name),
            name,
            theme: theme_of(sp),
            profile,
            pinned,
            unpinned,
            last_tab: None,
            ..Default::default()
        });
    }
    let top = main["topAppsContainerIDs"].as_array().cloned().unwrap_or_default();
    let mut fav_container = None;
    for w in top.windows(2) {
        if w[0].get("default").is_some() {
            fav_container = w[1].as_str().map(String::from);
        }
    }
    let fav_ids = container_children(&items, fav_container.as_deref()).to_vec();
    let mut favorites = Vec::new();
    b.flat_tabs(&fav_ids, &mut favorites);
    for f in &favorites {
        let url = b.session.tabs.get(f).map(|t| t.url.clone());
        if let Some(t) = b.session.tabs.get_mut(f) {
            t.pinned_url = url;
        }
    }
    let tabs = b.tabs;
    if new_spaces.is_empty() {
        return Err("Arc has no spaces to import".into());
    }
    let summary = Summary { spaces: new_spaces.len(), tabs, favorites: favorites.len() };
    if only_empty_default {
        session.spaces.clear();
    }
    session.active_space = new_spaces[0].id;
    session.spaces.extend(new_spaces);
    session.favorites.extend(favorites);
    Ok(summary)
}

fn uuid_v4() -> String {
    let mut bytes = [0u8; 16];
    let seed = now_ms() as u128 ^ ((std::process::id() as u128) << 64);
    let mut x = seed.wrapping_mul(0x9E3779B97F4A7C15F39CC0605CEDC835);
    for b in bytes.iter_mut() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = (x >> 32) as u8;
    }
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = f.read_exact(&mut bytes);
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let h: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

pub fn import_arc(app: &mut App) -> Result<Summary, String> {
    let bytes = std::fs::read(arc_sidebar_path()).map_err(|_| "Arc isn't installed or has no sidebar data".to_string())?;
    let root: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let summary = import_arc_json(&mut app.session, &root)?;
    app.mark_full();
    Ok(summary)
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, _arg: &Value) -> bool {
    if name != "importArc" {
        return false;
    }
    let text = match import_arc(app) {
        Ok(s) => format!("Imported {} spaces, {} tabs and {} favorites from Arc", s.spaces, s.tabs, s.favorites),
        Err(e) => e,
    };
    if let Some(w) = win {
        let space = app.session.active_space;
        app.switch_space(w, space);
        app.send_to(w, serde_json::json!({ "type": "toast", "text": text }));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn imports_arc_shape() {
        let root = json!({
            "sidebar": { "containers": [
                { "global": {} },
                {
                    "spaces": ["s1", {
                        "id": "s1", "title": "Work", "profile": { "default": true },
                        "customInfo": { "iconType": { "icon": "heart" }, "windowTheme": { "background": { "single": { "_0": { "style": { "color": { "_0": { "blendedGradient": { "_0": {
                            "baseColors": [{ "red": 1.0, "green": 0.5, "blue": 0.0 }], "translucencyStyle": "dark", "modifiers": { "intensityFactor": 0.8 }
                        } } } } } } } } } },
                        "containerIDs": ["pinned", "cp", "unpinned", "cu"]
                    }],
                    "topAppsContainerIDs": [{ "default": true }, "top"],
                    "items": [
                        "cp", { "id": "cp", "data": { "itemContainer": {} }, "childrenIds": ["f1", "t1"] },
                        "cu", { "id": "cu", "data": { "itemContainer": {} }, "childrenIds": ["t3"] },
                        "top", { "id": "top", "data": { "itemContainer": {} }, "childrenIds": ["t4"] },
                        "f1", { "id": "f1", "data": { "list": {} }, "title": "Docs", "childrenIds": ["t2"] },
                        "t1", { "id": "t1", "data": { "tab": { "savedURL": "https://a.com", "savedTitle": "A" } }, "title": null, "childrenIds": [] },
                        "t2", { "id": "t2", "data": { "tab": { "savedURL": "https://b.com", "savedTitle": "B" } }, "title": "Custom B", "childrenIds": [] },
                        "t3", { "id": "t3", "data": { "tab": { "savedURL": "https://c.com", "savedTitle": "C" } }, "childrenIds": [] },
                        "t4", { "id": "t4", "data": { "tab": { "savedURL": "https://d.com", "savedTitle": "D" } }, "childrenIds": [] }
                    ]
                }
            ] }
        });
        let mut s = Session::load_from_bytes(b"{}");
        let sum = import_arc_json(&mut s, &root).unwrap();
        assert_eq!((sum.spaces, sum.tabs, sum.favorites), (1, 4, 1));
        assert_eq!(s.spaces.len(), 1);
        let sp = &s.spaces[0];
        assert_eq!(sp.name, "Work");
        assert_eq!(sp.theme.color, "#ff8000");
        assert_eq!(sp.theme.mode, "dark");
        assert_eq!(sp.pinned.len(), 2);
        match &sp.pinned[0] {
            Node::Folder(f) => {
                assert_eq!(f.name, "Docs");
                let Node::Tab { id } = f.children[0] else { panic!() };
                assert_eq!(s.tabs[&id].title, "Custom B");
            }
            _ => panic!("expected folder"),
        }
        assert_eq!(sp.unpinned.len(), 1);
        assert_eq!(s.favorites.len(), 1);
    }
}
