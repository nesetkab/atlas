use crate::app::App;
use crate::state::Id;
use crate::util::ns;
use crate::window::BrowserWindow;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{define_class, msg_send, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSBezierPath, NSColor,
    NSFont, NSFontWeightMedium, NSFontWeightRegular, NSLineBreakMode, NSTextField, NSView, NSWindowOrderingMode, NSWorkspace,
};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize};
use objc2_quartz_core::CAMediaTimingFunction;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ptr::NonNull;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Bubble,
    Toast,
    Panel,
}

pub struct HudIvars {
    style: Cell<Style>,
}

define_class!(
    #[unsafe(super(NSView, objc2_app_kit::NSResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasHudView"]
    #[ivars = HudIvars]
    pub struct HudView;

    impl HudView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> *mut NSView {
            if self.ivars().style.get() == Style::Panel {
                unsafe { msg_send![super(self), hitTest: point] }
            } else {
                std::ptr::null_mut()
            }
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let dark = is_dark(self);
            let style = self.ivars().style.get();
            let b = self.bounds();
            let inset = NSRect::new(NSPoint::new(0.5, 0.5), NSSize::new(b.size.width - 1.0, b.size.height - 1.0));
            let radius = match style {
                Style::Bubble => 6.0,
                Style::Toast => inset.size.height / 2.0,
                Style::Panel => 10.0,
            };
            let (fill, stroke) = match (style, dark) {
                (Style::Toast, false) => (rgb(0.13, 0.067, 0.227, 0.96), NSColor::colorWithWhite_alpha(0.0, 0.0)),
                (Style::Toast, true) => (rgb(0.23, 0.24, 0.27, 0.97), NSColor::colorWithWhite_alpha(1.0, 0.1)),
                (_, false) => (NSColor::colorWithWhite_alpha(1.0, 1.0), NSColor::colorWithWhite_alpha(0.0, 0.13)),
                (_, true) => (rgb(0.165, 0.17, 0.185, 1.0), NSColor::colorWithWhite_alpha(1.0, 0.12)),
            };
            let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(inset, radius, radius);
            fill.setFill();
            path.fill();
            stroke.setStroke();
            path.setLineWidth(1.0);
            path.stroke();
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn appearance_changed(&self) {
            self.setNeedsDisplay(true);
            let _: () = unsafe { msg_send![super(self), viewDidChangeEffectiveAppearance] };
        }
    }
);

fn rgb(r: f64, g: f64, b: f64, a: f64) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a)
}

pub fn is_dark(view: &NSView) -> bool {
    let names = NSArray::from_slice(&[unsafe { NSAppearanceNameAqua }, unsafe { NSAppearanceNameDarkAqua }]);
    view.effectiveAppearance()
        .bestMatchFromAppearancesWithNames(&names)
        .is_some_and(|n| n.to_string() == unsafe { NSAppearanceNameDarkAqua }.to_string())
}

impl HudView {
    pub fn new(style: Style, mtm: MainThreadMarker) -> Retained<Self> {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(10.0, 10.0));
        let view: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(HudIvars { style: Cell::new(style) })), initWithFrame: frame] };
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            let (opacity, radius, y) = match style {
                Style::Bubble => (0.08, 3.0, 1.0),
                Style::Toast => (0.22, 12.0, 4.0),
                Style::Panel => (0.14, 10.0, 3.0),
            };
            layer.setShadowOpacity(opacity);
            layer.setShadowRadius(radius);
            layer.setShadowOffset(objc2_foundation::NSSize::new(0.0, -y));
        }
        view
    }
}

pub fn label(text: &str, size: f64, medium: bool, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let l = NSTextField::labelWithString(&ns(text), mtm);
    let weight = unsafe { if medium { NSFontWeightMedium } else { NSFontWeightRegular } };
    l.setFont(Some(&NSFont::systemFontOfSize_weight(size, weight)));
    l.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
    l.setUsesSingleLineMode(true);
    l.setMaximumNumberOfLines(1);
    l
}

pub fn raise(w: &BrowserWindow, view: &NSView) {
    let root: &NSView = &w.root;
    if w.overlay {
        root.addSubview_positioned_relativeTo(view, NSWindowOrderingMode::Below, Some(&w.chrome));
        return;
    }
    let subs = root.subviews();
    let pos = subs.iter().position(|s| std::ptr::eq(&*s, view));
    let covered = match pos {
        Some(i) => subs.iter().skip(i + 1).any(|s| !s.isKindOfClass(HudView::class())),
        None => true,
    };
    if covered {
        root.addSubview_positioned_relativeTo(view, NSWindowOrderingMode::Above, None);
    }
}

pub const SNAP: f64 = 0.08;
pub const FAST: f64 = 0.12;
pub const BASE: f64 = 0.18;

pub fn reduce_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

pub fn animate(duration: f64, changes: impl Fn()) {
    let block = RcBlock::new(|ctx: NonNull<NSAnimationContext>| {
        let ctx = unsafe { ctx.as_ref() };
        ctx.setDuration(duration);
        ctx.setTimingFunction(Some(&CAMediaTimingFunction::functionWithControlPoints(0.2, 0.8, 0.2, 1.0)));
        changes();
    });
    NSAnimationContext::runAnimationGroup(&block);
}

pub fn rise(view: &NSView, dy: f64, duration: f64) {
    let to = view.frame().origin;
    view.setAlphaValue(0.0);
    if !reduce_motion() {
        view.setFrameOrigin(NSPoint::new(to.x, to.y + dy));
    }
    animate(duration, || {
        view.animator().setAlphaValue(1.0);
        view.animator().setFrameOrigin(to);
    });
}

pub fn fade(view: &NSView, to: f64, duration: f64) {
    animate(duration, || view.animator().setAlphaValue(to));
}

struct Hud {
    bubble: Retained<HudView>,
    bubble_label: Retained<NSTextField>,
    toast: Retained<HudView>,
    toast_label: Retained<NSTextField>,
    toast_gen: u64,
    hover_gen: u64,
}

thread_local! {
    static HUDS: RefCell<HashMap<Id, Hud>> = RefCell::new(HashMap::new());
}

fn with_hud<R>(app: &App, win: Id, f: impl FnOnce(&BrowserWindow, &mut Hud) -> R) -> Option<R> {
    let w = app.window(win)?;
    HUDS.with(|h| {
        let mut map = h.borrow_mut();
        map.retain(|id, _| app.window(*id).is_some());
        let hud = map.entry(win).or_insert_with(|| create(app.mtm));
        Some(f(w, hud))
    })
}

fn create(mtm: MainThreadMarker) -> Hud {
    let bubble = HudView::new(Style::Bubble, mtm);
    let bubble_label = label("", 11.5, false, mtm);
    bubble_label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    bubble.addSubview(&bubble_label);
    bubble.setAlphaValue(0.0);
    bubble.setHidden(true);
    let toast = HudView::new(Style::Toast, mtm);
    let toast_label = label("", 12.5, true, mtm);
    toast_label.setTextColor(Some(&NSColor::whiteColor()));
    toast.addSubview(&toast_label);
    toast.setAlphaValue(0.0);
    toast.setHidden(true);
    Hud { bubble, bubble_label, toast, toast_label, toast_gen: 0, hover_gen: 0 }
}

fn text_width(l: &NSTextField) -> f64 {
    l.sizeThatFits(NSSize::new(10000.0, 100.0)).width.ceil()
}

pub fn hover(app: &App, tab: Id, url: &str) {
    let (sw, right) = (app.session.settings.sidebar_width, app.session.settings.sidebar_right);
    let wins: Vec<(Id, Option<NSRect>)> = app
        .windows
        .iter()
        .map(|w| (w.id, w.tab_frames(sw, right).into_iter().find(|(t, _)| *t == tab && w.peek.is_none()).map(|(_, f)| f)))
        .collect();
    for (win, frame) in wins {
        with_hud(app, win, |w, hud| match frame {
            Some(frame) if !url.is_empty() => show_bubble(w, hud, frame, url),
            _ => hide_bubble(win, hud),
        });
    }
}

fn display_url(url: &str) -> String {
    let s = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    let s = s.strip_prefix("www.").unwrap_or(s);
    s.strip_suffix('/').unwrap_or(s).to_string()
}

fn show_bubble(w: &BrowserWindow, hud: &mut Hud, frame: NSRect, url: &str) {
    hud.hover_gen += 1;
    hud.bubble_label.setStringValue(&ns(&display_url(url)));
    let pad = 8.0;
    let h = 22.0;
    let max = (frame.size.width * 0.6).clamp(160.0, 720.0);
    let tw = text_width(&hud.bubble_label).min(max - pad * 2.0);
    let lh = hud.bubble_label.sizeThatFits(NSSize::new(tw, 100.0)).height;
    hud.bubble_label.setFrame(NSRect::new(NSPoint::new(pad, ((h - lh) / 2.0).floor()), NSSize::new(tw, lh)));
    hud.bubble.setFrame(NSRect::new(
        NSPoint::new(frame.origin.x + 6.0, frame.origin.y + frame.size.height - h - 6.0),
        NSSize::new(tw + pad * 2.0, h),
    ));
    raise(w, &hud.bubble);
    if hud.bubble.isHidden() {
        hud.bubble.setHidden(false);
    }
    hud.bubble.setNeedsDisplay(true);
    fade(&hud.bubble, 1.0, SNAP);
}

fn hide_bubble(win: Id, hud: &mut Hud) {
    if hud.bubble.isHidden() {
        return;
    }
    hud.hover_gen += 1;
    let generation = hud.hover_gen;
    after(0.12, move || {
        HUDS.with(|h| {
            if let Some(hud) = h.borrow().get(&win).filter(|hud| hud.hover_gen == generation) {
                fade(&hud.bubble, 0.0, FAST);
            }
        })
    });
}

pub fn hide_hover(app: &App, win: Id) {
    with_hud(app, win, |_, hud| {
        hud.hover_gen += 1;
        hud.bubble.setAlphaValue(0.0);
    });
}

pub fn toast(app: &App, win: Id, text: &str) {
    toast_for(app, win, text, 1.9);
}

pub fn toast_for(app: &App, win: Id, text: &str, seconds: f64) {
    let (sw, right) = (app.session.settings.sidebar_width, app.session.settings.sidebar_right);
    with_hud(app, win, |w, hud| {
        let rect = w.content_rect(sw, right);
        hud.toast_gen += 1;
        let generation = hud.toast_gen;
        hud.toast_label.setStringValue(&ns(text));
        let (pad, h) = (14.0, 32.0);
        let tw = text_width(&hud.toast_label).min(rect.size.width - 80.0);
        let lh = hud.toast_label.sizeThatFits(NSSize::new(tw, 100.0)).height;
        hud.toast_label.setFrame(NSRect::new(NSPoint::new(pad, ((h - lh) / 2.0).floor()), NSSize::new(tw, lh)));
        hud.toast.setFrame(NSRect::new(
            NSPoint::new(rect.origin.x + rect.size.width - tw - pad * 2.0 - 14.0, rect.origin.y + rect.size.height - h - 14.0),
            NSSize::new(tw + pad * 2.0, h),
        ));
        raise(w, &hud.toast);
        hud.toast.setHidden(false);
        hud.toast.setNeedsDisplay(true);
        if hud.toast.alphaValue() < 0.05 {
            rise(&hud.toast, 8.0, BASE);
        } else {
            fade(&hud.toast, 1.0, FAST);
        }
        after(seconds, move || {
            HUDS.with(|h| {
                if let Some(hud) = h.borrow().get(&win).filter(|hud| hud.toast_gen == generation) {
                    fade(&hud.toast, 0.0, BASE);
                }
            })
        });
    });
}

pub fn after(seconds: f64, f: impl FnOnce() + 'static) {
    let cell = Cell::new(Some(f));
    let block = RcBlock::new(move |_t: NonNull<objc2_foundation::NSTimer>| {
        if let Some(f) = cell.take() {
            f();
        }
    });
    unsafe { objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(seconds, false, &block) };
}
