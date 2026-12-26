use super::{bridge, context, mtm, records, store_id, with, Record};
use crate::app::{dispatch, App, Event};
use crate::state::Id;
use crate::util::ns;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, MainThreadOnly};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSControlStateValueOn, NSImage, NSMenu, NSMenuItem, NSView,
};
use objc2_foundation::{
    NSDataBase64EncodingOptions, NSDictionary, NSObject, NSObjectProtocol, NSPoint, NSRect, NSRectEdge, NSSize, NSString, NSTimer,
};
use objc2_web_kit::*;
use serde_json::{json, Value};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ptr::NonNull;

const MAX_ICONS: usize = 256;

thread_local! {
    static ICONS: RefCell<HashMap<(String, Id), String>> = RefCell::new(HashMap::new());
    static SENT: RefCell<HashMap<Id, String>> = RefCell::new(HashMap::new());
    static SCHEDULED: Cell<bool> = const { Cell::new(false) };
    static TARGET: OnceCell<Retained<MenuTarget>> = const { OnceCell::new() };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasExtMenuTarget"]
    pub struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    impl MenuTarget {
        #[unsafe(method(atlasExtCommand:))]
        fn run(&self, sender: &NSMenuItem) {
            let Some(obj) = sender.representedObject() else { return };
            let Some(s) = obj.downcast_ref::<NSString>() else { return };
            let Ok(v) = serde_json::from_str::<Value>(&s.to_string()) else { return };
            let name = v["name"].as_str().unwrap_or("").to_string();
            dispatch(Event::Command { name, arg: v["arg"].clone() });
        }
    }
);

fn target() -> Retained<MenuTarget> {
    TARGET.with(|t| t.get_or_init(|| unsafe { msg_send![MenuTarget::alloc(mtm()), init] }).clone())
}

pub fn invalidate(id: &str) {
    ICONS.with(|i| i.borrow_mut().retain(|(e, _), _| e != id));
}

pub fn schedule_push() {
    if SCHEDULED.with(|s| s.replace(true)) {
        return;
    }
    let block = RcBlock::new(|_t: NonNull<NSTimer>| {
        SCHEDULED.with(|s| s.set(false));
        push_now();
    });
    unsafe {
        let _ = NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.0, false, &block);
    }
}

pub fn push(_app: &App) {
    push_now();
}

fn png(img: &NSImage) -> Option<String> {
    let tiff = img.TIFFRepresentation()?;
    let rep = NSBitmapImageRep::imageRepWithData(&tiff)?;
    let data = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }?;
    let b64 = data.base64EncodedStringWithOptions(NSDataBase64EncodingOptions::empty());
    Some(format!("data:image/png;base64,{b64}"))
}

fn action_for(ctx: &WKWebExtensionContext, tab: Option<Id>) -> Option<Retained<WKWebExtensionAction>> {
    let proto = tab.map(bridge::tab_proto);
    unsafe { ctx.actionForTab(proto.as_deref()) }
}

fn icon_for(id: &str, ctx: &WKWebExtensionContext, action: Option<&WKWebExtensionAction>, tab: Option<Id>) -> String {
    let key = (id.to_string(), tab.unwrap_or(0));
    if let Some(hit) = ICONS.with(|i| i.borrow().get(&key).cloned()) {
        return hit;
    }
    let size = NSSize::new(32.0, 32.0);
    let img = action
        .and_then(|a| unsafe { a.iconForSize(size) })
        .or_else(|| unsafe { ctx.webExtension().actionIconForSize(size) })
        .or_else(|| unsafe { ctx.webExtension().iconForSize(size) });
    let url = img.and_then(|i| png(&i)).unwrap_or_default();
    ICONS.with(|i| {
        let mut i = i.borrow_mut();
        if i.len() >= MAX_ICONS {
            i.clear();
        }
        i.insert(key, url.clone());
    });
    url
}

fn item_json(rec: &Record, tab: Option<Id>) -> Value {
    let ctx = if rec.enabled { context(&rec.id) } else { None };
    let mut v = json!({
        "id": rec.id,
        "name": rec.name,
        "enabled": rec.enabled,
        "pinned": rec.pinned,
        "loaded": ctx.is_some(),
    });
    if let Some(ctx) = ctx {
        let action = action_for(&ctx, tab);
        v["icon"] = json!(icon_for(&rec.id, &ctx, action.as_deref(), tab));
        if let Some(a) = action {
            unsafe {
                v["badge"] = json!(a.badgeText().to_string());
                v["label"] = json!(a.label().to_string());
                v["actionEnabled"] = json!(a.isEnabled());
            }
        }
    }
    v
}

fn store_title(title: &str) -> String {
    let t = title.trim();
    let t = t.strip_suffix("- Chrome Web Store").unwrap_or(t).trim();
    t.strip_suffix(" -").unwrap_or(t).trim().to_string()
}

pub fn push_now() {
    let recs = records();
    let installing = with(|s| s.installing.clone());
    let wins = bridge::mirror(|m| {
        m.windows
            .iter()
            .filter(|w| !w.closing)
            .map(|w| {
                let tab = w.active.and_then(|a| m.tabs.get(&a));
                (w.id, w.ready, w.active, w.chrome.clone(), tab.map(|t| (t.url.clone(), t.title.clone())))
            })
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    let live: Vec<Id> = wins.iter().map(|w| w.0).collect();
    SENT.with(|s| s.borrow_mut().retain(|id, _| live.contains(id)));
    for (id, ready, active, chrome, tab) in wins {
        if !ready {
            SENT.with(|s| s.borrow_mut().remove(&id));
            continue;
        }
        let items: Vec<Value> = recs.iter().map(|r| item_json(r, active)).collect();
        let store = tab.and_then(|(url, title)| {
            let sid = store_id(&url)?;
            let installed = recs.iter().any(|r| r.id == sid);
            Some(json!({ "id": sid, "name": store_title(&title), "installed": installed, "installing": installing.contains(&sid) }))
        });
        let payload = json!({ "type": "extensions", "items": items, "store": store }).to_string();
        let changed = SENT.with(|s| s.borrow().get(&id) != Some(&payload));
        if changed {
            SENT.with(|s| s.borrow_mut().insert(id, payload.clone()));
            chrome.send(&payload);
        }
    }
}

pub fn resend(win: Id) {
    SENT.with(|s| s.borrow_mut().remove(&win));
    push_now();
}

pub fn toast(text: &str) {
    let Some(win) = bridge::focused() else { return };
    if let Some(chrome) = bridge::chrome_of(win) {
        chrome.send(&json!({ "type": "toast", "text": text }).to_string());
    }
}

fn view_rect(view: &NSView, r: [f64; 4]) -> NSRect {
    let h = view.bounds().size.height;
    let y = if view.isFlipped() { r[1] } else { h - r[1] - r[3] };
    NSRect::new(NSPoint::new(r[0], y), NSSize::new(r[2], r[3]))
}

fn anchor() -> Option<(Id, [f64; 4])> {
    let saved = with(|s| s.anchor);
    saved.filter(|(w, _)| bridge::chrome_of(*w).is_some()).or_else(|| bridge::focused().map(|w| (w, [190.0, 46.0, 22.0, 22.0])))
}

pub fn present_popup(action: &WKWebExtensionAction) {
    let Some(popover) = (unsafe { action.popupPopover() }) else { return };
    if let Some(wv) = unsafe { action.popupWebView() } {
        let _: () = unsafe { msg_send![&*wv, setValue: &*objc2_foundation::NSNumber::new_bool(true), forKey: &*ns("drawsBackground")] };
        crate::window::follow_system(&wv);
    }
    let Some((win, r)) = anchor() else { return };
    let Some(chrome) = bridge::chrome_of(win) else { return };
    let view: &NSView = &chrome;
    let rect = view_rect(view, r);
    let edge = if view.isFlipped() { NSRectEdge::MaxY } else { NSRectEdge::MinY };
    popover.showRelativeToRect_ofView_preferredEdge(rect, view, edge);
}

enum M {
    Item { label: String, name: &'static str, arg: Value, image: Option<Retained<NSImage>>, on: bool },
    Header(String),
    Sub(String, Option<Retained<NSImage>>, Vec<M>),
    Native(Retained<NSMenuItem>),
    Sep,
}

fn item(label: impl Into<String>, name: &'static str, arg: Value) -> M {
    M::Item { label: label.into(), name, arg, image: None, on: false }
}

fn build(items: Vec<M>) -> Retained<NSMenu> {
    let mtm = mtm();
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    let target = target();
    for it in items {
        let mi = match it {
            M::Sep => NSMenuItem::separatorItem(mtm),
            M::Header(label) => NSMenuItem::sectionHeaderWithTitle(&ns(&label), mtm),
            M::Native(mi) => mi,
            M::Item { label, name, arg, image, on } => {
                let mi = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &ns(&label), Some(sel!(atlasExtCommand:)), &ns(""))
                };
                let payload = json!({ "name": name, "arg": arg }).to_string();
                unsafe {
                    mi.setTarget(Some(&target));
                    mi.setRepresentedObject(Some(&ns(&payload) as &AnyObject));
                }
                mi.setImage(image.as_deref());
                if on {
                    mi.setState(NSControlStateValueOn);
                }
                mi
            }
            M::Sub(label, image, children) => {
                let mi = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &ns(&label), None, &ns("")) };
                mi.setImage(image.as_deref());
                let sub = build(children);
                sub.setTitle(&ns(&label));
                mi.setSubmenu(Some(&sub));
                mi
            }
        };
        menu.addItem(&mi);
    }
    menu
}

fn menu_icon(id: &str) -> Option<Retained<NSImage>> {
    let img = context(id)
        .and_then(|c| unsafe { c.webExtension().iconForSize(NSSize::new(16.0, 16.0)) })
        .or_else(|| NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns("puzzlepiece.extension"), None))?;
    img.setSize(NSSize::new(16.0, 16.0));
    Some(img)
}

fn manage_items(rec: &Record) -> Vec<M> {
    let id = json!(rec.id);
    let mut out = vec![
        M::Item { label: "Enabled".into(), name: "extToggle", arg: id.clone(), image: None, on: rec.enabled },
        M::Item { label: "Pin to Sidebar".into(), name: "extPin", arg: id.clone(), image: None, on: rec.pinned },
    ];
    if context(&rec.id).is_some_and(|c| unsafe { c.webExtension().hasOptionsPage() }) {
        out.push(item("Options…", "extOptions", id.clone()));
    }
    out.push(M::Sep);
    out.push(item(format!("Remove “{}”…", rec.name), "extRemove", id));
    out
}

fn main_menu(win: Id) -> Vec<M> {
    let recs = records();
    let mut items = Vec::new();
    let active = bridge::active_tab(win);
    let store = active
        .and_then(|t| bridge::mirror(|m| m.tabs.get(&t).map(|i| (i.url.clone(), i.title.clone()))).flatten())
        .and_then(|(url, title)| Some((store_id(&url)?, store_title(&title))))
        .filter(|(sid, _)| !recs.iter().any(|r| &r.id == sid));
    if let Some((sid, name)) = store {
        let label = if name.is_empty() { "Add This Extension to Atlas".to_string() } else { format!("Add “{name}” to Atlas") };
        items.push(item(label, "extInstallStore", json!(sid)));
        items.push(M::Sep);
    }
    let enabled: Vec<&Record> = recs.iter().filter(|r| r.enabled && context(&r.id).is_some()).collect();
    if !enabled.is_empty() {
        items.push(M::Header("Extensions".into()));
        for r in &enabled {
            items.push(M::Item { label: r.name.clone(), name: "extRun", arg: json!(r.id), image: menu_icon(&r.id), on: false });
        }
        items.push(M::Sep);
    }
    if !recs.is_empty() {
        let subs = recs.iter().map(|r| M::Sub(r.name.clone(), menu_icon(&r.id), manage_items(r))).collect();
        items.push(M::Sub("Manage Extensions".into(), None, subs));
    }
    items.push(item("Load Unpacked Extension…", "extLoadUnpacked", Value::Null));
    items.push(item("Get Extensions…", "extGetMore", Value::Null));
    items
}

fn action_menu(win: Id, id: &str) -> Vec<M> {
    let Some(rec) = records().into_iter().find(|r| r.id == id) else { return Vec::new() };
    let mut items = Vec::new();
    if let Some(action) = context(id).and_then(|c| action_for(&c, bridge::active_tab(win))) {
        let native = unsafe { action.menuItems() };
        for mi in native.iter() {
            items.push(M::Native(mi));
        }
        if !items.is_empty() {
            items.push(M::Sep);
        }
    }
    items.push(M::Header(rec.name.clone()));
    items.push(item("Unpin from Sidebar", "extPin", json!(id)));
    if context(id).is_some_and(|c| unsafe { c.webExtension().hasOptionsPage() }) {
        items.push(item("Options…", "extOptions", json!(id)));
    }
    items.push(item("Disable", "extToggle", json!(id)));
    items.push(M::Sep);
    items.push(item(format!("Remove “{}”…", rec.name), "extRemove", json!(id)));
    items
}

pub fn show_menu(app: &App, win: Id, id: Option<&str>, rect: Option<[f64; 4]>) {
    let items = match id {
        Some(id) => action_menu(win, id),
        None => main_menu(win),
    };
    if items.is_empty() {
        return;
    }
    let Some(w) = app.window(win) else { return };
    let menu = build(items);
    let chrome = w.chrome.clone();
    let r = rect.unwrap_or([16.0, 8.0, 28.0, 28.0]);
    let block = RcBlock::new(move |_t: NonNull<NSTimer>| {
        let view: &NSView = &chrome;
        let h = view.bounds().size.height;
        let (x, y) = (r[0], r[1] + r[3] + 4.0);
        let p = if view.isFlipped() { NSPoint::new(x, y) } else { NSPoint::new(x, h - y) };
        menu.popUpMenuPositioningItem_atLocation_inView(None, p, Some(view));
    });
    unsafe {
        let _ = NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.0, false, &block);
    }
}
