use crate::app::App;
use crate::state::{Id, Location, Session};
use crate::window::BrowserWindow;
use serde_json::Value;
use std::collections::HashSet;

pub fn init() {
    crate::spaces::init();
    crate::content::init();
    crate::views::init();
    crate::extensions::init();
    crate::passwords::init();
    crate::boosts::init();
    crate::mru::init();
    crate::onboard::init();
}

pub fn tick(app: &mut App) {
    crate::minip::tick(app);
    crate::library::tick(app);
}

pub fn on_tab(app: &mut App, tab: Id, ev: &crate::app::TabEvent) {
    crate::minip::on_tab(app, tab, ev);
}

pub fn on_select(app: &mut App, win: Id, tab: Id) {
    crate::mru::on_select(app, win, tab);
}

pub fn on_tab_message(app: &mut App, tab: Id, msg: &Value) {
    crate::boosts::on_tab_message(app, tab, msg);
}

pub fn on_ui(app: &mut App, win: Id, t: &str, msg: &Value) {
    let _ = crate::spaces::on_ui(app, win, t, msg)
        || crate::content::on_ui(app, win, t, msg)
        || crate::views::on_ui(app, win, t, msg)
        || crate::extensions::on_ui(app, win, t, msg)
        || crate::boosts::on_ui(app, win, t, msg)
        || crate::minip::on_ui(app, win, t, msg)
        || crate::mru::on_ui(app, win, t, msg)
        || crate::capture::on_ui(app, win, t, msg)
        || crate::library::on_ui(app, win, t, msg)
        || crate::atc::on_ui(app, win, t, msg)
        || crate::onboard::on_ui(app, win, t, msg)
        || crate::passwords::on_ui(app, win, t, msg)
        || crate::pages::on_ui(app, win, t, msg);
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, arg: &Value) {
    let _ = crate::import::command(app, win, name, arg)
        || crate::spaces::command(app, win, name, arg)
        || crate::content::command(app, win, name, arg)
        || crate::views::command(app, win, name, arg)
        || crate::extensions::command(app, win, name, arg)
        || crate::boosts::command(app, win, name, arg)
        || crate::mru::command(app, win, name, arg)
        || crate::capture::command(app, win, name, arg)
        || crate::atc::command(app, win, name, arg)
        || crate::passwords::command(app, win, name, arg)
        || crate::pages::command(app, win, name, arg);
}

pub fn strip_ephemeral(s: &mut Session) {
    let gone: HashSet<Id> = s.spaces.iter().filter(|x| x.ephemeral).map(|x| x.id).collect();
    s.spaces.retain(|x| !x.ephemeral);
    let placed: HashSet<Id> = s.all_placed_tabs().into_iter().collect();
    s.tabs.retain(|id, _| placed.contains(id));
    s.closed.retain(|(_, loc)| match loc {
        Location::Pinned { space, .. } | Location::Unpinned { space, .. } => !gone.contains(space),
        Location::Favorites { .. } => true,
    });
    s.windows.retain(|w| !gone.contains(&w.space));
    for w in &mut s.windows {
        w.active = w.active.filter(|t| placed.contains(t));
        w.split.retain(|t| placed.contains(t));
    }
    if gone.contains(&s.active_space) {
        if let Some(first) = s.spaces.first() {
            s.active_space = first.id;
        }
    }
}

pub fn on_special_window_closed(app: &mut App, w: &BrowserWindow) {
    crate::views::special_window_closed(app, w);
}
