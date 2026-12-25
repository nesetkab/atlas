use super::view::{self, Target};
use crate::util::ns;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSButton, NSColor, NSFont, NSImageScaling, NSScrollView, NSTextAlignment, NSTextField, NSView};
use objc2_foundation::{NSObject, NSPoint, NSRect, NSSize};
use objc2_pdf_kit::{PDFDisplayBox, PDFDocument, PDFPage};

pub const PAGE: isize = 1000;
const W: f64 = 96.0;
const H: f64 = 124.0;
const GAP: f64 = 34.0;
const TOP: f64 = 14.0;
const CHUNK: usize = 12;

define_class!(
    #[unsafe(super(NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasPdfThumbs"]
    pub struct StripView;

    impl StripView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

pub struct Strip {
    pub scroll: Retained<NSScrollView>,
    content: Retained<StripView>,
    pages: Vec<Retained<NSButton>>,
    labels: Vec<Retained<NSTextField>>,
    current: usize,
    pub filled: usize,
}

pub fn build(bg: &NSColor, mtm: MainThreadMarker) -> Strip {
    let scroll = NSScrollView::new(mtm);
    let content: Retained<StripView> = unsafe { msg_send![StripView::alloc(mtm), initWithFrame: NSRect::ZERO] };
    scroll.setDocumentView(Some(&content));
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setBackgroundColor(bg);
    Strip { scroll, content, pages: Vec::new(), labels: Vec::new(), current: usize::MAX, filled: 0 }
}

pub fn set_background(s: &Strip, bg: &NSColor) {
    s.scroll.setBackgroundColor(bg);
}

pub fn reload(s: &mut Strip, doc: &PDFDocument, target: &Target, mtm: MainThreadMarker) {
    for b in s.pages.drain(..) {
        b.removeFromSuperview();
    }
    for l in s.labels.drain(..) {
        l.removeFromSuperview();
    }
    let n = unsafe { doc.pageCount() };
    for i in 0..n {
        let b = unsafe { NSButton::buttonWithTitle_target_action(&ns(""), Some(target as &AnyObject), Some(sel!(pdfAction:)), mtm) };
        b.setBordered(false);
        b.setTag(PAGE + i as isize);
        b.setRefusesFirstResponder(true);
        b.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        b.setWantsLayer(true);
        if let Some(l) = b.layer() {
            l.setBackgroundColor(Some(&NSColor::whiteColor().CGColor()));
            l.setCornerRadius(2.0);
            l.setBorderWidth(1.0);
            l.setBorderColor(Some(&edge()));
        }
        b.setToolTip(Some(&ns(&format!("Page {}", i + 1))));
        let label = NSTextField::labelWithString(&ns(&(i + 1).to_string()), mtm);
        label.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        label.setTextColor(Some(&NSColor::secondaryLabelColor()));
        label.setAlignment(NSTextAlignment::Center);
        s.content.addSubview(&b);
        s.content.addSubview(&label);
        s.pages.push(b);
        s.labels.push(label);
    }
    s.current = usize::MAX;
    s.filled = 0;
    layout(s, doc);
}

fn fit(page: &PDFPage) -> NSSize {
    let r = unsafe { page.boundsForBox(PDFDisplayBox::CropBox) };
    let (mut w, mut h) = (r.size.width.max(1.0), r.size.height.max(1.0));
    if unsafe { page.rotation() } % 180 != 0 {
        std::mem::swap(&mut w, &mut h);
    }
    let k = (W / w).min(H / h);
    NSSize::new((w * k).round(), (h * k).round())
}

pub fn layout(s: &Strip, doc: &PDFDocument) {
    let width = s.scroll.contentSize().width;
    let mut y = TOP;
    for (i, (b, l)) in s.pages.iter().zip(&s.labels).enumerate() {
        let Some(page) = (unsafe { doc.pageAtIndex(i) }) else { continue };
        let size = fit(&page);
        b.setFrame(NSRect::new(NSPoint::new(((width - size.width) / 2.0).round(), y), size));
        l.setFrame(NSRect::new(NSPoint::new(0.0, y + size.height + 6.0), NSSize::new(width, 16.0)));
        y += size.height + GAP;
    }
    s.content.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(width, y)));
}

pub fn render(s: &Strip, doc: &PDFDocument, index: usize) {
    let (Some(b), Some(page)) = (s.pages.get(index), unsafe { doc.pageAtIndex(index) }) else { return };
    let size = fit(&page);
    let image = unsafe { page.thumbnailOfSize_forBox(NSSize::new(size.width * 2.0, size.height * 2.0), PDFDisplayBox::CropBox) };
    image.setSize(size);
    b.setImage(Some(&image));
}

pub fn fill_more(s: &mut Strip, doc: &PDFDocument) -> bool {
    let end = (s.filled + CHUNK).min(s.pages.len());
    for i in s.filled..end {
        render(s, doc, i);
    }
    s.filled = end;
    end < s.pages.len()
}

fn edge() -> Retained<objc2_core_graphics::CGColor> {
    NSColor::colorWithWhite_alpha(0.0, 0.14).CGColor()
}

pub fn select(s: &mut Strip, index: usize) {
    if s.current == index {
        return;
    }
    for (i, b) in s.pages.iter().enumerate() {
        if let Some(l) = b.layer() {
            let on = i == index;
            l.setBorderWidth(if on { 3.0 } else { 1.0 });
            l.setBorderColor(Some(&*if on { view::accent().CGColor() } else { edge() }));
        }
    }
    for (i, l) in s.labels.iter().enumerate() {
        l.setTextColor(Some(&*if i == index { view::accent() } else { NSColor::secondaryLabelColor() }));
    }
    s.current = index;
    if let Some(b) = s.pages.get(index) {
        let f = b.frame();
        s.content.scrollRectToVisible(NSRect::new(NSPoint::new(0.0, f.origin.y - TOP), NSSize::new(f.size.width, f.size.height + GAP + TOP)));
    }
}
