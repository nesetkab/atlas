use crate::app::App;
use crate::state::{Id, Location};
use crate::window::WindowKind;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AtcRule {
    pub id: Id,
    pub pattern: String,
    pub space: Option<Id>,
    pub little: bool,
    pub enabled: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    Space(Id),
    Little,
}

pub fn matches(pattern: &str, url: &str) -> bool {
    let p = pattern.trim().to_lowercase();
    if p.is_empty() {
        return false;
    }
    let u = url.to_lowercase();
    let rest = u.split_once("://").map(|(_, r)| r).unwrap_or(&u);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let p = p.split_once("://").map(|(_, r)| r.to_string()).unwrap_or(p);
    let p = p.strip_prefix("www.").unwrap_or(&p);
    rest.contains(p)
}

pub fn target_for(rules: &[AtcRule], url: &str) -> Option<Target> {
    let r = rules.iter().find(|r| r.enabled && matches(&r.pattern, url))?;
    if r.little {
        Some(Target::Little)
    } else {
        r.space.map(Target::Space)
    }
}

fn live_target(app: &App, url: &str) -> Option<Target> {
    match target_for(&app.session.settings.atc_rules, url)? {
        Target::Space(s) if app.session.space(s).is_some_and(|x| !x.ephemeral) => Some(Target::Space(s)),
        Target::Little => Some(Target::Little),
        _ => None,
    }
}

fn open_in_space(app: &mut App, space: Id, url: &str) {
    let win = app
        .windows
        .iter()
        .find(|w| w.kind == WindowKind::Normal && w.space == space)
        .map(|w| w.id)
        .unwrap_or_else(|| crate::views::normal_window(app));
    let id = app.create_tab(win, url, Some(Location::Unpinned { space, index: 0 }));
    app.select_tab(win, id);
    if let Some(bw) = app.window(win) {
        bw.window.makeKeyAndOrderFront(None);
    }
}

pub fn route_external(app: &mut App, urls: Vec<String>) -> Vec<String> {
    let mut rest = Vec::new();
    for url in urls {
        match live_target(app, &url) {
            Some(Target::Space(s)) => open_in_space(app, s, &url),
            Some(Target::Little) => {
                crate::views::open_little(app, &url);
            }
            None => rest.push(url),
        }
    }
    rest
}

pub fn route_typed(app: &mut App, win: Id, url: &str, new_tab: bool) -> bool {
    if !new_tab || !app.session.settings.atc_typed || !url.starts_with("http") {
        return false;
    }
    let Some(w) = app.window(win).filter(|w| w.kind == WindowKind::Normal) else { return false };
    let cur = w.space;
    match live_target(app, url) {
        Some(Target::Space(s)) if s != cur => {
            let id = app.create_tab(win, url, Some(Location::Unpinned { space: s, index: 0 }));
            app.select_tab(win, id);
            let name = app.session.space(s).map(|x| x.name.clone()).unwrap_or_default();
            app.send_to(win, json!({ "type": "toast", "text": format!("Opened in {name}") }));
            true
        }
        _ => false,
    }
}

fn state(app: &App) -> Value {
    let spaces: Vec<Value> = app.session.spaces.iter().filter(|s| !s.ephemeral).map(|s| json!({ "id": s.id, "name": s.name, "color": s.theme.color })).collect();
    json!({
        "type": "atc",
        "rules": app.session.settings.atc_rules,
        "typed": app.session.settings.atc_typed,
        "little": app.session.settings.little_arc_external,
        "spaces": spaces,
    })
}

pub fn page_op(app: &mut App, _tab: Id, op: &str, p: &Value) {
    match op {
        "add" => {
            let id = app.session.alloc_id();
            let space = p["space"].as_u64().or(app.session.spaces.iter().find(|s| !s.ephemeral).map(|s| s.id));
            let pattern = p["pattern"].as_str().unwrap_or("").trim().to_string();
            app.session.settings.atc_rules.push(AtcRule { id, pattern, space, little: p["little"].as_bool().unwrap_or(false), enabled: true });
        }
        "update" => {
            if let Ok(rule) = serde_json::from_value::<AtcRule>(p["rule"].clone()) {
                if let Some(r) = app.session.settings.atc_rules.iter_mut().find(|r| r.id == rule.id) {
                    *r = rule;
                }
            }
        }
        "delete" => {
            let id = p["id"].as_u64();
            app.session.settings.atc_rules.retain(|r| Some(r.id) != id);
        }
        "move" => {
            let (Some(id), Some(to)) = (p["id"].as_u64(), p["index"].as_u64()) else { return };
            let rules = &mut app.session.settings.atc_rules;
            if let Some(i) = rules.iter().position(|r| r.id == id) {
                let r = rules.remove(i);
                let to = (to as usize).min(rules.len());
                rules.insert(to, r);
            }
        }
        "typed" => app.session.settings.atc_typed = p["value"].as_bool().unwrap_or(false),
        "little" => app.session.settings.little_arc_external = p["value"].as_bool().unwrap_or(false),
        "test" => {
            let url = p["url"].as_str().unwrap_or("");
            let target = match live_target(app, url) {
                Some(Target::Space(s)) => app.session.space(s).map(|x| x.name.clone()).unwrap_or_default(),
                Some(Target::Little) => "Little Atlas".into(),
                None if app.session.settings.little_arc_external => "Little Atlas (default)".into(),
                None => "Current window (default)".into(),
            };
            crate::pages::broadcast(app, "atlas://atc", json!({ "type": "atcTest", "url": url, "target": target }));
            return;
        }
        _ => {}
    }
    if op != "get" {
        app.mark_full();
    }
    crate::pages::broadcast(app, "atlas://atc", state(app));
}

pub fn on_ui(_app: &mut App, _win: Id, _t: &str, _msg: &Value) -> bool {
    false
}

pub fn command(app: &mut App, win: Option<Id>, name: &str, _arg: &Value) -> bool {
    let Some(win) = win else { return false };
    match name {
        "atc" => crate::pages::open_page(app, win, "atlas://atc"),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_matching() {
        assert!(matches("figma.com", "https://www.figma.com/file/abc"));
        assert!(matches("https://figma.com", "https://figma.com/x"));
        assert!(matches("github.com/rust-lang", "https://github.com/rust-lang/rust"));
        assert!(!matches("figma.com", "https://example.com/?q=1"));
        assert!(!matches("", "https://example.com"));
        let rules = vec![
            AtcRule { id: 1, pattern: "figma.com".into(), space: Some(7), little: false, enabled: true },
            AtcRule { id: 2, pattern: "zoom.us".into(), space: None, little: true, enabled: true },
            AtcRule { id: 3, pattern: "example.com".into(), space: Some(9), little: false, enabled: false },
        ];
        assert_eq!(target_for(&rules, "https://figma.com/a"), Some(Target::Space(7)));
        assert_eq!(target_for(&rules, "https://us02.zoom.us/j/1"), Some(Target::Little));
        assert_eq!(target_for(&rules, "https://example.com"), None);
    }
}
