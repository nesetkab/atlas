use crate::app::App;
use crate::state::Id;
use crate::window::BrowserWindow;
use serde_json::Value;

pub fn init() {
    crate::sidebar::init();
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
    crate::pdfedit::tick(app);
    crate::docedit::tick(app);
}

pub fn on_tab(app: &mut App, tab: Id, ev: &crate::app::TabEvent) {
    crate::minip::on_tab(app, tab, ev);
    crate::pdfedit::on_tab(app, tab, ev);
    if let crate::app::TabEvent::Url(url) = ev {
        crate::docedit::on_url(tab, url);
    }
}

pub fn on_select(app: &mut App, win: Id, tab: Id) {
    crate::mru::on_select(app, win, tab);
}

pub fn on_tab_message(app: &mut App, tab: Id, msg: &Value) {
    crate::boosts::on_tab_message(app, tab, msg);
}

pub fn on_ui(app: &mut App, win: Id, t: &str, msg: &Value) {
    let _ = crate::sidebar::on_ui(app, win, t, msg)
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
        || crate::sidebar::command(app, win, name, arg)
        || crate::content::command(app, win, name, arg)
        || crate::views::command(app, win, name, arg)
        || crate::extensions::command(app, win, name, arg)
        || crate::boosts::command(app, win, name, arg)
        || crate::mru::command(app, win, name, arg)
        || crate::capture::command(app, win, name, arg)
        || crate::atc::command(app, win, name, arg)
        || crate::passwords::command(app, win, name, arg)
        || crate::pdfedit::command(app, win, name, arg)
        || crate::docedit::command(app, win, name, arg)
        || crate::pages::command(app, win, name, arg);
}

pub fn on_special_window_closed(app: &mut App, w: &BrowserWindow) {
    crate::views::special_window_closed(app, w);
}

pub fn intercept(app: &mut App, win: Option<Id>, name: &str) -> bool {
    crate::pdfedit::intercept(app, win, name) || crate::docedit::intercept(app, win, name)
}

pub fn unsaved(app: &App) -> Vec<Id> {
    let mut tabs = crate::pdfedit::unsaved();
    tabs.extend(crate::docedit::unsaved());
    tabs.retain(|t| app.session.tabs.contains_key(t));
    tabs.sort_unstable();
    tabs.dedup();
    tabs
}

pub fn guard_close(app: &mut App, tab: Id) -> bool {
    crate::pdfedit::guard_close(app, tab) || crate::docedit::guard_close(app, tab)
}
