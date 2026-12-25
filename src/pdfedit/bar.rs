use super::view::{self, Swatch, Target};
use super::{Tool, TOOLS};
use crate::app::{dispatch, Event};
use crate::hud::label;
use crate::state::Id;
use crate::util::ns;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSButton, NSColor, NSControl, NSControlTextEditingDelegate, NSEventModifierFlags, NSFocusRingType, NSFont, NSFontWeightRegular, NSTextAlignment,
    NSTextField, NSTextFieldDelegate, NSTextView, NSView,
};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
use std::cell::Cell;

pub const BAR: f64 = 44.0;
pub const ROTATE: isize = 20;
pub const DELETE_PAGE: isize = 21;
pub const THUMBS_TOGGLE: isize = 22;
pub const ZOOM_OUT: isize = 23;
pub const ZOOM_IN: isize = 24;
pub const UNDO: isize = 25;
pub const REDO: isize = 26;
pub const SAVE: isize = 30;
pub const FIND: isize = 32;
pub const LAYOUT: isize = 33;
pub const PRINT: isize = 34;
pub const PREVIEW: isize = 35;
pub const PAGE_JUMP: isize = 36;
pub const FIND_PREV: isize = 37;
pub const FIND_NEXT: isize = 38;
pub const FIND_CLOSE: isize = 39;

pub struct Item {
    pub view: Retained<NSView>,
    width: f64,
    gap: f64,
    priority: u8,
}

pub struct Bar {
    pub view: Retained<NSView>,
    line: Retained<NSView>,
    pub tools: Vec<Retained<NSButton>>,
    pub color: Retained<Swatch>,
    pub size: Retained<Swatch>,
    pub thumbs: Retained<NSButton>,
    pub page: Retained<NSTextField>,
    pub pages: Retained<NSTextField>,
    pub zoom: Retained<NSTextField>,
    pub undo: Retained<NSButton>,
    pub redo: Retained<NSButton>,
    pub find: Retained<NSButton>,
    pub layout: Retained<NSButton>,
    pub save: Retained<NSButton>,
    right: Vec<Item>,
    pub squeezed: Cell<bool>,
}

fn up<T: objc2::Message>(v: &Retained<T>) -> Retained<NSView> {
    unsafe { Retained::cast_unchecked(v.clone()) }
}

pub fn build(tab: Id, target: &Target, panel: &NSColor, web: bool, mtm: MainThreadMarker) -> Bar {
    let view = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(800.0, BAR)));
    view.setWantsLayer(true);
    if let Some(l) = view.layer() {
        l.setBackgroundColor(Some(&panel.CGColor()));
    }
    let line = NSView::initWithFrame(NSView::alloc(mtm), NSRect::ZERO);
    line.setWantsLayer(true);
    if let Some(l) = line.layer() {
        l.setBackgroundColor(Some(&NSColor::separatorColor().CGColor()));
    }
    view.addSubview(&line);
    let tools: Vec<Retained<NSButton>> = TOOLS.iter().map(|(t, sym, tip)| view::icon_button(sym, tip, *t as isize, target, mtm)).collect();
    for b in &tools {
        view.addSubview(b);
    }
    let color = Swatch::new(tab, false, mtm);
    let size = Swatch::new(tab, true, mtm);
    view.addSubview(&color);
    view.addSubview(&size);
    let thumbs = view::icon_button("sidebar.left", "Page thumbnails", THUMBS_TOGGLE, target, mtm);
    view.addSubview(&thumbs);
    let page = NSTextField::new(mtm);
    page.setBezeled(false);
    page.setBordered(false);
    page.setDrawsBackground(false);
    page.setFocusRingType(NSFocusRingType::None);
    page.setAlignment(NSTextAlignment::Center);
    page.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(12.0, unsafe { NSFontWeightRegular })));
    page.setToolTip(Some(&ns("Go to page")));
    page.setWantsLayer(true);
    if let Some(l) = page.layer() {
        l.setCornerRadius(5.0);
        l.setBackgroundColor(Some(&NSColor::colorWithWhite_alpha(0.0, 0.05).CGColor()));
    }
    unsafe {
        page.setTarget(Some(target as &AnyObject));
        page.setAction(Some(sel!(pdfAction:)));
    }
    page.setTag(PAGE_JUMP);
    view.addSubview(&page);
    let pages = label("/ 1", 12.0, false, mtm);
    pages.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(12.0, unsafe { NSFontWeightRegular })));
    pages.setTextColor(Some(&NSColor::secondaryLabelColor()));
    view.addSubview(&pages);
    let zoom = label("100%", 11.5, false, mtm);
    zoom.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(11.5, unsafe { NSFontWeightRegular })));
    zoom.setTextColor(Some(&NSColor::secondaryLabelColor()));
    zoom.setAlignment(NSTextAlignment::Center);
    let undo = view::icon_button("arrow.uturn.backward", "Undo ⌘Z", UNDO, target, mtm);
    let redo = view::icon_button("arrow.uturn.forward", "Redo ⇧⌘Z", REDO, target, mtm);
    let find = view::icon_button("magnifyingglass", "Find ⌘F", FIND, target, mtm);
    let layout = view::icon_button("book", "Two pages", LAYOUT, target, mtm);
    let save = view::text_button(if web { "Download" } else { "Save" }, SAVE, true, target, mtm);
    save.setToolTip(Some(&ns(if web { "Save a copy to Downloads ⌘S" } else { "Save ⌘S" })));
    let item = |v: Retained<NSView>, width: f64, gap: f64, priority: u8| Item { view: v, width, gap, priority };
    let right = vec![
        item(up(&find), 28.0, 0.0, 0),
        item(up(&layout), 28.0, 14.0, 2),
        item(up(&view::icon_button("minus.magnifyingglass", "Zoom out ⌘-", ZOOM_OUT, target, mtm)), 28.0, 14.0, 1),
        item(up(&zoom), 46.0, 2.0, 1),
        item(up(&view::icon_button("plus.magnifyingglass", "Zoom in ⌘+", ZOOM_IN, target, mtm)), 28.0, 2.0, 1),
        item(up(&view::icon_button("rotate.right", "Rotate page", ROTATE, target, mtm)), 28.0, 14.0, 3),
        item(up(&view::icon_button("trash", "Delete page", DELETE_PAGE, target, mtm)), 28.0, 2.0, 3),
        item(up(&undo), 28.0, 14.0, 0),
        item(up(&redo), 28.0, 2.0, 0),
        item(up(&view::icon_button("printer", "Print ⌘P", PRINT, target, mtm)), 28.0, 14.0, 2),
        item(up(&view::icon_button("arrow.up.forward.app", "Open in Preview", PREVIEW, target, mtm)), 28.0, 2.0, 3),
        item(up(&save), if web { 82.0 } else { 58.0 }, 14.0, u8::MAX),
    ];
    for i in &right {
        view.addSubview(&i.view);
    }
    Bar { view, line, tools, color, size, thumbs, page, pages, zoom, undo, redo, find, layout, save, right, squeezed: Cell::new(false) }
}

fn well(dark: bool) -> Retained<NSColor> {
    NSColor::colorWithWhite_alpha(if dark { 1.0 } else { 0.0 }, if dark { 0.07 } else { 0.05 })
}

pub fn paint(bar: &Bar, find: &FindBar, panel: &NSColor, dark: bool) {
    if let Some(l) = bar.view.layer() {
        l.setBackgroundColor(Some(&panel.CGColor()));
    }
    if let Some(l) = bar.page.layer() {
        l.setBackgroundColor(Some(&well(dark).CGColor()));
    }
    if let Some(l) = find.view.layer() {
        let tint = if dark { NSColor::whiteColor() } else { NSColor::blackColor() };
        l.setBackgroundColor(Some(&panel.blendedColorWithFraction_ofColor(0.03, &tint).unwrap_or_else(|| objc2::Message::retain(panel)).CGColor()));
        l.setBorderColor(Some(&NSColor::colorWithWhite_alpha(if dark { 1.0 } else { 0.0 }, 0.14).CGColor()));
    }
    if let Some(l) = bar.line.layer() {
        l.setBackgroundColor(Some(&NSColor::colorWithWhite_alpha(if dark { 1.0 } else { 0.0 }, 0.1).CGColor()));
    }
    bar.color.setNeedsDisplay(true);
    bar.size.setNeedsDisplay(true);
}

pub fn place(bar: &Bar, w: f64) {
    let y = (BAR - 28.0) / 2.0;
    bar.view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, BAR)));
    bar.line.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, 1.0)));
    bar.thumbs.setFrame(NSRect::new(NSPoint::new(10.0, y), NSSize::new(28.0, 28.0)));
    let tools_w = bar.tools.len() as f64 * 30.0 + 10.0 + 48.0 + 60.0;
    let mut hidden = [false; 16];
    let total = |hidden: &[bool]| bar.right.iter().enumerate().filter(|(i, _)| !hidden[*i]).map(|(_, it)| it.width + it.gap).sum::<f64>();
    let fits = |left_end: f64, hidden: &[bool]| total(hidden) <= w - left_end - tools_w - 30.0;
    let mut left_end = 140.0;
    for level in [3u8, 2, 1, 0] {
        if fits(left_end, &hidden) {
            break;
        }
        if level == 0 {
            left_end = 46.0;
            if fits(left_end, &hidden) {
                break;
            }
        }
        for (i, it) in bar.right.iter().enumerate() {
            if it.priority == level {
                hidden[i] = true;
            }
        }
    }
    let paged = left_end > 46.0;
    bar.page.setHidden(!paged);
    bar.pages.setHidden(!paged);
    let fh = bar.page.fittingSize().height.ceil();
    bar.page.setFrame(NSRect::new(NSPoint::new(46.0, ((BAR - fh) / 2.0).floor() - 1.0), NSSize::new(38.0, fh + 2.0)));
    let ph = bar.pages.fittingSize().height.ceil();
    bar.pages.setFrame(NSRect::new(NSPoint::new(88.0, ((BAR - ph) / 2.0).floor()), NSSize::new(56.0, ph)));
    let mut x = w - 10.0;
    for (i, it) in bar.right.iter().enumerate().rev() {
        it.view.setHidden(hidden[i]);
        if hidden[i] {
            continue;
        }
        x -= it.width;
        let label = it.width == 46.0;
        it.view.setFrame(NSRect::new(NSPoint::new(x, if label { y + 6.0 } else { y }), NSSize::new(it.width, if label { 16.0 } else { 28.0 })));
        x -= it.gap;
    }
    let mut cx = ((w - tools_w) / 2.0).max(left_end);
    if cx + tools_w > x - 8.0 {
        cx = (x - 8.0 - tools_w).max(left_end);
    }
    let room = ((x - 8.0 - cx + 2.0) / 30.0).floor().max(0.0) as usize;
    for (i, b) in bar.tools.iter().enumerate() {
        b.setHidden(i >= room);
        b.setFrame(NSRect::new(NSPoint::new(cx + i as f64 * 30.0, y), NSSize::new(28.0, 28.0)));
    }
    let squeezed = cx + tools_w > x - 8.0;
    if squeezed {
        bar.color.setHidden(true);
        bar.size.setHidden(true);
    }
    bar.squeezed.set(squeezed);
    let sx = cx + bar.tools.len() as f64 * 30.0 + 10.0;
    bar.color.setFrame(NSRect::new(NSPoint::new(sx, y), NSSize::new(44.0, 28.0)));
    bar.size.setFrame(NSRect::new(NSPoint::new(sx + 48.0, y), NSSize::new(60.0, 28.0)));
}

pub fn set_on(b: &NSButton, on: bool) {
    let tint = view::accent_alpha(0.16).CGColor();
    if let Some(l) = b.layer() {
        l.setBackgroundColor(if on { Some(&tint) } else { None });
    }
    b.setContentTintColor(Some(&*if on { view::accent() } else { NSColor::secondaryLabelColor() }));
}

pub fn set_primary(b: &NSButton, title: &str, primary: bool) {
    if let Some(l) = b.layer() {
        let bg = if primary { view::accent() } else { well(view::app_dark()) };
        l.setBackgroundColor(Some(&bg.CGColor()));
    }
    let fg = match (primary, view::app_dark()) {
        (true, true) => NSColor::colorWithSRGBRed_green_blue_alpha(0.106, 0.086, 0.149, 1.0),
        (true, false) => NSColor::whiteColor(),
        _ => NSColor::labelColor(),
    };
    view::set_title_color(b, title, &fg);
}

pub fn tool_shows_colors(tool: Tool) -> bool {
    tool != Tool::Select
}

pub struct FindIvars {
    tab: Cell<Id>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasPdfFindDelegate"]
    #[ivars = FindIvars]
    pub struct FindDelegate;

    unsafe impl NSObjectProtocol for FindDelegate {}

    unsafe impl NSControlTextEditingDelegate for FindDelegate {
        #[unsafe(method(controlTextDidChange:))]
        fn changed(&self, n: &NSNotification) {
            let Some(obj) = n.object() else { return };
            let Some(field) = obj.downcast_ref::<NSTextField>() else { return };
            let q = field.stringValue().to_string();
            let tab = self.ivars().tab.get();
            dispatch(Event::Async(Box::new(move |_app| crate::pdfedit::find_query(tab, &q))));
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn command(&self, _c: &NSControl, _tv: &NSTextView, sel: Sel) -> bool {
            let tab = self.ivars().tab.get();
            let shift = NSApplication::sharedApplication(self.mtm()).currentEvent().is_some_and(|e| e.modifierFlags().contains(NSEventModifierFlags::Shift));
            let tag = if sel == sel!(insertNewline:) {
                Some(if shift { FIND_PREV } else { FIND_NEXT })
            } else if sel == sel!(cancelOperation:) {
                Some(FIND_CLOSE)
            } else {
                None
            };
            if let Some(tag) = tag {
                dispatch(Event::Async(Box::new(move |app| crate::pdfedit::action(app, tab, tag))));
            }
            tag.is_some()
        }
    }

    unsafe impl NSTextFieldDelegate for FindDelegate {}
);

pub struct FindBar {
    pub view: Retained<NSView>,
    pub field: Retained<NSTextField>,
    pub count: Retained<NSTextField>,
    _delegate: Retained<FindDelegate>,
}

pub fn build_find(tab: Id, target: &Target, panel: &NSColor, mtm: MainThreadMarker) -> FindBar {
    let (w, h) = (330.0, 36.0);
    let view = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h)));
    view.setWantsLayer(true);
    if let Some(l) = view.layer() {
        l.setBackgroundColor(Some(&panel.blendedColorWithFraction_ofColor(0.03, &NSColor::blackColor()).unwrap_or_else(|| objc2::Message::retain(panel)).CGColor()));
        l.setCornerRadius(10.0);
        l.setBorderWidth(1.0);
        l.setBorderColor(Some(&NSColor::colorWithWhite_alpha(0.0, 0.14).CGColor()));
        l.setMasksToBounds(false);
        l.setShadowOpacity(0.16);
        l.setShadowRadius(8.0);
        l.setShadowOffset(NSSize::new(0.0, -2.0));
    }
    let delegate: Retained<FindDelegate> = unsafe { msg_send![super(FindDelegate::alloc(mtm).set_ivars(FindIvars { tab: Cell::new(tab) })), init] };
    let field = NSTextField::new(mtm);
    field.setBezeled(false);
    field.setBordered(false);
    field.setDrawsBackground(false);
    field.setFocusRingType(NSFocusRingType::None);
    field.setFont(Some(&NSFont::systemFontOfSize(13.0)));
    field.setPlaceholderString(Some(&ns("Find in PDF")));
    field.setUsesSingleLineMode(true);
    unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
    let fh = field.fittingSize().height.ceil().max(17.0);
    field.setFrame(NSRect::new(NSPoint::new(12.0, ((h - fh) / 2.0).floor()), NSSize::new(170.0, fh)));
    view.addSubview(&field);
    let count = label("", 11.5, false, mtm);
    count.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(11.5, unsafe { NSFontWeightRegular })));
    count.setTextColor(Some(&NSColor::tertiaryLabelColor()));
    count.setAlignment(NSTextAlignment::Right);
    let ch = count.fittingSize().height.ceil().max(14.0);
    count.setFrame(NSRect::new(NSPoint::new(184.0, ((h - ch) / 2.0).floor()), NSSize::new(62.0, ch)));
    view.addSubview(&count);
    for (i, (sym, tip, tag)) in [("chevron.up", "Previous match ⇧↩", FIND_PREV), ("chevron.down", "Next match ↩", FIND_NEXT), ("xmark", "Close", FIND_CLOSE)].into_iter().enumerate() {
        let b = view::icon_button(sym, tip, tag, target, mtm);
        b.setFrame(NSRect::new(NSPoint::new(250.0 + i as f64 * 26.0, (h - 24.0) / 2.0), NSSize::new(24.0, 24.0)));
        view.addSubview(&b);
    }
    view.setHidden(true);
    FindBar { view, field, count, _delegate: delegate }
}
