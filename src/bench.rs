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

pub fn mark(name: &'static str) {
    if !enabled() || !SEEN.with(|s| s.borrow_mut().insert(name)) {
        return;
    }
    eprintln!("bench {name} {}", crate::util::now_ms());
}
