use crate::app::{dispatch, Event};
use crate::util::ns;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AllocAnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace, NSEvent, NSImage, NSView};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColor, CGPath};
use objc2_foundation::{NSArray, NSNumber, NSObject, NSRect, NSSize};
use objc2_quartz_core::{CABasicAnimation, CAGradientLayer, CALayer, CAMediaTiming, CAMediaTimingFunction, CATransaction};
use std::cell::{Cell, RefCell};

const ANGLE: f64 = 150.0;
const NOISE: usize = 180;
const LOCATIONS: [f64; 3] = [0.0, 0.5, 1.0];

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

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn appearance_changed(&self) {
            dispatch(Event::Async(Box::new(|app| {
                for w in &app.windows {
                    w.backdrop.sync_appearance();
                }
            })));
        }
    }
);

#[derive(Clone, PartialEq)]
pub struct Card {
    pub rect: NSRect,
    pub active: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    Light,
    Dark,
    Incognito,
}

struct Palette {
    stops: [Rgb; 3],
    panel: Rgb,
    ring: Rgb,
    grain: f32,
}

fn palette(tone: Tone) -> Palette {
    match tone {
        Tone::Light => Palette {
            stops: [[250.0, 232.0, 237.0], [244.0, 213.0, 222.0], [235.0, 191.0, 205.0]],
            panel: [255.0, 255.0, 255.0],
            ring: [196.0, 92.0, 128.0],
            grain: 0.05,
        },
        Tone::Dark => Palette {
            stops: [[74.0, 46.0, 59.0], [57.0, 35.0, 46.0], [42.0, 26.0, 35.0]],
            panel: [44.0, 34.0, 39.0],
            ring: [226.0, 150.0, 177.0],
            grain: 0.09,
        },
        Tone::Incognito => Palette {
            stops: [[46.0, 45.0, 49.0], [36.0, 35.0, 39.0], [28.0, 27.0, 30.0]],
            panel: [38.0, 37.0, 41.0],
            ring: [170.0, 170.0, 178.0],
            grain: 0.09,
        },
    }
}

pub struct Backdrop {
    pub view: Retained<BackdropView>,
    a: Retained<CAGradientLayer>,
    b: Retained<CAGradientLayer>,
    noise: Retained<CALayer>,
    cards: RefCell<Vec<(Retained<CALayer>, Retained<CALayer>)>>,
    shown: RefCell<Vec<Card>>,
    tone: Cell<Option<Tone>>,
    incognito: bool,
    flat: bool,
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

fn set_gradient(layer: &CAGradientLayer, tone: Tone) {
    let locations: Vec<Retained<NSNumber>> = LOCATIONS.iter().map(|l| NSNumber::new_f64(*l)).collect();
    unsafe { layer.setColors(Some(&color_array(&palette(tone).stops))) };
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
    pub fn new(frame: NSRect, flat: bool, incognito: bool, mtm: MainThreadMarker) -> Self {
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
            tone: Cell::new(None),
            incognito,
            flat,
        }
    }

    pub fn sync_appearance(&self) {
        let tone = if self.incognito {
            Tone::Incognito
        } else if crate::hud::is_dark(&self.view) {
            Tone::Dark
        } else {
            Tone::Light
        };
        let old = self.tone.replace(Some(tone));
        if old == Some(tone) {
            return;
        }
        quiet(|| {
            self.noise.setOpacity(palette(tone).grain);
            set_gradient(&self.a, tone);
            self.b.removeAllAnimations();
            self.b.setOpacity(0.0);
            let Some(old) = old else { return };
            set_gradient(&self.b, old);
            let anim = CABasicAnimation::animationWithKeyPath(Some(&ns("opacity")));
            unsafe {
                anim.setFromValue(Some(&NSNumber::new_f64(1.0)));
                anim.setToValue(Some(&NSNumber::new_f64(0.0)));
            }
            anim.setDuration(0.42);
            anim.setTimingFunction(Some(&CAMediaTimingFunction::functionWithControlPoints(0.2, 0.8, 0.2, 1.0)));
            self.b.addAnimation_forKey(&anim, Some(&ns("fade")));
        });
        self.restyle();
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
        let pal = palette(self.tone.get().unwrap_or(Tone::Light));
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
                outer.setBackgroundColor(Some(&*if card.active { cg(pal.ring, 1.0) } else { cg([0.0; 3], 0.08) }));
                let path = unsafe { CGPath::with_rounded_rect(CGRect::new(CGPoint::new(0.0, 0.0), frame.size), 8.0 + spread, 8.0 + spread, std::ptr::null()) };
                outer.setShadowPath(Some(&path));
                outer.setShadowOpacity(if card.active { 0.14 } else { 0.1 });
                outer.setShadowRadius(if card.active { 6.0 } else { 5.0 });
                outer.setShadowOffset(CGSize::new(0.0, 2.0));
                inner.setFrame(CGRect::new(CGPoint::new(spread, spread), r.size));
                inner.setCornerRadius(8.0);
                inner.setBackgroundColor(Some(&cg(pal.panel, 1.0)));
            }
        });
    }
}
