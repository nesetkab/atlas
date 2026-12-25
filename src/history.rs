use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::Path;

const EPOCH: f64 = 1_700_000_000_000.0;
const DECAY_MS: f64 = 30.0 * 86_400_000.0;
const TYPED_WEIGHT: f64 = 4.0;
const SCAN: usize = 2000;

#[derive(Serialize, Clone, Debug)]
pub struct HistoryHit {
    pub url: String,
    pub title: String,
    pub visits: u32,
    pub typed: u32,
    pub last: u64,
    pub favicon: Option<String>,
    #[serde(skip)]
    frecency: f64,
    #[serde(skip)]
    bare: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Inline {
    pub text: String,
    pub url: String,
}

pub struct Store {
    db: Connection,
    fts: bool,
    typed: RefCell<Vec<String>>,
}

thread_local! {
    static STORE: RefCell<Option<Store>> = const { RefCell::new(None) };
}

pub fn init() {
    let path = crate::util::data_dir().join("history.db");
    match Store::open(&path) {
        Ok(s) => STORE.with(|st| *st.borrow_mut() = Some(s)),
        Err(e) => eprintln!("history: {e}"),
    }
}

fn with<R: Default>(f: impl FnOnce(&Store) -> rusqlite::Result<R>) -> R {
    STORE.with(|st| match st.borrow().as_ref() {
        Some(s) => f(s).unwrap_or_else(|e| {
            eprintln!("history: {e}");
            R::default()
        }),
        None => R::default(),
    })
}

pub fn recordable(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://") || url.starts_with("file://")
}

pub fn note_typed(url: &str) {
    with(|s| {
        s.note_typed(url);
        Ok(())
    })
}

pub fn record(url: &str, title: &str) {
    with(|s| s.record(url, title, crate::util::now_ms()))
}

pub fn import(visits: &[crate::searchimport::Visit]) -> usize {
    with(|s| s.import(visits))
}

pub fn update_title(url: &str, title: &str) {
    with(|s| s.update_title(url, title))
}

pub fn set_favicon(url: &str, favicon: &str) {
    with(|s| s.set_favicon(url, favicon))
}

pub fn search(q: &str, limit: usize) -> Vec<HistoryHit> {
    with(|s| s.search(q, limit))
}

pub fn inline(q: &str) -> Option<Inline> {
    with(|s| s.inline(q))
}

#[allow(dead_code)]
pub fn recent(limit: usize, offset: usize) -> Vec<HistoryHit> {
    with(|s| s.recent(limit, offset))
}

#[allow(dead_code)]
pub fn delete_url(url: &str) {
    with(|s| s.delete_url(url))
}

#[allow(dead_code)]
pub fn clear_since(ms: u64) {
    with(|s| s.clear_since(ms))
}

#[allow(dead_code)]
pub fn clear_all() {
    with(|s| s.clear_all())
}

pub fn bare(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let rest = match rest.find(['/', '?', '#']) {
        Some(i) if &rest[i..] == "/" => &rest[..i],
        _ => rest,
    };
    rest.to_string()
}

fn visit_score(time: u64, typed: bool) -> f64 {
    let w: f64 = if typed { TYPED_WEIGHT } else { 1.0 };
    w.ln() + (time as f64 - EPOCH) / DECAY_MS
}

fn log_add(a: f64, b: f64) -> f64 {
    let m = a.max(b);
    m + ((a - m).exp() + (b - m).exp()).ln()
}

fn like_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn strip_typed_prefix(q: &str) -> (&str, &str) {
    let lower = q.to_ascii_lowercase();
    let mut cut = 0;
    for p in ["https://", "http://"] {
        if lower.starts_with(p) {
            cut = p.len();
            break;
        }
    }
    if lower[cut..].starts_with("www.") {
        cut += 4;
    }
    (&q[..cut], &q[cut..])
}

fn rarity(c: char) -> u32 {
    match c {
        'e' | 't' | 'a' | 'o' | 'i' | 'n' | 's' | 'r' | 'h' | '.' | '/' | ':' => 9,
        'l' | 'd' | 'c' | 'u' | 'm' | 'w' | 'f' | 'g' | 'p' => 6,
        'y' | 'b' | 'v' | 'k' | '-' | '_' => 3,
        _ => 1,
    }
}

fn fts_expr(words: &[&str]) -> String {
    let mut terms: Vec<(u32, String)> = Vec::new();
    for w in words {
        let chars: Vec<char> = w.chars().collect();
        let mut tris: Vec<(u32, String)> = chars
            .windows(3)
            .map(|t| (t.iter().map(|c| rarity(*c)).sum(), t.iter().collect::<String>()))
            .filter(|(_, t)| !COMMON.contains(&t.as_str()))
            .collect();
        if tris.is_empty() {
            tris = chars.windows(3).map(|t| (0, t.iter().collect())).collect();
        }
        tris.sort();
        tris.dedup_by(|a, b| a.1 == b.1);
        terms.extend(tris.into_iter().take(2));
    }
    terms.sort();
    terms.dedup_by(|a, b| a.1 == b.1);
    terms.iter().take(3).map(|(_, t)| format!("\"{}\"", t.replace('"', "\"\""))).collect::<Vec<_>>().join(" AND ")
}

const COMMON: [&str; 9] = ["com", "www", "htt", "ttp", "tps", "org", "net", "htm", "tml"];

const COLS: &str = "u.url, u.title, u.visit_count, u.typed_count, u.last_visit, u.favicon, u.frecency, u.bare";

fn hit(r: &Row) -> rusqlite::Result<HistoryHit> {
    Ok(HistoryHit {
        url: r.get(0)?,
        title: r.get(1)?,
        visits: r.get(2)?,
        typed: r.get(3)?,
        last: r.get::<_, i64>(4)? as u64,
        favicon: r.get(5)?,
        frecency: r.get(6)?,
        bare: r.get(7)?,
    })
}

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Store> {
        Self::setup(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn memory() -> rusqlite::Result<Store> {
        Self::setup(Connection::open_in_memory()?)
    }

    fn setup(db: Connection) -> rusqlite::Result<Store> {
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA temp_store = MEMORY;
             CREATE TABLE IF NOT EXISTS urls (
                id INTEGER PRIMARY KEY,
                url TEXT NOT NULL UNIQUE,
                bare TEXT NOT NULL COLLATE NOCASE,
                title TEXT NOT NULL DEFAULT '',
                visit_count INTEGER NOT NULL DEFAULT 0,
                typed_count INTEGER NOT NULL DEFAULT 0,
                last_visit INTEGER NOT NULL DEFAULT 0,
                favicon TEXT,
                frecency REAL NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS urls_frecency ON urls(frecency DESC);
             CREATE INDEX IF NOT EXISTS urls_bare ON urls(bare COLLATE NOCASE, frecency);
             CREATE INDEX IF NOT EXISTS urls_last ON urls(last_visit DESC);
             CREATE TABLE IF NOT EXISTS visits (
                id INTEGER PRIMARY KEY,
                url_id INTEGER NOT NULL,
                time INTEGER NOT NULL,
                typed INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS visits_time ON visits(time DESC);
             CREATE INDEX IF NOT EXISTS visits_url ON visits(url_id);",
        )?;
        let fts = db
            .execute_batch(
                "CREATE VIRTUAL TABLE IF NOT EXISTS urls_fts USING fts5(bare, title, content='urls', content_rowid='id', tokenize='trigram');
                 CREATE TRIGGER IF NOT EXISTS urls_ai AFTER INSERT ON urls BEGIN
                    INSERT INTO urls_fts(rowid, bare, title) VALUES (new.id, new.bare, new.title);
                 END;
                 CREATE TRIGGER IF NOT EXISTS urls_ad AFTER DELETE ON urls BEGIN
                    INSERT INTO urls_fts(urls_fts, rowid, bare, title) VALUES ('delete', old.id, old.bare, old.title);
                 END;
                 CREATE TRIGGER IF NOT EXISTS urls_au AFTER UPDATE OF bare, title ON urls BEGIN
                    INSERT INTO urls_fts(urls_fts, rowid, bare, title) VALUES ('delete', old.id, old.bare, old.title);
                    INSERT INTO urls_fts(rowid, bare, title) VALUES (new.id, new.bare, new.title);
                 END;",
            )
            .is_ok();
        Ok(Store { db, fts, typed: RefCell::new(Vec::new()) })
    }

    pub fn note_typed(&self, url: &str) {
        let mut t = self.typed.borrow_mut();
        t.push(bare(url).to_lowercase());
        if t.len() > 8 {
            t.remove(0);
        }
    }

    fn take_typed(&self, url: &str) -> bool {
        let b = bare(url).to_lowercase();
        let mut t = self.typed.borrow_mut();
        match t.iter().position(|x| *x == b) {
            Some(i) => {
                t.remove(i);
                true
            }
            None => false,
        }
    }

    pub fn record(&self, url: &str, title: &str, now: u64) -> rusqlite::Result<()> {
        if !recordable(url) {
            return Ok(());
        }
        let typed = self.take_typed(url);
        let score = visit_score(now, typed);
        self.atomic(|db| {
            let existing: Option<(i64, f64)> = db
                .prepare_cached("SELECT id, frecency FROM urls WHERE url = ?1")?
                .query_row([url], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            let id = match existing {
                Some((id, f)) => {
                    db.prepare_cached(
                        "UPDATE urls SET visit_count = visit_count + 1, typed_count = typed_count + ?2, last_visit = ?3, frecency = ?4,
                         title = CASE WHEN ?5 <> '' THEN ?5 ELSE title END WHERE id = ?1",
                    )?
                    .execute(params![id, typed as i64, now as i64, log_add(f, score), title])?;
                    id
                }
                None => {
                    db.prepare_cached(
                        "INSERT INTO urls (url, bare, title, visit_count, typed_count, last_visit, frecency) VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6)",
                    )?
                    .execute(params![url, bare(url), title, typed as i64, now as i64, score])?;
                    db.last_insert_rowid()
                }
            };
            db.prepare_cached("INSERT INTO visits (url_id, time, typed) VALUES (?1, ?2, ?3)")?
                .execute(params![id, now as i64, typed as i64])?;
            Ok(())
        })
    }

    pub fn import(&self, visits: &[crate::searchimport::Visit]) -> rusqlite::Result<usize> {
        self.atomic(|db| {
            let mut n = 0;
            for v in visits.iter().filter(|v| recordable(&v.url)) {
                let score = visit_score(v.last_ms, false) + (v.count as f64).ln();
                let existing: Option<(i64, f64)> = db
                    .prepare_cached("SELECT id, frecency FROM urls WHERE url = ?1")?
                    .query_row([&v.url], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?;
                match existing {
                    Some((id, f)) => {
                        db.prepare_cached(
                            "UPDATE urls SET visit_count = MAX(visit_count, ?2), last_visit = MAX(last_visit, ?3), frecency = ?4,
                             title = CASE WHEN title = '' THEN ?5 ELSE title END WHERE id = ?1",
                        )?
                        .execute(params![id, v.count as i64, v.last_ms as i64, f.max(score), v.title])?;
                    }
                    None => {
                        db.prepare_cached(
                            "INSERT INTO urls (url, bare, title, visit_count, typed_count, last_visit, frecency) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6)",
                        )?
                        .execute(params![v.url, bare(&v.url), v.title, v.count as i64, v.last_ms as i64, score])?;
                        db.prepare_cached("INSERT INTO visits (url_id, time, typed) VALUES (?1, ?2, 0)")?
                            .execute(params![db.last_insert_rowid(), v.last_ms as i64])?;
                        n += 1;
                    }
                }
            }
            Ok(n)
        })
    }

    fn atomic<R>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<R>) -> rusqlite::Result<R> {
        self.db.execute_batch("SAVEPOINT atomic")?;
        match f(&self.db) {
            Ok(r) => {
                self.db.execute_batch("RELEASE atomic")?;
                Ok(r)
            }
            Err(e) => {
                let _ = self.db.execute_batch("ROLLBACK TO atomic; RELEASE atomic");
                Err(e)
            }
        }
    }

    pub fn update_title(&self, url: &str, title: &str) -> rusqlite::Result<()> {
        if title.is_empty() {
            return Ok(());
        }
        self.db
            .prepare_cached("UPDATE urls SET title = ?2 WHERE url = ?1 AND title <> ?2")?
            .execute([url, title])?;
        Ok(())
    }

    pub fn set_favicon(&self, url: &str, favicon: &str) -> rusqlite::Result<()> {
        if favicon.starts_with("data:") && favicon.len() > 16_384 {
            return Ok(());
        }
        self.db
            .prepare_cached("UPDATE urls SET favicon = ?2 WHERE url = ?1 AND favicon IS NOT ?2")?
            .execute([url, favicon])?;
        Ok(())
    }

    fn collect(&self, sql: &str, args: &[&dyn rusqlite::ToSql]) -> rusqlite::Result<Vec<HistoryHit>> {
        let mut st = self.db.prepare_cached(sql)?;
        let rows = st.query_map(args, hit)?;
        rows.collect()
    }

    pub fn search(&self, q: &str, limit: usize) -> rusqlite::Result<Vec<HistoryHit>> {
        let q = q.trim();
        if q.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let (_, core) = strip_typed_prefix(q);
        let core = if core.is_empty() { q } else { core };
        let lower = core.to_lowercase();
        let mut words: Vec<&str> = Vec::new();
        for w in lower.split_whitespace() {
            if words.len() < 16 && !words.contains(&w) {
                words.push(w);
            }
        }
        let pool = (limit * 4).max(24) as i64;
        let mut hits = Vec::new();

        if !lower.contains(char::is_whitespace) {
            let prefix = format!("{}%", like_escape(&lower));
            hits.extend(self.collect(
                &format!(
                    "SELECT {COLS} FROM urls u WHERE u.id IN
                     (SELECT id FROM urls WHERE bare LIKE ?1 ESCAPE '\\' ORDER BY frecency DESC LIMIT ?2)"
                ),
                &[&prefix, &pool],
            )?);
        }

        let patterns: Vec<String> = words.iter().map(|w| format!("%{}%", like_escape(w))).collect();
        let mut args: Vec<&dyn rusqlite::ToSql> = patterns.iter().map(|p| p as &dyn rusqlite::ToSql).collect();
        let conds = (1..=patterns.len())
            .map(|i| format!("(u.bare LIKE ?{i} ESCAPE '\\' OR u.title LIKE ?{i} ESCAPE '\\')"))
            .collect::<Vec<_>>()
            .join(" AND ");
        args.push(&pool);
        let top = self.collect(
            &format!(
                "SELECT {COLS} FROM (SELECT * FROM urls ORDER BY frecency DESC LIMIT {SCAN}) u WHERE {conds} LIMIT ?{}",
                args.len()
            ),
            &args,
        )?;
        let full = top.len() as i64 >= pool;
        hits.extend(top);

        let long: Vec<&str> = words.iter().copied().filter(|w| w.chars().count() >= 3).collect();
        if !full && self.fts && !long.is_empty() {
            let expr = fts_expr(&long);
            let mut args: Vec<&dyn rusqlite::ToSql> = vec![&expr];
            args.extend(patterns.iter().map(|p| p as &dyn rusqlite::ToSql));
            let conds = (2..=patterns.len() + 1)
                .map(|i| format!("(u.bare LIKE ?{i} ESCAPE '\\' OR u.title LIKE ?{i} ESCAPE '\\')"))
                .collect::<Vec<_>>()
                .join(" AND ");
            args.push(&pool);
            hits.extend(self.collect(
                &format!(
                    "SELECT {COLS} FROM urls u WHERE u.id IN (SELECT rowid FROM urls_fts WHERE urls_fts MATCH ?1 LIMIT {SCAN})
                     AND {conds} ORDER BY u.frecency DESC LIMIT ?{}",
                    args.len()
                ),
                &args,
            )?);
        }

        Ok(Self::rank(hits, &lower, limit))
    }

    fn rank(mut hits: Vec<HistoryHit>, lower: &str, limit: usize) -> Vec<HistoryHit> {
        let words: Vec<&str> = lower.split_whitespace().collect();
        let mut seen = HashSet::new();
        hits.retain(|h| seen.insert(h.url.clone()));
        let first = words.first().copied().unwrap_or("");
        let mut scored: Vec<(f64, HistoryHit)> = hits
            .into_iter()
            .map(|h| {
                let b = h.bare.to_lowercase();
                let t = h.title.to_lowercase();
                let mut s = h.frecency;
                if b.starts_with(lower) {
                    s += 3.0;
                } else if b.split(['.', '/', '-']).any(|seg| seg.starts_with(first)) {
                    s += 1.0;
                }
                if t.starts_with(first) || t.split(|c: char| !c.is_alphanumeric()).any(|w| !w.is_empty() && w.starts_with(first)) {
                    s += 1.0;
                }
                if !b.contains('/') {
                    s += 0.5;
                }
                (s, h)
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        scored.into_iter().take(limit).map(|(_, h)| h).collect()
    }

    pub fn inline(&self, q: &str) -> rusqlite::Result<Option<Inline>> {
        if q.is_empty() || q.contains(char::is_whitespace) {
            return Ok(None);
        }
        let (typed_prefix, core) = strip_typed_prefix(q);
        if core.is_empty() {
            return Ok(None);
        }
        let pattern = format!("{}%", like_escape(core));
        let row: Option<(String, String)> = self
            .db
            .prepare_cached(
                "SELECT url, bare FROM urls WHERE id = (SELECT id FROM urls WHERE bare LIKE ?1 ESCAPE '\\' ORDER BY frecency DESC LIMIT 1)",
            )?
            .query_row([&pattern], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((url, b)) = row else { return Ok(None) };
        let host_end = b.find(['/', '?', '#']).unwrap_or(b.len());
        let (completed, url) = if core.contains(['/', '?', '#']) || host_end == b.len() {
            (b.clone(), url)
        } else {
            let scheme_end = url.find("://").map(|i| i + 3).unwrap_or(0);
            let auth_end = url[scheme_end..].find(['/', '?', '#']).map(|i| i + scheme_end).unwrap_or(url.len());
            (b[..host_end].to_string(), format!("{}/", &url[..auth_end]))
        };
        if completed.len() <= core.len() || !completed.to_lowercase().starts_with(&core.to_lowercase()) {
            return Ok(None);
        }
        Ok(Some(Inline { text: format!("{typed_prefix}{core}{}", &completed[core.len()..]), url }))
    }

    pub fn recent(&self, limit: usize, offset: usize) -> rusqlite::Result<Vec<HistoryHit>> {
        self.collect(
            "SELECT u.url, u.title, u.visit_count, u.typed_count, v.time, u.favicon, u.frecency, u.bare
             FROM visits v JOIN urls u ON u.id = v.url_id ORDER BY v.time DESC LIMIT ?1 OFFSET ?2",
            &[&(limit as i64), &(offset as i64)],
        )
    }

    pub fn delete_url(&self, url: &str) -> rusqlite::Result<()> {
        self.atomic(|db| {
            db.execute("DELETE FROM visits WHERE url_id IN (SELECT id FROM urls WHERE url = ?1)", [url])?;
            db.execute("DELETE FROM urls WHERE url = ?1", [url])?;
            Ok(())
        })
    }

    pub fn clear_since(&self, ms: u64) -> rusqlite::Result<()> {
        self.atomic(|tx| {
            let ids: Vec<i64> = tx
                .prepare("SELECT DISTINCT url_id FROM visits WHERE time >= ?1")?
                .query_map([ms as i64], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            tx.execute("DELETE FROM visits WHERE time >= ?1", [ms as i64])?;
            for id in ids {
                let visits: Vec<(i64, bool)> = tx
                    .prepare_cached("SELECT time, typed FROM visits WHERE url_id = ?1")?
                    .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                if visits.is_empty() {
                    tx.execute("DELETE FROM urls WHERE id = ?1", [id])?;
                    continue;
                }
                let frecency = visits.iter().map(|(t, ty)| visit_score(*t as u64, *ty)).reduce(log_add).unwrap_or(0.0);
                let last = visits.iter().map(|v| v.0).max().unwrap_or(0);
                let typed = visits.iter().filter(|v| v.1).count() as i64;
                tx.execute(
                    "UPDATE urls SET visit_count = ?2, typed_count = ?3, last_visit = ?4, frecency = ?5 WHERE id = ?1",
                    params![id, visits.len() as i64, typed, last, frecency],
                )?;
            }
            Ok(())
        })
    }

    pub fn clear_all(&self) -> rusqlite::Result<()> {
        self.db.execute_batch("DELETE FROM visits; DELETE FROM urls;")?;
        if self.fts {
            self.db.execute_batch("INSERT INTO urls_fts(urls_fts) VALUES ('rebuild');")?;
        }
        self.db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    const DAY: u64 = 86_400_000;
    const NOW: u64 = 1_760_000_000_000;

    #[test]
    fn bare_urls() {
        assert_eq!(bare("https://www.github.com/"), "github.com");
        assert_eq!(bare("https://github.com/rust-lang/rust"), "github.com/rust-lang/rust");
        assert_eq!(bare("http://localhost:3000/?a=1"), "localhost:3000/?a=1");
    }

    #[test]
    fn records_and_ranks() {
        let s = Store::memory().unwrap();
        assert!(s.fts);
        s.record("https://github.com/", "GitHub", NOW - 40 * DAY).unwrap();
        for i in 0..5 {
            s.record("https://www.google.com/", "Google", NOW - i * DAY).unwrap();
        }
        s.record("https://gist.github.com/x", "Gist", NOW).unwrap();
        s.record("atlas://history", "History", NOW).unwrap();
        s.record("https://example.com/", "", NOW).unwrap();
        s.update_title("https://example.com/", "Example Domain").unwrap();

        let hits = s.search("g", 10).unwrap();
        assert_eq!(hits[0].url, "https://www.google.com/");
        assert!(hits.iter().any(|h| h.url == "https://github.com/"));
        assert!(s.search("history", 10).unwrap().is_empty());
        assert_eq!(s.search("domain", 10).unwrap()[0].url, "https://example.com/");
        assert_eq!(s.search("ithu", 10).unwrap().len(), 2);
        assert_eq!(s.search("hub gi", 10).unwrap().len(), 2);
        assert_eq!(s.search("www.goo", 10).unwrap()[0].url, "https://www.google.com/");
        assert!(s.search(&"google ".repeat(3000), 10).is_ok());
        assert!(s.search(&(0..3000).map(|i| format!("w{i}")).collect::<Vec<_>>().join(" "), 10).is_ok());

        assert_eq!(s.inline("gith").unwrap(), Some(Inline { text: "github.com".into(), url: "https://github.com/".into() }));
        assert_eq!(s.inline("Goo").unwrap().unwrap().text, "Google.com");
        assert_eq!(s.inline("www.goo").unwrap().unwrap().text, "www.google.com");
        assert_eq!(s.inline("gist.github.com/").unwrap().unwrap().text, "gist.github.com/x");
        assert_eq!(s.inline("github.com").unwrap(), None);
        assert_eq!(s.inline("a b").unwrap(), None);
    }

    #[test]
    fn typed_boost() {
        let s = Store::memory().unwrap();
        s.record("https://aaa.com/", "", NOW).unwrap();
        s.record("https://aaa.com/", "", NOW).unwrap();
        s.note_typed("https://aab.com/");
        s.record("https://aab.com/", "", NOW).unwrap();
        assert_eq!(s.search("aa", 2).unwrap()[0].url, "https://aab.com/");
        assert_eq!(s.search("aab", 1).unwrap()[0].typed, 1);
    }

    #[test]
    fn clearing() {
        let s = Store::memory().unwrap();
        s.record("https://old.com/", "Old", NOW - 10 * DAY).unwrap();
        s.record("https://both.com/", "Both", NOW - 10 * DAY).unwrap();
        s.record("https://both.com/", "Both", NOW).unwrap();
        s.record("https://new.com/", "New", NOW).unwrap();
        assert_eq!(s.recent(10, 0).unwrap().len(), 4);
        s.clear_since(NOW - DAY).unwrap();
        assert!(s.search("new", 5).unwrap().is_empty());
        let both = s.search("both", 5).unwrap();
        assert_eq!((both.len(), both[0].visits), (1, 1));
        s.delete_url("https://old.com/").unwrap();
        assert!(s.search("old", 5).unwrap().is_empty());
        s.clear_all().unwrap();
        assert!(s.recent(10, 0).unwrap().is_empty());
        assert!(s.search("both", 5).unwrap().is_empty());
    }

    #[test]
    fn fast_with_50k_rows() {
        let dir = std::env::temp_dir().join(format!("atlas-history-bench-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("h.db");
        let _ = std::fs::remove_file(&path);
        let s = Store::open(&path).unwrap();
        s.db.execute_batch("BEGIN").unwrap();
        let words = ["rust", "swift", "github", "news", "docs", "apple", "recipe", "weather", "music", "video", "maps", "store"];
        for i in 0..50_000u64 {
            let w = words[(i % 12) as usize];
            let w2 = words[((i / 12) % 12) as usize];
            let url = format!("https://{w}{}.example{}.com/{w2}/page{i}", i % 97, i % 13);
            s.record(&url, &format!("{w2} {w} article number {i}"), NOW - (i % 400) * DAY).unwrap();
        }
        s.db.execute_batch("COMMIT").unwrap();
        for q in ["r", "gi", "com", "rust", "github music", "page4999", "zzzz", "wea", "example7.com/news", "docs ar"] {
            let t = Instant::now();
            let hits = s.search(q, 8).unwrap();
            let _ = s.inline(q).unwrap();
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            println!("{q:>20}: {ms:.2} ms, {} hits", hits.len());
            let t = Instant::now();
            let _ = s.search(q, 8).unwrap();
            let _ = s.inline(q).unwrap();
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            println!("    warm {ms:.2} ms");
            let limit = if cfg!(debug_assertions) { 30.0 } else { 5.0 };
            assert!(ms < limit, "{q} took {ms} ms");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
