use crate::app::{dispatch, App, Event};
use crate::state::{find_folder, find_folder_mut, Folder, Id, Node};
use crate::util::{now_ms, nsurl, on_main};
use block2::RcBlock;
use objc2_foundation::{NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSURLRequestCachePolicy, NSURLResponse, NSURLSession};

const MAX_ITEMS: usize = 15;
const REFRESH_MS: u64 = 30 * 60 * 1000;
const FIND_FEED: &str = r#"(() => {
  const link = [...document.querySelectorAll('link[rel~="alternate"]')].find((l) => /rss|atom/i.test(l.type || ''));
  return link ? JSON.stringify({ feed: link.href, title: document.title }) : '';
})()"#;

pub struct Item {
    pub title: String,
    pub link: String,
}

fn decode(text: &str) -> String {
    let text = text.trim();
    let text = text.strip_prefix("<![CDATA[").and_then(|t| t.strip_suffix("]]>")).unwrap_or(text);
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|e| *e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let ch = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            e if e.starts_with("#x") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn inner<'a>(block: &'a str, tag: &str) -> Option<&'a str> {
    let open = block.find(&format!("<{tag}"))?;
    let after = open + block[open..].find('>')? + 1;
    if block[open..after].ends_with("/>") {
        return None;
    }
    let close = after + block[after..].find(&format!("</{tag}>"))?;
    Some(&block[after..close])
}

fn atom_link(block: &str) -> Option<String> {
    let mut best = None;
    let mut from = 0;
    while let Some(i) = block[from..].find("<link") {
        let start = from + i;
        let end = start + block[start..].find('>')?;
        let tag = &block[start..end];
        from = end;
        let attr = |name: &str| {
            let at = tag.find(&format!("{name}=\""))? + name.len() + 2;
            Some(tag[at..at + tag[at..].find('"')?].to_string())
        };
        let rel = attr("rel");
        if let Some(href) = attr("href") {
            if rel.is_none() || rel.as_deref() == Some("alternate") {
                return Some(decode(&href));
            }
            best.get_or_insert(decode(&href));
        }
    }
    best
}

pub fn parse_json(text: &str) -> Vec<Item> {
    let Ok(serde_json::Value::Array(list)) = serde_json::from_str::<serde_json::Value>(text) else { return Vec::new() };
    list.iter()
        .filter_map(|v| {
            let link = v["html_url"].as_str().or(v["url"].as_str())?.to_string();
            let title = v["title"].as_str().unwrap_or("").to_string();
            let number = v["number"].as_u64().map(|n| format!("#{n} ")).unwrap_or_default();
            link.starts_with("http").then(|| Item { title: format!("{number}{title}"), link })
        })
        .take(MAX_ITEMS)
        .collect()
}

pub fn parse(xml: &str) -> Vec<Item> {
    let (open, close) = if xml.contains("<entry") { ("<entry", "</entry>") } else { ("<item", "</item>") };
    let mut items = Vec::new();
    let mut from = 0;
    while let Some(i) = xml[from..].find(open) {
        let start = from + i;
        let Some(len) = xml[start..].find(close) else { break };
        let block = &xml[start..start + len];
        from = start + len + close.len();
        let title = inner(block, "title").map(decode).unwrap_or_default();
        let link = inner(block, "link").map(decode).filter(|l| l.starts_with("http")).or_else(|| atom_link(block));
        if let Some(link) = link.filter(|l| l.starts_with("http")) {
            items.push(Item { title, link });
        }
        if items.len() >= MAX_ITEMS {
            break;
        }
    }
    items
}

pub fn github_repo(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://github.com/")?;
    let mut parts = rest.split(['/', '?', '#']).filter(|p| !p.is_empty());
    let (owner, repo) = (parts.next()?, parts.next()?);
    let reserved = [
        "settings", "orgs", "organizations", "users", "marketplace", "explore", "topics", "trending", "collections", "notifications", "login", "logout", "signup", "join", "sessions",
        "search", "pulls", "issues", "sponsors", "features", "apps", "codespaces", "new", "enterprise", "pricing", "about", "security", "stars", "dashboard", "watching", "copilot",
        "solutions", "resources", "customer-stories", "readme", "site", "contact", "team",
    ];
    (!reserved.contains(&owner)).then(|| (owner.to_string(), repo.trim_end_matches(".git").to_string()))
}

pub fn create_from_tab(app: &mut App, win: Id, tab: Id) {
    let page = app.session.tabs.get(&tab).map(|t| t.url.clone()).unwrap_or_default();
    if let Some((owner, repo)) = github_repo(&page) {
        let icon = app.session.tabs.get(&tab).and_then(|t| t.favicon.clone());
        let feed = format!("https://api.github.com/repos/{owner}/{repo}/pulls?state=open&per_page={MAX_ITEMS}");
        add(app, win, format!("{repo} pull requests"), feed, icon);
        return;
    }
    let Some(wv) = app.runtime.get(&tab).and_then(|r| r.webview.clone()) else {
        crate::hud::toast(app, win, "Open the site first");
        return;
    };
    let icon = app.session.tabs.get(&tab).and_then(|t| t.favicon.clone());
    crate::content::eval_in(&wv, FIND_FEED, false, move |res| {
        dispatch(Event::Async(Box::new(move |app: &mut App| {
            let found = res.as_deref().filter(|r| !r.is_empty()).and_then(|r| serde_json::from_str::<serde_json::Value>(r).ok()).filter(|f| f["feed"].as_str().is_some_and(is_web));
            let Some(found) = found else {
                crate::hud::toast(app, win, "This site doesn't publish a feed");
                return;
            };
            let feed = found["feed"].as_str().unwrap_or("").to_string();
            let title = site_name(found["title"].as_str().unwrap_or(""));
            let name = if title.is_empty() { crate::util::host_of(&feed).to_string() } else { title };
            add(app, win, name, feed, icon);
        })));
    });
}

pub fn site_name(title: &str) -> String {
    let first = [" | ", " - ", " \u{2013} ", " \u{2014} ", " · "].iter().fold(title, |t, sep| t.split(sep).next().unwrap_or(t));
    first.trim().chars().take(40).collect()
}

fn add(app: &mut App, win: Id, name: String, feed: String, icon: Option<String>) {
    let space = app.window(win).map(|w| w.space).unwrap_or_else(|| app.session.main_space());
    let id = app.session.alloc_id();
    app.session.insert_folder(space, None, 0, Folder { id, name: name.clone(), open: true, feed: Some(feed.clone()), icon, ..Default::default() });
    app.mark_full();
    crate::hud::toast(app, win, &format!("Live folder “{name}” added"));
    fetch(id, feed);
}

fn live_folders(nodes: &[Node], out: &mut Vec<(Id, String, u64)>) {
    for n in nodes {
        if let Node::Folder(f) = n {
            if let Some(feed) = &f.feed {
                out.push((f.id, feed.clone(), f.checked));
            }
            live_folders(&f.children, out);
        }
    }
}

pub fn feed_tabs(session: &crate::state::Session) -> Vec<Id> {
    fn walk(nodes: &[Node], in_feed: bool, out: &mut Vec<Id>) {
        for n in nodes {
            match n {
                Node::Tab { id } if in_feed => out.push(*id),
                Node::Folder(f) => walk(&f.children, in_feed || f.feed.is_some(), out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for space in &session.spaces {
        walk(&space.pinned, false, &mut out);
    }
    out
}

pub fn tick(app: &App) {
    let mut all = Vec::new();
    for space in &app.session.spaces {
        live_folders(&space.pinned, &mut all);
    }
    let now = now_ms();
    for (id, feed, checked) in all {
        if now.saturating_sub(checked) >= REFRESH_MS && claim(id, now) {
            fetch(id, feed);
        }
    }
}

thread_local! {
    static IN_FLIGHT: std::cell::RefCell<std::collections::HashMap<Id, u64>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

fn claim(id: Id, now: u64) -> bool {
    IN_FLIGHT.with(|f| {
        let mut f = f.borrow_mut();
        if f.get(&id).is_some_and(|t| now.saturating_sub(*t) < 5 * 60 * 1000) {
            return false;
        }
        f.insert(id, now);
        true
    })
}

pub fn refresh(app: &App, folder: Id) {
    let feed = app.session.spaces.iter().find_map(|s| find_folder(&s.pinned, folder)).and_then(|f| f.feed.clone());
    if let Some(feed) = feed {
        fetch(folder, feed);
    }
}

fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn fetch(folder: Id, feed: String) {
    let Some(u) = nsurl(&feed).filter(|_| is_web(&feed)) else { return };
    let request = NSMutableURLRequest::requestWithURL(&u);
    request.setTimeoutInterval(20.0);
    request.setCachePolicy(NSURLRequestCachePolicy::ReloadIgnoringLocalCacheData);
    let handler = RcBlock::new(move |data: *mut NSData, resp: *mut NSURLResponse, err: *mut NSError| {
        let status = unsafe { resp.as_ref() }.and_then(|r| r.downcast_ref::<NSHTTPURLResponse>()).map_or(0, |r| r.statusCode());
        let body = unsafe { data.as_ref() }.filter(|_| err.is_null() && (200..300).contains(&status)).map(|d| String::from_utf8_lossy(&d.to_vec()).into_owned());
        let Some(text) = body else { return };
        let mirror = text.trim_start().starts_with('[');
        let items = Some(if mirror { parse_json(&text) } else { parse(&text) });
        let Some(items) = items else { return };
        let items: Vec<(String, String)> = items.into_iter().map(|i| (i.title, i.link)).collect();
        on_main(Box::new(move || dispatch(Event::Async(Box::new(move |app: &mut App| apply(app, folder, items, mirror))))));
    });
    let task = unsafe { NSURLSession::sharedSession().dataTaskWithRequest_completionHandler(&request, &handler) };
    task.resume();
}

fn apply(app: &mut App, folder: Id, items: Vec<(String, String)>, mirror: bool) {
    let Some(space) = app.session.space_of_folder(folder) else { return };
    let existing: Vec<(Id, String)> = {
        let Some(f) = app.session.space(space).and_then(|s| find_folder(&s.pinned, folder)) else { return };
        f.children.iter().filter_map(|n| if let Node::Tab { id } = n { Some(*id) } else { None }).filter_map(|id| app.session.tabs.get(&id).map(|t| (id, t.pinned_url.clone().unwrap_or_else(|| t.url.clone())))).collect()
    };
    let (seen, icon) = {
        let f = app.session.space(space).and_then(|s| find_folder(&s.pinned, folder));
        (f.map(|f| f.seen.clone()).unwrap_or_default(), f.and_then(|f| f.icon.clone()))
    };
    let mut fresh = Vec::new();
    for (title, link) in items.iter().rev() {
        if seen.contains(link) || existing.iter().any(|(_, u)| u == link) {
            continue;
        }
        let id = app.session.new_tab(link);
        if let Some(t) = app.session.tabs.get_mut(&id) {
            t.title = title.clone();
            t.favicon = icon.clone();
            t.unread = !existing.is_empty() || !seen.is_empty();
            t.pinned_url = Some(link.clone());
        }
        fresh.push((id, link.clone()));
    }
    let busy: Vec<Id> = app.windows.iter().flat_map(|w| w.shown_tabs()).collect();
    let Some(f) = app.session.space_mut(space).and_then(|s| find_folder_mut(&mut s.pinned, folder)) else { return };
    for (id, link) in &fresh {
        f.children.insert(0, Node::Tab { id: *id });
        f.seen.push(link.clone());
    }
    let len = f.seen.len();
    if len > 300 {
        f.seen.drain(..len - 300);
    }
    f.checked = now_ms();
    let mut dropped = Vec::new();
    let tabs: Vec<Id> = f.children.iter().filter_map(|n| if let Node::Tab { id } = n { Some(*id) } else { None }).collect();
    for id in tabs.iter().skip(MAX_ITEMS).filter(|id| !busy.contains(id)) {
        dropped.push(*id);
    }
    if mirror {
        let live: Vec<&String> = items.iter().map(|(_, link)| link).collect();
        for (id, url) in &existing {
            if !live.contains(&url) && !busy.contains(id) && !dropped.contains(id) {
                dropped.push(*id);
            }
        }
    }
    f.children.retain(|n| !matches!(n, Node::Tab { id } if dropped.contains(id)));
    for id in dropped {
        app.unload_tab(id);
        app.runtime.remove(&id);
        app.session.tabs.remove(&id);
    }
    app.request_save();
    app.mark_full();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rss_and_atom() {
        let rss = r#"<rss><channel><title>Blog</title><item><title><![CDATA[First &amp; best]]></title><link>https://a.com/1</link></item><item><title>Second</title><link>
        https://a.com/2 </link></item></channel></rss>"#;
        let items = parse(rss);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "First & best");
        assert_eq!(items[1].link, "https://a.com/2");
        let atom = r#"<feed><title>Ch</title><entry><title>Video &#39;one&#39;</title><link rel="alternate" href="https://yt.com/watch?v=1&amp;x=2"/></entry><entry><title>Two</title><link href="https://yt.com/2"/></entry></feed>"#;
        let items = parse(atom);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "Video 'one'");
        assert_eq!(items[0].link, "https://yt.com/watch?v=1&x=2");
        assert_eq!(items[1].link, "https://yt.com/2");
        assert_eq!(site_name("Daily Notes | Blog"), "Daily Notes");
        assert_eq!(github_repo("https://github.com/rust-lang/rust/pulls"), Some(("rust-lang".into(), "rust".into())));
        assert_eq!(github_repo("https://github.com/settings/profile"), None);
        assert_eq!(github_repo("https://github.com/nesetkab"), None);
        assert_eq!(github_repo("https://github.com/trending/rust"), None);
        assert_eq!(github_repo("https://github.com/apps/dependabot"), None);
        let prs = parse_json(r#"[{"number":7,"title":"Fix it","html_url":"https://github.com/a/b/pull/7"}]"#);
        assert_eq!(prs[0].title, "#7 Fix it");
        assert_eq!(prs[0].link, "https://github.com/a/b/pull/7");
        assert_eq!(site_name("The Verge"), "The Verge");
        assert!(is_web("https://a.com/feed.xml"));
        assert!(!is_web("file:///etc/hosts"));
    }
}
