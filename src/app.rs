use crate::state::{Id, Location, Session, TabData};
use crate::tab;
use crate::util::{host_of, now_ms, resolve_input};
use crate::window::{BrowserWindow, WindowKind};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSApplicationTerminateReply, NSMenu, NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager, NSArray, NSNotification, NSObject, NSObjectProtocol, NSRect, NSURL};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

pub enum Event {
    Launched,
    Ui { window: Id, msg: Value },
    Command { name: String, arg: Value },
    Tab { tab: Id, ev: TabEvent },
    Window { window: Id, ev: WindowEvent },
    OpenUrls(Vec<String>),
    DownloadsChanged,
    Tick,
    Reopen,
    Terminate,
    Async(Box<dyn FnOnce(&mut App)>),
}

pub enum TabEvent {
    Title(String),
    Url(String),
    Progress(f64),
    Loading(bool),
    History { back: bool, forward: bool },
    Favicon(String),
    Audio(bool),
    Capture { camera: u8, mic: u8 },
    Dirty(bool),
    Hover(String),
    Internal(Value),
    OpenUrl { url: String, foreground: bool },
    Finished,
    Failed { message: String, url: String, code: isize },
    Crashed,
    CloseRequested,
}

pub enum WindowEvent {
    Resized,
    Closed,
    Focused,
    Lights,
    Fullscreen(crate::window::Fullscreen),
}

impl TabRuntime {
    pub fn busy(&self) -> bool {
        self.audio || self.camera > 0 || self.mic > 0
    }
}

#[derive(Default)]
pub struct TabRuntime {
    pub webview: Option<Retained<WKWebView>>,
    pub loading: bool,
    pub progress: f64,
    pub back: bool,
    pub forward: bool,
    pub audio: bool,
    pub camera: u8,
    pub mic: u8,
    pub muted: bool,
    pub crashed: bool,
    pub error: Option<String>,
    pub zoom: f64,
    pub last_shown: Option<Instant>,
    pub dirty: bool,
    pub saved: Option<(String, Retained<objc2::runtime::AnyObject>)>,
    pub icons: HashMap<String, String>,
}

pub struct App {
    pub mtm: MainThreadMarker,
    pub session: Session,
    pub windows: Vec<BrowserWindow>,
    pub runtime: HashMap<Id, TabRuntime>,
    pub key_window: Option<Id>,
    dirty_full: bool,
    dirty_tabs: HashSet<Id>,
    save_pending: bool,
    last_tick_save: Instant,
    ticks: u64,
    closed_states: HashMap<Id, (String, Retained<objc2::runtime::AnyObject>)>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static LAUNCH_URLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub fn dispatch(ev: Event) {
    QUEUE.with(|q| q.borrow_mut().push_back(ev));
    if BUSY.with(|b| b.replace(true)) {
        return;
    }
    loop {
        let Some(ev) = QUEUE.with(|q| q.borrow_mut().pop_front()) else { break };
        APP.with(|a| {
            if let Some(app) = a.borrow_mut().as_mut() {
                app.handle(ev);
            }
        });
    }
    APP.with(|a| {
        if let Some(app) = a.borrow_mut().as_mut() {
            app.flush();
        }
    });
    BUSY.with(|b| b.set(false));
}

pub fn key_window_kind() -> Option<WindowKind> {
    APP.with(|a| a.try_borrow().ok()?.as_ref()?.windows.iter().find(|w| w.is_key()).map(|w| w.kind))
}

pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    if BUSY.with(|b| b.replace(true)) {
        return None;
    }
    let r = APP.with(|a| a.borrow_mut().as_mut().map(f));
    BUSY.with(|b| b.set(false));
    dispatch(Event::Tick);
    r
}

pub fn create_popup_tab(opener: Id, config: &WKWebViewConfiguration, url: String, popup: Option<(Option<f64>, Option<f64>)>) -> Option<Retained<WKWebView>> {
    with_app(|app| app.open_popup(opener, config, url, popup)).flatten()
}

pub fn create_menu_tab(opener: Id, config: &WKWebViewConfiguration, url: String, mode: crate::ctxmenu::OpenIn) -> Option<Retained<WKWebView>> {
    with_app(|app| app.open_menu_tab(opener, config, url, mode)).flatten()
}

fn reset_meta(t: &mut TabData, url: &str) {
    t.title.clear();
    if host_of(&t.url) != host_of(url) {
        t.favicon = None;
    }
}

impl App {
    fn new(mtm: MainThreadMarker) -> Self {
        App {
            mtm,
            session: {
                let mut s = Session::load();
                if let Some(e) = crate::search::ENGINES.iter().find(|e| e.search == s.settings.search_engine) {
                    s.settings.search_engine = e.id.to_string();
                }
                s
            },
            windows: Vec::new(),
            runtime: HashMap::new(),
            key_window: None,
            dirty_full: true,
            dirty_tabs: HashSet::new(),
            save_pending: false,
            last_tick_save: Instant::now(),
            ticks: 0,
            closed_states: HashMap::new(),
        }
    }

    fn handle(&mut self, ev: Event) {
        match ev {
            Event::Launched => {
                crate::sessioncookies::restore(self.mtm);
                crate::darken::sync(self);
                crate::downloads::set_ask(self.session.settings.ask_downloads);
                crate::tab::set_block_autoplay(self.session.settings.block_autoplay);
                crate::hotkey::sync(self);
                crate::applinks::adopt_search_mail(self);
                crate::mediaperm::import_from_search();
                crate::hud::after(8.0, || dispatch(Event::Async(Box::new(|app: &mut App| crate::favicons::fill_missing(app)))));
                if !crate::dev::background() {
                    crate::hud::after(120.0, crate::extensions::install::check_updates);
                }
                let args: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with('-')).collect();
                let pending: Vec<String> = LAUNCH_URLS.with(|l| std::mem::take(&mut *l.borrow_mut()));
                let w = match crate::views::restore_windows(self) {
                    Some(w) => w,
                    None => {
                        let space = self.session.main_space();
                        let w = self.open_window(WindowKind::Normal, space);
                        if let Some(t) = self.session.space(space).and_then(|s| s.last_tab) {
                            self.select_tab(w, t);
                        }
                        w
                    }
                };
                crate::views::restore_little(self);
                if let Some(bw) = self.window(w) {
                    bw.window.makeKeyAndOrderFront(None);
                }
                self.key_window = Some(w);
                for a in args {
                    let url = self.resolve(&a);
                    self.open_in_new_tab(w, &url, true);
                }
                if !pending.is_empty() {
                    self.handle(Event::OpenUrls(pending));
                }
            }
            Event::Ui { window, msg } => self.on_ui(window, msg),
            Event::Command { name, arg } => {
                let w = self.target_window();
                self.command(w, &name, &arg);
            }
            Event::Tab { tab, ev } => self.on_tab(tab, ev),
            Event::Window { window, ev } => self.on_window(window, ev),
            Event::OpenUrls(urls) => {
                let (apps, urls): (Vec<String>, Vec<String>) = urls.into_iter().partition(|u| u.starts_with("atlas-app:"));
                for launch in &apps {
                    crate::webapps::open(self, launch);
                }
                let urls = crate::atc::route_external(self, urls);
                if urls.is_empty() {
                    return;
                }
                if self.session.settings.little_arc_external {
                    for url in urls {
                        crate::views::open_little(self, &url);
                    }
                    return;
                }
                let w = crate::views::normal_window(self);
                for url in urls {
                    self.open_in_new_tab(w, &url, true);
                }
                if let Some(bw) = self.window(w) {
                    bw.window.makeKeyAndOrderFront(None);
                }
            }
            Event::DownloadsChanged => {
                crate::downloads::sync_badge(self.mtm);
                self.push_downloads();
            }
            Event::Tick => self.tick(),
            Event::Reopen => {
                if !self.windows.iter().any(|w| w.kind == WindowKind::Normal) {
                    let space = self.session.main_space();
                    let w = self.open_window(WindowKind::Normal, space);
                    if let Some(t) = self.session.space(space).and_then(|s| s.last_tab) {
                        self.select_tab(w, t);
                    }
                }
            }
            Event::Terminate => {
                crate::downloads::cancel_all();
                crate::sessioncookies::snapshot(self.mtm);
                crate::tabstate::save(self);
                self.save_now();
            }
            Event::Async(f) => f(self),
        }
    }

    pub fn mark_full(&mut self) {
        self.dirty_full = true;
        self.save_pending = true;
    }

    pub fn mark_tab(&mut self, tab: Id) {
        self.dirty_tabs.insert(tab);
    }

    fn sync_top(&self) {
        let (sw, right) = (self.session.settings.sidebar_width, self.session.settings.sidebar_right);
        for w in &self.windows {
            let Some(top) = &w.top else { continue };
            let tab = w.active.and_then(|t| self.session.tabs.get(&t));
            let strip = w.top_strip(sw, right).filter(|_| tab.is_some());
            let (url, title) = tab.map_or(("", ""), |d| (d.url.as_str(), d.title.as_str()));
            let rt = w.active.and_then(|t| self.runtime.get(&t));
            let progress = rt.filter(|r| r.loading).map(|r| r.progress);
            let nav = rt.map_or((false, false), |r| (r.back, r.forward));
            top.update(strip, url, title, progress, nav, w.backdrop.tone());
        }
    }

    fn flush(&mut self) {
        self.flush_chrome();
        self.sync_top();
        crate::handoff::sync(self);
    }

    fn flush_chrome(&mut self) {
        crate::extensions::sync(self);
        if self.dirty_full {
            self.dirty_full = false;
            self.dirty_tabs.clear();
            self.layout_all();
            let mut shared: Option<String> = None;
            for w in &self.windows {
                if w.ready {
                    let data = shared.get_or_insert_with(|| self.shared_state());
                    let payload = format!("{{\"type\":\"state\",\"window\":{},\"data\":{}}}", self.window_json(w), data);
                    crate::bench::count("state", payload.len());
                    w.chrome.send(&payload);
                }
            }
        } else if !self.dirty_tabs.is_empty() {
            let tabs: serde_json::Map<String, Value> =
                self.dirty_tabs.drain().collect::<Vec<_>>().into_iter().filter_map(|id| Some((id.to_string(), self.tab_json(id)?))).collect();
            if !tabs.is_empty() {
                let payload = json!({ "type": "tabs", "tabs": tabs }).to_string();
                crate::bench::count("tabs", payload.len());
                for w in self.windows.iter().filter(|w| w.ready) {
                    w.chrome.send(&payload);
                }
            }
        }
    }

    fn tab_json(&self, id: Id) -> Option<Value> {
        let t = self.session.tabs.get(&id)?;
        let rt = self.runtime.get(&id);
        Some(json!({
            "id": id,
            "url": t.url,
            "title": t.title,
            "favicon": t.favicon,
            "pinnedUrl": t.pinned_url,
            "name": t.name,
            "unread": t.unread,
            "loading": rt.is_some_and(|r| r.loading),
            "progress": rt.map_or(0.0, |r| r.progress),
            "back": rt.is_some_and(|r| r.back),
            "forward": rt.is_some_and(|r| r.forward),
            "audio": rt.is_some_and(|r| r.audio),
            "camera": rt.map_or(0, |r| r.camera),
            "mic": rt.map_or(0, |r| r.mic),
            "muted": rt.is_some_and(|r| r.muted),
            "loaded": rt.is_some_and(|r| r.webview.is_some()),
            "crashed": rt.is_some_and(|r| r.crashed),
            "error": rt.and_then(|r| r.error.clone()),
            "lastActive": t.last_active,
            "private": t.private,
        }))
    }

    fn shared_state(&self) -> String {
        let tabs: serde_json::Map<String, Value> = self.session.tabs.keys().filter_map(|id| Some((id.to_string(), self.tab_json(*id)?))).collect();
        json!({
            "spaces": self.session.spaces,
            "favorites": self.session.favorites,
            "profiles": self.session.profiles,
            "tabs": tabs,
            "settings": self.session.settings,
            "archived": self.session.archived.iter().take(100).collect::<Vec<_>>(),
            "closedCount": self.session.closed.len(),
        })
        .to_string()
    }

    pub fn send_window(&self, win: Id) {
        if let Some(w) = self.window(win).filter(|w| w.ready) {
            w.chrome.send(&json!({ "type": "window", "window": self.window_json(w) }).to_string());
        }
    }

    pub fn request_save(&mut self) {
        self.save_pending = true;
    }

    pub fn is_private(&self, tab: Id) -> bool {
        self.session.tabs.get(&tab).is_some_and(|t| t.private)
    }

    pub fn set_private(&mut self, tab: Id, on: bool) {
        if let Some(t) = self.session.tabs.get_mut(&tab) {
            t.private = on;
        }
    }

    pub fn wipe_private_if_unused(&mut self) {
        if !self.session.tabs.values().any(|t| t.private) {
            tab::wipe_store(tab::PRIVATE_STORE, self.mtm);
        }
    }

    pub fn open_private_tab(&mut self, win: Id, url: &str) -> Id {
        let id = self.session.new_tab(url);
        self.set_private(id, true);
        let space = self.window(win).map(|w| w.space).unwrap_or_else(|| self.session.main_space());
        self.session.attach(id, &Location::Unpinned { space, index: 0 });
        self.select_tab(win, id);
        id
    }

    fn window_json(&self, w: &BrowserWindow) -> Value {
        let r = w.content_rect(self.session.settings.sidebar_width, self.session.settings.sidebar_right);
        let mut v = json!({
            "id": w.id,
            "kind": w.kind.name(),
            "space": w.space,
            "active": w.active,
            "split": w.split,
            "sidebarVisible": w.sidebar_visible,
            "onTop": w.window.level() > 0,
            "overlay": w.overlay,
            "fullscreen": w.is_fullscreen(),
            "lights": w.lights_width(),
            "content": [r.origin.x, r.origin.y, r.size.width, r.size.height],
        });
        if let (Some(obj), Value::Object(extra)) = (v.as_object_mut(), crate::views::window_extra(self, w)) {
            obj.extend(extra);
        }
        v
    }

    pub fn window(&self, id: Id) -> Option<&BrowserWindow> {
        self.windows.iter().find(|w| w.id == id)
    }

    pub fn window_mut(&mut self, id: Id) -> Option<&mut BrowserWindow> {
        self.windows.iter_mut().find(|w| w.id == id)
    }

    pub fn target_window(&self) -> Option<Id> {
        self.windows
            .iter()
            .find(|w| w.is_key())
            .map(|w| w.id)
            .or(self.key_window.filter(|k| self.window(*k).is_some()))
            .or(self.windows.first().map(|w| w.id))
    }

    pub fn open_window(&mut self, kind: WindowKind, space: Id) -> Id {
        let frame = crate::views::cascade_frame(self, kind);
        self.open_window_with(kind, space, frame)
    }

    pub fn open_window_with(&mut self, kind: WindowKind, space: Id, frame: Option<NSRect>) -> Id {
        self.open_window_shown(kind, space, frame, true)
    }

    pub fn open_window_shown(&mut self, kind: WindowKind, space: Id, frame: Option<NSRect>, show: bool) -> Id {
        let id = self.session.alloc_id();
        crate::bench::mark("window-create");
        let (sw, right) = (self.session.settings.sidebar_width, self.session.settings.sidebar_right);
        let w = BrowserWindow::new(id, kind, space, frame, self.mtm, |window, backdrop, bounds| {
            let sidebar = kind == WindowKind::Normal;
            backdrop.layout(vec![crate::backdrop::Card { rect: crate::window::content_rect_in(kind, bounds, sidebar, sw, right), active: false }]);
            if !show {
                crate::dev::park(window);
                return;
            }
            crate::dev::front(window);
            window.displayIfNeeded();
            objc2_quartz_core::CATransaction::flush();
            crate::bench::mark("window-shown");
        });
        crate::bench::mark("window-built");
        if show {
            crate::dev::front(&w.window);
            self.key_window = Some(id);
        }
        crate::bench::mark("window");
        self.windows.push(w);
        self.mark_full();
        id
    }

    fn layout_all(&mut self) {
        let ids: Vec<Id> = self.windows.iter().map(|w| w.id).collect();
        for id in ids {
            self.layout(id);
        }
    }

    pub fn layout(&mut self, win: Id) {
        let (sw, right) = (self.session.settings.sidebar_width, self.session.settings.sidebar_right);
        let tabs = &self.session.tabs;
        let Some(w) = self.windows.iter_mut().find(|w| w.id == win) else { return };
        w.split.retain(|t| tabs.contains_key(t));
        if w.split.len() < 2 {
            w.split.clear();
        }
        let frames = w.tab_frames(sw, right);
        let content = w.content_rect(sw, right);
        let mut mounts = Vec::new();
        for (tab, frame) in &frames {
            if let Some(wv) = self.ensure_webview(*tab, win) {
                mounts.push((*tab, *frame, wv));
            }
        }
        let mut stolen = false;
        for (tab, _, _) in &mounts {
            if let Some(rt) = self.runtime.get_mut(tab) {
                rt.last_shown = Some(Instant::now());
            }
            for other in self.windows.iter_mut().filter(|o| o.id != win) {
                if other.mounted.iter().any(|(m, _)| m == tab) {
                    other.unmount(*tab);
                }
                if other.visible_tabs().contains(tab) {
                    other.split.retain(|t| t != tab);
                    if other.split.len() < 2 {
                        other.split.clear();
                    }
                    if other.active == Some(*tab) {
                        other.active = other.split.first().copied();
                    }
                    stolen = true;
                }
            }
        }
        let mtm = self.mtm;
        if let Some(w) = self.window_mut(win) {
            w.mount(&mounts);
            let added = w.sync_dividers(&frames, mtm);
            crate::views::after_layout(w, content, added);
            w.place_chrome(sw, right);
            w.layout_backdrop(&frames, content);
        }
        if stolen {
            self.dirty_full = true;
        }
        crate::content::on_layout(self, win);
        self.sync_title(win);
    }

    pub fn place_lights(&self, win: Id) {
        if let Some(w) = self.window(win) {
            w.place_traffic_lights(self.session.settings.sidebar_width, self.session.settings.sidebar_right);
        }
    }

    pub fn sync_title(&self, win: Id) {
        let Some(w) = self.window(win) else { return };
        let title = w
            .active
            .and_then(|t| self.session.tabs.get(&t))
            .map(|t| t.name.clone().unwrap_or_else(|| if t.title.is_empty() { host_of(&t.url).to_string() } else { t.title.clone() }))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Atlas".into());
        if w.window.title().to_string() != title {
            w.window.setTitle(&crate::util::ns(&title));
            self.place_lights(win);
        }
    }

    fn profile_store_for(&self, tab: Id, win: Id) -> Option<String> {
        if self.is_private(tab) {
            return Some(tab::PRIVATE_STORE.into());
        }
        let space = self.session.space_of_tab(tab).or(self.window(win).map(|w| w.space))?;
        let profile = self.session.profile_of_space(space);
        self.session.profiles.iter().find(|p| p.id == profile).and_then(|p| p.store.clone())
    }

    pub fn ensure_webview(&mut self, tab: Id, win: Id) -> Option<Retained<WKWebView>> {
        if let Some(wv) = self.runtime.get(&tab).and_then(|r| r.webview.clone()) {
            return Some(wv);
        }
        let url = self.session.tabs.get(&tab)?.url.clone();
        let store = self.profile_store_for(tab, win);
        let ds = tab::data_store(store.as_deref(), self.mtm);
        let config = crate::extensions::page_configuration(&url).unwrap_or_else(|| tab::new_configuration(&ds, self.mtm));
        let wv = tab::make_webview(tab, &config, self.mtm);
        let saved = self.runtime.get_mut(&tab).and_then(|r| r.saved.take()).filter(|(u, _)| *u == url).map(|(_, s)| s);
        match saved.or_else(|| crate::tabstate::load(tab, &url)) {
            Some(state) => unsafe { wv.setInteractionState(Some(&state)) },
            None if !url.is_empty() => tab::load(&wv, &url),
            None => {}
        }
        let rt = self.runtime.entry(tab).or_default();
        rt.webview = Some(wv.clone());
        rt.last_shown.get_or_insert_with(Instant::now);
        rt.dirty = false;
        rt.crashed = false;
        rt.error = None;
        rt.zoom = crate::content::site_zoom(&self.session.settings, &url);
        if rt.zoom != 1.0 {
            unsafe { wv.setPageZoom(rt.zoom) };
        }
        self.mark_tab(tab);
        Some(wv)
    }

    pub fn unload_tab(&mut self, tab: Id) {
        for w in self.windows.iter_mut() {
            w.unmount(tab);
        }
        let url = self.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
        if let Some(rt) = self.runtime.get_mut(&tab) {
            if let Some(wv) = rt.webview.take() {
                rt.saved = unsafe { wv.interactionState() }.map(|s| (url, s));
                tab::destroy(&wv);
            }
            rt.loading = false;
            rt.progress = 0.0;
            rt.audio = false;
            rt.camera = 0;
            rt.mic = 0;
            rt.dirty = false;
        }
        self.mark_tab(tab);
    }

    fn keeps_history(&self, tab: Id) -> bool {
        self.webview(tab).is_some_and(|wv| unsafe { wv.configuration().websiteDataStore().isPersistent() })
    }

    fn webview(&self, tab: Id) -> Option<Retained<WKWebView>> {
        self.runtime.get(&tab).and_then(|r| r.webview.clone())
    }

    pub fn active_tab(&self, win: Option<Id>) -> Option<Id> {
        win.and_then(|w| self.window(w)).and_then(|w| w.peek.as_ref().map(|p| p.tab).or(w.active))
    }

    pub fn select_tab(&mut self, win: Id, tab: Id) {
        if !self.session.tabs.contains_key(&tab) {
            return;
        }
        let win = crate::views::route_select(self, win, tab);
        crate::views::before_select(self, win, tab);
        if let Some(space) = self.session.space_of_tab(tab).or(self.window(win).map(|w| w.space)) {
            if let Some(s) = self.session.space_mut(space) {
                s.last_tab = Some(tab);
            }
        }
        if let Some(t) = self.session.tabs.get_mut(&tab) {
            t.unread = false;
            t.last_active = now_ms();
        }
        let prev = self.window(win).and_then(|w| w.active);
        crate::content::on_select(self, win, prev, tab);
        if let Some(w) = self.window_mut(win) {
            w.active = Some(tab);
        }
        crate::features::on_select(self, win, tab);
        self.layout(win);
        if let Some(w) = self.window(win) {
            if !w.overlay {
                w.focus_content();
            }
        }
        self.mark_full();
    }

    pub fn create_tab(&mut self, win: Id, url: &str, loc: Option<Location>) -> Id {
        let id = self.session.new_tab(url);
        let space = self.window(win).map(|w| w.space).unwrap_or_else(|| self.session.main_space());
        let loc = loc.unwrap_or(Location::Unpinned { space, index: 0 });
        self.session.attach(id, &loc);
        self.mark_full();
        id
    }

    pub fn open_in_new_tab(&mut self, win: Id, url: &str, foreground: bool) -> Id {
        let id = self.create_tab(win, url, None);
        if foreground {
            self.select_tab(win, id);
        } else {
            self.ensure_webview(id, win);
        }
        id
    }

    fn open_popup(&mut self, opener: Id, config: &WKWebViewConfiguration, url: String, popup: Option<(Option<f64>, Option<f64>)>) -> Option<Retained<WKWebView>> {
        if let Some(size) = popup {
            return crate::views::open_popup_window(self, opener, config, &url, size);
        }
        let win = self.windows.iter().find(|w| w.shown_tabs().contains(&opener)).map(|w| w.id).or(self.target_window())?;
        let loc = match self.session.locate(opener) {
            Some(Location::Unpinned { space, index }) => Location::Unpinned { space, index: index + 1 },
            _ => Location::Unpinned { space: self.window(win)?.space, index: 0 },
        };
        let id = self.session.new_tab(&url);
        self.set_private(id, self.is_private(opener));
        self.session.attach(id, &loc);
        let wv = tab::make_webview(id, config, self.mtm);
        let rt = self.runtime.entry(id).or_default();
        rt.webview = Some(wv.clone());
        self.select_tab(win, id);
        Some(wv)
    }

    fn open_menu_tab(&mut self, opener: Id, config: &WKWebViewConfiguration, url: String, mode: crate::ctxmenu::OpenIn) -> Option<Retained<WKWebView>> {
        let home = self.windows.iter().find(|w| w.shown_tabs().contains(&opener)).filter(|w| w.kind == WindowKind::Normal).map(|w| w.id);
        let win = home.unwrap_or_else(|| crate::views::normal_window(self));
        let loc = match self.session.locate(opener) {
            Some(Location::Unpinned { space, index }) => Location::Unpinned { space, index: index + 1 },
            _ => Location::Unpinned { space: self.window(win)?.space, index: 0 },
        };
        let id = self.session.new_tab(&url);
        self.set_private(id, self.is_private(opener));
        self.session.attach(id, &loc);
        let wv = tab::make_webview(id, config, self.mtm);
        self.runtime.entry(id).or_default().webview = Some(wv.clone());
        match mode {
            crate::ctxmenu::OpenIn::Window => {
                let space = self.window(win).map(|w| w.space).unwrap_or_else(|| self.session.main_space());
                let w = self.open_window(WindowKind::Normal, space);
                self.select_tab(w, id);
            }
            crate::ctxmenu::OpenIn::Split if home.is_some() => {
                if self.window(win).and_then(|w| w.active) != Some(opener) {
                    self.select_tab(win, opener);
                }
                self.command(Some(win), "splitView", &json!(id));
            }
            crate::ctxmenu::OpenIn::Split => {
                self.select_tab(win, id);
                if let Some(w) = self.window(win) {
                    w.window.makeKeyAndOrderFront(None);
                }
            }
            _ => {
                self.mark_tab(id);
                self.mark_full();
            }
        }
        Some(wv)
    }

    pub fn navigate(&mut self, tab: Id, url: &str) {
        let loaded = self.webview(tab).is_some();
        if let Some(t) = self.session.tabs.get_mut(&tab) {
            if !loaded && t.url != url {
                reset_meta(t, url);
            }
            t.url = url.to_string();
        }
        match self.webview(tab) {
            Some(wv) => tab::load(&wv, url),
            None => {
                let win = self.windows.iter().find(|w| w.active == Some(tab)).map(|w| w.id);
                if let Some(win) = win {
                    self.layout(win);
                }
            }
        }
        self.mark_tab(tab);
        self.save_pending = true;
    }

    pub fn resolve(&self, input: &str) -> String {
        resolve_input(input, &crate::search::template(&self.session.settings.search_engine))
    }

    pub fn resolve_nav(&self, input: &str, msg: &Value) -> String {
        if msg["search"].as_bool().unwrap_or(false) {
            crate::search::template(&self.session.settings.search_engine).replace("%s", &crate::util::percent_encode(input))
        } else {
            self.resolve(input)
        }
    }

    pub fn close_tab(&mut self, tab: Id) {
        self.close_tab_as(tab, true);
    }

    pub fn close_tab_quietly(&mut self, tab: Id) {
        self.close_tab_as(tab, false);
    }

    fn close_tab_as(&mut self, tab: Id, remember: bool) {
        if crate::features::guard_close(self, tab) {
            return;
        }
        crate::prompt::dismiss_tab(self, tab);
        let Some(loc) = self.session.locate(tab) else {
            crate::views::close_unplaced(self, tab);
            return;
        };
        let private = self.is_private(tab);
        let pinned = !matches!(loc, Location::Unpinned { .. });
        let affected: Vec<Id> = self.windows.iter().filter(|w| w.active == Some(tab)).map(|w| w.id).collect();
        let next = self.neighbor_after_close(tab);
        if pinned {
            self.unload_tab(tab);
            if let Some(t) = self.session.tabs.get_mut(&tab) {
                if let Some(p) = t.pinned_url.clone() {
                    if t.url != p {
                        reset_meta(t, &p);
                    }
                    t.url = p;
                }
            }
        } else {
            self.unload_tab(tab);
            let saved = self.runtime.remove(&tab).and_then(|r| r.saved);
            self.session.detach(tab);
            if let Some(data) = self.session.tabs.remove(&tab).filter(|_| !private && remember) {
                if data.url.starts_with("http") {
                    self.session.archived.retain(|t| t.id != data.id);
                    self.session.archived.insert(0, data.clone());
                    self.session.archived.truncate(500);
                }
                self.session.closed.insert(0, (data, loc));
                self.session.closed.truncate(50);
                if let Some(saved) = saved {
                    self.closed_states.insert(tab, saved);
                }
                let closed: HashSet<Id> = self.session.closed.iter().map(|(d, _)| d.id).collect();
                self.closed_states.retain(|id, _| closed.contains(id));
            }
        }
        let panes: Vec<Id> = self.windows.iter().filter(|w| w.active != Some(tab) && w.split.contains(&tab)).map(|w| w.id).collect();
        for win in panes {
            if let Some(w) = self.window_mut(win) {
                w.drop_from_split(tab);
            }
            self.layout(win);
        }
        for win in affected {
            let mut next = next;
            if let Some(w) = self.window_mut(win) {
                if w.split.len() > 1 && w.split.contains(&tab) {
                    next = w.split.iter().copied().find(|t| *t != tab);
                }
                w.drop_from_split(tab);
                w.active = None;
            }
            match next {
                Some(n) if !pinned || self.session.tabs.contains_key(&n) => self.select_tab(win, n),
                _ => {
                    if let Some(w) = self.window_mut(win) {
                        w.active = None;
                    }
                    self.layout(win);
                }
            }
        }
        if private {
            self.wipe_private_if_unused();
        }
        self.mark_full();
    }

    fn neighbor_after_close(&self, tab: Id) -> Option<Id> {
        let space = self.session.space_of_tab(tab).or_else(|| self.windows.iter().find(|w| w.active == Some(tab)).map(|w| w.space));
        let shown: HashSet<Id> = self.windows.iter().flat_map(|w| w.shown_tabs()).collect();
        let recent = space.and_then(|space| {
            self.session
                .space_tabs(space)
                .into_iter()
                .filter(|t| *t != tab && !shown.contains(t))
                .filter_map(|t| self.session.tabs.get(&t).map(|d| (d.last_active, t)))
                .filter(|(at, _)| *at > 0)
                .max()
                .map(|(_, t)| t)
        });
        recent.or_else(|| self.position_after_close(tab))
    }

    fn position_after_close(&self, tab: Id) -> Option<Id> {
        match self.session.locate(tab)? {
            Location::Unpinned { space, index } => {
                let list = &self.session.space(space)?.unpinned;
                list.get(index + 1).or(if index > 0 { list.get(index - 1) } else { None }).copied()
            }
            _ => None,
        }
    }

    pub fn reopen_closed(&mut self, win: Id) {
        if self.session.closed.is_empty() {
            return;
        }
        let (data, loc) = self.session.closed.remove(0);
        let id = data.id;
        self.session.archived.retain(|t| t.id != id);
        if let Some(saved) = self.closed_states.remove(&id) {
            self.runtime.entry(id).or_default().saved = Some(saved);
        }
        self.session.tabs.insert(id, data);
        let loc = if matches!(&loc, Location::Unpinned { space, .. } if self.session.space(*space).is_some()) {
            loc
        } else {
            Location::Unpinned { space: self.window(win).map(|w| w.space).unwrap_or_else(|| self.session.main_space()), index: 0 }
        };
        self.session.attach(id, &loc);
        self.select_tab(win, id);
    }

    pub fn toggle_pin(&mut self, tab: Id) {
        if self.is_private(tab) {
            return;
        }
        let Some(loc) = self.session.locate(tab) else { return };
        let url = self.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
        match loc {
            Location::Unpinned { space, .. } => {
                self.session.detach(tab);
                let index = self.session.space(space).map(|s| s.pinned.len()).unwrap_or(0);
                self.session.attach(tab, &Location::Pinned { space, folder: None, index });
                if let Some(t) = self.session.tabs.get_mut(&tab) {
                    t.pinned_url = Some(url);
                }
            }
            _ => {
                let space = self
                    .session
                    .space_of_tab(tab)
                    .or(self.windows.iter().find(|w| w.active == Some(tab)).map(|w| w.space))
                    .unwrap_or_else(|| self.session.main_space());
                self.session.detach(tab);
                self.session.attach(tab, &Location::Unpinned { space, index: 0 });
                if let Some(t) = self.session.tabs.get_mut(&tab) {
                    t.pinned_url = None;
                }
            }
        }
        self.mark_full();
    }

    pub fn move_tab(&mut self, tab: Id, to: Location) {
        if self.is_private(tab) && !matches!(to, Location::Unpinned { .. }) {
            return;
        }
        if let Location::Unpinned { space, .. } | Location::Pinned { space, .. } = to {
            if self.session.space(space).is_none() {
                return;
            }
        }
        let pinned_before = self.session.is_pinned(tab);
        let Some(from) = self.session.detach(tab) else { return };
        let mut to = to;
        match (&from, &mut to) {
            (Location::Favorites { index: ai }, Location::Favorites { index: bi }) if *ai < *bi => *bi -= 1,
            (Location::Unpinned { space: a, index: ai }, Location::Unpinned { space: b, index: bi }) if a == b && *ai < *bi => *bi -= 1,
            (Location::Pinned { space: a, folder: fa, index: ai }, Location::Pinned { space: b, folder: fb, index: bi })
                if a == b && fa == fb && *ai < *bi =>
            {
                *bi -= 1
            }
            _ => {}
        }
        self.session.attach(tab, &to);
        let pinned_after = self.session.is_pinned(tab);
        if let Some(t) = self.session.tabs.get_mut(&tab) {
            if pinned_after && !pinned_before {
                t.pinned_url = Some(t.url.clone());
            } else if !pinned_after {
                t.pinned_url = None;
            }
        }
        self.mark_full();
    }

    pub fn cycle_tab(&mut self, win: Id, delta: i64) {
        let Some(w) = self.window(win) else { return };
        let order = self.session.space_tab_order(w.space);
        if order.is_empty() {
            return;
        }
        let i = w.active.and_then(|a| order.iter().position(|t| *t == a)).map(|i| i as i64).unwrap_or(-1);
        let next = order[((i + delta).rem_euclid(order.len() as i64)) as usize];
        self.select_tab(win, next);
    }

    pub fn set_overlay(&mut self, win: Id, on: bool) {
        self.set_overlay_linger(win, on, 0.0);
    }

    pub fn set_overlay_linger(&mut self, win: Id, on: bool, linger: f64) {
        let (sw, right) = (self.session.settings.sidebar_width, self.session.settings.sidebar_right);
        let Some(w) = self.window_mut(win) else { return };
        let was = w.overlay;
        w.set_overlay(on);
        if !on && was && linger > 0.0 {
            w.linger();
            let ticket = w.linger_ticket;
            crate::hud::after(linger, move || dispatch(Event::Async(Box::new(move |app| app.settle_overlay(win, ticket)))));
        }
        w.place_chrome(sw, right);
    }

    fn settle_overlay(&mut self, win: Id, ticket: u64) {
        let (sw, right) = (self.session.settings.sidebar_width, self.session.settings.sidebar_right);
        if let Some(w) = self.window_mut(win).filter(|w| w.linger_ticket == ticket) {
            w.settle();
            w.place_chrome(sw, right);
        }
    }

    pub fn copy_text(&self, text: &str) {
        let pb = if crate::dev::background() { NSPasteboard::pasteboardWithName(&crate::util::ns("dev.atlas.test")) } else { NSPasteboard::generalPasteboard() };
        pb.clearContents();
        unsafe { pb.setString_forType(&crate::util::ns(text), NSPasteboardTypeString) };
    }

    pub fn send_to(&self, win: Id, value: Value) {
        if value["type"] == "toast" {
            crate::hud::toast(self, win, value["text"].as_str().unwrap_or(""));
            return;
        }
        if let Some(w) = self.window(win) {
            w.chrome.send(&value.to_string());
        }
    }

    pub fn broadcast(&self, value: Value) {
        if value["type"] == "toast" {
            if let Some(w) = self.target_window() {
                crate::hud::toast(self, w, value["text"].as_str().unwrap_or(""));
            }
            return;
        }
        let s = value.to_string();
        for w in &self.windows {
            if w.ready {
                w.chrome.send(&s);
            }
        }
    }

    fn push_downloads(&self) {
        self.broadcast(json!({ "type": "downloads", "items": crate::downloads::list() }));
        crate::pages::downloads_changed(self);
    }

    fn on_tab(&mut self, tab: Id, ev: TabEvent) {
        if !self.session.tabs.contains_key(&tab) {
            return;
        }
        crate::features::on_tab(self, tab, &ev);
        if crate::content::on_tab(self, tab, &ev) {
            return;
        }
        match ev {
            TabEvent::Title(title) => {
                let url = self.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
                let error_page = crate::content::is_error_page(tab, &url, &title);
                if let Some(t) = self.session.tabs.get_mut(&tab) {
                    if !title.is_empty() {
                        t.title = file_title(&t.url, title);
                    }
                }
                if self.keeps_history(tab) && !error_page {
                    if let Some(t) = self.session.tabs.get(&tab) {
                        crate::history::update_title(&t.url, &t.title);
                    }
                }
                let shown: Vec<Id> = self.windows.iter().filter(|w| w.active == Some(tab)).map(|w| w.id).collect();
                for w in shown {
                    self.sync_title(w);
                }
                self.save_pending = true;
            }
            TabEvent::Url(url) => {
                if url.is_empty() {
                    return;
                }
                let showing: Vec<Id> = self.windows.iter().filter(|w| w.visible_tabs().contains(&tab)).map(|w| w.id).collect();
                for w in showing {
                    crate::hud::hide_hover(self, w);
                }
                let known = self.runtime.get(&tab).and_then(|rt| rt.icons.get(host_of(&url)).cloned());
                if let Some(t) = self.session.tabs.get_mut(&tab) {
                    if host_of(&t.url) != host_of(&url) {
                        t.favicon = known;
                    }
                    t.url = url;
                }
                if let Some(rt) = self.runtime.get_mut(&tab) {
                    rt.error = None;
                }
                crate::views::tab_url_changed(self, tab);
                self.save_pending = true;
            }
            TabEvent::Progress(p) => {
                if let Some(rt) = self.runtime.get_mut(&tab) {
                    rt.progress = p;
                }
            }
            TabEvent::Loading(l) => {
                if let Some(rt) = self.runtime.get_mut(&tab) {
                    rt.loading = l;
                    if l {
                        rt.dirty = false;
                    }
                }
            }
            TabEvent::Dirty(on) => {
                if let Some(rt) = self.runtime.get_mut(&tab) {
                    rt.dirty = on;
                }
                return;
            }
            TabEvent::History { back, forward } => {
                if let Some(rt) = self.runtime.get_mut(&tab) {
                    rt.back = back;
                    rt.forward = forward;
                }
            }
            TabEvent::Favicon(url) => {
                if self.keeps_history(tab) {
                    if let Some(t) = self.session.tabs.get(&tab) {
                        crate::history::set_favicon(&t.url, &url);
                    }
                }
                if let Some(t) = self.session.tabs.get_mut(&tab) {
                    self.runtime.entry(tab).or_default().icons.insert(host_of(&t.url).to_string(), url.clone());
                    t.favicon = Some(url);
                }
                self.save_pending = true;
            }
            TabEvent::Audio(playing) => {
                if let Some(rt) = self.runtime.get_mut(&tab) {
                    rt.audio = playing;
                }
            }
            TabEvent::Capture { camera, mic } => {
                if let Some(rt) = self.runtime.get_mut(&tab) {
                    rt.camera = camera;
                    rt.mic = mic;
                }
            }
            TabEvent::Hover(url) => {
                crate::views::note_hover(tab, &url);
                crate::hud::hover(self, tab, &url);
                return;
            }
            TabEvent::Internal(payload) => {
                crate::pages::handle_internal(self, tab, payload);
                return;
            }
            TabEvent::OpenUrl { url, foreground } => {
                let win = self.windows.iter().find(|w| w.shown_tabs().contains(&tab)).map(|w| w.id).or(self.target_window());
                let win = match win.and_then(|w| self.window(w)).map(|w| w.kind) {
                    Some(WindowKind::Little | WindowKind::Popup) => Some(crate::views::normal_window(self)),
                    _ => win,
                };
                if let Some(win) = win {
                    let loc = match self.session.locate(tab) {
                        Some(Location::Unpinned { space, index }) => Location::Unpinned { space, index: index + 1 },
                        _ => Location::Unpinned { space: self.window(win).map(|w| w.space).unwrap_or_else(|| self.session.main_space()), index: 0 },
                    };
                    let id = self.create_tab(win, &url, Some(loc));
                    self.set_private(id, self.is_private(tab));
                    if foreground {
                        self.select_tab(win, id);
                    } else {
                        self.ensure_webview(id, win);
                    }
                }
                return;
            }
            TabEvent::Finished => {
                let empty = self.webview(tab).is_some_and(|wv| unsafe { wv.title() }.map_or(true, |t| t.to_string().is_empty()));
                if let Some(t) = self.session.tabs.get_mut(&tab) {
                    if t.url.starts_with("file://") && (empty || t.title.contains('/')) {
                        t.title = file_title(&t.url, "/".into());
                    } else if empty {
                        t.title.clear();
                    }
                }
                crate::bench::mark("tab-finished");
                if self.keeps_history(tab) && !self.is_private(tab) {
                    if let Some(t) = self.session.tabs.get(&tab).filter(|t| !crate::content::is_error_page(tab, &t.url, &t.title)) {
                        crate::history::record(&t.url, &t.title);
                        if let Some(f) = &t.favicon {
                            crate::history::set_favicon(&t.url, f);
                        }
                    }
                }
            }
            TabEvent::Failed { message, .. } => {
                if let Some(rt) = self.runtime.get_mut(&tab) {
                    rt.error = Some(message);
                }
            }
            TabEvent::Crashed => {}
            TabEvent::CloseRequested => {
                self.close_tab(tab);
                return;
            }
        }
        self.mark_tab(tab);
    }

    fn on_window(&mut self, win: Id, ev: WindowEvent) {
        match ev {
            WindowEvent::Resized => {
                self.layout(win);
                if let Some(w) = self.window(win) {
                    let payload = json!({ "type": "window", "window": self.window_json(w) });
                    w.chrome.send(&payload.to_string());
                }
            }
            WindowEvent::Closed => {
                if let Some(pos) = self.windows.iter().position(|w| w.id == win) {
                    let w = self.windows.remove(pos);
                    let mounted: Vec<Id> = w.mounted.iter().map(|m| m.0).collect();
                    for t in mounted {
                        if let Some(rt) = self.runtime.get(&t) {
                            if let Some(wv) = &rt.webview {
                                wv.removeFromSuperview();
                            }
                        }
                    }
                    crate::views::window_closed(self, &w);
                    if w.kind != WindowKind::Normal {
                        crate::features::on_special_window_closed(self, &w);
                    }
                    if self.windows.iter().all(|o| o.kind != WindowKind::Normal) && w.kind == WindowKind::Normal {
                        self.session.windows = crate::views::saved_windows_from(&w);
                    }
                }
                self.save_pending = true;
            }
            WindowEvent::Focused => {
                self.key_window = Some(win);
                self.place_lights(win);
            }
            WindowEvent::Lights => self.place_lights(win),
            WindowEvent::Fullscreen(state) => {
                if let Some(w) = self.window_mut(win) {
                    w.fullscreen = state;
                }
                self.place_lights(win);
                self.mark_full();
            }
        }
    }

    pub fn dev_ui(&mut self, win: Id, msg: Value) {
        self.on_ui(win, msg);
    }

    fn on_ui(&mut self, win: Id, msg: Value) {
        let t = msg["t"].as_str().unwrap_or("");
        if crate::views::intercept_ui(self, win, t, &msg) {
            return;
        }
        let id = msg["id"].as_u64();
        match t {
            "ready" => {
                crate::bench::mark("chrome-ready");
                if let Some(w) = self.window_mut(win) {
                    w.ready = true;
                    w.palette = false;
                }
                self.set_overlay(win, false);
                self.mark_full();
                self.push_downloads();
            }
            "selectTab" => {
                if let Some(id) = id {
                    self.select_tab(win, id);
                }
            }
            "closeTab" => {
                if let Some(id) = id {
                    self.close_tab(id);
                }
            }
            "navigate" => {
                let input = msg["input"].as_str().unwrap_or("").trim().to_string();
                if input.is_empty() {
                    return;
                }
                let url = self.resolve_nav(&input, &msg);
                if msg["private"].as_bool().unwrap_or(false) {
                    self.set_overlay(win, false);
                    self.open_private_tab(win, &url);
                    return;
                }
                let new_tab = msg["newTab"].as_bool().unwrap_or(false);
                let target = self.active_tab(Some(win)).filter(|_| !new_tab);
                if !target.is_some_and(|t| self.is_private(t)) {
                    crate::history::note_typed(&url);
                }
                match target {
                    Some(tab) => {
                        self.navigate(tab, &url);
                        self.set_overlay(win, false);
                        if let Some(w) = self.window(win) {
                            w.focus_content();
                        }
                    }
                    None => {
                        self.set_overlay(win, false);
                        self.open_in_new_tab(win, &url, true);
                    }
                }
            }
            "overlay" => {
                let linger = msg["linger"].as_f64().unwrap_or(0.0).clamp(0.0, 400.0) / 1000.0;
                self.set_overlay_linger(win, msg["on"].as_bool().unwrap_or(false), linger);
            }
            "painted" => crate::bench::mark("chrome-paint"),
            "palette" => {
                if let Some(w) = self.window_mut(win) {
                    w.palette = msg["on"].as_bool().unwrap_or(false);
                }
            }
            "peekSidebar" => {
                if let Some(w) = self.window_mut(win) {
                    w.peek_sidebar = msg["on"].as_bool().unwrap_or(false);
                }
                self.place_lights(win);
            }
            "log" => eprintln!("[chrome {win}] {}", msg["msg"].as_str().unwrap_or("")),
            "dragRects" => {
                if let Some(w) = self.window(win) {
                    let rects = serde_json::from_value::<Vec<[f64; 4]>>(msg["rects"].clone()).unwrap_or_default();
                    let holes = serde_json::from_value::<Vec<[f64; 4]>>(msg["holes"].clone()).unwrap_or_default();
                    w.chrome.set_drag_rects(rects, holes);
                }
            }
            "sidebarWidth" => {
                if let Some(v) = msg["width"].as_f64() {
                    self.session.settings.sidebar_width = v.clamp(crate::state::SIDEBAR_MIN, crate::state::SIDEBAR_MAX);
                    self.mark_full();
                }
            }
            "togglePin" => {
                if let Some(id) = id {
                    self.toggle_pin(id);
                }
            }
            "moveTab" => {
                if let (Some(id), Ok(to)) = (id, serde_json::from_value::<Location>(msg["to"].clone())) {
                    self.move_tab(id, to);
                }
            }
            "command" => {
                let name = msg["name"].as_str().unwrap_or("").to_string();
                self.command(Some(win), &name, &msg["arg"]);
            }
            "query" => {
                let q = msg["q"].as_str().unwrap_or("").to_string();
                let seq = msg["seq"].as_u64().unwrap_or(0);
                crate::search::query(self, win, &q, seq);
            }
            "suggest" => {
                let q = msg["q"].as_str().unwrap_or("").to_string();
                let seq = msg["seq"].as_u64().unwrap_or(0);
                crate::search::suggest(self, win, &q, seq);
            }
            "copyText" => {
                if let Some(text) = msg["text"].as_str() {
                    self.copy_text(text);
                    if let Some(note) = msg["toast"].as_str() {
                        crate::hud::toast(self, win, note);
                    }
                }
            }
            _ => crate::features::on_ui(self, win, t, &msg),
        }
    }

    pub fn command(&mut self, win: Option<Id>, name: &str, arg: &Value) {
        if crate::features::intercept(self, win, name) {
            return;
        }
        let active = self.active_tab(win);
        let Some(win) = win else {
            if matches!(name, "newTab" | "newWindow" | "openLocation") {
                let w = self.open_window(WindowKind::Normal, self.session.main_space());
                self.send_to(w, json!({ "type": "palette", "mode": "new" }));
                self.set_overlay(w, true);
            } else if name == "newPrivateTab" {
                let w = self.open_window(WindowKind::Normal, self.session.main_space());
                self.send_to(w, json!({ "type": "palette", "mode": "private" }));
                self.set_overlay(w, true);
            } else if matches!(name, "littleArc" | "openFile" | "toggleLittle" | "quit" | "setDefaultBrowser") {
                crate::features::command(self, None, name, arg);
            } else if matches!(name, "reopenClosed" | "settings" | "shortcuts" | "history" | "downloads" | "archive" | "newNote") {
                let w = self.open_window(WindowKind::Normal, self.session.main_space());
                self.command(Some(w), name, arg);
            }
            return;
        };
        match name {
            "newTab" => {
                let win = match self.window(win).map(|w| w.kind) {
                    Some(WindowKind::Popup) => {
                        let w = crate::views::normal_window(self);
                        if let Some(bw) = self.window(w) {
                            bw.window.makeKeyAndOrderFront(None);
                        }
                        w
                    }
                    _ => win,
                };
                self.set_overlay(win, true);
                self.send_to(win, json!({ "type": "palette", "mode": "new" }));
            }
            "newPrivateTab" => {
                let win = match self.window(win).map(|w| w.kind) {
                    Some(WindowKind::Normal) => win,
                    _ => crate::views::normal_window(self),
                };
                if let Some(w) = self.window(win) {
                    w.window.makeKeyAndOrderFront(None);
                }
                self.set_overlay(win, true);
                self.send_to(win, json!({ "type": "palette", "mode": "private" }));
            }
            "openLocation" => {
                self.set_overlay(win, true);
                let url = active.and_then(|t| self.session.tabs.get(&t)).map(|t| t.url.clone()).unwrap_or_default();
                self.send_to(win, json!({ "type": "palette", "mode": if active.is_some() { "current" } else { "new" }, "url": url }));
            }
            "newWindow" => {
                let space = self.window(win).map(|w| w.space).unwrap_or_else(|| self.session.main_space());
                let shown: HashSet<Id> = self.windows.iter().flat_map(|w| w.shown_tabs()).collect();
                let w = self.open_window(WindowKind::Normal, space);
                if let Some(t) = self.session.space(space).and_then(|s| s.last_tab).filter(|t| !shown.contains(t)) {
                    self.select_tab(w, t);
                }
            }
            "closeTab" if self.window(win).is_some_and(|w| w.palette) => self.send_to(win, json!({ "type": "palette", "mode": "close" })),
            "closeTab" => match active {
                Some(t) => self.close_tab(t),
                None => {
                    if let Some(w) = self.window(win) {
                        w.window.performClose(None);
                    }
                }
            },
            "closeWindow" => {
                if let Some(w) = self.window(win) {
                    w.window.performClose(None);
                }
            }
            "reopenClosed" => self.reopen_closed(win),
            "reload" => {
                if let Some(wv) = active.and_then(|t| self.webview(t)) {
                    unsafe { wv.reload() };
                }
            }
            "hardReload" => {
                if let Some(wv) = active.and_then(|t| self.webview(t)) {
                    unsafe { wv.reloadFromOrigin() };
                }
            }
            "stop" => {
                if let Some(wv) = active.and_then(|t| self.webview(t)) {
                    unsafe { wv.stopLoading() };
                }
            }
            "back" => {
                if let Some(wv) = active.and_then(|t| self.webview(t)) {
                    unsafe { wv.goBack() };
                }
            }
            "forward" => {
                if let Some(wv) = active.and_then(|t| self.webview(t)) {
                    unsafe { wv.goForward() };
                }
            }
            "toggleSidebar" => {
                if let Some(w) = self.window_mut(win).filter(|w| w.kind == WindowKind::Normal) {
                    w.sidebar_visible = !w.sidebar_visible;
                    w.peek_sidebar = false;
                }
                self.mark_full();
            }
            "copyUrl" => {
                if let Some(url) = active.and_then(|t| self.session.tabs.get(&t)).map(|t| crate::util::clean_url(&t.url)) {
                    self.copy_text(&url);
                    crate::hud::toast(self, win, "Copied URL to clipboard");
                }
            }
            "togglePin" => {
                if let Some(t) = arg.as_u64().or(active) {
                    self.toggle_pin(t);
                }
            }
            "nextTab" => self.cycle_tab(win, 1),
            "prevTab" => self.cycle_tab(win, -1),
            "selectIndex" => {
                let n = arg.as_u64().unwrap_or(1) as usize;
                if let Some(space) = self.window(win).map(|w| w.space) {
                    let order = self.session.space_tab_order(space);
                    let pick = if n >= 9 { order.last() } else { order.get(n.saturating_sub(1)) };
                    if let Some(t) = pick.copied() {
                        self.select_tab(win, t);
                    }
                }
            }
            "archiveTab" => {
                if let Some(t) = arg.as_u64().or(active) {
                    self.archive_tab(t);
                }
            }
            "hibernateBackground" => {
                self.hibernate_background();
                crate::memory::relieve();
                self.mark_full();
            }
            "unloadTab" => {
                if let Some(t) = arg.as_u64() {
                    if self.windows.iter().any(|w| w.active == Some(t)) {
                        return;
                    }
                    self.unload_tab(t);
                    self.mark_full();
                }
            }
            "clearUnpinned" => {
                if let Some(space) = self.window(win).filter(|w| w.kind == WindowKind::Normal).map(|w| w.space) {
                    let tabs = self.session.space(space).map(|s| s.unpinned.clone()).unwrap_or_default();
                    for t in tabs {
                        self.close_tab(t);
                    }
                }
            }
            _ => crate::features::command(self, Some(win), name, arg),
        }
    }

    pub fn archive_tab(&mut self, tab: Id) {
        if self.is_private(tab) {
            self.close_tab(tab);
            return;
        }
        if !matches!(self.session.locate(tab), Some(Location::Unpinned { .. })) {
            return;
        }
        let affected: Vec<Id> = self.windows.iter().filter(|w| w.active == Some(tab)).map(|w| w.id).collect();
        let next = self.neighbor_after_close(tab);
        self.unload_tab(tab);
        self.runtime.remove(&tab);
        self.session.detach(tab);
        if let Some(data) = self.session.tabs.remove(&tab) {
            if !data.url.is_empty() {
                self.session.archived.insert(0, data);
                self.session.archived.truncate(500);
            }
        }
        for w in affected {
            let mut next = next;
            if let Some(bw) = self.window_mut(w) {
                if bw.split.len() > 1 && bw.split.contains(&tab) {
                    next = bw.split.iter().copied().find(|t| *t != tab);
                }
                bw.drop_from_split(tab);
                bw.active = None;
            }
            match next {
                Some(n) => self.select_tab(w, n),
                None => self.layout(w),
            }
        }
        self.mark_full();
    }

    fn tick(&mut self) {
        crate::dev::poll(self);
        for w in &self.windows {
            w.place_traffic_lights(self.session.settings.sidebar_width, self.session.settings.sidebar_right);
        }
        crate::content::tick(self);
        crate::features::tick(self);
        crate::livefolders::tick(self);
        if crate::downloads::active() && crate::downloads::poll_progress() {
            self.push_downloads();
        }
        let now = now_ms();
        let settings = self.session.settings.clone();
        let visible: HashSet<Id> = self.windows.iter().flat_map(|w| w.shown_tabs()).collect();
        for t in &visible {
            if let Some(d) = self.session.tabs.get_mut(t) {
                d.last_active = now;
            }
            if let Some(rt) = self.runtime.get_mut(t) {
                rt.last_shown = Some(Instant::now());
            }
        }
        if settings.archive_after_hours > 0.0 {
            let cutoff = now.saturating_sub((settings.archive_after_hours * 3_600_000.0) as u64);
            let stale: Vec<Id> = self
                .session
                .spaces
                .iter()
                .flat_map(|s| s.unpinned.iter().copied())
                .filter(|t| !visible.contains(t) && !self.is_private(*t))
                .filter(|t| self.session.tabs.get(t).is_some_and(|d| d.last_active < cutoff))
                .filter(|t| !self.runtime.get(t).is_some_and(|r| r.audio || r.dirty))
                .collect();
            for t in stale {
                self.archive_tab(t);
            }
        }
        for t in self.tabs_to_hibernate(&settings, &visible) {
            self.unload_tab(t);
        }
        self.ticks += 1;
        if self.ticks % 30 == 10 {
            crate::sessioncookies::snapshot(self.mtm);
        }
        if self.ticks == 15 {
            crate::memory::relieve();
        }
        if self.save_pending && self.last_tick_save.elapsed().as_secs() >= 2 {
            self.save_now();
        }
    }

    fn notifies(&self, tab: &Id) -> bool {
        self.session.tabs.get(tab).is_some_and(|t| crate::notify::allows_url(&t.url) || self.keeps_awake(&t.url))
    }

    pub fn keeps_awake(&self, url: &str) -> bool {
        let host = host_of(url);
        !host.is_empty() && self.session.settings.awake_sites.iter().any(|h| h == host)
    }

    fn tabs_to_hibernate(&self, settings: &crate::state::Settings, visible: &HashSet<Id>) -> Vec<Id> {
        let mut idle: Vec<(Id, Instant)> = self
            .runtime
            .iter()
            .filter(|(id, rt)| rt.webview.is_some() && !visible.contains(id) && !rt.busy() && !rt.dirty && !self.notifies(id))
            .map(|(id, rt)| (*id, rt.last_shown.unwrap_or_else(Instant::now)))
            .collect();
        idle.sort_by_key(|(_, shown)| *shown);
        let limit = std::time::Duration::from_secs_f64(settings.hibernate_after_minutes.max(0.0) * 60.0);
        let (mut out, keep): (Vec<(Id, Instant)>, Vec<(Id, Instant)>) =
            idle.into_iter().partition(|(_, shown)| settings.hibernate_after_minutes > 0.0 && shown.elapsed() > limit);
        if settings.max_loaded_tabs > 0 {
            let loaded = self.runtime.values().filter(|r| r.webview.is_some()).count() - out.len();
            let mut excess = loaded.saturating_sub(settings.max_loaded_tabs);
            let recent = std::time::Duration::from_secs(30 * 60);
            for (id, shown) in keep {
                if excess == 0 {
                    break;
                }
                let pinned = !matches!(self.session.locate(id), Some(Location::Unpinned { .. }) | None);
                if pinned && shown.elapsed() < recent {
                    continue;
                }
                out.push((id, shown));
                excess -= 1;
            }
        }
        out.into_iter().map(|(id, _)| id).collect()
    }

    pub fn hibernate_idle(&mut self, idle: std::time::Duration, keep: usize, spare_notifiers: bool) -> usize {
        let visible: HashSet<Id> = self.windows.iter().flat_map(|w| w.shown_tabs()).collect();
        let mut loaded: Vec<(Id, Instant)> = self
            .runtime
            .iter()
            .filter(|(id, rt)| rt.webview.is_some() && !visible.contains(id) && !rt.busy() && !rt.dirty && !(spare_notifiers && self.notifies(id)))
            .map(|(id, rt)| (*id, rt.last_shown.unwrap_or_else(Instant::now)))
            .collect();
        loaded.sort_by_key(|(_, shown)| std::cmp::Reverse(*shown));
        let out: Vec<Id> = loaded.into_iter().skip(keep).filter(|(_, shown)| shown.elapsed() > idle).map(|(id, _)| id).collect();
        for &t in &out {
            self.unload_tab(t);
        }
        out.len()
    }

    pub fn hibernate_background(&mut self) {
        let visible: HashSet<Id> = self.windows.iter().flat_map(|w| w.shown_tabs()).collect();
        let idle: Vec<Id> = self
            .runtime
            .iter()
            .filter(|(id, rt)| rt.webview.is_some() && !visible.contains(id) && !rt.busy() && !rt.dirty)
            .map(|(id, _)| *id)
            .collect();
        for t in idle {
            self.unload_tab(t);
        }
    }

    pub fn save_now(&mut self) {
        self.save_pending = false;
        self.last_tick_save = Instant::now();
        let current = crate::views::saved_windows(self);
        if !current.is_empty() {
            self.session.windows = current;
        }
        self.session.little = crate::views::saved_little(self);
        crate::webapps::remember_all(self);
        self.session.without_private().save();
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasAppDelegate"]
    pub struct AppDelegate;

    impl AppDelegate {
        #[unsafe(method(handleQuit:withReply:))]
        fn handle_quit(&self, _event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            crate::quit::quit(self.mtm());
        }
    }

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _n: &NSNotification) {
            crate::bench::mark("launched");
            unsafe {
                let manager = NSAppleEventManager::sharedAppleEventManager();
                let _: () = msg_send![
                    &manager,
                    setEventHandler: self,
                    andSelector: objc2::sel!(handleQuit:withReply:),
                    forEventClass: u32::from_be_bytes(*b"aevt"),
                    andEventID: u32::from_be_bytes(*b"quit")
                ];
            }
            crate::memory::watch();
            let mtm = MainThreadMarker::new().unwrap();
            APP.with(|a| *a.borrow_mut() = Some(App::new(mtm)));
            crate::bench::mark("session");
            crate::menu::install(mtm);
            crate::notify::init(mtm);
            crate::bench::mark("menu");
            crate::history::init();
            crate::bench::mark("history");
            crate::features::init();
            crate::bench::mark("features");
            dispatch(Event::Launched);
            start_timer();
            let app = NSApplication::sharedApplication(mtm);
            if !crate::dev::background() {
                #[allow(deprecated)]
                app.activateIgnoringOtherApps(true);
            }
            crate::bench::mark("launch-done");
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _app: &NSApplication) -> NSApplicationTerminateReply {
            if crate::quit::allowed() {
                return NSApplicationTerminateReply::TerminateNow;
            }
            let unsaved = APP.with(|a| match a.try_borrow() {
                Ok(app) => app.as_ref().map_or(0, |app| crate::features::unsaved(app).len()),
                Err(_) => crate::pdfedit::unsaved().len() + crate::docedit::unsaved().len(),
            });
            if unsaved == 0 && !crate::downloads::active() {
                return NSApplicationTerminateReply::TerminateNow;
            }
            crate::quit::request();
            NSApplicationTerminateReply::TerminateCancel
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window(&self, _app: &NSApplication) -> bool {
            false
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
            dispatch(Event::Reopen);
            true
        }

        #[unsafe(method(applicationDockMenu:))]
        fn dock_menu(&self, _app: &NSApplication) -> *mut NSMenu {
            let hidden = APP.with(|a| a.try_borrow().ok().and_then(|a| a.as_ref().map(crate::views::hidden_little)).unwrap_or(false));
            Retained::autorelease_return(crate::menu::dock(self.mtm(), hidden))
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _n: &NSNotification) {
            dispatch(Event::Terminate);
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _app: &NSApplication, urls: &NSArray<NSURL>) {
            let list: Vec<String> = urls.iter().filter_map(|u| u.absoluteString().map(|s| s.to_string())).collect();
            let ready = APP.with(|a| a.try_borrow().map(|a| a.is_some()).unwrap_or(true));
            if ready {
                dispatch(Event::OpenUrls(list));
            } else {
                LAUNCH_URLS.with(|l| l.borrow_mut().extend(list));
            }
        }
    }
);

fn start_timer() {
    let block = block2::RcBlock::new(|_t: std::ptr::NonNull<objc2_foundation::NSTimer>| dispatch(Event::Tick));
    unsafe {
        let timer = objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(1.0, true, &block);
        timer.setTolerance(0.5);
    }
}

pub fn run() {
    let mtm = MainThreadMarker::new().expect("must run on main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(if crate::dev::background() { NSApplicationActivationPolicy::Accessory } else { NSApplicationActivationPolicy::Regular });
    let delegate: Retained<AppDelegate> = unsafe { msg_send![AppDelegate::alloc(mtm), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();
    let _ = delegate;
}

fn file_title(url: &str, title: String) -> String {
    let Some(path) = url.strip_prefix("file://") else { return title };
    if !title.contains('/') {
        return title;
    }
    let name = path.rsplit('/').find(|s| !s.is_empty()).unwrap_or(path);
    crate::library::decode(name)
}
