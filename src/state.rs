use crate::util::{data_dir, now_ms};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Id = u64;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct TabData {
    pub id: Id,
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub pinned_url: Option<String>,
    pub last_active: u64,
    pub created: u64,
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
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Theme {
    pub color: String,
    pub secondary: Option<String>,
    pub mode: String,
    pub intensity: f32,
}

impl Default for Theme {
    fn default() -> Self {
        Self { color: "#8fa4c4".into(), secondary: None, mode: "auto".into(), intensity: 0.6 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Space {
    pub id: Id,
    pub name: String,
    pub icon: String,
    pub theme: Theme,
    pub profile: Id,
    pub pinned: Vec<Node>,
    pub unpinned: Vec<Id>,
    pub last_tab: Option<Id>,
    pub ephemeral: bool,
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
    pub block_allowlist: Vec<String>,
    pub auto_pip: bool,
    pub site_zoom: BTreeMap<String, f64>,
    pub atc_rules: Vec<crate::atc::AtcRule>,
    pub atc_typed: bool,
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
            block_allowlist: Vec::new(),
            auto_pip: true,
            site_zoom: BTreeMap::new(),
            atc_rules: Vec::new(),
            atc_typed: false,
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
        Self::load_from_bytes(&std::fs::read(Self::path()).unwrap_or_default())
    }

    pub fn load_from_bytes(bytes: &[u8]) -> Session {
        let mut s = serde_json::from_slice::<Session>(bytes).unwrap_or_default();
        s.repair();
        s
    }

    pub fn save(&self) {
        let path = Self::path();
        let tmp = path.with_extension("json.tmp");
        if let Ok(bytes) = serde_json::to_vec(self) {
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    pub fn alloc_id(&mut self) -> Id {
        self.next_id += 1;
        self.next_id
    }

    fn repair(&mut self) {
        self.version = 1;
        if self.profiles.is_empty() {
            let id = self.alloc_id();
            self.profiles.push(Profile { id, name: "Default".into(), store: None });
        }
        if self.spaces.is_empty() {
            let profile = self.profiles[0].id;
            let id = self.alloc_id();
            self.spaces.push(Space {
                id,
                name: "Personal".into(),
                icon: "P".into(),
                theme: Theme::default(),
                profile,
                ..Default::default()
            });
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
        if !self.spaces.iter().any(|s| s.id == self.active_space) {
            self.active_space = self.spaces[0].id;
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
        s.space_mut(space).unwrap().pinned.push(Node::Folder(Folder { id: fid, name: "F".into(), open: true, children: vec![] }));
        s.detach(b);
        s.attach(b, &Location::Pinned { space, folder: Some(fid), index: 0 });
        assert_eq!(s.locate(b), Some(Location::Pinned { space, folder: Some(fid), index: 0 }));
        assert_eq!(s.space_tab_order(space), vec![a, b]);
        assert_eq!(s.remove_folder(space, fid), vec![b]);
    }
}
