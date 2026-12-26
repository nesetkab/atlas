use crate::app::{dispatch, App, Event};
use crate::state::{find_folder, find_folder_mut, take_folder, Folder, Id, Location, Node};
use crate::util::ns;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSMenu, NSMenuItem, NSView};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSString, NSTimer};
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
            M::Sub(label, items) => {
                let mi = NSMenuItem::new(mtm);
                mi.setTitle(&ns(label));
                mi.setSubmenu(Some(&build_menu(mtm, items)));
                mi
            }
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
        };
        menu.addItem(&mi);
    }
    menu
}

fn describe(items: &[M]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|m| match m {
                M::Item(label, _, _) => json!(label),
                M::Sub(label, sub) => json!({ "title": label, "items": describe(sub) }),
                M::Sep => json!("-"),
            })
            .collect(),
    )
}

pub fn dev_tab_menu(app: &App, tab: Id) -> Value {
    describe(&tab_menu(app, tab))
}

fn tab_menu(app: &App, tab: Id) -> Vec<M> {
    let Some(t) = app.session.tabs.get(&tab) else { return Vec::new() };
    let loc = app.session.locate(tab);
    let fav = matches!(loc, Some(Location::Favorites { .. }));
    let pinned = matches!(loc, Some(Location::Pinned { .. }));
    let loaded = app.runtime.get(&tab).is_some_and(|r| r.webview.is_some());
    let shown = app.windows.iter().any(|w| w.active == Some(tab));
    let drifted = t.pinned_url.as_ref().is_some_and(|p| p != &t.url);
    let mut out = vec![item("Copy Link", "copyLink", json!(tab)), M::Sep];
    if !t.private {
        if !fav {
            out.push(item(if pinned { "Unpin Tab" } else { "Pin Tab" }, "togglePin", json!(tab)));
        }
        out.push(item(if fav { "Remove from Favorites" } else { "Add to Favorites" }, "favorite", json!(tab)));
        if drifted {
            out.push(item("Go Back to Pinned URL", "resetPinned", json!(tab)));
        }
        out.push(M::Sep);
    }
    if !t.private {
        out.push(item("Rename…", "renameTab", json!(tab)));
    }
    out.push(item("Duplicate", "duplicateTab", json!(tab)));
    if app.runtime.iter().any(|(id, r)| *id != tab && r.audio && !r.muted) {
        out.push(item("Mute Other Tabs", "muteOthers", json!(tab)));
    }
    if t.url.starts_with("http") {
        let browsers: Vec<M> = crate::otherbrowsers::installed().into_iter().map(|(name, id)| item(name, "openInBrowser", json!({ "tab": tab, "bundle": id }))).collect();
        if !browsers.is_empty() {
            out.push(M::Sub("Open in".into(), browsers));
        }
        if !t.private {
            let mut site = vec![
                item(if app.keeps_awake(&t.url) { "Let It Sleep" } else { "Keep Awake" }, "toggleAwake", json!(tab)),
                item(if crate::darken::is_dark(app, &t.url) { "Stop Darkening" } else { "Darken" }, "toggleDarken", json!(tab)),
            ];
            if loaded {
                site.push(M::Sep);
                site.push(item("Clear Data and Reload", "clearSiteData", json!(tab)));
            }
            out.push(M::Sub("This Site".into(), site));
        }
    }
    if (pinned || fav) && loaded && !shown {
        out.push(item("Unload", "unloadTab", json!(tab)));
    }
    out.push(M::Sep);
    if pinned || fav {
        out.push(item("Remove from Sidebar", "removeTab", json!(tab)));
    }
    out.push(item(if pinned || fav { "Close (Unload)" } else { "Close Tab" }, "closeTabId", json!(tab)));
    if let Some((others, above, below)) = unpinned_neighbors(app, tab) {
        if !others.is_empty() {
            out.push(item("Close Other Tabs", "closeOtherTabs", json!(tab)));
        }
        if !above.is_empty() {
            out.push(item("Close Tabs Above", "closeTabsAbove", json!(tab)));
        }
        if !below.is_empty() {
            out.push(item("Close Tabs Below", "closeTabsBelow", json!(tab)));
        }
    }
    out
}

fn unpinned_neighbors(app: &App, tab: Id) -> Option<(Vec<Id>, Vec<Id>, Vec<Id>)> {
    let Some(Location::Unpinned { space, index }) = app.session.locate(tab) else { return None };
    let list = &app.session.space(space)?.unpinned;
    let others = list.iter().copied().filter(|t| *t != tab).collect();
    let above = list.iter().take(index).copied().collect();
    let below = list.iter().skip(index + 1).copied().collect();
    Some((others, above, below))
}

fn context_menu(app: &App, win: Id, target: &Value, x: f64, y: f64) {
    let id = target["id"].as_u64().unwrap_or(0);
    let items = match target["kind"].as_str().unwrap_or("") {
        "tab" => tab_menu(app, id),
        "folder" => {
            let folder = app.session.spaces.iter().find_map(|s| find_folder(&s.pinned, id));
            let open = folder.is_some_and(|f| f.open);
            let live = folder.is_some_and(|f| f.feed.is_some());
            let mut items = vec![
                item(if open { "Collapse" } else { "Expand" }, "toggleFolder", json!(id)),
                item("Rename Folder", "renameFolder", json!(id)),
                item("New Subfolder", "newFolder", json!({ "parent": id })),
                M::Sep,
                item("Delete Folder", "deleteFolder", json!(id)),
            ];
            if live {
                items.insert(1, item("Refresh Live Folder", "refreshLiveFolder", json!(id)));
            }
            items
        }
        _ => vec![item("New Tab", "newTab", Value::Null), item("New Folder", "newFolder", Value::Null)],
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
    win.and_then(|w| app.window(w)).map(|w| w.space).unwrap_or_else(|| app.session.main_space())
}

fn arg_tab(app: &App, win: Option<Id>, arg: &Value) -> Option<Id> {
    arg.as_u64().or(arg["tab"].as_u64()).or(app.active_tab(win)).filter(|t| app.session.tabs.contains_key(t))
}

fn archive_ids(app: &mut App, ids: &[Id]) {
    let mut orphaned = Vec::new();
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
            if !data.url.is_empty() && !data.private {
                app.session.archived.insert(0, data);
            }
        }
        for w in app.windows.iter_mut() {
            if w.active == Some(t) {
                w.active = None;
                orphaned.push((w.id, w.split.clone()));
            }
            w.drop_from_split(t);
        }
    }
    app.session.archived.truncate(500);
    for (win, panes) in orphaned {
        let next = panes.into_iter().find(|p| app.session.tabs.contains_key(p));
        if let Some(next) = next.filter(|_| app.window(win).is_some_and(|w| w.active.is_none())) {
            app.select_tab(win, next);
        }
    }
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
    let space = window_space(app, win);
    let parent = arg["parent"].as_u64().filter(|p| app.session.space_of_folder(*p) == Some(space));
    let id = app.session.alloc_id();
    let folder = Folder { id, name: "New Folder".into(), open: true, children: Vec::new(), ..Default::default() };
    if let Some(p) = parent {
        with_folder(app, p, |f| f.open = true);
    }
    app.session.insert_folder(space, parent, 0, folder);
    app.mark_full();
    tell(app, win, "renameFolder", json!(id));
}

fn move_folder(app: &mut App, msg: &Value) {
    let Some(id) = msg["id"].as_u64() else { return };
    let Some(space) = app.session.space_of_folder(id) else { return };
    let parent = msg["parent"].as_u64();
    let mut index = msg["index"].as_u64().unwrap_or(0) as usize;
    if let Some(p) = parent {
        let inside = app.session.space(space).and_then(|s| find_folder(&s.pinned, id)).is_some_and(|f| p == id || find_folder(&f.children, p).is_some());
        if inside || app.session.space_of_folder(p) != Some(space) {
            return;
        }
    }
    let Some(s) = app.session.space_mut(space) else { return };
    if let Some((old_parent, old_index)) = locate_folder(&s.pinned, id, None) {
        if old_parent == parent && old_index < index {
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
        t.name = src.name;
        t.private = src.private;
    }
    app.select_tab(win, id);
}

pub fn on_ui(app: &mut App, win: Id, t: &str, msg: &Value) -> bool {
    let id = msg["id"].as_u64();
    match t {
        "contextMenu" => {
            context_menu(app, win, &msg["target"], msg["x"].as_f64().unwrap_or(0.0), msg["y"].as_f64().unwrap_or(0.0));
        }
        "setFolderName" => {
            let name = msg["name"].as_str().unwrap_or("").trim().to_string();
            if let (Some(id), false) = (id, name.is_empty()) {
                with_folder(app, id, |f| f.name = name);
            }
        }
        "setTabName" => {
            let name = msg["name"].as_str().unwrap_or("").trim().chars().take(200).collect::<String>();
            if let Some(t) = id.and_then(|id| app.session.tabs.get_mut(&id)) {
                t.name = (!name.is_empty() && name != t.title).then_some(name);
                let shown: Vec<Id> = app.windows.iter().filter(|w| w.active == id).map(|w| w.id).collect();
                for w in shown {
                    app.sync_title(w);
                }
                app.mark_full();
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
        "refreshLiveFolder" => {
            if let Some(id) = arg.as_u64() {
                crate::livefolders::refresh(app, id);
            }
        }
        "newLiveFolder" => {
            if let (Some(w), Some(t)) = (win, app.active_tab(win)) {
                crate::livefolders::create_from_tab(app, w, t);
            }
        }
        "closeDuplicates" => {
            let space = window_space(app, win);
            let active = app.active_tab(win);
            let list = app.session.space(space).map(|s| s.unpinned.clone()).unwrap_or_default();
            let key = |url: &str, private: bool| format!("{}{}", if private { "p:" } else { "" }, url.trim_end_matches('#').trim_end_matches('/'));
            let mut seen: std::collections::HashMap<String, Id> = std::collections::HashMap::new();
            let mut dupes = Vec::new();
            for id in list {
                let Some(url) = app.session.tabs.get(&id).filter(|t| !t.url.is_empty()).map(|t| key(&t.url, t.private)) else { continue };
                match seen.get(&url) {
                    Some(_) if Some(id) != active => dupes.push(id),
                    Some(&first) if Some(id) == active => {
                        dupes.push(first);
                        seen.insert(url, id);
                    }
                    _ => {
                        seen.insert(url, id);
                    }
                }
            }
            for id in &dupes {
                app.close_tab(*id);
            }
            if let Some(w) = win {
                let text = match dupes.len() {
                    0 => "No duplicate tabs".to_string(),
                    1 => "Closed 1 duplicate tab".to_string(),
                    n => format!("Closed {n} duplicate tabs"),
                };
                app.send_to(w, json!({ "type": "toast", "text": text }));
            }
        }
        "openInSafari" => {
            if let Some(url) = arg_tab(app, win, arg).and_then(|t| app.session.tabs.get(&t)).map(|t| t.url.clone()).filter(|u| u.starts_with("http")) {
                crate::otherbrowsers::open(&url, "com.apple.Safari");
            }
        }
        "openInBrowser" => {
            let url = arg["tab"].as_u64().and_then(|t| app.session.tabs.get(&t)).map(|t| t.url.clone());
            if let (Some(url), Some(bundle)) = (url, arg["bundle"].as_str()) {
                crate::otherbrowsers::open(&url, bundle);
            }
        }
        "toggleAwake" => {
            if let Some(t) = arg_tab(app, win, arg).filter(|t| !app.is_private(*t)) {
                let host = app.session.tabs.get(&t).map(|d| crate::util::host_of(&d.url).to_string()).unwrap_or_default();
                if !host.is_empty() {
                    let sites = &mut app.session.settings.awake_sites;
                    let on = !sites.contains(&host);
                    if on {
                        sites.push(host.clone());
                    } else {
                        sites.retain(|h| *h != host);
                    }
                    app.request_save();
                    if let Some(w) = win {
                        let text = if on { format!("{host} stays awake in the background") } else { format!("{host} can sleep again") };
                        app.send_to(w, json!({ "type": "toast", "text": text }));
                    }
                }
            }
        }
        "renameTab" => {
            if let Some(t) = arg_tab(app, win, arg) {
                tell(app, win, "renameTab", json!(t));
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
            if let Some(url) = arg_tab(app, win, arg).and_then(|t| app.session.tabs.get(&t)).map(|t| crate::util::clean_url(&t.url)) {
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
        "closeOtherTabs" | "closeTabsAbove" | "closeTabsBelow" => {
            if let Some(t) = arg_tab(app, win, arg) {
                if let Some((others, above, below)) = unpinned_neighbors(app, t) {
                    let ids = match name {
                        "closeOtherTabs" => others,
                        "closeTabsAbove" => above,
                        _ => below,
                    };
                    if let Some(w) = win.filter(|_| !ids.is_empty()) {
                        if app.window(w).is_some_and(|bw| bw.active.is_some_and(|a| ids.contains(&a))) {
                            app.select_tab(w, t);
                        }
                    }
                    for id in ids.into_iter().rev() {
                        app.close_tab(id);
                    }
                }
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
