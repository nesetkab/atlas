use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::OnceLock;

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ATLAS_BENCH").is_some())
}

thread_local! {
    static SEEN: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
}

thread_local! {
    static COUNTS: RefCell<std::collections::BTreeMap<&'static str, (u64, usize)>> = RefCell::new(std::collections::BTreeMap::new());
}

pub fn count(name: &'static str, bytes: usize) {
    if enabled() {
        COUNTS.with(|c| {
            let mut c = c.borrow_mut();
            let e = c.entry(name).or_default();
            e.0 += 1;
            e.1 += bytes;
        });
    }
}

pub fn report() -> String {
    COUNTS.with(|c| c.borrow().iter().map(|(k, (n, b))| format!("# {k} {n} {b}\n")).collect())
}

pub fn mark(name: &'static str) {
    if !enabled() || !SEEN.with(|s| s.borrow_mut().insert(name)) {
        return;
    }
    eprintln!("bench {name} {}", crate::util::now_ms());
}
