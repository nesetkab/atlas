use crate::app::{dispatch, App, Event, TabEvent};
use crate::state::Id;
use crate::window::WindowKind;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

const PROBE_JS: &str = r#"(() => {
  const els = [...document.querySelectorAll('video, audio')];
  const live = (m) => m.readyState > 0 && !m.ended && (m.duration > 0 || m.duration === Infinity);
  const m = els.find((e) => !e.paused && !e.ended) || els.find((e) => live(e) && e.currentTime > 0) || null;
  const ms = navigator.mediaSession;
  const md = ms && ms.metadata;
  const art = md && md.artwork && md.artwork.length ? md.artwork[md.artwork.length - 1].src : '';
  const next = NEXT;
  return JSON.stringify({
    has: !!m,
    playing: !!m && !m.paused && !m.ended,
    title: (md && md.title) || '',
    artist: (md && md.artist) || '',
    art,
    next: !!next,
    video: !!m && m.tagName === 'VIDEO',
    time: m ? m.currentTime : 0,
    duration: m && isFinite(m.duration) ? m.duration : 0,
  });
})()"#;

const NEXT_SEL: &str = r#"document.querySelector('.ytp-next-button:not([aria-disabled="true"]), [data-testid="control-button-skip-forward"], .skipControl__next, [aria-label="Next" i], [aria-label="Next track" i], [aria-label="Skip to next" i], button[title="Next" i]')"#;

const CONTROL_JS: &str = r#"(() => {
  const els = [...document.querySelectorAll('video, audio')];
  const m = els.find((e) => !e.paused && !e.ended) || els.find((e) => e.readyState > 0 && e.currentTime > 0 && !e.ended) || els[0];
  const act = ACTION;
  if (act === 'toggle' && m) { if (m.paused) m.play().catch(() => {}); else m.pause(); }
  if (act === 'pause' && m) m.pause();
  if (act === 'next') { const b = NEXT; if (b) b.click(); }
  return 'ok';
})()"#;

#[derive(Clone, Default, PartialEq)]
struct Meta {
    has: bool,
    playing: bool,
    title: String,
    artist: String,
    art: String,
    next: bool,
    video: bool,
}

#[derive(Default)]
struct State {
    order: Vec<Id>,
    meta: HashMap<Id, Meta>,
    dismissed: HashSet<Id>,
    sent: HashMap<Id, String>,
}

thread_local! {
    static ST: RefCell<State> = RefCell::new(State::default());
}

fn webview(app: &App, tab: Id) -> Option<objc2::rc::Retained<objc2_web_kit::WKWebView>> {
    app.runtime.get(&tab).and_then(|r| r.webview.clone())
}

pub fn on_tab(app: &mut App, tab: Id, ev: &TabEvent) {
    let TabEvent::Audio(playing) = ev else { return };
    let playing = *playing;
    ST.with(|s| {
        let mut s = s.borrow_mut();
        if playing {
            s.order.retain(|t| *t != tab);
            s.order.push(tab);
            s.dismissed.remove(&tab);
            let m = s.meta.entry(tab).or_default();
            m.has = true;
            m.playing = true;
        } else if let Some(m) = s.meta.get_mut(&tab) {
            m.playing = false;
        }
    });
    probe(app, tab);
    push(app);
}

fn probe(app: &App, tab: Id) {
    let Some(wv) = webview(app, tab) else { return };
    let js = PROBE_JS.replace("NEXT", NEXT_SEL);
    crate::content::eval_atlas(&wv, &js, move |res| {
        let Some(v) = res.and_then(|r| serde_json::from_str::<Value>(&r).ok()) else { return };
        let meta = Meta {
            has: v["has"].as_bool().unwrap_or(false),
            playing: v["playing"].as_bool().unwrap_or(false),
            title: v["title"].as_str().unwrap_or("").to_string(),
            artist: v["artist"].as_str().unwrap_or("").to_string(),
            art: v["art"].as_str().unwrap_or("").to_string(),
            next: v["next"].as_bool().unwrap_or(false),
            video: v["video"].as_bool().unwrap_or(false),
        };
        dispatch(Event::Async(Box::new(move |app: &mut App| {
            let changed = ST.with(|s| {
                let mut s = s.borrow_mut();
                if !s.order.contains(&tab) {
                    return false;
                }
                let prev = s.meta.insert(tab, meta.clone());
                if !meta.has {
                    s.order.retain(|t| *t != tab);
                }
                prev.as_ref() != Some(&meta)
            });
            if changed {
                push(app);
            }
        })));
    });
}

fn candidates(app: &App) -> Vec<Id> {
    let shown: HashSet<Id> = app.windows.iter().flat_map(|w| w.shown_tabs()).collect();
    ST.with(|s| {
        let mut s = s.borrow_mut();
        s.order.retain(|t| app.session.tabs.contains_key(t) && app.runtime.get(t).is_some_and(|r| r.webview.is_some()));
        let order = s.order.clone();
        s.meta.retain(|t, _| order.contains(t));
        order.into_iter().filter(|t| !shown.contains(t)).collect()
    })
}

pub fn tick(app: &mut App) {
    for t in candidates(app) {
        probe(app, t);
    }
    push(app);
}

fn push(app: &App) {
    let private = crate::views::private_tabs(app);
    let order = candidates(app);
    for w in app.windows.iter().filter(|w| w.ready && w.kind == WindowKind::Normal) {
        let shown = w.shown_tabs();
        let pick = ST.with(|s| {
            let s = s.borrow();
            order
                .iter()
                .rev()
                .copied()
                .find(|t| !shown.contains(t) && !s.dismissed.contains(t) && s.meta.get(t).is_some_and(|m| m.has) && crate::views::window_sees(app, w, *t, &private))
                .map(|t| (t, s.meta.get(&t).cloned().unwrap_or_default()))
        });
        let payload = match pick {
            Some((t, m)) => {
                let data = app.session.tabs.get(&t);
                let muted = app.runtime.get(&t).is_some_and(|r| r.muted);
                json!({
                    "type": "miniPlayer",
                    "tab": t,
                    "title": if m.title.is_empty() { data.map(|d| d.title.clone()).unwrap_or_default() } else { m.title },
                    "artist": if m.artist.is_empty() { data.map(|d| crate::util::host_of(&d.url).to_string()).unwrap_or_default() } else { m.artist },
                    "art": m.art,
                    "favicon": data.and_then(|d| d.favicon.clone()),
                    "url": data.map(|d| d.url.clone()).unwrap_or_default(),
                    "playing": m.playing,
                    "next": m.next,
                    "video": m.video,
                    "muted": muted,
                })
            }
            None => json!({ "type": "miniPlayer", "tab": null }),
        };
        let text = payload.to_string();
        let same = ST.with(|s| s.borrow().sent.get(&w.id) == Some(&text));
        if !same {
            w.chrome.send(&text);
            ST.with(|s| s.borrow_mut().sent.insert(w.id, text));
        }
    }
}

fn control(app: &App, tab: Id, action: &str) {
    let Some(wv) = webview(app, tab) else { return };
    let js = CONTROL_JS.replace("ACTION", &Value::from(action).to_string()).replace("NEXT", NEXT_SEL);
    crate::content::eval_atlas(&wv, &js, move |_| {
        crate::hud::after(0.25, move || dispatch(Event::Async(Box::new(move |app: &mut App| probe(app, tab)))));
    });
}

pub fn on_ui(app: &mut App, win: Id, t: &str, msg: &Value) -> bool {
    let tab = msg["tab"].as_u64();
    match t {
        "miniControl" => {
            if let Some(tab) = tab {
                let action = msg["action"].as_str().unwrap_or("toggle");
                if action == "close" {
                    control(app, tab, "pause");
                    ST.with(|s| s.borrow_mut().dismissed.insert(tab));
                    push(app);
                } else {
                    control(app, tab, action);
                }
            }
        }
        "miniOpen" => {
            if let Some(tab) = tab {
                app.select_tab(win, tab);
            }
        }
        _ => return false,
    }
    true
}

pub fn on_tab_message(_app: &mut App, _tab: Id, _msg: &Value) {}

pub fn resend(app: &App, win: Id) {
    ST.with(|s| s.borrow_mut().sent.remove(&win));
    push(app);
}
