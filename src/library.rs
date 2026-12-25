use crate::app::{dispatch, App, Event};
use crate::chrome::ChromeView;
use crate::state::Id;
use crate::util::{data_dir, ns, now_ms};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, AllocAnyThread, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSBitmapImageFileType, NSBitmapImageRep, NSDragOperation, NSDraggingContext, NSDraggingItem,
    NSDraggingSession, NSDraggingSource, NSEvent, NSEventModifierFlags, NSEventType, NSImage, NSImageCompressionFactor, NSMenu, NSMenuItem,
    NSPasteboard, NSPasteboardItem, NSPasteboardTypeFileURL, NSPasteboardTypePNG, NSPasteboardTypeTIFF, NSPasteboardWriting, NSView, NSWorkspace,
};
use objc2_core_foundation::CGSize;
use objc2_core_graphics::CGImage;
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSError, NSFileManager, NSHTTPURLResponse, NSInteger, NSNumber, NSObject, NSObjectProtocol, NSPoint, NSProcessInfo,
    NSRect, NSString, NSTimer, NSURL, NSUserDefaults,
};
use objc2_web_kit::WKURLSchemeTask;
use serde::Serialize;
use serde_json::{json, Value};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::time::{SystemTime, UNIX_EPOCH};

#[link(name = "QuickLookThumbnailing", kind = "framework")]
unsafe extern "C" {}

#[link(name = "Quartz", kind = "framework")]
unsafe extern "C" {}

const MAX_SHOTS: usize = 30;
const MAX_THUMBS: usize = 160;
const IMAGE_EXTS: [&str; 7] = ["png", "jpg", "jpeg", "heic", "tiff", "tif", "gif"];

#[derive(Serialize, Clone)]
struct Shot {
    path: String,
    name: String,
    mtime: u64,
    size: u64,
}

struct Scan {
    shots: Vec<Shot>,
    files: Vec<Shot>,
    sizes: HashMap<String, u64>,
    dirs: Vec<PathBuf>,
    marks: Vec<Option<SystemTime>>,
}

#[derive(Default)]
struct Lib {
    shots: Vec<Shot>,
    files: Vec<Shot>,
    sizes: HashMap<String, u64>,
    dirs: Vec<PathBuf>,
    marks: Vec<Option<SystemTime>>,
    seen: u64,
    scanning: bool,
    again: bool,
    thumbs: HashMap<String, std::rc::Rc<Vec<u8>>>,
    order: VecDeque<String>,
    tasks: HashMap<u64, Retained<ProtocolObject<dyn WKURLSchemeTask>>>,
    ql: Vec<String>,
    ql_index: usize,
    drag_win: Option<Id>,
}

thread_local! {
    static LIB: RefCell<Lib> = RefCell::new(Lib { seen: load_seen(), ..Default::default() });
    static NEXT_TASK: Cell<u64> = const { Cell::new(1) };
    static TARGET: OnceCell<Retained<LibraryTarget>> = const { OnceCell::new() };
    static DRAG: OnceCell<Retained<LibraryDrag>> = const { OnceCell::new() };
    static QL: OnceCell<Retained<LibraryPreview>> = const { OnceCell::new() };
}

fn seen_path() -> PathBuf {
    data_dir().join("library.json")
}

fn load_seen() -> u64 {
    if let Some(v) = std::fs::read(seen_path()).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
        return v["seen"].as_u64().unwrap_or(0);
    }
    let now = now_ms();
    save_seen(now);
    now
}

fn save_seen(seen: u64) {
    let path = seen_path();
    std::thread::spawn(move || {
        let _ = std::fs::write(path, json!({ "seen": seen }).to_string());
    });
}

fn home() -> PathBuf {
    crate::util::user_home()
}

fn downloads_dir() -> PathBuf {
    home().join("Downloads")
}

fn screenshot_dir() -> PathBuf {
    if std::env::var("ATLAS_HOME").is_ok() {
        return home().join("Desktop");
    }
    let defaults = NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(&ns("com.apple.screencapture")));
    let location = defaults.and_then(|d| d.stringForKey(&ns("location"))).map(|s| s.to_string()).unwrap_or_default();
    let location = location.trim();
    let dir = if location.is_empty() {
        home().join("Desktop")
    } else if let Some(rest) = location.strip_prefix("~") {
        home().join(rest.trim_start_matches('/'))
    } else {
        PathBuf::from(location)
    };
    if dir.is_dir() { dir } else { home().join("Desktop") }
}

fn is_shot(name: &str) -> bool {
    let lower = name.to_lowercase();
    let ext_ok = lower.rsplit_once('.').is_some_and(|(_, e)| IMAGE_EXTS.contains(&e));
    ext_ok && (lower.starts_with("screenshot") || lower.starts_with("screen shot") || lower.starts_with("atlas capture"))
}

fn mtime_ms(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn marks(dirs: &[PathBuf]) -> Vec<Option<SystemTime>> {
    dirs.iter().map(|d| std::fs::metadata(d).and_then(|m| m.modified()).ok()).collect()
}

fn scan(downloads: Vec<String>) -> Scan {
    let mut dirs = vec![screenshot_dir()];
    let dl = downloads_dir();
    if !dirs.contains(&dl) {
        dirs.push(dl.clone());
    }
    let marks = marks(&dirs);
    let files = folder_files(&dl);
    let mut shots = Vec::new();
    for dir in &dirs {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !is_shot(&name) {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            shots.push(Shot {
                path: e.path().to_string_lossy().to_string(),
                name,
                mtime: meta.modified().map(mtime_ms).unwrap_or(0),
                size: meta.len(),
            });
        }
    }
    shots.sort_by(|a, b| b.mtime.cmp(&a.mtime));
    shots.truncate(MAX_SHOTS);
    let sizes = downloads.into_iter().filter_map(|p| std::fs::metadata(&p).ok().map(|m| (p, m.len()))).collect();
    Scan { shots, files, sizes, dirs, marks }
}

fn folder_files(dir: &Path) -> Vec<Shot> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<Shot> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let lower = name.to_lowercase();
            if name.starts_with('.') || is_shot(&name) || lower.ends_with(".download") || lower.ends_with(".crdownload") || lower.ends_with(".part") {
                return None;
            }
            let meta = e.metadata().ok()?;
            let is_app = meta.is_dir() && lower.ends_with(".app");
            if !meta.is_file() && !is_app {
                return None;
            }
            let mtime = meta.created().or_else(|_| meta.modified()).map(mtime_ms).unwrap_or(0);
            Some(Shot { path: e.path().to_string_lossy().to_string(), name, mtime, size: if is_app { 0 } else { meta.len() } })
        })
        .collect();
    files.sort_by(|a, b| b.mtime.cmp(&a.mtime));
    files.truncate(MAX_SHOTS);
    files
}

fn start_scan() {
    let busy = LIB.with(|l| {
        let mut l = l.borrow_mut();
        if l.scanning {
            l.again = true;
            return true;
        }
        l.scanning = true;
        false
    });
    if busy {
        return;
    }
    let paths: Vec<String> = crate::downloads::list().into_iter().filter(|d| d.state == "done").map(|d| d.path).take(60).collect();
    std::thread::spawn(move || {
        let result = scan(paths);
        crate::search::on_main(Box::new(move || dispatch(Event::Async(Box::new(move |app| apply(app, result))))));
    });
}

fn apply(app: &mut App, scan: Scan) {
    let again = LIB.with(|l| {
        let mut l = l.borrow_mut();
        l.shots = scan.shots;
        l.files = scan.files;
        l.sizes = scan.sizes;
        l.dirs = scan.dirs;
        l.marks = scan.marks;
        l.scanning = false;
        std::mem::take(&mut l.again)
    });
    app.broadcast(snapshot());
    if again {
        start_scan();
    }
}

fn snapshot() -> Value {
    LIB.with(|l| {
        let l = l.borrow();
        let unseen = l.shots.first().is_some_and(|s| s.mtime > l.seen);
        let dir = l.dirs.first().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
        json!({ "type": "library", "shots": l.shots, "files": l.files, "sizes": l.sizes, "unseen": unseen, "dir": dir })
    })
}

pub fn tick(app: &App) {
    if !NSApplication::sharedApplication(app.mtm).isActive() {
        return;
    }
    let (dirs, old, scanning) = LIB.with(|l| {
        let l = l.borrow();
        (l.dirs.clone(), l.marks.clone(), l.scanning)
    });
    if scanning {
        return;
    }
    if dirs.is_empty() || marks(&dirs) != old {
        start_scan();
    }
}

fn allowed(path: &str) -> bool {
    let p = Path::new(path);
    if !p.is_absolute() || p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return false;
    }
    let in_dir = LIB.with(|l| l.borrow().dirs.iter().any(|d| p.parent() == Some(d.as_path())));
    in_dir || p.parent() == Some(downloads_dir().as_path()) || crate::downloads::list().iter().any(|d| d.path == path)
}

fn file_url(path: &str) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&ns(path))
}

fn is_image(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, e)| IMAGE_EXTS.contains(&e.to_lowercase().as_str()))
}

pub fn on_ui(app: &mut App, win: Id, t: &str, msg: &Value) -> bool {
    if t != "library" {
        return false;
    }
    let path = msg["path"].as_str().unwrap_or("").to_string();
    match msg["op"].as_str().unwrap_or("") {
        "hello" => app.send_to(win, snapshot()),
        "open" => {
            let now = now_ms();
            LIB.with(|l| l.borrow_mut().seen = now);
            save_seen(now);
            app.broadcast(snapshot());
            start_scan();
        }
        "showAll" => crate::pages::open_page(app, win, "atlas://library#downloads"),
        "cancel" => {
            if let Some(id) = msg["id"].as_u64() {
                crate::downloads::cancel(id);
            }
        }
        "menu" => menu(app, win, &path, msg["id"].as_u64(), msg["x"].as_f64().unwrap_or(0.0), msg["y"].as_f64().unwrap_or(0.0)),
        "drag" => drag(app, win, &path, msg["x"].as_f64().unwrap_or(0.0), msg["y"].as_f64().unwrap_or(0.0)),
        "preview" => {
            let list: Vec<String> = msg["paths"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
            preview(app, win, list, msg["index"].as_u64().unwrap_or(0) as usize);
        }
        op => run(app, win, op, &path),
    }
    true
}

fn run(app: &mut App, win: Id, op: &str, path: &str) {
    if path.is_empty() || !allowed(path) {
        return;
    }
    match op {
        "launch" if path.to_lowercase().ends_with(".pdf") => crate::pdfedit::open_path(app, win, path),
        "launch" => {
            NSWorkspace::sharedWorkspace().openURL(&file_url(path));
        }
        "reveal" => NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[file_url(path)])),
        "copy" => {
            copy(path);
            let text = if is_image(path) { "Copied image to clipboard" } else { "Copied file to clipboard" };
            app.send_to(win, json!({ "type": "toast", "text": text }));
        }
        "trash" => confirm_trash(app, win, path),
        "preview" => preview(app, win, vec![path.to_string()], 0),
        "atlas" => crate::docedit::open_in_atlas(app, win, path),
        _ => {}
    }
}

fn copy(path: &str) {
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    let item = NSPasteboardItem::new();
    let url = file_url(path);
    if let Some(s) = url.absoluteString() {
        unsafe { item.setString_forType(&s, NSPasteboardTypeFileURL) };
    }
    if is_image(path) {
        let lower = path.to_lowercase();
        if lower.ends_with(".png") {
            if let Ok(bytes) = std::fs::read(path) {
                unsafe { item.setData_forType(&NSData::with_bytes(&bytes), NSPasteboardTypePNG) };
            }
        } else if let Some(tiff) = NSImage::initWithContentsOfURL(NSImage::alloc(), &url).and_then(|i| i.TIFFRepresentation()) {
            unsafe { item.setData_forType(&tiff, NSPasteboardTypeTIFF) };
        }
    }
    let writer: Retained<ProtocolObject<dyn NSPasteboardWriting>> = ProtocolObject::from_retained(item);
    pb.writeObjects(&NSArray::from_retained_slice(&[writer]));
}

fn confirm_trash(app: &App, win: Id, path: &str) {
    let Some(w) = app.window(win) else { return };
    let name = Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let alert = NSAlert::new(app.mtm);
    alert.setMessageText(&ns(&format!("Move “{name}” to the Trash?")));
    alert.setInformativeText(&ns("You can restore it from the Trash in Finder."));
    alert.addButtonWithTitle(&ns("Move to Trash"));
    alert.addButtonWithTitle(&ns("Cancel"));
    let path = path.to_string();
    let block = RcBlock::new(move |resp: isize| {
        if resp != NSAlertFirstButtonReturn {
            return;
        }
        let _ = NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&file_url(&path), None);
        dispatch(Event::DownloadsChanged);
        start_scan();
    });
    let window = w.window.clone();
    let timer = RcBlock::new(move |_t: NonNull<NSTimer>| alert.beginSheetModalForWindow_completionHandler(&window, Some(&block)));
    unsafe {
        let _ = NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.0, false, &timer);
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasLibraryTarget"]
    struct LibraryTarget;

    unsafe impl NSObjectProtocol for LibraryTarget {}

    impl LibraryTarget {
        #[unsafe(method(libraryAction:))]
        fn library_action(&self, sender: &NSMenuItem) {
            let Some(obj) = sender.representedObject() else { return };
            let Some(s) = obj.downcast_ref::<NSString>() else { return };
            let Ok(v) = serde_json::from_str::<Value>(&s.to_string()) else { return };
            dispatch(Event::Async(Box::new(move |app| {
                let win = v["win"].as_u64().unwrap_or(0);
                let path = v["path"].as_str().unwrap_or("");
                match v["op"].as_str().unwrap_or("") {
                    "cancel" => {
                        if let Some(id) = v["id"].as_u64() {
                            crate::downloads::cancel(id);
                        }
                    }
                    op => run(app, win, op, path),
                }
            })));
        }
    }
);

fn menu(app: &App, win: Id, path: &str, id: Option<u64>, x: f64, y: f64) {
    let Some(w) = app.window(win) else { return };
    let mtm = app.mtm;
    let active = id.is_some_and(|id| crate::downloads::list().iter().any(|d| d.id == id && (d.state == "downloading" || d.state == "starting")));
    let exists = !path.is_empty() && Path::new(path).exists();
    let items: Vec<Option<(&str, &str)>> = if active {
        vec![Some(("Cancel Download", "cancel"))]
    } else if !exists {
        return;
    } else {
        let mut items = vec![];
        if crate::docedit::is_docx(path) {
            items.push(Some(("Open in Atlas", "atlas")));
        }
        items.extend([
            Some(("Open", "launch")),
            Some(("Quick Look", "preview")),
            Some(("Show in Finder", "reveal")),
            None,
            Some((if is_image(path) { "Copy Image" } else { "Copy" }, "copy")),
            None,
            Some(("Move to Trash…", "trash")),
        ]);
        items
    };
    let target = TARGET.with(|t| t.get_or_init(|| unsafe { msg_send![LibraryTarget::alloc(mtm), init] }).clone());
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    for it in items {
        let mi = match it {
            None => NSMenuItem::separatorItem(mtm),
            Some((label, op)) => {
                let mi = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &ns(label), Some(sel!(libraryAction:)), &ns("")) };
                let payload = json!({ "op": op, "path": path, "id": id, "win": win }).to_string();
                unsafe {
                    mi.setTarget(Some(&target));
                    mi.setRepresentedObject(Some(&ns(&payload) as &AnyObject));
                }
                mi
            }
        };
        menu.addItem(&mi);
    }
    let chrome = w.chrome.clone();
    let block = RcBlock::new(move |_t: NonNull<NSTimer>| {
        let view: &NSView = &chrome;
        let h = view.bounds().size.height;
        let p = if view.isFlipped() { NSPoint::new(x, y) } else { NSPoint::new(x, h - y) };
        menu.popUpMenuPositioningItem_atLocation_inView(None, p, Some(view));
    });
    unsafe {
        let _ = NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.0, false, &block);
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasLibraryDrag"]
    struct LibraryDrag;

    unsafe impl NSObjectProtocol for LibraryDrag {}

    unsafe impl NSDraggingSource for LibraryDrag {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn mask(&self, _session: &NSDraggingSession, _context: NSDraggingContext) -> NSDragOperation {
            NSDragOperation::Copy
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _session: &NSDraggingSession, _point: NSPoint, _op: NSDragOperation) {
            let win = LIB.with(|l| l.borrow_mut().drag_win.take());
            if let Some(win) = win {
                dispatch(Event::Async(Box::new(move |app| release_mouse(app, win))));
            }
        }
    }
);

fn release_mouse(app: &App, win: Id) {
    let Some(w) = app.window(win) else { return };
    let loc = w.window.mouseLocationOutsideOfEventStream();
    let up = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::LeftMouseUp,
        loc,
        NSEventModifierFlags::empty(),
        NSProcessInfo::processInfo().systemUptime(),
        w.window.windowNumber(),
        None,
        0,
        1,
        0.0,
    );
    if let Some(up) = up {
        let view: &NSView = &w.chrome;
        view.mouseUp(&up);
    }
    app.send_to(win, json!({ "type": "libraryDragEnd" }));
}

fn drag_image(path: &str) -> Retained<NSImage> {
    let cached = LIB.with(|l| {
        let l = l.borrow();
        l.order.iter().rev().find(|k| k.ends_with(&format!("\n{path}"))).and_then(|k| l.thumbs.get(k).cloned())
    });
    cached
        .and_then(|bytes| NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&bytes)))
        .unwrap_or_else(|| NSWorkspace::sharedWorkspace().iconForFile(&ns(path)))
}

fn drag(app: &mut App, win: Id, path: &str, x: f64, y: f64) {
    if path.is_empty() || !allowed(path) || !Path::new(path).exists() {
        return;
    }
    let Some(w) = app.window(win) else { return };
    let mtm = app.mtm;
    let chrome: Retained<ChromeView> = w.chrome.clone();
    let view: &NSView = &chrome;
    let h = view.bounds().size.height;
    let p = if view.isFlipped() { NSPoint::new(x, y) } else { NSPoint::new(x, h - y) };
    let image = drag_image(path);
    let size = image.size();
    let scale = if size.width > 0.0 && size.height > 0.0 { 96.0 / size.width.max(size.height) } else { 1.0 };
    let (dw, dh) = (size.width * scale, size.height * scale);
    let url = file_url(path);
    let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), ProtocolObject::from_ref(&*url));
    unsafe { item.setDraggingFrame_contents(NSRect::new(NSPoint::new(p.x - dw / 2.0, p.y - dh / 2.0), CGSize::new(dw, dh)), Some(&image as &AnyObject)) };
    let current = NSApplication::sharedApplication(mtm)
        .currentEvent()
        .filter(|e| matches!(e.r#type(), NSEventType::LeftMouseDragged | NSEventType::LeftMouseDown));
    let event = current.or_else(|| {
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            NSEventType::LeftMouseDragged,
            view.convertPoint_toView(p, None),
            NSEventModifierFlags::empty(),
            NSProcessInfo::processInfo().systemUptime(),
            w.window.windowNumber(),
            None,
            0,
            1,
            1.0,
        )
    });
    let Some(event) = event else { return };
    let source = DRAG.with(|d| d.get_or_init(|| unsafe { msg_send![LibraryDrag::alloc(mtm), init] }).clone());
    LIB.with(|l| l.borrow_mut().drag_win = Some(win));
    view.beginDraggingSessionWithItems_event_source(&NSArray::from_retained_slice(&[item]), &event, ProtocolObject::from_ref(&*source));
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasLibraryPreview"]
    struct LibraryPreview;

    unsafe impl NSObjectProtocol for LibraryPreview {}

    impl LibraryPreview {
        #[unsafe(method(numberOfPreviewItemsInPreviewPanel:))]
        fn count(&self, _panel: &AnyObject) -> NSInteger {
            LIB.with(|l| l.borrow().ql.len() as NSInteger)
        }

        #[unsafe(method_id(previewPanel:previewItemAtIndex:))]
        fn item(&self, _panel: &AnyObject, index: NSInteger) -> Option<Retained<NSURL>> {
            LIB.with(|l| l.borrow().ql.get(index.max(0) as usize).map(|p| file_url(p)))
        }
    }
);

fn panel_class() -> Option<&'static AnyClass> {
    AnyClass::get(c"QLPreviewPanel")
}

pub fn ql_wanted() -> bool {
    LIB.with(|l| !l.borrow().ql.is_empty())
}

pub fn ql_begin(panel: &AnyObject, mtm: MainThreadMarker) {
    let source = QL.with(|q| q.get_or_init(|| unsafe { msg_send![LibraryPreview::alloc(mtm), init] }).clone());
    let index = LIB.with(|l| l.borrow().ql_index) as NSInteger;
    unsafe {
        let _: () = msg_send![panel, setDataSource: &*source];
        let _: () = msg_send![panel, reloadData];
        let _: () = msg_send![panel, setCurrentPreviewItemIndex: index];
    }
}

pub fn ql_end(panel: &AnyObject) {
    unsafe {
        let _: () = msg_send![panel, setDataSource: std::ptr::null::<AnyObject>()];
    }
    LIB.with(|l| l.borrow_mut().ql.clear());
}

fn preview(app: &App, win: Id, paths: Vec<String>, index: usize) {
    let paths: Vec<String> = paths.into_iter().filter(|p| allowed(p) && Path::new(p).exists()).take(MAX_SHOTS * 2).collect();
    if paths.is_empty() {
        return;
    }
    let Some(w) = app.window(win) else { return };
    let Some(cls) = panel_class() else { return };
    let index = index.min(paths.len() - 1);
    unsafe {
        let panel: *mut AnyObject = msg_send![cls, sharedPreviewPanel];
        let Some(panel) = panel.as_ref() else { return };
        let visible: bool = msg_send![panel, isVisible];
        let same = LIB.with(|l| {
            let l = l.borrow();
            l.ql.get(l.ql_index) == paths.get(index)
        });
        if visible && same {
            let _: () = msg_send![panel, orderOut: std::ptr::null::<AnyObject>()];
            return;
        }
        LIB.with(|l| {
            let mut l = l.borrow_mut();
            l.ql = paths;
            l.ql_index = index;
        });
        w.window.makeFirstResponder(Some(&w.chrome));
        if visible {
            let _: () = msg_send![panel, reloadData];
            let _: () = msg_send![panel, setCurrentPreviewItemIndex: index as NSInteger];
        } else {
            let _: () = msg_send![panel, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
        }
    }
}

pub fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%' && i + 2 < bytes.len())
            .then(|| std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()))
            .flatten();
        match hex {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn query(q: &str) -> HashMap<String, String> {
    q.split('&').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), decode(v))).collect()
}

fn respond(task: &ProtocolObject<dyn WKURLSchemeTask>, status: isize, body: &[u8], mime: &str) {
    unsafe {
        let Some(url) = task.request().URL() else { return };
        let cache = if status == 200 { "max-age=31536000, immutable" } else { "no-cache" };
        let headers = NSDictionary::from_retained_objects(&[&*ns("Content-Type"), &*ns("Cache-Control")], &[ns(mime), ns(cache)]);
        let Some(response) = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(NSHTTPURLResponse::alloc(), &url, status, Some(&ns("HTTP/1.1")), Some(&headers)) else {
            return;
        };
        task.didReceiveResponse(&response);
        task.didReceiveData(&NSData::with_bytes(body));
        task.didFinish();
    }
}

fn mime_of(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) { "image/png" } else { "image/jpeg" }
}

pub fn thumb(task: &ProtocolObject<dyn WKURLSchemeTask>, rest: &str) {
    let q = query(rest.split_once('?').map(|(_, q)| q).unwrap_or(""));
    let path = q.get("p").cloned().unwrap_or_default();
    let px = q.get("s").and_then(|s| s.parse::<f64>().ok()).unwrap_or(160.0).clamp(32.0, 640.0);
    if path.is_empty() || !allowed(&path) {
        respond(task, 404, b"", "text/plain");
        return;
    }
    let key = format!("{}:{}\n{}", px as u32, q.get("m").map(String::as_str).unwrap_or(""), path);
    if let Some(bytes) = LIB.with(|l| l.borrow().thumbs.get(&key).cloned()) {
        respond(task, 200, &bytes, mime_of(&bytes));
        return;
    }
    let id = NEXT_TASK.with(|n| n.replace(n.get() + 1));
    LIB.with(|l| l.borrow_mut().tasks.insert(id, task.retain()));
    let Some(req_cls) = AnyClass::get(c"QLThumbnailGenerationRequest") else { return finish(id, key, None) };
    let Some(gen_cls) = AnyClass::get(c"QLThumbnailGenerator") else { return finish(id, key, None) };
    let url = file_url(&path);
    let block = RcBlock::new(move |rep: *mut AnyObject, _err: *mut NSError| {
        let bytes = unsafe { rep.as_ref() }.and_then(encode);
        let key = key.clone();
        crate::search::on_main(Box::new(move || finish(id, key, bytes)));
    });
    unsafe {
        let req: Retained<AnyObject> = msg_send![msg_send![req_cls, alloc], initWithFileAtURL: &*url, size: CGSize::new(px / 2.0, px / 2.0), scale: 2.0f64, representationTypes: usize::MAX];
        let generator: *mut AnyObject = msg_send![gen_cls, sharedGenerator];
        let _: () = msg_send![generator, generateBestRepresentationForRequest: &*req, completionHandler: &*block];
    }
}

fn encode(rep: &AnyObject) -> Option<Vec<u8>> {
    let cg: *mut CGImage = unsafe { msg_send![rep, CGImage] };
    let cg = unsafe { cg.as_ref() }?;
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), cg);
    let data = unsafe {
        if bitmap.hasAlpha() {
            let props: Retained<NSDictionary<_, AnyObject>> = NSDictionary::new();
            bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &props)
        } else {
            let q = NSNumber::new_f64(0.82);
            let props = NSDictionary::from_slices(&[NSImageCompressionFactor], &[&*q as &AnyObject]);
            bitmap.representationUsingType_properties(NSBitmapImageFileType::JPEG, &props)
        }
    }?;
    Some(data.to_vec())
}

fn finish(id: u64, key: String, bytes: Option<Vec<u8>>) {
    let task = LIB.with(|l| {
        let mut l = l.borrow_mut();
        if let Some(b) = &bytes {
            if !l.thumbs.contains_key(&key) {
                l.order.push_back(key.clone());
                l.thumbs.insert(key, std::rc::Rc::new(b.clone()));
                while l.order.len() > MAX_THUMBS {
                    if let Some(old) = l.order.pop_front() {
                        l.thumbs.remove(&old);
                    }
                }
            }
        }
        l.tasks.remove(&id)
    });
    let Some(task) = task else { return };
    match bytes {
        Some(b) => respond(&task, 200, &b, mime_of(&b)),
        None => respond(&task, 404, b"", "text/plain"),
    }
}

pub fn stop(task: &ProtocolObject<dyn WKURLSchemeTask>) {
    let ptr = task as *const ProtocolObject<dyn WKURLSchemeTask>;
    LIB.with(|l| l.borrow_mut().tasks.retain(|_, t| !std::ptr::eq(&**t, ptr)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_screenshots() {
        assert!(is_shot("Screenshot 2026-12-18 at 10.00.00.png"));
        assert!(is_shot("Screen Shot 2020-01-01 at 1.png"));
        assert!(is_shot("Atlas Capture 2026-12-18 at 10.00.00.png"));
        assert!(!is_shot("Screenshot notes.txt"));
        assert!(!is_shot("photo.png"));
        assert!(!is_shot(".Screenshot 2026.png"));
    }

    #[test]
    fn decodes_query() {
        let q = query("s=320&m=12&p=%2FUsers%2Fme%2FDesktop%2FScreenshot%201.png");
        assert_eq!(q["p"], "/Users/me/Desktop/Screenshot 1.png");
        assert_eq!(q["s"], "320");
        assert_eq!(decode("%E2%80%AF"), "\u{202f}");
        assert_eq!(decode("100%"), "100%");
    }
}
