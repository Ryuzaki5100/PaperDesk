//! A page to read and to click on: headings, lists, text with pictures, code. A program only says what is on it
//! (`Block`); this lays it out once for a width, draws the part that is seen, and lets it glide.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    time::Instant,
};

use crate::{
    draw::{mark, short, tool, Pen, TOOLS},
    kit::{self, Pic, Pics, Roll},
    motion::{out, R},
    music::slider,
    theme::*,
};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Span {
    pub t: String,
    /// 0 as it is, 1 strong, 2 code, 3 a link, 4 quiet
    pub k: u8,
    pub go: Option<usize>,
}
pub fn span(t: impl Into<String>, k: u8) -> Span {
    Span { t: t.into(), k, go: None }
}
/// A button: its word or sign, what it does, and whether it is on.
#[derive(Clone, Debug)]
pub struct Key(pub String, pub usize, pub bool);

#[derive(Clone, Debug)]
pub enum Block {
    /// a picture, large letters, and lines below it
    Head { pic: String, name: String, lines: Vec<String> },
    Title(String),
    Text(Vec<Span>, i32),
    Keys(Vec<Key>),
    /// a sign or a picture, a name, what is below it, and at the right; where it leads
    Row { sign: &'static str, pic: String, name: String, line: String, right: String, go: usize },
    /// who wrote this, and when
    Who { pic: String, name: String, when: String, go: usize },
    /// lines as they are: ' ' plain, '+' new, '-' gone, '@' about, '#' a remark; with a number, if that is not 0
    Code(Vec<(char, usize, String)>),
    Pic { at: String, alt: String, go: Option<usize> },
    /// covers beside each other: picture, name, what is below it, where it leads
    Covers(Vec<(String, String, String, usize)>),
    Garden(Vec<u8>, String),
    Rule,
    Gap(i32),
}

enum Kind {
    Words(Vec<Span>),
    Code(char, String, usize),
    /// which block
    Whole(usize),
    Covers(usize, usize, usize),
}
struct Line {
    y: i32,
    h: i32,
    x: i32,
    what: Kind,
}
#[derive(Default)]
struct Laid {
    w: i32,
    h: i32,
    lines: Vec<Line>,
}

pub struct Page {
    pub blocks: Vec<Block>,
    pub roll: Roll,
    pub born: Instant,
    laid: RefCell<Laid>,
    sizes: RefCell<HashMap<String, (i32, i32)>>,
    seen: Cell<i32>,
    grown: Cell<Instant>,
    /// the row that the keys are on, among those that can be chosen
    pub at: Cell<Option<usize>>,
}
/// The first number of what can be clicked on a page.
pub const GOES: usize = 1000;
const COVER: i32 = 62;

impl Page {
    pub fn new(blocks: Vec<Block>) -> Page {
        Page { blocks, roll: Roll::default(), born: Instant::now(), laid: Default::default(), sizes: Default::default(), seen: Cell::new(100), grown: Cell::new(Instant::now()), at: Cell::new(None) }
    }
    /// The same page with newer things on it: it stays where it is.
    pub fn renew(&mut self, blocks: Vec<Block>) {
        self.blocks = blocks;
        self.laid.borrow_mut().w = 0;
    }
    /// A picture has come, whose size was not known.
    pub fn stale(&self) {
        self.laid.borrow_mut().w = 0;
    }
    fn lay(&self, p: &Pen, w: i32) {
        let mut l = self.laid.borrow_mut();
        if l.w == w {
            return;
        }
        let plain = p.c.plain();
        let (one, lh) = if plain { (4, 8) } else { (6, 11) };
        let (mut y, mut v) = (if plain { 0 } else { 5 }, vec![]);
        let mut put = |y: &mut i32, h: i32, x: i32, what: Kind| {
            v.push(Line { y: *y, h, x, what });
            *y += h;
        };
        let gap = |n: i32| if plain { n / 8 * 8 } else { n };
        let inner = w - 20;
        for (i, b) in self.blocks.iter().enumerate() {
            let h = match b {
                Block::Head { lines, .. } => (8 + (1 + lines.len() as i32) * lh + gap(6)).max(if plain { 0 } else { 46 }),
                Block::Title(_) => gap(8) + lh + gap(3),
                Block::Keys(k) => {
                    let (mut x, mut n) = (0, 1);
                    for k in k {
                        let kw = key_wide(&k.0, one) + 4;
                        if x + kw > inner && x > 0 {
                            (x, n) = (0, n + 1);
                        }
                        x += kw;
                    }
                    n * if plain { 8 } else { TOOLS }
                }
                Block::Row { line, .. } => if line.is_empty() { if plain { 8 } else { 17 } } else if plain { 16 } else { 27 },
                Block::Who { .. } => if plain { 8 } else { 22 },
                Block::Pic { at, .. } => match self.sizes.borrow().get(at) {
                    Some((_, h)) => h / p.g.p + gap(5),
                    None => lh + 2,
                },
                Block::Garden(..) => if plain { 64 } else { 7 * garden_step(inner) + 18 },
                Block::Rule => 9 - plain as i32,
                Block::Gap(n) => gap(*n),
                Block::Text(s, x) => {
                    for l in wrap(s, ((inner - x) / one) as usize) {
                        put(&mut y, lh, *x, Kind::Words(l));
                    }
                    continue;
                }
                Block::Code(c) => {
                    let cols = ((inner - 8 - if c.iter().any(|c| c.1 > 0) { 5 * one } else { 0 }) / one) as usize;
                    for (k, n, t) in c {
                        let t = t.replace('\t', "  ");
                        for (j, t) in kit::chop(&t, cols).into_iter().enumerate().take(40) {
                            put(&mut y, if plain { 8 } else { 10 }, 0, Kind::Code(*k, t, if j == 0 { *n } else { 0 }));
                        }
                    }
                    continue;
                }
                Block::Covers(c) => {
                    let n = (inner / (COVER + 8)).max(1) as usize;
                    for a in (0..c.len()).step_by(n) {
                        put(&mut y, if plain { 16 } else { COVER + 32 }, 0, Kind::Covers(i, a, (a + n).min(c.len())));
                    }
                    continue;
                }
            };
            put(&mut y, h, 0, Kind::Whole(i));
        }
        *l = Laid { w, h: y + 8, lines: v };
    }
    /// What can be chosen with the keys: where it lies, and where it leads.
    fn stops(&self) -> Vec<(i32, i32, usize)> {
        let l = self.laid.borrow();
        let mut v = vec![];
        for l in &l.lines {
            match &l.what {
                Kind::Whole(i) => {
                    if let Block::Row { go, .. } = &self.blocks[*i] {
                        v.push((l.y, l.h, *go));
                    }
                }
                Kind::Covers(i, a, z) => {
                    if let Block::Covers(c) = &self.blocks[*i] {
                        v.extend(c[*a..*z].iter().map(|c| (l.y, l.h, c.3)));
                    }
                }
                _ => {}
            }
        }
        v
    }
    /// To the cover beside it. False, if none is chosen.
    pub fn side(&self, by: i32) -> bool {
        let all = self.stops();
        let Some((a, s)) = self.at.get().and_then(|a| Some((a, *all.get(a)?))) else { return false };
        if all.iter().filter(|o| o.0 == s.0).count() < 2 {
            return false;
        }
        let to = a as i32 + by;
        if all.get(to as usize).is_some_and(|o| o.0 == s.0) {
            self.at.set(Some(to as usize));
        }
        true
    }
    pub fn step(&self, by: i32) {
        let all = self.stops();
        let seen = self.seen.get();
        let top = self.roll.now();
        if all.is_empty() {
            return self.roll.by(by * 44);
        }
        let near = |y: i32| y >= top && y < top + seen;
        let to = match self.at.get().filter(|a| all.get(*a).is_some_and(|s| near(s.0))) {
            // from a row of covers to what is above or below it
            Some(a) => {
                let (y, row) = (all[a].0, all.iter().position(|s| s.0 == all[a].0).unwrap_or(0));
                let to = if by > 0 { all.iter().position(|s| s.0 > y) } else { all.iter().rposition(|s| s.0 < y).and_then(|k| all.iter().position(|s| s.0 == all[k].0)) };
                to.map_or(-1, |to| {
                    let n = all.iter().filter(|s| s.0 == all[to].0).count();
                    (to + (a - row).min(n - 1)) as i32
                })
            }
            None => all.iter().position(|s| near(s.0)).unwrap_or(0) as i32,
        };
        if to < 0 || to >= all.len() as i32 {
            return self.roll.by(by * 44);
        }
        let s = all[to as usize];
        // long text between them is read, not jumped over
        if (s.0 - top).abs() > seen * 2 {
            return self.roll.by(by * 44);
        }
        self.at.set(Some(to as usize));
        self.roll.show(s.0 - 4, s.1 + 8, seen);
    }
    /// Where it ends, as it was last drawn.
    pub fn end(&self) -> i32 {
        self.laid.borrow().h
    }
    pub fn leap(&self, by: i32) {
        self.roll.by(by * (self.seen.get() - 20).max(20));
    }
    pub fn chosen(&self) -> Option<usize> {
        self.stops().get(self.at.get()?).map(|s| s.2)
    }
    pub fn since(&self) -> Instant {
        self.roll.since().max(self.born).max(kit::brief(self.grown.get(), 330))
    }
    /// Draws it into `r`. Above and below, whoever calls draws his own bars over it afterwards.
    pub fn draw(&self, p: &mut Pen, id: u64, (x, y, w, h): R, pics: &Pics, front: bool) {
        let before = self.grown.get();
        self.lay(p, w);
        self.seen.set(h);
        let plain = p.c.plain();
        let (one, quiet, soft, ink) = (if plain { 4 } else { 6 }, p.quiet(), p.soft(), p.ink());
        let l = self.laid.borrow();
        let mut top = self.roll.fit(l.h, h);
        if plain {
            top = top / 8 * 8;
        }
        let from = l.lines.partition_point(|l| l.y + l.h <= top);
        let stop = self.at.get().and_then(|a| self.stops().get(a).copied()).filter(|_| front);
        let (stop, on) = (stop.map(|s| s.0), stop.map(|s| s.2));
        let clip = (x, y, w, h);
        for (n, l) in l.lines[from..].iter().take_while(|l| l.y < top + h).enumerate() {
            let t = p.part(self.born, 200., n.min(24) as f32 * 14.);
            let come = ((1. - out(t)) * 30.) as i32;
            let (lx, ly) = (x + 10 + l.x + come, y + l.y - top);
            // text that would hang out is left away; for what lies over the rest, the bars are drawn later
            let fits = |ty: i32| ty + 8 > y && ty + 7 < y + h + 6;
            let inner = w - 20 - l.x;
            match &l.what {
                Kind::Words(s) => {
                    let mut at = lx;
                    for s in s {
                        let sw = s.t.chars().count() as i32 * one;
                        let over = s.go.is_some_and(|g| p.over(id, GOES + g));
                        if s.k == 2 && !plain {
                            band(p, (at - 1, ly, sw + 1, 10), clip, soft);
                        }
                        if fits(ly + 1) {
                            p.c.text(at, ly + 1 - plain as i32, &s.t, match s.k { 1 | 2 => TOP, 3 => if over { SEL } else { TOP }, 4 => quiet, _ => if p.paper { TOP } else { ink } });
                        }
                        if s.k == 3 && !plain {
                            band(p, (at, ly + 9, sw - 1, 1), clip, if over { SEL } else { ink });
                        }
                        if let Some(g) = s.go {
                            touch(p, (at, ly, sw, l.h), clip, id, GOES + g);
                        }
                        at += sw;
                    }
                }
                Kind::Code(k, t, n) => {
                    let g = p.ground();
                    let under = match k { '+' => soft, '@' => soft, _ => g };
                    band(p, (x + 8, ly, w - 20, l.h), clip, under);
                    if *k == '+' || *k == '-' {
                        band(p, (x + 8, ly, 2, l.h), clip, if *k == '+' { TOP } else { quiet });
                    }
                    if fits(ly + 1) {
                        let mut cx = lx + 4;
                        if matches!(k, '+' | '-') {
                            p.c.text(cx, ly + 1, &k.to_string(), if *k == '+' { TOP } else { quiet });
                            cx += 2 * one;
                        }
                        if *n > 0 {
                            p.c.right(lx + 4 * one, ly + 1, &n.to_string(), QUIET);
                            cx = lx + 5 * one;
                        }
                        p.c.text(cx, ly + 1, t, match k { '-' | '#' | '@' => quiet, '+' => TOP, _ => if p.paper { TOP } else { ink } });
                    }
                }
                Kind::Covers(b, a, z) => {
                    let Block::Covers(all) = &self.blocks[*b] else { continue };
                    for (k, (pic, name, line, go)) in all[*a..*z].iter().enumerate() {
                        let cx = lx + k as i32 * (COVER + 8);
                        let n = GOES + go;
                        let on = on == Some(*go);
                        let lift = if on || p.over(id, n) { 2 } else { 0 };
                        if on {
                            band(p, (cx - 3, ly - 1, COVER + 6, l.h - 3), clip, soft);
                            band(p, (cx - 3, ly + l.h - 5, COVER + 6, 2), clip, SEL);
                        }
                        if !plain {
                            self.cover(p, pics, pic, (cx, ly + 3 - lift, COVER, COVER), clip);
                        }
                        let ty = ly + if plain { 0 } else { COVER + 8 };
                        for (j, (t, c)) in [(name, TOP), (line, quiet)].into_iter().enumerate() {
                            let ty = ty + j as i32 * if plain { 8 } else { 10 };
                            if fits(ty) {
                                let t = short(p, t, COVER + 2);
                                p.c.text(cx, ty, &t, c);
                            }
                        }
                        touch(p, (cx, ly, COVER, l.h), clip, id, n);
                    }
                }
                Kind::Whole(i) => match &self.blocks[*i] {
                    Block::Head { pic, name, lines } => {
                        let mut tx = lx;
                        if !pic.is_empty() && !plain {
                            self.cover(p, pics, pic, (lx, ly + 3, 38, 38), clip);
                            tx += 47;
                        }
                        let lh = if plain { 8 } else { 11 };
                        for (i, t) in std::iter::once(name).chain(lines).enumerate() {
                            let ty = ly + gap4(plain) + i as i32 * lh;
                            if fits(ty) {
                                let t = short(p, t, inner - (tx - lx));
                                p.c.text(tx, ty, &t, if i == 0 { TOP } else { quiet });
                            }
                        }
                    }
                    Block::Title(t) => {
                        let ty = ly + if plain { 0 } else { 9 };
                        if fits(ty) {
                            let t = short(p, t, inner);
                            p.c.text(lx, ty, &t, TOP);
                        }
                        if !plain {
                            band(p, (lx, ty + 10, ((inner as f32) * t_out(p, self.born)) as i32, 1), clip, p.line());
                        }
                    }
                    Block::Keys(k) => {
                        let (mut kx, mut ky) = (lx, ly);
                        for k in k {
                            let kw = key_wide(&k.0, one);
                            if kx + kw > lx + inner && kx > lx {
                                (kx, ky) = (lx, ky + if plain { 8 } else { TOOLS });
                            }
                            if ky + 4 > y && ky + 12 < y + h {
                                tool(p, id, GOES + k.1, kx, ky, &k.0, k.2);
                            }
                            kx += kw + 4;
                        }
                    }
                    Block::Row { sign, pic, name, line, right, go } => {
                        let n = GOES + go;
                        let over = p.over(id, n);
                        let down = (p.push(id, n) * 2.) as i32;
                        if over || stop == Some(l.y) {
                            band(p, (x + 5 + down, ly, w - 14 - 2 * down, l.h - 1), clip, soft);
                            if stop == Some(l.y) {
                                band(p, (x + 5, ly, 2, l.h - 1), clip, SEL);
                            }
                        }
                        let mid = ly + (l.h - 1) / 2;
                        let mut tx = lx;
                        if plain {
                        } else if !pic.is_empty() {
                            let s = if line.is_empty() { 14 } else { 22 };
                            self.cover(p, pics, pic, (lx - 2, mid - s / 2, s, s), clip);
                            tx += s + 4;
                        } else if !sign.is_empty() {
                            if fits(mid - 4) {
                                // it nods when the hand comes
                                let nod = over && p.film(&crate::desk::Act::App(id, n)).is_some_and(|f| f < 2);
                                mark(p, sign, lx, mid - 4 - nod as i32, if over { TOP } else { ink });
                            }
                            tx += 15;
                        }
                        let end = lx + inner - 2;
                        let ty = if plain { ly } else if line.is_empty() { mid - 3 } else { mid - 9 };
                        let rw = if right.is_empty() { 0 } else { p.c.wide(right) + 8 };
                        if fits(ty) {
                            p.c.right(end, ty, right, quiet);
                            let t = short(p, name, end - rw - tx);
                            p.c.text(tx, ty, &t, TOP);
                        }
                        let ty = ty + if plain { 8 } else { 11 };
                        if !line.is_empty() && fits(ty) {
                            let t = short(p, line, end - tx);
                            p.c.text(tx, ty, &t, quiet);
                        }
                        touch(p, (x + 4, ly, w - 12, l.h), clip, id, n);
                    }
                    Block::Who { pic, name, when, go } => {
                        if !plain {
                            band(p, (x + 8, ly + 2, w - 20, 17), clip, soft);
                            if !pic.is_empty() {
                                self.cover(p, pics, pic, (lx, ly + 3, 15, 15), clip);
                            }
                        }
                        let (tx, ty) = (lx + if plain { 0 } else if pic.is_empty() { 4 } else { 21 }, ly + if plain { 0 } else { 7 });
                        if fits(ty) {
                            p.c.text(tx, ty, name, TOP);
                            p.c.right(lx + inner - 6, ty, when, quiet);
                        }
                        touch(p, (lx, ly, p.c.wide(name) + 26, l.h), clip, id, GOES + go);
                    }
                    Block::Pic { at, alt, go } => {
                        let most = (inner * p.g.p, 190 * p.g.p);
                        match if plain { Pic::None } else { pics.get(at, most, false) } {
                            Pic::Here(f, when) => {
                                // small ones are not blown up
                                let size = (f.w, f.h);
                                if self.sizes.borrow().get(at) != Some(&size) {
                                    self.sizes.borrow_mut().insert(at.clone(), size);
                                    self.grown.set(Instant::now());
                                }
                                let r = (lx, ly + 2, f.w / p.g.p, f.h / p.g.p);
                                p.photo_in(r, clip, &f, size);
                                veil(p, r, clip, p.part(when, 260., 0.));
                                if let Some(g) = go {
                                    touch(p, r, clip, id, GOES + g);
                                }
                            }
                            k => {
                                if fits(ly + 2) {
                                    let t = if matches!(k, Pic::Coming) { "..." } else if alt.is_empty() { "a picture" } else { alt };
                                    let t = short(p, t, inner - 16);
                                    if !plain {
                                        mark(p, "picture", lx, ly + 2, quiet);
                                    }
                                    p.c.text(lx + 14, ly + 2, &t, quiet);
                                }
                                if let Some(g) = go {
                                    touch(p, (lx, ly, inner, l.h), clip, id, GOES + g);
                                }
                            }
                        }
                    }
                    Block::Garden(days, t) => {
                        let step = garden_step(inner);
                        if ly > y - 7 * step && ly + 7 * step < y + h {
                            let film = if p.d.pointer.1 / p.g.p > ly && p.d.pointer.1 / p.g.p < ly + 7 * step { p.plays(id) } else { None };
                            crate::widgets::garden(p, (lx, ly + 4, inner), days, step, film);
                        }
                        let ty = ly + if plain { 56 } else { 7 * step + 7 };
                        if fits(ty) {
                            p.c.text(lx, ty, t, quiet);
                        }
                    }
                    Block::Rule => band(p, (lx, ly + 4, inner, 1), clip, p.line()),
                    _ => {}
                },
            }
        }
        // a size that was learnt now counts from the next picture on, and that one comes as long as it fades in
        let all = l.h;
        drop(l);
        if self.grown.get() > before {
            self.stale();
        }
        slider(p, (x + w - 5, y + 3, h - 6), all, h, top);
    }
    /// A square picture in a frame; as long as it is not there, a pattern.
    fn cover(&self, p: &mut Pen, pics: &Pics, at: &str, r: R, clip: R) {
        cover(p, pics, at, r, clip)
    }
}
pub fn cover(p: &mut Pen, pics: &Pics, at: &str, (x, y, w, h): R, clip: R) {
    if y + h <= clip.1 || y >= clip.1 + clip.3 {
        return;
    }
    let (soft, line) = (p.soft(), p.line());
    band(p, (x - 1, y - 1, w + 2, h + 2), clip, line);
    let size = (w * p.g.p, h * p.g.p);
    match pics.get(at, size, true) {
        Pic::Here(f, when) => {
            p.photo_in((x, y, w, h), clip, &f, size);
            veil(p, (x, y, w, h), clip, p.part(when, 260., 0.));
        }
        _ => {
            band(p, (x, y, w, h), clip, soft);
            if w > 30 {
                veil(p, (x, y, w, h), clip, 0.8);
            }
        }
    }
}
/// A new picture comes out of dots.
fn veil(p: &mut Pen, (x, y, w, h): R, clip: R, t: f32) {
    if t < 1. {
        let (y0, y1) = (y.max(clip.1), (y + h).min(clip.1 + clip.3));
        let g = p.ground();
        p.c.shade(x, y0, w, y1 - y0, g, 1. - t);
    }
}
fn t_out(p: &Pen, t: Instant) -> f32 {
    out(p.part(t, 340., 40.))
}
fn gap4(plain: bool) -> i32 {
    if plain { 0 } else { 6 }
}
fn garden_step(w: i32) -> i32 {
    ((w + 1) / 53).clamp(3, 9)
}
fn key_wide(t: &str, one: i32) -> i32 {
    if t.len() > 2 && t.chars().all(|c| c.is_ascii_lowercase()) { 17 } else { t.chars().count() as i32 * one + 8 }
}
/// A field, as much of it as is seen.
pub fn band(p: &mut Pen, (x, y, w, h): R, c: R, l: u8) {
    let (y0, y1) = (y.max(c.1), (y + h).min(c.1 + c.3));
    if y1 > y0 {
        p.c.rect(x, y0, w, y1 - y0, l);
    }
}
pub fn touch(p: &mut Pen, (x, y, w, h): R, c: R, id: u64, n: usize) {
    let (y0, y1) = (y.max(c.1), (y + h).min(c.1 + c.3));
    if y1 > y0 {
        p.touch((x, y0, w, y1 - y0), id, n);
    }
}

/// Words in lines; each keeps how it looks and where it leads.
pub fn wrap(s: &[Span], cols: usize) -> Vec<Vec<Span>> {
    let cols = cols.max(8);
    let (mut all, mut now, mut n): (Vec<Vec<Span>>, Vec<Span>, usize) = (vec![], vec![], 0);
    let add = |now: &mut Vec<Span>, t: &str, s: &Span| match now.last_mut() {
        Some(l) if l.k == s.k && l.go == s.go => l.t.push_str(t),
        _ => now.push(Span { t: t.into(), k: s.k, go: s.go }),
    };
    for s in s {
        for (i, part) in s.t.split('\n').enumerate() {
            if i > 0 {
                all.push(std::mem::take(&mut now));
                n = 0;
            }
            for w in part.split_inclusive(' ') {
                let word = w.trim_end_matches(' ').chars().count();
                if n > 0 && n + word > cols {
                    all.push(std::mem::take(&mut now));
                    n = 0;
                }
                let mut rest = w;
                while rest.trim_end_matches(' ').chars().count() > cols {
                    let at = rest.char_indices().nth(cols - n).map_or(rest.len(), |c| c.0);
                    add(&mut now, &rest[..at], s);
                    all.push(std::mem::take(&mut now));
                    (rest, n) = (&rest[at..], 0);
                }
                if !(n == 0 && rest == " " && i == 0 && !now.is_empty()) {
                    add(&mut now, rest, s);
                    n += rest.chars().count();
                }
            }
        }
    }
    if !now.is_empty() {
        all.push(now);
    }
    all
}

// markdown ------------------------------------------------------------------------------------------------------------
/// Text as it is written on GitHub. `go` keeps an address and gives back its number; `place` says where a picture lies.
pub fn marks(t: &str, go: &mut dyn FnMut(&str) -> usize, place: &dyn Fn(&str) -> String) -> Vec<Block> {
    let (mut v, mut text, mut code): (Vec<Block>, String, Option<Vec<(char, usize, String)>>) = (vec![], String::new(), None);
    let t = kit::bare(&clean(t));
    fn flush(text: &mut String, v: &mut Vec<Block>, x: i32, go: &mut dyn FnMut(&str) -> usize, place: &dyn Fn(&str) -> String) {
        if text.trim().is_empty() {
            return text.clear();
        }
        let (words, pics) = inline(text.trim(), go);
        if words.iter().any(|w| !w.t.trim().is_empty()) {
            v.push(Block::Text(words, x));
            v.push(Block::Gap(5));
        }
        for (at, alt, to) in pics {
            v.push(Block::Pic { at: place(&at), alt, go: Some(to) });
        }
        text.clear();
    }
    for l in t.lines() {
        let s = l.trim_start();
        if let Some(c) = &mut code {
            if s.starts_with("```") || s.starts_with("~~~") {
                v.push(Block::Code(code.take().unwrap_or_default()));
                v.push(Block::Gap(6));
            } else {
                c.push((' ', 0, l.trim_end().into()));
            }
            continue;
        }
        let deep = ((l.len() - s.len()) / 2).min(5) as i32 * 8;
        let hashes = s.chars().take_while(|c| *c == '#').count();
        if s.starts_with("```") || s.starts_with("~~~") {
            flush(&mut text, &mut v, 0, go, place);
            code = Some(vec![]);
        } else if s.is_empty() {
            flush(&mut text, &mut v, 0, go, place);
        } else if (1..=6).contains(&hashes) && s[hashes..].starts_with(' ') {
            flush(&mut text, &mut v, 0, go, place);
            let (w, pics) = inline(s[hashes..].trim().trim_end_matches('#'), go);
            let t: String = w.iter().map(|w| w.t.as_str()).collect();
            if hashes < 3 {
                v.push(Block::Title(t.trim().into()));
            } else {
                v.push(Block::Gap(4));
                v.push(Block::Text(vec![span(t.trim(), 1)], 0));
            }
            v.push(Block::Gap(4));
            for (at, alt, to) in pics {
                v.push(Block::Pic { at: place(&at), alt, go: Some(to) });
            }
        } else if s.len() > 2 && s.chars().all(|c| "-*_ =".contains(c)) {
            flush(&mut text, &mut v, 0, go, place);
            v.push(Block::Rule);
        } else if let Some(r) = s.strip_prefix('>') {
            flush(&mut text, &mut v, 0, go, place);
            let r = r.trim_start_matches(['>', ' ']);
            let mut w = vec![span("| ", 4)];
            w.extend(inline(r, go).0.into_iter().map(|s| if s.k == 0 { Span { k: 4, ..s } } else { s }));
            v.push(Block::Text(w, 4));
        } else if s.starts_with('|') {
            flush(&mut text, &mut v, 0, go, place);
            if !s.chars().all(|c| "|-: ".contains(c)) {
                let mut w = vec![];
                for (i, c) in s.trim_matches('|').split('|').enumerate() {
                    if i > 0 {
                        w.push(span("  |  ", 4));
                    }
                    w.extend(inline(c.trim(), go).0);
                }
                v.push(Block::Text(w, 0));
            }
        } else if let Some(r) = bullet(s) {
            flush(&mut text, &mut v, 0, go, place);
            let (r, tick) = match r.1 {
                r if r.starts_with("[ ] ") => (&r[4..], "[ ] ".to_string()),
                r if r.to_lowercase().starts_with("[x] ") => (&r[4..], "[x] ".into()),
                t => (t, format!("{} ", r.0)),
            };
            let (w, pics) = inline(r, go);
            let mut all = vec![span(tick, 4)];
            all.extend(w);
            v.push(Block::Text(all, 6 + deep));
            for (at, alt, to) in pics {
                v.push(Block::Pic { at: place(&at), alt, go: Some(to) });
            }
        } else {
            if !text.is_empty() {
                text.push(if text.ends_with("  ") { '\n' } else { ' ' });
            }
            text.push_str(s);
        }
    }
    if let Some(c) = code {
        v.push(Block::Code(c));
    }
    flush(&mut text, &mut v, 0, go, place);
    v
}
fn bullet(s: &str) -> Option<(String, &str)> {
    for b in ["- ", "* ", "+ "] {
        if let Some(r) = s.strip_prefix(b) {
            return Some(("-".into(), r));
        }
    }
    let n = s.chars().take_while(char::is_ascii_digit).count();
    (n > 0 && n < 4).then(|| s[n..].strip_prefix(". ").map(|r| (s[..n + 1].into(), r)))?
}
/// Tags go; pictures and links in them become marks.
fn clean(t: &str) -> String {
    let (mut o, mut rest) = (String::with_capacity(t.len()), t);
    let mut link: Vec<String> = vec![];
    let attr = |tag: &str, name: &str| -> Option<String> {
        let low = tag.to_ascii_lowercase();
        let i = low.find(&format!("{name}="))? + name.len() + 1;
        let r = tag.get(i..)?;
        let q = r.chars().next()?;
        Some(if q == '"' || q == '\'' { r[1..].split(q).next()?.into() } else { r.split([' ', '>']).next()?.into() })
    };
    let mut fence = false;
    while let Some(i) = rest.find(['<', '`', '&']) {
        o.push_str(&rest[..i]);
        rest = &rest[i..];
        if rest.starts_with("```") {
            fence = !fence;
            o.push_str("```");
            rest = &rest[3..];
            continue;
        }
        if rest.starts_with('`') || fence {
            // what stands in marks for code stays
            let end = if fence { 1 } else { rest[1..].find(['`', '\n']).map_or(1, |e| e + 2) };
            o.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        if rest.starts_with('&') {
            let known = [("&nbsp;", " "), ("&amp;", "&"), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&copy;", "(c)"), ("&middot;", "-")];
            let (from, to) = known.into_iter().find(|k| rest.starts_with(k.0)).unwrap_or(("&", "&"));
            o.push_str(to);
            rest = &rest[from.len()..];
            continue;
        }
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |e| &rest[e + 3..]);
            continue;
        }
        let Some(end) = rest.find('>').filter(|_| rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/')) else {
            o.push('<');
            rest = &rest[1..];
            continue;
        };
        let tag = &rest[1..end];
        if tag.starts_with("http") {
            o.push_str(tag);
        }
        let name = tag.trim_start_matches('/').split([' ', '/', '\n']).next().unwrap_or("").to_ascii_lowercase();
        match (name.as_str(), tag.starts_with('/')) {
            ("img", _) => {
                if let Some(s) = attr(tag, "src") {
                    o.push_str(&format!("![{}]({s})", attr(tag, "alt").unwrap_or_default().replace([']', '\n'], " ")));
                }
            }
            ("a", false) => {
                link.push(attr(tag, "href").unwrap_or_default());
                o.push('[');
            }
            ("a", true) => o.push_str(&format!("]({})", link.pop().unwrap_or_default())),
            ("br", _) => o.push_str("  \n"),
            ("b" | "strong", _) => o.push_str("**"),
            ("code" | "kbd", _) => o.push('`'),
            ("h1" | "h2", false) => o.push_str("\n\n# "),
            ("h3" | "h4", false) => o.push_str("\n\n### "),
            ("li", false) => o.push_str("\n- "),
            ("p" | "div" | "h1" | "h2" | "h3" | "h4" | "table" | "ul" | "ol" | "tr" | "details" | "summary" | "center", _) => o.push_str("\n\n"),
            ("td" | "th", true) => o.push(' '),
            _ => {}
        }
        rest = &rest[end + 1..];
    }
    o + rest
}
/// The words of a line, and the pictures that stand in it: where, what they are called, where they lead.
fn inline(t: &str, go: &mut dyn FnMut(&str) -> usize) -> (Vec<Span>, Vec<(String, String, usize)>) {
    let (mut v, mut pics, mut now): (Vec<Span>, Vec<(String, String, usize)>, String) = (vec![], vec![], String::new());
    let (mut strong, mut i) = (false, 0);
    let put = |v: &mut Vec<Span>, now: &mut String, k: u8| {
        if !now.is_empty() {
            v.push(span(std::mem::take(now), k));
        }
    };
    // [..](..): what is in it, where it leads, and how long all of it is
    fn link(r: &str) -> Option<(&str, &str, usize)> {
        let (mut deep, mut end) = (0, None);
        for (i, c) in r.char_indices() {
            match c {
                '[' => deep += 1,
                ']' => {
                    deep -= 1;
                    if deep == 0 {
                        end = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let end = end?;
        let to = r[end + 1..].strip_prefix('(')?;
        let close = to.find(')')?;
        let to = to[..close].trim();
        Some((&r[1..end], to.split(' ').next().unwrap_or(to), end + close + 3))
    }
    while i < t.len() {
        let r = &t[i..];
        let n = strong as u8;
        if let Some((alt, at, len)) = r.strip_prefix('!').filter(|r| r.starts_with('[')).and_then(link) {
            put(&mut v, &mut now, n);
            // small signs about the state of things say nothing here
            if !["shields.io", "badge", ".svg"].iter().any(|b| at.contains(b)) {
                let to = go(at);
                pics.push((at.into(), alt.into(), to));
            }
            i += len + 1;
        } else if let Some((text, to, len)) = r.starts_with('[').then(|| link(r)).flatten() {
            put(&mut v, &mut now, n);
            let (inner, mut p) = inline(text, go);
            let t: String = inner.into_iter().map(|s| s.t).collect();
            let g = go(to);
            p.iter_mut().for_each(|p| p.2 = g);
            pics.extend(p);
            if !t.trim().is_empty() {
                v.push(Span { t, k: 3, go: Some(g) });
            }
            i += len;
        } else if r.starts_with("**") || r.starts_with("__") {
            put(&mut v, &mut now, n);
            strong = !strong;
            i += 2;
        } else if let Some(end) = r.strip_prefix('`').and_then(|r| r.find('`')) {
            put(&mut v, &mut now, n);
            v.push(span(r[1..end + 1].trim_matches('`'), 2));
            i += end + 2;
        } else if r.starts_with("https://") || r.starts_with("http://") {
            put(&mut v, &mut now, n);
            let end = r.find(|c: char| c.is_whitespace() || "<>\"".contains(c)).unwrap_or(r.len());
            let u = r[..end].trim_end_matches(['.', ',', ')', ';']);
            let g = go(u);
            v.push(Span { t: u.trim_start_matches("https://").into(), k: 3, go: Some(g) });
            i += u.len();
        } else {
            let c = r.chars().next().unwrap_or(' ');
            // a star or a line around a word only makes it lean
            let lean = matches!(c, '*' | '_') && {
                let before = now.chars().last().is_none_or(|c| !c.is_alphanumeric());
                let after = r[1..].chars().next().is_none_or(|c| !c.is_alphanumeric());
                before != after
            };
            let escaped = c == '\\' && r[1..].starts_with(|c: char| c.is_ascii_punctuation());
            if !lean && !escaped {
                now.push(c);
            }
            i += c.len_utf8();
            if escaped {
                now.push_str(&t[i..i + 1]);
                i += 1;
            }
        }
    }
    put(&mut v, &mut now, strong as u8);
    (v, pics)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_from_github() {
        let mut goes = vec![];
        let t = "# Hi `x`\n<p align=\"center\"><img src=\"a/b.png\" alt=\"A pic\" width=4></p>\n\nSome **bold** text, see [the *site*](https://e.org \"t\") or `a<b>` snake_case \\*.\nnext &amp; last\n\n- one\n  1. two\n- [x] done\n\n```sh\nls <dir>\n```\n| a | b |\n|---|---|\n| 1 | 2 |";
        let v = marks(t, &mut |u| { goes.push(u.to_string()); goes.len() - 1 }, &|a| format!("x/{a}"));
        assert!(matches!(&v[0], Block::Title(t) if t == "Hi x"), "{:?}", v[0]);
        assert!(v.iter().any(|b| matches!(b, Block::Pic { at, alt, .. } if at == "x/a/b.png" && alt == "A pic")));
        let s: String = v.iter().filter_map(|b| match b { Block::Text(s, _) => Some(s.iter().map(|s| s.t.clone()).collect::<String>() + "\n"), _ => None }).collect();
        assert!(s.starts_with("Some bold text, see the site or a<b> snake_case *. next & last\n- one\n1. two\n[x] done\n"), "{s}");
        assert!(v.iter().any(|b| matches!(b, Block::Code(c) if c[0].2 == "ls <dir>")));
        assert!(goes.contains(&"https://e.org".into()) && s.ends_with("1  |  2\n"));
        for odd in ["[", "![](", "**", "`", "<", "<a", "&", "\\", "[a](b", "äö*ü_", "](x)", "|"] {
            marks(odd, &mut |_| 0, &|a| a.into());
        }
    }
    #[test]
    fn words_keep_their_look() {
        let v = wrap(&[span("one two ", 0), span("three", 1), span(" four", 0)], 9);
        let t: Vec<String> = v.iter().map(|l| l.iter().map(|s| s.t.as_str()).collect::<String>()).collect();
        assert_eq!(t, ["one two ", "three ", "four"]);
        assert_eq!(wrap(&[span("a".repeat(25), 0)], 10).len(), 3);
    }
}
