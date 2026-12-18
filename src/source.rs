use std::cell::RefCell;
use std::collections::BTreeMap;

const KEEP: usize = 8;

thread_local! {
    static SOURCES: RefCell<BTreeMap<u64, (String, String)>> = const { RefCell::new(BTreeMap::new()) };
    static NEXT: RefCell<u64> = const { RefCell::new(0) };
}

pub fn store(url: &str, html: String) -> u64 {
    let id = NEXT.with(|n| {
        let mut n = n.borrow_mut();
        *n += 1;
        *n
    });
    SOURCES.with(|s| {
        let mut s = s.borrow_mut();
        s.insert(id, (url.to_string(), html));
        while s.len() > KEEP {
            let first = *s.keys().next().unwrap();
            s.remove(&first);
        }
    });
    id
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + s.len() / 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

fn span(out: &mut String, class: &str, text: &str) {
    if text.is_empty() {
        return;
    }
    out.push_str("<span class=\"");
    out.push_str(class);
    out.push_str("\">");
    out.push_str(&escape(text));
    out.push_str("</span>");
}

fn tag(out: &mut String, t: &str) {
    let body = &t[1..];
    let (inner, close) = match body.strip_suffix('>') {
        Some(i) => (i, ">"),
        None => (body, ""),
    };
    let name_end = inner.find(|c: char| c.is_whitespace()).unwrap_or(inner.len());
    let (name, mut rest) = inner.split_at(name_end);
    let self_close = rest.ends_with('/');
    if self_close {
        rest = &rest[..rest.len() - 1];
    }
    span(out, "p", "<");
    span(out, "t", name);
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        if b[i].is_ascii_whitespace() {
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            out.push_str(&escape(&rest[start..i]));
        } else if b[i] == b'=' {
            out.push('=');
            i += 1;
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let vs = i;
                i += 1;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                i = (i + 1).min(b.len());
                span(out, "v", &rest[vs..i]);
            } else {
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                span(out, "v", &rest[start + 1..i]);
            }
        } else {
            while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' {
                i += 1;
            }
            span(out, "a", &rest[start..i]);
        }
    }
    if self_close {
        span(out, "p", "/");
    }
    span(out, "p", close);
}

fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let (h, n) = (hay.as_bytes(), needle.as_bytes());
    let mut from = 0;
    while let Some(i) = hay[from..].find('<').map(|i| i + from) {
        if h.len() >= i + n.len() && h[i..i + n.len()].eq_ignore_ascii_case(n) {
            return Some(i);
        }
        from = i + 1;
    }
    None
}

pub fn highlight(src: &str) -> String {
    let mut out = String::with_capacity(src.len() * 2);
    let mut rest = src;
    let mut raw_until: Option<&str> = None;
    while !rest.is_empty() {
        if let Some(end) = raw_until {
            let stop = find_ci(rest, end).unwrap_or(rest.len());
            out.push_str(&escape(&rest[..stop]));
            rest = &rest[stop..];
            raw_until = None;
            continue;
        }
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map(|i| i + 3).unwrap_or(rest.len());
            span(&mut out, "c", &rest[..end]);
            rest = &rest[end..];
        } else if rest.starts_with('<') && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') {
            let mut quote = None;
            let mut end = rest.len();
            for (i, c) in rest.char_indices().skip(1) {
                match (quote, c) {
                    (None, '"' | '\'') => quote = Some(c),
                    (Some(q), c) if c == q => quote = None,
                    (None, '>') => {
                        end = i + 1;
                        break;
                    }
                    _ => {}
                }
            }
            let t = &rest[..end];
            if t.starts_with("<!") {
                span(&mut out, "d", t);
            } else {
                tag(&mut out, t);
            }
            let lower = t.to_ascii_lowercase();
            if lower.starts_with("<script") && !lower.ends_with("/>") {
                raw_until = Some("</script");
            } else if lower.starts_with("<style") {
                raw_until = Some("</style");
            }
            rest = &rest[end..];
        } else {
            let first = rest.chars().next().map_or(1, |c| c.len_utf8());
            let end = rest[first..].find('<').map(|i| i + first).unwrap_or(rest.len());
            out.push_str(&escape(&rest[..end]));
            rest = &rest[end..];
        }
    }
    out
}

fn rows(highlighted: &str) -> String {
    let mut out = String::with_capacity(highlighted.len() + highlighted.len() / 4);
    let mut open: Option<&str> = None;
    for line in highlighted.split('\n') {
        out.push_str("<div class=\"l\"><code>");
        if let Some(class) = open {
            out.push_str(&format!("<span class=\"{class}\">"));
        }
        out.push_str(line);
        let last_open = line.rfind("<span class=\"");
        let last_close = line.rfind("</span>");
        open = match (last_open, last_close) {
            (Some(o), c) if c.is_none_or(|c| c < o) => line[o + 13..].split('"').next(),
            (None, None) => open,
            _ => None,
        };
        if open.is_some() {
            out.push_str("</span>");
        }
        out.push_str("</code></div>");
    }
    out
}

pub fn page(id: u64) -> String {
    let entry = SOURCES.with(|s| s.borrow().get(&id).cloned());
    let (url, body) = match entry {
        Some((url, html)) => (url, rows(&highlight(&html))),
        None => (String::new(), rows("<span class=\"c\">This source is no longer available. Open the page and choose View Source again.</span>")),
    };
    let host = crate::util::host_of(&url).to_string();
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><title>Source of {title}</title><style>
:root {{ color-scheme: light dark; --bg: #ffffff; --fg: #1d1d1f; --fg2: #8a8a8e; --bar: #f6f6f7; --rule: rgba(0,0,0,.08); --t: #b4366a; --a: #8a5a00; --v: #1f6f43; --c: #8a8a8e; --d: #6b52b0; }}
@media (prefers-color-scheme: dark) {{ :root {{ --bg: #1c1c1e; --fg: #e5e5e7; --fg2: #7c7c80; --bar: #232325; --rule: rgba(255,255,255,.08); --t: #ff7aa8; --a: #f0b45c; --v: #8bd5a4; --c: #7c7c80; --d: #b7a2ff; }} }}
html, body {{ margin: 0; background: var(--bg); color: var(--fg); }}
header {{ position: sticky; top: 0; display: flex; align-items: center; gap: 10px; height: 40px; padding: 0 16px; background: var(--bar); border-bottom: 1px solid var(--rule); font: 500 12.5px -apple-system, sans-serif; color: var(--fg2); z-index: 1; }}
header a {{ color: var(--fg); text-decoration: none; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }}
.code {{ padding: 12px 0 40px; font: 12px/1.6 ui-monospace, SFMono-Regular, Menlo, monospace; counter-reset: line; tab-size: 4; }}
.l {{ display: grid; grid-template-columns: 56px 1fr; }}
.l::before {{ counter-increment: line; content: counter(line); text-align: right; padding-right: 14px; color: var(--fg2); opacity: .7; user-select: none; -webkit-user-select: none; border-right: 1px solid var(--rule); }}
.l > code {{ font: inherit; padding: 0 16px; white-space: pre-wrap; overflow-wrap: anywhere; min-height: 1.6em; }}
.t {{ color: var(--t); }} .a {{ color: var(--a); }} .v {{ color: var(--v); }} .c {{ color: var(--c); font-style: italic; }} .d {{ color: var(--d); }} .p {{ color: var(--fg2); }}
</style></head><body><header><span>Source</span><a href="{href}">{url}</a></header><div class="code">{body}</div></body></html>"#,
        title = escape(if host.is_empty() { "page" } else { &host }),
        href = escape(&url),
        url = escape(&url),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_reopen_spans() {
        let r = rows("<span class=\"c\">a\nb</span>\nc");
        assert_eq!(r, "<div class=\"l\"><code><span class=\"c\">a</span></code></div><div class=\"l\"><code><span class=\"c\">b</span></code></div><div class=\"l\"><code>c</code></div>");
    }

    #[test]
    fn highlights_tags() {
        let h = highlight("<a href=\"x\">hi &amp;</a><!-- c --><script>if (a < b) {}</script>");
        assert!(h.contains("<span class=\"t\">a</span>"));
        assert!(h.contains("<span class=\"a\">href</span>=<span class=\"v\">&quot;x&quot;</span>"));
        assert!(h.contains("hi &amp;amp;"));
        assert!(h.contains("<span class=\"c\">&lt;!-- c --&gt;</span>"));
        assert!(h.contains("if (a &lt; b) {}"));
    }
}
