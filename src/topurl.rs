use crate::app::{dispatch, Event};
use crate::backdrop::Tone;
use crate::util::ns;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, AllocAnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSColor, NSControl, NSCursor, NSEvent, NSFont, NSFontAttributeName, NSFontWeightMedium, NSFontWeightRegular, NSForegroundColorAttributeName,
    NSButton, NSLineBreakMode, NSResponder, NSTextField, NSView,
};
use objc2_foundation::{NSAttributedString, NSDictionary, NSMutableAttributedString, NSObject, NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;

const INSET: f64 = 10.0;
const HEIGHT: f64 = 18.0;
const BUTTON: f64 = 28.0;
const BUTTONS: [(&str, &str, &str); 4] = [
    ("sidebar.left", "Show Sidebar", "toggleSidebar"),
    ("chevron.left", "Back", "back"),
    ("chevron.right", "Forward", "forward"),
    ("arrow.clockwise", "Reload", "reload"),
];

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasTopBarTarget"]
    pub struct TopBarTarget;

    impl TopBarTarget {
        #[unsafe(method(topAction:))]
        fn top_action(&self, sender: &NSButton) {
            if let Some((_, _, name)) = BUTTONS.get(sender.tag() as usize) {
                dispatch(Event::Command { name: (*name).into(), arg: serde_json::Value::Null });
            }
        }
    }
);

define_class!(
    #[unsafe(super(NSTextField, NSControl, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasTopUrlField"]
    pub struct TopUrlField;

    impl TopUrlField {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            dispatch(Event::Command { name: "openLocation".into(), arg: serde_json::Value::Null });
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn can_move_window(&self) -> bool {
            false
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            self.addCursorRect_cursor(self.bounds(), &NSCursor::pointingHandCursor());
        }
    }
);

#[derive(PartialEq, Default, Clone)]
struct Shown {
    host: String,
    title: String,
    dark: bool,
    strip: Option<(f64, f64, f64, f64)>,
    progress: Option<i64>,
    nav: (bool, bool),
}

pub struct TopUrl {
    target: Retained<TopBarTarget>,
    buttons: Vec<Retained<NSButton>>,
    field: Retained<TopUrlField>,
    bar: Retained<NSView>,
    shown: RefCell<Shown>,
}

fn color(dark: bool, alpha: f64) -> Retained<NSColor> {
    if dark {
        NSColor::colorWithSRGBRed_green_blue_alpha(242.0 / 255.0, 236.0 / 255.0, 250.0 / 255.0, alpha)
    } else {
        NSColor::colorWithSRGBRed_green_blue_alpha(33.0 / 255.0, 17.0 / 255.0, 58.0 / 255.0, alpha)
    }
}

fn piece(text: &str, font: &NSFont, color: &NSColor) -> Retained<NSAttributedString> {
    let keys: [&NSString; 2] = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
    let values: [&AnyObject; 2] = [font.as_ref(), color.as_ref()];
    let attrs = NSDictionary::from_slices(&keys, &values);
    unsafe { NSAttributedString::initWithString_attributes(NSAttributedString::alloc(), &ns(text), Some(&attrs)) }
}

pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

impl TopUrl {
    pub fn new(root: &NSView, above: &NSView, mtm: MainThreadMarker) -> Self {
        let zero = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
        let field: Retained<TopUrlField> = unsafe { msg_send![TopUrlField::alloc(mtm), initWithFrame: zero] };
        field.setBezeled(false);
        field.setDrawsBackground(false);
        field.setEditable(false);
        field.setSelectable(false);
        field.setUsesSingleLineMode(true);
        field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        field.setHidden(true);
        let bar = NSView::initWithFrame(NSView::alloc(mtm), zero);
        bar.setWantsLayer(true);
        bar.setHidden(true);
        root.addSubview_positioned_relativeTo(&field, objc2_app_kit::NSWindowOrderingMode::Above, Some(above));
        root.addSubview_positioned_relativeTo(&bar, objc2_app_kit::NSWindowOrderingMode::Above, Some(above));
        let target: Retained<TopBarTarget> = unsafe { msg_send![TopBarTarget::alloc(mtm), init] };
        let buttons = BUTTONS
            .iter()
            .enumerate()
            .map(|(i, (sym, tip, _))| {
                let image = crate::pdfedit::view::symbol(sym, tip, 14.0);
                let b = unsafe { NSButton::buttonWithImage_target_action(&image, Some(&*target as &AnyObject), Some(sel!(topAction:)), mtm) };
                b.setBordered(false);
                b.setTag(i as isize);
                b.setToolTip(Some(&ns(tip)));
                b.setRefusesFirstResponder(true);
                b.setHidden(true);
                root.addSubview_positioned_relativeTo(&b, objc2_app_kit::NSWindowOrderingMode::Above, Some(above));
                b
            })
            .collect();
        TopUrl { target, buttons, field, bar, shown: RefCell::new(Shown::default()) }
    }

    pub fn update(&self, strip: Option<NSRect>, url: &str, title: &str, progress: Option<f64>, nav: (bool, bool), tone: Tone) {
        let dark = tone == Tone::Dark;
        let host = if url.starts_with("http") { host_of(url) } else { String::new() };
        let title = if url.starts_with("file://") && title.contains('/') { title.rsplit('/').next().unwrap_or(title) } else { title };
        let title = title.trim();
        let title = if title.eq_ignore_ascii_case(&host) { "" } else { title };
        let next = Shown {
            host: host.clone(),
            title: title.to_string(),
            dark,
            strip: strip.map(|r| (r.origin.x, r.origin.y, r.size.width, r.size.height)),
            progress: progress.map(|p| (p * 100.0).round() as i64),
            nav,
        };
        if *self.shown.borrow() == next {
            return;
        }
        let prev = self.shown.replace(next.clone());
        let Some(strip) = strip else {
            self.field.setHidden(true);
            self.bar.setHidden(true);
            for b in &self.buttons {
                b.setHidden(true);
            }
            return;
        };
        let _ = &self.target;
        let tint = color(dark, 0.72);
        for (i, b) in self.buttons.iter().enumerate() {
            let x = strip.origin.x + 4.0 + i as f64 * (BUTTON + 2.0);
            let frame = NSRect::new(NSPoint::new(x, strip.origin.y + ((strip.size.height - BUTTON) / 2.0).round()), NSSize::new(BUTTON, BUTTON));
            if b.frame() != frame {
                b.setFrame(frame);
            }
            b.setContentTintColor(Some(&tint));
            b.setEnabled(match i {
                1 => nav.0,
                2 => nav.1,
                _ => true,
            });
            b.setHidden(false);
        }
        let offset = 4.0 + BUTTONS.len() as f64 * (BUTTON + 2.0) + 4.0 - INSET;
        let strip = NSRect::new(NSPoint::new(strip.origin.x + offset, strip.origin.y), NSSize::new(strip.size.width - offset, strip.size.height));
        if prev.host != next.host || prev.title != next.title || prev.dark != dark || self.field.isHidden() {
            let text = NSMutableAttributedString::new();
            let medium = NSFont::systemFontOfSize_weight(13.0, unsafe { NSFontWeightMedium });
            let regular = NSFont::systemFontOfSize_weight(13.0, unsafe { NSFontWeightRegular });
            if !host.is_empty() {
                text.appendAttributedString(&piece(&host, &medium, &color(dark, 0.92)));
            }
            if !title.is_empty() {
                let lead = if host.is_empty() { String::new() } else { "  /  ".to_string() };
                text.appendAttributedString(&piece(&format!("{lead}{title}"), &regular, &color(dark, 0.5)));
            }
            self.field.setAttributedStringValue(&text);
        }
        let max = (strip.size.width - INSET * 2.0).max(0.0);
        let width = self.field.fittingSize().width.ceil().min(max);
        let y = strip.origin.y + ((strip.size.height - HEIGHT) / 2.0).round();
        let frame = NSRect::new(NSPoint::new(strip.origin.x + INSET, y), NSSize::new(width, HEIGHT));
        if self.field.frame() != frame {
            self.field.setFrame(frame);
            if let Some(w) = self.field.window() {
                w.invalidateCursorRectsForView(&self.field);
            }
        }
        self.field.setHidden(false);
        match progress {
            Some(p) => {
                let full = strip.size.width;
                let bar = NSRect::new(NSPoint::new(strip.origin.x, strip.origin.y + strip.size.height - 2.0), NSSize::new((full * p.clamp(0.08, 1.0)).round(), 2.0));
                if let Some(layer) = self.bar.layer() {
                    let accent = if dark { [183.0, 156.0, 224.0] } else { [110.0, 57.0, 193.0] };
                    let c = NSColor::colorWithSRGBRed_green_blue_alpha(accent[0] / 255.0, accent[1] / 255.0, accent[2] / 255.0, 0.9);
                    layer.setBackgroundColor(Some(&c.CGColor()));
                    layer.setCornerRadius(1.0);
                }
                self.bar.setFrame(bar);
                self.bar.setHidden(false);
            }
            None => self.bar.setHidden(true),
        }
    }
}
