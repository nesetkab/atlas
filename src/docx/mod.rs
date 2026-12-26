pub mod xml;
pub mod zip;

use serde_json::{json, Value};
use std::collections::HashMap;
use xml::{El, Node};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL_HYPERLINK: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
const REL_IMAGE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
const REL_STYLES: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";
const REL_NUMBERING: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering";
const REL_DOC: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
const CT_NUMBERING: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";
const CT_STYLES: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml";
const CT_DOC: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";

pub struct Loaded {
    pub html: String,
    pub css: String,
    pub page: Value,
}

struct Package {
    entries: Vec<zip::Entry>,
}

impl Package {
    fn open(bytes: &[u8]) -> Result<Package, String> {
        Ok(Package { entries: zip::read(bytes)? })
    }

    fn get(&self, name: &str) -> Option<&[u8]> {
        self.entries.iter().find(|e| e.name == name).map(|e| e.data.as_slice())
    }

    fn xml(&self, name: &str) -> Option<El> {
        self.get(name).and_then(|b| xml::parse(&String::from_utf8_lossy(b)).ok())
    }

    fn put(&mut self, name: &str, data: Vec<u8>) {
        match self.entries.iter_mut().find(|e| e.name == name) {
            Some(e) => e.data = data,
            None => self.entries.push(zip::Entry { name: name.to_string(), data }),
        }
    }

    fn main_part(&self) -> String {
        self.xml("_rels/.rels")
            .and_then(|r| r.elements().find(|e| e.attr("Type") == Some(REL_DOC)).and_then(|e| e.attr("Target")).map(|t| t.trim_start_matches('/').to_string()))
            .unwrap_or_else(|| "word/document.xml".into())
    }
}

fn split_part(part: &str) -> (String, String) {
    match part.rsplit_once('/') {
        Some((dir, file)) => (format!("{dir}/"), file.to_string()),
        None => (String::new(), part.to_string()),
    }
}

fn rels_name(part: &str) -> String {
    let (dir, file) = split_part(part);
    format!("{dir}_rels/{file}.rels")
}

fn resolve(dir: &str, target: &str) -> String {
    if let Some(abs) = target.strip_prefix('/') {
        return abs.to_string();
    }
    let mut parts: Vec<&str> = dir.trim_end_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    for seg in target.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}

#[derive(Default, Clone)]
struct Fmt {
    b: Option<bool>,
    i: Option<bool>,
    u: Option<bool>,
    s: Option<bool>,
    color: Option<String>,
    bg: Option<String>,
    size: Option<f64>,
    font: Option<String>,
    va: Option<String>,
}

impl Fmt {
    fn from(rpr: Option<&El>, theme: &Theme) -> Fmt {
        let Some(r) = rpr else { return Fmt::default() };
        let on = |name: &str| r.child(name).map(|e| !matches!(e.attr("w:val"), Some("0" | "false" | "off")));
        let font = r.child("w:rFonts").and_then(|f| {
            f.attr("w:ascii").or(f.attr("w:hAnsi")).map(String::from).or_else(|| {
                f.attr("w:asciiTheme").map(|t| if t.starts_with("major") { theme.major.clone() } else { theme.minor.clone() }).filter(|s| !s.is_empty())
            })
        });
        let bg = r
            .child("w:highlight")
            .and_then(|h| h.attr("w:val"))
            .and_then(highlight_hex)
            .map(String::from)
            .or_else(|| r.child("w:shd").and_then(|s| s.attr("w:fill")).and_then(hex6));
        Fmt {
            b: on("w:b"),
            i: on("w:i"),
            u: r.child("w:u").map(|u| u.attr("w:val") != Some("none")),
            s: on("w:strike").or(on("w:dstrike")),
            color: r.child_attr("w:color", "w:val").and_then(hex6),
            bg,
            size: r.child_attr("w:sz", "w:val").and_then(|v| v.parse::<f64>().ok()).map(|v| v / 2.0),
            font,
            va: r.child_attr("w:vertAlign", "w:val").filter(|v| *v != "baseline").map(String::from),
        }
    }

    fn under(&self, base: &Fmt) -> Fmt {
        Fmt {
            b: self.b.or(base.b),
            i: self.i.or(base.i),
            u: self.u.or(base.u),
            s: self.s.or(base.s),
            color: self.color.clone().or(base.color.clone()),
            bg: self.bg.clone().or(base.bg.clone()),
            size: self.size.or(base.size),
            font: self.font.clone().or(base.font.clone()),
            va: self.va.clone().or(base.va.clone()),
        }
    }

    fn css(&self) -> String {
        let mut s = String::new();
        if let Some(b) = self.b {
            s += if b { "font-weight:bold;" } else { "font-weight:normal;" };
        }
        if let Some(i) = self.i {
            s += if i { "font-style:italic;" } else { "font-style:normal;" };
        }
        let deco: Vec<&str> = [(self.u == Some(true), "underline"), (self.s == Some(true), "line-through")].iter().filter(|x| x.0).map(|x| x.1).collect();
        if !deco.is_empty() {
            s += &format!("text-decoration:{};", deco.join(" "));
        }
        if let Some(c) = &self.color {
            s += &format!("color:#{c};");
        }
        if let Some(c) = &self.bg {
            s += &format!("background-color:#{c};");
        }
        if let Some(z) = self.size {
            s += &format!("font-size:{z}pt;");
        }
        if let Some(f) = &self.font {
            s += &format!("font-family:{};", css_font(f));
        }
        match self.va.as_deref() {
            Some("superscript") => s += "vertical-align:super;",
            Some("subscript") => s += "vertical-align:sub;",
            _ => {}
        }
        s
    }
}

fn css_font(f: &str) -> String {
    let clean: String = f.chars().filter(|c| !matches!(c, '"' | '\'' | ';' | '<' | '>' | '{' | '}')).collect();
    let lower = clean.to_lowercase();
    let serif = ["times", "cambria", "georgia", "garamond", "serif", "book", "palatino", "baskerville", "minion"].iter().any(|s| lower.contains(s)) && !lower.contains("sans");
    let mono = ["courier", "consolas", "mono", "menlo"].iter().any(|s| lower.contains(s));
    let fallback = if mono {
        "Menlo, monospace"
    } else if serif {
        "Georgia, 'Times New Roman', serif"
    } else {
        "'Helvetica Neue', Helvetica, Arial, sans-serif"
    };
    format!("'{clean}', {fallback}")
}

fn highlight_hex(name: &str) -> Option<&'static str> {
    Some(match name {
        "yellow" => "FFFF00",
        "green" => "00FF00",
        "cyan" => "00FFFF",
        "magenta" => "FF00FF",
        "blue" => "0000FF",
        "red" => "FF0000",
        "darkBlue" => "000080",
        "darkCyan" => "008080",
        "darkGreen" => "008000",
        "darkMagenta" => "800080",
        "darkRed" => "800000",
        "darkYellow" => "808000",
        "darkGray" => "808080",
        "lightGray" => "C0C0C0",
        "black" => "000000",
        "white" => "FFFFFF",
        _ => return None,
    })
}

#[derive(Default)]
struct Theme {
    major: String,
    minor: String,
}

struct Style {
    name: String,
    based: Option<String>,
    kind: String,
    rpr: Option<El>,
    ppr: Option<El>,
}

#[derive(Default)]
struct Styles {
    map: HashMap<String, Style>,
    default_para: Option<String>,
    defaults_rpr: Option<El>,
    defaults_ppr: Option<El>,
}

impl Styles {
    fn parse(root: Option<El>) -> Styles {
        let mut s = Styles::default();
        let Some(root) = root else { return s };
        if let Some(d) = root.child("w:docDefaults") {
            s.defaults_rpr = d.child("w:rPrDefault").and_then(|r| r.child("w:rPr")).cloned();
            s.defaults_ppr = d.child("w:pPrDefault").and_then(|r| r.child("w:pPr")).cloned();
        }
        for st in root.elements().filter(|e| e.name == "w:style") {
            let Some(id) = st.attr("w:styleId") else { continue };
            let kind = st.attr("w:type").unwrap_or("paragraph").to_string();
            if kind == "paragraph" && matches!(st.attr("w:default"), Some("1" | "true")) {
                s.default_para = Some(id.to_string());
            }
            s.map.insert(
                id.to_string(),
                Style {
                    name: st.child_attr("w:name", "w:val").unwrap_or(id).to_lowercase(),
                    based: st.child_attr("w:basedOn", "w:val").map(String::from),
                    kind,
                    rpr: st.child("w:rPr").cloned(),
                    ppr: st.child("w:pPr").cloned(),
                },
            );
        }
        s
    }

    fn chain(&self, id: &str) -> Vec<&Style> {
        let mut out = Vec::new();
        let mut cur = Some(id.to_string());
        while let Some(c) = cur {
            let Some(st) = self.map.get(&c) else { break };
            if out.len() > 12 {
                break;
            }
            out.push(st);
            cur = st.based.clone();
        }
        out
    }

    fn fmt(&self, id: &str, theme: &Theme) -> Fmt {
        let mut f = Fmt::default();
        for st in self.chain(id) {
            f = f.under(&Fmt::from(st.rpr.as_ref(), theme));
        }
        f
    }

    fn ppr_value<'a>(&'a self, id: &str, name: &str) -> Option<&'a El> {
        self.chain(id).into_iter().find_map(|st| st.ppr.as_ref().and_then(|p| p.child(name)))
    }

    fn tag(&self, id: &str) -> Option<&'static str> {
        let name = self.map.get(id).map(|s| s.name.as_str()).unwrap_or("");
        let key = if name.is_empty() { id.to_lowercase() } else { name.replace(' ', "") };
        Some(match key.as_str() {
            "title" => "h1",
            "heading1" => "h2",
            "heading2" => "h3",
            "heading3" => "h4",
            _ => return None,
        })
    }

    fn id_for(&self, tag: &str) -> Option<String> {
        let mut ids: Vec<&String> = self.map.keys().collect();
        ids.sort();
        ids.into_iter().find(|id| self.map[*id].kind == "paragraph" && self.tag(id) == Some(tag)).cloned()
    }

    fn id_named(&self, name: &str, kind: &str) -> Option<String> {
        let mut ids: Vec<&String> = self.map.keys().collect();
        ids.sort();
        ids.into_iter().find(|id| self.map[*id].kind == kind && self.map[*id].name == name).cloned()
    }
}

struct Rel {
    kind: String,
    target: String,
    external: bool,
}

struct Reader<'a> {
    pkg: &'a Package,
    dir: String,
    rels: HashMap<String, Rel>,
    styles: Styles,
    theme: Theme,
    lists: HashMap<String, Vec<String>>,
    used_styles: Vec<String>,
    field_depth: usize,
    field_result: bool,
    field_raw: String,
    field_text: String,
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

fn twips_pt(v: Option<&str>) -> Option<f64> {
    v.and_then(|v| v.parse::<f64>().ok()).map(|v| (v / 20.0 * 100.0).round() / 100.0)
}

fn mime_for(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

fn raw_chip(xml: &str, label: &str, class: &str) -> String {
    format!("<span class=\"chip {class}\" contenteditable=\"false\" data-raw=\"{}\">{}</span>", esc(xml), esc(label))
}

impl<'a> Reader<'a> {
    fn new(pkg: &'a Package) -> Reader<'a> {
        let main = pkg.main_part();
        let (dir, _) = split_part(&main);
        let mut rels = HashMap::new();
        if let Some(r) = pkg.xml(&rels_name(&main)) {
            for e in r.elements() {
                if let (Some(id), Some(t)) = (e.attr("Id"), e.attr("Target")) {
                    rels.insert(
                        id.to_string(),
                        Rel { kind: e.attr("Type").unwrap_or("").to_string(), target: t.to_string(), external: e.attr("TargetMode") == Some("External") },
                    );
                }
            }
        }
        let part = |kind: &str| rels.values().find(|r| r.kind.ends_with(kind)).map(|r| resolve(&dir, &r.target));
        let styles = Styles::parse(part("/styles").and_then(|p| pkg.xml(&p)));
        let mut theme = Theme::default();
        if let Some(t) = part("/theme").and_then(|p| pkg.xml(&p)) {
            let latin = |n: &str| t.find(n).and_then(|f| f.child("a:latin")).and_then(|l| l.attr("typeface")).unwrap_or("").to_string();
            theme.major = latin("a:majorFont");
            theme.minor = latin("a:minorFont");
        }
        let mut lists = HashMap::new();
        if let Some(n) = part("/numbering").and_then(|p| pkg.xml(&p)) {
            let mut abstracts: HashMap<String, Vec<String>> = HashMap::new();
            for a in n.elements().filter(|e| e.name == "w:abstractNum") {
                let mut fmts = vec![String::from("bullet"); 9];
                for lvl in a.elements().filter(|e| e.name == "w:lvl") {
                    let i = lvl.attr("w:ilvl").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
                    if i < 9 {
                        fmts[i] = lvl.child_attr("w:numFmt", "w:val").unwrap_or("decimal").to_string();
                    }
                }
                if let Some(id) = a.attr("w:abstractNumId") {
                    abstracts.insert(id.to_string(), fmts);
                }
            }
            for num in n.elements().filter(|e| e.name == "w:num") {
                if let (Some(id), Some(abs)) = (num.attr("w:numId"), num.child_attr("w:abstractNumId", "w:val")) {
                    if let Some(f) = abstracts.get(abs) {
                        lists.insert(id.to_string(), f.clone());
                    }
                }
            }
        }
        Reader { pkg, dir, rels, styles, theme, lists, used_styles: Vec::new(), field_depth: 0, field_result: false, field_raw: String::new(), field_text: String::new() }
    }

    fn para_style<'b>(&self, p: &'b El) -> Option<&'b str> {
        p.child("w:pPr").and_then(|pp| pp.child_attr("w:pStyle", "w:val"))
    }

    fn list_info(&self, p: &El) -> Option<(String, usize, &'static str)> {
        let direct = p.child("w:pPr").and_then(|pp| pp.child("w:numPr"));
        let style_num = self.para_style(p).and_then(|s| self.styles.ppr_value(s, "w:numPr"));
        let np = direct.or(style_num)?;
        let id = np.child_attr("w:numId", "w:val").or_else(|| style_num.and_then(|s| s.child_attr("w:numId", "w:val")))?;
        if id == "0" {
            return None;
        }
        let lvl = np.child_attr("w:ilvl", "w:val").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(8);
        let fmt = self.lists.get(id).and_then(|f| f.get(lvl)).map(String::as_str).unwrap_or("bullet");
        Some((id.to_string(), lvl, if fmt == "bullet" || fmt == "none" { "ul" } else { "ol" }))
    }

    fn flatten<'b>(&self, parent: &'b El, out: &mut Vec<&'b El>) {
        for e in parent.elements() {
            match e.name.as_str() {
                "w:sdt" => {
                    if let Some(c) = e.child("w:sdtContent") {
                        self.flatten(c, out);
                    }
                }
                "w:customXml" | "w:ins" | "w:moveTo" => self.flatten(e, out),
                "w:sectPr" | "w:bookmarkStart" | "w:bookmarkEnd" | "w:proofErr" | "w:permStart" | "w:permEnd" | "w:commentRangeStart" | "w:commentRangeEnd" | "w:del" | "w:moveFrom" | "w:tcPr" | "w:trPr" | "w:tblPr" => {}
                _ => out.push(e),
            }
        }
    }

    fn blocks(&mut self, parent: &El, out: &mut String) {
        let mut items = Vec::new();
        self.flatten(parent, &mut items);
        let mut i = 0;
        while i < items.len() {
            let e = items[i];
            match e.name.as_str() {
                "w:p" if self.list_info(e).is_some() => {
                    let mut group = Vec::new();
                    while i < items.len() && items[i].name == "w:p" {
                        let Some(info) = self.list_info(items[i]) else { break };
                        group.push((items[i], info));
                        i += 1;
                    }
                    self.list(&group, out);
                    continue;
                }
                "w:p" => self.para(e, out, None),
                "w:tbl" => self.table(e, out),
                _ => {
                    let label = if e.name.starts_with("m:") { "Equation" } else { "Embedded content" };
                    out.push_str(&format!("<div class=\"chip block\" contenteditable=\"false\" data-raw=\"{}\">{label}</div>", esc(&e.to_xml())));
                }
            }
            i += 1;
        }
    }

    fn list(&mut self, group: &[(&El, (String, usize, &'static str))], out: &mut String) {
        let mut stack: Vec<(usize, &str, String)> = Vec::new();
        for (p, (num, lvl, tag)) in group {
            while stack.last().is_some_and(|t| t.0 > *lvl) {
                let (_, t, _) = stack.pop().unwrap();
                out.push_str(&format!("</li></{t}>"));
            }
            let same = stack.last().is_some_and(|t| t.0 == *lvl && t.1 == *tag && t.2 == *num);
            let level_match = stack.last().is_some_and(|t| t.0 == *lvl);
            if same {
                out.push_str("</li>");
            } else {
                if level_match {
                    let (_, t, _) = stack.pop().unwrap();
                    out.push_str(&format!("</li></{t}>"));
                }
                out.push_str(&format!("<{tag} data-num=\"{}\">", esc(num)));
                stack.push((*lvl, tag, num.clone()));
            }
            self.para(p, out, Some("li"));
        }
        while let Some((_, t, _)) = stack.pop() {
            out.push_str(&format!("</li></{t}>"));
        }
    }

    fn para(&mut self, p: &El, out: &mut String, as_tag: Option<&str>) {
        let ppr = p.child("w:pPr");
        let style = self.para_style(p).map(String::from);
        let heading = style.as_deref().and_then(|s| self.styles.tag(s));
        let tag = as_tag.or(heading).unwrap_or("p");
        let mut attrs = String::new();
        if let Some(s) = style.as_deref().filter(|s| heading.is_none() && Some(*s) != self.styles.default_para.as_deref()) {
            attrs += &format!(" data-style=\"{}\"", esc(s));
            if !self.used_styles.iter().any(|u| u == s) {
                self.used_styles.push(s.to_string());
            }
        }
        if let Some(pp) = ppr {
            let mut rest = El::new("w:pPr");
            rest.attrs = pp.attrs.clone();
            for c in pp.elements().filter(|c| !matches!(c.name.as_str(), "w:pStyle" | "w:numPr" | "w:jc")) {
                rest.push(c.clone());
            }
            if !rest.children.is_empty() {
                attrs += &format!(" data-ppr=\"{}\"", esc(&rest.to_xml()));
            }
            let align = match pp.child_attr("w:jc", "w:val") {
                Some("center") => Some("center"),
                Some("right" | "end") => Some("right"),
                Some("both" | "distribute") => Some("justify"),
                Some("left" | "start") => Some("left"),
                _ => None,
            };
            if let Some(a) = align {
                attrs += &format!(" style=\"text-align:{a}\"");
            }
        }
        let mut body = String::new();
        self.inline(p, &mut body, &Fmt::default());
        if as_tag == Some("li") {
            out.push_str(&format!("<li{attrs}>{body}"));
            if body.is_empty() || body.ends_with("<br>") {
                out.push_str("<br>");
            }
            return;
        }
        if body.is_empty() || body.ends_with("<br>") {
            body.push_str("<br>");
        }
        out.push_str(&format!("<{tag}{attrs}>{body}</{tag}>"));
    }

    fn collecting(&self) -> bool {
        self.field_depth > 0
    }

    fn inline(&mut self, parent: &El, out: &mut String, base: &Fmt) {
        for e in parent.elements() {
            match e.name.as_str() {
                "w:r" => self.run(e, out, base),
                "w:hyperlink" if !self.collecting() => {
                    let href = e
                        .attr("r:id")
                        .and_then(|id| self.rels.get(id))
                        .map(|r| r.target.clone())
                        .or_else(|| e.attr("w:anchor").map(|a| format!("#{a}")));
                    match href {
                        Some(h) => {
                            out.push_str(&format!("<a href=\"{}\">", esc(&h)));
                            self.inline(e, out, base);
                            out.push_str("</a>");
                        }
                        None => self.inline(e, out, base),
                    }
                }
                "w:pPr" | "w:proofErr" | "w:permStart" | "w:permEnd" | "w:commentRangeStart" | "w:commentRangeEnd" | "w:del" | "w:moveFrom" | "w:moveFromRangeStart" | "w:moveFromRangeEnd" | "w:moveToRangeStart" | "w:moveToRangeEnd" => {}
                "w:bookmarkStart" | "w:bookmarkEnd" => {
                    if self.collecting() {
                        self.field_raw.push_str(&e.to_xml());
                    }
                }
                "w:sdt" => {
                    if let Some(c) = e.child("w:sdtContent") {
                        self.inline(c, out, base);
                    }
                }
                "m:oMath" | "m:oMathPara" => out.push_str(&raw_chip(&e.to_xml(), "Equation", "obj")),
                _ if self.collecting() => self.field_raw.push_str(&e.to_xml()),
                _ => self.inline(e, out, base),
            }
        }
    }

    fn field_char(&mut self, r: &El, kind: &str, out: &mut String) {
        match kind {
            "begin" => {
                if self.field_depth == 0 {
                    self.field_raw.clear();
                    self.field_text.clear();
                    self.field_result = false;
                }
                self.field_depth += 1;
                self.field_raw.push_str(&r.to_xml());
            }
            "separate" => {
                if self.field_depth == 1 {
                    self.field_result = true;
                }
                self.field_raw.push_str(&r.to_xml());
            }
            _ => {
                self.field_raw.push_str(&r.to_xml());
                self.field_depth = self.field_depth.saturating_sub(1);
                if self.field_depth == 0 {
                    self.flush_field(out);
                }
            }
        }
    }

    fn flush_field(&mut self, out: &mut String) {
        if self.field_raw.is_empty() {
            return;
        }
        let label = if self.field_text.trim().is_empty() { "Field".to_string() } else { self.field_text.clone() };
        out.push_str(&raw_chip(&self.field_raw, &label, "fld"));
        self.field_raw.clear();
        self.field_text.clear();
    }

    fn run(&mut self, r: &El, out: &mut String, base: &Fmt) {
        if let Some(kind) = r.child("w:fldChar").and_then(|f| f.attr("w:fldCharType")) {
            let kind = kind.to_string();
            self.field_char(r, &kind, out);
            return;
        }
        if self.collecting() {
            if self.field_result && self.field_depth == 1 {
                for t in r.elements().filter(|e| e.name == "w:t") {
                    self.field_text.push_str(&t.text());
                }
            }
            self.field_raw.push_str(&r.to_xml());
            return;
        }
        let rpr = r.child("w:rPr");
        let mut fmt = Fmt::from(rpr, &self.theme);
        if let Some(cs) = rpr.and_then(|p| p.child_attr("w:rStyle", "w:val")) {
            let is_link = self.styles.map.get(cs).is_some_and(|s| s.name == "hyperlink");
            if !is_link {
                fmt = fmt.under(&self.styles.fmt(cs, &self.theme));
            }
        }
        let fmt = fmt.under(base);
        let css = fmt.css();
        let mut text = String::new();
        let flush = |text: &mut String, out: &mut String| {
            if text.is_empty() {
                return;
            }
            if css.is_empty() {
                out.push_str(text);
            } else {
                out.push_str(&format!("<span style=\"{css}\">{text}</span>"));
            }
            text.clear();
        };
        let rpr_xml = rpr.map(|p| p.to_xml()).unwrap_or_default();
        let wrap = |inner: &El| format!("<w:r>{rpr_xml}{}</w:r>", inner.to_xml());
        for c in r.elements() {
            match c.name.as_str() {
                "w:t" => text.push_str(&esc(&c.text())),
                "w:tab" | "w:ptab" => text.push('\t'),
                "w:noBreakHyphen" => text.push('\u{2011}'),
                "w:br" | "w:cr" => match c.attr("w:type") {
                    Some("page" | "column") => {
                        flush(&mut text, out);
                        out.push_str(&raw_chip(&wrap(c), "Page break", "pb"));
                    }
                    _ => {
                        flush(&mut text, out);
                        out.push_str("<br>");
                    }
                },
                "w:drawing" | "w:pict" | "mc:AlternateContent" | "w:object" => {
                    flush(&mut text, out);
                    out.push_str(&self.object(c, &wrap(c)));
                }
                "w:footnoteReference" | "w:endnoteReference" => {
                    flush(&mut text, out);
                    out.push_str(&raw_chip(&wrap(c), "*", "note"));
                }
                "w:sym" => {
                    flush(&mut text, out);
                    let ch = c.attr("w:char").and_then(|h| u32::from_str_radix(h.trim_start_matches("F0").trim_start_matches("f0"), 16).ok()).and_then(char::from_u32).map(String::from).unwrap_or_else(|| "?".into());
                    out.push_str(&raw_chip(&wrap(c), &ch, "sym"));
                }
                _ => {}
            }
        }
        flush(&mut text, out);
    }

    fn object(&self, e: &El, raw: &str) -> String {
        let blip = e.find("a:blip").and_then(|b| b.attr("r:embed")).or_else(|| e.find("v:imagedata").and_then(|v| v.attr("r:id")));
        let image = blip.and_then(|id| self.rels.get(id)).filter(|r| !r.external).and_then(|r| {
            let path = resolve(&self.dir, &r.target);
            self.pkg.get(&path).map(|b| (mime_for(&path), b))
        });
        let Some((mime, bytes)) = image else {
            let label = if e.find("c:chart").is_some() { "Chart" } else if e.find("wps:txbx").is_some() || e.find("v:textbox").is_some() { "Text box" } else { "Object" };
            return raw_chip(raw, label, "obj");
        };
        let ext = e.find("wp:extent");
        let px = |k: &str| ext.and_then(|x| x.attr(k)).and_then(|v| v.parse::<f64>().ok()).map(|v| (v / 9525.0).round());
        let size = match (px("cx"), px("cy")) {
            (Some(w), Some(h)) if w > 0.0 && h > 0.0 => format!(" width=\"{w}\" height=\"{h}\""),
            _ => String::new(),
        };
        format!("<img src=\"data:{mime};base64,{}\"{size} data-raw=\"{}\">", zip::b64_encode(bytes), esc(raw))
    }

    fn table(&mut self, t: &El, out: &mut String) {
        let mut attrs = String::new();
        if let Some(p) = t.child("w:tblPr") {
            attrs += &format!(" data-tblpr=\"{}\"", esc(&p.to_xml()));
        }
        if let Some(g) = t.child("w:tblGrid") {
            attrs += &format!(" data-grid=\"{}\"", esc(&g.to_xml()));
        }
        out.push_str(&format!("<table{attrs}><tbody>"));
        let mut rows = Vec::new();
        self.flatten_rows(t, &mut rows);
        for tr in rows {
            let ra = tr.child("w:trPr").map(|p| format!(" data-trpr=\"{}\"", esc(&p.to_xml()))).unwrap_or_default();
            out.push_str(&format!("<tr{ra}>"));
            let mut cells = Vec::new();
            self.flatten_cells(tr, &mut cells);
            for tc in cells {
                let mut ca = String::new();
                if let Some(p) = tc.child("w:tcPr") {
                    ca += &format!(" data-tcpr=\"{}\"", esc(&p.to_xml()));
                    if let Some(span) = p.child_attr("w:gridSpan", "w:val").filter(|s| *s != "1") {
                        ca += &format!(" colspan=\"{}\"", esc(span));
                    }
                    if let Some(w) = p.child("w:tcW").filter(|w| w.attr("w:type") == Some("dxa")).and_then(|w| twips_pt(w.attr("w:w"))) {
                        ca += &format!(" style=\"width:{w}pt\"");
                    }
                }
                out.push_str(&format!("<td{ca}>"));
                self.blocks(tc, out);
                out.push_str("</td>");
            }
            out.push_str("</tr>");
        }
        out.push_str("</tbody></table>");
    }

    fn flatten_rows<'b>(&self, t: &'b El, out: &mut Vec<&'b El>) {
        for e in t.elements() {
            match e.name.as_str() {
                "w:tr" => out.push(e),
                "w:sdt" => {
                    if let Some(c) = e.child("w:sdtContent") {
                        self.flatten_rows(c, out);
                    }
                }
                "w:customXml" => self.flatten_rows(e, out),
                _ => {}
            }
        }
    }

    fn flatten_cells<'b>(&self, tr: &'b El, out: &mut Vec<&'b El>) {
        for e in tr.elements() {
            match e.name.as_str() {
                "w:tc" => out.push(e),
                "w:sdt" => {
                    if let Some(c) = e.child("w:sdtContent") {
                        self.flatten_cells(c, out);
                    }
                }
                "w:customXml" => self.flatten_cells(e, out),
                _ => {}
            }
        }
    }

    fn css(&self) -> String {
        let theme = &self.theme;
        let mut base = Fmt::from(self.styles.defaults_rpr.as_ref(), theme);
        if let Some(d) = &self.styles.default_para {
            base = self.styles.fmt(d, theme).under(&base);
        }
        let spacing = |ppr: Option<&El>| -> String {
            let Some(sp) = ppr.and_then(|p| p.child("w:spacing")) else { return String::new() };
            let mut s = String::new();
            if let Some(a) = twips_pt(sp.attr("w:after")) {
                s += &format!("margin-bottom:{a}pt;");
            }
            if let Some(b) = twips_pt(sp.attr("w:before")) {
                s += &format!("margin-top:{b}pt;");
            }
            if let Some(l) = sp.attr("w:line").and_then(|l| l.parse::<f64>().ok()) {
                if matches!(sp.attr("w:lineRule"), None | Some("auto")) {
                    s += &format!("line-height:{:.2};", (l / 240.0 * 1.15).max(1.0));
                }
            }
            s
        };
        let mut css = format!(".page{{{}}}\n", Fmt { b: None, i: None, u: None, s: None, bg: None, va: None, ..base.clone() }.css());
        let mut para_spacing = spacing(self.styles.defaults_ppr.as_ref());
        if let Some(d) = &self.styles.default_para {
            if let Some(s) = self.styles.chain(d).into_iter().find_map(|st| st.ppr.as_ref().filter(|p| p.child("w:spacing").is_some())) {
                para_spacing = spacing(Some(s));
            }
        }
        if !para_spacing.is_empty() {
            css += &format!(".page p,.page li{{{para_spacing}}}\n");
        }
        let mut rule = |sel: String, id: &str| {
            let f = self.styles.fmt(id, theme);
            let mut body = f.css();
            if let Some(a) = self.styles.ppr_value(id, "w:jc").and_then(|j| j.attr("w:val")) {
                let a = match a {
                    "center" => "center",
                    "right" | "end" => "right",
                    "both" => "justify",
                    _ => "left",
                };
                body += &format!("text-align:{a};");
            }
            if let Some(sp) = self.styles.chain(id).into_iter().find_map(|st| st.ppr.as_ref().filter(|p| p.child("w:spacing").is_some())) {
                body += &spacing(Some(sp));
            }
            if !body.is_empty() {
                css += &format!("{sel}{{{body}}}\n");
            }
        };
        for tag in ["h1", "h2", "h3", "h4"] {
            if let Some(id) = self.styles.id_for(tag) {
                rule(format!(".page {tag}"), &id);
            }
        }
        for id in &self.used_styles {
            rule(format!(".page [data-style=\"{}\"]", id.replace(['"', '\\'], "")), id);
        }
        css
    }
}

pub fn read(bytes: &[u8]) -> Result<Loaded, String> {
    let pkg = Package::open(bytes)?;
    let main = pkg.main_part();
    let doc = pkg.xml(&main).ok_or("This file isn't a Word document")?;
    let body = doc.child("w:body").ok_or("This document has no body")?;
    let mut r = Reader::new(&pkg);
    let mut html = String::new();
    r.blocks(body, &mut html);
    if r.collecting() {
        r.field_depth = 0;
        r.flush_field(&mut html);
    }
    if html.is_empty() {
        html.push_str("<p><br></p>");
    }
    let sect = body.child("w:sectPr");
    let pg = sect.and_then(|s| s.child("w:pgSz"));
    let mar = sect.and_then(|s| s.child("w:pgMar"));
    let page = json!({
        "width": pg.and_then(|p| twips_pt(p.attr("w:w"))).unwrap_or(612.0),
        "left": mar.and_then(|m| twips_pt(m.attr("w:left"))).unwrap_or(72.0),
        "right": mar.and_then(|m| twips_pt(m.attr("w:right"))).unwrap_or(72.0),
        "top": mar.and_then(|m| twips_pt(m.attr("w:top"))).unwrap_or(72.0),
    });
    Ok(Loaded { css: r.css(), html, page })
}

const PPR_ORDER: &[&str] = &[
    "w:pStyle", "w:keepNext", "w:keepLines", "w:pageBreakBefore", "w:framePr", "w:widowControl", "w:numPr", "w:suppressLineNumbers", "w:pBdr", "w:shd", "w:tabs",
    "w:suppressAutoHyphens", "w:kinsoku", "w:wordWrap", "w:overflowPunct", "w:topLinePunct", "w:autoSpaceDE", "w:autoSpaceDN", "w:bidi", "w:adjustRightInd",
    "w:snapToGrid", "w:spacing", "w:ind", "w:contextualSpacing", "w:mirrorIndents", "w:suppressOverlap", "w:jc", "w:textDirection", "w:textAlignment",
    "w:textboxTightWrap", "w:outlineLvl", "w:divId", "w:cnfStyle", "w:rPr", "w:sectPr", "w:pPrChange",
];

fn order_children(el: &mut El, order: &[&str]) {
    let rank = |n: &Node| match n {
        Node::El(e) => order.iter().position(|o| *o == e.name).unwrap_or(order.len().saturating_sub(4)),
        Node::Text(_) => order.len(),
    };
    el.children.retain(|n| matches!(n, Node::El(_)));
    el.children.sort_by_key(rank);
}

struct NewList {
    abs: u32,
    num: u32,
    kinds: [Option<String>; 9],
}

struct Writer {
    styles: Styles,
    styles_xml: Option<El>,
    styles_changed: bool,
    rels: El,
    rels_changed: bool,
    next_rel: u32,
    links: HashMap<String, String>,
    media: Vec<(String, Vec<u8>)>,
    numbering: Option<El>,
    next_abs: u32,
    next_num: u32,
    new_lists: HashMap<u64, NewList>,
    link_style: Option<String>,
    doc_dir: String,
    next_pic: u32,
}

fn hex6(s: &str) -> Option<String> {
    let s = s.trim().trim_start_matches('#');
    (s.len() == 6 && s.chars().all(|c| c.is_ascii_hexdigit())).then(|| s.to_uppercase())
}

fn w_el(name: &str, val: &str) -> El {
    El::new(name).with("w:val", val)
}

impl Writer {
    fn style_id(&mut self, tag: &str) -> String {
        if let Some(id) = self.styles.id_for(tag) {
            return id;
        }
        let (id, name, size, before) = match tag {
            "h1" => ("Title", "Title", 28, 0),
            "h2" => ("Heading1", "heading 1", 20, 360),
            "h3" => ("Heading2", "heading 2", 16, 160),
            _ => ("Heading3", "heading 3", 14, 160),
        };
        let mut st = El::new("w:style").with("w:type", "paragraph").with("w:styleId", id);
        st.push(w_el("w:name", name));
        st.push(w_el("w:basedOn", self.styles.default_para.as_deref().unwrap_or("Normal")));
        st.push(w_el("w:next", self.styles.default_para.as_deref().unwrap_or("Normal")));
        st.push(El::new("w:qFormat"));
        let mut ppr = El::new("w:pPr");
        if tag != "h1" {
            ppr.push(El::new("w:keepNext"));
            ppr.push(El::new("w:keepLines"));
        }
        ppr.push(El::new("w:spacing").with("w:before", &before.to_string()).with("w:after", if tag == "h1" { "80" } else { "80" }));
        if tag != "h1" {
            ppr.push(w_el("w:outlineLvl", &((tag.as_bytes()[1] - b'2') as u32).to_string()));
        }
        st.push(ppr);
        let mut rpr = El::new("w:rPr");
        if tag != "h1" {
            rpr.push(El::new("w:b"));
        }
        rpr.push(w_el("w:sz", &(size * 2).to_string()));
        rpr.push(w_el("w:szCs", &(size * 2).to_string()));
        st.push(rpr);
        if let Some(s) = self.styles_xml.as_mut() {
            s.push(st.clone());
        }
        self.styles.map.insert(id.to_string(), Style { name: name.into(), based: None, kind: "paragraph".into(), rpr: None, ppr: None });
        self.styles_changed = true;
        id.to_string()
    }

    fn link_style(&mut self) -> String {
        if let Some(s) = &self.link_style {
            return s.clone();
        }
        let id = match self.styles.id_named("hyperlink", "character") {
            Some(id) => id,
            None => {
                let mut st = El::new("w:style").with("w:type", "character").with("w:styleId", "Hyperlink");
                st.push(w_el("w:name", "Hyperlink"));
                st.push(El::new("w:unhideWhenUsed"));
                let mut rpr = El::new("w:rPr");
                rpr.push(w_el("w:color", "0563C1"));
                rpr.push(w_el("w:u", "single"));
                st.push(rpr);
                if let Some(s) = self.styles_xml.as_mut() {
                    s.push(st);
                }
                self.styles.map.insert("Hyperlink".into(), Style { name: "hyperlink".into(), based: None, kind: "character".into(), rpr: None, ppr: None });
                self.styles_changed = true;
                "Hyperlink".to_string()
            }
        };
        self.link_style = Some(id.clone());
        id
    }

    fn add_rel(&mut self, kind: &str, target: &str, external: bool) -> String {
        loop {
            let id = format!("rIdA{}", self.next_rel);
            self.next_rel += 1;
            if !self.rels.elements().any(|e| e.attr("Id") == Some(&id)) {
                let mut rel = El::new("Relationship").with("Id", &id).with("Type", kind).with("Target", target);
                if external {
                    rel.set("TargetMode", "External");
                }
                self.rels.push(rel);
                self.rels_changed = true;
                return id;
            }
        }
    }

    fn link_rel(&mut self, href: &str) -> String {
        if let Some(id) = self.links.get(href) {
            return id.clone();
        }
        let id = self.add_rel(REL_HYPERLINK, href, true);
        self.links.insert(href.to_string(), id.clone());
        id
    }

    fn list_ids(&mut self, num: &Value) -> Option<(String, usize)> {
        let level = num["level"].as_u64().unwrap_or(0).min(8) as usize;
        if let Some(id) = num["id"].as_str().filter(|s| !s.is_empty()) {
            return Some((id.to_string(), level));
        }
        let inst = num["inst"].as_u64().unwrap_or(0);
        let kind = num["kind"].as_str().unwrap_or("ul").to_string();
        if self.numbering.is_none() {
            self.numbering = Some(El::new("w:numbering").with("xmlns:w", W));
        }
        if !self.new_lists.contains_key(&inst) {
            let l = NewList { abs: self.next_abs, num: self.next_num, kinds: Default::default() };
            self.next_abs += 1;
            self.next_num += 1;
            self.new_lists.insert(inst, l);
        }
        let l = self.new_lists.get_mut(&inst)?;
        l.kinds[level].get_or_insert(kind);
        Some((l.num.to_string(), level))
    }

    fn finish_numbering(&mut self) {
        let Some(n) = self.numbering.as_mut() else { return };
        let mut lists: Vec<&NewList> = self.new_lists.values().collect();
        lists.sort_by_key(|l| l.abs);
        let mut abstracts = Vec::new();
        let mut nums = Vec::new();
        for l in lists {
            let mut a = El::new("w:abstractNum").with("w:abstractNumId", &l.abs.to_string());
            a.push(w_el("w:multiLevelType", "hybridMultilevel"));
            let first = l.kinds.iter().flatten().next().cloned().unwrap_or_else(|| "ul".into());
            for i in 0..9 {
                let kind = l.kinds[i].clone().unwrap_or_else(|| first.clone());
                let (fmt, text) = if kind == "ol" {
                    let f = ["decimal", "lowerLetter", "lowerRoman"][i % 3];
                    (f, format!("%{}.", i + 1))
                } else {
                    ("bullet", ["\u{2022}", "\u{25E6}", "\u{25AA}"][i % 3].to_string())
                };
                let mut lvl = El::new("w:lvl").with("w:ilvl", &i.to_string());
                lvl.push(w_el("w:start", "1"));
                lvl.push(w_el("w:numFmt", fmt));
                lvl.push(w_el("w:lvlText", &text));
                lvl.push(w_el("w:lvlJc", "left"));
                let mut ppr = El::new("w:pPr");
                ppr.push(El::new("w:ind").with("w:left", &(720 * (i + 1)).to_string()).with("w:hanging", "360"));
                lvl.push(ppr);
                if fmt == "bullet" {
                    let mut rpr = El::new("w:rPr");
                    rpr.push(El::new("w:rFonts").with("w:ascii", "Arial").with("w:hAnsi", "Arial").with("w:hint", "default"));
                    lvl.push(rpr);
                }
                a.push(lvl);
            }
            abstracts.push(a);
            let mut num = El::new("w:num").with("w:numId", &l.num.to_string());
            num.push(w_el("w:abstractNumId", &l.abs.to_string()));
            nums.push(num);
        }
        let insert_at = n.children.iter().rposition(|c| matches!(c, Node::El(e) if e.name == "w:abstractNum")).map(|i| i + 1).unwrap_or(0);
        for (k, a) in abstracts.into_iter().enumerate() {
            n.children.insert(insert_at + k, Node::El(a));
        }
        let num_at = n.children.iter().rposition(|c| matches!(c, Node::El(e) if e.name == "w:num")).map(|i| i + 1).unwrap_or(n.children.len());
        for (k, x) in nums.into_iter().enumerate() {
            n.children.insert(num_at + k, Node::El(x));
        }
    }

    fn block(&mut self, b: &Value, out: &mut String) {
        match b["k"].as_str().unwrap_or("p") {
            "table" => self.table(b, out),
            "raw" => {
                if let Some(x) = b["xml"].as_str() {
                    if xml::parse(x).is_ok() {
                        out.push_str(x);
                    }
                }
            }
            _ => self.para(b, out),
        }
    }

    fn para(&mut self, b: &Value, out: &mut String) {
        let mut ppr = b["ppr"].as_str().and_then(|x| xml::parse(x).ok()).filter(|e| e.name == "w:pPr").unwrap_or_else(|| El::new("w:pPr"));
        ppr.children.retain(|c| !matches!(c, Node::El(e) if matches!(e.name.as_str(), "w:pStyle" | "w:numPr" | "w:jc")));
        let tag = b["tag"].as_str().unwrap_or("p");
        let style = match tag {
            "h1" | "h2" | "h3" | "h4" => Some(self.style_id(tag)),
            _ => b["style"].as_str().filter(|s| !s.is_empty() && self.styles.map.contains_key(*s)).map(String::from),
        };
        if let Some(s) = style {
            ppr.push(w_el("w:pStyle", &s));
        }
        if let Some((id, lvl)) = b.get("num").filter(|n| n.is_object()).and_then(|n| self.list_ids(n)) {
            let mut np = El::new("w:numPr");
            np.push(w_el("w:ilvl", &lvl.to_string()));
            np.push(w_el("w:numId", &id));
            ppr.push(np);
        }
        if let Some(a) = b["align"].as_str() {
            let v = match a {
                "center" => Some("center"),
                "right" | "end" => Some("right"),
                "justify" => Some("both"),
                "left" | "start" => Some("left"),
                _ => None,
            };
            if let Some(v) = v {
                ppr.push(w_el("w:jc", v));
            }
        }
        order_children(&mut ppr, PPR_ORDER);
        out.push_str("<w:p>");
        if !ppr.children.is_empty() {
            ppr.write(out);
        }
        let runs = b["runs"].as_array().cloned().unwrap_or_default();
        let mut i = 0;
        while i < runs.len() {
            let href = runs[i]["href"].as_str().unwrap_or("").to_string();
            if href.is_empty() {
                self.run(&runs[i], false, out);
                i += 1;
                continue;
            }
            match href.strip_prefix('#') {
                Some(anchor) => out.push_str(&format!("<w:hyperlink w:anchor=\"{}\" w:history=\"1\">", esc(anchor))),
                None => {
                    let id = self.link_rel(&href);
                    out.push_str(&format!("<w:hyperlink r:id=\"{id}\" w:history=\"1\">"));
                }
            }
            while i < runs.len() && runs[i]["href"].as_str() == Some(href.as_str()) {
                self.run(&runs[i], true, out);
                i += 1;
            }
            out.push_str("</w:hyperlink>");
        }
        out.push_str("</w:p>");
    }

    fn rpr(&mut self, r: &Value, link: bool) -> String {
        let mut p = El::new("w:rPr");
        if link {
            let s = self.link_style();
            p.push(w_el("w:rStyle", &s));
        }
        if let Some(f) = r["font"].as_str().map(|f| f.trim().trim_matches(['\'', '"'])).filter(|f| !f.is_empty()) {
            p.push(El::new("w:rFonts").with("w:ascii", f).with("w:hAnsi", f).with("w:cs", f).with("w:eastAsia", f));
        }
        let flag = |k: &str| r[k].as_bool().unwrap_or(false);
        if flag("b") {
            p.push(El::new("w:b"));
        }
        if flag("i") {
            p.push(El::new("w:i"));
        }
        if flag("s") {
            p.push(El::new("w:strike"));
        }
        if let Some(c) = r["color"].as_str().and_then(hex6) {
            p.push(w_el("w:color", &c));
        }
        if let Some(z) = r["size"].as_f64().filter(|z| *z > 0.0 && *z < 1000.0) {
            let hp = (z * 2.0).round().to_string();
            p.push(w_el("w:sz", &hp));
            p.push(w_el("w:szCs", &hp));
        }
        if flag("u") {
            p.push(w_el("w:u", "single"));
        }
        if let Some(c) = r["bg"].as_str().and_then(hex6) {
            p.push(El::new("w:shd").with("w:val", "clear").with("w:color", "auto").with("w:fill", &c));
        }
        if flag("sup") {
            p.push(w_el("w:vertAlign", "superscript"));
        } else if flag("sub") {
            p.push(w_el("w:vertAlign", "subscript"));
        }
        if p.children.is_empty() { String::new() } else { p.to_xml() }
    }

    fn run(&mut self, r: &Value, link: bool, out: &mut String) {
        match r["t"].as_str().unwrap_or("text") {
            "raw" => {
                if let Some(x) = r["xml"].as_str() {
                    if xml::parse(&format!("<w:x>{x}</w:x>")).is_ok() {
                        out.push_str(x);
                    }
                }
            }
            "br" => out.push_str("<w:r><w:br/></w:r>"),
            "img" => self.image(r, out),
            _ => {
                let text = r["text"].as_str().unwrap_or("");
                if text.is_empty() {
                    return;
                }
                let rpr = self.rpr(r, link);
                out.push_str("<w:r>");
                out.push_str(&rpr);
                let mut first = true;
                for line in text.split('\n') {
                    if !first {
                        out.push_str("<w:br/>");
                    }
                    first = false;
                    let mut tab_first = true;
                    for part in line.split('\t') {
                        if !tab_first {
                            out.push_str("<w:tab/>");
                        }
                        tab_first = false;
                        if !part.is_empty() {
                            out.push_str("<w:t xml:space=\"preserve\">");
                            xml::escape_into(part, false, out);
                            out.push_str("</w:t>");
                        }
                    }
                }
                out.push_str("</w:r>");
            }
        }
    }

    fn image(&mut self, r: &Value, out: &mut String) {
        let src = r["src"].as_str().unwrap_or("");
        let Some((meta, data)) = src.strip_prefix("data:").and_then(|s| s.split_once(',')) else { return };
        let Some(mime) = meta.strip_suffix(";base64") else { return };
        let ext = match mime {
            "image/png" => "png",
            "image/jpeg" | "image/jpg" => "jpeg",
            "image/gif" => "gif",
            _ => return,
        };
        let Some(bytes) = zip::b64_decode(data) else { return };
        self.next_pic += 1;
        let n = self.next_pic;
        let name = format!("media/atlas{n}.{ext}");
        let id = self.add_rel(REL_IMAGE, &name, false);
        self.media.push((format!("{}{name}", self.doc_dir), bytes));
        let w = r["w"].as_f64().filter(|w| *w > 0.0).unwrap_or(320.0).min(624.0);
        let h = r["h"].as_f64().filter(|h| *h > 0.0).unwrap_or(w * 0.75);
        let (cx, cy) = ((w * 9525.0).round() as i64, (h * 9525.0).round() as i64);
        let pid = 9000 + n;
        out.push_str(&format!(
            "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{pid}\" name=\"Picture {n}\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{pid}\" name=\"atlas{n}.{ext}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"{id}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
        ));
    }

    fn table(&mut self, b: &Value, out: &mut String) {
        let rows = b["rows"].as_array().cloned().unwrap_or_default();
        let cols = rows.iter().map(|r| r["cells"].as_array().map(|c| c.iter().map(|x| x["span"].as_u64().unwrap_or(1)).sum::<u64>()).unwrap_or(0)).max().unwrap_or(1).max(1);
        out.push_str("<w:tbl>");
        match b["tblpr"].as_str().filter(|x| xml::parse(x).is_ok()) {
            Some(x) => out.push_str(x),
            None => {
                out.push_str("<w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblBorders>");
                for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
                    out.push_str(&format!("<w:{side} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>"));
                }
                out.push_str("</w:tblBorders><w:tblLook w:val=\"04A0\" w:firstRow=\"1\" w:lastRow=\"0\" w:firstColumn=\"1\" w:lastColumn=\"0\" w:noHBand=\"0\" w:noVBand=\"1\"/></w:tblPr>");
            }
        }
        let grid = b["grid"].as_str().and_then(|g| xml::parse(g).ok()).filter(|g| g.elements().filter(|e| e.name == "w:gridCol").count() as u64 == cols);
        match grid {
            Some(g) => g.write(out),
            None => {
                out.push_str("<w:tblGrid>");
                for _ in 0..cols {
                    out.push_str(&format!("<w:gridCol w:w=\"{}\"/>", 9360 / cols));
                }
                out.push_str("</w:tblGrid>");
            }
        }
        for row in &rows {
            out.push_str("<w:tr>");
            if let Some(x) = row["trpr"].as_str().filter(|x| xml::parse(x).is_ok()) {
                out.push_str(x);
            }
            for cell in row["cells"].as_array().cloned().unwrap_or_default() {
                out.push_str("<w:tc>");
                match cell["tcpr"].as_str().filter(|x| xml::parse(x).is_ok()) {
                    Some(x) => out.push_str(x),
                    None => {
                        let span = cell["span"].as_u64().unwrap_or(1);
                        out.push_str("<w:tcPr><w:tcW w:w=\"0\" w:type=\"auto\"/>");
                        if span > 1 {
                            out.push_str(&format!("<w:gridSpan w:val=\"{span}\"/>"));
                        }
                        out.push_str("</w:tcPr>");
                    }
                }
                let blocks = cell["blocks"].as_array().cloned().unwrap_or_default();
                for blk in &blocks {
                    self.block(blk, out);
                }
                if blocks.last().is_none_or(|l| l["k"].as_str() == Some("table")) {
                    out.push_str("<w:p/>");
                }
                out.push_str("</w:tc>");
            }
            out.push_str("</w:tr>");
        }
        out.push_str("</w:tbl>");
    }
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#;

const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;

const DOC_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="Calibri" w:cs="Calibri"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="en-US"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style><w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="80" w:line="240" w:lineRule="auto"/><w:contextualSpacing/></w:pPr><w:rPr><w:rFonts w:ascii="Calibri Light" w:hAnsi="Calibri Light"/><w:spacing w:val="-10"/><w:kern w:val="28"/><w:sz w:val="56"/><w:szCs w:val="56"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="360" w:after="80"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:rFonts w:ascii="Calibri Light" w:hAnsi="Calibri Light"/><w:color w:val="2F5496"/><w:sz w:val="40"/><w:szCs w:val="40"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="160" w:after="80"/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:rFonts w:ascii="Calibri Light" w:hAnsi="Calibri Light"/><w:color w:val="2F5496"/><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="160" w:after="80"/><w:outlineLvl w:val="2"/></w:pPr><w:rPr><w:color w:val="1F3763"/><w:sz w:val="28"/><w:szCs w:val="28"/></w:rPr></w:style><w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:unhideWhenUsed/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style></w:styles>"#;

const DOC_ROOT: &[(&str, &str)] = &[
    ("xmlns:w", W),
    ("xmlns:r", R),
    ("xmlns:wp", "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"),
    ("xmlns:a", "http://schemas.openxmlformats.org/drawingml/2006/main"),
    ("xmlns:pic", "http://schemas.openxmlformats.org/drawingml/2006/picture"),
];

const SECT: &str = r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/><w:cols w:space="720"/></w:sectPr>"#;

fn blank_package() -> Package {
    let entries = [("[Content_Types].xml", CONTENT_TYPES), ("_rels/.rels", ROOT_RELS), ("word/_rels/document.xml.rels", DOC_RELS), ("word/styles.xml", STYLES)]
        .iter()
        .map(|(n, d)| zip::Entry { name: n.to_string(), data: d.as_bytes().to_vec() })
        .collect();
    Package { entries }
}

pub fn write(original: Option<&[u8]>, model: &Value) -> Result<Vec<u8>, String> {
    let mut pkg = match original {
        Some(b) => Package::open(b)?,
        None => blank_package(),
    };
    let main = pkg.main_part();
    let (dir, _) = split_part(&main);
    let rels_path = rels_name(&main);
    let old_doc = pkg.xml(&main);
    let rels = pkg.xml(&rels_path).unwrap_or_else(|| El::new("Relationships").with("xmlns", "http://schemas.openxmlformats.org/package/2006/relationships"));
    let target_of = |kind: &str| rels.elements().find(|e| e.attr("Type") == Some(kind)).and_then(|e| e.attr("Target")).map(|t| resolve(&dir, t));
    let styles_path = target_of(REL_STYLES);
    let numbering_path = target_of(REL_NUMBERING);
    let styles_xml = styles_path.as_ref().and_then(|p| pkg.xml(p));
    let numbering = numbering_path.as_ref().and_then(|p| pkg.xml(p));
    let max_attr = |el: &Option<El>, name: &str, key: &str| -> u32 {
        el.as_ref().map(|n| n.elements().filter(|e| e.name == name).filter_map(|e| e.attr(key)?.parse::<u32>().ok()).max().unwrap_or(0)).unwrap_or(0)
    };
    let next_abs = max_attr(&numbering, "w:abstractNum", "w:abstractNumId") + 1;
    let next_num = max_attr(&numbering, "w:num", "w:numId") + 1;
    let mut w = Writer {
        styles: Styles::parse(styles_xml.clone()),
        styles_xml: Some(styles_xml.clone().unwrap_or_else(|| xml::parse(STYLES).unwrap_or_else(|_| El::new("w:styles")))),
        styles_changed: styles_xml.is_none(),
        rels,
        rels_changed: false,
        next_rel: 1,
        links: HashMap::new(),
        media: Vec::new(),
        numbering,
        next_abs: next_abs.max(1),
        next_num: next_num.max(1),
        new_lists: HashMap::new(),
        link_style: None,
        doc_dir: dir.clone(),
        next_pic: 0,
    };
    if styles_xml.is_none() {
        w.styles = Styles::parse(w.styles_xml.clone());
    }
    let mut body = String::new();
    let blocks = model["blocks"].as_array().cloned().unwrap_or_default();
    for b in &blocks {
        w.block(b, &mut body);
    }
    if blocks.last().is_none_or(|b| b["k"].as_str() != Some("p")) {
        body.push_str("<w:p/>");
    }
    let sect = old_doc.as_ref().and_then(|d| d.child("w:body")).and_then(|b| b.child("w:sectPr")).map(|s| s.to_xml()).unwrap_or_else(|| SECT.to_string());
    body.push_str(&sect);
    let mut root = El::new("w:document");
    match &old_doc {
        Some(d) => root.attrs = d.attrs.clone(),
        None => root.attrs = DOC_ROOT.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
    }
    for (k, v) in DOC_ROOT {
        if root.attr(k).is_none() {
            root.set(k, v);
        }
    }
    let mut head = String::new();
    head.push_str("<w:document");
    for (k, v) in &root.attrs {
        head.push_str(&format!(" {k}=\""));
        xml::escape_into(v, true, &mut head);
        head.push('"');
    }
    head.push_str("><w:body>");
    let doc_xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n{head}{body}</w:body></w:document>");
    xml::parse(&doc_xml).map_err(|e| format!("internal error building document: {e}"))?;
    w.finish_numbering();
    let mut types = pkg.xml("[Content_Types].xml").unwrap_or_else(|| xml::parse(CONTENT_TYPES).unwrap());
    let mut types_changed = false;
    let mut ensure_override = |types: &mut El, part: &str, ct: &str| {
        let name = format!("/{part}");
        if !types.elements().any(|e| e.name == "Override" && e.attr("PartName") == Some(&name)) {
            types.push(El::new("Override").with("PartName", &name).with("ContentType", ct));
            types_changed = true;
        }
    };
    ensure_override(&mut types, &main, CT_DOC);
    let styles_part = match styles_path {
        Some(p) => p,
        None => {
            w.add_rel(REL_STYLES, "styles.xml", false);
            format!("{dir}styles.xml")
        }
    };
    if w.styles_changed {
        if let Some(s) = &w.styles_xml {
            pkg.put(&styles_part, xml::document(s).into_bytes());
        }
        ensure_override(&mut types, &styles_part, CT_STYLES);
    }
    if let Some(n) = w.numbering.take() {
        let part = match &numbering_path {
            Some(p) => p.clone(),
            None => {
                w.add_rel(REL_NUMBERING, "numbering.xml", false);
                format!("{dir}numbering.xml")
            }
        };
        if !w.new_lists.is_empty() {
            pkg.put(&part, xml::document(&n).into_bytes());
        }
        ensure_override(&mut types, &part, CT_NUMBERING);
    }
    for (name, _) in &w.media {
        let ext = name.rsplit('.').next().unwrap_or("png").to_string();
        if !types.elements().any(|e| e.name == "Default" && e.attr("Extension").is_some_and(|x| x.eq_ignore_ascii_case(&ext))) {
            types.push(El::new("Default").with("Extension", &ext).with("ContentType", mime_for(name)));
            types_changed = true;
        }
    }
    if types_changed || original.is_none() {
        pkg.put("[Content_Types].xml", xml::document(&types).into_bytes());
    }
    if w.rels_changed || original.is_none() {
        pkg.put(&rels_path, xml::document(&w.rels).into_bytes());
    }
    for (name, data) in std::mem::take(&mut w.media) {
        pkg.put(&name, data);
    }
    pkg.put(&main, doc_xml.into_bytes());
    if let Some(pos) = pkg.entries.iter().position(|e| e.name == "[Content_Types].xml") {
        let ct = pkg.entries.remove(pos);
        pkg.entries.insert(0, ct);
    }
    Ok(zip::write(&pkg.entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_model() -> Value {
        json!({ "blocks": [
            { "k": "p", "tag": "h1", "runs": [{ "t": "text", "text": "Report" }] },
            { "k": "p", "tag": "p", "align": "center", "runs": [
                { "t": "text", "text": "Hello ", "b": true },
                { "t": "text", "text": "world", "href": "https://example.com" },
                { "t": "text", "text": "\tred", "color": "#c0392b", "size": 14 }
            ] },
            { "k": "p", "tag": "p", "num": { "kind": "ul", "level": 0, "inst": 1 }, "runs": [{ "t": "text", "text": "one" }] },
            { "k": "p", "tag": "p", "num": { "kind": "ol", "level": 1, "inst": 1 }, "runs": [{ "t": "text", "text": "two" }] },
            { "k": "table", "rows": [
                { "cells": [{ "blocks": [{ "k": "p", "runs": [{ "t": "text", "text": "A1" }] }] }, { "blocks": [{ "k": "p", "runs": [{ "t": "text", "text": "B1" }] }] }] }
            ] }
        ] })
    }

    #[test]
    fn run_colors_must_be_hex() {
        let r = xml::parse(r#"<w:rPr><w:color w:val="&quot;&gt;&lt;a/x"/><w:shd w:fill="ff00aa"/></w:rPr>"#).unwrap();
        let css = Fmt::from(Some(&r), &Theme::default()).css();
        assert_eq!(css, "background-color:#FF00AA;");
    }

    #[test]
    fn writes_and_reads_back() {
        let bytes = write(None, &sample_model()).unwrap();
        if let Ok(out) = std::env::var("ATLAS_DOCX_OUT") {
            std::fs::write(out, &bytes).unwrap();
        }
        let loaded = read(&bytes).unwrap();
        let h = &loaded.html;
        assert!(h.contains("<h1>Report</h1>"), "{h}");
        assert!(h.contains("font-weight:bold;\">Hello </span>"), "{h}");
        assert!(h.contains("<a href=\"https://example.com\">world</a>"), "{h}");
        assert!(h.contains("text-align:center"), "{h}");
        assert!(h.contains("color:#C0392B;font-size:14pt;\">\tred"), "{h}");
        assert!(h.contains("<ul data-num=") && h.contains("<ol data-num="), "{h}");
        assert!(h.contains("<table") && h.contains("<p>A1</p></td>"), "{h}");
        assert!(loaded.css.contains(".page h1"), "{}", loaded.css);
    }

    #[test]
    fn preserves_untouched_parts() {
        let first = write(None, &sample_model()).unwrap();
        let mut entries = zip::read(&first).unwrap();
        entries.push(zip::Entry { name: "word/header1.xml".into(), data: b"<w:hdr/>".to_vec() });
        let with_header = zip::write(&entries);
        let second = write(Some(&with_header), &json!({ "blocks": [{ "k": "p", "runs": [{ "t": "text", "text": "x" }] }] })).unwrap();
        let back = zip::read(&second).unwrap();
        assert!(back.iter().any(|e| e.name == "word/header1.xml"));
        assert_eq!(back[0].name, "[Content_Types].xml");
    }

    #[test]
    fn keeps_raw_fields_and_breaks() {
        let doc = r#"<w:document xmlns:w="x" xmlns:r="y"><w:body><w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGE</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>3</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:br w:type="page"/></w:r></w:p></w:body></w:document>"#;
        let mut entries = zip::read(&write(None, &json!({ "blocks": [] })).unwrap()).unwrap();
        for e in entries.iter_mut().filter(|e| e.name == "word/document.xml") {
            e.data = doc.as_bytes().to_vec();
        }
        let loaded = read(&zip::write(&entries)).unwrap();
        assert!(loaded.html.contains("class=\"chip fld\""), "{}", loaded.html);
        assert!(loaded.html.contains(">3</span>"), "{}", loaded.html);
        assert!(loaded.html.contains("chip pb"), "{}", loaded.html);
    }

    #[test]
    fn resolves_paths() {
        assert_eq!(resolve("word/", "media/a.png"), "word/media/a.png");
        assert_eq!(resolve("word/", "../customXml/x.xml"), "customXml/x.xml");
        assert_eq!(resolve("word/", "/word/x.xml"), "word/x.xml");
        assert_eq!(rels_name("word/document.xml"), "word/_rels/document.xml.rels");
    }
}
