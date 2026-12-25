use super::{Op, Tool};
use crate::app::{dispatch, Event};
use crate::state::Id;
use crate::util::ns;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSBezierPath, NSButton, NSColor, NSEvent, NSEventModifierFlags, NSFont, NSFontWeightMedium, NSFontWeightSemibold, NSImage, NSImageSymbolConfiguration,
    NSResponder, NSTextDelegate, NSTextView, NSTextViewDelegate, NSView,
};
use objc2_foundation::{NSAffineTransform, NSArray, NSCopying, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSValue};
use objc2_pdf_kit::{PDFAnnotation, PDFBorder, PDFDisplayBox, PDFPage, PDFTextAnnotationIconType, PDFView};
use std::cell::{Cell, RefCell};

pub const SWATCHES: [(f64, f64, f64); 8] = [
    (0.96, 0.77, 0.0),
    (0.9, 0.28, 0.3),
    (0.24, 0.39, 0.87),
    (0.19, 0.64, 0.42),
    (0.11, 0.11, 0.12),
    (0.95, 0.55, 0.15),
    (0.52, 0.32, 0.82),
    (0.55, 0.55, 0.58),
];
pub const SWATCH_NAMES: [&str; 8] = ["Yellow", "Red", "Blue", "Green", "Black", "Orange", "Purple", "Gray"];
pub const TEXT_SIZES: [usize; 13] = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48];
pub const DEFAULT_TEXT_SIZE: f64 = 12.0;
const EDIT_PAD: (f64, f64) = (5.0, 3.0);
const SEL_GAP: f64 = 4.0;
const KNOB: f64 = 7.0;

pub fn swatch(i: usize, alpha: f64) -> Retained<NSColor> {
    let (r, g, b) = SWATCHES[i.min(SWATCHES.len() - 1)];
    NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, alpha)
}

pub fn accent() -> Retained<NSColor> {
    accent_alpha(1.0)
}

pub fn app_dark() -> bool {
    let mtm = objc2::MainThreadMarker::new().expect("main thread");
    let names = objc2_foundation::NSArray::from_slice(&[unsafe { objc2_app_kit::NSAppearanceNameAqua }, unsafe { objc2_app_kit::NSAppearanceNameDarkAqua }]);
    objc2_app_kit::NSApplication::sharedApplication(mtm)
        .effectiveAppearance()
        .bestMatchFromAppearancesWithNames(&names)
        .is_some_and(|n| n.to_string() == unsafe { objc2_app_kit::NSAppearanceNameDarkAqua }.to_string())
}

pub fn accent_alpha(alpha: f64) -> Retained<NSColor> {
    if app_dark() {
        NSColor::colorWithSRGBRed_green_blue_alpha(0.718, 0.612, 0.878, alpha)
    } else {
        NSColor::colorWithSRGBRed_green_blue_alpha(0.431, 0.224, 0.757, alpha)
    }
}

fn kind(a: &PDFAnnotation) -> String {
    unsafe { a.r#type() }.map(|t| t.to_string()).unwrap_or_default().trim_start_matches('/').to_string()
}

pub fn movable(a: &PDFAnnotation) -> bool {
    matches!(kind(a).as_str(), "Ink" | "FreeText" | "Text" | "Stamp" | "Square" | "Circle" | "Line")
}

pub fn removable(a: &PDFAnnotation) -> bool {
    !matches!(kind(a).as_str(), "Widget" | "Link" | "Popup" | "")
}

pub fn is_ink(a: &PDFAnnotation) -> bool {
    kind(a) == "Ink"
}

pub fn is_free_text(a: &PDFAnnotation) -> bool {
    kind(a) == "FreeText"
}

pub fn is_note(a: &PDFAnnotation) -> bool {
    kind(a) == "Text"
}

fn border(width: f64) -> Retained<PDFBorder> {
    let b = unsafe { PDFBorder::new() };
    unsafe { b.setLineWidth(width) };
    b
}

pub fn new_annotation(bounds: NSRect, subtype: &objc2_pdf_kit::PDFAnnotationSubtype) -> Retained<PDFAnnotation> {
    unsafe { PDFAnnotation::initWithBounds_forType_withProperties(PDFAnnotation::alloc(), bounds, subtype, None) }
}

pub fn path_from(points: &[NSPoint], origin: NSPoint) -> Retained<NSBezierPath> {
    let path = NSBezierPath::bezierPath();
    for (i, p) in points.iter().enumerate() {
        let q = NSPoint::new(p.x - origin.x, p.y - origin.y);
        if i == 0 {
            path.moveToPoint(q);
        } else {
            path.lineToPoint(q);
        }
    }
    if points.len() == 1 {
        path.lineToPoint(NSPoint::new(points[0].x - origin.x + 0.1, points[0].y - origin.y));
    }
    path.setLineWidth(2.0);
    path.setLineCapStyle(objc2_app_kit::NSLineCapStyle::Round);
    path.setLineJoinStyle(objc2_app_kit::NSLineJoinStyle::Round);
    path
}

pub fn ink(bounds: NSRect, strokes: &[Vec<NSPoint>], color: &NSColor, width: f64) -> Retained<PDFAnnotation> {
    let a = new_annotation(bounds, unsafe { objc2_pdf_kit::PDFAnnotationSubtypeInk });
    unsafe {
        a.setColor(color);
        a.setBorder(Some(&border(width)));
        for s in strokes {
            let p = path_from(s, bounds.origin);
            p.setLineWidth(width);
            a.addBezierPath(&p);
        }
    }
    a
}

pub fn scaled_ink(old: &PDFAnnotation, to: NSRect) -> Retained<PDFAnnotation> {
    let from = unsafe { old.bounds() };
    let sx = if from.size.width > 0.0 { to.size.width / from.size.width } else { 1.0 };
    let sy = if from.size.height > 0.0 { to.size.height / from.size.height } else { 1.0 };
    let a = new_annotation(to, unsafe { objc2_pdf_kit::PDFAnnotationSubtypeInk });
    unsafe {
        a.setColor(&old.color());
        let width = old.border().map(|b| b.lineWidth()).unwrap_or(2.0);
        a.setBorder(Some(&border(width)));
        let t = NSAffineTransform::transform();
        t.scaleXBy_yBy(sx, sy);
        for p in old.paths().map(|a| a.to_vec()).unwrap_or_default() {
            let Some(copy) = p.copy().downcast::<NSBezierPath>().ok() else { continue };
            copy.transformUsingAffineTransform(&t);
            a.addBezierPath(&copy);
        }
        a.setContents(old.contents().as_deref());
    }
    a
}

pub fn free_text(bounds: NSRect, color: &NSColor, size: f64) -> Retained<PDFAnnotation> {
    let a = new_annotation(bounds, unsafe { objc2_pdf_kit::PDFAnnotationSubtypeFreeText });
    unsafe {
        a.setFont(Some(&NSFont::systemFontOfSize(size)));
        a.setFontColor(Some(color));
        a.setColor(&NSColor::clearColor());
        a.setBorder(Some(&border(0.0)));
    }
    a
}

pub fn note(at: NSPoint, color: &NSColor) -> Retained<PDFAnnotation> {
    let a = new_annotation(NSRect::new(NSPoint::new(at.x - 11.0, at.y - 11.0), NSSize::new(22.0, 22.0)), unsafe { objc2_pdf_kit::PDFAnnotationSubtypeText });
    unsafe {
        a.setColor(color);
        a.setIconType(PDFTextAnnotationIconType::Note);
    }
    a
}

pub fn markup(bounds: NSRect, tool: Tool, color: &NSColor) -> Retained<PDFAnnotation> {
    let subtype = unsafe {
        match tool {
            Tool::Underline => objc2_pdf_kit::PDFAnnotationSubtypeUnderline,
            Tool::Strike => objc2_pdf_kit::PDFAnnotationSubtypeStrikeOut,
            _ => objc2_pdf_kit::PDFAnnotationSubtypeHighlight,
        }
    };
    let a = new_annotation(bounds, subtype);
    let (w, h) = (bounds.size.width, bounds.size.height);
    let quad: Vec<Retained<NSValue>> =
        [(0.0, h), (w, h), (0.0, 0.0), (w, 0.0)].iter().map(|(x, y)| unsafe { NSValue::valueWithPoint(NSPoint::new(*x, *y)) }).collect();
    unsafe {
        a.setColor(color);
        a.setQuadrilateralPoints(Some(&NSArray::from_retained_slice(&quad)));
    }
    a
}

#[derive(Clone, Copy, PartialEq)]
enum DragKind {
    Move,
    Resize,
    Ink,
}

struct Drag {
    kind: DragKind,
    annot: Retained<PDFAnnotation>,
    page: Retained<PDFPage>,
    start: NSPoint,
    orig: NSRect,
    points: Vec<NSPoint>,
    moved: bool,
    font: f64,
}

pub struct TextEdit {
    pub view: Retained<NSTextView>,
    pub annot: Retained<PDFAnnotation>,
    pub page: Retained<PDFPage>,
    pub fresh: bool,
    pub before: (String, NSRect),
    _delegate: Retained<TextDelegate>,
}

pub struct CanvasIvars {
    pub tab: Cell<Id>,
    pub tool: Cell<Tool>,
    pub text_size: Cell<f64>,
    pub colors: Cell<[usize; 8]>,
    drag: RefCell<Option<Drag>>,
    pub selected: RefCell<Option<(Retained<PDFAnnotation>, Retained<PDFPage>)>>,
    selbox: RefCell<Option<Retained<SelBox>>>,
    pub edit: RefCell<Option<TextEdit>>,
}

define_class!(
    #[unsafe(super(PDFView, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasPdfCanvas"]
    #[ivars = CanvasIvars]
    pub struct Canvas;

    impl Canvas {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.commit_edit();
            let Some((page, pp)) = self.page_point(event) else {
                unsafe { msg_send![super(self), mouseDown: event] }
                return;
            };
            let tool = self.ivars().tool.get();
            match tool {
                Tool::Select => self.select_down(event, &page, pp),
                Tool::Highlight | Tool::Underline | Tool::Strike => {
                    self.deselect();
                    let _: () = unsafe { msg_send![super(self), mouseDown: event] };
                    if NSEvent::pressedMouseButtons() == 0 {
                        self.apply_markup();
                    }
                }
                Tool::Pen => {
                    self.deselect();
                    let media = unsafe { page.boundsForBox(PDFDisplayBox::MediaBox) };
                    let color = swatch(self.color_for(Tool::Pen), 1.0);
                    let temp = ink(media, &[vec![pp]], &color, 2.0);
                    unsafe { page.addAnnotation(&temp) };
                    *self.ivars().drag.borrow_mut() = Some(Drag { kind: DragKind::Ink, annot: temp, page: page.clone(), start: pp, orig: media, points: vec![pp], moved: false, font: 0.0 });
                }
                Tool::Text => {
                    self.deselect();
                    if let Some(existing) = unsafe { page.annotationAtPoint(pp) }.filter(|a| is_free_text(a)) {
                        self.set_tool(Tool::Select);
                        self.begin_edit(&existing, &page, false);
                        return;
                    }
                    let size = self.ivars().text_size.get();
                    let empty = text_size("", size, None);
                    let a = free_text(NSRect::new(NSPoint::new(pp.x, pp.y - empty.height / 2.0), empty), &swatch(self.color_for(Tool::Text), 1.0), size);
                    unsafe { page.addAnnotation(&a) };
                    self.set_tool(Tool::Select);
                    self.begin_edit(&a, &page, true);
                }
                Tool::Note => {
                    self.deselect();
                    let a = note(pp, &swatch(self.color_for(Tool::Note), 1.0));
                    unsafe { page.addAnnotation(&a) };
                    self.set_tool(Tool::Select);
                    self.begin_edit(&a, &page, true);
                }
                Tool::Sign => {
                    self.deselect();
                    let tab = self.ivars().tab.get();
                    match crate::pdfedit::sign::load() {
                        Some(sig) => {
                            let w = 160.0;
                            let h = (w * sig.aspect).clamp(20.0, 200.0);
                            let bounds = NSRect::new(NSPoint::new(pp.x - w / 2.0, pp.y - h / 2.0), NSSize::new(w, h));
                            let strokes: Vec<Vec<NSPoint>> = sig
                                .strokes
                                .iter()
                                .map(|s| s.iter().map(|(x, y)| NSPoint::new(bounds.origin.x + x * w, bounds.origin.y + y * h)).collect())
                                .collect();
                            let a = ink(bounds, &strokes, &swatch(self.color_for(Tool::Sign), 1.0), 1.6);
                            unsafe { a.setContents(Some(&ns("Signature"))) };
                            unsafe { page.addAnnotation(&a) };
                            crate::pdfedit::record(tab, Op::Add(page.clone(), a.clone()));
                            self.set_tool(Tool::Select);
                            self.select(&a, &page);
                        }
                        None => dispatch(Event::Async(Box::new(move |app| crate::pdfedit::sign::open_pad(app, tab)))),
                    }
                }
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if self.ivars().drag.borrow().is_none() {
                unsafe { msg_send![super(self), mouseDragged: event] }
                return;
            }
            let Some(pp) = self.point_on_drag_page(event) else { return };
            let mut guard = self.ivars().drag.borrow_mut();
            let Some(d) = guard.as_mut() else { return };
            d.moved = true;
            match d.kind {
                DragKind::Ink => {
                    d.points.push(pp);
                    unsafe {
                        for p in d.annot.paths().map(|a| a.to_vec()).unwrap_or_default() {
                            d.annot.removeBezierPath(&p);
                        }
                        d.annot.addBezierPath(&path_from(&d.points, d.orig.origin));
                    }
                }
                DragKind::Move => {
                    let r = NSRect::new(NSPoint::new(d.orig.origin.x + pp.x - d.start.x, d.orig.origin.y + pp.y - d.start.y), d.orig.size);
                    unsafe { d.annot.setBounds(r) };
                    drop(guard);
                    self.refresh_selbox(None);
                }
                DragKind::Resize => {
                    let text = is_free_text(&d.annot);
                    let r = resized(d.orig, pp.x - d.start.x, pp.y - d.start.y, is_ink(&d.annot) || text);
                    let ink = is_ink(&d.annot);
                    if text {
                        let scale = (r.size.height / d.orig.size.height.max(1.0)).max(r.size.width / d.orig.size.width.max(1.0));
                        let size = (d.font * scale).clamp(6.0, 96.0).round();
                        let content = unsafe { d.annot.contents() }.map(|c| c.to_string()).unwrap_or_default();
                        let fit = text_size(&content, size, Some(wrap_limit(&d.annot, &d.page)));
                        let top = d.orig.origin.y + d.orig.size.height;
                        unsafe {
                            d.annot.setFont(Some(&NSFont::systemFontOfSize(size)));
                            d.annot.setBounds(NSRect::new(NSPoint::new(d.orig.origin.x, top - fit.height), fit));
                        }
                        let tab = self.ivars().tab.get();
                        drop(guard);
                        self.refresh_selbox(None);
                        crate::pdfedit::sync_bar(tab);
                        return;
                    }
                    if !ink {
                        unsafe { d.annot.setBounds(r) };
                    }
                    drop(guard);
                    self.refresh_selbox(ink.then_some(r));
                }
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let drag = self.ivars().drag.borrow_mut().take();
            let Some(d) = drag else {
                unsafe { msg_send![super(self), mouseUp: event] }
                if matches!(self.ivars().tool.get(), Tool::Highlight | Tool::Underline | Tool::Strike) {
                    self.apply_markup();
                }
                return;
            };
            let tab = self.ivars().tab.get();
            match d.kind {
                DragKind::Ink => {
                    unsafe { d.page.removeAnnotation(&d.annot) };
                    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
                    for p in &d.points {
                        x0 = x0.min(p.x);
                        y0 = y0.min(p.y);
                        x1 = x1.max(p.x);
                        y1 = y1.max(p.y);
                    }
                    let bounds = NSRect::new(NSPoint::new(x0 - 3.0, y0 - 3.0), NSSize::new(x1 - x0 + 6.0, y1 - y0 + 6.0));
                    let a = ink(bounds, &[d.points.clone()], &*unsafe { d.annot.color() }, 2.0);
                    unsafe { d.page.addAnnotation(&a) };
                    crate::pdfedit::record(tab, Op::Add(d.page.clone(), a));
                }
                DragKind::Move | DragKind::Resize if !d.moved => {}
                DragKind::Move => crate::pdfedit::record(tab, Op::Bounds(d.annot.clone(), d.orig, unsafe { d.annot.bounds() })),
                DragKind::Resize => {
                    if is_ink(&d.annot) {
                        let pp = self.point_on_page(event, &d.page);
                        let r = resized(d.orig, pp.x - d.start.x, pp.y - d.start.y, true);
                        let new = scaled_ink(&d.annot, r);
                        unsafe {
                            d.page.removeAnnotation(&d.annot);
                            d.page.addAnnotation(&new);
                        }
                        crate::pdfedit::record(tab, Op::Replace(d.page.clone(), d.annot.clone(), new.clone()));
                        self.select(&new, &d.page);
                    } else if is_free_text(&d.annot) {
                        crate::pdfedit::record(tab, Op::Font(d.annot.clone(), (d.font, d.orig), (font_size_of(&d.annot), unsafe { d.annot.bounds() })));
                    } else {
                        crate::pdfedit::record(tab, Op::Bounds(d.annot.clone(), d.orig, unsafe { d.annot.bounds() }));
                    }
                }
            }
            self.refresh_selbox(None);
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let code = event.keyCode();
            if (code == 51 || code == 117) && self.ivars().selected.borrow().is_some() {
                self.delete_selected();
                return;
            }
            if code == 53 && self.ivars().selected.borrow().is_some() {
                self.deselect();
                return;
            }
            unsafe { msg_send![super(self), keyDown: event] }
        }
    }
);

pub fn swatch_index(a: &PDFAnnotation) -> Option<usize> {
    let c = unsafe { if is_free_text(a) { a.fontColor()? } else { a.color() } };
    let c = c.colorUsingColorSpace(&objc2_app_kit::NSColorSpace::sRGBColorSpace())?;
    let (r, g, b) = (c.redComponent(), c.greenComponent(), c.blueComponent());
    SWATCHES.iter().position(|(sr, sg, sb)| (sr - r).abs() < 0.03 && (sg - g).abs() < 0.03 && (sb - b).abs() < 0.03)
}

pub fn font_size_of(a: &PDFAnnotation) -> f64 {
    unsafe { a.font() }.map(|f| f.pointSize()).unwrap_or(DEFAULT_TEXT_SIZE)
}

const WRAP_INSET: f64 = 4.0;
const LINE_PITCH: f64 = 1.25;
const PAGE_MARGIN: f64 = 8.0;

fn measure(text: &str, size: f64, wrap: Option<f64>) -> (f64, f64) {
    use objc2_app_kit::{NSStringDrawing, NSStringDrawingOptions, NSStringNSExtendedStringDrawing};
    let font = NSFont::systemFontOfSize(size);
    let keys = [unsafe { objc2_app_kit::NSFontAttributeName }];
    let vals: [&AnyObject; 1] = [font.as_ref()];
    let attrs = objc2_foundation::NSDictionary::from_slices(&keys, &vals);
    let one = unsafe { ns("X").boundingRectWithSize_options_attributes_context(NSSize::new(1.0e6, 1.0e6), NSStringDrawingOptions::UsesLineFragmentOrigin, Some(&attrs), None) }.size.height.max(1.0);
    let mut w: f64 = 0.0;
    let mut lines = 0.0;
    for line in text.split('\n') {
        let line = ns(if line.is_empty() { " " } else { line });
        let s = unsafe { line.sizeWithAttributes(Some(&attrs)) };
        match wrap.filter(|lim| s.width > *lim) {
            Some(lim) => {
                let r = unsafe { line.boundingRectWithSize_options_attributes_context(NSSize::new(lim, 1.0e6), NSStringDrawingOptions::UsesLineFragmentOrigin, Some(&attrs), None) };
                w = w.max(r.size.width.min(lim));
                lines += (r.size.height / one).round().max(1.0);
            }
            None => {
                w = w.max(s.width);
                lines += 1.0;
            }
        }
    }
    (w, line_height(&font) + (lines - 1.0).max(0.0) * size * LINE_PITCH)
}

fn line_height(font: &NSFont) -> f64 {
    font.ascender() - font.descender() + font.leading()
}

fn match_pitch(tv: &NSTextView, font: &NSFont) {
    let natural = unsafe { tv.layoutManager() }.map(|m| m.defaultLineHeightForFont(font)).unwrap_or_else(|| line_height(font));
    let spacing = (font.pointSize() * LINE_PITCH - natural).max(0.0);
    let style = objc2_app_kit::NSMutableParagraphStyle::new();
    style.setLineSpacing(spacing);
    tv.setDefaultParagraphStyle(Some(&style));
    if let Some(storage) = unsafe { tv.textStorage() } {
        let range = objc2_foundation::NSRange::new(0, storage.length());
        unsafe { storage.addAttribute_value_range(objc2_app_kit::NSParagraphStyleAttributeName, &style, range) };
    }
    let color = tv.textColor().unwrap_or_else(NSColor::clearColor);
    let keys = [unsafe { objc2_app_kit::NSFontAttributeName }, unsafe { objc2_app_kit::NSParagraphStyleAttributeName }, unsafe { objc2_app_kit::NSForegroundColorAttributeName }];
    let vals: [&AnyObject; 3] = [font.as_ref(), style.as_ref(), color.as_ref()];
    unsafe { tv.setTypingAttributes(&objc2_foundation::NSDictionary::from_slices(&keys, &vals)) };
}

pub fn wrap_limit(a: &PDFAnnotation, page: &PDFPage) -> f64 {
    let pb = unsafe { page.boundsForBox(objc2_pdf_kit::PDFDisplayBox::CropBox) };
    let left = unsafe { a.bounds() }.origin.x;
    (pb.origin.x + pb.size.width - PAGE_MARGIN - left - WRAP_INSET).max(font_size_of(a) * 3.0)
}

pub fn visible_rect(a: &PDFAnnotation) -> NSRect {
    let b = unsafe { a.bounds() };
    if !is_free_text(a) {
        return b;
    }
    let pt = font_size_of(a);
    let text = unsafe { a.contents() }.map(|c| c.to_string()).unwrap_or_default();
    let (w, h) = measure(&text, pt, Some(b.size.width - WRAP_INSET));
    let top = b.origin.y + b.size.height - (2.86 + pt * 0.08);
    NSRect::new(NSPoint::new(b.origin.x + 1.85, top - h), NSSize::new(w, h))
}

pub fn text_size(text: &str, size: f64, limit: Option<f64>) -> NSSize {
    let (w, h) = measure(text, size, limit);
    let width = (w + size).ceil().max(size * 3.0);
    let width = limit.map_or(width, |lim| width.min(lim + WRAP_INSET));
    NSSize::new(width, (h + size * 0.4).ceil())
}

fn resized(orig: NSRect, dx: f64, dy: f64, keep_aspect: bool) -> NSRect {
    let mut w = (orig.size.width + dx).max(12.0);
    let mut h = (orig.size.height - dy).max(12.0);
    if keep_aspect && orig.size.width > 0.0 && orig.size.height > 0.0 {
        let s = (w / orig.size.width).max(h / orig.size.height).max(0.1);
        w = orig.size.width * s;
        h = orig.size.height * s;
    }
    let top = orig.origin.y + orig.size.height;
    NSRect::new(NSPoint::new(orig.origin.x, top - h), NSSize::new(w, h))
}

impl Canvas {
    pub fn new(tab: Id, frame: NSRect, mtm: MainThreadMarker) -> Retained<Self> {
        let ivars = CanvasIvars {
            tab: Cell::new(tab),
            tool: Cell::new(Tool::Select),
            text_size: Cell::new(DEFAULT_TEXT_SIZE),
            colors: Cell::new([0, 0, 2, 1, 4, 4, 0, 4]),
            drag: RefCell::new(None),
            selected: RefCell::new(None),
            selbox: RefCell::new(None),
            edit: RefCell::new(None),
        };
        unsafe { msg_send![super(Self::alloc(mtm).set_ivars(ivars)), initWithFrame: frame] }
    }

    pub fn color_for(&self, tool: Tool) -> usize {
        self.ivars().colors.get()[tool as usize]
    }

    pub fn set_color(&self, index: usize) {
        let editing = self.ivars().edit.borrow().as_ref().filter(|e| is_free_text(&e.annot)).map(|e| (e.view.clone(), e.annot.clone()));
        let tool = if editing.is_some() { Tool::Text } else { self.ivars().tool.get() };
        let mut c = self.ivars().colors.get();
        c[tool as usize] = index;
        self.ivars().colors.set(c);
        if let Some((_, a)) = editing {
            unsafe { a.setFontColor(Some(&swatch(index, 1.0))) };
            self.sync_live();
            return;
        }
        let selected = self.ivars().selected.borrow().clone();
        if let Some((a, _)) = selected {
            let alpha = if kind(&a) == "Highlight" { 1.0 } else { 1.0 };
            let new = swatch(index, alpha);
            let old = unsafe { if is_free_text(&a) { a.fontColor().unwrap_or_else(NSColor::blackColor) } else { a.color() } };
            crate::pdfedit::apply_color(&a, &new);
            crate::pdfedit::record(self.ivars().tab.get(), Op::Color(a.clone(), old, new));
        }
    }

    pub fn text_size_now(&self) -> Option<f64> {
        if let Some(e) = self.ivars().edit.borrow().as_ref().filter(|e| is_free_text(&e.annot)) {
            return Some(font_size_of(&e.annot));
        }
        if let Some((a, _)) = self.ivars().selected.borrow().as_ref().filter(|(a, _)| is_free_text(a)) {
            return Some(font_size_of(a));
        }
        (self.ivars().tool.get() == Tool::Text).then(|| self.ivars().text_size.get())
    }

    fn screen_font(&self, size: f64) -> Retained<NSFont> {
        let scale = unsafe { self.scaleFactor() };
        let zoom = unsafe { self.documentView() }.map(|d| d.convertSize_toView(NSSize::new(1.0, 1.0), Some(self)).width).filter(|z| *z > 0.01).unwrap_or(1.0);
        NSFont::systemFontOfSize(size * scale / zoom)
    }

    pub fn set_text_size(&self, size: f64) {
        self.ivars().text_size.set(size);
        let editing = self.ivars().edit.borrow().as_ref().filter(|e| is_free_text(&e.annot)).map(|e| (e.view.clone(), e.annot.clone()));
        if let Some((tv, a)) = editing {
            unsafe { a.setFont(Some(&NSFont::systemFontOfSize(size))) };
            let font = self.screen_font(size);
            tv.setFont(Some(&font));
            match_pitch(&tv, &font);
            self.fit_edit();
            return;
        }
        let selected = self.ivars().selected.borrow().clone();
        let Some((a, page)) = selected.filter(|(a, _)| is_free_text(a)) else { return };
        let old = font_size_of(&a);
        if (old - size).abs() < 0.01 {
            return;
        }
        let before = unsafe { a.bounds() };
        let text = unsafe { a.contents() }.map(|c| c.to_string()).unwrap_or_default();
        let fit = text_size(&text, size, Some(wrap_limit(&a, &page)));
        let top = before.origin.y + before.size.height;
        let after = NSRect::new(NSPoint::new(before.origin.x, top - fit.height), fit);
        unsafe {
            a.setFont(Some(&NSFont::systemFontOfSize(size)));
            a.setBounds(after);
        }
        crate::pdfedit::record(self.ivars().tab.get(), Op::Font(a.clone(), (old, before), (size, after)));
        self.select(&a, &page);
    }

    pub fn set_tool(&self, tool: Tool) {
        self.commit_edit();
        self.ivars().tool.set(tool);
        if tool != Tool::Select {
            self.deselect();
        }
        if matches!(tool, Tool::Highlight | Tool::Underline | Tool::Strike) {
            self.apply_markup();
        }
        crate::pdfedit::sync_bar(self.ivars().tab.get());
    }

    fn page_point(&self, event: &NSEvent) -> Option<(Retained<PDFPage>, NSPoint)> {
        let p = self.convertPoint_fromView(event.locationInWindow(), None);
        let page = unsafe { self.pageForPoint_nearest(p, true) }?;
        let pp = unsafe { self.convertPoint_toPage(p, &page) };
        Some((page, pp))
    }

    fn point_on_page(&self, event: &NSEvent, page: &PDFPage) -> NSPoint {
        let p = self.convertPoint_fromView(event.locationInWindow(), None);
        unsafe { self.convertPoint_toPage(p, page) }
    }

    fn point_on_drag_page(&self, event: &NSEvent) -> Option<NSPoint> {
        let page = self.ivars().drag.borrow().as_ref()?.page.clone();
        Some(self.point_on_page(event, &page))
    }

    fn view_rect(&self, a: &PDFAnnotation, page: &PDFPage) -> NSRect {
        unsafe { self.convertRect_fromPage(visible_rect(a), page) }
    }

    fn select_down(&self, event: &NSEvent, page: &PDFPage, pp: NSPoint) {
        if let Some((a, sp)) = self.knob_hit(event) {
            self.start_resize(event, &a, &sp);
            return;
        }
        let hit = unsafe { page.annotationAtPoint(pp) };
        let Some(a) = hit else {
            self.deselect();
            unsafe { msg_send![super(self), mouseDown: event] }
            return;
        };
        let k = kind(&a);
        if k == "Widget" {
            self.deselect();
            crate::pdfedit::mark_dirty(self.ivars().tab.get());
            unsafe { msg_send![super(self), mouseDown: event] }
            return;
        }
        if !movable(&a) {
            if removable(&a) && k != "Link" {
                self.select(&a, page);
            } else {
                self.deselect();
            }
            unsafe { msg_send![super(self), mouseDown: event] }
            return;
        }
        if event.clickCount() == 2 && (is_free_text(&a) || is_note(&a)) {
            self.begin_edit(&a, page, false);
            return;
        }
        self.select(&a, page);
        let r = self.view_rect(&a, page);
        let v = self.convertPoint_fromView(event.locationInWindow(), None);
        let corner = NSPoint::new(r.origin.x + r.size.width + SEL_GAP, if self.isFlipped() { r.origin.y + r.size.height + SEL_GAP } else { r.origin.y - SEL_GAP });
        let near = (v.x - corner.x).abs() < 10.0 && (v.y - corner.y).abs() < 10.0 && !is_note(&a);
        *self.ivars().drag.borrow_mut() = Some(Drag {
            kind: if near { DragKind::Resize } else { DragKind::Move },
            annot: a.clone(),
            page: page.retain(),
            start: pp,
            orig: unsafe { a.bounds() },
            points: Vec::new(),
            moved: false,
            font: font_size_of(&a),
        });
    }

    fn knob_hit(&self, event: &NSEvent) -> Option<(Retained<PDFAnnotation>, Retained<PDFPage>)> {
        let (a, page) = self.ivars().selected.borrow().clone()?;
        if !movable(&a) || is_note(&a) {
            return None;
        }
        let r = self.view_rect(&a, &page);
        let v = self.convertPoint_fromView(event.locationInWindow(), None);
        let corner = NSPoint::new(r.origin.x + r.size.width + SEL_GAP, if self.isFlipped() { r.origin.y + r.size.height + SEL_GAP } else { r.origin.y - SEL_GAP });
        ((v.x - corner.x).abs() < 9.0 && (v.y - corner.y).abs() < 9.0).then_some((a, page))
    }

    pub fn knob_point(&self) -> Option<NSPoint> {
        let (a, page) = self.ivars().selected.borrow().clone()?;
        let r = self.view_rect(&a, &page);
        let corner = NSPoint::new(r.origin.x + r.size.width + SEL_GAP, if self.isFlipped() { r.origin.y + r.size.height + SEL_GAP } else { r.origin.y - SEL_GAP });
        Some(self.convertPoint_toView(corner, None))
    }

    fn start_resize(&self, event: &NSEvent, a: &PDFAnnotation, page: &PDFPage) {
        *self.ivars().drag.borrow_mut() = Some(Drag {
            kind: DragKind::Resize,
            annot: a.retain(),
            page: page.retain(),
            start: self.point_on_page(event, page),
            orig: unsafe { a.bounds() },
            points: Vec::new(),
            moved: false,
            font: font_size_of(a),
        });
    }

    pub fn select(&self, a: &PDFAnnotation, page: &PDFPage) {
        *self.ivars().selected.borrow_mut() = Some((a.retain(), page.retain()));
        self.refresh_selbox(None);
        crate::pdfedit::sync_bar(self.ivars().tab.get());
    }

    pub fn deselect(&self) {
        let had = self.ivars().selected.borrow_mut().take().is_some();
        if had {
            self.refresh_selbox(None);
            crate::pdfedit::sync_bar(self.ivars().tab.get());
        }
    }

    pub fn delete_selected(&self) {
        let Some((a, page)) = self.ivars().selected.borrow_mut().take() else { return };
        unsafe { page.removeAnnotation(&a) };
        crate::pdfedit::record(self.ivars().tab.get(), Op::Remove(page, a));
        self.refresh_selbox(None);
    }

    pub fn refresh_selbox(&self, preview: Option<NSRect>) {
        let selected = self.ivars().selected.borrow().clone();
        let Some(doc_view) = (unsafe { self.documentView() }) else { return };
        let Some((a, page)) = selected.filter(|(a, p)| unsafe { a.page() }.is_some_and(|ap| std::ptr::eq(&*ap, &**p))) else {
            if let Some(b) = self.ivars().selbox.borrow_mut().take() {
                b.removeFromSuperview();
            }
            return;
        };
        let bounds = preview.unwrap_or_else(|| visible_rect(&a));
        let r = unsafe { self.convertRect_fromPage(bounds, &page) };
        let r = doc_view.convertRect_fromView(r, Some(self));
        let m = SEL_GAP + KNOB;
        let r = NSRect::new(NSPoint::new(r.origin.x - m, r.origin.y - m), NSSize::new(r.size.width + m * 2.0, r.size.height + m * 2.0));
        let mtm = self.mtm();
        let mut slot = self.ivars().selbox.borrow_mut();
        let b = slot.get_or_insert_with(|| SelBox::new(mtm));
        b.ivars().handle.set(movable(&a) && !is_note(&a));
        b.setFrame(r);
        let attached = unsafe { b.superview() }.is_some_and(|s| std::ptr::eq(&*s, &*doc_view));
        if !attached {
            doc_view.addSubview(&**b);
        }
        b.setNeedsDisplay(true);
    }

    pub fn apply_markup(&self) {
        let tool = self.ivars().tool.get();
        if !matches!(tool, Tool::Highlight | Tool::Underline | Tool::Strike) {
            return;
        }
        let Some(sel) = (unsafe { self.currentSelection() }) else { return };
        let tab = self.ivars().tab.get();
        let base = swatch(self.color_for(tool), 1.0);
        let color = if tool == Tool::Highlight { base.blendedColorWithFraction_ofColor(0.35, &NSColor::whiteColor()).unwrap_or(base) } else { base };
        let mut added = Vec::new();
        unsafe {
            for line in sel.selectionsByLine().to_vec() {
                for page in line.pages().to_vec() {
                    let r = line.boundsForPage(&page);
                    if r.size.width < 1.0 || r.size.height < 1.0 {
                        continue;
                    }
                    let a = markup(r, tool, &color);
                    page.addAnnotation(&a);
                    added.push((page.clone(), a));
                }
            }
            self.clearSelection();
        }
        if !added.is_empty() {
            crate::pdfedit::record(tab, Op::Group(added.into_iter().map(|(p, a)| Op::Add(p, a)).collect()));
        }
    }

    pub fn begin_edit(&self, a: &PDFAnnotation, page: &PDFPage, fresh: bool) {
        self.commit_edit();
        self.deselect();
        let Some(doc_view) = (unsafe { self.documentView() }) else { return };
        let mtm = self.mtm();
        let scale = unsafe { self.scaleFactor() };
        let note = is_note(a);
        let r = self.view_rect(a, page);
        let r = doc_view.convertRect_fromView(r, Some(self));
        let k = 1.0 / doc_view.convertSize_toView(NSSize::new(1.0, 1.0), Some(self)).width.max(0.01);
        let frame = if note {
            let (w, h, gap) = (240.0 * k, 110.0 * k, 6.0 * k);
            let vis = doc_view.visibleRect();
            let right = r.origin.x + r.size.width + gap;
            let x = if right + w <= vis.origin.x + vis.size.width { right } else { (r.origin.x - gap - w).max(vis.origin.x) };
            let y = r.origin.y.min(vis.origin.y + vis.size.height - h).max(vis.origin.y);
            NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
        } else {
            NSRect::new(
                NSPoint::new(r.origin.x - EDIT_PAD.0, r.origin.y - EDIT_PAD.1),
                NSSize::new(r.size.width.max(24.0 * scale) + EDIT_PAD.0 * 2.0, r.size.height + EDIT_PAD.1 * 2.0),
            )
        };
        let tv = NSTextView::initWithFrame(NSTextView::alloc(mtm), frame);
        let text = unsafe { a.contents() }.map(|c| c.to_string()).unwrap_or_default();
        tv.setString(&ns(&text));
        tv.setRichText(false);
        tv.setAllowsUndo(true);
        let font = if note { NSFont::systemFontOfSize(13.0 * k) } else { self.screen_font(font_size_of(a)) };
        tv.setFont(Some(&font));
        let color = if note { NSColor::labelColor() } else { NSColor::clearColor() };
        tv.setTextColor(Some(&color));
        tv.setInsertionPointColor(Some(&accent()));
        if let Some(light) = objc2_app_kit::NSAppearance::appearanceNamed(unsafe { objc2_app_kit::NSAppearanceNameAqua }) {
            use objc2_app_kit::NSAppearanceCustomization;
            tv.setAppearance(Some(&light));
        }
        if note {
            tv.setBackgroundColor(&NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 0.98, 0.86, 1.0));
            tv.setTextContainerInset(NSSize::new(8.0 * k, 8.0 * k));
        } else {
            tv.setDrawsBackground(false);
            tv.setTextContainerInset(NSSize::new(EDIT_PAD.0, EDIT_PAD.1));
            match_pitch(&tv, &font);
            if let Some(c) = unsafe { tv.textContainer() } {
                c.setLineFragmentPadding(0.0);
                c.setWidthTracksTextView(false);
                c.setContainerSize(NSSize::new(1.0e6, 1.0e6));
            }
        }
        tv.setWantsLayer(true);
        if let Some(layer) = tv.layer() {
            layer.setBorderWidth(if note { k } else { 1.0 });
            layer.setBorderColor(Some(&accent().CGColor()));
            layer.setCornerRadius(if note { 6.0 * k } else { 4.0 });
        }
        tv.setVerticallyResizable(note);
        tv.setHorizontallyResizable(false);
        let delegate = TextDelegate::new(self.ivars().tab.get(), mtm);
        tv.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        doc_view.addSubview(&tv);
        if let Some(w) = self.window() {
            w.makeFirstResponder(Some(&tv));
        }
        let end = tv.string().length();
        tv.setSelectedRange(objc2_foundation::NSRange::new(end, 0));
        *self.ivars().edit.borrow_mut() = Some(TextEdit { view: tv, annot: a.retain(), page: page.retain(), fresh, before: (text, unsafe { a.bounds() }), _delegate: delegate });
        self.fit_edit();
        crate::pdfedit::sync_bar(self.ivars().tab.get());
    }

    fn live_bounds(&self, tv: &NSTextView, a: &PDFAnnotation, page: &PDFPage, text: &str) -> NSRect {
        let pt = font_size_of(a);
        let size = text_size(text, pt, Some(wrap_limit(a, page)));
        let f = tv.frame();
        let inner = NSRect::new(NSPoint::new(f.origin.x + EDIT_PAD.0, f.origin.y + EDIT_PAD.1), NSSize::new(f.size.width - EDIT_PAD.0 * 2.0, f.size.height - EDIT_PAD.1 * 2.0));
        let fallback = unsafe { a.bounds() };
        let shown = unsafe { self.documentView() }.map(|d| unsafe { self.convertRect_toPage(d.convertRect_toView(inner, Some(self)), page) });
        let (left, top) = shown.map_or((fallback.origin.x, fallback.origin.y + fallback.size.height), |r| (r.origin.x - 1.85, r.origin.y + r.size.height + 2.86 + pt * 0.08));
        NSRect::new(NSPoint::new(left, top - size.height), size)
    }

    fn sync_live(&self) {
        let Some((tv, a, page)) = self.ivars().edit.borrow().as_ref().filter(|e| is_free_text(&e.annot)).map(|e| (e.view.clone(), e.annot.clone(), e.page.clone())) else { return };
        let text = tv.string().to_string();
        let bounds = self.live_bounds(&tv, &a, &page, &text);
        unsafe {
            a.setContents(Some(&ns(&text)));
            a.setBounds(bounds);
            self.annotationsChangedOnPage(&page);
        }
    }

    pub fn fit_edit(&self) {
        let Some((tv, a, page)) = self.ivars().edit.borrow().as_ref().filter(|e| !is_note(&e.annot)).map(|e| (e.view.clone(), e.annot.clone(), e.page.clone())) else { return };
        let Some(doc_view) = (unsafe { self.documentView() }) else { return };
        let zoom = doc_view.convertSize_toView(NSSize::new(1.0, 1.0), Some(self)).width.max(0.01);
        let k = unsafe { self.scaleFactor() } / zoom;
        let pt = font_size_of(&a);
        let text = tv.string().to_string();
        let lim = wrap_limit(&a, &page);
        let natural = measure(&text, pt, None).0;
        let wrapped = natural > lim;
        let (w, h) = measure(&text, pt, Some(lim));
        if let Some(c) = unsafe { tv.textContainer() } {
            let width = if wrapped { lim * k } else { 1.0e6 };
            if (c.containerSize().width - width).abs() > 0.5 {
                c.setContainerSize(NSSize::new(width, 1.0e6));
            }
        }
        let shown = if wrapped { lim } else { w.max(pt * 2.0) };
        let size = NSSize::new((shown * k).ceil() + EDIT_PAD.0 * 2.0 - 2.0, (h * k).ceil() + EDIT_PAD.1 * 2.0);
        let f = tv.frame();
        let y = if doc_view.isFlipped() { f.origin.y } else { f.origin.y + f.size.height - size.height };
        let next = NSRect::new(NSPoint::new(f.origin.x, y), size);
        if next != f {
            tv.setFrame(next);
        }
        self.sync_live();
    }

    pub fn commit_edit(&self) {
        let Some(e) = self.ivars().edit.borrow_mut().take() else { return };
        let text = e.view.string().to_string();
        let note = is_note(&e.annot);
        let bounds = if note { e.before.1 } else { self.live_bounds(&e.view, &e.annot, &e.page, &text) };
        e.view.removeFromSuperview();
        let tab = self.ivars().tab.get();
        if text.trim().is_empty() && (e.fresh || !note) {
            unsafe { e.page.removeAnnotation(&e.annot) };
            if !e.fresh {
                crate::pdfedit::record(tab, Op::Remove(e.page.clone(), e.annot.clone()));
            }
        } else {
            unsafe {
                e.annot.setContents(Some(&ns(&text)));
                e.annot.setBounds(bounds);
            }
            if e.fresh {
                crate::pdfedit::record(tab, Op::Add(e.page.clone(), e.annot.clone()));
            } else if text != e.before.0 || bounds != e.before.1 {
                crate::pdfedit::record(tab, Op::Text(e.annot.clone(), e.before.clone(), (text, bounds)));
            }
            self.select(&e.annot, &e.page);
        }
        if let Some(w) = self.window() {
            w.makeFirstResponder(Some(self));
        }
        crate::pdfedit::sync_bar(tab);
    }
}

pub struct SelIvars {
    handle: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasPdfSelBox"]
    #[ivars = SelIvars]
    pub struct SelBox;

    impl SelBox {
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _p: NSPoint) -> *mut NSView {
            std::ptr::null_mut()
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let b = self.bounds();
            let r = NSRect::new(NSPoint::new(KNOB, KNOB), NSSize::new(b.size.width - KNOB * 2.0, b.size.height - KNOB * 2.0));
            let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, 4.0, 4.0);
            path.setLineWidth(1.0);
            accent().setStroke();
            path.stroke();
            if self.ivars().handle.get() {
                let cy = if self.isFlipped() { r.origin.y + r.size.height } else { r.origin.y };
                let cx = r.origin.x + r.size.width;
                let k = NSRect::new(NSPoint::new(cx - KNOB / 2.0, cy - KNOB / 2.0), NSSize::new(KNOB, KNOB));
                let knob = NSBezierPath::bezierPathWithOvalInRect(k);
                NSColor::whiteColor().setFill();
                knob.fill();
                accent().setStroke();
                knob.setLineWidth(1.0);
                knob.stroke();
            }
        }
    }
);

impl SelBox {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        unsafe { msg_send![super(Self::alloc(mtm).set_ivars(SelIvars { handle: Cell::new(true) })), initWithFrame: NSRect::ZERO] }
    }
}

pub struct TextIvars {
    tab: Cell<Id>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasPdfTextDelegate"]
    #[ivars = TextIvars]
    pub struct TextDelegate;

    unsafe impl NSObjectProtocol for TextDelegate {}
    unsafe impl NSTextDelegate for TextDelegate {
        #[unsafe(method(textDidChange:))]
        fn text_did_change(&self, _n: &objc2_foundation::NSNotification) {
            if let Some(c) = crate::pdfedit::canvas(self.ivars().tab.get()) {
                c.fit_edit();
            }
        }
    }

    unsafe impl NSTextViewDelegate for TextDelegate {

        #[unsafe(method(textView:doCommandBySelector:))]
        fn do_command(&self, _tv: &NSTextView, command: Sel) -> bool {
            let mtm = self.mtm();
            let cmd = objc2_app_kit::NSApplication::sharedApplication(mtm)
                .currentEvent()
                .is_some_and(|e| e.modifierFlags().contains(NSEventModifierFlags::Command));
            let done = command == sel!(cancelOperation:) || (command == sel!(insertNewline:) && cmd);
            if done {
                let tab = self.ivars().tab.get();
                if let Some(c) = crate::pdfedit::canvas(tab) {
                    c.commit_edit();
                }
            }
            done
        }
    }
);

impl TextDelegate {
    fn new(tab: Id, mtm: MainThreadMarker) -> Retained<Self> {
        unsafe { msg_send![super(Self::alloc(mtm).set_ivars(TextIvars { tab: Cell::new(tab) })), init] }
    }
}

pub struct RootIvars {
    pub tab: Cell<Id>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasPdfEditorRoot"]
    #[ivars = RootIvars]
    pub struct EditorRoot;

    impl EditorRoot {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key(&self, event: &NSEvent) -> bool {
            let mods = event.modifierFlags() & NSEventModifierFlags::DeviceIndependentFlagsMask;
            let key = event.charactersIgnoringModifiers().map(|s| s.to_string().to_lowercase()).unwrap_or_default();
            let visible = self.window().is_some() && !self.isHiddenOrHasHiddenAncestor();
            if visible && mods == NSEventModifierFlags::Command && key == "s" {
                let tab = self.ivars().tab.get();
                dispatch(Event::Async(Box::new(move |app| crate::pdfedit::save(app, tab, false))));
                true
            } else {
                unsafe { msg_send![super(self), performKeyEquivalent: event] }
            }
        }

        #[unsafe(method(undo:))]
        fn undo(&self, _sender: Option<&AnyObject>) {
            crate::pdfedit::undo(self.ivars().tab.get(), true);
        }

        #[unsafe(method(redo:))]
        fn redo(&self, _sender: Option<&AnyObject>) {
            crate::pdfedit::undo(self.ivars().tab.get(), false);
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, item: &objc2_app_kit::NSMenuItem) -> bool {
            let action = item.action();
            let tab = self.ivars().tab.get();
            match action {
                Some(a) if a == sel!(undo:) => crate::pdfedit::can_undo(tab, true),
                Some(a) if a == sel!(redo:) => crate::pdfedit::can_undo(tab, false),
                _ => true,
            }
        }
    }
);

impl EditorRoot {
    pub fn new(tab: Id, mtm: MainThreadMarker) -> Retained<Self> {
        let v: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(RootIvars { tab: Cell::new(tab) })), initWithFrame: NSRect::ZERO] };
        v.setWantsLayer(true);
        if let Some(l) = v.layer() {
            l.setCornerRadius(8.0);
            l.setMasksToBounds(true);
        }
        v
    }
}

pub struct TargetIvars {
    tab: Cell<Id>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasPdfTarget"]
    #[ivars = TargetIvars]
    pub struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(pdfAction:))]
        fn action(&self, sender: &objc2_app_kit::NSControl) {
            let tab = self.ivars().tab.get();
            let tag = sender.tag();
            dispatch(Event::Async(Box::new(move |app| crate::pdfedit::action(app, tab, tag))));
        }
    }
);

impl Target {
    pub fn new(tab: Id, mtm: MainThreadMarker) -> Retained<Self> {
        unsafe { msg_send![super(Self::alloc(mtm).set_ivars(TargetIvars { tab: Cell::new(tab) })), init] }
    }
}

pub fn symbol(name: &str, tip: &str, size: f64) -> Retained<NSImage> {
    let config = NSImageSymbolConfiguration::configurationWithPointSize_weight(size, unsafe { NSFontWeightMedium });
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(name), Some(&ns(tip)))
        .and_then(|i| i.imageWithSymbolConfiguration(&config))
        .unwrap_or_else(NSImage::new)
}

pub fn icon_button(name: &str, tip: &str, tag: isize, target: &Target, mtm: MainThreadMarker) -> Retained<NSButton> {
    let b = unsafe { NSButton::buttonWithImage_target_action(&symbol(name, tip, 13.0), Some(target as &AnyObject), Some(sel!(pdfAction:)), mtm) };
    b.setBordered(false);
    b.setTag(tag);
    b.setToolTip(Some(&ns(tip)));
    b.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    b.setRefusesFirstResponder(true);
    b.setWantsLayer(true);
    if let Some(l) = b.layer() {
        l.setCornerRadius(6.0);
    }
    b
}

pub fn text_button(title: &str, tag: isize, primary: bool, target: &Target, mtm: MainThreadMarker) -> Retained<NSButton> {
    let b = unsafe { NSButton::buttonWithTitle_target_action(&ns(title), Some(target as &AnyObject), Some(sel!(pdfAction:)), mtm) };
    b.setBordered(false);
    b.setTag(tag);
    b.setRefusesFirstResponder(true);
    b.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe { if primary { NSFontWeightSemibold } else { NSFontWeightMedium } })));
    b.setWantsLayer(true);
    if let Some(l) = b.layer() {
        l.setCornerRadius(6.0);
        if primary {
            l.setBackgroundColor(Some(&accent().CGColor()));
        }
    }
    let color = if primary { NSColor::whiteColor() } else { NSColor::labelColor() };
    b.setContentTintColor(Some(&color));
    set_title_color(&b, title, &color);
    b
}

pub fn set_title_color(b: &NSButton, title: &str, color: &NSColor) {
    let font = b.font().unwrap_or_else(|| NSFont::systemFontOfSize(12.0));
    let keys = [unsafe { objc2_app_kit::NSForegroundColorAttributeName }, unsafe { objc2_app_kit::NSFontAttributeName }];
    let vals: [&AnyObject; 2] = [color.as_ref(), font.as_ref()];
    let dict = objc2_foundation::NSDictionary::from_slices(&keys, &vals);
    let s = unsafe { objc2_foundation::NSAttributedString::initWithString_attributes(objc2_foundation::NSAttributedString::alloc(), &ns(title), Some(&dict)) };
    b.setAttributedTitle(&s);
}

pub struct SwatchIvars {
    pub value: Cell<usize>,
    pub sizes: Cell<bool>,
    tab: Cell<Id>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasPdfSwatch"]
    #[ivars = SwatchIvars]
    pub struct Swatch;

    impl Swatch {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            use objc2_app_kit::NSStringDrawing;
            let b = self.bounds();
            let chevron_x = b.size.width - 12.0;
            if self.ivars().sizes.get() {
                let keys = [unsafe { objc2_app_kit::NSFontAttributeName }, unsafe { objc2_app_kit::NSForegroundColorAttributeName }];
                let font = NSFont::monospacedDigitSystemFontOfSize_weight(12.0, unsafe { NSFontWeightMedium });
                let color = NSColor::labelColor();
                let vals: [&AnyObject; 2] = [font.as_ref(), color.as_ref()];
                let attrs = objc2_foundation::NSDictionary::from_slices(&keys, &vals);
                let text = ns(&format!("{} pt", self.ivars().value.get()));
                let size = unsafe { text.sizeWithAttributes(Some(&attrs)) };
                unsafe { text.drawAtPoint_withAttributes(NSPoint::new(8.0, ((b.size.height - size.height) / 2.0).round()), Some(&attrs)) };
            } else {
                let d = 14.0;
                let cy = (b.size.height - d) / 2.0;
                let ring = NSBezierPath::bezierPathWithOvalInRect(NSRect::new(NSPoint::new(5.0, cy - 3.0), NSSize::new(d + 6.0, d + 6.0)));
                ring.setLineWidth(1.2);
                NSColor::secondaryLabelColor().setStroke();
                ring.stroke();
                swatch(self.ivars().value.get(), 1.0).setFill();
                NSBezierPath::bezierPathWithOvalInRect(NSRect::new(NSPoint::new(8.0, cy), NSSize::new(d, d))).fill();
            }
            let cy = b.size.height / 2.0;
            let flip = if self.isFlipped() { 1.0 } else { -1.0 };
            let path = NSBezierPath::bezierPath();
            path.moveToPoint(NSPoint::new(chevron_x, cy - 1.5 * flip));
            path.lineToPoint(NSPoint::new(chevron_x + 3.5, cy + 2.0 * flip));
            path.lineToPoint(NSPoint::new(chevron_x + 7.0, cy - 1.5 * flip));
            path.setLineWidth(1.4);
            NSColor::secondaryLabelColor().setStroke();
            path.stroke();
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            let menu = objc2_app_kit::NSMenu::new(self.mtm());
            if self.ivars().sizes.get() {
                for size in TEXT_SIZES {
                    let item = unsafe { objc2_app_kit::NSMenuItem::initWithTitle_action_keyEquivalent(objc2_app_kit::NSMenuItem::alloc(self.mtm()), &ns(&format!("{size} pt")), Some(sel!(pick:)), &ns("")) };
                    item.setTag(100 + size as isize);
                    unsafe { item.setTarget(Some(self)) };
                    item.setState(if size == self.ivars().value.get() { objc2_app_kit::NSControlStateValueOn } else { objc2_app_kit::NSControlStateValueOff });
                    menu.addItem(&item);
                }
            } else {
                for (i, name) in SWATCH_NAMES.iter().enumerate() {
                    let item = unsafe { objc2_app_kit::NSMenuItem::initWithTitle_action_keyEquivalent(objc2_app_kit::NSMenuItem::alloc(self.mtm()), &ns(name), Some(sel!(pick:)), &ns("")) };
                    item.setTag(10 + i as isize);
                    unsafe { item.setTarget(Some(self)) };
                    let config = NSImageSymbolConfiguration::configurationWithPaletteColors(&objc2_foundation::NSArray::from_retained_slice(&[swatch(i, 1.0)]));
                    if let Some(img) = NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns("circle.fill"), Some(&ns(name))).and_then(|im| im.imageWithSymbolConfiguration(&config)) {
                        item.setImage(Some(&img));
                    }
                    item.setState(if i == self.ivars().value.get() { objc2_app_kit::NSControlStateValueOn } else { objc2_app_kit::NSControlStateValueOff });
                    menu.addItem(&item);
                }
            }
            let below = if self.isFlipped() { self.bounds().size.height + 4.0 } else { -4.0 };
            menu.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(0.0, below), Some(self));
        }

        #[unsafe(method(pick:))]
        fn pick(&self, sender: &objc2_app_kit::NSMenuItem) {
            let (tab, tag) = (self.ivars().tab.get(), sender.tag());
            dispatch(Event::Async(Box::new(move |app| crate::pdfedit::action(app, tab, tag))));
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }
    }
);

impl Swatch {
    pub fn new(tab: Id, sizes: bool, mtm: MainThreadMarker) -> Retained<Self> {
        let ivars = SwatchIvars { value: Cell::new(if sizes { DEFAULT_TEXT_SIZE as usize } else { 0 }), sizes: Cell::new(sizes), tab: Cell::new(tab) };
        let v: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(ivars)), initWithFrame: NSRect::ZERO] };
        v.setToolTip(Some(&ns(if sizes { "Text size" } else { "Color" })));
        v
    }
}
