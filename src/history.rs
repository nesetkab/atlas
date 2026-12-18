use serde::Serialize;

#[derive(Serialize, Clone)]
pub struct HistoryHit {
    pub url: String,
    pub title: String,
    pub visits: u32,
    pub last: u64,
}

pub fn init() {}

pub fn record(_url: &str, _title: &str) {}

pub fn search(_q: &str, _limit: usize) -> Vec<HistoryHit> {
    Vec::new()
}
