use crate::app::{dispatch, App, Event};
use crate::hud::{raise, HudView, Style};
use crate::state::Id;
use crate::util::ns;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBezelStyle, NSButton, NSColor, NSControlSize, NSFont, NSFontWeightMedium, NSFontWeightSemibold, NSImage, NSImageSymbolConfiguration, NSImageView,
    NSLineBreakMode, NSTextField,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
use std::cell::RefCell;
use std::collections::HashMap;

const WIDTH: f64 = 336.0;
const PAD: f64 = 14.0;
const SLOTS: isize = 8;

type Callback = Box<dyn FnOnce(&mut App, Option<usize>)>;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasPromptTarget"]
    pub struct PromptTarget;

    unsafe impl NSObjectProtocol for PromptTarget {}

    impl PromptTarget {
        #[unsafe(method(promptChoose:))]
        fn choose(&self, sender: &NSButton) {
            let tag = sender.tag();
            let (win, idx) = ((tag / SLOTS) as Id, (tag % SLOTS) as usize);
            dispatch(Event::Async(Box::new(move |app| finish(app, win, Some(idx)))));
        }
    }
);

struct Prompt {
    view: Retained<HudView>,
    tab: Id,
    key: String,
    callback: Option<Callback>,
}

thread_local! {
    static PROMPTS: RefCell<HashMap<Id, Prompt>> = RefCell::new(HashMap::new());
    static TARGET: RefCell<Option<Retained<PromptTarget>>> = const { RefCell::new(None) };
}

fn target(mtm: MainThreadMarker) -> Retained<PromptTarget> {
    TARGET.with(|t| t.borrow_mut().get_or_insert_with(|| unsafe { msg_send![PromptTarget::alloc(mtm), init] }).clone())
}

pub struct Spec<'a> {
    pub key: String,
    pub symbol: &'a str,
    pub title: &'a str,
    pub detail: &'a str,
    pub buttons: &'a [&'a str],
}

pub fn is_showing(key: &str) -> bool {
    PROMPTS.with(|p| p.borrow().values().any(|x| x.key == key))
}

pub fn show(app: &mut App, win: Id, tab: Id, spec: Spec, on: impl FnOnce(&mut App, Option<usize>) + 'static) {
    prune(app);
    finish(app, win, None);
    let mtm = app.mtm;
    let view = HudView::new(Style::Panel, mtm);
    let icon_size = 20.0;
    let text_x = PAD + icon_size + 10.0;
    let text_w = WIDTH - text_x - PAD;
    if let Some(img) = NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(spec.symbol), None) {
        let config = NSImageSymbolConfiguration::configurationWithPointSize_weight(15.0, unsafe { NSFontWeightMedium });
        let img = img.imageWithSymbolConfiguration(&config).unwrap_or(img);
        let iv = NSImageView::imageViewWithImage(&img, mtm);
        iv.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        iv.setFrame(NSRect::new(NSPoint::new(PAD, PAD - 1.0), NSSize::new(icon_size, icon_size)));
        view.addSubview(&iv);
    }
    let title = NSTextField::wrappingLabelWithString(&ns(spec.title), mtm);
    title.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe { NSFontWeightSemibold })));
    title.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
    title.setMaximumNumberOfLines(2);
    let th = title.sizeThatFits(NSSize::new(text_w, 100.0)).height.ceil().max(17.0);
    title.setFrame(NSRect::new(NSPoint::new(text_x, PAD), NSSize::new(text_w, th)));
    view.addSubview(&title);
    let mut y = PAD + th + 2.0;
    if !spec.detail.is_empty() {
        let detail = NSTextField::wrappingLabelWithString(&ns(spec.detail), mtm);
        detail.setFont(Some(&NSFont::systemFontOfSize(11.5)));
        detail.setTextColor(Some(&NSColor::secondaryLabelColor()));
        detail.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
        detail.setMaximumNumberOfLines(3);
        let h = detail.sizeThatFits(NSSize::new(text_w, 200.0)).height.ceil();
        detail.setFrame(NSRect::new(NSPoint::new(text_x, y), NSSize::new(text_w, h)));
        view.addSubview(&detail);
        y += h;
    }
    y += 12.0;
    let t = target(mtm);
    let mut x = WIDTH - PAD;
    let bh = 24.0;
    for (i, name) in spec.buttons.iter().enumerate() {
        let b = unsafe { NSButton::buttonWithTitle_target_action(&ns(name), Some(&t as &AnyObject), Some(sel!(promptChoose:)), mtm) };
        b.setBezelStyle(NSBezelStyle::Push);
        b.setControlSize(NSControlSize::Small);
        b.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe { NSFontWeightMedium })));
        b.setTag(win as isize * SLOTS + i as isize);
        b.setRefusesFirstResponder(true);
        if i == 0 {
            b.setBezelColor(Some(&NSColor::controlAccentColor()));
        }
        let w = b.sizeThatFits(NSSize::new(400.0, bh)).width.ceil().max(64.0) + 6.0;
        x -= w;
        b.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, bh)));
        x -= 6.0;
        view.addSubview(&b);
    }
    let height = y + bh + PAD - 2.0;
    view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH, height)));
    view.setAlphaValue(0.0);
    PROMPTS.with(|p| {
        p.borrow_mut().insert(win, Prompt { view: view.clone(), tab, key: spec.key, callback: Some(Box::new(on)) });
    });
    layout(app, win);
    if let Some(w) = app.window(win) {
        raise(w, &view);
    }
    crate::hud::fade(&view, 1.0, crate::hud::BASE);
}

pub fn finish(app: &mut App, win: Id, choice: Option<usize>) {
    let Some(mut p) = PROMPTS.with(|p| p.borrow_mut().remove(&win)) else { return };
    p.view.removeFromSuperview();
    if let Some(cb) = p.callback.take() {
        cb(app, choice);
    }
}

pub fn dismiss_tab(app: &mut App, tab: Id) {
    let wins: Vec<Id> = PROMPTS.with(|p| p.borrow().iter().filter(|(_, x)| x.tab == tab).map(|(w, _)| *w).collect());
    for w in wins {
        finish(app, w, None);
    }
}

pub fn on_select(app: &mut App, win: Id, next: Id) {
    if PROMPTS.with(|p| p.borrow().get(&win).is_some_and(|x| x.tab != next)) {
        finish(app, win, None);
    }
}

pub fn prune(app: &mut App) {
    let gone: Vec<Id> = PROMPTS.with(|p| p.borrow().keys().copied().filter(|w| app.window(*w).is_none()).collect());
    for w in gone {
        finish(app, w, None);
    }
}

pub fn layout(app: &App, win: Id) {
    let Some(w) = app.window(win) else { return };
    let (sw, right) = (app.session.settings.sidebar_width, app.session.settings.sidebar_right);
    PROMPTS.with(|p| {
        let map = p.borrow();
        let Some(prompt) = map.get(&win) else { return };
        let frame = w.tab_frames(sw, right).into_iter().find(|(t, _)| *t == prompt.tab).map(|(_, f)| f).unwrap_or_else(|| w.content_rect(sw, right));
        let size = prompt.view.frame().size;
        let top = if crate::find::is_open(win) { 58.0 } else { 12.0 };
        prompt.view.setFrameOrigin(NSPoint::new(frame.origin.x + frame.size.width - size.width - 12.0, frame.origin.y + top));
        raise(w, &prompt.view);
    });
}
