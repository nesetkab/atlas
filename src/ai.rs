use crate::app::{dispatch, App, Event};
use crate::hud::{label, raise, HudView, Style};
use crate::state::Id;
use crate::util::{ns, on_main};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSButton, NSColor, NSControl, NSControlTextEditingDelegate, NSFocusRingType, NSFont, NSFontWeightMedium, NSFontWeightRegular,
    NSFontWeightSemibold, NSImage, NSImageSymbolConfiguration, NSLineBreakMode, NSScrollView, NSStandardKeyBindingResponding, NSTextField, NSTextFieldDelegate,
    NSTextView,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::process::{Child, Command, Stdio};

const WIDTH: f64 = 400.0;
const PAD: f64 = 14.0;
const HEADER: f64 = 40.0;
const INPUT: f64 = 44.0;
const MAX_TEXT: f64 = 360.0;
const PAGE_CHARS: usize = 9000;
const INSTRUCTIONS: &str = "You help someone understand the web page they are reading. Answer only from the page text you are given. If the page doesn't contain the answer, say so in one sentence. Be concise and plain. Use short paragraphs, or '- ' bullets for lists. No headings, no bold, no tables.";
const PAGE_JS: &str = r#"(() => {
  const pick = document.querySelector('article') || document.querySelector('main') || document.querySelector('[role=main]') || document.body;
  const text = (pick ? pick.innerText : '').replace(/\n{3,}/g, '\n\n').trim();
  let used = 0, end = 0;
  for (const ch of text) {
    used += ch.charCodeAt(0) < 128 ? 1 : 4;
    if (used > LIMIT) break;
    end += ch.length;
  }
  return JSON.stringify({ title: document.title, url: location.href, text: text.slice(0, end) });
})()"#;

pub struct AskIvars {
    window: Cell<Id>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasAskDelegate"]
    #[ivars = AskIvars]
    pub struct AskDelegate;

    unsafe impl NSObjectProtocol for AskDelegate {}

    unsafe impl NSControlTextEditingDelegate for AskDelegate {
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn do_command(&self, control: &NSControl, _tv: &NSTextView, command: Sel) -> bool {
            let win = self.ivars().window.get();
            if command == sel!(insertNewline:) {
                let q = control.stringValue().to_string();
                if !q.trim().is_empty() {
                    control.setStringValue(&ns(""));
                    dispatch(Event::Async(Box::new(move |app: &mut App| ask(app, win, Some(q)))));
                }
                true
            } else if command == sel!(cancelOperation:) {
                dispatch(Event::Async(Box::new(move |app: &mut App| close(app, win))));
                true
            } else {
                false
            }
        }
    }

    unsafe impl NSTextFieldDelegate for AskDelegate {}

    impl AskDelegate {
        #[unsafe(method(askClose:))]
        fn close_clicked(&self, _sender: Option<&AnyObject>) {
            let win = self.ivars().window.get();
            dispatch(Event::Async(Box::new(move |app: &mut App| close(app, win))));
        }
    }
);

struct Panel {
    view: Retained<HudView>,
    title: Retained<NSTextField>,
    scroll: Retained<NSScrollView>,
    text: Retained<NSTextView>,
    field: Retained<NSTextField>,
    well: Retained<objc2_app_kit::NSView>,
    _delegate: Retained<AskDelegate>,
    answer: String,
    history: Vec<(String, String)>,
    question: String,
    child: Option<Child>,
    page: Value,
    summary: bool,
    seq: u64,
    open: bool,
    tab: Option<Id>,
}

thread_local! {
    static PANELS: RefCell<HashMap<Id, Panel>> = RefCell::new(HashMap::new());
}

fn with_panel<R>(win: Id, f: impl FnOnce(&mut Panel) -> R) -> Option<R> {
    PANELS.with(|p| p.borrow_mut().get_mut(&win).map(f))
}

impl Drop for Panel {
    fn drop(&mut self) {
        stop(self.child.take());
    }
}

fn stop(child: Option<Child>) {
    if let Some(mut c) = child {
        let _ = c.kill();
        std::thread::spawn(move || c.wait());
    }
}

fn helper() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("ATLAS_AI_HELPER") {
        return Some(p.into());
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [dir.join("../Helpers/atlas-ai"), dir.join("../atlas-ai"), dir.join("atlas-ai")].into_iter().find(|p| p.exists())
}

fn create(win: Id, mtm: MainThreadMarker) -> Panel {
    let view = HudView::new(Style::Panel, mtm);
    let delegate: Retained<AskDelegate> = unsafe { msg_send![super(AskDelegate::alloc(mtm).set_ivars(AskIvars { window: Cell::new(win) })), init] };
    let title = label("", 13.0, true, mtm);
    title.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe { NSFontWeightSemibold })));
    title.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    view.addSubview(&title);
    let config = NSImageSymbolConfiguration::configurationWithPointSize_weight(12.0, unsafe { NSFontWeightMedium });
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns("xmark"), Some(&ns("Close")))
        .and_then(|i| i.imageWithSymbolConfiguration(&config))
        .unwrap_or_else(|| NSImage::new());
    let close = unsafe { NSButton::buttonWithImage_target_action(&image, Some(&*delegate as &AnyObject), Some(sel!(askClose:)), mtm) };
    close.setBordered(false);
    close.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    close.setRefusesFirstResponder(true);
    close.setFrame(NSRect::new(NSPoint::new(WIDTH - PAD - 20.0, 10.0), NSSize::new(22.0, 22.0)));
    view.addSubview(&close);
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), NSRect::new(NSPoint::new(PAD, HEADER), NSSize::new(WIDTH - PAD * 2.0, 40.0)));
    scroll.setDrawsBackground(false);
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    let text = NSTextView::initWithFrame(NSTextView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH - PAD * 2.0, 40.0)));
    text.setEditable(false);
    text.setSelectable(true);
    text.setDrawsBackground(false);
    text.setVerticallyResizable(true);
    text.setHorizontallyResizable(false);
    text.setFont(Some(&NSFont::systemFontOfSize(13.0)));
    text.setTextColor(Some(&NSColor::labelColor()));
    if let Some(tc) = unsafe { text.textContainer() } {
        tc.setWidthTracksTextView(true);
        tc.setLineFragmentPadding(0.0);
    }
    scroll.setDocumentView(Some(&text));
    view.addSubview(&scroll);
    let field = NSTextField::new(mtm);
    field.setBezeled(false);
    field.setBordered(false);
    field.setDrawsBackground(false);
    field.setFocusRingType(NSFocusRingType::None);
    field.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe { NSFontWeightRegular })));
    field.setPlaceholderString(Some(&ns("Ask about this page…")));
    field.setUsesSingleLineMode(true);
    unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
    let well = objc2_app_kit::NSView::new(mtm);
    well.setWantsLayer(true);
    if let Some(layer) = well.layer() {
        layer.setCornerRadius(8.0);
        let fill = NSColor::labelColor().colorWithAlphaComponent(0.07);
        layer.setBackgroundColor(Some(&fill.CGColor()));
    }
    view.addSubview(&well);
    view.addSubview(&field);
    view.setHidden(true);
    Panel { view, title, scroll, text, field, well, _delegate: delegate, answer: String::new(), history: Vec::new(), question: String::new(), child: None, page: Value::Null, summary: false, seq: 0, open: false, tab: None }
}

fn resize(panel: &Panel) {
    let w = WIDTH - PAD * 2.0;
    panel.text.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, 10.0)));
    panel.text.sizeToFit();
    let content = panel.text.frame().size.height.max(18.0);
    let h = content.min(MAX_TEXT);
    panel.scroll.setFrame(NSRect::new(NSPoint::new(PAD, HEADER), NSSize::new(w, h)));
    let fh = panel.field.sizeThatFits(NSSize::new(w, 100.0)).height.ceil();
    let top = HEADER + h + 8.0;
    panel.well.setFrame(NSRect::new(NSPoint::new(PAD - 2.0, top), NSSize::new(w + 4.0, 30.0)));
    panel.field.setFrame(NSRect::new(NSPoint::new(PAD + 8.0, top + (30.0 - fh) / 2.0), NSSize::new(w - 16.0, fh)));
    panel.title.setFrame(NSRect::new(NSPoint::new(PAD, 13.0), NSSize::new(WIDTH - PAD * 2.0 - 28.0, 18.0)));
    let mut frame = panel.view.frame();
    frame.size = NSSize::new(WIDTH, HEADER + h + INPUT + 4.0);
    panel.view.setFrame(frame);
    if content > MAX_TEXT {
        unsafe { panel.text.scrollToEndOfDocument(None) };
    }
}

pub fn pretty(text: &str) -> String {
    text.lines()
        .map(|l| {
            let t = l.trim_start();
            match t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
                Some(rest) => format!("•  {}", rest.replace("**", "")),
                None => l.replace("**", ""),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn show_text(panel: &mut Panel, text: &str, dim: bool) {
    let shown = pretty(text);
    panel.text.setString(&ns(&shown));
    let color = if dim { NSColor::secondaryLabelColor() } else { NSColor::labelColor() };
    panel.text.setTextColor(Some(&color));
    indent_bullets(&panel.text, &shown);
    resize(panel);
}

fn indent_bullets(view: &NSTextView, shown: &str) {
    let Some(storage) = (unsafe { view.textStorage() }) else { return };
    let font = NSFont::systemFontOfSize(13.0);
    let key = unsafe { objc2_app_kit::NSFontAttributeName };
    let attrs = objc2_foundation::NSDictionary::<objc2_foundation::NSString, AnyObject>::from_slices(&[key], &[font.as_ref()]);
    let size: NSSize = unsafe { msg_send![&*ns("•  "), sizeWithAttributes: &*attrs] };
    let style = objc2_app_kit::NSMutableParagraphStyle::new();
    style.setHeadIndent(size.width.ceil());
    let mut start = 0;
    for line in shown.split('\n') {
        let len = line.encode_utf16().count();
        if line.starts_with("•  ") {
            let range = objc2_foundation::NSRange::new(start, len);
            unsafe { storage.addAttribute_value_range(objc2_app_kit::NSParagraphStyleAttributeName, &style, range) };
        }
        start += len + 1;
    }
}

pub fn layout(app: &App, win: Id) {
    let Some(w) = app.window(win) else { return };
    let (sw, right) = (app.session.settings.sidebar_width, app.session.settings.sidebar_right);
    let rect = w.content_rect(sw, right);
    let active = w.active;
    let frame = w.tab_frames(sw, right).into_iter().find(|(t, _)| Some(*t) == active).map(|(_, f)| f).unwrap_or(rect);
    let find = if crate::find::is_open(win) { 50.0 } else { 0.0 };
    with_panel(win, |p| {
        if p.open {
            p.view.setFrameOrigin(NSPoint::new(frame.origin.x + frame.size.width - WIDTH - 12.0, frame.origin.y + 12.0 + find));
        }
    });
}

pub fn close(app: &mut App, win: Id) {
    with_panel(win, |p| {
        p.open = false;
        p.seq += 1;
        stop(p.child.take());
        p.history.clear();
        crate::hud::fade(&p.view, 0.0, crate::hud::FAST);
        let view = p.view.clone();
        crate::hud::after(crate::hud::FAST + 0.01, move || view.setHidden(true));
    });
    if let Some(w) = app.window(win) {
        w.focus_content();
    }
}

fn open_panel(app: &mut App, win: Id, tab: Id) -> bool {
    let mtm = app.mtm;
    PANELS.with(|p| {
        p.borrow_mut().retain(|id, _| app.window(*id).is_some());
        p.borrow_mut().entry(win).or_insert_with(|| create(win, mtm));
    });
    let fresh = with_panel(win, |p| {
        let fresh = !p.open || p.tab != Some(tab);
        if fresh {
            p.history.clear();
        }
        p.open = true;
        p.tab = Some(tab);
        p.view.setHidden(false);
        p.view.setAlphaValue(1.0);
        fresh
    })
    .unwrap_or(true);
    if let Some(w) = app.window(win) {
        with_panel(win, |p| raise(w, &p.view));
    }
    layout(app, win);
    fresh
}

fn ready(app: &mut App, win: Id) -> Option<(bool, Retained<objc2_web_kit::WKWebView>)> {
    let tab = app.active_tab(Some(win))?;
    let Some(wv) = app.runtime.get(&tab).and_then(|r| r.webview.clone()) else {
        crate::hud::toast(app, win, "Open a page first");
        return None;
    };
    if helper().is_none() {
        crate::hud::toast(app, win, "Page answers need the Atlas AI helper, which is missing from this build");
        return None;
    }
    Some((open_panel(app, win, tab), wv))
}

pub fn open(app: &mut App, win: Id) {
    let Some((fresh, _)) = ready(app, win) else { return };
    with_panel(win, |p| {
        if fresh {
            p.seq += 1;
            stop(p.child.take());
            p.answer.clear();
            p.title.setStringValue(&ns("Ask About This Page"));
            show_text(p, "Type a question and press Return.", true);
        }
        if let Some(w) = p.view.window() {
            w.makeFirstResponder(Some(&p.field));
        }
    });
}

pub fn ask(app: &mut App, win: Id, question: Option<String>) {
    let Some((_, wv)) = ready(app, win) else { return };
    let summary = question.is_none();
    let q = question.unwrap_or_default();
    let seq = with_panel(win, |p| {
        p.seq += 1;
        stop(p.child.take());
        p.question = if summary { "Summarize this page".into() } else { q.clone() };
        p.answer.clear();
        p.title.setStringValue(&ns(if summary { "Summary" } else { &q }));
        show_text(p, "Reading the page…", true);
        if let Some(w) = p.view.window() {
            w.makeFirstResponder(Some(&p.field));
        }
        p.seq
    })
    .unwrap_or(0);
    let js = PAGE_JS.replace("LIMIT", &PAGE_CHARS.to_string());
    crate::content::eval_in(&wv, &js, false, move |res| {
        let page: Value = res.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or(Value::Null);
        dispatch(Event::Async(Box::new(move |_app: &mut App| start(win, seq, page, summary, q))));
    });
}

fn start(win: Id, seq: u64, page: Value, summary: bool, question: String) {
    let text = page["text"].as_str().unwrap_or("").trim().to_string();
    if text.is_empty() {
        with_panel(win, |p| {
            if p.seq == seq {
                show_text(p, "There's no readable text on this page.", true);
            }
        });
        return;
    }
    let history = with_panel(win, |p| p.history.clone()).unwrap_or_default();
    let mut prompt = format!("Page title: {}\nURL: {}\n\nPage text:\n{}\n\n", page["title"].as_str().unwrap_or(""), page["url"].as_str().unwrap_or(""), text);
    for (q, a) in history.iter().rev().take(2).rev() {
        prompt.push_str(&format!("Earlier question: {q}\nEarlier answer: {a}\n\n"));
    }
    if summary {
        prompt.push_str("Summarize this page in 3 to 5 short '- ' bullet points covering the main points.");
    } else {
        prompt.push_str(&format!("Question: {question}"));
    }
    let Some(path) = helper() else { return };
    let spawned = Command::new(path).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let Ok(mut child) = spawned else {
        with_panel(win, |p| show_text(p, "Couldn't start the on-device model.", true));
        return;
    };
    let body = json!({ "instructions": INSTRUCTIONS, "prompt": prompt }).to_string();
    if let Some(mut stdin) = child.stdin.take() {
        std::thread::spawn(move || {
            let _ = stdin.write_all(body.as_bytes());
        });
    }
    let Some(stdout) = child.stdout.take() else { return };
    let stale = with_panel(win, |p| {
        if p.seq != seq {
            return Some(child);
        }
        p.child = Some(child);
        p.page = page;
        p.summary = summary;
        show_text(p, "Thinking…", true);
        None
    });
    if let Some(Some(stale)) = stale {
        stop(Some(stale));
        return;
    }
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
            on_main(Box::new(move || deliver(win, seq, &line)));
        }
        on_main(Box::new(move || deliver(win, seq, r#"{"end":true}"#)));
    });
}

fn deliver(win: Id, seq: u64, line: &str) {
    let Ok(msg) = serde_json::from_str::<Value>(line) else { return };
    let retry = with_panel(win, |p| {
        if p.seq != seq || !p.open {
            return None;
        }
        if msg["end"].as_bool() == Some(true) {
            if p.child.is_some() {
                stop(p.child.take());
                if p.answer.trim().is_empty() {
                    show_text(p, "The on-device model stopped before answering.", true);
                }
            }
            return None;
        }
        if let Some(d) = msg["delta"].as_str() {
            p.answer.push_str(d);
        } else if let Some(r) = msg["replace"].as_str() {
            p.answer = r.to_string();
        } else if let Some(e) = msg["error"].as_str() {
            stop(p.child.take());
            let text = p.page["text"].as_str().unwrap_or("");
            let len = text.chars().count();
            if msg["tooLong"].as_bool() == Some(true) && p.answer.is_empty() && len > 600 {
                let mut page = p.page.clone();
                page["text"] = Value::from(text.chars().take(len / 2).collect::<String>());
                p.seq += 1;
                return Some((page, p.summary, p.question.clone(), p.seq));
            }
            show_text(p, e, true);
            return None;
        }
        if msg["done"].as_bool() == Some(true) {
            stop(p.child.take());
            let entry = (p.question.clone(), p.answer.trim().to_string());
            p.history.push(entry);
        }
        let answer = p.answer.trim().to_string();
        if !answer.is_empty() {
            show_text(p, &answer, false);
        }
        None
    });
    if let Some(Some((page, summary, question, seq))) = retry {
        start(win, seq, page, summary, question);
    }
}

fn run_blocking(instructions: &str, prompt: &str) -> Result<String, String> {
    let path = helper().ok_or("The Atlas AI helper is missing")?;
    let body = json!({ "instructions": instructions, "prompt": prompt }).to_string();
    let mut child = Command::new(path).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_| "Couldn't start the on-device model".to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(body.as_bytes());
    }
    let mut text = String::new();
    let mut error = None;
    if let Some(out) = child.stdout.take() {
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
            if let Some(d) = msg["delta"].as_str() {
                text.push_str(d);
            } else if let Some(r) = msg["replace"].as_str() {
                text = r.to_string();
            } else if let Some(e) = msg["error"].as_str() {
                error = Some(e.to_string());
            }
        }
    }
    let _ = child.wait();
    match error {
        Some(e) => Err(e),
        None => Ok(text),
    }
}

pub fn clean_label(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let label = line.trim_matches(['"', '\'', '.', '*']).trim();
    let words = label.split_whitespace().count();
    (!label.is_empty() && words <= 5 && label.chars().count() <= 32 && !label.to_lowercase().contains("sorry")).then(|| label.to_string())
}

pub fn tidy_titles(app: &mut App, win: Id) {
    let feeds = crate::livefolders::feed_tabs(&app.session);
    let mut ids: Vec<Id> = app.session.all_placed_tabs();
    ids.retain(|id| !feeds.contains(id) && app.session.tabs.get(id).is_some_and(|t| t.name.is_none() && !t.private && t.title.chars().count() > 24));
    ids.truncate(24);
    if ids.is_empty() {
        crate::hud::toast(app, win, "Your tab titles are already short");
        return;
    }
    let titles: Vec<String> = ids.iter().map(|id| app.session.tabs[id].title.chars().take(140).collect()).collect();
    crate::hud::toast_for(app, win, "Tidying tab titles…", (titles.len() as f64 * 2.0).clamp(4.0, 60.0));
    std::thread::spawn(move || {
        let instructions = "You write very short labels for browser tabs. Reply with only the label: 1 to 4 words, no quotes, no punctuation at the end. Keep course codes (like EECE 2160) and the product name (like Heroku or Gradescope) when they matter.";
        let names: Vec<Option<String>> = titles.iter().map(|t| run_blocking(instructions, &format!("Label for a browser tab titled: {t}")).ok().and_then(|r| clean_label(&r))).collect();
        on_main(Box::new(move || {
            dispatch(Event::Async(Box::new(move |app: &mut App| {
                let mut changed = 0;
                for (id, name) in ids.iter().zip(names) {
                    if let (Some(name), Some(t)) = (name, app.session.tabs.get_mut(id)) {
                        if t.name.is_none() {
                            t.name = Some(name);
                            changed += 1;
                        }
                    }
                }
                app.request_save();
                app.mark_full();
                let note = match changed {
                    0 => "Couldn't shorten these titles".to_string(),
                    1 => "Renamed 1 tab. Right-click › Rename to change it".to_string(),
                    n => format!("Renamed {n} tabs. Right-click › Rename to change any"),
                };
                crate::hud::toast_for(app, win, &note, 3.5);
            })));
        }));
    });
}

pub fn on_navigate(app: &mut App, tab: Id) {
    let wins: Vec<Id> = PANELS.with(|p| p.borrow().iter().filter(|(_, p)| p.open && p.tab == Some(tab)).map(|(w, _)| *w).collect());
    for win in wins {
        close(app, win);
    }
}

pub fn is_open(win: Id) -> bool {
    with_panel(win, |p| p.open).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    #[test]
    fn bullets() {
        assert_eq!(super::pretty("- one\n* **two**\nplain"), "•  one\n•  two\nplain");
        assert_eq!(super::clean_label("\"Heroku Logs.\"\n").as_deref(), Some("Heroku Logs"));
        assert_eq!(super::clean_label("I'm sorry, I can't"), None);
        assert_eq!(super::clean_label("one two three four five six seven"), None);
    }
}
