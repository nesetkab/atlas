use crate::app::{dispatch, App, Event};
use crate::state::Id;
use crate::util::{data_dir, ns};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSBackingStoreType, NSBezierPath, NSButton, NSColor, NSEvent, NSPanel, NSResponder, NSView, NSWindowStyleMask};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};

#[derive(Serialize, Deserialize, Clone)]
pub struct Signature {
    pub strokes: Vec<Vec<(f64, f64)>>,
    pub aspect: f64,
}

fn path() -> std::path::PathBuf {
    data_dir().join("signature.json")
}

pub fn load() -> Option<Signature> {
    let s: Signature = serde_json::from_str(&std::fs::read_to_string(path()).ok()?).ok()?;
    (!s.strokes.is_empty()).then_some(s)
}

fn store(sig: &Signature) {
    if let Ok(s) = serde_json::to_string(sig) {
        let _ = std::fs::write(path(), s);
    }
}

pub fn normalize(strokes: &[Vec<NSPoint>]) -> Option<Signature> {
    let pts: Vec<&NSPoint> = strokes.iter().flatten().collect();
    if pts.len() < 2 {
        return None;
    }
    let x0 = pts.iter().map(|p| p.x).fold(f64::MAX, f64::min);
    let y0 = pts.iter().map(|p| p.y).fold(f64::MAX, f64::min);
    let x1 = pts.iter().map(|p| p.x).fold(f64::MIN, f64::max);
    let y1 = pts.iter().map(|p| p.y).fold(f64::MIN, f64::max);
    let (w, h) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    let strokes = strokes.iter().filter(|s| !s.is_empty()).map(|s| s.iter().map(|p| ((p.x - x0) / w, (p.y - y0) / h)).collect()).collect();
    Some(Signature { strokes, aspect: h / w })
}

pub struct PadIvars {
    strokes: RefCell<Vec<Vec<NSPoint>>>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasSignaturePad"]
    #[ivars = PadIvars]
    pub struct Pad;

    impl Pad {
        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let p = self.convertPoint_fromView(event.locationInWindow(), None);
            self.ivars().strokes.borrow_mut().push(vec![p]);
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let p = self.convertPoint_fromView(event.locationInWindow(), None);
            if let Some(s) = self.ivars().strokes.borrow_mut().last_mut() {
                s.push(p);
            }
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let b = self.bounds();
            NSColor::whiteColor().setFill();
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(b, 8.0, 8.0).fill();
            let line = NSBezierPath::bezierPath();
            line.moveToPoint(NSPoint::new(24.0, 40.0));
            line.lineToPoint(NSPoint::new(b.size.width - 24.0, 40.0));
            line.setLineWidth(1.0);
            NSColor::colorWithWhite_alpha(0.0, 0.15).setStroke();
            line.stroke();
            NSColor::colorWithSRGBRed_green_blue_alpha(0.11, 0.11, 0.12, 1.0).setStroke();
            for s in self.ivars().strokes.borrow().iter() {
                let p = crate::pdfedit::view::path_from(s, NSPoint::new(0.0, 0.0));
                p.setLineWidth(2.4);
                p.stroke();
            }
        }
    }
);

pub struct PadTargetIvars {
    tab: Cell<Id>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasSignatureTarget"]
    #[ivars = PadTargetIvars]
    pub struct PadTarget;

    unsafe impl NSObjectProtocol for PadTarget {}

    impl PadTarget {
        #[unsafe(method(padClear:))]
        fn clear(&self, _s: Option<&AnyObject>) {
            PAD.with(|p| {
                if let Some(s) = p.borrow().as_ref() {
                    s.pad.ivars().strokes.borrow_mut().clear();
                    s.pad.setNeedsDisplay(true);
                }
            });
        }

        #[unsafe(method(padCancel:))]
        fn cancel(&self, _s: Option<&AnyObject>) {
            finish(None);
        }

        #[unsafe(method(padSave:))]
        fn save(&self, _s: Option<&AnyObject>) {
            let strokes = PAD.with(|p| p.borrow().as_ref().map(|s| s.pad.ivars().strokes.borrow().clone())).unwrap_or_default();
            let sig = normalize(&strokes);
            if let Some(s) = &sig {
                store(s);
            }
            let tab = self.ivars().tab.get();
            finish(sig.map(|_| tab));
        }
    }
);

struct Sheet {
    panel: Retained<NSPanel>,
    pad: Retained<Pad>,
    parent: Retained<objc2_app_kit::NSWindow>,
    _target: Retained<PadTarget>,
}

thread_local! {
    static PAD: RefCell<Option<Sheet>> = const { RefCell::new(None) };
}

pub fn dev_draw(strokes: Vec<Vec<NSPoint>>, save: bool) {
    let target = PAD.with(|p| {
        let p = p.borrow();
        let s = p.as_ref()?;
        *s.pad.ivars().strokes.borrow_mut() = strokes;
        s.pad.setNeedsDisplay(true);
        Some(s._target.clone())
    });
    if let (Some(t), true) = (target, save) {
        let _: () = unsafe { msg_send![&*t, padSave: std::ptr::null::<AnyObject>()] };
    }
}

fn finish(placed: Option<Id>) {
    let Some(sheet) = PAD.with(|p| p.borrow_mut().take()) else { return };
    sheet.parent.endSheet(&sheet.panel);
    sheet.panel.orderOut(None);
    if let Some(tab) = placed {
        dispatch(Event::Async(Box::new(move |app| {
            crate::pdfedit::set_tool(tab, crate::pdfedit::Tool::Sign);
            crate::pdfedit::toast(app, tab, "Click where your signature should go");
        })));
    }
}

fn button(title: &str, action: objc2::runtime::Sel, target: &PadTarget, x: f64, w: f64, primary: bool, mtm: MainThreadMarker) -> Retained<NSButton> {
    let b = unsafe { NSButton::buttonWithTitle_target_action(&ns(title), Some(target as &AnyObject), Some(action), mtm) };
    b.setFrame(NSRect::new(NSPoint::new(x, 14.0), NSSize::new(w, 28.0)));
    if primary {
        b.setKeyEquivalent(&ns("\r"));
    }
    b
}

pub fn open_pad(app: &App, tab: Id) {
    if PAD.with(|p| p.borrow().is_some()) {
        return;
    }
    let Some(parent) = app.windows.iter().find(|w| w.visible_tabs().contains(&tab)).map(|w| w.window.clone()) else { return };
    let mtm = app.mtm;
    let size = NSSize::new(460.0, 236.0);
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::DocModalWindow;
    let panel: Retained<NSPanel> = unsafe {
        msg_send![NSPanel::alloc(mtm), initWithContentRect: NSRect::new(NSPoint::new(0.0, 0.0), size), styleMask: style, backing: NSBackingStoreType::Buffered, defer: false]
    };
    unsafe { panel.setReleasedWhenClosed(false) };
    if let Some(light) = objc2_app_kit::NSAppearance::appearanceNamed(unsafe { objc2_app_kit::NSAppearanceNameAqua }) {
        use objc2_app_kit::NSAppearanceCustomization;
        panel.setAppearance(Some(&light));
    }
    let content = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), size));
    let title = crate::hud::label("Draw your signature", 13.0, true, mtm);
    title.setFrame(NSRect::new(NSPoint::new(20.0, size.height - 34.0), NSSize::new(300.0, 18.0)));
    content.addSubview(&title);
    let pad: Retained<Pad> = unsafe {
        msg_send![super(Pad::alloc(mtm).set_ivars(PadIvars { strokes: RefCell::new(Vec::new()) })), initWithFrame: NSRect::new(NSPoint::new(20.0, 54.0), NSSize::new(420.0, 140.0))]
    };
    content.addSubview(&pad);
    let target: Retained<PadTarget> = unsafe { msg_send![super(PadTarget::alloc(mtm).set_ivars(PadTargetIvars { tab: Cell::new(tab) })), init] };
    content.addSubview(&button("Clear", sel!(padClear:), &target, 14.0, 80.0, false, mtm));
    content.addSubview(&button("Cancel", sel!(padCancel:), &target, size.width - 220.0, 86.0, false, mtm));
    content.addSubview(&button("Use Signature", sel!(padSave:), &target, size.width - 126.0, 112.0, true, mtm));
    panel.setContentView(Some(&content));
    parent.beginSheet_completionHandler(&panel, None);
    PAD.with(|p| *p.borrow_mut() = Some(Sheet { panel, pad, parent, _target: target }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_into_unit_box() {
        let s = normalize(&[vec![NSPoint::new(10.0, 20.0), NSPoint::new(110.0, 70.0)]]).unwrap();
        assert_eq!(s.strokes[0][0], (0.0, 0.0));
        assert_eq!(s.strokes[0][1], (1.0, 1.0));
        assert!((s.aspect - 0.5).abs() < 1e-9);
        assert!(normalize(&[vec![NSPoint::new(1.0, 1.0)]]).is_none());
    }
}
