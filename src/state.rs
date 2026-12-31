use crate::util::{data_dir, now_ms};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Id = u64;

pub const SIDEBAR_MIN: f64 = 220.0;
pub const SIDEBAR_MAX: f64 = 480.0;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct TabData {
    pub id: Id,
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub pinned_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
    pub last_active: u64,
    pub created: u64,
    #[serde(skip)]
    pub private: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Node {
    Tab { id: Id },
    Folder(Folder),
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Folder {
    pub id: Id,
    pub name: String,
    pub open: bool,
    pub children: Vec<Node>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub checked: u64,
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Space {
    pub id: Id,
    pub name: String,
    pub icon: String,
    pub profile: Id,
    pub pinned: Vec<Node>,
    pub unpinned: Vec<Id>,
    pub last_tab: Option<Id>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Profile {
    pub id: Id,
    pub name: String,
    pub store: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub search_engine: String,
    pub search_suggestions: bool,
    pub archive_after_hours: f64,
    pub hibernate_after_minutes: f64,
    pub max_loaded_tabs: usize,
    pub block_ads: bool,
    pub sidebar_width: f64,
    pub sidebar_right: bool,
    pub developer_mode: bool,
    pub little_arc_external: bool,
    pub little_hotkey: String,
    pub little_hints: u32,
    pub mail_links: String,
    pub app_links: Vec<String>,
    pub awake_sites: Vec<String>,
    pub dark_sites: Vec<String>,
    pub darken_all: bool,
    pub dark_exclude: Vec<String>,
    pub confirm_quit: bool,
    pub app_frames: BTreeMap<String, [f64; 4]>,
    pub float_frame: Option<[f64; 3]>,
    pub handoff: bool,
    pub ask_downloads: bool,
    pub block_autoplay: bool,
    pub block_allowlist: Vec<String>,
    pub auto_pip: bool,
    pub site_zoom: BTreeMap<String, f64>,
    pub atc_rules: Vec<crate::atc::AtcRule>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            search_engine: "google".into(),
            search_suggestions: true,
            archive_after_hours: 12.0,
            hibernate_after_minutes: 15.0,
            max_loaded_tabs: 8,
            block_ads: true,
            sidebar_width: 250.0,
            sidebar_right: false,
            developer_mode: false,
            little_arc_external: false,
            little_hotkey: "ctrl-opt-l".into(),
            little_hints: 0,
            mail_links: String::new(),
            app_links: Vec::new(),
            awake_sites: Vec::new(),
            dark_sites: Vec::new(),
            darken_all: false,
            dark_exclude: Vec::new(),
            confirm_quit: false,
            app_frames: BTreeMap::new(),
            float_frame: None,
            handoff: true,
            ask_downloads: false,
            block_autoplay: false,
            block_allowlist: Vec::new(),
            auto_pip: true,
            site_zoom: BTreeMap::new(),
            atc_rules: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "in", rename_all = "camelCase")]
pub enum Location {
    Favorites { index: usize },
    Pinned { space: Id, folder: Option<Id>, index: usize },
    Unpinned { space: Id, index: usize },
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Session {
    pub version: u32,
    pub next_id: Id,
    pub tabs: BTreeMap<Id, TabData>,
    pub favorites: Vec<Id>,
    pub spaces: Vec<Space>,
    pub profiles: Vec<Profile>,
    pub active_space: Id,
    pub settings: Settings,
    pub archived: Vec<TabData>,
    pub closed: Vec<(TabData, Location)>,
    pub windows: Vec<SavedWindow>,
    pub little: Vec<SavedLittle>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct SavedLittle {
    pub frame: [f64; 4],
    pub tab: TabData,
    pub hidden: bool,
    pub on_top: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct SavedWindow {
    pub frame: [f64; 4],
    pub space: Id,
    pub active: Option<Id>,
    pub split: Vec<Id>,
    pub ratios: Vec<f64>,
    pub vertical: bool,
    pub sidebar_visible: bool,
}

impl Session {
    pub fn path() -> std::path::PathBuf {
        data_dir().join("session.json")
    }

    pub fn load() -> Session {
        Self::load_at(&Self::path())
    }

    fn load_at(path: &std::path::Path) -> Session {
        let bytes = std::fs::read(path).unwrap_or_default();
        if let Some(s) = Self::parse(&bytes) {
            return s;
        }
        if !bytes.is_empty() {
            let _ = std::fs::rename(path, path.with_extension(format!("json.broken-{}", now_ms())));
        }
        Self::load_from_bytes(&std::fs::read(path.with_extension("json.bak")).unwrap_or_default())
    }

    fn parse(bytes: &[u8]) -> Option<Session> {
        let mut s = serde_json::from_slice::<Session>(bytes).ok()?;
        s.repair();
        Some(s)
    }

    pub fn load_from_bytes(bytes: &[u8]) -> Session {
        Self::parse(bytes).unwrap_or_else(|| {
            let mut s = Session::default();
            s.repair();
            s
        })
    }

    pub fn save(&self) {
        self.save_at(&Self::path());
    }

    fn save_at(&self, path: &std::path::Path) {
        let tmp = path.with_extension("json.tmp");
        if let Ok(bytes) = serde_json::to_vec(self) {
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(path, path.with_extension("json.bak"));
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }

    pub fn without_private(&self) -> Session {
        let mut s = self.clone();
        let gone: std::collections::HashSet<Id> = s.tabs.values().filter(|t| t.private).map(|t| t.id).collect();
        if gone.is_empty() {
            return s;
        }
        s.tabs.retain(|id, _| !gone.contains(id));
        s.favorites.retain(|id| !gone.contains(id));
        let tabs = &s.tabs;
        for space in &mut s.spaces {
            space.unpinned.retain(|id| !gone.contains(id));
            retain_nodes(&mut space.pinned, tabs);
            space.last_tab = space.last_tab.filter(|t| !gone.contains(t));
        }
        s.closed.retain(|(d, _)| !gone.contains(&d.id));
        s.archived.retain(|d| !gone.contains(&d.id));
        for w in &mut s.windows {
            w.active = w.active.filter(|t| !gone.contains(t));
            w.split.retain(|t| !gone.contains(t));
        }
        s
    }

    pub fn alloc_id(&mut self) -> Id {
        self.next_id += 1;
        self.next_id
    }

    fn repair(&mut self) {
        self.version = 1;
        self.settings.sidebar_width = self.settings.sidebar_width.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
        if self.profiles.is_empty() {
            let id = self.alloc_id();
            self.profiles.push(Profile { id, name: "Default".into(), store: None });
        }
        if self.spaces.is_empty() {
            let profile = self.profiles[0].id;
            let id = self.alloc_id();
            self.spaces.push(Space { id, name: "Atlas".into(), profile, ..Default::default() });
        }
        let max = self
            .tabs
            .keys()
            .copied()
            .chain(self.spaces.iter().map(|s| s.id))
            .chain(self.profiles.iter().map(|p| p.id))
            .max()
            .unwrap_or(0);
        self.next_id = self.next_id.max(max);
        self.merge_spaces();
        let blank: std::collections::HashSet<Id> = self.tabs.values().filter(|t| t.url.is_empty() || t.url == "about:blank").map(|t| t.id).collect();
        for space in &mut self.spaces {
            space.unpinned.retain(|id| !blank.contains(id));
        }
        let tabs = &self.tabs;
        self.favorites.retain(|id| tabs.contains_key(id));
        for space in &mut self.spaces {
            space.unpinned.retain(|id| tabs.contains_key(id));
            retain_nodes(&mut space.pinned, tabs);
            if space.last_tab.is_some_and(|t| !tabs.contains_key(&t)) {
                space.last_tab = None;
            }
        }
        let referenced: std::collections::HashSet<Id> = self.all_placed_tabs().into_iter().collect();
        self.tabs.retain(|id, _| referenced.contains(id));
        self.closed.truncate(50);
    }

    fn merge_spaces(&mut self) {
        let main = self.spaces[0].id;
        let rest: Vec<Space> = self.spaces.drain(1..).collect();
        let last = rest.iter().find(|s| s.id == self.active_space).and_then(|s| s.last_tab);
        let first = &mut self.spaces[0];
        for s in rest {
            first.pinned.extend(s.pinned);
            first.unpinned.extend(s.unpinned);
        }
        if last.is_some() {
            first.last_tab = last;
        }
        self.active_space = main;
        for w in &mut self.windows {
            w.space = main;
        }
        for (_, loc) in &mut self.closed {
            if let Location::Pinned { space, .. } | Location::Unpinned { space, .. } = loc {
                *space = main;
            }
        }
    }

    pub fn main_space(&self) -> Id {
        self.spaces.first().map(|s| s.id).unwrap_or(self.active_space)
    }

    pub fn all_placed_tabs(&self) -> Vec<Id> {
        let mut out = self.favorites.clone();
        for space in &self.spaces {
            collect_nodes(&space.pinned, &mut out);
            out.extend(space.unpinned.iter().copied());
        }
        out
    }

    pub fn space(&self, id: Id) -> Option<&Space> {
        self.spaces.iter().find(|s| s.id == id)
    }

    pub fn space_mut(&mut self, id: Id) -> Option<&mut Space> {
        self.spaces.iter_mut().find(|s| s.id == id)
    }

    pub fn profile_of_space(&self, space: Id) -> Id {
        self.space(space).map(|s| s.profile).unwrap_or(self.profiles[0].id)
    }

    pub fn new_tab(&mut self, url: &str) -> Id {
        let id = self.alloc_id();
        let now = now_ms();
        self.tabs.insert(
            id,
            TabData { id, url: url.to_string(), title: String::new(), created: now, last_active: now, ..Default::default() },
        );
        id
    }

    pub fn locate(&self, tab: Id) -> Option<Location> {
        if let Some(index) = self.favorites.iter().position(|t| *t == tab) {
            return Some(Location::Favorites { index });
        }
        for space in &self.spaces {
            if let Some(index) = space.unpinned.iter().position(|t| *t == tab) {
                return Some(Location::Unpinned { space: space.id, index });
            }
            if let Some((folder, index)) = find_in_nodes(&space.pinned, tab, None) {
                return Some(Location::Pinned { space: space.id, folder, index });
            }
        }
        None
    }

    pub fn space_of_tab(&self, tab: Id) -> Option<Id> {
        match self.locate(tab)? {
            Location::Favorites { .. } => None,
            Location::Pinned { space, .. } | Location::Unpinned { space, .. } => Some(space),
        }
    }

    pub fn is_pinned(&self, tab: Id) -> bool {
        matches!(self.locate(tab), Some(Location::Favorites { .. } | Location::Pinned { .. }))
    }

    pub fn detach(&mut self, tab: Id) -> Option<Location> {
        let loc = self.locate(tab)?;
        match &loc {
            Location::Favorites { index } => {
                self.favorites.remove(*index);
            }
            Location::Unpinned { space, index } => {
                if let Some(s) = self.space_mut(*space) {
                    s.unpinned.remove(*index);
                }
            }
            Location::Pinned { space, .. } => {
                if let Some(s) = self.space_mut(*space) {
                    remove_from_nodes(&mut s.pinned, tab);
                }
            }
        }
        Some(loc)
    }

    pub fn attach(&mut self, tab: Id, loc: &Location) {
        match loc {
            Location::Favorites { index } => {
                let i = (*index).min(self.favorites.len());
                self.favorites.insert(i, tab);
            }
            Location::Unpinned { space, index } => {
                if let Some(s) = self.space_mut(*space) {
                    let i = (*index).min(s.unpinned.len());
                    s.unpinned.insert(i, tab);
                }
            }
            Location::Pinned { space, folder, index } => {
                if let Some(s) = self.space_mut(*space) {
                    let list = match folder {
                        Some(f) => find_folder_mut(&mut s.pinned, *f).map(|f| &mut f.children),
                        None => Some(&mut s.pinned),
                    };
                    let list = match list {
                        Some(l) => l,
                        None => &mut s.pinned,
                    };
                    let i = (*index).min(list.len());
                    list.insert(i, Node::Tab { id: tab });
                }
            }
        }
    }

    pub fn space_tabs(&self, space: Id) -> Vec<Id> {
        let mut out = self.favorites.clone();
        if let Some(s) = self.space(space) {
            collect_nodes(&s.pinned, &mut out);
            out.extend(s.unpinned.iter().copied());
        }
        out
    }

    pub fn last_used(&self, space: Id, skip: &std::collections::HashSet<Id>) -> Option<Id> {
        self.space_tabs(space)
            .into_iter()
            .filter(|t| !skip.contains(t))
            .filter_map(|t| self.tabs.get(&t).filter(|d| d.last_active > d.created).map(|d| (d.last_active, t)))
            .max()
            .map(|(_, t)| t)
    }

    pub fn space_tab_order(&self, space: Id) -> Vec<Id> {
        let mut out = self.favorites.clone();
        if let Some(s) = self.space(space) {
            collect_open_nodes(&s.pinned, &mut out);
            out.extend(s.unpinned.iter().copied());
        }
        out
    }

    pub fn space_of_folder(&self, folder: Id) -> Option<Id> {
        self.spaces.iter().find(|s| find_folder(&s.pinned, folder).is_some()).map(|s| s.id)
    }

    pub fn insert_folder(&mut self, space: Id, parent: Option<Id>, index: usize, folder: Folder) {
        let Some(s) = self.space_mut(space) else { return };
        let list = match parent.and_then(|p| find_folder_mut(&mut s.pinned, p)) {
            Some(f) => &mut f.children,
            None => &mut s.pinned,
        };
        let i = index.min(list.len());
        list.insert(i, Node::Folder(folder));
    }

    pub fn remove_folder(&mut self, space: Id, folder: Id) -> Vec<Id> {
        let mut removed = Vec::new();
        if let Some(s) = self.space_mut(space) {
            if let Some(f) = take_folder(&mut s.pinned, folder) {
                collect_nodes(&f.children, &mut removed);
            }
        }
        removed
    }
}

fn retain_nodes(nodes: &mut Vec<Node>, tabs: &BTreeMap<Id, TabData>) {
    nodes.retain_mut(|n| match n {
        Node::Tab { id } => tabs.contains_key(id),
        Node::Folder(f) => {
            retain_nodes(&mut f.children, tabs);
            true
        }
    });
}

pub fn collect_nodes(nodes: &[Node], out: &mut Vec<Id>) {
    for n in nodes {
        match n {
            Node::Tab { id } => out.push(*id),
            Node::Folder(f) => collect_nodes(&f.children, out),
        }
    }
}

fn collect_open_nodes(nodes: &[Node], out: &mut Vec<Id>) {
    for n in nodes {
        match n {
            Node::Tab { id } => out.push(*id),
            Node::Folder(f) if f.open => collect_open_nodes(&f.children, out),
            Node::Folder(_) => {}
        }
    }
}

fn find_in_nodes(nodes: &[Node], tab: Id, folder: Option<Id>) -> Option<(Option<Id>, usize)> {
    for (i, n) in nodes.iter().enumerate() {
        match n {
            Node::Tab { id } if *id == tab => return Some((folder, i)),
            Node::Folder(f) => {
                if let Some(r) = find_in_nodes(&f.children, tab, Some(f.id)) {
                    return Some(r);
                }
            }
            _ => {}
        }
    }
    None
}

fn remove_from_nodes(nodes: &mut Vec<Node>, tab: Id) -> bool {
    if let Some(i) = nodes.iter().position(|n| matches!(n, Node::Tab { id } if *id == tab)) {
        nodes.remove(i);
        return true;
    }
    nodes.iter_mut().any(|n| match n {
        Node::Folder(f) => remove_from_nodes(&mut f.children, tab),
        _ => false,
    })
}

pub fn find_folder(nodes: &[Node], folder: Id) -> Option<&Folder> {
    for n in nodes {
        if let Node::Folder(f) = n {
            if f.id == folder {
                return Some(f);
            }
            if let Some(r) = find_folder(&f.children, folder) {
                return Some(r);
            }
        }
    }
    None
}

pub fn find_folder_mut(nodes: &mut [Node], folder: Id) -> Option<&mut Folder> {
    for n in nodes.iter_mut() {
        if let Node::Folder(f) = n {
            if f.id == folder {
                return Some(f);
            }
            if let Some(r) = find_folder_mut(&mut f.children, folder) {
                return Some(r);
            }
        }
    }
    None
}

pub fn take_folder(nodes: &mut Vec<Node>, folder: Id) -> Option<Folder> {
    if let Some(i) = nodes.iter().position(|n| matches!(n, Node::Folder(f) if f.id == folder)) {
        if let Node::Folder(f) = nodes.remove(i) {
            return Some(f);
        }
    }
    for n in nodes.iter_mut() {
        if let Node::Folder(f) = n {
            if let Some(r) = take_folder(&mut f.children, folder) {
                return Some(r);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_between_locations() {
        let mut s = Session::default();
        s.repair();
        let space = s.spaces[0].id;
        let a = s.new_tab("https://a.com");
        let b = s.new_tab("https://b.com");
        s.attach(a, &Location::Unpinned { space, index: 0 });
        s.attach(b, &Location::Unpinned { space, index: 0 });
        assert_eq!(s.space(space).unwrap().unpinned, vec![b, a]);
        s.detach(a);
        s.attach(a, &Location::Favorites { index: 0 });
        assert!(s.is_pinned(a));
        assert_eq!(s.locate(a), Some(Location::Favorites { index: 0 }));
        let fid = s.alloc_id();
        s.space_mut(space).unwrap().pinned.push(Node::Folder(Folder { id: fid, name: "F".into(), open: true, children: vec![], ..Default::default() }));
        s.detach(b);
        s.attach(b, &Location::Pinned { space, folder: Some(fid), index: 0 });
        assert_eq!(s.locate(b), Some(Location::Pinned { space, folder: Some(fid), index: 0 }));
        assert_eq!(s.space_tab_order(space), vec![a, b]);
        assert_eq!(s.remove_folder(space, fid), vec![b]);
    }

    #[test]
    fn private_tabs_never_saved() {
        let mut s = Session::default();
        s.repair();
        let space = s.spaces[0].id;
        let a = s.new_tab("https://a.com");
        let b = s.new_tab("https://secret.com");
        s.attach(a, &Location::Unpinned { space, index: 0 });
        s.attach(b, &Location::Unpinned { space, index: 0 });
        s.tabs.get_mut(&b).unwrap().private = true;
        s.space_mut(space).unwrap().last_tab = Some(b);
        s.windows.push(SavedWindow { space, active: Some(b), split: vec![a, b], ..Default::default() });
        let out = s.without_private();
        assert!(!out.tabs.contains_key(&b));
        assert_eq!(out.space(space).unwrap().unpinned, vec![a]);
        assert_eq!(out.space(space).unwrap().last_tab, None);
        assert_eq!(out.windows[0].active, None);
        assert_eq!(out.windows[0].split, vec![a]);
        let json = serde_json::to_string(&out).unwrap();
        assert!(!json.contains("secret.com"));
        let full = serde_json::to_string(&s).unwrap();
        assert!(!full.contains("\"private\""));
    }

    #[test]
    fn last_used_skips_tabs_never_viewed() {
        let mut s = Session::default();
        s.repair();
        let space = s.spaces[0].id;
        let viewed = s.new_tab("https://a.com");
        let background = s.new_tab("https://b.com");
        let shown = s.new_tab("https://c.com");
        for t in [viewed, background, shown] {
            s.attach(t, &Location::Unpinned { space, index: 0 });
        }
        s.tabs.get_mut(&viewed).unwrap().last_active += 10;
        s.tabs.get_mut(&shown).unwrap().last_active += 20;
        s.tabs.get_mut(&background).unwrap().created += 30;
        s.tabs.get_mut(&background).unwrap().last_active += 30;
        let skip: std::collections::HashSet<Id> = [shown].into_iter().collect();
        assert_eq!(s.last_used(space, &skip), Some(viewed));
        let skip: std::collections::HashSet<Id> = [shown, viewed].into_iter().collect();
        assert_eq!(s.last_used(space, &skip), None);
    }

    #[test]
    fn unreadable_session_is_kept_and_backup_used() {
        let dir = std::env::temp_dir().join(format!("atlas-state-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.json");
        let mut s = Session::load_at(&path);
        let space = s.spaces[0].id;
        let a = s.new_tab("https://a.com");
        s.attach(a, &Location::Unpinned { space, index: 0 });
        s.save_at(&path);
        s.save_at(&path);
        std::fs::write(&path, br#"{"spaces":[{"pinned":[{"kind":"future"}]}]}"#).unwrap();
        let loaded = Session::load_at(&path);
        assert_eq!(loaded.space(space).unwrap().unpinned, vec![a]);
        let kept = std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("session.json.broken-"));
        assert!(kept);
        std::fs::write(&path, b"").unwrap();
        assert_eq!(Session::load_at(&path).space(space).unwrap().unpinned, vec![a]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn merges_spaces_on_load() {
        let json = r##"{
            "nextId": 20,
            "tabs": { "1": { "id": 1, "url": "https://a.com" }, "2": { "id": 2, "url": "https://b.com" }, "3": { "id": 3, "url": "https://c.com" }, "4": { "id": 4, "url": "https://d.com" } },
            "profiles": [{ "id": 9, "name": "Default" }],
            "spaces": [
                { "id": 10, "name": "Work", "profile": 9, "pinned": [{ "kind": "tab", "id": 1 }], "unpinned": [2], "theme": { "color": "#e8776f" } },
                { "id": 11, "name": "Home", "profile": 9, "pinned": [{ "kind": "folder", "id": 12, "name": "F", "children": [{ "kind": "tab", "id": 3 }] }], "unpinned": [4], "lastTab": 4 }
            ],
            "activeSpace": 11,
            "windows": [{ "frame": [0, 0, 800, 600], "space": 11 }],
            "closed": [[{ "id": 5, "url": "https://e.com" }, { "in": "unpinned", "space": 11, "index": 0 }]]
        }"##;
        let s = Session::load_from_bytes(json.as_bytes());
        assert_eq!(s.spaces.len(), 1);
        let sp = &s.spaces[0];
        assert_eq!(sp.id, 10);
        assert_eq!(sp.pinned.len(), 2);
        assert_eq!(sp.unpinned, vec![2, 4]);
        assert_eq!(sp.last_tab, Some(4));
        assert_eq!(s.active_space, 10);
        assert_eq!(s.windows[0].space, 10);
        assert_eq!(s.closed[0].1, Location::Unpinned { space: 10, index: 0 });
        assert_eq!(s.tabs.len(), 4);
        assert_eq!(s.locate(3), Some(Location::Pinned { space: 10, folder: Some(12), index: 0 }));
    }
}
