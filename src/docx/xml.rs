#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    El(El),
    Text(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct El {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl El {
    pub fn new(name: &str) -> El {
        El { name: name.to_string(), ..Default::default() }
    }

    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    pub fn with(mut self, key: &str, value: &str) -> El {
        self.set(key, value);
        self
    }

    pub fn set(&mut self, key: &str, value: &str) {
        match self.attrs.iter_mut().find(|(k, _)| k == key) {
            Some(a) => a.1 = value.to_string(),
            None => self.attrs.push((key.to_string(), value.to_string())),
        }
    }

    pub fn elements(&self) -> impl Iterator<Item = &El> {
        self.children.iter().filter_map(|n| match n {
            Node::El(e) => Some(e),
            Node::Text(_) => None,
        })
    }

    pub fn child(&self, name: &str) -> Option<&El> {
        self.elements().find(|e| e.name == name)
    }

    pub fn child_attr(&self, name: &str, key: &str) -> Option<&str> {
        self.child(name).and_then(|c| c.attr(key))
    }

    pub fn find(&self, name: &str) -> Option<&El> {
        for e in self.elements() {
            if e.name == name {
                return Some(e);
            }
            if let Some(f) = e.find(name) {
                return Some(f);
            }
        }
        None
    }

    pub fn find_all<'a>(&'a self, name: &str, out: &mut Vec<&'a El>) {
        for e in self.elements() {
            if e.name == name {
                out.push(e);
            }
            e.find_all(name, out);
        }
    }

    pub fn text(&self) -> String {
        let mut s = String::new();
        for n in &self.children {
            match n {
                Node::Text(t) => s.push_str(t),
                Node::El(e) => s.push_str(&e.text()),
            }
        }
        s
    }

    pub fn push(&mut self, e: El) {
        self.children.push(Node::El(e));
    }

    pub fn write(&self, out: &mut String) {
        out.push('<');
        out.push_str(&self.name);
        for (k, v) in &self.attrs {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            escape_into(v, true, out);
            out.push('"');
        }
        if self.children.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        for n in &self.children {
            match n {
                Node::Text(t) => escape_into(t, false, out),
                Node::El(e) => e.write(out),
            }
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push('>');
    }

    pub fn to_xml(&self) -> String {
        let mut s = String::new();
        self.write(&mut s);
        s
    }
}

pub fn escape_into(s: &str, attr: bool, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attr => out.push_str("&quot;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
}

pub fn document(el: &El) -> String {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n{}", el.to_xml())
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|e| *e <= 12) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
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
    out
}

pub fn parse(src: &str) -> Result<El, String> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut stack: Vec<El> = vec![El::new("#root")];
    while i < b.len() {
        if b[i] != b'<' {
            let end = src[i..].find('<').map(|e| i + e).unwrap_or(b.len());
            let text = &src[i..end];
            if stack.len() > 1 {
                stack.last_mut().unwrap().children.push(Node::Text(unescape(text)));
            }
            i = end;
            continue;
        }
        let rest = &src[i..];
        if rest.starts_with("<?") {
            i += rest.find("?>").ok_or("bad pi")? + 2;
        } else if rest.starts_with("<!--") {
            i += rest.find("-->").ok_or("bad comment")? + 3;
        } else if rest.starts_with("<![CDATA[") {
            let end = rest.find("]]>").ok_or("bad cdata")?;
            if let Some(top) = stack.last_mut() {
                top.children.push(Node::Text(rest[9..end].to_string()));
            }
            i += end + 3;
        } else if rest.starts_with("<!") {
            i += rest.find('>').ok_or("bad decl")? + 1;
        } else if rest.starts_with("</") {
            let end = rest.find('>').ok_or("bad close")?;
            let name = rest[2..end].trim();
            let el = stack.pop().ok_or("unbalanced")?;
            if el.name != name || stack.is_empty() {
                return Err(format!("mismatched </{name}>"));
            }
            stack.last_mut().unwrap().push(el);
            i += end + 1;
        } else {
            let (el, len, closed) = open_tag(rest)?;
            i += len;
            if closed {
                stack.last_mut().unwrap().push(el);
            } else {
                stack.push(el);
            }
        }
    }
    if stack.len() != 1 {
        return Err("unclosed element".into());
    }
    let root = stack.pop().unwrap();
    root.children.into_iter().find_map(|n| match n {
        Node::El(e) => Some(e),
        Node::Text(_) => None,
    })
    .ok_or_else(|| "empty document".into())
}

fn open_tag(s: &str) -> Result<(El, usize, bool), String> {
    let b = s.as_bytes();
    let mut i = 1;
    while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' && b[i] != b'/' {
        i += 1;
    }
    let mut el = El::new(&s[1..i]);
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            return Err("eof in tag".into());
        }
        if b[i] == b'>' {
            return Ok((el, i + 1, false));
        }
        if b[i] == b'/' {
            if b.get(i + 1) == Some(&b'>') {
                return Ok((el, i + 2, true));
            }
            return Err("bad tag".into());
        }
        let start = i;
        while i < b.len() && b[i] != b'=' && !b[i].is_ascii_whitespace() && b[i] != b'>' {
            i += 1;
        }
        let key = s[start..i].to_string();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if b.get(i) != Some(&b'=') {
            el.attrs.push((key, String::new()));
            continue;
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let q = *b.get(i).ok_or("eof in attr")?;
        if q != b'"' && q != b'\'' {
            return Err("unquoted attr".into());
        }
        let end = s[i + 1..].find(q as char).ok_or("eof in attr")? + i + 1;
        el.attrs.push((key, unescape(&s[i + 1..end])));
        i = end + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let src = r#"<?xml version="1.0"?><a:x xmlns:a="u" v='1 &amp; 2'><b>t &lt;x&gt; &#65;&#x42;</b><c/></a:x>"#;
        let el = parse(src).unwrap();
        assert_eq!(el.name, "a:x");
        assert_eq!(el.attr("v"), Some("1 & 2"));
        assert_eq!(el.child("b").unwrap().text(), "t <x> AB");
        assert_eq!(el.to_xml(), r#"<a:x xmlns:a="u" v="1 &amp; 2"><b>t &lt;x&gt; AB</b><c/></a:x>"#);
    }

    #[test]
    fn rejects_mismatch() {
        assert!(parse("<a><b></a>").is_err());
    }
}
