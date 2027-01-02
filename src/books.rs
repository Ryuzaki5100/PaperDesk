//! Books: a shelf with what there is to read, and a book with pages that turn. It knows where one was in each of them,
//! what was marked and written beside it, and how long one has read today. A small worm eats its way along the page.

use crate::{
    apps::{tell, App, Reply, Say},
    canvas::{glyph, Photo},
    draw::{entry, mark, short, tool, tools, Pen, TOOLS},
    epub::{self, Offer, Book, GUTENBERG, Kind, Part, BOLD, ITALIC},
    keys::{Code, CTRL, SHIFT},
    kit::{self, Later, Pic, Pics, Roll},
    motion::{both, out, over, R},
    music::slider,
    sound::{cue, Cue},
    theme::*,
    viewer::Wake,
};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

pub fn is_book(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("epub"))
}

// what is kept ---------------------------------------------------------------------------------------------------------
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
struct Mark {
    part: usize,
    from: usize,
    /// for what is marked in the text; nothing for a ribbon
    to: usize,
    text: String,
    note: String,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
struct Kept {
    at: PathBuf,
    title: String,
    by: String,
    cover: Option<PathBuf>,
    part: usize,
    from: usize,
    far: f32,
    /// when it was last open, in seconds since 1970
    opened: u64,
    want: bool,
    done: bool,
    /// not on the shelf any more, though its file is there
    away: bool,
    marks: Vec<Mark>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
struct Look {
    /// dots of a letter, in halves of ours
    size: i32,
    theme: usize,
    /// dots between two lines
    lines: i32,
    /// two pages where there is room
    two: bool,
    /// straight on both sides
    even: bool,
}
impl Default for Look {
    fn default() -> Look {
        Look { size: 2, theme: 0, lines: 4, two: true, even: true }
    }
}
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
struct Shelf {
    books: Vec<Kept>,
    /// seconds of every day
    days: BTreeMap<String, u32>,
    /// minutes a day
    goal: u32,
    look: Look,
    /// other catalogues: what they are called, and where they are
    places: Vec<(String, String)>,
}
impl Default for Shelf {
    fn default() -> Shelf {
        Shelf { books: vec![], days: BTreeMap::new(), goal: 10, look: Look::default(), places: vec![] }
    }
}
const GOALS: [u32; 7] = [5, 10, 15, 20, 30, 45, 60];
fn file() -> PathBuf {
    crate::files::home_data().join("books.json")
}
fn folder() -> PathBuf {
    crate::files::home().join("Books")
}
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs())
}
/// Every book in the folder and those that were opened from elsewhere; only what is new is looked into.
fn gather(known: Vec<Kept>, more: Option<PathBuf>) -> Vec<Kept> {
    let (mut dirs, mut files) = (vec![(folder(), 0)], vec![]);
    while let Some((d, deep)) = dirs.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if p.is_dir() && deep < 4 && !is_book(&p) {
                dirs.push((p, deep + 1));
            } else if is_book(&p) && p.is_file() && files.len() < 5000 {
                files.push(p);
            }
        }
    }
    files.extend(more);
    files.sort();
    files.dedup();
    let mut all = known;
    for p in files {
        if !all.iter().any(|k| k.at == p) {
            let b = Book::open(&p).ok();
            let title = b.as_ref().map_or_else(|| p.file_stem().unwrap_or_default().to_string_lossy().to_string(), |b| b.title.clone());
            all.push(Kept { title, by: b.as_ref().map_or(String::new(), |b| b.by.clone()), cover: b.as_ref().and_then(|b| b.cover()), at: p, ..Default::default() });
        }
    }
    all
}

// pages ---------------------------------------------------------------------------------------------------------------
/// Something on a line: a word, a picture, a rule.
#[derive(Clone, Debug)]
struct Bit {
    x: i32,
    w: i32,
    text: String,
    style: u8,
    /// how large a dot is
    q: i32,
    from: usize,
    link: Option<String>,
    pic: Option<(PathBuf, i32)>,
}
#[derive(Clone, Debug)]
struct Line {
    h: i32,
    bits: Vec<Bit>,
    /// it does not stay at the foot of a page without the next
    hold: bool,
    /// empty: gone at the head of a page
    gap: bool,
    from: usize,
}
/// How a page is set: its size and the letters, in the terminal's points; without pixels in our dots, in its own letters.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Set {
    w: i32,
    h: i32,
    q: i32,
    lines: i32,
    even: bool,
    bold: bool,
    cell: Option<i32>,
}
/// A letter in columns of dots, without the empty ones beside it.
fn letter(c: char, style: u8) -> ([u8; 7], i32) {
    let g = glyph(c);
    let a = g.iter().position(|c| *c != 0).unwrap_or(0);
    let b = g.iter().rposition(|c| *c != 0).unwrap_or(1);
    let (mut v, mut n) = ([0; 7], b + 1 - a.min(b));
    v[..n].copy_from_slice(&g[b + 1 - n..=b]);
    if style & BOLD != 0 {
        for i in (0..n + 1).rev() {
            v[i] |= if i > 0 { v[i - 1] } else { 0 };
        }
        n += 1;
    }
    (v, n as i32)
}
fn wide(t: &str, style: u8, q: i32, s: &Set) -> i32 {
    match s.cell {
        Some(one) => t.chars().count() as i32 * one,
        None => t.chars().map(|c| if c == ' ' { 4 } else { letter(c, style).1 + 1 }).sum::<i32>() * q,
    }
}
/// The lines of a part.
fn set(p: &Part, s: &Set) -> Vec<Line> {
    let mut all: Vec<Line> = vec![];
    let plain = s.cell.is_some();
    let gap = |n: i32, from: usize| Line { h: if plain { 8 } else { n * s.q }, bits: vec![], hold: false, gap: true, from };
    for b in &p.blocks {
        let (mut left, mut right, mut q, mut style, mut before) = (0, 0, s.q, if s.bold { BOLD } else { 0 }, 5);
        let u = if plain { 6 } else { s.q * 6 };
        match &b.kind {
            Kind::Head(n) => {
                (style, before) = (BOLD, if *n < 3 { 14 } else { 9 });
                if !plain {
                    q = match n { 1 => s.q * 2, 2 => s.q * 3 / 2, _ => s.q };
                }
            }
            Kind::Quote => (left, right, style) = (u * 2, u * 2, style | ITALIC),
            Kind::Item(d, _) => (left, before) = (u * 2 * *d as i32, 3),
            Kind::Code => left = u,
            Kind::Pic(at, w, h) => {
                if plain {
                    continue;
                }
                // small ones may grow to twice their size, large ones have to fit
                let k = (s.w as f32 / *w as f32).min(s.h as f32 * 0.94 / *h as f32).min(s.q as f32 / 1.5);
                let (w, h) = (((*w as f32 * k) as i32).max(4), ((*h as f32 * k) as i32).max(4));
                all.push(gap(4, b.from));
                all.push(Line { h: h + s.q * 2, bits: vec![Bit { x: (s.w - w) / 2, w, text: String::new(), style: 0, q, from: b.from, link: None, pic: Some((at.clone(), h)) }], hold: false, gap: false, from: b.from });
                continue;
            }
            Kind::Rule => {
                all.push(gap(6, b.from));
                all.push(Line { h: if plain { 8 } else { s.q * 8 }, bits: vec![Bit { x: s.w / 2 - u * 2, w: u * 4, text: "* * *".into(), style: 0, q, from: b.from, link: None, pic: None }], hold: false, gap: false, from: b.from });
                all.push(gap(6, b.from));
                continue;
            }
            Kind::Text => {}
        }
        if !all.is_empty() {
            all.push(gap(before, b.from));
        }
        let head = matches!(b.kind, Kind::Head(_));
        let high = if plain { 8 } else { q * (8 + if head { 3 } else { s.lines }) };
        let room = (s.w - left - right).max(u * 4);
        let blank = if plain { s.cell.unwrap_or(6) } else { q * 4 };
        let (mut bits, mut x, mut first): (Vec<Bit>, i32, bool) = (vec![], 0, true);
        // where words may be drawn apart: the first bit of each
        let mut starts: Vec<usize> = vec![];
        let mut done = |bits: &mut Vec<Bit>, starts: &mut Vec<usize>, x: &mut i32, last: bool, from: usize| {
            let rest = room - *x;
            if b.middle || matches!(b.kind, Kind::Head(1)) {
                bits.iter_mut().for_each(|b| b.x += rest / 2);
            } else if s.even && !last && !plain && !head && b.kind != Kind::Code && starts.len() > 3 && rest < q * 5 * (starts.len() as i32 - 1) {
                let n = starts.len() as i32 - 1;
                let dots = rest / q;
                for (k, w) in starts.iter().enumerate() {
                    let more = dots * k as i32 / n * q;
                    let end = starts.get(k + 1).copied().unwrap_or(bits.len());
                    bits[*w..end].iter_mut().for_each(|b| b.x += more);
                }
            }
            if let (Kind::Item(_, sign), true) = (&b.kind, first && !b.kind.eq(&Kind::Item(0, String::new()))) {
                if !sign.is_empty() {
                    let w = wide(sign, style, q, s);
                    bits.insert(0, Bit { x: -w - blank, w, text: sign.clone(), style, q, from, link: None, pic: None });
                }
            }
            first = false;
            bits.iter_mut().for_each(|b| b.x += left);
            let from = bits.first().map_or(from, |b| b.from);
            all.push(Line { h: high, bits: std::mem::take(bits), hold: head, gap: false, from });
            starts.clear();
            *x = 0;
        };
        // words, each made of pieces that look different
        let mut word: Vec<Bit> = vec![];
        let (mut at, mut spaces) = (b.from, 0);
        let mut lay = |word: &mut Vec<Bit>, bits: &mut Vec<Bit>, starts: &mut Vec<usize>, x: &mut i32, spaces: &mut i32| {
            if word.is_empty() {
                return;
            }
            let w: i32 = word.iter().map(|b| b.w).sum();
            let lead = if bits.is_empty() && b.kind != Kind::Code { 0 } else { *spaces * blank };
            if *x + lead + w > room && !bits.is_empty() {
                done(bits, starts, x, false, word[0].from);
            } else {
                *x += lead;
            }
            *spaces = 0;
            starts.push(bits.len());
            for mut p in word.drain(..) {
                // longer than a line: it is broken somewhere
                while *x + p.w > room && p.text.chars().count() > 1 {
                    let mut n = 0;
                    let mut w = 0;
                    for c in p.text.chars() {
                        let one = wide(&c.to_string(), p.style, q, s);
                        if *x + w + one > room && (n > 0 || *x > 0) {
                            break;
                        }
                        (n, w) = (n + 1, w + one);
                    }
                    let cut = p.text.char_indices().nth(n).map_or(p.text.len(), |c| c.0);
                    let rest = p.text.split_off(cut);
                    let from = p.from + n;
                    if n > 0 {
                        bits.push(Bit { x: *x, w, ..p.clone() });
                        *x += w;
                    }
                    done(bits, starts, x, true, from);
                    starts.push(0);
                    p.w = wide(&rest, p.style, q, s);
                    (p.text, p.from) = (rest, from);
                    if p.text.is_empty() {
                        break;
                    }
                }
                p.x = *x;
                *x += p.w;
                bits.push(p);
            }
        };
        for r in &b.runs {
            let st = r.style | style;
            let mut piece = String::new();
            let mut from = at;
            for c in r.text.chars().chain(['\0']) {
                if matches!(c, ' ' | '\n' | '\0') {
                    if !piece.is_empty() {
                        let t = std::mem::take(&mut piece);
                        word.push(Bit { x: 0, w: wide(&t, st, q, s), text: t, style: st, q, from, link: r.link.clone(), pic: None });
                    }
                    if c == ' ' || c == '\n' {
                        lay(&mut word, &mut bits, &mut starts, &mut x, &mut spaces);
                        at += 1;
                    }
                    if c == ' ' {
                        spaces += 1;
                    }
                    if c == '\n' {
                        // the end of a line that was meant
                        spaces = 0;
                        word.push(Bit { x: 0, w: 0, text: String::new(), style: st, q, from: at, link: None, pic: None });
                        let keep = std::mem::take(&mut x);
                        x = room + 1;
                        if bits.is_empty() {
                            x = 0;
                        }
                        let _ = keep;
                        lay(&mut word, &mut bits, &mut starts, &mut x, &mut spaces);
                    }
                    from = at;
                } else {
                    if piece.is_empty() {
                        from = at;
                    }
                    piece.push(c);
                    at += 1;
                }
            }
        }
        lay(&mut word, &mut bits, &mut starts, &mut x, &mut spaces);
        if !bits.is_empty() {
            done(&mut bits, &mut starts, &mut x, true, at);
        }
    }
    all
}
/// Which lines are on which page.
fn cut(all: &[Line], h: i32) -> Vec<(usize, usize)> {
    let (mut v, mut a) = (vec![], 0);
    while a < all.len() {
        while a < all.len() && all[a].gap {
            a += 1;
        }
        let (mut b, mut y) = (a, 0);
        while b < all.len() && (y + all[b].h <= h || b == a) {
            y += all[b].h;
            b += 1;
        }
        if b < all.len() {
            // a heading goes along with what it is about
            let mut c = b;
            while c > a + 1 && (all[c - 1].hold || all[c - 1].gap) {
                c -= 1;
            }
            if c > a + 1 || !all[a].hold {
                b = c.max(a + 1);
            }
        }
        if a < all.len() {
            v.push((a, b));
        }
        a = b.max(a + 1);
    }
    if v.is_empty() {
        v.push((0, 0));
    }
    v
}
struct Laid {
    part: usize,
    set: Set,
    lines: Vec<Line>,
    pages: Vec<(usize, usize)>,
}
impl Laid {
    fn page_of(&self, from: usize) -> usize {
        self.pages.iter().rposition(|p| self.lines.get(p.0).is_some_and(|l| l.from <= from)).unwrap_or(0)
    }
    fn from(&self, page: usize) -> usize {
        self.pages.get(page).and_then(|p| self.lines.get(p.0)).map_or(0, |l| l.from)
    }
}

// themes of a page -----------------------------------------------------------------------------------------------------
const THEMES: [&str; 6] = ["Original", "Quiet", "Paper", "Bold", "Calm", "Focus"];
#[derive(Clone, Copy, PartialEq)]
struct Inks {
    page: Rgb,
    ink: Rgb,
    soft: Rgb,
    lit: Rgb,
}
/// All of them out of the desktop's own colours.
fn inks(theme: usize, pal: &Palette) -> Inks {
    let c = |i: u8| pal[i as usize];
    let (mut lo, mut hi) = (c(GROUND), c(TOP));
    let paper = light(lo) > light(hi);
    if paper {
        (lo, hi) = (hi, lo);
    }
    let (page, ink) = match THEMES[theme % 6] {
        "Quiet" => (mix(c(GROUND), c(LIFT), 0.8), mix(c(TOP), c(QUIET), 0.3)),
        "Paper" => (mix(hi, c(SEL), 0.07), lo),
        "Calm" => (mix(hi, c(SEL), 0.38), lo),
        "Focus" => (mix(lo, [0, 0, 0], 0.45), mix(hi, c(SEL), 0.25)),
        _ => (c(GROUND), c(TOP)),
    };
    Inks { page, ink, soft: mix(page, ink, 0.45), lit: mix(page, c(SEL), 0.5) }
}

// drawn points ---------------------------------------------------------------------------------------------------------
#[derive(Clone)]
struct Sheet {
    w: i32,
    h: i32,
    v: Vec<u8>,
}
impl Sheet {
    fn new(w: i32, h: i32, c: Rgb) -> Sheet {
        let (w, h) = (w.max(1), h.max(1));
        Sheet { w, h, v: c.repeat((w * h) as usize) }
    }
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgb) {
        let (x0, x1) = (x.clamp(0, self.w), (x + w).clamp(0, self.w));
        for j in y.clamp(0, self.h)..(y + h).clamp(0, self.h) {
            let a = (j * self.w * 3) as usize;
            self.v[a + x0 as usize * 3..a + x1 as usize * 3].as_chunks_mut::<3>().0.fill(c);
        }
    }
    fn text(&mut self, x: i32, y: i32, t: &str, style: u8, q: i32, c: Rgb) {
        let mut x = x;
        for l in t.chars() {
            if l == ' ' {
                x += 4 * q;
                continue;
            }
            let (g, n) = letter(l, style);
            for (i, col) in g.iter().take(n as usize).enumerate() {
                for j in (0..8).filter(|j| col >> j & 1 == 1) {
                    // leaning letters: the upper dots stand further on
                    let lean = if style & ITALIC != 0 { (6 - j) * q / 3 } else { 0 };
                    self.rect(x + i as i32 * q + lean, y + j * q, q, q, c);
                }
            }
            x += (n + 1) * q;
        }
    }
    fn lay(&mut self, x: i32, y: i32, f: &Photo) {
        for j in 0..f.h.min(self.h - y) {
            let n = f.w.min(self.w - x);
            if n > 0 && y + j >= 0 && x >= 0 {
                let (a, b) = (((y + j) * self.w + x) as usize * 3, (j * f.w) as usize * 3);
                self.v[a..a + n as usize * 3].copy_from_slice(&f.rgb[b..b + n as usize * 3]);
            }
        }
    }
    fn photo(self) -> Photo {
        Photo { w: self.w, h: self.h, show: (self.w, self.h), rgb: Arc::new(self.v), ..Default::default() }
    }
}
/// A page on its way, `t` from 0 to 1: with two pages the leaf swings over the middle, with one it is rolled off.
fn turning(old: &Photo, new: &Photo, t: f32, back: bool, two: bool, k: &Inks) -> Photo {
    let (w, h) = (old.w as usize, old.h as usize);
    // backwards is the same film, run from its end
    let (old, new, t) = if back { (new, old, 1. - t) } else { (old, new, t) };
    let mut v = new.rgb.to_vec();
    let dark = |c: &mut [u8], by: f32| c.iter_mut().for_each(|v| *v = (*v as f32 * (1. - by)) as u8);
    let half = w / 2;
    let paper = mix(k.page, k.ink, 0.10);
    for y in 0..h {
        let a = y * w * 3;
        let (o, n, l) = (&old.rgb[a..a + w * 3], &new.rgb[a..a + w * 3], &mut v[a..a + w * 3]);
        if two {
            // the left side stays as it was until the leaf has come over
            l[..half * 3].copy_from_slice(&o[..half * 3]);
            let c = (t * std::f32::consts::PI).cos();
            let far = (half as f32 * c.abs()) as usize;
            for i in 0..far {
                let from = i * half / far.max(1);
                let (to, src) = if c > 0. { (half + i, &o[(half + from) * 3..][..3]) } else { (half - 1 - i, &n[(half - 1 - from) * 3..][..3]) };
                l[to * 3..to * 3 + 3].copy_from_slice(src);
                dark(&mut l[to * 3..to * 3 + 3], (1. - c.abs()) * 0.35);
            }
            // its shadow
            for i in far..(far + w / 40).min(half) {
                let to = if c > 0. { half + i } else { half - 1 - i };
                dark(&mut l[to * 3..to * 3 + 3], 0.3 * (1. - (i - far) as f32 * 40. / w as f32));
            }
        } else {
            let lean = (h - y) * w / h / 9;
            let edge = ((1. - t) * (w as f32 * 1.25)) as i32 - lean as i32;
            let roll = (w as f32 * 0.12 * (t * std::f32::consts::PI).sin().max(0.15)) as i32;
            let keep = edge.clamp(0, w as i32) as usize;
            l[..keep * 3].copy_from_slice(&o[..keep * 3]);
            for i in edge.max(0)..(edge + roll).min(w as i32) {
                let u = (i - edge) as f32 / roll.max(1) as f32;
                let c = mix(paper, [0, 0, 0], (u - 0.35).abs() * 0.4);
                l[i as usize * 3..i as usize * 3 + 3].copy_from_slice(&c);
            }
            for i in (edge + roll).max(0)..(edge + roll + w as i32 / 30).min(w as i32) {
                dark(&mut l[i as usize * 3..i as usize * 3 + 3], 0.28);
            }
        }
    }
    Photo { w: old.w, h: old.h, show: old.show, rgb: Arc::new(v), quick: true, ..Default::default() }
}

// the reader ----------------------------------------------------------------------------------------------------------
#[derive(Clone, Copy, PartialEq)]
enum Side {
    None,
    /// 0 contents, 1 ribbons, 2 what is marked
    List(usize),
    Look,
    Find,
}
struct Hit {
    part: usize,
    from: usize,
    text: String,
}
struct Turn {
    begun: Instant,
    back: bool,
    old: Photo,
}
struct Open {
    k: usize,
    book: Arc<Book>,
    parts: HashMap<usize, Arc<Part>>,
    coming: RefCell<HashMap<usize, Later<Part>>>,
    part: usize,
    from: usize,
    /// a place that is only known once its part is there: by name, or how far in it
    seek: Option<Result<String, f32>>,
    laid: RefCell<Option<Arc<Laid>>>,
    /// drawn spreads: which page of which part, and how
    drawn: RefCell<Vec<(String, Photo)>>,
    turn: Option<Turn>,
    wants: Cell<Option<bool>>,
    side: Side,
    side_at: Instant,
    roll: Roll,
    /// where one was before a jump
    before: Vec<(usize, usize)>,
    begun: Instant,
    hand: Instant,
    /// where the pages lie (ours), and a point of the terminal within
    place: Cell<(R, i32, bool)>,
    pick: Option<(usize, usize)>,
    picked: bool,
    at: Cell<(i32, i32)>,
    found: Vec<Hit>,
    finding: Option<Later<(String, Vec<Hit>)>>,
    sought: String,
    note: Option<usize>,
}
impl Open {
    fn step(&self) -> usize {
        1 + self.place.get().2 as usize
    }
    /// Where in the contents one is, seen from the end of the open pages.
    fn point(&self) -> Option<usize> {
        let ids = self.parts.get(&self.part).map(|p| &p.ids);
        let end = self.laid.borrow().as_ref().filter(|l| l.part == self.part).map_or(self.from, |l| {
            let page = l.page_of(self.from) / self.step() * self.step();
            l.from(page)
        });
        self.book.points.iter().rposition(|t| t.part < self.part || t.part == self.part && (t.place.is_empty() || ids.and_then(|i| i.get(&t.place)).is_some_and(|f| *f <= end)))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Room {
    Home,
    All,
    Want,
    Done,
    Shop,
}
const ROOMS: [(Room, &str, &str); 5] = [(Room::Home, "Home", "home"), (Room::All, "All", "book"), (Room::Want, "To read", "star"), (Room::Done, "Finished", "done"), (Room::Shop, "Free books", "down")];

pub struct Books {
    shelf: Shelf,
    /// what there is a file for
    here: Vec<usize>,
    gathering: Option<Later<(Vec<Kept>, Vec<bool>)>>,
    want: Option<PathBuf>,
    opening: Option<(usize, Later<Result<(Book, Part), String>>, Instant)>,
    open: Option<Open>,
    room: Room,
    text: String,
    pick: usize,
    roll: Roll,
    pics: Pics,
    born: Instant,
    menu: Option<(usize, i32, i32)>,
    offers: Vec<Offer>,
    asked: String,
    asking: Option<Later<Result<(String, Vec<Offer>), String>>>,
    /// the lists one came through
    way: Vec<String>,
    due: Option<Instant>,
    getting: Vec<(String, Later<Result<PathBuf, String>>)>,
    trouble: String,
    wake: Wake,
    dirty: Option<Instant>,
    beat: Instant,
    say: Option<String>,
    fit: Cell<i32>,
    across: Cell<usize>,
}
impl Books {
    pub fn new(wake: Wake) -> Books {
        let shelf: Shelf = std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut b = Books {
            here: shelf.books.iter().enumerate().filter(|b| !b.1.away).map(|b| b.0).collect(),
            shelf, gathering: None, want: None, opening: None, open: None, room: Room::Home, text: String::new(), pick: 0, roll: Roll::default(), pics: Pics::new(wake.clone()),
            born: Instant::now(), menu: None, offers: vec![], asked: "?".into(), asking: None, way: vec![], due: None, getting: vec![], trouble: String::new(), wake, dirty: None, beat: Instant::now(), say: None, fit: Cell::new(100), across: Cell::new(1),
        };
        b.gather(None);
        b
    }
    fn gather(&mut self, more: Option<PathBuf>) {
        let known = self.shelf.books.clone();
        self.gathering = Some(Later::start(&self.wake, move || {
            let all = gather(known, more);
            let here = all.iter().map(|k| k.at.is_file()).collect();
            (all, here)
        }));
    }
    fn save(&mut self) {
        self.dirty = None;
        if let Ok(b) = serde_json::to_vec(&self.shelf) {
            kit::keep(&file(), &b);
        }
    }
    fn touch(&mut self) {
        self.dirty.get_or_insert_with(Instant::now);
    }
    /// What the room shows, the one read last first.
    fn seen(&self) -> Vec<usize> {
        let t = self.text.to_lowercase();
        let mut v: Vec<usize> = self.here.iter().copied().filter(|i| {
            let k = &self.shelf.books[*i];
            let fits = t.is_empty() || k.title.to_lowercase().contains(&t) || k.by.to_lowercase().contains(&t);
            fits && match self.room { Room::Want => k.want, Room::Done => k.done, _ => true }
        }).collect();
        if self.room == Room::Home {
            v.sort_by_key(|i| std::cmp::Reverse(self.shelf.books[*i].opened));
        } else {
            v.sort_by_cached_key(|i| crate::files::order(&self.shelf.books[*i].title));
        }
        v
    }
    fn read(&mut self, k: usize) -> Reply {
        let at = self.shelf.books.get(k)?.at.clone();
        let part = self.shelf.books[k].part;
        self.menu = None;
        self.opening = Some((k, Later::start(&self.wake, move || Book::open(&at).map(|b| {
            let p = b.read(part.min(b.parts.len() - 1));
            (b, p)
        })), Instant::now()));
        cue(Cue::Open);
        None
    }
    fn begin(&mut self, k: usize, b: Book, p: Part) {
        let kept = &mut self.shelf.books[k];
        kept.opened = now();
        kept.part = kept.part.min(b.parts.len() - 1);
        (kept.title, kept.by) = (b.title.clone(), b.by.clone());
        let t = Instant::now();
        self.open = Some(Open {
            k, part: kept.part, from: kept.from, book: Arc::new(b), parts: HashMap::from([(kept.part, Arc::new(p))]), coming: Default::default(), seek: None, laid: Default::default(), drawn: Default::default(), turn: None, wants: Cell::new(None),
            side: Side::None, side_at: t, roll: Roll::default(), before: vec![], begun: t, hand: t, place: Cell::new(((0, 0, 1, 1), 1, false)), pick: None, picked: false, at: Cell::new((0, 0)), found: vec![], finding: None, sought: String::new(), note: None,
        });
        self.text.clear();
        self.touch();
    }
    fn leave(&mut self) {
        self.open = None;
        self.text.clear();
        self.born = Instant::now();
        self.roll.jump(0);
        self.save();
        cue(Cue::Close);
    }
    /// Where one is now, for the shelf.
    fn here_now(&mut self) {
        let Some(o) = &self.open else { return };
        let of = o.parts.get(&o.part).map_or(0., |p| o.from as f32 / p.long.max(1) as f32);
        let last = o.part + 1 == o.book.parts.len() && o.laid.borrow().as_ref().is_some_and(|l| l.part == o.part && l.page_of(o.from) + o.step() >= l.pages.len());
        let k = &mut self.shelf.books[o.k];
        (k.part, k.from, k.far) = (o.part, o.from, if last { 1. } else { o.book.far(o.part, of).min(0.99) });
        if last && !k.done {
            (k.done, k.want) = (true, false);
            self.say = Some("Finished. That was a good one".into());
            cue(Cue::Bell);
        }
        self.touch();
    }
    fn need(&self, i: usize) {
        let Some(o) = &self.open else { return };
        if i >= o.book.parts.len() || o.parts.contains_key(&i) || o.coming.borrow().contains_key(&i) {
            return;
        }
        let b = o.book.clone();
        o.coming.borrow_mut().insert(i, Later::start(&self.wake, move || b.read(i)));
    }
    fn spread(&self) -> Option<Photo> {
        let o = self.open.as_ref()?;
        o.drawn.borrow().last().map(|d| d.1.clone())
    }
    /// The next leaf, or the one before.
    fn turn(&mut self, back: bool) {
        let old = self.spread();
        let Some(o) = &mut self.open else { return };
        o.hand = Instant::now();
        (o.pick, o.picked, o.note) = (None, false, None);
        let (l, step) = (o.laid.borrow().clone(), o.step());
        let Some(l) = l.filter(|l| l.part == o.part) else { return };
        let page = l.page_of(o.from) / step * step;
        let to = if back { page.checked_sub(step) } else { Some(page + step).filter(|p| *p < l.pages.len()) };
        match to {
            Some(p) => o.from = l.from(p),
            None if back && o.part > 0 => (o.part, o.from, o.seek) = (o.part - 1, 0, Some(Err(1.))),
            None if !back && o.part + 1 < o.book.parts.len() => (o.part, o.from, o.seek) = (o.part + 1, 0, None),
            _ => return cue(Cue::Tick),
        }
        o.turn = old.map(|old| Turn { begun: Instant::now(), back, old });
        cue(Cue::Paper);
        self.arrive();
        self.here_now();
    }
    /// Somewhere else in the book.
    fn go(&mut self, part: usize, place: Result<usize, Result<String, f32>>) {
        let old = self.spread();
        let Some(o) = &mut self.open else { return };
        let was = (o.part, o.from);
        let back = part < o.part || part == o.part && matches!(&place, Ok(f) if *f < o.from);
        o.part = part.min(o.book.parts.len() - 1);
        match place {
            Ok(f) => (o.from, o.seek) = (f, None),
            Err(s) => (o.from, o.seek) = (0, Some(s)),
        }
        if o.before.last() != Some(&was) {
            o.before.push(was);
        }
        o.turn = old.map(|old| Turn { begun: Instant::now(), back, old });
        o.hand = Instant::now();
        (o.pick, o.picked) = (None, false);
        cue(Cue::Paper);
        self.arrive();
        self.here_now();
    }
    fn follow(&mut self, to: &str) -> Reply {
        if to.contains("://") {
            return Some(Say::Web(to.into()));
        }
        let (f, place) = to.split_once('#').unwrap_or((to, ""));
        let i = self.open.as_ref()?.book.part_of(f)?;
        self.go(i, if place.is_empty() { Ok(0) } else { Err(Ok(place.into())) });
        None
    }
    /// Parts that were read meanwhile are put in, and the place in them is found.
    fn arrive(&mut self) -> bool {
        let Some(o) = &mut self.open else { return false };
        let mut new = false;
        o.coming.borrow_mut().retain(|i, l| match l.take() {
            Some(p) => {
                o.parts.insert(*i, Arc::new(p));
                new = true;
                false
            }
            None => true,
        });
        let here = o.part;
        if o.parts.len() > 6 {
            o.parts.retain(|i, _| i.abs_diff(here) < 3);
        }
        if let (Some(p), Some(s)) = (o.parts.get(&o.part), o.seek.take()) {
            o.from = match s {
                Ok(name) => p.ids.get(&name).copied().unwrap_or(0),
                Err(of) => ((p.long as f32 * of) as usize).min(p.long.saturating_sub(1)),
            };
            new = true;
        }
        let i = o.part;
        for k in [i, i + 1, i.wrapping_sub(1)] {
            self.need(k);
        }
        if new {
            self.here_now();
        }
        new
    }
    fn search(&mut self) {
        let t = self.text.trim().to_lowercase();
        let Some(o) = &mut self.open else { return };
        if t.chars().count() < 2 || t == o.sought {
            return;
        }
        o.sought = t.clone();
        o.found.clear();
        let b = o.book.clone();
        o.finding = Some(Later::start(&self.wake, move || {
            let mut v = vec![];
            'all: for part in 0..b.parts.len() {
                for l in b.read(part).blocks {
                    let text = l.text();
                    let low: Vec<char> = text.chars().flat_map(|c| c.to_lowercase().next()).collect();
                    let what: Vec<char> = t.chars().collect();
                    let mut i = 0;
                    while i + what.len() <= low.len() {
                        if low[i..].starts_with(&what) {
                            let a = i.saturating_sub(18);
                            // from the start of a word
                            let a = if a == 0 { 0 } else { (a..i).find(|k| low[*k] == ' ').map_or(i, |k| k + 1) };
                            let t: String = text.chars().skip(a).take(70).collect::<String>().replace('\n', " ");
                            v.push(Hit { part, from: l.from + i, text: if a > 0 { format!("..{t}") } else { t } });
                            if v.len() > 300 {
                                break 'all;
                            }
                            i += what.len();
                        } else {
                            i += 1;
                        }
                    }
                }
            }
            (t, v)
        }));
    }
    /// The word that lies there, and its end.
    fn word_at(&self, (x, y): (i32, i32)) -> Option<(usize, usize, Option<String>)> {
        let o = self.open.as_ref()?;
        let ((px, py, pw, _), g, two) = o.place.get();
        let l = o.laid.borrow().clone().filter(|l| l.part == o.part)?;
        let page = l.page_of(o.from) / o.step() * o.step();
        let (mut x, mut y) = ((x - px) * g, (y - py) * g);
        let half = pw * g / 2;
        let mut n = page;
        if two && x > half {
            (x, n) = (x - half, page + 1);
        }
        let (mx, my) = margin(if two { half } else { pw * g }, l.set.w);
        (x, y) = (x - mx, y - my);
        let (a, b) = *l.pages.get(n)?;
        let mut at = 0;
        for k in &l.lines[a..b] {
            if y < at + k.h {
                let bit = k.bits.iter().rev().find(|b| b.x <= x + b.q * 2).or(k.bits.first())?;
                return Some((bit.from, bit.from + bit.text.chars().count(), bit.link.clone().filter(|_| y >= at && x < bit.x + bit.w + bit.q * 2 && x >= bit.x - bit.q)));
            }
            at += k.h;
        }
        None
    }
    fn words(&self, a: usize, b: usize) -> String {
        let Some(p) = self.open.as_ref().and_then(|o| o.parts.get(&o.part)) else { return String::new() };
        let mut v = vec![];
        for l in p.blocks.iter().filter(|l| l.from < b) {
            let t: String = l.text().chars().skip(a.saturating_sub(l.from)).take(b - l.from.max(a)).collect();
            if !t.trim().is_empty() && l.from + l.text().chars().count() > a {
                v.push(t.trim().to_string());
            }
        }
        v.join("\n")
    }
    fn ribbon(&self) -> Option<usize> {
        let o = self.open.as_ref()?;
        let l = o.laid.borrow().clone().filter(|l| l.part == o.part)?;
        let page = l.page_of(o.from) / o.step() * o.step();
        let (a, b) = (l.from(page), l.pages.get(page + o.step()).and_then(|p| l.lines.get(p.0)).map_or(usize::MAX, |l| l.from));
        self.shelf.books[o.k].marks.iter().position(|m| m.to == 0 && m.part == o.part && (a..b).contains(&m.from))
    }
    fn streak(&self) -> usize {
        let t = crate::days::now().0;
        let did = |d: i64| self.shelf.days.get(&crate::days::iso(d)).is_some_and(|s| *s >= self.shelf.goal * 60);
        (!did(t) as i64..).take_while(|n| did(t - n)).count()
    }
    /// The catalogue one is in; none: the free books of Project Gutenberg.
    fn ask(&mut self) {
        let t = self.text.trim().to_string();
        let u = match self.way.last() {
            Some(u) => u.clone(),
            None => format!("{GUTENBERG}?query={}&sort_order=downloads", coded(&t)),
        };
        if u == self.asked {
            return;
        }
        self.asked = u.clone();
        self.trouble.clear();
        self.offers.clear();
        self.asking = Some(Later::start(&self.wake, move || {
            let b = kit::run("curl", &["-fsSL", "--proto", "=https,http", "--max-time", "25", "--max-filesize", "12000000", &u], None).map_err(|_| "This catalogue cannot be reached now".to_string())?;
            let t = String::from_utf8_lossy(&b);
            if !t.contains("<feed") {
                return Err("There is no catalogue at this address".into());
            }
            // its own name comes before everything it has
            let name = t.split("<title").nth(1).and_then(|t| t.split('>').nth(1)).and_then(|t| t.split('<').next()).unwrap_or("").trim().to_string();
            Ok((name, epub::offers(&t, &u)))
        }));
    }
    /// An address was given instead of words: a book, or a catalogue that is remembered.
    fn address(&mut self) -> Reply {
        let u = self.text.trim().to_string();
        self.text.clear();
        self.due = None;
        let path = u.split(['?', '#']).next().unwrap_or("");
        if path.to_lowercase().ends_with(".epub") {
            let title = path.rsplit('/').next().unwrap_or("").trim_end_matches(".epub").replace(['_', '-'], " ");
            return self.load(Offer { title, get: u, ..Default::default() });
        }
        self.way = vec![u];
        self.ask();
        None
    }
    fn offered(&self) -> Vec<usize> {
        // in Gutenberg the words are looked for there, in others among what is listed
        let t = if self.way.is_empty() { String::new() } else { self.text.to_lowercase() };
        (0..self.offers.len()).filter(|i| t.is_empty() || self.offers[*i].title.to_lowercase().contains(&t) || self.offers[*i].by.to_lowercase().contains(&t)).collect()
    }
    fn fetch(&mut self, n: usize) -> Reply {
        let o = self.offers.get(n)?.clone();
        if !o.list.is_empty() {
            self.way.push(o.list);
            self.text.clear();
            self.ask();
            cue(Cue::Slide);
            return None;
        }
        self.load(o)
    }
    fn load(&mut self, o: Offer) -> Reply {
        if self.getting.iter().any(|g| g.0 == o.get) {
            return None;
        }
        let to = file_of(&o);
        if let Some(k) = self.shelf.books.iter().position(|k| k.at == to && !k.away && to.is_file()) {
            return self.read(k);
        }
        let u = o.get.clone();
        self.getting.push((o.get, Later::start(&self.wake, move || {
            let b = kit::run("curl", &["-fsSL", "--proto", "=https,http", "--max-time", "180", "--max-filesize", "120000000", &u], None).map_err(|_| "This one did not come".to_string())?;
            if !b.starts_with(b"PK") {
                return Err("What came is not a book".into());
            }
            kit::keep(&to, &b);
            Ok(to)
        })));
        cue(Cue::Sent);
        None
    }
}
fn coded(t: &str) -> String {
    t.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
fn file_of(o: &Offer) -> PathBuf {
    let name: String = o.title.chars().map(|c| if c.is_alphanumeric() || " ,-'".contains(c) { c } else { ' ' }).take(70).collect();
    folder().join(format!("{} ({}).epub", name.split_whitespace().collect::<Vec<_>>().join(" "), &kit::name_of(&o.get)[..6]))
}
/// Left and above, for a page so wide whose text is so wide.
fn margin(page: i32, text: i32) -> (i32, i32) {
    let m = (page - text) / 2;
    (m, m.min(page / 9))
}

// how it looks ---------------------------------------------------------------------------------------------------------
/// A worm that lives in books: `t` moves it, `n` says how long it is.
fn worm(p: &mut Pen, x: i32, y: i32, t: f32, n: i32) {
    let ink = p.ink();
    for i in (0..n).rev() {
        let up = ((t * 9. - i as f32 * 0.9).sin() * 1.6).round() as i32;
        p.c.field(x - i * 4, y - 2 + up, 5, 5, if i % 2 == 0 { ink } else { SEL }, ink, true);
    }
    let up = ((t * 9.).sin() * 1.6).round() as i32;
    p.c.rect(x + 2, y - 1 + up, 1, 1, GROUND);
    p.c.rect(x + 4, y - 5 + up, 1, 3, ink);
}
impl Books {
    /// A cover, or one that is made up.
    fn cover(&self, p: &mut Pen, (x, y, w, h): R, title: &str, by: &str, at: &str, clip: R) {
        let seen = |r: R| r.1 >= clip.1 && r.1 + r.3 <= clip.1 + clip.3;
        let pic = if at.is_empty() { Pic::None } else { self.pics.get(at, (w, h), true) };
        let edge = p.line();
        match pic {
            Pic::Here(f, _) if !p.c.plain() => p.photo_in((x, y, w, h), clip, &f, (w * p.g.p, h * p.g.p)),
            _ => {
                let n = title.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
                let (fill, ink) = [(SEL, GROUND), (DEEP, TOP), (QUIET, GROUND)][n as usize % 3];
                let (y0, y1) = (y.max(clip.1), (y + h).min(clip.1 + clip.3));
                p.c.rect(x, y0, w, y1 - y0, fill);
                for j in y0.max(y + h * 2 / 3)..y1.min(y + h - 5) {
                    for i in x + 6..x + w - 3 {
                        let on = match n / 3 % 3 { 0 => (i + j) % 6 == 0, 1 => i % 5 == 0 && j % 3 == 0, _ => (i - j).rem_euclid(7) == 0 };
                        if on {
                            p.c.dot(i, j, ink);
                        }
                    }
                }
                let cols = ((w - 10) / 6).max(3) as usize;
                let t = kit::lines(title, cols);
                for (k, l) in t.iter().take(((h * 2 / 3 - 14) / 10).max(1) as usize).enumerate() {
                    if seen((x, y + 7 + k as i32 * 10, 1, 8)) {
                        p.c.text(x + 7, y + 7 + k as i32 * 10, &l.chars().take(cols).collect::<String>(), ink);
                    }
                }
                let _ = by;
            }
        }
        // the fold at its back
        let (y0, y1) = (y.max(clip.1), (y + h).min(clip.1 + clip.3));
        p.c.shade(x + 2, y0, 1, y1 - y0, SHADE, 0.6);
        if y >= clip.1 && y + h <= clip.1 + clip.3 {
            p.c.frame(x - 1, y - 1, w + 2, h + 2, edge);
        }
    }
    fn bar(&self, p: &mut Pen, x: i32, y: i32, w: i32, far: f32) {
        let (soft, ink) = (p.soft(), p.ink());
        p.c.rect(x, y, w, 3, soft);
        p.c.rect(x, y, (w as f32 * far) as i32, 3, ink);
    }
    fn library(&self, p: &mut Pen, id: u64, (x, y, w, h): R, front: bool) {
        let (plain, quiet) = (p.c.plain(), p.quiet());
        tools(p, (x, y, w));
        let side = if w > 300 && !plain { 92 } else { 0 };
        let ew = (w - 120).clamp(60, 200);
        entry(p, (x + w - ew - 6, y + 1, ew), &self.text, if self.room == Room::Shop { "Look for free books" } else { "Look for" }, front);
        let (y0, hh) = (y + TOOLS, h - TOOLS);
        if side > 0 {
            p.c.text(x + 9, y + 5, "Books", TOP);
            p.c.rect(x, y0, side, hh, p.ground());
            p.c.rect(x + side, y0, 1, hh, p.line());
            for (i, (r, name, sign)) in ROOMS.iter().enumerate() {
                let ry = y0 + 6 + i as i32 * 17;
                if *r == self.room {
                    p.slab((id, "room"), (x + 4, ry, side - 8, 15), SEL, SEL);
                } else if p.over(id, 40 + i) {
                    let s = p.soft();
                    p.c.field(x + 4, ry, side - 8, 15, s, s, p.round);
                }
                let ink = if *r == self.room { GROUND } else { TOP };
                mark(p, sign, x + 9, ry + 4, ink);
                p.c.text(x + 22, ry + 4, name, ink);
                p.touch((x, ry, side, 17), id, 40 + i);
            }
        } else {
            let i = ROOMS.iter().position(|r| r.0 == self.room).unwrap_or(0);
            tool(p, id, 46, x + 4, y, ROOMS[i].1, false);
        }
        let (lx, lw) = (x + side + 1, w - side - 1);
        let clip = (lx, y0, lw, hh);
        p.touch(clip, id, 49);
        self.fit.set(hh);
        if self.room == Room::Shop {
            self.shop(p, id, clip);
        } else {
            let seen = self.seen();
            let (cw, ch) = if plain { (100, 8) } else if lw > 300 { (62, 92) } else { (50, 74) };
            let top = self.roll.now();
            let mut at = y0 + 10 - top;
            // the one that is being read
            let first = seen.first().filter(|i| self.room == Room::Home && self.text.is_empty() && self.shelf.books[**i].opened > 0).copied();
            if self.room == Room::Home && self.text.is_empty() && !plain {
                let goal = (lx + lw - 92, at, 82, 104);
                let has = lw > 290;
                if let Some(k) = first {
                    let b = &self.shelf.books[k];
                    let (bw, bh) = (70, 104);
                    let tx = lx + 12 + bw + 12;
                    let room = if has { goal.0 } else { lx + lw } - tx - 8;
                    if at + bh > y0 {
                        let up = p.over(id, 60) as i32 * 2;
                        self.cover(p, (lx + 12, at - up, bw, bh), &b.title, &b.by, &b.cover.as_ref().map_or(String::new(), |c| c.to_string_lossy().to_string()), clip);
                        p.touch((lx + 12, at, bw, bh), id, 60);
                        let line = |p: &mut Pen, dy: i32, t: &str, l: u8| {
                            if at + dy >= y0 && at + dy + 8 < y0 + hh {
                                p.c.text(tx, at + dy, t, l);
                            }
                        };
                        line(p, 2, "Go on reading", quiet);
                        for (i, l) in kit::lines(&b.title, (room / 6).max(6) as usize).iter().take(3).enumerate() {
                            line(p, 17 + i as i32 * 11, l, TOP);
                        }
                        let by = short(p, &b.by, room);
                        line(p, 53, &by, quiet);
                        if at + 70 > y0 && at + 100 < y0 + hh {
                            self.bar(p, tx, at + 70, room.min(110), b.far);
                            p.c.text(tx, at + 78, &format!("{}%", (b.far * 100.) as i32), quiet);
                            tool(p, id, 61, tx, at + 88, "Read", true);
                        }
                    }
                } else if at > y0 {
                    let t = if self.gathering.is_some() { "Looking for books" } else if seen.is_empty() { "No books yet" } else { "What shall it be?" };
                    p.c.text(lx + 14, at + 20, t, TOP);
                    let s = short(p, if seen.is_empty() { "Put EPUB files into ~/Books, or:" } else { "Choose one below" }, lw - if has { 120 } else { 24 });
                    p.c.text(lx + 14, at + 34, &s, quiet);
                    if seen.is_empty() {
                        tool(p, id, 44, lx + 13, at + 46, "Find free books", true);
                    }
                    let t = self.born.elapsed().as_secs_f32();
                    worm(p, lx + 40, at + 84, if p.part(self.born, 3000., 0.) < 1. { t } else { 0. }, 6);
                }
                if has && at + goal.3 < y0 + hh && at > y0 - 4 {
                    self.goal(p, id, goal);
                }
                at += 118;
            }
            // all others on their boards
            let list: Vec<usize> = seen.iter().copied().filter(|i| Some(*i) != first).collect();
            if seen.is_empty() && (self.room != Room::Home || !self.text.is_empty() || plain) {
                let t = match self.room { _ if !self.text.is_empty() => "None is called so", Room::Want => "Right click a book to put it here", Room::Done => "Finished books come here", _ => "Put EPUB files into ~/Books" };
                let t = short(p, t, lw - 12);
                p.c.middle(lx, y0 + hh / 2 - 4, lw, &t, quiet);
            }
            if plain {
                self.across.set(1);
                for (k, i) in list.iter().enumerate() {
                    let ry = at + k as i32 * 8;
                    if ry >= y0 && ry + 8 <= y0 + hh {
                        let b = &self.shelf.books[*i];
                        let t = short(p, &format!("{}  {}", b.title, b.by), lw - 40);
                        p.c.text(lx + 8, ry, &t, if k == self.pick { TOP } else { quiet });
                        p.c.right(lx + lw - 6, ry, &format!("{}%", (b.far * 100.) as i32), quiet);
                        p.touch((lx, ry, lw, 8), id, 2000 + i);
                    }
                }
                self.roll.fit(list.len() as i32 * 8 + 20, hh);
            } else {
                let n = ((lw - 12) / (cw + 14)).max(1);
                self.across.set(n as usize);
                let gap = (lw - n * cw) / (n + 1);
                let row = ch + 32;
                for (k, i) in list.iter().enumerate() {
                    let (c, r) = (k as i32 % n, k as i32 / n);
                    let (bx, by) = (lx + gap + c * (cw + gap), at + 4 + r * row);
                    if by + row < y0 || by > y0 + hh {
                        continue;
                    }
                    let b = &self.shelf.books[*i];
                    let come = ((1. - over(p.part(self.born, 300., (k as f32).min(12.) * 35.))) * 26.) as i32;
                    let on = k == self.pick && front;
                    let up = (p.over(id, 2000 + i) || on) as i32 * 3 - (p.push(id, 2000 + i) * 3.) as i32;
                    // the board it stands on
                    if c == 0 && by + ch + 1 >= y0 && by + ch + 5 < y0 + hh {
                        let (s, l) = (p.soft(), p.line());
                        p.c.rect(lx + 5, by + ch + 1, lw - 14, 4, s);
                        p.c.rect(lx + 5, by + ch + 1, lw - 14, 1, l);
                    }
                    self.cover(p, (bx, by - up + come, cw, ch), &b.title, &b.by, &b.cover.as_ref().map_or(String::new(), |c| c.to_string_lossy().to_string()), clip);
                    if on && by - up > y0 && by + ch < y0 + hh {
                        p.c.frame(bx - 2, by - up + come - 2, cw + 4, ch + 4, TOP);
                    }
                    let ty = by + ch + 9;
                    if ty >= y0 && ty + 18 < y0 + hh {
                        let t = short(p, &b.title, cw + gap / 2);
                        p.c.text(bx, ty, &t, TOP);
                        let t = if b.done { "Finished".into() } else if b.opened == 0 { "New".into() } else { format!("{}%", (b.far * 100.) as i32) };
                        p.c.text(bx, ty + 10, &t, quiet);
                    }
                    let (a, e) = (by.max(y0), (by + row - 4).min(y0 + hh));
                    p.touch((bx - 3, a, cw + 6, e - a), id, 2000 + i);
                }
                let all = at + top - y0 + (list.len() as i32 + n - 1) / n * row + 6;
                let top = self.roll.fit(all, hh);
                slider(p, (lx + lw - 5, y0 + 3, hh - 6), all, hh, top);
            }
        }
        if let Some((k, mx, my)) = self.menu {
            let b = &self.shelf.books[k];
            let all = ["Read", if b.want { "Not to read any more" } else { "To read" }, if b.done { "Not finished" } else { "Finished" }, "From the beginning", "Take off the shelf"];
            let (mw, mh) = (140, all.len() as i32 * 13 + 8);
            let (mx, my) = (mx.min(x + w - mw - 6).max(x + 2), my.min(y + h - mh - 6).max(y + 2));
            p.touch((x, y, w, h), id, 79);
            p.float((mx, my, mw, mh));
            for (i, t) in all.iter().enumerate() {
                let ry = my + 4 + i as i32 * 13;
                let over = p.over(id, 70 + i);
                if over {
                    p.c.field(mx + 3, ry, mw - 6, 13, SEL, SEL, p.round);
                }
                p.c.text(mx + 9, ry + 3, t, if over { GROUND } else { TOP });
                p.touch((mx, ry, mw, 13), id, 70 + i);
            }
        }
    }
    /// How long one has read today, as a ring that closes, and the last seven days.
    fn goal(&self, p: &mut Pen, id: u64, (x, y, w, h): R) {
        let (quiet, soft, line) = (p.quiet(), p.soft(), p.line());
        let ground = p.ground();
        p.c.field(x, y, w, h, ground, if p.over(id, 62) { TOP } else { line }, p.round);
        p.c.middle(x, y + 5, w, "Today", quiet);
        let t = crate::days::now().0;
        let s = self.shelf.days.get(&crate::days::iso(t)).copied().unwrap_or(0);
        let k = s as f32 / (self.shelf.goal * 60) as f32;
        let k = k.min(1.) * out(p.part(self.born, 700., 100.));
        let (cx, cy) = (x as f32 + w as f32 / 2., y as f32 + 42.);
        for j in -26..26 {
            for i in -26..26 {
                let (u, v) = (i as f32 + 0.5, j as f32 + 0.5);
                let d = u.hypot(v);
                if (20. ..25.).contains(&d) {
                    let a = (u.atan2(-v) / std::f32::consts::TAU).rem_euclid(1.);
                    p.c.dot((cx + u) as i32, (cy + v) as i32, if a < k { SEL } else { soft });
                }
            }
        }
        p.c.middle(x, y + 34, w, &(s / 60).to_string(), TOP);
        p.c.middle(x, y + 44, w, &format!("of {}", self.shelf.goal), quiet);
        for d in 0..7 {
            let did = self.shelf.days.get(&crate::days::iso(t - 6 + d)).copied().unwrap_or(0);
            let f = if did >= self.shelf.goal * 60 { SEL } else if did > 0 { QUIET } else { soft };
            p.c.field(x + 8 + d as i32 * 10, y + 74, 7, 7, f, line, p.round);
        }
        let n = self.streak();
        p.c.middle(x, y + 88, w, &if n == 1 { "1 day".into() } else if n > 0 { format!("{n} days") } else { "minutes".to_string() }, quiet);
        p.touch((x, y, w, h), id, 62);
    }
    fn shop(&self, p: &mut Pen, id: u64, (x, y, w, h): R) {
        let (quiet, line) = (p.quiet(), p.line());
        // the catalogues
        let mut bx = x + 5;
        if self.way.len() > 1 {
            tool(p, id, 47, bx, y, "back", false);
            bx += 21;
        }
        for (i, name) in std::iter::once("Gutenberg").chain(self.shelf.places.iter().map(|s| s.0.as_str())).enumerate() {
            let t = short(p, name, 90);
            let tw = p.c.wide(&t) + 12;
            if bx + tw > x + w {
                break;
            }
            let on = if i == 0 { self.way.is_empty() } else { self.way.first() == self.shelf.places.get(i - 1).map(|s| &s.1) };
            tool(p, id, 50 + i, bx, y, &t, on);
            bx += tw;
        }
        p.c.rect(x, y + TOOLS - 1, w, 1, line);
        let (y, h) = (y + TOOLS, h - TOOLS);
        let seen = self.offered();
        if seen.is_empty() {
            let t = if self.asking.is_some() || self.due.is_some() { "The worm is looking" } else if !self.trouble.is_empty() { &self.trouble } else { "Nothing like that" };
            let t = short(p, t, w - 12);
            p.c.middle(x, y + h / 2 + 8, w, &t, quiet);
            if self.asking.is_none() {
                let t = short(p, "An address of a catalogue or a book works too", w - 12);
                p.c.middle(x, y + h / 2 + 21, w, &t, quiet);
            }
            let t = (self.born.elapsed().as_secs_f32() * 10.).floor() / 10.;
            if !p.c.plain() && self.asking.is_some() {
                worm(p, x + w / 2 - 30 + ((t * 18.) as i32) % 70, y + h / 2 - 8, t, 6);
            }
            return;
        }
        let plain = p.c.plain();
        let row = if plain { 8 } else { 52 };
        let top = self.roll.fit(seen.len() as i32 * row + 20, h);
        for (at, k) in seen.iter().copied().enumerate() {
            let o = &self.offers[k];
            let ry = y + 6 + at as i32 * row - top;
            if ry + row < y || ry > y + h {
                continue;
            }
            let has = self.shelf.books.iter().any(|b| !b.away && b.at == file_of(o));
            let comes = self.getting.iter().any(|g| g.0 == o.get);
            let word = if !o.list.is_empty() { "Open" } else if comes { "Comes" } else if has { "Read" } else { "Get" };
            if plain {
                if ry >= y && ry + 8 <= y + h {
                    let t = short(p, &format!("{}  {}", o.title, o.by), w - 50);
                    p.c.text(x + 8, ry, &t, if at == self.pick { TOP } else { quiet });
                    p.c.right(x + w - 6, ry, word, TOP);
                    p.touch((x, ry, w, 8), id, 5000 + k);
                }
                continue;
            }
            if at == self.pick {
                let (a, b) = ((ry - 3).max(y + 1), (ry + row - 4).min(y + h - 1));
                let s = p.soft();
                if b > a {
                    p.c.rect(x + 5, a, w - 14, b - a, s);
                }
            }
            let (cw, ch) = (30, 44);
            self.cover(p, (x + 10, ry, cw, ch), &o.title, &o.by, &o.cover, (x, y, w, h));
            let room = w - cw - 74;
            let l = kit::lines(&o.title, (room / 6).max(8) as usize);
            for (i, t) in l.iter().take(2).enumerate() {
                if ry + 3 + i as i32 * 11 >= y && ry + 12 + i as i32 * 11 < y + h {
                    p.c.text(x + 50, ry + 3 + i as i32 * 11, t, TOP);
                }
            }
            if ry + 28 >= y && ry + 37 < y + h {
                let t = short(p, &o.by, room);
                p.c.text(x + 50, ry + 28, &t, quiet);
            }
            let (a, b) = (ry.max(y), (ry + row).min(y + h));
            p.touch((x, a, w - 50, b - a), id, 3000 + k);
            if ry + 10 >= y && ry + 30 < y + h {
                let bw = p.c.wide(word) + 9;
                tool(p, id, 5000 + k, x + w - 14 - bw, ry + 12, word, !has && !comes);
            }
        }
        let all = seen.len() as i32 * row + 20;
        if top + h >= all - 12 && !plain && self.way.is_empty() {
            p.c.text(x + 10, y + h - 11, "From Project Gutenberg", quiet);
        }
        slider(p, (x + w - 5, y + 3, h - 6), all, h, top);
    }

    fn reader(&self, p: &mut Pen, id: u64, (x, y, w, h): R, front: bool) {
        let Some(o) = &self.open else { return };
        let (plain, quiet) = (p.c.plain(), p.quiet());
        let look = &self.shelf.look;
        let foot = if plain { 8 } else { 15 };
        tools(p, (x, y, w));
        tool(p, id, 1, x + 3, y, "back", false);
        tool(p, id, 2, x + 22, y, "list", matches!(o.side, Side::List(_)));
        tool(p, id, 5, x + w - 22, y, "ribbon", self.ribbon().is_some());
        tool(p, id, 4, x + w - 41, y, "look", o.side == Side::Find);
        tool(p, id, 3, x + w - 66, y, "Aa", o.side == Side::Look);
        if !o.before.is_empty() {
            tool(p, id, 7, x + 41, y, "again", false);
        }
        let name = o.point().and_then(|i| o.book.points.get(i)).map_or("", |t| t.name.as_str());
        let t = short(p, if w > 340 && !name.is_empty() { name } else { &o.book.title }, w - 150);
        p.c.middle(x, y + if plain { 1 } else { 5 }, w, &t, quiet);
        // the pages
        let g = if plain { 1 } else { p.g.p };
        let r = (x, y + TOOLS, w, h - TOOLS - foot);
        let two = look.two && r.2 > 330 && !plain;
        o.place.set((r, g, two));
        let (pw, ph) = ((if two { r.2 / 2 } else { r.2 }) * g, r.3 * g);
        let theme = THEMES[look.theme % 6];
        let q = (look.size * g / 2).max(1);
        // not wider than one likes to read
        let side = if plain { 6 } else { (pw / if theme == "Focus" { 7 } else { 12 }).max(8 * g) };
        let text = (pw - side * 2).min(if plain { i32::MAX } else { q * 6 * 62 });
        let cell = plain.then(|| (p.c.wide("mm") - p.c.wide("m")).max(1));
        let (_, my) = margin(pw, text);
        let set_ = Set { w: text, h: if plain { ph / 8 * 8 } else { ph - my * 2 }, q: if plain { 1 } else { q }, lines: look.lines + (theme == "Focus" || theme == "Calm") as i32 * 2, even: look.even, bold: theme == "Bold", cell };
        let laid = o.parts.get(&o.part).map(|part| {
            let mut l = o.laid.borrow_mut();
            match &*l {
                Some(l) if l.part == o.part && l.set == set_ => l.clone(),
                _ => {
                    let lines = set(part, &set_);
                    let pages = cut(&lines, set_.h);
                    let n = Arc::new(Laid { part: o.part, set: set_, lines, pages });
                    *l = Some(n.clone());
                    n
                }
            }
        });
        let pal = p.d.store.config.palette().0;
        let k = inks(look.theme, &pal);
        let step = 1 + two as usize;
        p.touch(r, id, 8);
        if let Some(l) = &laid {
            let page = l.page_of(o.from) / step * step;
            let marks: Vec<(usize, usize, bool)> = self.shelf.books[o.k].marks.iter().filter(|m| m.part == o.part && m.to > 0).map(|m| (m.from, m.to, false)).chain(o.pick.map(|s| (s.0, s.1, true))).collect();
            if plain {
                let (a, b) = l.pages[page.min(l.pages.len() - 1)];
                let mut ly = r.1;
                for n in &l.lines[a..b] {
                    for b in &n.bits {
                        let on = marks.iter().any(|m| b.from < m.1 && b.from + b.text.chars().count() > m.0);
                        p.c.text(r.0 + side + b.x, ly, &b.text, if on || b.style & BOLD != 0 { TOP } else { TEXT });
                    }
                    ly += n.h;
                }
            } else {
                let key = format!("{} {page} {set_:?} {two} {} {marks:?} {:?}", o.part, look.theme, (k.page, k.ink, k.lit, r.2, r.3));
                let mut all = o.drawn.borrow_mut();
                let is = all.iter().position(|d| d.0 == key);
                let f = match is {
                    Some(i) => {
                        let d = all.remove(i);
                        let f = d.1.clone();
                        all.push(d);
                        f
                    }
                    None => {
                        let (f, whole) = self.paint(l, page, step, (pw, ph), &k, &marks);
                        let f = f.photo();
                        if all.len() > 5 {
                            all.remove(0);
                        }
                        // while a picture is missing it is made again
                        all.push((if whole { key } else { String::new() }, f.clone()));
                        f
                    }
                };
                drop(all);
                let t = o.turn.as_ref().map_or(1., |t| p.part(t.begun, 340., 0.));
                let f = match &o.turn {
                    Some(t0) if t < 1. && (t0.old.w, t0.old.h) == (f.w, f.h) => turning(&t0.old, &f, both((t * 9.).floor() / 9.), t0.back, two, &k),
                    _ => f,
                };
                p.c.photo(r, &f, (f.w, f.h));
            }
        } else if let Some(t) = o.turn.as_ref().filter(|_| !plain) {
            // the old page stays until the new one is there
            p.c.photo(r, &t.old, (r.2 * g, r.3 * g));
        }
        // edges that turn
        let edge = (w / 8).clamp(12, 40);
        for (n, ex, sign) in [(6usize, x, "back"), (9, x + w - edge, "next")] {
            p.touch((ex, r.1, edge, r.3), id, n);
            if p.over(id, n) && !plain {
                let (s, l) = (p.soft(), p.line());
                let bx = if n == 6 { ex + 3 } else { ex + edge - 18 };
                p.c.field(bx, r.1 + r.3 / 2 - 8, 15, 16, s, l, p.round);
                mark(p, sign, bx + 3, r.1 + r.3 / 2 - 4, TOP);
            }
        }
        // the ribbon falls in
        if self.ribbon().is_some() && !plain {
            let n = (p.glide((id, "ribbon", o.part, o.from), 20., 260.)) as i32;
            p.c.rect(x + w - 19, r.1, 9, n, SEL);
            for i in 0..4 {
                p.c.rect(x + w - 19 + i, r.1 + n, 1, 4 - i, SEL);
                p.c.rect(x + w - 11 - i, r.1 + n, 1, 4 - i, SEL);
            }
        }
        // the foot: the worm, and how much is left
        let fy = y + h - foot;
        let (ground, line) = (p.ground(), p.line());
        p.c.rect(x, fy, w, foot, ground);
        p.c.rect(x, fy, w, 1, line);
        let far = self.shelf.books[o.k].far;
        let left = laid.as_ref().map(|l| l.pages.len().saturating_sub(l.page_of(o.from) / step * step + step));
        let t = match left { Some(0) => "Last page here".into(), Some(1) => "1 page left here".into(), Some(n) => format!("{n} pages left here"), None => "One moment".to_string() };
        let ty = fy + if plain { 0 } else { 4 };
        p.c.right(x + w - 8, ty, &format!("{}%", (far * 100.) as i32), quiet);
        let tw = if w > 260 { p.c.wide(&t) } else { 0 };
        if tw > 0 {
            p.c.text(x + 8, ty, &t, quiet);
        }
        let (bx, bw) = (x + 18 + tw, w - tw - 58);
        if !plain && bw > 30 {
            let soft = p.soft();
            p.c.rect(bx, fy + 8, bw, 1, soft);
            let at = p.glide((id, "worm"), far * (bw - 24) as f32, 700.) as i32;
            let ink = p.ink();
            // what it has eaten
            for i in (0..at).step_by(3) {
                p.c.rect(bx + i, fy + 8, 2, 1, ink);
            }
            let moves = o.turn.as_ref().map_or(1., |t| p.part(t.begun, 750., 0.));
            worm(p, bx + at + 16, fy + 7, if moves < 1. { (moves * 12.).floor() / 12. * 0.9 } else { 0. }, 5);
            p.touch((bx, fy, bw, foot), id, 10);
        }
        self.panel(p, id, r, front, &k, &pal);
        // what can be done with what was chosen
        if o.picked {
            let (ax, ay) = o.at.get();
            let all: &[&str] = if o.pick.and_then(|s| self.lit(s.0)).is_some() { &["Note", "Copy", "Look up", "Unmark"] } else { &["Mark", "Note", "Copy", "Look up"] };
            let mw: i32 = all.iter().map(|t| p.c.wide(t) + 12).sum::<i32>() + 6;
            let (mx, my) = ((ax - mw / 2).clamp(x + 3, (x + w - mw - 6).max(x + 3)), if ay > r.1 + 38 { ay - 35 } else { ay + 10 });
            if o.note.is_some() {
                let mw = 190.min(w - 12);
                let mx = (ax - mw / 2).clamp(x + 3, (x + w - mw - 6).max(x + 3));
                p.float((mx, my, mw, 21));
                entry(p, (mx + 3, my + 3, mw - 6), &self.text, "Write beside it", front);
            } else {
                p.float((mx, my, mw, 20));
                let mut bx = mx + 4;
                for t in all {
                    let n = 30 + ["Mark", "Note", "Copy", "Look up", "Unmark"].iter().position(|a| a == t).unwrap_or(0);
                    tool(p, id, n, bx, my + 1, t, false);
                    bx += p.c.wide(t) + 12;
                }
            }
        }
    }
    /// The mark that lies there.
    fn lit(&self, from: usize) -> Option<usize> {
        let o = self.open.as_ref()?;
        self.shelf.books[o.k].marks.iter().position(|m| m.part == o.part && m.to > 0 && (m.from..m.to).contains(&from))
    }
    /// One or two pages as a picture, and whether nothing is missing in it.
    fn paint(&self, l: &Laid, page: usize, step: usize, (w, h): (i32, i32), k: &Inks, marks: &[(usize, usize, bool)]) -> (Sheet, bool) {
        let mut s = Sheet::new(w * step as i32, h, k.page);
        let mut whole = true;
        for n in 0..step {
            let (x0, mut y) = (n as i32 * w + margin(w, l.set.w).0, margin(w, l.set.w).1);
            let Some((a, b)) = l.pages.get(page + n).copied() else { continue };
            for line in &l.lines[a..b] {
                let mut last: Option<i32> = None;
                for b in &line.bits {
                    let end = b.from + b.text.chars().count();
                    if let Some(m) = marks.iter().rev().find(|m| b.from < m.1 && end > m.0).filter(|_| !b.text.is_empty()) {
                        // without holes between the words
                        let from = last.filter(|_| b.from > m.0).unwrap_or(b.x - b.q);
                        s.rect(x0 + from, y - b.q * 2, b.x + b.w + b.q - from, b.q * 11, if m.2 { mix(k.page, k.ink, 0.28) } else { k.lit });
                        last = Some(b.x + b.w);
                    } else {
                        last = None;
                    }
                    if let Some((at, ph)) = &b.pic {
                        match self.pics.get(&at.to_string_lossy(), (b.w, *ph), true) {
                            Pic::Here(f, _) => s.lay(x0 + b.x, y, &f),
                            Pic::Coming => {
                                s.rect(x0 + b.x, y, b.w, *ph, mix(k.page, k.ink, 0.08));
                                whole = false;
                            }
                            Pic::None => s.text(x0 + b.x, y, "A picture that cannot be shown", ITALIC, b.q, k.soft),
                        }
                        continue;
                    }
                    s.text(x0 + b.x, y, &b.text, b.style, b.q, k.ink);
                    if b.link.is_some() {
                        s.rect(x0 + b.x, y + b.q * 9, b.w - b.q, b.q, k.soft);
                    }
                }
                y += line.h;
            }
            // its number, small
            let t = (page + n + 1).to_string();
            let q = (l.set.q * 2 / 3).max(2);
            s.text(n as i32 * w + (w - wide(&t, 0, q, &l.set)) / 2, h - 11 * q, &t, 0, q, k.soft);
        }
        if step == 2 {
            // where the two are bound together
            let m = (w / 26).max(4);
            for i in 0..m {
                let c = mix(k.page, [0, 0, 0], 0.22 * (1. - i as f32 / m as f32).powi(2));
                for x in [w - 1 - i, w + i] {
                    for y in 0..h {
                        let a = ((y * s.w + x) * 3) as usize;
                        if s.v[a..a + 3] == k.page {
                            s.v[a..a + 3].copy_from_slice(&c);
                        }
                    }
                }
            }
        }
        (s, whole)
    }
    fn panel(&self, p: &mut Pen, id: u64, r: R, front: bool, k: &Inks, pal: &Palette) {
        let Some(o) = &self.open else { return };
        let (quiet, line, soft) = (p.quiet(), p.line(), p.soft());
        let _ = k;
        let come = out(p.part(o.side_at, 190., 0.));
        match o.side {
            Side::None => {}
            Side::Look => {
                let (pw, ph) = (164.min(r.2 - 8), 158.min(r.3 - 4));
                let (x, y) = (r.0 + r.2 - pw - 4, r.1 + 3 - ((1. - come) * 14.) as i32);
                let y = y.max(r.1);
                p.touch(r, id, 11);
                p.float((x, y, pw, ph));
                p.touch((x, y, pw, ph), id, 12);
                let look = &self.shelf.look;
                let half = (pw - 20) / 2;
                for (n, t, big) in [(20usize, "A", 1), (21, "A", 2)] {
                    let bx = x + 8 + (n as i32 - 20) * (half + 4);
                    p.c.field(bx, y + 8, half, 22, if p.over(id, n) { SEL } else { soft }, line, p.round);
                    let ink = if p.over(id, n) { GROUND } else { TOP };
                    p.c.text_k(bx + half / 2 - 3 * big, y + 19 - 4 * big, t, ink, big);
                    p.touch((bx, y + 8, half, 22), id, n);
                }
                for (i, t) in THEMES.iter().enumerate() {
                    let (bx, by) = (x + 8 + i as i32 % 3 * ((pw - 12) / 3), y + 36 + i as i32 / 3 * 37);
                    let (bw, bh) = ((pw - 12) / 3 - 4, 33);
                    let k = inks(i, pal);
                    let on = look.theme == i;
                    let g = if p.c.plain() { 1 } else { p.g.p };
                    let mut s = Sheet::new(bw * g, bh * g, k.page);
                    let q = g;
                    let st = if *t == "Bold" { BOLD } else { 0 };
                    let plain = Set { w: 0, h: 0, q, lines: 0, even: false, bold: false, cell: None };
                    s.text((bw * g - wide("Aa", st, q * 2, &plain)) / 2, 4 * g, "Aa", st, q * 2, k.ink);
                    let small = (q * 2 / 3).max(1);
                    s.text((bw * g - wide(t, 0, small, &plain)) / 2, 23 * g, t, 0, small, k.ink);
                    if p.c.plain() {
                        p.c.text(bx, by, t, if on { TOP } else { quiet });
                    } else {
                        let f = s.photo();
                        p.c.photo((bx, by, bw, bh), &f, (f.w, f.h));
                    }
                    p.c.frame(bx - 1, by - 1, bw + 2, bh + 2, if on { TOP } else if p.over(id, 22 + i) { SEL } else { line });
                    if on {
                        p.c.frame(bx - 2, by - 2, bw + 4, bh + 4, TOP);
                    }
                    p.touch((bx, by, bw, bh), id, 22 + i);
                }
                for (i, (t, on)) in [("Two pages", look.two), ("Straight edges", look.even)].into_iter().enumerate() {
                    let ry = y + 112 + i as i32 * 14;
                    p.c.text(x + 9, ry + 2, t, TOP);
                    let kx = p.glide((id, "switch", i), on as i32 as f32 * 10., 130.) as i32;
                    p.c.field(x + pw - 32, ry, 22, 11, if on { SEL } else { soft }, line, true);
                    p.c.field(x + pw - 31 + kx, ry + 1, 10, 9, TOP, line, true);
                    p.touch((x + 4, ry - 1, pw - 8, 14), id, 28 + i);
                }
                let ry = y + 141;
                if ph > 150 {
                    p.c.text(x + 9, ry + 2, "Lines", TOP);
                    for (i, n) in [2, 4, 7].into_iter().enumerate() {
                        let bx = x + pw - 66 + i as i32 * 19;
                        let on = look.lines == n;
                        p.c.field(bx, ry, 17, 13, if on { SEL } else { soft }, if p.over(id, 35 + i) { TOP } else { line }, p.round);
                        for j in 0..3 {
                            p.c.rect(bx + 4, ry + 6 + (j - 1) * (2 + i as i32), 9, 1, if on { GROUND } else { TOP });
                        }
                        p.touch((bx, ry - 1, 19, 15), id, 35 + i);
                    }
                }
            }
            Side::List(tab) => {
                let pw = (r.2 * 3 / 5).clamp(140, 210).min(r.2 - 10);
                let x = r.0 - ((1. - come) * 24.) as i32;
                let x = x.max(r.0);
                p.touch(r, id, 11);
                p.float((x, r.1, pw, r.3));
                p.touch((x, r.1, pw, r.3), id, 12);
                let mut bx = x + 6;
                for (i, t) in ["Contents", "Ribbons", "Marked"].iter().enumerate() {
                    if bx + p.c.wide(t) + 9 < x + pw {
                        tool(p, id, 13 + i, bx, r.1 + 2, t, tab == i);
                    }
                    bx += p.c.wide(t) + 12;
                }
                let (ly, lh) = (r.1 + 22, r.3 - 26);
                if tab == 0 {
                    let now = o.point().unwrap_or(0);
                    let top = self.roll_fit(o, o.book.points.len() as i32 * 14, lh);
                    for (i, t) in o.book.points.iter().enumerate().skip((top / 14) as usize).take((lh / 14 + 1) as usize) {
                        let ry = ly + i as i32 * 14 - top;
                        if ry < ly || ry + 13 > ly + lh {
                            continue;
                        }
                        let over = p.over(id, 1000 + i);
                        if i == now || over {
                            p.c.field(x + 4, ry, pw - 12, 13, if i == now { SEL } else { soft }, if i == now { SEL } else { soft }, p.round);
                        }
                        let in_ = t.deep as i32 * 8;
                        let s = short(p, &t.name, pw - 50 - in_);
                        p.c.text(x + 9 + in_, ry + 3, &s, if i == now { GROUND } else { TOP });
                        p.c.right(x + pw - 12, ry + 3, &format!("{}%", (o.book.far(t.part, 0.) * 100.) as i32), if i == now { GROUND } else { quiet });
                        p.touch((x + 4, ry, pw - 12, 14), id, 1000 + i);
                    }
                    slider(p, (x + pw - 5, ly, lh), o.book.points.len() as i32 * 14, lh, top);
                } else {
                    let all: Vec<(usize, &Mark)> = self.shelf.books[o.k].marks.iter().enumerate().filter(|m| (m.1.to > 0) == (tab == 2)).collect();
                    if all.is_empty() {
                        let t = if tab == 1 { "Ctrl+D lays a ribbon in" } else { "Draw over words to mark them" };
                        let t = short(p, t, pw - 14);
                        p.c.text(x + 9, ly + 8, &t, quiet);
                    }
                    let top = self.roll_fit(o, all.len() as i32 * 34, lh);
                    for (k, (i, m)) in all.iter().enumerate() {
                        let ry = ly + k as i32 * 34 - top;
                        if ry < ly || ry + 32 > ly + lh {
                            continue;
                        }
                        let over = p.over(id, 1000 + i) || p.over(id, 4000 + i);
                        if over {
                            p.c.field(x + 4, ry, pw - 12, 32, soft, soft, p.round);
                        }
                        p.c.rect(x + 5, ry + 3, 2, 26, SEL);
                        for (j, l) in kit::lines(&m.text.replace('\n', " "), ((pw - 28) / 6).max(6) as usize).iter().take(2).enumerate() {
                            p.c.text(x + 11, ry + 2 + j as i32 * 10, l, TOP);
                        }
                        let t = if m.note.is_empty() { format!("{}%", (o.book.far(m.part, 0.) * 100.) as i32) } else { m.note.clone() };
                        let t = short(p, &t, pw - 40);
                        p.c.text(x + 11, ry + 22, &t, quiet);
                        p.touch((x + 4, ry, pw - 12, 33), id, 1000 + i);
                        if over {
                            tool(p, id, 4000 + i, x + pw - 28, ry + 7, "close", false);
                        }
                    }
                    slider(p, (x + pw - 5, ly, lh), all.len() as i32 * 34, lh, top);
                }
            }
            Side::Find => {
                let pw = (r.2 * 3 / 5).clamp(140, 210).min(r.2 - 10);
                let x = r.0 + r.2 - pw + ((1. - come) * 24.) as i32;
                let x = x.min(r.0 + r.2 - pw);
                p.touch(r, id, 11);
                p.float((x, r.1, pw, r.3));
                p.touch((x, r.1, pw, r.3), id, 12);
                entry(p, (x + 5, r.1 + 4, pw - 10), &self.text, "Look in this book", front);
                let (ly, lh) = (r.1 + 24, r.3 - 28);
                let t = if o.finding.is_some() { "Reading all of it".into() } else if o.sought.is_empty() { "Enter looks for it".into() } else if o.found.is_empty() { "Nowhere in it".into() } else { format!("{} places", o.found.len()) };
                p.c.text(x + 9, ly, &t, quiet);
                let (ly, lh) = (ly + 13, lh - 13);
                let top = self.roll_fit(o, o.found.len() as i32 * 26, lh);
                for (i, f) in o.found.iter().enumerate().skip((top / 26) as usize).take((lh / 26 + 2) as usize) {
                    let ry = ly + i as i32 * 26 - top;
                    if ry < ly || ry + 24 > ly + lh {
                        continue;
                    }
                    if p.over(id, 1000 + i) {
                        p.c.field(x + 4, ry, pw - 12, 25, soft, soft, p.round);
                    }
                    for (j, l) in kit::lines(&f.text, ((pw - 24) / 6).max(6) as usize).iter().take(2).enumerate() {
                        p.c.text(x + 9, ry + 3 + j as i32 * 10, l, if j == 0 { TOP } else { quiet });
                    }
                    p.touch((x + 4, ry, pw - 12, 26), id, 1000 + i);
                }
                slider(p, (x + pw - 5, ly, lh), o.found.len() as i32 * 26, lh, top);
            }
        }
    }
    fn roll_fit(&self, o: &Open, all: i32, seen: i32) -> i32 {
        self.fit.set(seen);
        o.roll.fit(all, seen)
    }
    fn side(&mut self, s: Side) {
        let Some(o) = &mut self.open else { return };
        o.side = if o.side == s || matches!((o.side, s), (Side::List(a), Side::List(b)) if a == b) { Side::None } else { s };
        o.side_at = Instant::now();
        o.roll.jump(0);
        (o.pick, o.picked, o.note) = (None, false, None);
        if let Side::List(0) = o.side {
            let now = o.point().unwrap_or(0);
            o.roll.jump((now as i32 * 14 - 60).max(0));
        }
        self.text.clear();
        cue(if self.open.as_ref().is_some_and(|o| o.side == Side::None) { Cue::Hide } else { Cue::Show });
    }
    fn room(&mut self, r: Room) {
        (self.room, self.pick, self.born) = (r, 0, Instant::now());
        self.text.clear();
        self.roll.jump(0);
        if r == Room::Shop {
            self.ask();
        }
    }
    fn put_ribbon(&mut self) {
        let is = self.ribbon();
        let Some(o) = &self.open else { return };
        let (part, from) = (o.part, o.from);
        let text = self.words(from, from + 90);
        let m = &mut self.shelf.books[o.k].marks;
        match is {
            Some(i) => _ = m.remove(i),
            None => m.push(Mark { part, from, to: 0, text, note: String::new() }),
        }
        cue(if is.is_some() { Cue::Off } else { Cue::On });
        self.touch();
    }
    /// Marks what was chosen, and says which mark it is.
    fn light(&mut self) -> Option<usize> {
        let o = self.open.as_ref()?;
        let ((a, b), part, k) = (o.pick?, o.part, o.k);
        let text = self.words(a, b);
        let m = &mut self.shelf.books[k].marks;
        m.retain(|m| !(m.part == part && m.to > 0 && m.from >= a && m.to <= b));
        m.push(Mark { part, from: a, to: b, text, note: String::new() });
        m.sort_by_key(|m| (m.part, m.from));
        let i = m.iter().position(|m| m.part == part && m.from == a && m.to == b);
        self.touch();
        i
    }
    fn bigger(&mut self, by: i32) {
        let l = &mut self.shelf.look;
        let was = l.size;
        l.size = (l.size + by).clamp(1, 9);
        cue(if l.size == was { Cue::Wrong } else { Cue::Tick });
        self.touch();
    }
}
impl Drop for Books {
    fn drop(&mut self) {
        self.save();
    }
}

impl App for Books {
    fn least(&self) -> (i32, i32) {
        (210, 150)
    }
    fn name(&self) -> Option<String> {
        Some(self.open.as_ref().map_or("Books".into(), |o| o.book.title.clone()))
    }
    fn take(&mut self, p: &Path) {
        match self.shelf.books.iter().position(|k| k.at == p) {
            Some(k) => {
                self.shelf.books[k].away = false;
                if !self.here.contains(&k) {
                    self.here.push(k);
                }
                self.open = None;
                self.read(k);
            }
            None => {
                self.want = Some(p.into());
                self.gather(Some(p.into()));
            }
        }
    }
    fn tick(&mut self) -> bool {
        let mut new = self.pics.news();
        let t = self.beat.elapsed();
        self.beat = Instant::now();
        // time counts while the pages are turned now and then
        if self.open.as_ref().is_some_and(|o| o.hand.elapsed() < Duration::from_secs(150)) && t < Duration::from_secs(5) {
            let day = crate::days::iso(crate::days::now().0);
            let s = self.shelf.days.entry(day).or_default();
            let was = *s;
            // twice a second or less often: what is left over is kept in the clock
            let whole = t.as_secs_f32().round() as u32;
            if whole > 0 {
                *s += whole;
            } else {
                self.beat -= t;
            }
            let goal = self.shelf.goal * 60;
            if was < goal && *s >= goal {
                self.say = Some("You have reached today's goal".into());
                cue(Cue::Bell);
            }
            self.dirty.get_or_insert_with(Instant::now);
        }
        if let Some((all, there)) = self.gathering.as_ref().and_then(|g| g.take()) {
            self.gathering = None;
            // what was done meanwhile stays
            let n = self.shelf.books.len();
            self.shelf.books.extend(all.into_iter().skip(n));
            self.here = (0..self.shelf.books.len()).filter(|i| there.get(*i) == Some(&true) && !self.shelf.books[*i].away).collect();
            new = true;
            self.touch();
            if let Some(k) = self.want.take().and_then(|w| self.shelf.books.iter().position(|b| b.at == w)) {
                self.open = None;
                self.read(k);
            }
        }
        if let Some((k, r)) = self.opening.as_ref().filter(|o| o.2.elapsed().as_millis() > 200).and_then(|o| Some((o.0, o.1.take()?))) {
            self.opening = None;
            new = true;
            match r {
                Ok((b, p)) => self.begin(k, b, p),
                Err(e) => {
                    self.say = Some(e);
                    cue(Cue::Wrong);
                }
            }
        }
        new |= self.arrive();
        if let Some(o) = &mut self.open {
            if let Some((t, v)) = o.finding.as_ref().and_then(|f| f.take()) {
                o.finding = None;
                if t == o.sought {
                    o.found = v;
                }
                new = true;
            }
        }
        if let Some(r) = self.asking.as_ref().and_then(|a| a.take()) {
            self.asking = None;
            match r {
                Ok((name, v)) => {
                    // a new one is kept as soon as it has answered
                    if let Some(u) = self.way.first().filter(|u| self.way.len() == 1 && !self.shelf.places.iter().any(|s| s.1 == **u)) {
                        let name = if name.is_empty() { u.split('/').nth(2).unwrap_or("Mine").to_string() } else { name };
                        self.shelf.places.push((name, u.clone()));
                        self.dirty.get_or_insert_with(Instant::now);
                    }
                    self.offers = v;
                }
                Err(e) => (self.trouble, self.offers, self.asked) = (e, vec![], "?".into()),
            }
            (self.pick, self.born) = (0, Instant::now());
            self.roll.jump(0);
            new = true;
        }
        if self.due.is_some_and(|d| d <= Instant::now()) && self.asking.is_none() {
            self.due = None;
            self.ask();
            new = true;
        }
        let mut came = None;
        self.getting.retain(|g| match g.1.take() {
            Some(r) => {
                came = Some(r);
                false
            }
            None => true,
        });
        match came {
            Some(Ok(p)) => {
                if let Some(k) = self.shelf.books.iter_mut().find(|k| k.at == p) {
                    k.away = false;
                }
                self.gather(Some(p));
                self.say = Some("It is on your shelf".into());
                cue(Cue::Came);
                new = true;
            }
            Some(Err(e)) => {
                self.say = Some(e);
                new = true;
            }
            None => {}
        }
        if self.dirty.is_some_and(|d| d.elapsed() > Duration::from_secs(4)) {
            self.save();
        }
        new
    }
    fn news(&mut self) -> Reply {
        self.say.take().and_then(tell)
    }
    fn since(&self) -> Option<Instant> {
        let mut t = self.roll.since().max(kit::brief(self.born, 800)).max(self.pics.since().unwrap_or(self.born));
        if let Some(o) = &self.open {
            t = t.max(o.roll.since()).max(kit::brief(o.side_at, 230)).max(kit::brief(o.begun, 380));
            if let Some(n) = &o.turn {
                t = t.max(kit::brief(n.begun, 800));
            }
        }
        if let Some(o) = &self.opening {
            t = t.max(o.2);
        }
        Some(t)
    }
    fn loops(&self) -> bool {
        self.open.is_none() && self.room == Room::Shop && self.asking.is_some()
    }
    fn draw(&self, p: &mut Pen, id: u64, r: R, front: bool) {
        if self.open.is_some() {
            self.reader(p, id, r, front);
        } else {
            self.library(p, id, r, front);
        }
        // the cover opens over everything and goes away again
        let (k, t) = match (&self.opening, &self.open) {
            (Some(o), _) => (o.0, over(p.part(o.2, 200., 0.)).min(1.)),
            (_, Some(o)) if p.part(o.begun, 280., 0.) < 1. => (o.k, 1. + both(p.part(o.begun, 280., 0.))),
            _ => return,
        };
        if p.c.plain() {
            return;
        }
        let b = &self.shelf.books[k];
        let h = (r.3 as f32 * (0.35 + 0.55 * t.min(1.))) as i32;
        let full = h * 2 / 3;
        // it swings open to the left
        let w = ((full as f32) * (2. - t.max(1.))) as i32;
        if w > 3 {
            let (x, y) = (r.0 + (r.2 - full) / 2, r.1 + (r.3 - h) / 2);
            let at = b.cover.as_ref().map_or(String::new(), |c| c.to_string_lossy().to_string());
            // the size it has at rest, so that it is made only once
            let (fh, fw) = ((r.3 as f32 * 0.9) as i32, (r.3 as f32 * 0.9) as i32 * 2 / 3);
            match self.pics.get(&at, (fw, fh), true) {
                Pic::Here(f, _) => {
                    let g = p.g.p;
                    p.c.photo((x, y, w, h), &f, (w * g, h * g));
                    p.c.frame(x - 1, y - 1, w + 2, h + 2, TOP);
                }
                _ => self.cover(p, (x, y, w, h), &b.title, &b.by, "", r),
            }
        }
    }
    fn key(&mut self, c: Code, m: u8) -> Reply {
        let ctrl = m & CTRL != 0;
        let letter = match c { Code::Char(l) if m & !SHIFT == 0 && !l.is_control() => Some(l), _ => None };
        if let Some(o) = &self.open {
            if let Some(i) = o.note {
                match c {
                    Code::Enter | Code::Esc => {
                        let t = std::mem::take(&mut self.text);
                        let k = o.k;
                        if let Some(m) = self.shelf.books[k].marks.get_mut(i).filter(|_| c == Code::Enter) {
                            m.note = t;
                            cue(Cue::Note);
                        }
                        let o = self.open.as_mut()?;
                        (o.note, o.picked, o.pick) = (None, false, None);
                        self.touch();
                    }
                    Code::Back => _ = self.text.pop(),
                    _ => self.text.extend(letter),
                }
                return None;
            }
            let (side, picked) = (o.side, o.picked);
            match c {
                Code::Char('f') if ctrl => self.side(Side::Find),
                Code::Char('d') if ctrl => self.put_ribbon(),
                Code::Char('c') if ctrl && picked => return self.click(32, (0, 0), false),
                Code::Esc if picked => {
                    let o = self.open.as_mut()?;
                    (o.pick, o.picked) = (None, false);
                }
                Code::Esc if side != Side::None => self.side(side),
                Code::Esc => self.leave(),
                Code::Enter if side == Side::Find => {
                    if self.text.trim().to_lowercase() == self.open.as_ref()?.sought && !self.open.as_ref()?.found.is_empty() {
                        return self.click(1000, (0, 0), false);
                    }
                    self.search();
                }
                Code::Back if side == Side::Find => _ = self.text.pop(),
                _ if side == Side::Find && letter.is_some() => self.text.extend(letter),
                Code::Down | Code::Up if side != Side::None => self.wheel(c == Code::Down),
                Code::Right | Code::PageDown | Code::Down | Code::Char(' ' | 'l' | 'j') if !ctrl => self.turn(m & SHIFT != 0 && c == Code::Char(' ')),
                Code::Left | Code::PageUp | Code::Up | Code::Char('h' | 'k') if !ctrl => self.turn(true),
                Code::Back => return self.click(7, (0, 0), false),
                Code::Home => self.go(0, Ok(0)),
                Code::End => self.go(usize::MAX, Err(Err(1.))),
                Code::Char('+' | '=') => self.bigger(1),
                Code::Char('-') => self.bigger(-1),
                Code::Char('t') => self.side(Side::List(0)),
                Code::Char('a') => self.side(Side::Look),
                Code::Char('/') => self.side(Side::Find),
                Code::Char('b') => self.put_ribbon(),
                Code::Char(d @ '1'..='6') => return self.click(22 + (d as usize - '1' as usize), (0, 0), false),
                _ => {}
            }
            return None;
        }
        if self.menu.is_some() {
            self.menu = None;
            return None;
        }
        let shop = self.room == Room::Shop;
        let n = if shop { self.offered().len() } else { self.listed().len() };
        let across = if shop { 1 } else { self.across.get() };
        match c {
            Code::Char(d @ '1'..='5') if ctrl || m & crate::keys::ALT != 0 => self.room(ROOMS[d as usize - '1' as usize].0),
            Code::Tab => {
                let i = ROOMS.iter().position(|r| r.0 == self.room).unwrap_or(0);
                self.room(ROOMS[(i + if m & SHIFT != 0 { 4 } else { 1 }) % 5].0);
            }
            Code::Char('u') if ctrl => self.written(String::new()),
            Code::Back => {
                let mut t = self.text.clone();
                t.pop();
                self.written(t);
            }
            Code::Esc if !self.text.is_empty() => self.written(String::new()),
            Code::Enter if shop && self.text.trim().starts_with("http") => return self.address(),
            Code::Enter if shop && self.due.is_some() => self.due = Some(Instant::now()),
            Code::Enter if shop => return self.offered().get(self.pick).copied().and_then(|n| self.fetch(n)),
            Code::Enter => {
                let k = self.listed().get(self.pick).copied().or_else(|| self.seen().first().copied())?;
                return self.read(k);
            }
            Code::Left | Code::Right | Code::Up | Code::Down if n > 0 => {
                let by = match c { Code::Left => -1, Code::Right => 1, Code::Up => -(across as i32), _ => across as i32 };
                self.pick = (self.pick as i32 + by).clamp(0, n as i32 - 1) as usize;
                let row = if shop { 52 } else { 124 };
                let head = if !shop && self.room == Room::Home && self.text.is_empty() { 118 } else { 0 };
                self.roll.show(head + (self.pick / across) as i32 * row, row + 8, self.fit.get());
            }
            _ => {
                if let Some(l) = letter {
                    self.written(self.text.clone() + &l.to_string());
                }
            }
        }
        None
    }
    fn click(&mut self, n: usize, at: (i32, i32), twice: bool) -> Reply {
        if let Some(o) = &mut self.open {
            o.hand = Instant::now();
        }
        let _ = twice;
        match n {
            1 => self.leave(),
            2 => self.side(Side::List(0)),
            3 => self.side(Side::Look),
            4 => self.side(Side::Find),
            5 => self.put_ribbon(),
            6 => self.turn(true),
            9 => self.turn(false),
            7 => {
                let (p, f) = self.open.as_mut()?.before.pop()?;
                self.go(p, Ok(f));
                self.open.as_mut()?.before.pop();
            }
            8 => {
                let w = self.word_at(at);
                let lit = w.as_ref().and_then(|w| self.lit(w.0)).map(|i| {
                    let k = self.open.as_ref().unwrap().k;
                    let m = &self.shelf.books[k].marks[i];
                    (m.from, m.to)
                });
                let o = self.open.as_mut()?;
                let was = o.picked;
                (o.pick, o.picked, o.note) = (None, false, None);
                o.at.set(at);
                match w {
                    Some((_, _, Some(l))) => return self.follow(&l),
                    _ if lit.is_some() => (o.pick, o.picked) = (lit, true),
                    Some((a, b, _)) if twice => (o.pick, o.picked) = (Some((a, b)), true),
                    _ if was => {}
                    _ => {}
                }
            }
            10 => {
                let ((x, _, w, _), ..) = self.open.as_ref()?.place.get();
                // where the bar lies follows from the words beside it: near enough by the whole width
                let (a, b) = (x + if w > 260 { 120 } else { 18 }, x + w - 40);
                let (i, of) = self.open.as_ref()?.book.at((at.0 - a) as f32 / (b - a).max(1) as f32);
                self.go(i, Err(Err(of)));
            }
            11 => {
                let s = self.open.as_ref()?.side;
                self.side(s);
            }
            13..=15 => {
                let o = self.open.as_mut()?;
                (o.side, o.side_at) = (Side::List(n - 13), Instant::now() - Duration::from_secs(1));
                o.roll.jump(0);
            }
            20 => self.bigger(-1),
            21 => self.bigger(1),
            22..=27 => {
                self.shelf.look.theme = n - 22;
                self.touch();
            }
            28 => {
                self.shelf.look.two ^= true;
                self.touch();
            }
            29 => {
                self.shelf.look.even ^= true;
                self.touch();
            }
            35..=37 => {
                self.shelf.look.lines = [2, 4, 7][n - 35];
                self.touch();
            }
            30 => {
                self.light();
                let o = self.open.as_mut()?;
                (o.pick, o.picked) = (None, false);
                cue(Cue::On);
            }
            31 => {
                let i = self.lit(self.open.as_ref()?.pick?.0).or_else(|| self.light())?;
                let o = self.open.as_mut()?;
                o.note = Some(i);
                self.text = self.shelf.books[o.k].marks[i].note.clone();
            }
            32 | 33 => {
                let (a, b) = self.open.as_ref()?.pick?;
                let t = self.words(a, b);
                let o = self.open.as_mut()?;
                (o.pick, o.picked) = (None, false);
                if n == 32 {
                    cue(Cue::Copy);
                    return Some(Say::Copy(t));
                }
                let q: String = t.chars().take(120).collect::<String>().bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
                return Some(Say::Web(if t.contains(' ') { format!("https://duckduckgo.com/?q={q}") } else { format!("https://en.wiktionary.org/wiki/{q}") }));
            }
            34 => {
                let i = self.lit(self.open.as_ref()?.pick?.0)?;
                let o = self.open.as_mut()?;
                (o.pick, o.picked) = (None, false);
                self.shelf.books[o.k].marks.remove(i);
                cue(Cue::Off);
                self.touch();
            }
            40..=44 => self.room(ROOMS[n - 40].0),
            46 => {
                let i = ROOMS.iter().position(|r| r.0 == self.room).unwrap_or(0);
                self.room(ROOMS[(i + 1) % 5].0);
            }
            47 => {
                self.way.pop();
                self.ask();
            }
            50..=59 => {
                self.way = if n == 50 { vec![] } else { vec![self.shelf.places.get(n - 51)?.1.clone()] };
                self.written(String::new());
                self.due = None;
                self.ask();
            }
            60 | 61 => {
                let k = *self.seen().first()?;
                return self.read(k);
            }
            62 => {
                let i = GOALS.iter().position(|g| *g == self.shelf.goal).unwrap_or(0);
                self.shelf.goal = GOALS[(i + 1) % GOALS.len()];
                self.touch();
                return tell(format!("{} minutes a day", self.shelf.goal));
            }
            70..=74 => {
                let (k, ..) = self.menu.take()?;
                let b = &mut self.shelf.books[k];
                match n {
                    70 => return self.read(k),
                    71 => b.want ^= true,
                    72 => b.done ^= true,
                    73 => {
                        (b.part, b.from, b.far) = (0, 0, 0.);
                        return self.read(k);
                    }
                    _ => {
                        b.away = true;
                        self.here.retain(|i| *i != k);
                        self.touch();
                        return tell("Its file stays where it is");
                    }
                }
                self.touch();
            }
            79 => self.menu = None,
            1000..2000 if self.open.is_some() => {
                let i = n - 1000;
                let o = self.open.as_ref()?;
                match o.side {
                    Side::List(0) => {
                        let t = o.book.points.get(i)?;
                        let (part, place) = (t.part, t.place.clone());
                        self.side(Side::List(0));
                        self.go(part, if place.is_empty() { Ok(0) } else { Err(Ok(place)) });
                    }
                    Side::List(t) => {
                        let m = self.shelf.books[o.k].marks.get(i)?;
                        let (part, from) = (m.part, m.from);
                        self.side(Side::List(t));
                        self.go(part, Ok(from));
                    }
                    Side::Find => {
                        let f = o.found.get(i)?;
                        let (part, from, long) = (f.part, f.from, o.sought.chars().count());
                        self.go(part, Ok(from));
                        self.open.as_mut()?.pick = Some((from, from + long));
                    }
                    _ => {}
                }
            }
            4000..5000 if self.open.is_some() => {
                let k = self.open.as_ref()?.k;
                if n - 4000 < self.shelf.books[k].marks.len() {
                    self.shelf.books[k].marks.remove(n - 4000);
                    self.touch();
                }
            }
            2000..3000 => return self.read(n - 2000),
            3000..4000 => self.pick = self.offered().iter().position(|i| *i == n - 3000)?,
            5000.. => {
                return self.fetch(n - 5000);
            }
            _ => {}
        }
        None
    }
    fn drag(&mut self, n: usize, at: (i32, i32), done: bool) -> Reply {
        if n != 8 {
            return None;
        }
        let (a, b) = (self.open.as_ref()?.at.get(), at);
        if (a.0 - b.0).abs() + (a.1 - b.1).abs() < 5 && self.open.as_ref()?.pick.is_none() {
            return None;
        }
        let (p, q) = (self.word_at(a), self.word_at(b));
        let o = self.open.as_mut()?;
        if let (Some(p), Some(q), false) = (p, q, o.picked) {
            o.pick = Some((p.0.min(q.0), p.1.max(q.1)));
        }
        if done && o.pick.is_some() && !o.picked {
            o.picked = true;
            // above all of it
            o.at.set(((a.0 + at.0) / 2, a.1.min(at.1)));
            cue(Cue::Pop);
        }
        None
    }
    fn other(&mut self, n: usize, at: (i32, i32)) -> Reply {
        if let (2000..3000, None) = (n, &self.open) {
            self.menu = Some((n - 2000, at.0, at.1));
            cue(Cue::Panel);
        } else if let 51..=59 = n {
            if n - 51 < self.shelf.places.len() {
                let (name, _) = self.shelf.places.remove(n - 51);
                self.way.clear();
                self.ask();
                self.touch();
                return tell(format!("{name} is gone from here"));
            }
        } else if n == 60 {
            self.menu = Some((*self.seen().first()?, at.0, at.1));
        }
        None
    }
    fn glides(&self) -> bool {
        self.open.as_ref().is_none_or(|o| o.side != Side::None)
    }
    fn wheel(&mut self, down: bool) {
        match &mut self.open {
            Some(o) if o.side == Side::None => {
                // one leaf for one movement of the hand, however many steps it has
                if o.turn.as_ref().is_none_or(|t| t.begun.elapsed().as_millis() > 420) {
                    self.turn(!down);
                }
            }
            Some(o) => o.roll.by(if down { 42 } else { -42 }),
            None => self.roll.by(if down { 60 } else { -60 }),
        }
    }
    fn paste(&mut self, t: &str) {
        let t: String = t.chars().filter(|c| !c.is_control()).collect();
        match &self.open {
            Some(o) if o.side == Side::Find || o.note.is_some() => self.text += &t,
            Some(_) => {}
            None => self.written(self.text.clone() + &t),
        }
    }
}
impl Books {
    /// Those on the boards: without the one that lies above them.
    fn listed(&self) -> Vec<usize> {
        let mut v = self.seen();
        if self.room == Room::Home && self.text.is_empty() && v.first().is_some_and(|i| self.shelf.books[*i].opened > 0) {
            v.remove(0);
        }
        v
    }
    fn written(&mut self, t: String) {
        self.text = t;
        self.pick = 0;
        self.roll.jump(0);
        if self.room == Room::Shop && self.way.is_empty() && !self.text.starts_with("http") {
            self.due = Some(Instant::now() + Duration::from_millis(700));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epub::{Block, Run};
    fn words(n: usize) -> Part {
        let mut p = Part::default();
        for k in 0..n {
            let t = format!("Word{k} and some more of them, until it is a line that has to be broken ").repeat(4);
            let t = t.trim().to_string();
            let long = t.chars().count() + 1;
            p.blocks.push(Block { kind: if k % 9 == 0 { Kind::Head(2) } else { Kind::Text }, runs: vec![Run { text: t, style: 0, link: None }], middle: false, from: p.long });
            p.long += long;
        }
        p
    }
    #[test]
    fn nothing_is_lost_between_pages() {
        let p = words(40);
        for (w, h, cell) in [(400, 300, None), (90, 60, None), (240, 96, Some(6)), (20, 8, None)] {
            let s = Set { w, h, q: 2, lines: 4, even: true, bold: false, cell };
            let l = set(&p, &s);
            let pages = cut(&l, h);
            let all: String = pages.iter().flat_map(|p| &l[p.0..p.1]).flat_map(|l| &l.bits).map(|b| b.text.as_str()).collect();
            let want: String = p.blocks.iter().map(|b| b.text()).collect::<String>().split_whitespace().collect();
            assert_eq!(all, want);
            if w > 100 {
                assert!(l.iter().flat_map(|l| &l.bits).all(|b| b.x >= 0 && b.x + b.w <= w), "too wide");
                assert!(pages.iter().all(|p| l[p.0..p.1].iter().map(|l| l.h).sum::<i32>() <= h));
            }
            // a place leads to the page it is on
            let laid = Laid { part: 0, set: s, lines: l, pages };
            for n in 0..laid.pages.len() {
                assert_eq!(laid.page_of(laid.from(n)), n);
            }
        }
    }
    #[test]
    fn breaks_that_are_meant() {
        let mut p = Part::default();
        p.blocks.push(Block { kind: Kind::Code, runs: vec![Run { text: "a\n\n  b".into(), style: 0, link: None }], middle: false, from: 0 });
        let l = set(&p, &Set { w: 300, h: 300, q: 2, lines: 4, even: true, bold: false, cell: None });
        let x = |n: usize| l[n].bits.iter().filter(|b| !b.text.is_empty()).map(|b| (b.text.clone(), b.x)).collect::<Vec<_>>();
        assert_eq!((l.len(), x(0), x(1).len(), x(2)), (3, vec![("a".into(), 12)], 0, vec![("b".into(), 28)]));
        assert_eq!(cut(&[], 10), [(0, 0)]);
    }
    #[test]
    fn a_leaf_turns() {
        let k = Inks { page: [9; 3], ink: [200; 3], soft: [90; 3], lit: [99; 3] };
        let (a, b) = (Sheet::new(80, 30, [10; 3]).photo(), Sheet::new(80, 30, [250; 3]).photo());
        for two in [false, true] {
            assert_eq!(turning(&a, &b, 1., false, two, &k).rgb[0], 250);
            for t in [0., 0.3, 0.5, 0.8] {
                for back in [false, true] {
                    assert_eq!(turning(&a, &b, t, back, two, &k).rgb.len(), 80 * 30 * 3);
                }
            }
        }
    }
}
