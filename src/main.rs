mod ai;
mod app;
mod applinks;
mod atc;
mod backdrop;
mod bench;
mod blocker;
mod boosts;
mod capture;
mod chrome;
mod content;
mod ctxmenu;
mod darken;
mod dev;
mod dialogs;
mod docedit;
mod docx;
mod downloads;
mod extensions;
mod favicons;
mod features;
mod find;
mod floatplayer;
mod handoff;
mod history;
mod hotkey;
mod import;
mod library;
mod livefolders;
mod hud;
mod mediaperm;
mod memory;
mod menu;
mod minip;
mod notify;
mod mru;
mod onboard;
mod otherbrowsers;
mod pages;
mod passwords;
mod pdfedit;
mod prompt;
mod quit;
mod savepage;
mod scheme;
mod search;
mod searchimport;
mod sessioncookies;
mod source;
mod sidebar;
mod state;
mod tab;
mod taskmgr;
mod topurl;
mod tabstate;
mod util;
mod trust;
mod views;
mod webapps;
mod window;

unsafe extern "C" {
    fn dup2(from: i32, to: i32) -> i32;
    fn isatty(fd: i32) -> i32;
}

fn log_to_file() {
    if unsafe { isatty(2) } == 1 || objc2_foundation::NSBundle::mainBundle().bundleIdentifier().is_none() {
        return;
    }
    let path = util::data_dir().join("atlas.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 2 * 1024 * 1024) {
        let _ = std::fs::rename(&path, path.with_extension("log.old"));
    }
    if let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        use std::os::fd::IntoRawFd;
        unsafe { dup2(file.into_raw_fd(), 2) };
        eprintln!("--- atlas started {} ---", util::now_ms());
    }
}

fn main() {
    log_to_file();
    bench::mark("main");
    searchimport::finish_pending();
    extensions::reset_background_workers();
    app::run();
}
