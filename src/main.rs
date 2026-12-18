mod app;
mod atc;
mod backdrop;
mod bench;
mod blocker;
mod boosts;
mod capture;
mod chrome;
mod content;
mod dev;
mod dialogs;
mod downloads;
mod extensions;
mod features;
mod find;
mod history;
mod import;
mod hud;
mod memory;
mod menu;
mod minip;
mod mru;
mod onboard;
mod pages;
mod passwords;
mod scheme;
mod search;
mod source;
mod spaces;
mod state;
mod tab;
mod util;
mod views;
mod window;

fn main() {
    bench::mark("main");
    app::run();
}
