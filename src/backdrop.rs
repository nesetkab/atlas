use crate::app::{dispatch, Event};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AllocAnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace, NSEvent, NSImage, NSView};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColor, CGPath};
use objc2_foundation::{NSArray, NSNumber, NSObject, NSRect, NSSize};
use objc2_quartz_core::{CAGradientLayer, CALayer, CATransaction};
use std::cell::{Cell, RefCell};

const ANGLE: f64 = 104.0;
const NOISE: usize = 160;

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
                    w.sync_appearance();
                }
                crate::pdfedit::restyle(app);
            })));
        }
    }
);

#[derive(Clone, PartialEq)]
pub struct Card {
    pub rect: NSRect,
    pub active: bool,
}

pub type Rgb = [f64; 3];

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Light,
    Dark,
}

pub struct Palette {
    pub base: [Rgb; 2],
    pub denim: Rgb,
    pub denim_alpha: f64,
    pub panel: Rgb,
    pub ring: Rgb,
    pub grain: f32,
}

pub fn palette(tone: Tone) -> Palette {
    match tone {
        Tone::Light => Palette {
            base: [[172.0, 138.0, 223.0], [231.0, 135.0, 222.0]],
            denim: [133.0, 166.0, 223.0],
            denim_alpha: 0.72,
            panel: [255.0, 255.0, 255.0],
            ring: [110.0, 57.0, 193.0],
            grain: 0.16,
        },
        Tone::Dark => Palette {
            base: [[58.0, 38.0, 102.0], [94.0, 40.0, 90.0]],
            denim: [34.0, 50.0, 100.0],
            denim_alpha: 0.7,
            panel: [24.0, 20.0, 32.0],
            ring: [138.0, 96.0, 205.0],
            grain: 0.12,
        },
    }
}

pub fn tone_of(view: &NSView) -> Tone {
    if crate::hud::is_dark(view) { Tone::Dark } else { Tone::Light }
}

pub struct Backdrop {
    pub view: Retained<BackdropView>,
    base: Retained<CAGradientLayer>,
    wash: Retained<CAGradientLayer>,
    noise: Retained<CALayer>,
    cards: RefCell<Vec<(Retained<CALayer>, Retained<CALayer>)>>,
    shown: RefCell<Vec<Card>>,
    tone: Cell<Tone>,
    flat: bool,
}

fn cg(c: Rgb, alpha: f64) -> Retained<CGColor> {
    CGColor::new_srgb(c[0] / 255.0, c[1] / 255.0, c[2] / 255.0, alpha).into()
}

fn color_array(colors: &[(Rgb, f64)]) -> Retained<NSArray> {
    let list: Vec<Retained<CGColor>> = colors.iter().map(|(c, a)| cg(*c, *a)).collect();
    let objs: Vec<&AnyObject> = list.iter().map(|c| unsafe { &*(Retained::as_ptr(c) as *const AnyObject) }).collect();
    let array: Retained<NSArray<AnyObject>> = NSArray::from_slice(&objs);
    unsafe { Retained::cast_unchecked(array) }
}

fn set_gradient(layer: &CAGradientLayer, colors: &[(Rgb, f64)], locations: &[f64]) {
    let locations: Vec<Retained<NSNumber>> = locations.iter().map(|l| NSNumber::new_f64(*l)).collect();
    unsafe { layer.setColors(Some(&color_array(colors))) };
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
    let pixels = unsafe { std::slice::from_raw_parts_mut(data, px * px * 4) };
    for px4 in pixels.chunks_exact_mut(4) {
        let v = (rand() + rand() + rand()) / 3.0 - 0.5;
        let a = (v.abs() * 2.0).min(1.0);
        let c = if v > 0.0 { a } else { 0.0 };
        px4[..3].fill((c * 255.0).round() as u8);
        px4[3] = (a * 255.0).round() as u8;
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
        let base = CAGradientLayer::new();
        let wash = CAGradientLayer::new();
        let noise = CALayer::new();
        quiet(|| {
            wash.setStartPoint(CGPoint::new(0.5, 0.0));
            wash.setEndPoint(CGPoint::new(0.5, 1.0));
            noise.setBackgroundColor(shared_noise().as_deref());
        });
        host.addSublayer(&base);
        host.addSublayer(&wash);
        host.addSublayer(&noise);
        view.setLayer(Some(&host));
        view.setWantsLayer(true);
        view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        let tone = tone_of(&view);
        let backdrop = Backdrop {
            view,
            base,
            wash,
            noise,
            cards: RefCell::new(Vec::new()),
            shown: RefCell::new(Vec::new()),
            tone: Cell::new(tone),
            flat,
        };
        backdrop.paint();
        backdrop
    }

    pub fn tone(&self) -> Tone {
        self.tone.get()
    }

    pub fn sync_appearance(&self) -> bool {
        let tone = tone_of(&self.view);
        if self.tone.replace(tone) == tone {
            return false;
        }
        self.paint();
        self.restyle();
        true
    }

    fn paint(&self) {
        let pal = palette(self.tone.get());
        quiet(|| {
            if let Some(host) = self.view.layer() {
                host.setBackgroundColor(Some(&cg(pal.base[0], 1.0)));
            }
            set_gradient(&self.base, &[(pal.base[0], 1.0), (pal.base[1], 1.0)], &[0.0, 1.0]);
            set_gradient(&self.wash, &[(pal.denim, 0.0), (pal.denim, pal.denim_alpha * 0.45), (pal.denim, pal.denim_alpha)], &[0.18, 0.62, 1.0]);
            self.noise.setOpacity(pal.grain);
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
            self.base.setFrame(full);
            self.base.setStartPoint(CGPoint::new(sx, sy));
            self.base.setEndPoint(CGPoint::new(ex, ey));
            self.wash.setFrame(full);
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
        let pal = palette(self.tone.get());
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
                outer.setBackgroundColor(Some(&*if card.active { cg(pal.ring, 0.9) } else { cg([0.0; 3], if self.tone.get() == Tone::Dark { 0.3 } else { 0.08 }) }));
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
