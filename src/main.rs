mod app;
mod bench;
mod chrome;
mod content;
mod dev;
mod dialogs;
mod downloads;
mod features;
mod history;
mod import;
mod menu;
mod pages;
mod scheme;
mod search;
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
