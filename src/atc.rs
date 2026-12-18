use crate::app::App;
use crate::state::Id;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AtcRule {
    pub id: Id,
    pub pattern: String,
    pub little: bool,
    pub enabled: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    Main,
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
    Some(if r.little { Target::Little } else { Target::Main })
}

fn open_in_main(app: &mut App, url: &str) {
    let win = crate::views::normal_window(app);
    app.open_in_new_tab(win, url, true);
    if let Some(bw) = app.window(win) {
        bw.window.makeKeyAndOrderFront(None);
    }
}

pub fn route_external(app: &mut App, urls: Vec<String>) -> Vec<String> {
    let mut rest = Vec::new();
    for url in urls {
        match target_for(&app.session.settings.atc_rules, &url) {
            Some(Target::Main) => open_in_main(app, &url),
            Some(Target::Little) => {
                crate::views::open_little(app, &url);
            }
            None => rest.push(url),
        }
    }
    rest
}

fn state(app: &App) -> Value {
    json!({
        "type": "atc",
        "rules": app.session.settings.atc_rules,
        "little": app.session.settings.little_arc_external,
    })
}

pub fn page_op(app: &mut App, _tab: Id, op: &str, p: &Value) {
    match op {
        "add" => {
            let id = app.session.alloc_id();
            let pattern = p["pattern"].as_str().unwrap_or("").trim().to_string();
            let little = !app.session.settings.little_arc_external;
            app.session.settings.atc_rules.push(AtcRule { id, pattern, little, enabled: true });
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
        "little" => app.session.settings.little_arc_external = p["value"].as_bool().unwrap_or(false),
        "test" => {
            let url = p["url"].as_str().unwrap_or("");
            let little = app.session.settings.little_arc_external;
            let target = match target_for(&app.session.settings.atc_rules, url) {
                Some(Target::Little) => "Little Atlas",
                Some(Target::Main) => "Main window",
                None if little => "Little Atlas (default)",
                None => "Main window (default)",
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
            AtcRule { id: 1, pattern: "figma.com".into(), little: false, enabled: true },
            AtcRule { id: 2, pattern: "zoom.us".into(), little: true, enabled: true },
            AtcRule { id: 3, pattern: "example.com".into(), little: true, enabled: false },
        ];
        assert_eq!(target_for(&rules, "https://figma.com/a"), Some(Target::Main));
        assert_eq!(target_for(&rules, "https://us02.zoom.us/j/1"), Some(Target::Little));
        assert_eq!(target_for(&rules, "https://example.com"), None);
    }
}
