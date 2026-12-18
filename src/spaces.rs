use crate::app::{dispatch, App, Event};
use crate::state::{collect_nodes, find_folder, find_folder_mut, take_folder, Folder, Id, Location, Node, Profile, Space, Theme};
use crate::util::ns;
use crate::window::WindowKind;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSMenu, NSMenuItem, NSView};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSString, NSTimer, NSUUID};
use serde_json::{json, Value};
use std::cell::OnceCell;
use std::ptr::NonNull;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasContextTarget"]
    pub struct ContextTarget;

    unsafe impl NSObjectProtocol for ContextTarget {}

    impl ContextTarget {
        #[unsafe(method(atlasContext:))]
        fn atlas_context(&self, sender: &NSMenuItem) {
            let Some(obj) = sender.representedObject() else { return };
            let Some(s) = obj.downcast_ref::<NSString>() else { return };
            let Ok(v) = serde_json::from_str::<Value>(&s.to_string()) else { return };
            let name = v["name"].as_str().unwrap_or("").to_string();
            dispatch(Event::Command { name, arg: v["arg"].clone() });
        }
    }
);

thread_local! {
    static TARGET: OnceCell<Retained<ContextTarget>> = const { OnceCell::new() };
}

enum M {
    Item(String, &'static str, Value),
    Off(String),
    Sub(String, Vec<M>),
    Sep,
}

fn item(label: &str, name: &'static str, arg: Value) -> M {
    M::Item(label.to_string(), name, arg)
}

fn build_menu(mtm: MainThreadMarker, items: &[M]) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    let target = TARGET.with(|t| t.get_or_init(|| unsafe { msg_send![ContextTarget::alloc(mtm), init] }).clone());
    for it in items {
        let mi = match it {
            M::Sep => NSMenuItem::separatorItem(mtm),
            M::Item(label, name, arg) => {
                let mi = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &ns(label), Some(sel!(atlasContext:)), &ns(""))
                };
                let payload = json!({ "name": name, "arg": arg }).to_string();
                unsafe {
                    mi.setTarget(Some(&target));
                    mi.setRepresentedObject(Some(&ns(&payload) as &AnyObject));
                }
                mi
            }
            M::Off(label) => {
                let mi = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &ns(label), None, &ns("")) };
                mi.setEnabled(false);
                mi
            }
            M::Sub(label, children) => {
                let mi = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &ns(label), None, &ns("")) };
                let sub = build_menu(mtm, children);
                sub.setTitle(&ns(label));
                mi.setSubmenu(Some(&sub));
                mi
            }
        };
        menu.addItem(&mi);
    }
    menu
}

fn tab_menu(app: &App, win: Id, tab: Id) -> Vec<M> {
    let Some(t) = app.session.tabs.get(&tab) else { return Vec::new() };
    let loc = app.session.locate(tab);
    let fav = matches!(loc, Some(Location::Favorites { .. }));
    let pinned = matches!(loc, Some(Location::Pinned { .. }));
    let loaded = app.runtime.get(&tab).is_some_and(|r| r.webview.is_some());
    let shown = app.windows.iter().any(|w| w.active == Some(tab));
    let drifted = t.pinned_url.as_ref().is_some_and(|p| p != &t.url);
    let mut out = vec![item("Copy Link", "copyLink", json!(tab)), M::Sep];
    if !fav {
        out.push(item(if pinned { "Unpin Tab" } else { "Pin Tab" }, "togglePin", json!(tab)));
    }
    out.push(item(if fav { "Remove from Favorites" } else { "Add to Favorites" }, "favorite", json!(tab)));
    if drifted {
        out.push(item("Go Back to Pinned URL", "resetPinned", json!(tab)));
    }
    if !fav {
        let current = app.session.space_of_tab(tab).or(app.window(win).map(|w| w.space));
        let others: Vec<M> = app
            .session
            .spaces
            .iter()
            .filter(|s| Some(s.id) != current && !s.name.is_empty())
            .map(|s| item(&s.name, "moveToSpace", json!({ "tab": tab, "space": s.id })))
            .collect();
        out.push(M::Sub("Move to Space".into(), if others.is_empty() { vec![M::Off("No Other Spaces".into())] } else { others }));
    }
    out.push(M::Sep);
    out.push(item("Duplicate", "duplicateTab", json!(tab)));
    if (pinned || fav) && loaded && !shown {
        out.push(item("Unload", "unloadTab", json!(tab)));
    }
    out.push(M::Sep);
    if pinned || fav {
        out.push(item("Remove from Sidebar", "removeTab", json!(tab)));
    } else {
        out.push(item("Archive", "archiveTab", json!(tab)));
    }
    out.push(item(if pinned || fav { "Close (Unload)" } else { "Close Tab" }, "closeTabId", json!(tab)));
    out
}

fn space_menu(app: &App, space: Id) -> Vec<M> {
    let n = app.session.spaces.len();
    let pos = app.session.spaces.iter().position(|s| s.id == space).unwrap_or(0);
    let mut out = vec![
        item("Rename Space", "renameSpace", json!(space)),
        item("Edit Theme…", "editSpace", json!(space)),
        item("New Folder", "newFolder", json!({ "space": space })),
        M::Sep,
    ];
    if pos > 0 {
        out.push(item("Move Left", "moveSpace", json!({ "id": space, "index": pos - 1 })));
    }
    if pos + 1 < n {
        out.push(item("Move Right", "moveSpace", json!({ "id": space, "index": pos + 1 })));
    }
    if n > 1 {
        out.push(M::Sep);
        out.push(item("Delete Space…", "deleteSpace", json!(space)));
    }
    out
}

fn context_menu(app: &App, win: Id, target: &Value, x: f64, y: f64) {
    let id = target["id"].as_u64().unwrap_or(0);
    let space = target["space"].as_u64().or(app.window(win).map(|w| w.space)).unwrap_or(app.session.active_space);
    let items = match target["kind"].as_str().unwrap_or("") {
        "tab" => tab_menu(app, win, id),
        "folder" => {
            let open = app.session.spaces.iter().find_map(|s| find_folder(&s.pinned, id)).is_some_and(|f| f.open);
            vec![
                item(if open { "Collapse" } else { "Expand" }, "toggleFolder", json!(id)),
                item("Rename Folder", "renameFolder", json!(id)),
                item("New Subfolder", "newFolder", json!({ "space": space, "parent": id })),
                M::Sep,
                item("Delete Folder", "deleteFolder", json!(id)),
            ]
        }
        "space" => space_menu(app, if id == 0 { space } else { id }),
        _ => vec![
            item("New Tab", "newTab", Value::Null),
            item("New Folder", "newFolder", json!({ "space": space })),
            M::Sep,
            item("Edit Theme…", "editSpace", json!(space)),
            item("New Space…", "newSpace", Value::Null),
        ],
    };
    if items.is_empty() {
        return;
    }
    let Some(w) = app.window(win) else { return };
    let menu = build_menu(app.mtm, &items);
    let chrome = w.chrome.clone();
    let block = block2::RcBlock::new(move |_t: NonNull<NSTimer>| {
        let view: &NSView = &chrome;
        let h = view.bounds().size.height;
        let p = if view.isFlipped() { NSPoint::new(x, y) } else { NSPoint::new(x, h - y) };
        menu.popUpMenuPositioningItem_atLocation_inView(None, p, Some(view));
    });
    unsafe {
        let _ = NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.0, false, &block);
    }
}

fn tell(app: &App, win: Option<Id>, action: &str, id: Value) {
    if let Some(w) = win {
        app.send_to(w, json!({ "type": "sidebar", "action": action, "id": id }));
    }
}

fn window_space(app: &App, win: Option<Id>) -> Id {
    win.and_then(|w| app.window(w)).map(|w| w.space).unwrap_or(app.session.active_space)
}

fn arg_tab(app: &App, win: Option<Id>, arg: &Value) -> Option<Id> {
    arg.as_u64().or(arg["tab"].as_u64()).or(app.active_tab(win)).filter(|t| app.session.tabs.contains_key(t))
}

fn space_tabs(space: &Space) -> Vec<Id> {
    let mut ids = Vec::new();
    collect_nodes(&space.pinned, &mut ids);
    ids.extend(space.unpinned.iter().copied());
    ids
}

fn archive_ids(app: &mut App, ids: &[Id]) {
    for &t in ids {
        app.unload_tab(t);
        app.runtime.remove(&t);
        app.session.detach(t);
        if let Some(mut data) = app.session.tabs.remove(&t) {
            if let Some(p) = data.pinned_url.take() {
                if data.url.is_empty() {
                    data.url = p;
                }
            }
            if !data.url.is_empty() {
                app.session.archived.insert(0, data);
            }
        }
        for w in app.windows.iter_mut() {
            w.split.retain(|x| *x != t);
            if w.active == Some(t) {
                w.active = None;
            }
        }
    }
    app.session.archived.truncate(500);
    app.mark_full();
}

fn resolve_profile(app: &mut App, msg: &Value) -> Option<Id> {
    if let Some(name) = msg["newProfile"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        let id = app.session.alloc_id();
        let store = NSUUID::new().UUIDString().to_string();
        app.session.profiles.push(Profile { id, name: name.to_string(), store: Some(store) });
        return Some(id);
    }
    msg["profile"].as_u64().filter(|p| app.session.profiles.iter().any(|x| x.id == *p))
}

fn create_space(app: &mut App, win: Id, msg: &Value) {
    let profile = resolve_profile(app, msg).unwrap_or(app.session.profiles[0].id);
    let id = app.session.alloc_id();
    let theme = serde_json::from_value::<Theme>(msg["theme"].clone()).unwrap_or_default();
    let name = msg["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("Untitled").to_string();
    let icon = msg["icon"].as_str().unwrap_or("").trim().to_string();
    let cur = window_space(app, Some(win));
    let index = app.session.spaces.iter().position(|s| s.id == cur).map(|i| i + 1).unwrap_or(app.session.spaces.len());
    app.session.spaces.insert(index, Space { id, name, icon, theme, profile, ..Default::default() });
    app.switch_space(win, id);
    app.mark_full();
}

fn update_space(app: &mut App, id: Id, msg: &Value) {
    let profile = if msg.get("profile").is_some() || msg.get("newProfile").is_some() { resolve_profile(app, msg) } else { None };
    let Some(space) = app.session.space_mut(id) else { return };
    if let Some(name) = msg["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        space.name = name.to_string();
    }
    if let Some(icon) = msg["icon"].as_str() {
        space.icon = icon.trim().to_string();
    }
    if let Ok(theme) = serde_json::from_value::<Theme>(msg["theme"].clone()) {
        if msg["theme"].is_object() {
            space.theme = theme;
        }
    }
    let mut unload = Vec::new();
    if let Some(p) = profile.filter(|p| *p != space.profile) {
        space.profile = p;
        unload = space_tabs(space);
    }
    for t in unload {
        app.unload_tab(t);
    }
    app.mark_full();
}

fn delete_space(app: &mut App, id: Id) {
    if app.session.spaces.len() <= 1 {
        return;
    }
    let Some(pos) = app.session.spaces.iter().position(|s| s.id == id) else { return };
    let ids = space_tabs(&app.session.spaces[pos]);
    archive_ids(app, &ids);
    app.session.spaces.remove(pos);
    let fallback = app.session.spaces[pos.min(app.session.spaces.len() - 1)].id;
    if app.session.active_space == id {
        app.session.active_space = fallback;
    }
    let wins: Vec<Id> = app.windows.iter().filter(|w| w.space == id).map(|w| w.id).collect();
    for w in wins {
        app.switch_space(w, fallback);
    }
    app.mark_full();
}

fn move_space(app: &mut App, id: Id, index: usize) {
    let Some(pos) = app.session.spaces.iter().position(|s| s.id == id) else { return };
    let s = app.session.spaces.remove(pos);
    let i = index.min(app.session.spaces.len());
    app.session.spaces.insert(i, s);
    app.mark_full();
}

fn locate_folder(nodes: &[Node], folder: Id, parent: Option<Id>) -> Option<(Option<Id>, usize)> {
    for (i, n) in nodes.iter().enumerate() {
        if let Node::Folder(f) = n {
            if f.id == folder {
                return Some((parent, i));
            }
            if let Some(r) = locate_folder(&f.children, folder, Some(f.id)) {
                return Some(r);
            }
        }
    }
    None
}

fn with_folder(app: &mut App, id: Id, f: impl FnOnce(&mut Folder)) {
    let Some(space) = app.session.space_of_folder(id) else { return };
    if let Some(folder) = app.session.space_mut(space).and_then(|s| find_folder_mut(&mut s.pinned, id)) {
        f(folder);
    }
    app.mark_full();
}

fn new_folder(app: &mut App, win: Option<Id>, arg: &Value) {
    let space = arg["space"].as_u64().filter(|s| app.session.space(*s).is_some()).unwrap_or(window_space(app, win));
    let parent = arg["parent"].as_u64().filter(|p| app.session.space_of_folder(*p) == Some(space));
    let id = app.session.alloc_id();
    let folder = Folder { id, name: "New Folder".into(), open: true, children: Vec::new() };
    if let Some(p) = parent {
        with_folder(app, p, |f| f.open = true);
    }
    app.session.insert_folder(space, parent, 0, folder);
    if let Some(w) = win {
        if app.window(w).is_some_and(|bw| bw.space != space && bw.kind == WindowKind::Normal) {
            app.switch_space(w, space);
        }
    }
    app.mark_full();
    tell(app, win, "renameFolder", json!(id));
}

fn move_folder(app: &mut App, msg: &Value) {
    let Some(id) = msg["id"].as_u64() else { return };
    let Some(from_space) = app.session.space_of_folder(id) else { return };
    let space = msg["space"].as_u64().filter(|s| app.session.space(*s).is_some()).unwrap_or(from_space);
    let parent = msg["parent"].as_u64();
    let mut index = msg["index"].as_u64().unwrap_or(0) as usize;
    if let Some(p) = parent {
        let inside = app.session.space(from_space).and_then(|s| find_folder(&s.pinned, id)).is_some_and(|f| p == id || find_folder(&f.children, p).is_some());
        if inside || app.session.space_of_folder(p) != Some(space) {
            return;
        }
    }
    let Some(s) = app.session.space_mut(from_space) else { return };
    if let Some((old_parent, old_index)) = locate_folder(&s.pinned, id, None) {
        if from_space == space && old_parent == parent && old_index < index {
            index -= 1;
        }
    }
    let Some(folder) = take_folder(&mut s.pinned, id) else { return };
    app.session.insert_folder(space, parent, index, folder);
    app.mark_full();
}

fn favorite(app: &mut App, win: Option<Id>, tab: Id) {
    match app.session.locate(tab) {
        Some(Location::Favorites { .. }) => {
            let space = window_space(app, win);
            let index = app.session.space(space).map(|s| s.pinned.len()).unwrap_or(0);
            app.move_tab(tab, Location::Pinned { space, folder: None, index });
        }
        Some(_) => {
            let index = app.session.favorites.len();
            app.move_tab(tab, Location::Favorites { index });
        }
        None => {}
    }
}

fn move_to_space(app: &mut App, tab: Id, space: Id) {
    if app.session.space(space).is_none() {
        return;
    }
    let to = match app.session.locate(tab) {
        Some(Location::Pinned { space: s, .. }) if s != space => {
            Location::Pinned { space, folder: None, index: app.session.space(space).map(|s| s.pinned.len()).unwrap_or(0) }
        }
        Some(Location::Unpinned { space: s, .. }) if s != space => Location::Unpinned { space, index: 0 },
        _ => return,
    };
    let from_profile = app.session.space_of_tab(tab).map(|s| app.session.profile_of_space(s));
    app.move_tab(tab, to);
    if from_profile != Some(app.session.profile_of_space(space)) {
        app.unload_tab(tab);
    }
    if let Some(s) = app.session.space_mut(space) {
        s.last_tab = Some(tab);
    }
    app.mark_full();
}

fn duplicate(app: &mut App, win: Id, tab: Id) {
    let Some(src) = app.session.tabs.get(&tab).cloned() else { return };
    let loc = match app.session.locate(tab) {
        Some(Location::Unpinned { space, index }) => Location::Unpinned { space, index: index + 1 },
        _ => Location::Unpinned { space: window_space(app, Some(win)), index: 0 },
    };
    let id = app.create_tab(win, &src.url, Some(loc));
    if let Some(t) = app.session.tabs.get_mut(&id) {
        t.title = src.title;
        t.favicon = src.favicon;
    }
    app.select_tab(win, id);
}

pub fn on_ui(app: &mut App, win: Id, t: &str, msg: &Value) -> bool {
    let id = msg["id"].as_u64();
    match t {
        "contextMenu" => {
            context_menu(app, win, &msg["target"], msg["x"].as_f64().unwrap_or(0.0), msg["y"].as_f64().unwrap_or(0.0));
        }
        "createSpace" => create_space(app, win, msg),
        "updateSpace" => {
            if let Some(id) = id {
                update_space(app, id, msg);
            }
        }
        "deleteSpace" => {
            if let Some(id) = id {
                delete_space(app, id);
            }
        }
        "moveSpace" => {
            if let Some(id) = id {
                move_space(app, id, msg["index"].as_u64().unwrap_or(0) as usize);
            }
        }
        "setFolderName" => {
            let name = msg["name"].as_str().unwrap_or("").trim().to_string();
            if let (Some(id), false) = (id, name.is_empty()) {
                with_folder(app, id, |f| f.name = name);
            }
        }
        "setFolderOpen" => {
            if let Some(id) = id {
                let open = msg["open"].as_bool().unwrap_or(true);
                with_folder(app, id, |f| f.open = open);
            }
        }
        "moveFolder" => move_folder(app, msg),
        _ => return false,
    }
    true
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, arg: &Value) -> bool {
    match name {
        "favorite" => {
            if let Some(t) = arg_tab(app, win, arg) {
                favorite(app, win, t);
            }
        }
        "newSpace" => tell(app, win, "newSpace", Value::Null),
        "editSpace" | "renameSpace" | "deleteSpace" => {
            let id = arg.as_u64().unwrap_or(window_space(app, win));
            if name == "deleteSpace" && app.session.spaces.len() <= 1 {
                return true;
            }
            tell(app, win, name, json!(id));
        }
        "moveSpace" => {
            if let Some(id) = arg["id"].as_u64() {
                move_space(app, id, arg["index"].as_u64().unwrap_or(0) as usize);
            }
        }
        "newFolder" => new_folder(app, win, arg),
        "toggleFolder" => {
            if let Some(id) = arg.as_u64() {
                with_folder(app, id, |f| f.open = !f.open);
            }
        }
        "renameFolder" => {
            if let Some(id) = arg.as_u64() {
                tell(app, win, "renameFolder", json!(id));
            }
        }
        "deleteFolder" => {
            if let Some(id) = arg.as_u64() {
                if let Some(space) = app.session.space_of_folder(id) {
                    let ids = app.session.remove_folder(space, id);
                    archive_ids(app, &ids);
                }
            }
        }
        "moveToSpace" => {
            let space = arg["space"].as_u64();
            let tab = arg["tab"].as_u64().or(app.active_tab(win));
            if let (Some(t), Some(s)) = (tab, space) {
                move_to_space(app, t, s);
            }
        }
        "duplicateTab" => {
            if let (Some(t), Some(w)) = (arg_tab(app, win, arg), win) {
                duplicate(app, w, t);
            }
        }
        "resetPinned" => {
            if let Some(t) = arg_tab(app, win, arg) {
                if let Some(url) = app.session.tabs.get(&t).and_then(|d| d.pinned_url.clone()) {
                    app.navigate(t, &url);
                }
            }
        }
        "copyLink" => {
            if let Some(url) = arg_tab(app, win, arg).and_then(|t| app.session.tabs.get(&t)).map(|t| t.url.clone()) {
                app.copy_text(&url);
                if let Some(w) = win {
                    app.send_to(w, json!({ "type": "toast", "text": "Copied link to clipboard" }));
                }
            }
        }
        "closeTabId" => {
            if let Some(t) = arg_tab(app, win, arg) {
                app.close_tab(t);
            }
        }
        "removeTab" => {
            if let Some(t) = arg_tab(app, win, arg) {
                archive_ids(app, &[t]);
            }
        }
        _ => return false,
    }
    true
}

pub fn init() {}
