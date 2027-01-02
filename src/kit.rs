//! What every small program needs, so that none of them ever holds the desktop up: work done beside (`Later`), pictures
//! that come when they are ready (`Pics`), lists that glide (`Roll`), and text cut into lines once (`lines`).
//!
//! The rule for all of them: `draw` never waits, never reads a file, never starts a program.

use crate::{canvas::Photo, motion::out, viewer::Wake};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Condvar, Mutex, OnceLock},
    time::{Duration, Instant},
};

/// Something that is being worked out beside, and is fetched in `tick`.
pub struct Later<T>(Arc<Mutex<Option<T>>>, Cell<bool>);
impl<T: Send + 'static> Later<T> {
    pub fn start(wake: &Wake, f: impl FnOnce() -> T + Send + 'static) -> Later<T> {
        let l = Later(Default::default(), Cell::new(false));
        let (to, wake) = (l.0.clone(), wake.clone());
        std::thread::spawn(move || {
            let v = f();
            if let Ok(mut s) = to.lock() {
                *s = Some(v);
            }
            wake();
        });
        l
    }
    pub fn take(&self) -> Option<T> {
        let v = self.0.lock().ok()?.take();
        if v.is_some() {
            self.1.set(true);
        }
        v
    }
    pub fn done(&self) -> bool {
        self.1.get()
    }
}

pub fn cache() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME").map_or(crate::files::home().join(".cache"), PathBuf::from).join("paperdesk")
}
/// Where programs lie that the desktop has got for itself; its `bin` is always looked into.
pub fn tools() -> PathBuf {
    crate::files::home_data().join("tools")
}
/// Gets programs out of the Nix collection this desktop is built from, ready-made and only for itself: nothing is
/// compiled, and nothing of the user's own changes.
pub fn bring(names: &[&str]) -> Result<(), String> {
    let nix = on_path("nix").ok_or("This machine has no Nix to get it with")?;
    let lock: serde_json::Value = serde_json::from_str(include_str!("../flake.lock")).map_err(|e| e.to_string())?;
    let rev = lock["nodes"]["nixpkgs"]["locked"]["rev"].as_str().ok_or("It is not known where to get it")?;
    let dir = tools();
    std::fs::create_dir_all(dir.join("bin")).map_err(|e| e.to_string())?;
    for n in names {
        let (to, what) = (dir.join(n), format!("github:NixOS/nixpkgs/{rev}#{n}"));
        run(&nix.to_string_lossy(), &["--extra-experimental-features", "nix-command flakes", "build", "--max-jobs", "0", "--out-link", &to.to_string_lossy(), &what], None).map_err(|_| format!("{n} could not be fetched"))?;
        for e in std::fs::read_dir(to.join("bin")).map_err(|e| e.to_string())?.flatten() {
            let link = dir.join("bin").join(e.file_name());
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(to.join("bin").join(e.file_name()), link).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
pub fn on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(name)).find(|p| p.is_file())
}
/// The same for who asks at every picture: looked up every few seconds only.
pub fn have(name: &str) -> Option<PathBuf> {
    static SEEN: Mutex<Option<HashMap<String, (Instant, Option<PathBuf>)>>> = Mutex::new(None);
    let mut s = SEEN.lock().ok()?;
    let all = s.get_or_insert_default();
    if let Some((_, v)) = all.get(name).filter(|v| v.0.elapsed().as_secs() < 5) {
        return v.clone();
    }
    let v = on_path(name);
    all.insert(name.into(), (Instant::now(), v.clone()));
    v
}
/// A program's answer, or what it complained about. `say` is written to it.
pub fn run(program: &str, args: &[&str], say: Option<&[u8]>) -> Result<Vec<u8>, String> {
    run_for(program, args, say, None)
}
/// The same, but it is not waited for longer than this: then it is ended, and that is the answer.
pub fn run_for(program: &str, args: &[&str], say: Option<&[u8]>, most: Option<Duration>) -> Result<Vec<u8>, String> {
    let mut c = Command::new(program)
        .args(args)
        .stdin(if say.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| format!("{program} is missing on this machine"))?;
    if let (Some(b), Some(mut i)) = (say, c.stdin.take()) {
        let _ = i.write_all(b);
    }
    let (done, late) = (std::sync::mpsc::channel::<()>(), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let (pid, l, rx) = (c.id() as i32, late.clone(), done.1);
    if let Some(t) = most {
        std::thread::spawn(move || {
            if rx.recv_timeout(t) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                l.store(true, std::sync::atomic::Ordering::SeqCst);
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        });
    }
    let o = c.wait_with_output().map_err(|e| e.to_string())?;
    let _ = done.0.send(());
    if late.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(format!("{program} does not answer"));
    }
    if o.status.success() {
        return Ok(o.stdout);
    }
    let e = String::from_utf8_lossy(&o.stderr);
    let e = e.lines().find(|l| !l.trim().is_empty()).unwrap_or("it did not work");
    Err(e.chars().take(110).collect())
}
/// Written beside and then put in its place, so that nobody ever reads half of it.
pub fn keep(to: &Path, b: &[u8]) {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let new = to.with_extension(format!("new{}-{n}", std::process::id()));
    if let Some(d) = to.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if std::fs::write(&new, b).is_ok() {
        let _ = std::fs::rename(new, to);
    }
}
pub fn name_of(t: &str) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    t.hash(&mut h);
    format!("{:016x}", h.finish())
}

// lists that glide ----------------------------------------------------------------------------------------------------
thread_local!(static SPEED: Cell<f32> = const { Cell::new(1.) });
/// While this is done, what glides goes so much further or less far.
pub fn at_speed(v: f32, f: impl FnOnce()) {
    SPEED.set(v);
    f();
    SPEED.set(1.);
}
/// How far something is scrolled, in our pixels. It glides there; `draw` says how far it can go.
pub struct Roll {
    from: Cell<f32>,
    to: Cell<f32>,
    begun: Cell<Instant>,
}
impl Default for Roll {
    fn default() -> Self {
        Roll { from: Cell::new(0.), to: Cell::new(0.), begun: Cell::new(Instant::now()) }
    }
}
impl Roll {
    pub fn now(&self) -> i32 {
        let t = out(self.begun.get().elapsed().as_secs_f32() / 0.17);
        (self.from.get() + (self.to.get() - self.from.get()) * t).round() as i32
    }
    pub fn by(&self, d: i32) {
        self.set((self.to.get() + d as f32 * SPEED.get()).round() as i32);
    }
    pub fn set(&self, v: i32) {
        self.from.set(self.now() as f32);
        self.to.set(v.max(0) as f32);
        self.begun.set(Instant::now());
    }
    pub fn jump(&self, v: i32) {
        (self.from.set(v as f32), self.to.set(v as f32));
    }
    /// What is there, and how much of it is seen. Gives back where it is now.
    pub fn fit(&self, all: i32, seen: i32) -> i32 {
        let most = (all - seen).max(0) as f32;
        if self.to.get() > most {
            self.to.set(most);
        }
        self.now().clamp(0, most as i32)
    }
    /// So that this part of it can be seen.
    pub fn show(&self, y: i32, h: i32, seen: i32) {
        let to = self.to.get() as i32;
        if y < to {
            self.set(y);
        } else if y + h > to + seen {
            self.set(y + h - seen);
        }
    }
    /// For `App::since`: only as long as it really glides, and a little.
    pub fn since(&self) -> Instant {
        brief(self.begun.get(), 190)
    }
}
/// A moment for `App::since` after which there is only so much time (in ms) to be drawn.
pub fn brief(t: Instant, ms: u64) -> Instant {
    t.checked_sub(Duration::from_millis(900u64.saturating_sub(ms))).unwrap_or(t)
}

/// Without the small coloured pictures that no pixel letter can be.
pub fn bare(t: &str) -> String {
    t.chars().filter(|c| !matches!(*c as u32, 0x1F000.. | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE00..=0xFE0F | 0x200B..=0x200D | 0xE000..=0xF8FF)).collect()
}
/// Text in lines of so many letters, if possible broken between words.
pub fn lines(t: &str, cols: usize) -> Vec<String> {
    let (cols, mut out) = (cols.max(6), vec![]);
    for l in t.lines() {
        let mut now = String::new();
        let mut n = 0;
        for w in l.split(' ') {
            let mut w = w;
            let mut k = w.chars().count();
            if n > 0 && n + 1 + k > cols {
                out.push(std::mem::take(&mut now));
                n = 0;
            } else if n > 0 {
                now.push(' ');
                n += 1;
            }
            while k > cols {
                let at = w.char_indices().nth(cols - n).map_or(w.len(), |c| c.0);
                now.push_str(&w[..at]);
                out.push(std::mem::take(&mut now));
                w = &w[at..];
                (k, n) = (w.chars().count(), 0);
            }
            now.push_str(w);
            n += k;
        }
        out.push(now);
    }
    out
}
/// A line as it is, cut where it gets too long: for programs.
pub fn chop(t: &str, cols: usize) -> Vec<String> {
    let c: Vec<char> = t.chars().collect();
    if c.is_empty() { vec![String::new()] } else { c.chunks(cols.max(6)).map(|c| c.iter().collect()).collect() }
}
/// "3 hours ago", from "2027-01-01T10:20:30Z".
pub fn ago(t: &str) -> String {
    let n = |a: usize, b: usize| t.get(a..b).and_then(|v| v.parse::<i64>().ok());
    let (Some(d), Some(h), Some(m), Some(s)) = (t.get(..10).and_then(crate::days::from_iso), n(11, 13), n(14, 16), n(17, 19)) else { return String::new() };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs() as i64);
    let s = (now - (d * 86400 + h * 3600 + m * 60 + s)).max(0);
    let (n, w) = match s {
        ..60 => return "now".into(),
        ..3600 => (s / 60, "min"),
        ..86400 => (s / 3600, "hour"),
        ..2_592_000 => (s / 86400, "day"),
        ..31_536_000 => (s / 2_592_000, "month"),
        _ => (s / 31_536_000, "year"),
    };
    format!("{n} {w}{}", if n == 1 || w == "min" { "" } else { "s" })
}
/// 1234567 as "1.2M"
pub fn count(n: i64) -> String {
    match n {
        ..1000 => n.to_string(),
        ..10_000 => format!("{:.1}k", n as f32 / 1000.),
        ..1_000_000 => format!("{}k", n / 1000),
        _ => format!("{:.1}M", n as f32 / 1e6),
    }
}

// pictures ------------------------------------------------------------------------------------------------------------
type Job = (String, (i32, i32), bool, String, Wake, Arc<Mutex<Option<Option<Photo>>>>);
struct One {
    got: Arc<Mutex<Option<Option<Photo>>>>,
    photo: Option<Photo>,
    done: Option<Instant>,
    used: u64,
}
/// Pictures from the net or from files, as large as they are needed. Asked for while drawing, they come when they are
/// there; three are fetched at a time, and what has scrolled by meanwhile comes last.
pub struct Pics {
    all: RefCell<HashMap<String, One>>,
    beat: Cell<u64>,
    last: Cell<Option<Instant>>,
    wake: Wake,
    fresh: Arc<std::sync::atomic::AtomicBool>,
}
type Queue = (Mutex<VecDeque<Job>>, Condvar);
fn queue() -> &'static Queue {
    static Q: OnceLock<Arc<Queue>> = OnceLock::new();
    Q.get_or_init(|| {
        let q: Arc<Queue> = Default::default();
        for _ in 0..3 {
            let q = q.clone();
            std::thread::spawn(move || loop {
                let Ok(mut all) = q.0.lock() else { return };
                let job = loop {
                    match all.pop_back() {
                        Some(j) => break j,
                        None => match q.1.wait(all) {
                            Ok(a) => all = a,
                            Err(_) => return,
                        },
                    }
                };
                drop(all);
                let (at, size, fill, _, wake, to) = job;
                // nobody waits for it any more
                if Arc::strong_count(&to) < 2 {
                    continue;
                }
                let v = std::panic::catch_unwind(|| fetch(&at, size, fill)).ok().flatten();
                if let Ok(mut s) = to.lock() {
                    *s = Some(v);
                }
                wake();
            });
        }
        q
    })
}
/// The file of a picture, fetched if it has to be.
pub fn file(at: &str) -> Option<PathBuf> {
    let to = cache().join("pictures").join(name_of(at));
    if let Some(path) = at.strip_prefix("gh:") {
        // out of a repository, which may be a private one
        if !to.is_file() {
            keep(&to, &run("gh", &["api", path, "-H", "Accept: application/vnd.github.raw"], None).ok()?);
        }
        return Some(to);
    }
    if let Some(what) = at.strip_prefix("sp:") {
        // Spotify says for everything it has where its picture lies
        if !to.is_file() {
            let u = format!("https://open.spotify.com/oembed?url=https://open.spotify.com/{what}");
            let b = run("curl", &["-fsSL", "--max-time", "15", &u], None).ok()?;
            let v: serde_json::Value = serde_json::from_slice(&b).ok()?;
            let b = run("curl", &["-fsSL", "--max-time", "25", "--max-filesize", "16000000", v["thumbnail_url"].as_str()?], None).ok()?;
            keep(&to, &b);
        }
        return Some(to);
    }
    if !at.starts_with("http") {
        return Some(PathBuf::from(at));
    }
    if !to.is_file() {
        let b = run("curl", &["-fsSL", "--proto", "=https,http", "--max-time", "25", "--max-filesize", "16000000", at], None).ok()?;
        keep(&to, &b);
    }
    Some(to)
}
/// The same, but only if it is there already.
pub fn fetched(at: &str) -> Option<PathBuf> {
    Some(cache().join("pictures").join(name_of(at))).filter(|p| p.is_file())
}
fn fetch(at: &str, (w, h): (i32, i32), fill: bool) -> Option<Photo> {
    let i = image::ImageReader::open(file(at)?).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let i = if fill { i.resize_to_fill(w as u32, h as u32, image::imageops::FilterType::Triangle) } else { i.thumbnail(w as u32, h as u32) };
    let a = i.to_rgba8();
    let mut rgb = Vec::with_capacity((a.width() * a.height() * 3) as usize);
    for p in a.pixels() {
        let [r, g, b, k] = p.0;
        rgb.extend([r, g, b].map(|v| ((v as u32 * k as u32 + 128 * (255 - k as u32)) / 255) as u8));
    }
    Some(Photo { w: a.width() as i32, h: a.height() as i32, rgb: Arc::new(rgb), ..Default::default() })
}
pub enum Pic {
    Here(Photo, Instant),
    Coming,
    None,
}
impl Pics {
    pub fn new(wake: Wake) -> Pics {
        let fresh: Arc<std::sync::atomic::AtomicBool> = Default::default();
        let f = fresh.clone();
        let wake: Wake = Arc::new(move || {
            f.store(true, std::sync::atomic::Ordering::SeqCst);
            wake()
        });
        Pics { all: Default::default(), beat: Cell::new(0), last: Cell::new(None), wake, fresh }
    }
    /// For `tick`: a picture has come since the last time.
    pub fn news(&self) -> bool {
        self.fresh.swap(false, std::sync::atomic::Ordering::SeqCst)
    }
    /// For `App::since`: as long as the newest picture fades in.
    pub fn since(&self) -> Option<Instant> {
        self.last.get().map(|t| brief(t, 330))
    }
    /// `size` in the picture's pixels; `fill`: cut to just this size, else as much as fits in it.
    pub fn get(&self, at: &str, size: (i32, i32), fill: bool) -> Pic {
        if at.is_empty() || size.0 < 1 || size.1 < 1 {
            return Pic::None;
        }
        let key = format!("{at} {}x{} {fill}", size.0, size.1);
        self.beat.set(self.beat.get() + 1);
        let mut all = self.all.borrow_mut();
        if let Some(o) = all.get_mut(&key) {
            o.used = self.beat.get();
            if o.done.is_none() {
                match o.got.lock().ok().and_then(|mut g| g.take()) {
                    Some(v) => {
                        (o.photo, o.done) = (v, Some(Instant::now()));
                        self.last.set(o.done);
                    }
                    None => return Pic::Coming,
                }
            }
            return match &o.photo {
                Some(p) => Pic::Here(p.clone(), o.done.unwrap()),
                None => Pic::None,
            };
        }
        if all.len() > 160 {
            let mut old: Vec<u64> = all.values().map(|o| o.used).collect();
            old.sort_unstable();
            let least = old[40];
            all.retain(|_, o| o.used > least);
        }
        let got: Arc<Mutex<Option<Option<Photo>>>> = Default::default();
        all.insert(key.clone(), One { got: got.clone(), photo: None, done: None, used: self.beat.get() });
        let q = queue();
        if let Ok(mut v) = q.0.lock() {
            v.push_back((at.into(), size, fill, key, self.wake.clone(), got));
        }
        q.1.notify_one();
        Pic::Coming
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_in_lines() {
        assert_eq!(lines("one two three", 7), ["one two", "three"]);
        assert_eq!(lines("abcdefghijklmnop qr", 6), ["abcdef", "ghijkl", "mnop", "qr"]);
        assert_eq!(lines("a\n\nb", 6), ["a", "", "b"]);
        assert_eq!(lines("äöü äöü ä", 7), ["äöü äöü", "ä"]);
    }
    #[test]
    fn a_list_stops_at_its_end() {
        let r = Roll::default();
        r.by(500);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(r.fit(300, 100), 200);
        r.show(0, 10, 100);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!((r.fit(300, 100), r.fit(50, 100)), (0, 0));
    }
    #[test]
    fn numbers_and_times() {
        assert_eq!([count(999), count(1234), count(45_678), count(2_500_000)], ["999", "1.2k", "45k", "2.5M"]);
        assert_eq!((ago("2001-01-01T00:00:00Z").ends_with("years"), ago("x").as_str()), (true, ""));
    }
}
