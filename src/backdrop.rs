use crate::state::Theme;
use crate::util::ns;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AllocAnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace, NSEvent, NSImage, NSView};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColor, CGPath};
use objc2_foundation::{NSArray, NSNumber, NSObject, NSRect, NSSize};
use objc2_quartz_core::{CABasicAnimation, CAGradientLayer, CALayer, CAMediaTiming, CAMediaTimingFunction, CATransaction};
use serde_json::Value;
use std::cell::RefCell;

const ANGLE: f64 = 160.0;
const NOISE: usize = 180;

type Rgb = [f64; 3];

define_class!(
    #[unsafe(super(NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasBackdropView"]
    pub struct BackdropView;

    impl BackdropView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn can_move_window(&self) -> bool {
            false
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let Some(window) = self.window() else { return };
            if event.clickCount() == 2 {
                window.performZoom(None);
            } else {
                window.performWindowDragWithEvent(event);
            }
        }
    }
);

#[derive(Clone, PartialEq)]
struct Gradient {
    colors: Vec<Rgb>,
    locations: Vec<f64>,
}

#[derive(Clone, PartialEq)]
pub struct Card {
    pub rect: NSRect,
    pub active: bool,
}

pub struct Backdrop {
    pub view: Retained<BackdropView>,
    a: Retained<CAGradientLayer>,
    b: Retained<CAGradientLayer>,
    noise: Retained<CALayer>,
    cards: RefCell<Vec<(Retained<CALayer>, Retained<CALayer>)>>,
    shown: RefCell<Vec<Card>>,
    current: RefCell<Option<Gradient>>,
    dark: RefCell<bool>,
    accent: RefCell<Rgb>,
    flat: bool,
}

fn hex(s: &str) -> Rgb {
    let h = s.trim_start_matches('#');
    let h: String = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_string() };
    let n = u32::from_str_radix(&h, 16).unwrap_or(0x888888);
    [((n >> 16) & 255) as f64, ((n >> 8) & 255) as f64, (n & 255) as f64]
}

fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn linear(v: f64) -> f64 {
    let v = v / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn luminance(c: Rgb) -> f64 {
    let f = |v: f64| {
        let v = v / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
}

fn oklab(c: Rgb) -> Rgb {
    let (r, g, b) = (linear(c[0]), linear(c[1]), linear(c[2]));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

fn from_oklab(c: Rgb) -> Rgb {
    let l = (c[0] + 0.3963377774 * c[1] + 0.2158037573 * c[2]).powi(3);
    let m = (c[0] - 0.1055613458 * c[1] - 0.0638541728 * c[2]).powi(3);
    let s = (c[0] - 0.0894841775 * c[1] - 1.2914855480 * c[2]).powi(3);
    let lin = [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ];
    lin.map(|v| {
        let v = v.clamp(0.0, 1.0);
        255.0 * if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
    })
}

fn theme_gradient(theme: &Theme, dark: bool) -> Gradient {
    let i = (theme.intensity as f64).clamp(0.0, 1.0);
    let base = hex(if dark { "#1c1d20" } else { "#f3f3f4" });
    let amt = if dark { 0.1 + i * 0.46 } else { 0.2 + i * 0.72 };
    let target = if dark { [0.0; 3] } else { [255.0; 3] };
    let tone = |h: &str| {
        let mut c = mix(base, hex(h), amt);
        for _ in 0..12 {
            if (dark && luminance(c) <= 0.055) || (!dark && luminance(c) >= 0.42) {
                break;
            }
            c = mix(c, target, 0.14);
        }
        c.map(f64::round)
    };
    let color = if theme.color.is_empty() { "#8fa4c4" } else { &theme.color };
    let a = tone(color);
    match theme.secondary.as_deref().filter(|s| !s.is_empty()) {
        Some(s) => Gradient { colors: vec![a, tone(s)], locations: vec![0.0, 1.0] },
        None => {
            let b = mix(a, target, if dark { 0.22 } else { 0.3 }).map(f64::round);
            Gradient { colors: vec![b, a, a], locations: vec![0.0, 0.55, 1.0] }
        }
    }
}

pub fn theme_dark(theme: &Theme, incognito: bool, system_dark: bool) -> bool {
    theme.mode == "dark" || (theme.mode != "light" && (incognito || system_dark))
}

fn cg(c: Rgb, alpha: f64) -> Retained<CGColor> {
    CGColor::new_srgb(c[0] / 255.0, c[1] / 255.0, c[2] / 255.0, alpha).into()
}

fn color_array(colors: &[Rgb]) -> Retained<NSArray> {
    let list: Vec<Retained<CGColor>> = colors.iter().map(|c| cg(*c, 1.0)).collect();
    let objs: Vec<&AnyObject> = list.iter().map(|c| unsafe { &*(Retained::as_ptr(c) as *const AnyObject) }).collect();
    let array: Retained<NSArray<AnyObject>> = NSArray::from_slice(&objs);
    unsafe { Retained::cast_unchecked(array) }
}

fn set_gradient(layer: &CAGradientLayer, g: &Gradient) {
    let locations: Vec<Retained<NSNumber>> = g.locations.iter().map(|l| NSNumber::new_f64(*l)).collect();
    unsafe { layer.setColors(Some(&color_array(&g.colors))) };
    layer.setLocations(Some(&NSArray::from_retained_slice(&locations)));
}

fn quiet(f: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    f();
    CATransaction::commit();
}

fn noise_color() -> Option<Retained<CGColor>> {
    let px = NOISE * 2;
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            px as isize,
            px as isize,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            (px * 4) as isize,
            32,
        )?
    };
    let data = rep.bitmapData();
    if data.is_null() {
        return None;
    }
    let mut seed: u32 = 0x9e3779b9;
    let mut rand = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f64 / u32::MAX as f64
    };
    let lattice: Vec<f64> = (0..NOISE * NOISE).map(|_| (rand() + rand() + rand()) / 3.0).collect();
    let at = |x: usize, y: usize| lattice[(y % NOISE) * NOISE + (x % NOISE)];
    let pixels = unsafe { std::slice::from_raw_parts_mut(data, px * px * 4) };
    for y in 0..px {
        for x in 0..px {
            let (fx, fy) = ((x as f64 - 0.5) / 2.0, (y as f64 - 0.5) / 2.0);
            let (x0, y0) = (fx.floor().rem_euclid(NOISE as f64) as usize, fy.floor().rem_euclid(NOISE as f64) as usize);
            let (tx, ty) = (fx - fx.floor(), fy - fy.floor());
            let top = at(x0, y0) + (at(x0 + 1, y0) - at(x0, y0)) * tx;
            let bottom = at(x0, y0 + 1) + (at(x0 + 1, y0 + 1) - at(x0, y0 + 1)) * tx;
            let v = top + (bottom - top) * ty;
            let i = (y * px + x) * 4;
            pixels[i..i + 3].fill(0);
            pixels[i + 3] = (v * 255.0).round() as u8;
        }
    }
    rep.setSize(NSSize::new(NOISE as f64, NOISE as f64));
    let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(NOISE as f64, NOISE as f64));
    image.addRepresentation(&rep);
    Some(NSColor::colorWithPatternImage(&image).CGColor())
}

thread_local! {
    static NOISE_COLOR: RefCell<Option<Option<Retained<CGColor>>>> = const { RefCell::new(None) };
}

fn shared_noise() -> Option<Retained<CGColor>> {
    NOISE_COLOR.with(|n| n.borrow_mut().get_or_insert_with(noise_color).clone())
}

impl Backdrop {
    pub fn new(frame: NSRect, flat: bool, mtm: MainThreadMarker) -> Self {
        let view: Retained<BackdropView> = unsafe { msg_send![BackdropView::alloc(mtm), initWithFrame: frame] };
        let host = CALayer::new();
        host.setGeometryFlipped(true);
        let a = CAGradientLayer::new();
        let b = CAGradientLayer::new();
        b.setOpacity(0.0);
        let noise = CALayer::new();
        noise.setBackgroundColor(shared_noise().as_deref());
        host.addSublayer(&a);
        host.addSublayer(&b);
        host.addSublayer(&noise);
        view.setLayer(Some(&host));
        view.setWantsLayer(true);
        view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        Backdrop {
            view,
            a,
            b,
            noise,
            cards: RefCell::new(Vec::new()),
            shown: RefCell::new(Vec::new()),
            current: RefCell::new(None),
            dark: RefCell::new(false),
            accent: RefCell::new(hex("#8fa4c4")),
            flat,
        }
    }

    pub fn apply_theme(&self, theme: &Theme, dark: bool, from: f64) {
        let g = theme_gradient(theme, dark);
        let changed = *self.dark.borrow() != dark || *self.accent.borrow() != hex(&theme.color);
        *self.dark.borrow_mut() = dark;
        *self.accent.borrow_mut() = if theme.color.is_empty() { hex("#8fa4c4") } else { hex(&theme.color) };
        if changed {
            self.restyle();
        }
        if self.current.borrow().as_ref() == Some(&g) {
            return;
        }
        let old = self.current.replace(Some(g.clone()));
        quiet(|| {
            self.noise.setOpacity(if dark { 0.09 } else { 0.05 });
            set_gradient(&self.a, &g);
            self.b.removeAllAnimations();
            match old.filter(|_| from > 0.0) {
                Some(old) => {
                    set_gradient(&self.b, &old);
                    self.b.setOpacity(0.0);
                    let anim = CABasicAnimation::animationWithKeyPath(Some(&ns("opacity")));
                    unsafe {
                        anim.setFromValue(Some(&NSNumber::new_f64(from.min(1.0))));
                        anim.setToValue(Some(&NSNumber::new_f64(0.0)));
                    }
                    anim.setDuration(0.42);
                    anim.setTimingFunction(Some(&CAMediaTimingFunction::functionWithControlPoints(0.2, 0.8, 0.2, 1.0)));
                    self.b.addAnimation_forKey(&anim, Some(&ns("fade")));
                }
                None => self.b.setOpacity(0.0),
            }
        });
    }

    pub fn preview(&self, theme: &Theme, dark: bool, p: f64) {
        let g = theme_gradient(theme, dark);
        quiet(|| {
            self.b.removeAllAnimations();
            set_gradient(&self.b, &g);
            self.b.setOpacity(p.clamp(0.0, 1.0) as f32);
        });
    }

    pub fn cancel_preview(&self) {
        let p = unsafe { self.b.presentationLayer() }.map(|l| l.opacity()).unwrap_or(0.0);
        if p <= 0.0 {
            return;
        }
        quiet(|| {
            self.b.removeAllAnimations();
            self.b.setOpacity(0.0);
            let anim = CABasicAnimation::animationWithKeyPath(Some(&ns("opacity")));
            unsafe {
                anim.setFromValue(Some(&NSNumber::new_f32(p)));
                anim.setToValue(Some(&NSNumber::new_f64(0.0)));
            }
            anim.setDuration(0.42);
            anim.setTimingFunction(Some(&CAMediaTimingFunction::functionWithControlPoints(0.2, 0.8, 0.2, 1.0)));
            self.b.addAnimation_forKey(&anim, Some(&ns("fade")));
        });
    }

    pub fn layout(&self, cards: Vec<Card>) {
        let bounds = self.view.bounds();
        let (w, h) = (bounds.size.width, bounds.size.height);
        let full = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w, h));
        let rad = ANGLE.to_radians();
        let (dx, dy) = (rad.sin(), -rad.cos());
        let len = (w * rad.sin()).abs() + (h * rad.cos()).abs();
        let (sx, sy) = ((w / 2.0 - dx * len / 2.0) / w.max(1.0), (h / 2.0 - dy * len / 2.0) / h.max(1.0));
        let (ex, ey) = ((w / 2.0 + dx * len / 2.0) / w.max(1.0), (h / 2.0 + dy * len / 2.0) / h.max(1.0));
        quiet(|| {
            for g in [&self.a, &self.b] {
                g.setFrame(full);
                g.setStartPoint(CGPoint::new(sx, sy));
                g.setEndPoint(CGPoint::new(ex, ey));
            }
            self.noise.setFrame(full);
        });
        let cards = if self.flat { Vec::new() } else { cards };
        if *self.shown.borrow() == cards {
            return;
        }
        *self.shown.borrow_mut() = cards;
        self.restyle();
    }

    fn restyle(&self) {
        let shown = self.shown.borrow();
        let mut pool = self.cards.borrow_mut();
        let host = self.view.layer();
        let dark = *self.dark.borrow();
        let fg = hex(if dark { "#f2f2f4" } else { "#1b1c20" });
        let a = oklab(*self.accent.borrow());
        let f = oklab(fg);
        let ring = from_oklab([0.55 * a[0] + 0.45 * f[0], 0.55 * a[1] + 0.45 * f[1], 0.55 * a[2] + 0.45 * f[2]]);
        let panel = hex(if dark { "#26272b" } else { "#ffffff" });
        quiet(|| {
            while pool.len() > shown.len() {
                if let Some((outer, _)) = pool.pop() {
                    outer.removeFromSuperlayer();
                }
            }
            while pool.len() < shown.len() {
                let outer = CALayer::new();
                let inner = CALayer::new();
                outer.addSublayer(&inner);
                outer.setShadowColor(Some(&cg([0.0; 3], 1.0)));
                if let Some(host) = &host {
                    host.addSublayer(&outer);
                }
                pool.push((outer, inner));
            }
            for (card, (outer, inner)) in shown.iter().zip(pool.iter()) {
                let spread = if card.active { 2.0 } else { 0.5 };
                let r = card.rect;
                let frame = CGRect::new(
                    CGPoint::new(r.origin.x - spread, r.origin.y - spread),
                    CGSize::new(r.size.width + spread * 2.0, r.size.height + spread * 2.0),
                );
                outer.setFrame(frame);
                outer.setCornerRadius(8.0 + spread);
                outer.setBackgroundColor(Some(&*if card.active { cg(ring, 1.0) } else { cg([0.0; 3], 0.1) }));
                let path = unsafe { CGPath::with_rounded_rect(CGRect::new(CGPoint::new(0.0, 0.0), frame.size), 8.0 + spread, 8.0 + spread, std::ptr::null()) };
                outer.setShadowPath(Some(&path));
                outer.setShadowOpacity(if card.active { 0.14 } else { 0.1 });
                outer.setShadowRadius(if card.active { 6.0 } else { 5.0 });
                outer.setShadowOffset(CGSize::new(0.0, 2.0));
                inner.setFrame(CGRect::new(CGPoint::new(spread, spread), r.size));
                inner.setCornerRadius(8.0);
                inner.setBackgroundColor(Some(&cg(panel, 1.0)));
            }
        });
    }
}

pub fn on_message(backdrop: &Backdrop, msg: &Value) {
    if msg["cancel"].as_bool().unwrap_or(false) {
        backdrop.cancel_preview();
        return;
    }
    let Ok(theme) = serde_json::from_value::<Theme>(msg["theme"].clone()) else { return };
    let dark = msg["dark"].as_bool().unwrap_or(false);
    match msg["preview"].as_f64() {
        Some(p) => backdrop.preview(&theme, dark, p),
        None => backdrop.apply_theme(&theme, dark, msg["from"].as_f64().unwrap_or(1.0)),
    }
}
