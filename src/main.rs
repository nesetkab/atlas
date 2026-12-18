mod app;
mod backdrop;
mod bench;
mod blocker;
mod chrome;
mod content;
mod dev;
mod dialogs;
mod downloads;
mod features;
mod find;
mod history;
mod import;
mod hud;
mod memory;
mod menu;
mod pages;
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
