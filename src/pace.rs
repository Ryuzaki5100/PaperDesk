//! A stopwatch for everything that has to be fast. With PAPERDESK_PACE=<file> the desktop writes there once a second how
//! often each step ran, how long it took on average and at most. Without it nothing is measured.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::Instant,
};

struct Book {
    at: PathBuf,
    since: Instant,
    /// how often, microseconds together, the longest
    steps: BTreeMap<String, (u32, u64, u64)>,
}
fn book() -> Option<&'static Mutex<Book>> {
    static BOOK: OnceLock<Option<Mutex<Book>>> = OnceLock::new();
    BOOK.get_or_init(|| std::env::var_os("PAPERDESK_PACE").map(|p| Mutex::new(Book { at: p.into(), since: Instant::now(), steps: BTreeMap::new() }))).as_ref()
}
pub fn on() -> bool {
    book().is_some()
}
/// This step began then and is over now.
pub fn took(step: &str, begun: Instant) {
    let us = begun.elapsed().as_micros() as u64;
    let Some(Ok(mut b)) = book().map(|b| b.lock()) else { return };
    let s = b.steps.entry(step.into()).or_default();
    *s = (s.0 + 1, s.1 + us, s.2.max(us));
    if b.since.elapsed().as_millis() < 1000 {
        return;
    }
    let all: Vec<String> = std::mem::take(&mut b.steps).iter().map(|(k, s)| format!("{k} {}x {:.1} ms, at most {:.1}", s.0, s.1 as f32 / s.0 as f32 / 1000., s.2 as f32 / 1000.)).collect();
    b.since = Instant::now();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&b.at) {
        use std::io::Write;
        let _ = writeln!(f, "{}", all.join(" | "));
    }
}
