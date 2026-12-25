use crate::app::{dispatch, Event};
use crate::util::ns;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{define_class, msg_send, sel, ClassType, MainThreadMarker, MainThreadOnly};
use block2::RcBlock;
use objc2_app_kit::{NSApplication, NSEvent, NSEventMask, NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString};
use std::cell::{OnceCell, RefCell};
use std::ptr::NonNull;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasMenuTarget"]
    pub struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    impl MenuTarget {
        #[unsafe(method(atlasCommand:))]
        fn atlas_command(&self, sender: &NSMenuItem) {
            let Some(obj) = sender.representedObject() else { return };
            let Some(s) = obj.downcast_ref::<NSString>() else { return };
            let s = s.to_string();
            let (name, arg) = match s.split_once(':') {
                Some((n, a)) => (n.to_string(), a.parse::<u64>().map(serde_json::Value::from).unwrap_or(serde_json::Value::from(a))),
                None => (s, serde_json::Value::Null),
            };
            dispatch(Event::Command { name, arg });
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            let command = item.representedObject().and_then(|o| o.downcast_ref::<NSString>().map(|s| s.to_string())).unwrap_or_default();
            if command == "toggleOnTop" {
                let on = NSApplication::sharedApplication(self.mtm()).keyWindow().is_some_and(|w| w.level() > 0);
                item.setState(if on { 1 } else { 0 });
            }
            let open_file = command == "openFile";
            if open_file {
                let little = crate::app::key_window_kind() == Some(crate::window::WindowKind::Little);
                item.setTitle(&ns(if little { "Open in Atlas" } else { "Open File…" }));
            }
            true
        }
    }
);

thread_local! {
    static TARGET: OnceCell<Retained<MenuTarget>> = const { OnceCell::new() };
    static MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

fn reserved(event: &NSEvent) -> bool {
    let mods = event.modifierFlags() & NSEventModifierFlags::DeviceIndependentFlagsMask;
    let cmd = mods.contains(NSEventModifierFlags::Command);
    let ctrl = mods.contains(NSEventModifierFlags::Control);
    let opt = mods.contains(NSEventModifierFlags::Option);
    let shift = mods.contains(NSEventModifierFlags::Shift);
    let Some(key) = event.charactersIgnoringModifiers().map(|s| s.to_string().to_lowercase()) else { return false };
    let Some(c) = key.chars().next() else { return false };
    if cmd && !ctrl {
        return matches!(c, 't' | 'w' | 'n' | 'l' | 'o')
            || (!opt && !shift && c.is_ascii_digit() && c != '0')
            || (opt && matches!(c, '\u{F700}'..='\u{F703}'));
    }
    ctrl && !cmd && !opt && !shift && matches!(c, '1'..='5')
}

fn install_monitor(mtm: MainThreadMarker) {
    let block = RcBlock::new(move |ev: NonNull<NSEvent>| -> *mut NSEvent {
        let event = unsafe { ev.as_ref() };
        if !reserved(event) {
            return ev.as_ptr();
        }
        let app = NSApplication::sharedApplication(mtm);
        let browser = |w: &objc2_app_kit::NSWindow| w.contentView().is_some_and(|v| v.isKindOfClass(crate::window::RootView::class()));
        let free = event.window(mtm).is_some_and(|w| browser(&w) && w.attachedSheet().is_none()) && app.modalWindow().is_none();
        if free && app.mainMenu().is_some_and(|m| m.performKeyEquivalent(event)) {
            return std::ptr::null_mut();
        }
        ev.as_ptr()
    });
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block) };
    MONITOR.with(|m| *m.borrow_mut() = monitor);
}

pub const CMD: u8 = 1;
const SHIFT: u8 = 2;
pub const OPT: u8 = 4;
pub const CTRL: u8 = 8;

pub fn flags(m: u8) -> NSEventModifierFlags {
    let mut f = NSEventModifierFlags::empty();
    if m & CMD != 0 {
        f |= NSEventModifierFlags::Command;
    }
    if m & SHIFT != 0 {
        f |= NSEventModifierFlags::Shift;
    }
    if m & OPT != 0 {
        f |= NSEventModifierFlags::Option;
    }
    if m & CTRL != 0 {
        f |= NSEventModifierFlags::Control;
    }
    f
}

enum Item {
    Cmd(&'static str, &'static str, &'static str, u8),
    Sys(&'static str, Sel, &'static str, u8),
    Sep,
}

use Item::*;

fn build(mtm: MainThreadMarker, title: &str, items: &[Item]) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns(title));
    let target = TARGET.with(|t| t.get_or_init(|| unsafe { msg_send![MenuTarget::alloc(mtm), init] }).clone());
    for item in items {
        let mi = match item {
            Sep => NSMenuItem::separatorItem(mtm),
            Cmd(label, command, key, m) => {
                let mi = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &ns(label), Some(sel!(atlasCommand:)), &ns(key)) };
                unsafe { mi.setTarget(Some(&target)) };
                unsafe { mi.setRepresentedObject(Some(&ns(command) as &AnyObject)) };
                mi.setKeyEquivalentModifierMask(flags(*m));
                mi
            }
            Sys(label, action, key, m) => {
                let mi = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &ns(label), Some(*action), &ns(key)) };
                mi.setKeyEquivalentModifierMask(flags(*m));
                mi
            }
        };
        menu.addItem(&mi);
    }
    menu
}

pub fn dump(mtm: MainThreadMarker) -> serde_json::Value {
    fn walk(menu: &NSMenu) -> serde_json::Value {
        let items: Vec<serde_json::Value> = menu
            .itemArray()
            .iter()
            .map(|i| match i.submenu() {
                Some(sub) => serde_json::json!({ "title": i.title().to_string(), "items": walk(&sub) }),
                None if i.isSeparatorItem() => serde_json::json!("-"),
                None => serde_json::json!(i.title().to_string()),
            })
            .collect();
        serde_json::Value::Array(items)
    }
    NSApplication::sharedApplication(mtm).mainMenu().map(|m| walk(&m)).unwrap_or_default()
}

pub fn set_key(command: &str, key: &str, mods: u8) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(bar) = NSApplication::sharedApplication(mtm).mainMenu() else { return };
    for top in bar.itemArray().iter() {
        let Some(menu) = top.submenu() else { continue };
        for item in menu.itemArray().iter() {
            let matches = item.representedObject().and_then(|o| o.downcast_ref::<NSString>().map(|s| s.to_string())).is_some_and(|s| s == command);
            if matches {
                item.setKeyEquivalent(&ns(key));
                item.setKeyEquivalentModifierMask(flags(mods));
            }
        }
    }
}

pub fn dock(mtm: MainThreadMarker, hidden_little: bool) -> Retained<NSMenu> {
    let items: &[Item] = if hidden_little {
        &[Cmd("Show Little Atlas", "toggleLittle", "", 0), Cmd("New Little Atlas", "littleArc", "", 0)]
    } else {
        &[Cmd("New Little Atlas", "littleArc", "", 0)]
    };
    build(mtm, "", items)
}

fn add_submenu(mtm: MainThreadMarker, bar: &NSMenu, menu: &NSMenu) {
    let item = NSMenuItem::new(mtm);
    item.setSubmenu(Some(menu));
    bar.addItem(&item);
}

pub fn install(mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    let bar = NSMenu::new(mtm);

    let app_menu = build(
        mtm,
        "Atlas",
        &[
            Sys("About Atlas", sel!(orderFrontStandardAboutPanel:), "", 0),
            Sep,
            Cmd("Settings…", "settings", ",", CMD),
            Cmd("Set as Default Browser", "setDefaultBrowser", "", 0),
            Sep,
            Sys("Hide Atlas", sel!(hide:), "h", CMD),
            Sys("Hide Others", sel!(hideOtherApplications:), "h", CMD | OPT),
            Sys("Show All", sel!(unhideAllApplications:), "", 0),
            Sep,
            Cmd("Quit Atlas", "quit", "q", CMD),
        ],
    );
    add_submenu(mtm, &bar, &app_menu);

    let file = build(
        mtm,
        "File",
        &[
            Cmd("New Tab", "newTab", "t", CMD),
            Cmd("New Window", "newWindow", "n", CMD),
            Cmd("New Private Tab", "newPrivateTab", "n", CMD | SHIFT),
            Cmd("New Little Atlas", "littleArc", "n", CMD | OPT),
            Cmd("New Note", "newNote", "", 0),
            Cmd("New Document", "newDocument", "", 0),
            Cmd("New Live Folder from This Site", "newLiveFolder", "", 0),
            Cmd("Make App for This Site…", "makeWebApp", "", 0),
            Sep,
            Cmd("Open File…", "openFile", "o", CMD),
            Cmd("Save Page As…", "save", "s", CMD | SHIFT),
            Cmd("Open Location…", "openLocation", "l", CMD),
            Cmd("Close Tab", "closeTab", "w", CMD),
            Cmd("Close Window", "closeWindow", "w", CMD | SHIFT),
            Cmd("Reopen Closed Tab", "reopenClosed", "t", CMD | SHIFT),
            Sep,
            Cmd("Share…", "share", "", 0),
            Cmd("Print…", "print", "p", CMD),
            Sep,
            Cmd("Import from Arc…", "importArc", "", 0),
            Cmd("Import from Search…", "importSearch", "", 0),
        ],
    );
    add_submenu(mtm, &bar, &file);

    let edit = build(
        mtm,
        "Edit",
        &[
            Sys("Undo", sel!(undo:), "z", CMD),
            Sys("Redo", sel!(redo:), "z", CMD | SHIFT),
            Sep,
            Sys("Cut", sel!(cut:), "x", CMD),
            Sys("Copy", sel!(copy:), "c", CMD),
            Sys("Paste", sel!(paste:), "v", CMD),
            Sys("Paste and Match Style", sel!(pasteAsPlainText:), "v", CMD | OPT | SHIFT),
            Sys("Select All", sel!(selectAll:), "a", CMD),
            Sep,
            Cmd("Copy URL", "copyUrl", "c", CMD | SHIFT),
            Cmd("Copy URL as Markdown", "copyUrlMarkdown", "c", CMD | SHIFT | OPT),
            Sep,
            Cmd("Find…", "find", "f", CMD),
            Cmd("Find Next", "findNext", "g", CMD),
            Cmd("Find Previous", "findPrev", "g", CMD | SHIFT),
            Sep,
            Sys("Emoji & Symbols", sel!(orderFrontCharacterPalette:), " ", CMD | CTRL),
        ],
    );
    let spelling = build(
        mtm,
        "Spelling and Grammar",
        &[
            Sys("Show Spelling and Grammar", sel!(showGuessPanel:), ":", CMD),
            Sys("Check Document Now", sel!(checkSpelling:), ";", CMD),
            Sep,
            Sys("Check Spelling While Typing", sel!(toggleContinuousSpellChecking:), "", 0),
            Sys("Check Grammar With Spelling", sel!(toggleGrammarChecking:), "", 0),
            Sys("Correct Spelling Automatically", sel!(toggleAutomaticSpellingCorrection:), "", 0),
        ],
    );
    let substitutions = build(
        mtm,
        "Substitutions",
        &[
            Sys("Show Substitutions", sel!(orderFrontSubstitutionsPanel:), "", 0),
            Sep,
            Sys("Smart Copy/Paste", sel!(toggleSmartInsertDelete:), "", 0),
            Sys("Smart Quotes", sel!(toggleAutomaticQuoteSubstitution:), "", 0),
            Sys("Smart Dashes", sel!(toggleAutomaticDashSubstitution:), "", 0),
            Sys("Smart Links", sel!(toggleAutomaticLinkDetection:), "", 0),
            Sys("Text Replacement", sel!(toggleAutomaticTextReplacement:), "", 0),
        ],
    );
    let transformations = build(
        mtm,
        "Transformations",
        &[
            Sys("Make Upper Case", sel!(uppercaseWord:), "", 0),
            Sys("Make Lower Case", sel!(lowercaseWord:), "", 0),
            Sys("Capitalize", sel!(capitalizeWord:), "", 0),
        ],
    );
    let speech = build(mtm, "Speech", &[Sys("Start Speaking", sel!(startSpeaking:), "", 0), Sys("Stop Speaking", sel!(stopSpeaking:), "", 0)]);
    let at = edit.indexOfItemWithTitle(&ns("Emoji & Symbols"));
    for sub in [&spelling, &substitutions, &transformations, &speech].into_iter().rev() {
        let item = NSMenuItem::new(mtm);
        item.setTitle(&sub.title());
        item.setSubmenu(Some(sub));
        edit.insertItem_atIndex(&item, at);
    }
    edit.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), at + 4);
    add_submenu(mtm, &bar, &edit);

    let view = build(
        mtm,
        "View",
        &[
            Cmd("Toggle Sidebar", "toggleSidebar", "s", CMD),
            Cmd("Command Bar", "openLocation", "l", CMD),
            Sep,
            Cmd("Reload Page", "reload", "r", CMD),
            Cmd("Hard Reload", "hardReload", "r", CMD | SHIFT),
            Cmd("Stop Loading", "stop", ".", CMD),
            Sep,
            Cmd("Zoom In", "zoomIn", "=", CMD),
            Cmd("Zoom Out", "zoomOut", "-", CMD),
            Cmd("Actual Size", "zoomReset", "0", CMD),
            Sep,
            Cmd("Reader Mode", "reader", "r", CMD | OPT | SHIFT),
            Cmd("Darken This Site", "toggleDarken", "", 0),
            Cmd("Picture in Picture", "pip", "p", CMD | CTRL),
            Cmd("Toggle Blocking on This Site", "toggleBlocking", "", 0),
            Sep,
            Cmd("Split View", "splitView", "=", CMD | CTRL),
            Cmd("Close Split", "closeSplit", "-", CMD | CTRL),
            Cmd("Rotate Split", "splitOrientation", "", 0),
            Cmd("Equalize Split", "equalizeSplit", "", 0),
            Sep,
            Cmd("Open Hovered Link in Peek", "peek", "", 0),
            Cmd("Close Peek", "closePeek", "", 0),
            Sep,
            Sys("Enter Full Screen", sel!(toggleFullScreen:), "f", CMD | CTRL),
            Cmd("Developer Tools", "inspector", "i", CMD | OPT),
            Cmd("View Source", "viewSource", "u", CMD | OPT),
        ],
    );
    add_submenu(mtm, &bar, &view);

    let history = build(
        mtm,
        "History",
        &[
            Cmd("Back", "back", "[", CMD),
            Cmd("Forward", "forward", "]", CMD),
            Sep,
            Cmd("Show History", "history", "y", CMD),
            Cmd("Archived Tabs", "archive", "a", CMD | OPT),
            Cmd("Downloads", "downloads", "j", CMD | SHIFT),
        ],
    );
    add_submenu(mtm, &bar, &history);

    let tabs = build(
        mtm,
        "Tabs",
        &[
            Cmd("Pin / Unpin Tab", "togglePin", "d", CMD),
            Cmd("Add to Favorites", "favorite", "d", CMD | SHIFT),
            Cmd("Archive Tab", "archiveTab", "", 0),
            Cmd("Duplicate Tab", "duplicateTab", "", 0),
            Cmd("Mute Tab", "muteTab", "m", CMD | SHIFT),
            Cmd("Clear Unpinned Tabs", "clearUnpinned", "k", CMD | SHIFT),
            Sep,
            Cmd("Next Tab", "nextTab", "\u{F701}", CMD | OPT),
            Cmd("Previous Tab", "prevTab", "\u{F700}", CMD | OPT),
            Cmd("Recent Tab", "mruNext", "\t", CTRL),
            Cmd("Previous Recent Tab", "mruPrev", "\t", CTRL | SHIFT),
            Sep,
            Cmd("Tab 1", "selectIndex:1", "1", CMD),
            Cmd("Tab 2", "selectIndex:2", "2", CMD),
            Cmd("Tab 3", "selectIndex:3", "3", CMD),
            Cmd("Tab 4", "selectIndex:4", "4", CMD),
            Cmd("Tab 5", "selectIndex:5", "5", CMD),
            Cmd("Tab 6", "selectIndex:6", "6", CMD),
            Cmd("Tab 7", "selectIndex:7", "7", CMD),
            Cmd("Tab 8", "selectIndex:8", "8", CMD),
            Cmd("Last Tab", "selectIndex:9", "9", CMD),
        ],
    );
    add_submenu(mtm, &bar, &tabs);

    let extensions = build(
        mtm,
        "Extensions",
        &[
            Cmd("Manage Extensions…", "extMenu", "", 0),
            Cmd("Add Extension from Web Store", "extInstallStore", "", 0),
            Cmd("Load Unpacked Extension…", "extLoadUnpacked", "", 0),
            Sep,
            Cmd("Get Extensions…", "extGetMore", "", 0),
        ],
    );
    add_submenu(mtm, &bar, &extensions);
    let tools = build(
        mtm,
        "Tools",
        &[
            Cmd("Boost This Site…", "newBoost", "b", CMD | OPT),
            Cmd("Toggle Boost", "toggleBoost", "", 0),
            Cmd("Zap Elements", "zap", "z", CMD | OPT | SHIFT),
            Cmd("Restore Last Zapped Element", "unzap", "", 0),
            Cmd("All Boosts", "boosts", "", 0),
            Sep,
            Cmd("Summarize Page", "summarizePage", "", 0),
            Cmd("Tidy Tab Titles", "tidyTitles", "", 0),
            Sep,
            Cmd("Capture", "capture", "2", CMD | SHIFT),
            Cmd("Capture Visible Page", "captureVisible", "", 0),
            Sep,
            Cmd("Air Traffic Control…", "atc", "", 0),
        ],
    );
    add_submenu(mtm, &bar, &tools);

    let window = build(
        mtm,
        "Window",
        &[
            Sys("Minimize", sel!(performMiniaturize:), "m", CMD),
            Sys("Zoom", sel!(performZoom:), "", 0),
            Sep,
            Cmd("Tab Memory", "tabMemory", "", 0),
            Cmd("Keep Window on Top", "toggleOnTop", "", 0),
            Cmd("Show or Hide Little Atlas", "toggleLittle", "", 0),
            Sep,
            Sys("Bring All to Front", sel!(arrangeInFront:), "", 0),
        ],
    );
    add_submenu(mtm, &bar, &window);
    app.setWindowsMenu(Some(&window));

    let help = build(mtm, "Help", &[Cmd("Keyboard Shortcuts", "shortcuts", "/", CMD)]);
    add_submenu(mtm, &bar, &help);
    app.setHelpMenu(Some(&help));

    app.setMainMenu(Some(&bar));
    install_monitor(mtm);
}
