use crate::app::{dispatch, App, Event};
use crate::util::{nsurl, on_main, url_string};
use block2::RcBlock;
use objc2_foundation::{NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSURLResponse, NSURLSession};
use std::collections::HashSet;

const LIMIT: usize = 40;
const MAX_HTML: usize = 256 * 1024;

pub fn fill_missing(app: &App) {
    let mut seen = HashSet::new();
    let pages: Vec<String> = app
        .session
        .tabs
        .values()
        .filter(|t| t.favicon.is_none() && !t.private && (t.url.starts_with("https://") || t.url.starts_with("http://")))
        .filter_map(|t| origin(&t.url).filter(|o| seen.insert(o.clone())).map(|_| t.url.clone()))
        .take(LIMIT)
        .collect();
    for page in pages {
        let path = page.split(['?', '#']).next().unwrap_or(&page).to_ascii_lowercase();
        match origin(&page) {
            Some(root) if path.ends_with(".pdf") => fetch(format!("{root}/"), page, false),
            _ => fetch(page.clone(), page, true),
        }
    }
}

pub fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    (!host.is_empty()).then(|| format!("{scheme}://{host}"))
}

fn fetch(target: String, page: String, fallback: bool) {
    let Some(u) = nsurl(&target) else { return };
    let request = NSMutableURLRequest::requestWithURL(&u);
    request.setTimeoutInterval(15.0);
    request.setValue_forHTTPHeaderField(Some(&crate::util::ns("text/html")), &crate::util::ns("Accept"));
    let handler = RcBlock::new(move |data: *mut NSData, resp: *mut NSURLResponse, err: *mut NSError| {
        let Some(key) = origin(&page) else { return };
        let resp = unsafe { resp.as_ref() };
        let status = resp.and_then(|r| r.downcast_ref::<NSHTTPURLResponse>()).map_or(0, |r| r.statusCode());
        let found = (unsafe { data.as_ref() }).filter(|_| err.is_null() && (200..300).contains(&status)).and_then(|data| {
            let base = url_string(resp?.URL());
            let bytes = data.to_vec();
            icon_in(&String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_HTML)]), &base)
        });
        let Some(icon) = found else {
            if fallback {
                let (root, page) = (format!("{key}/"), page.clone());
                on_main(Box::new(move || fetch(root, page, false)));
            }
            return;
        };
        on_main(Box::new(move || {
            dispatch(Event::Async(Box::new(move |app: &mut App| apply(app, &key, &icon))));
        }));
    });
    let task = unsafe { NSURLSession::sharedSession().dataTaskWithRequest_completionHandler(&request, &handler) };
    task.resume();
}

fn apply(app: &mut App, key: &str, icon: &str) {
    let ids: Vec<_> = app.session.tabs.iter().filter(|(_, t)| t.favicon.is_none() && origin(&t.url).as_deref() == Some(key)).map(|(id, _)| *id).collect();
    for id in &ids {
        if let Some(t) = app.session.tabs.get_mut(id) {
            t.favicon = Some(icon.to_string());
        }
        app.mark_tab(*id);
    }
    if !ids.is_empty() {
        app.request_save();
    }
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        if at > 0 && !lower.as_bytes()[at - 1].is_ascii_whitespace() {
            continue;
        }
        let rest = tag[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let value = match rest.chars().next()? {
            q @ ('"' | '\'') => rest[1..].split(q).next()?,
            _ => rest.split(|c: char| c.is_whitespace() || c == '>').next()?,
        };
        return Some(value.replace("&amp;", "&"));
    }
    None
}

pub fn icon_in(html: &str, base: &str) -> Option<String> {
    ranked_icon(html, base, false)
}

pub fn ranked_icon(html: &str, base: &str, touch_first: bool) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let head_end = lower.find("</head").unwrap_or(lower.len());
    let mut best: Option<(u8, String)> = None;
    let mut from = 0;
    while let Some(i) = lower[from..head_end.max(from)].find("<link") {
        let start = from + i;
        let end = lower[start..].find('>').map_or(lower.len(), |e| start + e);
        from = end;
        let tag = &html[start..end];
        let Some(rel) = attr(tag, "rel").map(|r| r.to_ascii_lowercase()) else { continue };
        let rank = match rel.split_whitespace().collect::<Vec<_>>().as_slice() {
            r if r.contains(&"mask-icon") => continue,
            r if r.contains(&"apple-touch-icon") || r.contains(&"apple-touch-icon-precomposed") => if touch_first { 3 } else { 1 },
            r if r.contains(&"icon") => 2,
            _ => continue,
        };
        let Some(href) = attr(tag, "href").filter(|h| !h.is_empty()) else { continue };
        if best.as_ref().is_none_or(|(r, _)| rank > *r) {
            best = Some((rank, href));
        }
    }
    let href = best?.1;
    resolve(&href, base).filter(|u| u.len() <= 4096)
}

fn resolve(href: &str, base: &str) -> Option<String> {
    if href.starts_with("https://") || href.starts_with("http://") || href.starts_with("data:image/") {
        return Some(href.to_string());
    }
    let (scheme, _) = base.split_once("://")?;
    if let Some(rest) = href.strip_prefix("//") {
        return Some(format!("{scheme}://{rest}"));
    }
    let root = origin(base)?;
    if href.starts_with('/') {
        return Some(format!("{root}{href}"));
    }
    let path = base.split(['?', '#']).next().unwrap_or(base);
    let dir = &path[..path.rfind('/').filter(|&i| i >= root.len()).map_or(path.len(), |i| i + 1)];
    let dir = if dir.len() == root.len() { format!("{root}/") } else { dir.to_string() };
    Some(format!("{dir}{href}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_icons() {
        let html = r#"<html><head><link rel="stylesheet" href="a.css"><link rel="apple-touch-icon" href="/touch.png"><LINK REL="shortcut icon" HREF="/fav.ico?v=1&amp;x=2"></head><body><link rel=icon href=/late.png></body>"#;
        assert_eq!(icon_in(html, "https://a.edu/x/y").as_deref(), Some("https://a.edu/fav.ico?v=1&x=2"));
        assert_eq!(icon_in(r#"<link rel="apple-touch-icon" href="t.png">"#, "https://a.edu/x/y").as_deref(), Some("https://a.edu/x/t.png"));
        assert_eq!(icon_in(r#"<link rel='icon' href='//cdn.b.com/i.png'>"#, "https://a.edu").as_deref(), Some("https://cdn.b.com/i.png"));
        assert_eq!(icon_in(r#"<link rel="mask-icon" href="/m.svg">"#, "https://a.edu/"), None);
        assert_eq!(icon_in(r#"<link rel=icon href=f.png>"#, "https://a.edu").as_deref(), Some("https://a.edu/f.png"));
        assert_eq!(icon_in(r#"<link data-rel="x" rel="icon" href="/ok.png">"#, "https://a.edu").as_deref(), Some("https://a.edu/ok.png"));
    }
}
