//! Music from files: what there is, what plays, and the window for it. `Deck` plays on when its window is closed; the
//! control center, the widget and the page on the iPad have their hands on the same one.

use crate::{
    apps::{tell, App, Reply},
    draw::{entry, short, tool, tools, Pen, TOOLS},
    keys::{Code, CTRL, SHIFT},
    kit::{self, brief, Later, Pic, Pics, Roll},
    motion::{out, over, R},
    sound::{self, Voice},
    theme::*,
    viewer::Wake,
};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{atomic::{AtomicBool, Ordering::SeqCst}, Arc},
    time::Instant,
};

pub fn is_music(p: &Path) -> bool {
    p.extension().is_some_and(|e| ["mp3", "m4a", "aac", "flac", "ogg", "opus", "wav", "aiff", "wma"].contains(&e.to_string_lossy().to_lowercase().as_str()))
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
pub struct Song {
    pub at: PathBuf,
    pub title: String,
    pub by: String,
    pub album: String,
    pub long: f64,
    track: i64,
    changed: u64,
}
impl Song {
    pub fn plain(p: &Path) -> Song {
        Song { at: p.into(), title: p.file_stem().unwrap_or_default().to_string_lossy().to_string(), ..Default::default() }
    }
}
/// What is there, from a list that is kept; only files that are new are looked into.
fn library(dir: &Path) -> Vec<Song> {
    let keep = kit::cache().join("music.json");
    let old: HashMap<PathBuf, Song> = std::fs::read(&keep).ok().and_then(|b| serde_json::from_slice::<Vec<Song>>(&b).ok()).unwrap_or_default().into_iter().map(|s| (s.at.clone(), s)).collect();
    let (mut dirs, mut files) = (vec![(dir.to_path_buf(), 0)], vec![]);
    while let Some((d, deep)) = dirs.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let (p, hidden) = (e.path(), e.file_name().to_string_lossy().starts_with('.'));
            let Ok(m) = std::fs::metadata(&p) else { continue };
            if m.is_dir() && deep < 6 && !hidden {
                dirs.push((p, deep + 1));
            } else if m.is_file() && is_music(&p) && !hidden && files.len() < 20_000 {
                let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_secs());
                files.push((p, t));
            }
        }
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let new: Vec<_> = files.iter().filter(|f| old.get(&f.0).is_none_or(|o| o.changed != f.1)).collect();
    let mut fresh: HashMap<PathBuf, Song> = std::thread::scope(|s| {
        let all: Vec<_> = (0..3)
            .map(|_| {
                s.spawn(|| {
                    let mut v = vec![];
                    while let Some((p, t)) = new.get(next.fetch_add(1, SeqCst)) {
                        v.push((p.clone(), Song { changed: *t, ..look(p) }));
                    }
                    v
                })
            })
            .collect();
        all.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });
    let mut all: Vec<Song> = files.iter().filter_map(|(p, _)| fresh.remove(p).or_else(|| old.get(p).cloned())).collect();
    all.sort_by_cached_key(|s| (s.by.to_lowercase(), s.album.to_lowercase(), s.track, s.title.to_lowercase()));
    if let Ok(b) = serde_json::to_vec(&all) {
        kit::keep(&keep, &b);
    }
    all
}
fn look(p: &Path) -> Song {
    let mut s = Song::plain(p);
    let Ok(b) = kit::run("ffprobe", &["-v", "quiet", "-print_format", "json", "-show_format", "-show_entries", "stream_tags", &p.to_string_lossy()], None) else { return s };
    let v: serde_json::Value = serde_json::from_slice(&b).unwrap_or_default();
    s.long = v["format"]["duration"].as_str().and_then(|t| t.parse().ok()).unwrap_or(0.);
    let tag = |name: &str| {
        [&v["format"]["tags"], &v["streams"][0]["tags"]].into_iter().filter_map(|t| t.as_object()).flatten().find(|t| t.0.to_lowercase() == name).and_then(|t| t.1.as_str()).map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
    };
    if let Some(t) = tag("title") {
        s.title = t;
    }
    s.by = tag("artist").or_else(|| tag("album_artist")).unwrap_or_default();
    s.album = tag("album").unwrap_or_default();
    s.track = tag("track").and_then(|t| t.split('/').next()?.parse().ok()).unwrap_or(0);
    s
}
/// The picture inside a file, or the one that lies beside it.
fn cover(p: &Path) -> Option<PathBuf> {
    let to = kit::cache().join("covers").join(kit::name_of(&p.to_string_lossy()) + ".png");
    if to.is_file() {
        return Some(to);
    }
    let b = kit::run("ffmpeg", &["-nostdin", "-v", "error", "-i", &p.to_string_lossy(), "-an", "-frames:v", "1", "-vf", "scale=360:360:force_original_aspect_ratio=decrease", "-c:v", "png", "-f", "image2pipe", "-"], None).unwrap_or_default();
    if b.len() > 100 {
        kit::keep(&to, &b);
        return Some(to);
    }
    ["cover.jpg", "cover.png", "folder.jpg", "front.jpg", "Cover.jpg"].iter().map(|n| p.with_file_name(n)).find(|p| p.is_file())
}

// what plays ----------------------------------------------------------------------------------------------------------
pub struct Deck {
    pub list: Vec<Song>,
    pub at: usize,
    voice: Option<Voice>,
    from: f64,
    pub plays: bool,
    ended: Arc<AtomicBool>,
    pub mix: bool,
    /// 0 no, 1 all, 2 this one
    pub again: u8,
    pub cover: Option<PathBuf>,
    covering: Option<Later<(PathBuf, Option<PathBuf>)>>,
    pub since: Instant,
    wake: Wake,
}
pub type Decks = Rc<RefCell<Deck>>;
impl Deck {
    pub fn new(wake: Wake) -> Deck {
        Deck { list: vec![], at: 0, voice: None, from: 0., plays: false, ended: Default::default(), mix: false, again: 0, cover: None, covering: None, since: Instant::now(), wake }
    }
    pub fn song(&self) -> Option<&Song> {
        self.list.get(self.at)
    }
    pub fn place(&self) -> f64 {
        self.from + self.voice.as_ref().map_or(0., |v| v.at())
    }
    pub fn play(&mut self, list: Vec<Song>, at: usize) -> Reply {
        (self.list, self.at) = (list, at);
        self.start(0.)
    }
    pub fn start(&mut self, from: f64) -> Reply {
        let s = self.song()?.clone();
        self.voice = None;
        let ended: Arc<AtomicBool> = Default::default();
        self.ended = ended.clone();
        let wake = self.wake.clone();
        self.voice = Voice::file(&s.at, from, move || {
            ended.store(true, SeqCst);
            wake();
        });
        (self.from, self.plays) = (from, self.voice.is_some());
        if from == 0. {
            self.since = Instant::now();
            let p = s.at.clone();
            self.cover = None;
            self.covering = Some(Later::start(&self.wake, move || {
                let c = cover(&p);
                (p, c)
            }));
        }
        if self.voice.is_none() { tell("For music, ffmpeg has to be there") } else { None }
    }
    pub fn pause(&mut self, on: bool) {
        match &self.voice {
            Some(v) => {
                v.pause(on);
                self.plays = !on;
            }
            None if !on => _ = self.start(0.),
            _ => {}
        }
    }
    pub fn toggle(&mut self) {
        self.pause(self.plays);
    }
    pub fn go(&mut self, by: i32) {
        let n = self.list.len();
        if n == 0 {
            return;
        }
        if by < 0 && self.place() > 4. {
            _ = self.start(0.);
            return;
        }
        self.at = if self.mix && n > 2 {
            // any but this one
            let r = Instant::now().duration_since(self.since).subsec_nanos() as usize / 7 + self.at * 31;
            (self.at + 1 + r % (n - 1)) % n
        } else {
            (self.at as i32 + by).rem_euclid(n as i32) as usize
        };
        self.start(0.);
    }
    pub fn seek(&mut self, to: f64) {
        let was = self.plays;
        self.start(to.max(0.01));
        if !was {
            self.pause(true);
        }
    }
    pub fn tick(&mut self) -> bool {
        if let Some((p, c)) = self.covering.as_ref().and_then(|c| c.take()) {
            self.covering = None;
            if self.song().is_some_and(|s| s.at == p) {
                self.cover = c;
                return true;
            }
        }
        if !self.ended.swap(false, SeqCst) {
            return false;
        }
        match self.again {
            2 => _ = self.start(0.),
            0 if !self.mix && self.at + 1 >= self.list.len() => (self.voice, self.plays, self.from) = (None, false, 0.),
            _ => self.go(1),
        }
        true
    }
    pub fn stop(&mut self) {
        (self.voice, self.plays, self.from) = (None, false, 0.);
    }
}
pub fn said(t: f64) -> String {
    let t = t.max(0.) as i64;
    if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) }
}

// what it looks like: shared with Spotify -----------------------------------------------------------------------------
/// A record that turns, `s` wide; with a cover it is the cover, in large pixels, and the record looks out behind it.
pub fn record(p: &mut Pen, (x, y, s): (i32, i32, i32), cover: Option<(&Pics, &str)>, turn: f32, come: f32) {
    let (paper, soft, quiet) = (p.paper, p.soft(), p.quiet());
    let has = cover.map(|(c, at)| c.get(at, (s, s), true));
    let (cx, r) = match &has {
        Some(Pic::Here(..)) => (x as f32 + s as f32 * (0.5 + 0.30 * over(come)), s as f32 * 0.47),
        _ => (x as f32 + s as f32 / 2., s as f32 * 0.5),
    };
    let cy = y as f32 + s as f32 / 2.;
    let (dark, light) = if paper { (TOP, GROUND) } else { (GROUND, TOP) };
    // `n`: grooves and light are as wide as so many of our pixels make them
    let look = |u: f32, v: f32, n: f32| {
            let d = u.hypot(v) / r;
            if d > 1. {
                return None;
            }
            let a = v.atan2(u) - turn;
            let shine = (a * 2.).cos() > 0.86;
            Some(if d > 0.96 {
                quiet
            } else if d < 0.06 {
                light
            } else if d < 0.36 {
                if (a * 2.).cos() > 0.1 { SEL } else { soft }
            } else if shine && ((d * r * n) as i32) % 3 == 0 {
                light
            } else if ((d * r * n) as i32) % 4 == 0 {
                QUIET
            } else {
                dark
            })
    };
    let all = ((cx - r) as i32, y, (r * 2.) as i32 + 1, s);
    let fine = p.half(all, |i, j| look(all.0 as f32 + i as f32 / 2. + 0.25 - cx, y as f32 + j as f32 / 2. + 0.25 - cy, 1.5));
    if !fine {
        for j in y..y + s {
            for i in all.0..all.0 + all.2 {
                if let Some(l) = look(i as f32 + 0.5 - cx, j as f32 + 0.5 - cy, 1.) {
                    p.c.dot(i, j, l);
                }
            }
        }
    }
    if let Some(Pic::Here(f, _)) = has {
        p.c.photo((x, y, s, s), &f, (s * p.g.p, s * p.g.p));
        p.c.frame(x - 1, y - 1, s + 2, s + 2, quiet);
    }
}
/// The bars dance as the sound does.
pub fn dance(p: &mut Pen, (x, y, w, h): R, on: bool) {
    // twice as fine as the rest: more bars, that grow in small steps, each with a light cap
    let (n, ink) = ((w / 5).max(1) as usize, p.ink());
    if h > 3 {
        let v = if on { sound::bars(n) } else { vec![0.; n] };
        let high: Vec<i32> = v.iter().map(|v| ((h as f32 * 2. * v) as i32 / 3 * 3).max(2)).collect();
        if p.half((x, y, n as i32 * 5, h), |i, j| {
            let (k, up) = (high[(i / 10) as usize], h * 2 - 1 - j);
            (i % 10 < 8 && up < k && (up % 3 < 2 || k < 3)).then_some(if up + 5 > k && k > 3 { TOP } else { ink })
        }) {
            return;
        }
    }
    let n = (w / 7).max(1) as usize;
    let v = if on { sound::bars(n) } else { vec![0.; n] };
    for (i, v) in v.iter().enumerate() {
        let k = ((h as f32 * v) as i32 / 3 * 3).max(1);
        let (ink, bx) = (p.ink(), x + i as i32 * 7);
        for j in (0..k).step_by(3) {
            p.c.rect(bx, y + h - j - 2, 5, 2, if j + 6 > k { TOP } else { ink });
        }
    }
}
/// Back, play, on, and how far it is; `n` is the number of the first. Gives back where the bar lies.
pub fn hands(p: &mut Pen, id: u64, n: usize, (x, y, w): (i32, i32, i32), plays: bool, at: f64, long: f64) -> (i32, i32) {
    let (quiet, soft, plain) = (p.quiet(), p.soft(), p.c.plain());
    tool(p, id, n, x, y, "first", false);
    tool(p, id, n + 1, x + 19, y, if plays { "pause" } else { "play" }, false);
    tool(p, id, n + 2, x + 38, y, "last", false);
    let ty = y + if plain { 1 } else { 5 };
    p.c.right(x + 92, ty, &said(at), TOP);
    p.c.right(x + w, ty, &said(long), quiet);
    let (a, b) = (x + 100, x + w - 38);
    if b > a + 10 {
        p.c.rect(a, y + 7, b - a, 3, soft);
        let k = ((at / long.max(1.)).clamp(0., 1.) * (b - a) as f64) as i32;
        let ink = p.ink();
        p.c.rect(a, y + 7, k, 3, ink);
        p.c.field(a + k - 3, y + 5, 7, 7, TOP, TOP, p.round);
        p.touch((a - 4, y, b - a + 8, TOOLS), id, n + 3);
    }
    (a, b - a)
}
/// Where it can be heard, if that is nowhere yet.
/// Does nobody hear what is played?
pub fn unheard() -> bool {
    let (ears, speakers) = sound::ears();
    !(ears > 0 || speakers && !sound::afar())
}
pub fn hint(p: &mut Pen, id: u64, n: usize, x: i32, y: i32, w: i32) -> bool {
    if !unheard() {
        return false;
    }
    let t = if sound::afar() { "Hear it where you sit" } else { "Nobody hears it yet: a page for that" };
    let t = short(p, t, w - 12);
    let tw = p.c.wide(&t) + 9;
    tool(p, id, n, x + (w - tw) / 2, y, &t, true);
    true
}

pub struct Music {
    deck: Decks,
    dir: PathBuf,
    all: Vec<Song>,
    reading: Option<Later<Vec<Song>>>,
    seen: Vec<usize>,
    text: String,
    pick: usize,
    roll: Roll,
    pics: Pics,
    bar: Cell<(i32, i32)>,
    born: Instant,
    fit: Cell<i32>,
}
const ROW: i32 = 15;
impl Music {
    pub fn new(deck: Decks, dir: PathBuf, wake: Wake) -> Music {
        let d = dir.clone();
        Music { deck, reading: Some(Later::start(&wake, move || library(&d))), dir, all: vec![], seen: vec![], text: String::new(), pick: 0, roll: Roll::default(), pics: Pics::new(wake), bar: Cell::new((0, 1)), born: Instant::now(), fit: Cell::new(100) }
    }
    fn sift(&mut self) {
        let t = self.text.to_lowercase();
        self.seen = (0..self.all.len()).filter(|i| { let s = &self.all[*i]; t.is_empty() || [&s.title, &s.by, &s.album].iter().any(|v| v.to_lowercase().contains(&t)) }).collect();
        self.pick = 0;
        self.roll.jump(0);
    }
    fn start(&mut self, k: usize) -> Reply {
        if k >= self.seen.len() {
            return None;
        }
        self.pick = k;
        let list = self.seen.iter().map(|i| self.all[*i].clone()).collect();
        self.deck.borrow_mut().play(list, k)
    }
}
impl App for Music {
    fn least(&self) -> (i32, i32) {
        (250, 130)
    }
    fn tick(&mut self) -> bool {
        if let Some(all) = self.reading.as_ref().and_then(|r| r.take()) {
            self.reading = None;
            self.all = all;
            self.sift();
            self.born = Instant::now();
            return true;
        }
        self.pics.news() || self.deck.borrow().plays
    }
    fn since(&self) -> Option<Instant> {
        let t = self.roll.since().max(self.born).max(self.deck.borrow().since);
        Some(t.max(self.pics.since().unwrap_or(t)))
    }
    fn loops(&self) -> bool {
        self.deck.borrow().plays
    }
    /// It dances as long as it plays and is seen.
    fn dances(&self) -> bool {
        self.deck.borrow().plays
    }
    fn draw(&self, p: &mut Pen, id: u64, (x, y, w, h): R, front: bool) {
        let (plain, quiet, soft) = (p.c.plain(), p.quiet(), p.soft());
        let d = self.deck.borrow();
        let side = if w > 330 && !plain { (w * 2 / 5).clamp(130, 210) } else { 0 };
        let foot = TOOLS + 3;
        tools(p, (x, y, w));
        let n = self.seen.len();
        let t = if self.reading.is_some() { "Looking for music".into() } else if n == 1 { "1 song".into() } else { format!("{n} songs") };
        p.c.text(x + 9, y + if plain { 1 } else { 5 }, &t, quiet);
        tool(p, id, 1, x + w - 66, y, "Mix", d.mix);
        tool(p, id, 2, x + w - 38, y, ["Once", "All", "One"][d.again as usize], d.again > 0);
        entry(p, (x + 96, y + 1, (w - 170).max(40)), &self.text, "Look for", front);
        let (y0, hh) = (y + TOOLS, h - TOOLS - foot);
        // what plays
        if side > 0 {
            p.c.rect(x, y0, side, hh, p.ground());
            p.c.rect(x + side, y0, 1, hh, p.line());
            let s = (side * 11 / 20).min(hh - 78).max(30);
            let t = self.born.elapsed().as_secs_f32();
            let turn = if d.plays { (t * 12.).floor() / 12. * 2.2 } else { 0. };
            let cover = d.cover.as_ref().map(|c| c.to_string_lossy().to_string());
            let come = p.part(d.since, 420., 0.);
            record(p, (x + (side - s * if cover.is_some() { 5 } else { 4 } / 4) / 2, y0 + 12, s), cover.as_ref().map(|c| (&self.pics, c.as_str())), turn, come);
            if let Some(s1) = d.song() {
                let ty = y0 + s + 20;
                let off = ((1. - out(come)) * 20.) as i32;
                let (a, b) = (short(p, &s1.title, side - 16), short(p, if s1.by.is_empty() { &s1.album } else { &s1.by }, side - 16));
                p.c.middle(x + off, ty, side, &a, TOP);
                p.c.middle(x - off, ty + 12, side, &b, quiet);
            } else {
                p.c.middle(x, y0 + s + 24, side, "Choose a song", quiet);
            }
            let low = y0 + hh - if hint(p, id, 9, x, y0 + hh - 20, side) { 24 } else { 5 };
            dance(p, (x + 10, (low - 26).max(y0 + s + 46), side - 20, 22.min(low - y0 - s - 46).max(1)), d.plays);
        }
        // the songs
        let (lx, lw) = (x + side + 1, w - side - 1);
        p.touch((lx, y0, lw, hh), id, 8);
        self.fit.set(hh);
        if n == 0 && self.reading.is_none() {
            let at = self.dir.to_string_lossy().replace(&*crate::files::home().to_string_lossy(), "~");
            let t = if self.all.is_empty() { format!("Put music into {at}") } else { "None is called so".into() };
            p.c.middle(lx, y0 + hh / 2 - 4, lw, &short(p, &t, lw - 10), quiet);
        }
        let row = if plain { 8 } else { ROW };
        let top = self.roll.fit(n as i32 * row + 4, hh);
        let now = d.song().map(|s| s.at.as_path());
        for k in (top / row) as usize..n.min(((top + hh) / row + 1) as usize) {
            let (s, ry) = (&self.all[self.seen[k]], y0 + 2 + k as i32 * row - top);
            if ry < y0 || ry + row > y0 + hh + 2 {
                continue;
            }
            let come = ((1. - out(p.part(self.born, 220., (k as i32 - top / row).min(20) as f32 * 18.))) * 40.) as i32;
            let on = now == Some(&s.at);
            if on || k == self.pick && front || p.over(id, 1000 + k) {
                p.c.field(lx + 4, ry, lw - 12, row - 1, if on { SEL } else { soft }, if on { SEL } else { soft }, p.round);
            }
            let ink = if on { GROUND } else { TOP };
            let ty = ry + if plain { 0 } else { 4 };
            let half = (lw - 60) * 3 / 5;
            let (a, b) = (short(p, &s.title, half - 14), short(p, &s.by, lw - 60 - half));
            p.c.text(lx + 10 + come, ty, &a, ink);
            p.c.text(lx + 10 + half + come, ty, &b, if on { GROUND } else { quiet });
            p.c.right(lx + lw - 12, ty, &said(s.long), if on { GROUND } else { quiet });
            p.touch((lx, ry, lw - 6, row), id, 1000 + k);
        }
        slider(p, (lx + lw - 5, y0 + 3, hh - 6), n as i32 * row + 4, hh, top);
        let fy = y + h - foot;
        p.c.rect(x, fy, w, foot, p.ground());
        p.c.rect(x, fy, w, 1, p.line());
        self.bar.set(hands(p, id, 3, (x + 7, fy + 2, w - 16), d.plays, d.place(), d.song().map_or(0., |s| s.long)));
    }
    fn key(&mut self, c: Code, m: u8) -> Reply {
        let n = self.seen.len();
        match c {
            Code::Char(' ') if self.text.is_empty() => self.deck.borrow_mut().toggle(),
            Code::Char('u') if m & CTRL != 0 => {
                self.text.clear();
                self.sift();
            }
            Code::Char(l) if m & !SHIFT == 0 => {
                self.text.push(l);
                self.sift();
            }
            Code::Back if self.text.pop().is_some() => self.sift(),
            Code::Esc if !self.text.is_empty() => {
                self.text.clear();
                self.sift();
            }
            Code::Enter => return self.start(self.pick),
            Code::Up | Code::Down | Code::PageUp | Code::PageDown if n > 0 => {
                let by = match c { Code::Up => -1, Code::Down => 1, Code::PageUp => -10, _ => 10 };
                self.pick = (self.pick as i32 + by).clamp(0, n as i32 - 1) as usize;
                self.roll.show(self.pick as i32 * ROW, ROW + 4, self.fit.get());
            }
            Code::Left | Code::Right if m & SHIFT != 0 || m & crate::keys::ALT != 0 => self.deck.borrow_mut().go(if c == Code::Left { -1 } else { 1 }),
            Code::Left | Code::Right => {
                let mut d = self.deck.borrow_mut();
                let to = d.place() + if c == Code::Left { -10. } else { 10. };
                d.seek(to);
            }
            _ => {}
        }
        None
    }
    fn click(&mut self, n: usize, at: (i32, i32), twice: bool) -> Reply {
        let mut d = self.deck.borrow_mut();
        match n {
            1 => d.mix = !d.mix,
            2 => d.again = (d.again + 1) % 3,
            3 => d.go(-1),
            4 => d.toggle(),
            5 => d.go(1),
            6 => {
                let (x, w) = self.bar.get();
                let long = d.song().map_or(0., |s| s.long);
                d.seek((at.0 - x) as f64 / w.max(1) as f64 * long);
            }
            9 => return Some(crate::apps::Say::Set("sound.afar", "on".into())),
            1000.. => {
                drop(d);
                if self.pick == n - 1000 && twice || self.deck.borrow().song().is_none() {
                    return self.start(n - 1000);
                }
                self.pick = n - 1000;
            }
            _ => {}
        }
        None
    }
    fn glides(&self) -> bool {
        true
    }
    fn wheel(&mut self, down: bool) {
        self.roll.by(if down { 45 } else { -45 });
    }
    fn paste(&mut self, t: &str) {
        self.text.extend(t.chars().filter(|c| !c.is_control()));
        self.sift();
    }
}
/// How far down one is.
pub fn slider(p: &mut Pen, (x, y, h): (i32, i32, i32), all: i32, seen: i32, top: i32) {
    if all > seen && !p.c.plain() {
        let b = (h * seen / all).max(8);
        p.c.rect(x, y + (h - b) * top / (all - seen), 2, b, QUIET);
    }
}
/// For those who only want to know for a moment.
pub fn fresh(t: Instant) -> Instant {
    brief(t, 430)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_is_music() {
        assert!(is_music(Path::new("A b.FLAC")) && !is_music(Path::new("mp3")));
        assert_eq!((said(61.9), said(3600.)), ("1:01".into(), "1:00:00".into()));
    }
}
