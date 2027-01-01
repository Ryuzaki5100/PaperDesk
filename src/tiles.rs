//! Windows side by side, split and split again as in tmux: the tree they hang in, and the window "Tiling" in which all of it is
//! set by hand on a small picture of the screen.

use crate::{
    apps::{App, Reply, Say},
    config::Tiles,
    desk::Desk,
    draw::{entry, short, tool, Pen},
    keys::{Code, SHIFT},
    motion::{out, R},
    sound::{cue, Cue},
    theme::*,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    time::Instant,
};

/// A place that is kept for the next window.
pub const FREE: u64 = 0;
/// The window that is not there yet, in the small picture.
const NEXT: u64 = u64::MAX;

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    One(u64),
    /// across: a at the left and b at the right, else a above b; so much of it is a's
    Two { across: bool, part: f32, a: Box<Node>, b: Box<Node> },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Left,
    Right,
    Above,
    Below,
}
impl Side {
    pub fn of(t: &str) -> Option<Side> {
        Some(match t {
            "left" => Side::Left,
            "right" => Side::Right,
            "above" => Side::Above,
            "below" => Side::Below,
            _ => return None,
        })
    }
    fn across(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
    fn first(self) -> bool {
        matches!(self, Side::Left | Side::Above)
    }
}
fn two(across: bool, part: f32, a: Node, b: Node) -> Node {
    Node::Two { across, part: part.clamp(0.05, 0.95), a: Box::new(a), b: Box::new(b) }
}
/// Several next to each other, all alike.
fn line(across: bool, mut v: Vec<Node>) -> Node {
    if v.len() == 1 {
        return v.remove(0);
    }
    let first = v.remove(0);
    two(across, 1. / (v.len() + 1) as f32, first, line(across, v))
}
/// Where two halves are when there is a gap between them; each of them keeps a little.
fn halves(across: bool, part: f32, (x, y, w, h): R, gap: i32) -> (R, R) {
    let (all, least) = if across { (w - 2 * gap, 10) } else { (h - gap, 5) };
    let least = least.min(all / 2).max(0);
    let n = ((all as f32 * part).round() as i32).clamp(least, (all - least).max(least));
    if across { ((x, y, n, h), (x + n + 2 * gap, y, all - n, h)) } else { ((x, y, w, n), (x, y + n + gap, w, all - n)) }
}

impl Node {
    pub fn ids(&self) -> Vec<u64> {
        match self {
            Node::One(i) => vec![*i],
            Node::Two { a, b, .. } => [a.ids(), b.ids()].concat(),
        }
    }
    pub fn has(&self, id: u64) -> bool {
        match self {
            Node::One(i) => *i == id,
            Node::Two { a, b, .. } => a.has(id) || b.has(id),
        }
    }
    /// Without this one; the one beside it takes its place.
    pub fn without(self, id: u64) -> Option<Node> {
        match self {
            Node::One(i) => (i != id).then_some(Node::One(i)),
            Node::Two { across, part, a, b } => match (a.without(id), b.without(id)) {
                (Some(a), Some(b)) => Some(two(across, part, a, b)),
                (a, b) => a.or(b),
            },
        }
    }
    pub fn each(&mut self, f: &mut impl FnMut(&mut u64)) {
        match self {
            Node::One(i) => f(i),
            Node::Two { a, b, .. } => {
                a.each(f);
                b.each(f);
            }
        }
    }
    pub fn swap(&mut self, a: u64, b: u64) {
        self.each(&mut |i| *i = if *i == a { b } else if *i == b { a } else { *i });
    }
    /// A new one at this side of `at`, which gets so much of its place.
    pub fn split(&mut self, at: u64, new: u64, side: Side, share: f32) {
        match self {
            Node::One(i) if *i == at => *self = Node::beside(Node::One(at), new, side, share),
            Node::One(_) => {}
            Node::Two { a, b, .. } => if a.has(at) { a.split(at, new, side, share) } else { b.split(at, new, side, share) },
        }
    }
    /// At the edge of everything.
    pub fn beside(all: Node, new: u64, side: Side, share: f32) -> Node {
        let new = Node::One(new);
        if side.first() { two(side.across(), share, new, all) } else { two(side.across(), 1. - share, all, new) }
    }
    pub fn places(&self, r: R, gap: i32) -> Vec<(u64, R)> {
        match self {
            Node::One(i) => vec![(*i, r)],
            Node::Two { across, part, a, b } => {
                let (ra, rb) = halves(*across, *part, r, gap);
                [a.places(ra, gap), b.places(rb, gap)].concat()
            }
        }
    }
    /// Every line between two: the way to it, whether it stands, its place, and the place of both.
    pub fn lines(&self, r: R, gap: i32, way: Vec<bool>) -> Vec<(Vec<bool>, bool, R)> {
        let Node::Two { across, part, a, b } = self else { return vec![] };
        let (ra, rb) = halves(*across, *part, r, gap);
        let with = |s: bool| way.iter().copied().chain([s]).collect::<Vec<_>>();
        let mut v = vec![(way.clone(), *across, r)];
        v.extend(a.lines(ra, gap, with(false)));
        v.extend(b.lines(rb, gap, with(true)));
        v
    }
    fn part_at(&mut self, way: &[bool]) -> Option<&mut f32> {
        let Node::Two { part, a, b, .. } = self else { return None };
        match way.split_first() {
            None => Some(part),
            Some((s, rest)) => if *s { b } else { a }.part_at(rest),
        }
    }
    /// The line at a side of a window: it is the nearest one that has it on that side.
    pub fn line_at(&self, id: u64, side: Side) -> Option<Vec<bool>> {
        let Node::Two { across, a, b, .. } = self else { return None };
        let second = b.has(id);
        let mut way = vec![second];
        if let Some(w) = if second { b } else { a }.line_at(id, side) {
            way.extend(w);
            return Some(way);
        }
        (*across == side.across() && second == side.first() && (second || a.has(id))).then(Vec::new)
    }
    pub fn pull(&mut self, way: &[bool], part: f32) {
        if let Some(p) = self.part_at(way) {
            *p = part.clamp(0.05, 0.95);
        }
    }
    pub fn pull_by(&mut self, way: &[bool], by: f32) {
        if let Some(p) = self.part_at(way) {
            *p = (*p + by).clamp(0.05, 0.95);
        }
    }
    /// The two that share a line lie the other way.
    pub fn turn(&mut self, id: u64) {
        if let Node::Two { across, a, b, .. } = self {
            let inner = if b.has(id) { b } else { a };
            if matches!(**inner, Node::One(_)) { *across = !*across } else { inner.turn(id) }
        }
    }
    fn weight(&self, way: bool) -> f32 {
        match self {
            Node::Two { across, a, b, .. } if *across == way => a.weight(way) + b.weight(way),
            _ => 1.,
        }
    }
    /// All in a row are alike.
    pub fn even(&mut self) {
        if let Node::Two { across, part, a, b } = self {
            let (x, y) = (a.weight(*across), b.weight(*across));
            *part = x / (x + y);
            a.even();
            b.even();
        }
    }
    /// "h60(files,v50(shell,web))"
    pub fn write(&self, name: &impl Fn(u64) -> String) -> String {
        match self {
            Node::One(i) => name(*i),
            Node::Two { across, part, a, b } => format!("{}{}({},{})", if *across { "h" } else { "v" }, (part * 100.).round(), a.write(name), b.write(name)),
        }
    }
    pub fn read(t: &str, id: &mut impl FnMut(&str) -> u64) -> Option<Node> {
        fn node(t: &mut &str, id: &mut impl FnMut(&str) -> u64, deep: usize) -> Option<Node> {
            let n = t.find(['(', ',', ')']).unwrap_or(t.len());
            let (word, rest) = t.split_at(n);
            if deep > 12 || word.trim().is_empty() {
                return None;
            }
            if !rest.starts_with('(') {
                *t = rest;
                return Some(Node::One(id(word.trim())));
            }
            let word = word.trim();
            let (way, part) = (word.chars().next()?, word.get(1..)?.parse::<f32>().unwrap_or(50.));
            *t = &rest[1..];
            let a = node(t, id, deep + 1)?;
            *t = t.strip_prefix(',')?;
            let b = node(t, id, deep + 1)?;
            *t = t.strip_prefix(')')?;
            Some(two(way == 'h', part / 100., a, b))
        }
        let mut t = t;
        node(&mut t, id, 0).filter(|_| t.trim().is_empty())
    }
    /// One of the ways that lay windows by themselves.
    pub fn laid(way: &str, ids: &[u64], large: f32) -> Option<Node> {
        let all: Vec<Node> = ids.iter().map(|i| Node::One(*i)).collect();
        let n = all.len();
        Some(match (way, n) {
            (_, 0) => return None,
            (_, 1) => Node::One(ids[0]),
            ("columns", _) => line(true, all),
            ("rows", _) => line(false, all),
            ("large", _) => two(true, large, Node::One(ids[0]), line(false, all[1..].to_vec())),
            ("spiral", _) => {
                let mut all = all.into_iter().rev();
                let mut t = all.next()?;
                for (k, a) in all.enumerate() {
                    t = two((n - 2 - k) % 2 == 0, 0.5, a, t);
                }
                t
            }
            _ => {
                let wide = (1..=n).find(|c| c * c >= n).unwrap_or(1);
                line(false, all.chunks(wide).map(|c| line(true, c.to_vec())).collect())
            }
        })
    }
}
/// The side that leaves both of them the best shape.
pub fn longer((_, _, w, h): R, cell: (i32, i32)) -> Side {
    if w * cell.0 > h * cell.1 { Side::Right } else { Side::Below }
}
/// The tree after the windows have become others.
pub fn tend(tree: Option<Node>, ids: &[u64], once: Option<Side>, c: &Tiles, area: R, cell: (i32, i32)) -> Option<Node> {
    let old: Vec<u64> = tree.as_ref().map_or(vec![], |t| t.ids());
    let gone: Vec<u64> = old.iter().copied().filter(|i| *i != FREE && !ids.contains(i)).collect();
    let new: Vec<u64> = ids.iter().copied().filter(|i| !old.contains(i)).collect();
    let hand = c.way == "split";
    let mut t = tree;
    if gone.is_empty() && new.is_empty() {
        return t;
    }
    for g in gone {
        t = match t {
            Some(mut n) if hand && c.close == "keep" && ids.iter().any(|i| n.has(*i)) => {
                n.each(&mut |i| if *i == g { *i = FREE });
                Some(n)
            }
            n => n.and_then(|n| n.without(g)),
        };
    }
    // all of them at once: no one wants them in ever smaller halves
    if t.is_none() && new.len() > 2 {
        t = Node::laid("grid", &new, 0.5);
    }
    let share = c.share.clamp(10, 90) as f32 / 100.;
    for n in new {
        match &mut t {
            None => t = Some(Node::One(n)),
            Some(t) if t.has(n) => {}
            Some(t) if t.has(FREE) => {
                let mut done = false;
                t.each(&mut |i| if *i == FREE && !done { (*i, done) = (n, true) });
            }
            Some(tree) => {
                let all = tree.ids();
                // the one that had the keys before
                let at = match c.beside.as_str() {
                    "last" => all.last().copied(),
                    _ => ids.iter().rev().copied().find(|i| *i != n && all.contains(i)),
                }.unwrap_or(all[0]);
                let whole = c.beside == "screen";
                let r = if whole { area } else { tree.places(area, c.gap as i32).into_iter().find(|p| p.0 == at).map_or(area, |p| p.1) };
                let side = once.or(Side::of(&c.next)).unwrap_or(longer(r, cell));
                if whole { *tree = Node::beside(tree.clone(), n, side, share) } else { tree.split(at, n, side, share) }
            }
        }
    }
    let mut t = t?;
    if !hand {
        let large = match &t {
            Node::Two { across: true, part, .. } if c.way == "large" && old.len() > 1 => *part,
            _ => 0.6,
        };
        let all: Vec<u64> = t.ids().into_iter().filter(|i| *i != FREE).collect();
        return Node::laid(&c.way, &all, large);
    }
    if c.close == "even" {
        t.even();
    }
    Some(t)
}

// the window -------------------------------------------------------------------------------------------------------------
const LINES: usize = 1;
const PANES: usize = 100;
const WAYS: usize = 200;
const SAVED: usize = 300;
const AWAY: usize = 400;
const PICKS: usize = 500;
const BARS: usize = 600;
const TURN: usize = 700;
const SPOTS: usize = 720;

const WAY: [(&str, &str); 6] = [("split", "By hand"), ("grid", "Grid"), ("columns", "Columns"), ("rows", "Rows"), ("large", "One large"), ("spiral", "Spiral")];
/// What is picked out of a few words: where it is kept, what it is called, and the words.
const PICK: [(&str, &str, &[(&str, &str)]); 4] = [
    ("tiles.beside", "Next to", &[("focused", "The focused"), ("last", "The last"), ("screen", "All of them")]),
    ("tiles.front", "New windows", &[("true", "Come in front"), ("false", "Wait behind")]),
    ("tiles.close", "When one closes", &[("neighbor", "Next one grows"), ("even", "All share"), ("keep", "Stays free")]),
    ("tiles.drop", "Let go on another", &[("edges", "Splits at edges"), ("swap", "Always swaps")]),
];
/// Likewise for what is pulled, from and to.
const BAR: [(&str, &str, i64, i64); 5] = [
    ("tiles.share", "New one gets", 10, 90),
    ("tiles.gap", "Gap between", 0, 4),
    ("tiles.edge", "Gap around", 0, 4),
    ("tiles.alone", "One alone", 40, 100),
    ("tiles.most", "At most", 0, 12),
];

#[derive(Default)]
pub struct Tiling {
    /// the window that is chosen in the picture
    at: Cell<u64>,
    tree: RefCell<Option<Node>>,
    lines: RefCell<Vec<(Vec<bool>, bool, R)>>,
    panes: RefCell<Vec<(u64, R)>>,
    bars: RefCell<HashMap<usize, (i32, i32)>>,
    /// where each was before, and since when it goes to its place
    from: RefCell<(HashMap<u64, R>, HashMap<u64, R>, Option<Instant>)>,
    hold: Option<(u64, (i32, i32))>,
    pic: Cell<R>,
    /// the sizes of the picture in cells
    screen: Cell<R>,
    naming: Option<String>,
    saved: RefCell<Vec<(String, String)>>,
    on: Cell<bool>,
    hit: Option<Instant>,
}
fn set(path: &'static str, v: toml::Value) -> Reply {
    Some(Say::Do(Box::new(move |d| d.set(path, v))))
}
fn inside((x, y, w, h): R, p: (i32, i32)) -> bool {
    p.0 >= x && p.1 >= y && p.0 < x + w && p.1 < y + h
}
/// At which edge of it a hand is; in the middle at none.
pub fn edge_at((x, y, w, h): R, p: (i32, i32)) -> Option<Side> {
    let (fx, fy) = ((p.0 - x) as f32 / w.max(1) as f32, (p.1 - y) as f32 / h.max(1) as f32);
    [(fx, Side::Left), (1. - fx, Side::Right), (fy, Side::Above), (1. - fy, Side::Below)].into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).filter(|e| e.0 < 0.27).map(|e| e.1)
}
pub fn half_of((x, y, w, h): R, side: Option<Side>) -> R {
    match side {
        None => (x, y, w, h),
        Some(Side::Left) => (x, y, w / 2, h),
        Some(Side::Right) => (x + w / 2, y, w - w / 2, h),
        Some(Side::Above) => (x, y, w, h / 2),
        Some(Side::Below) => (x, y + h / 2, w, h - h / 2),
    }
}
/// A tree as a tiny sign.
fn sign(p: &mut Pen, t: &Node, r: R, ink: u8) {
    for (_, (x, y, w, h)) in t.places((0, 0, r.2 * 4, r.3 * 4), 0) {
        let (a, b) = (r.0 + x / 4, r.1 + y / 4);
        p.c.rect(a, b, (r.0 + (x + w) / 4 - a - 1).max(1), (r.1 + (y + h) / 4 - b - 1).max(1), ink);
    }
}

impl Tiling {
    fn look(&self, d: &Desk) {
        let (x, y, w, h) = d.area();
        self.screen.set((x, y, w, h));
        self.on.set(d.tiled());
        *self.tree.borrow_mut() = d.tree();
        *self.saved.borrow_mut() = d.store.config.tiles.layouts.iter().map(|(a, b)| (a.clone(), b.clone())).collect();
        let t = self.tree.borrow();
        let ids = t.as_ref().map_or(vec![], |t| t.ids());
        if !ids.contains(&self.at.get()) {
            self.at.set(d.last_tile().filter(|i| ids.contains(i)).or(ids.first().copied()).unwrap_or(0));
        }
    }
    /// From cells to the picture.
    fn to(&self, (x, y, w, h): R) -> R {
        let (p, s) = (self.pic.get(), self.screen.get());
        let f = |v: i32, a: i32, b: i32| v * a / b.max(1);
        let (x0, y0) = (f(x - s.0, p.2, s.2), f(y - s.1, p.3, s.3));
        (p.0 + x0, p.1 + y0, f(x - s.0 + w, p.2, s.2) - x0, f(y - s.1 + h, p.3, s.3) - y0)
    }
    /// What lies under the hand, and where something let go there would lie.
    fn target(&self, p: (i32, i32), id: u64, drop: &str) -> Option<(u64, Option<Side>, R)> {
        self.panes.borrow().iter().find(|(i, r)| *i != id && *i != NEXT && inside(*r, p)).map(|(i, r)| {
            let side = edge_at(*r, p).filter(|_| drop == "edges");
            (*i, side, half_of(*r, side))
        })
    }
    fn pull(&self, k: usize, at: i32) -> Reply {
        let (x, w) = *self.bars.borrow().get(&k)?;
        let (path, _, low, high) = BAR[k];
        let t = ((at - x) as f32 / w.max(1) as f32).clamp(0., 1.);
        let v = low + (t * (high - low) as f32).round() as i64;
        let v = if high - low > 20 { (v + 2) / 5 * 5 } else { v };
        Some(Say::Do(Box::new(move |d| {
            if d.store.get(path).and_then(|v| v.as_integer()) != Some(v) {
                cue(Cue::Tick);
                d.set(path, v.into());
            }
        })))
    }
    fn save(&mut self) -> Reply {
        let name: String = self.naming.take()?.trim().into();
        if name.is_empty() {
            return None;
        }
        cue(Cue::On);
        Some(Say::Do(Box::new(move |d| d.keep_layout(&name))))
    }
}

fn chips(p: &mut Pen, id: u64, base: usize, (x, y, w): (i32, i32, i32), all: &[(&str, &str)], now: &str) -> i32 {
    let (mut cx, mut cy) = (x, y);
    for (k, (v, name)) in all.iter().enumerate() {
        let wide = p.c.wide(name) + 12;
        if cx + wide > x + w && cx > x {
            (cx, cy) = (x, cy + 16);
        }
        tool(p, id, base + k, cx, cy, name, *v == now);
        cx += wide;
    }
    cy + 16 - y
}

impl App for Tiling {
    fn draw(&self, p: &mut Pen, id: u64, (x, y, w, h): R, front: bool) {
        let d = p.d;
        self.look(d);
        let c = &d.store.config.tiles;
        let (quiet, line, soft, ink) = (p.quiet(), p.line(), p.soft(), p.ink());
        let on = self.on.get();
        let lw = (w * 54 / 100).max(150);
        // the screen, small, as it is now
        let (cw, ch) = d.cell();
        let s = self.screen.get();
        let mut pw = lw - 16;
        let mut ph = pw * (s.3 * ch) / (s.2 * cw).max(1);
        let most = (h - 146).max(60);
        if ph > most {
            (pw, ph) = (pw * most / ph, most);
        }
        let px = x + 8 + (lw - 16 - pw) / 2;
        self.pic.set((px, y + 9, pw, ph));
        p.c.field(px - 3, y + 6, pw + 6, ph + 6, GROUND, line, p.round);
        let tree = self.tree.borrow();
        let all = c.around((s.0, s.1, s.2, s.3));
        let lone = tree.as_ref().is_some_and(|t| matches!(t, Node::One(_)));
        // what the next window would do, blinking
        let beat = d.begun.elapsed().as_millis() / 600 % 2 == 0;
        let calm = self.hold.is_none() && !(LINES..PANES).any(|n| d.drags(id, n));
        let with = tree.clone().filter(|_| on).and_then(|t| {
            let mut ids: Vec<u64> = t.ids().into_iter().filter(|i| *i != FREE && *i != self.at.get()).collect();
            ids.extend([self.at.get(), NEXT]);
            tend(Some(t), &ids, None, c, all, (cw, ch))
        });
        let real = tree.as_ref().map_or(vec![], |t| if lone { vec![(t.ids()[0], c.lonely(all))] } else { t.places(all, c.gap as i32) });
        let goal: HashMap<u64, R> = real.iter().map(|(i, r)| (*i, self.to(*r))).collect();
        {
            let mut f = self.from.borrow_mut();
            if f.1 != goal {
                let t = f.2.map_or(1., |s| p.part(s, 240., 0.));
                let now: HashMap<u64, R> = f.1.iter().map(|(i, r)| (*i, glide(f.0.get(i).copied().unwrap_or(*r), *r, t))).collect();
                *f = (now, goal.clone(), Some(Instant::now()));
            }
        }
        let f = self.from.borrow();
        let t = f.2.map_or(1., |s| p.part(s, 240., 0.));
        let mut panes = vec![];
        if !on {
            p.c.middle(px, y + ph / 2 - 2, pw, "Windows lie free", quiet);
            p.c.middle(px, y + ph / 2 + 10, pw, "Turn tiles on at the right", quiet);
        } else if real.is_empty() {
            p.c.middle(px, y + ph / 2, pw, "Open a window or two", quiet);
        }
        for (k, (i, _)) in real.iter().enumerate().filter(|_| on) {
            let goal = f.1[i];
            let r = glide(f.0.get(i).copied().unwrap_or(goal), goal, t);
            panes.push((*i, goal));
            let over = p.over(id, PANES + k);
            let me = *i == self.at.get() && *i != FREE;
            let down = (p.push(id, PANES + k) * 2.) as i32;
            let b = (r.0 + down, r.1 + down, r.2 - 2 * down, r.3 - 2 * down);
            p.c.field(b.0, b.1, b.2, b.3, if *i == FREE { GROUND } else if me { soft } else { p.ground() }, if me { TOP } else if over { ink } else { line }, p.round);
            if *i == FREE {
                p.c.middle(b.0, b.1 + b.3 / 2 - 4, b.2, &short(p, "free", b.2 - 6), quiet);
            } else if let Some((name, icon)) = d.called(*i) {
                if b.2 > 12 && b.3 > 12 {
                    p.c.rect(b.0 + 2, b.1 + 6, b.2 - 4, 1, if me { TOP } else { line });
                    for j in 0..3.min((b.2 - 6) / 4) {
                        p.c.rect(b.0 + 4 + j * 4, b.1 + 3, 2, 2, if me { TOP } else { ink });
                    }
                }
                let (tall, wide) = (b.3 > 60, b.2 > 40);
                if tall && wide {
                    let film = if me && front && d.lively() && over { Some((d.begun.elapsed().as_millis() / 90) as i32) } else { None };
                    p.icon(b.0 + b.2 / 2 - 16, b.1 + b.3 / 2 - 18, &icon, film, 1);
                }
                if b.2 > 22 && b.3 > 20 {
                    let t = short(p, &name, b.2 - 6);
                    p.c.middle(b.0, b.1 + b.3 / 2 + if tall && wide { 17 } else { 0 }, b.2, &t, if me { TOP } else { quiet });
                }
            }
            p.touch(goal, id, PANES + k);
        }
        // the lines lie over them, so that they can be taken
        let lines = tree.as_ref().filter(|_| on).map_or(vec![], |t| t.lines(all, c.gap as i32, vec![]));
        for (k, (way, across, r)) in lines.iter().enumerate() {
            let part = tree.as_ref().and_then(|t| t.clone().part_at(way).copied()).unwrap_or(0.5);
            let (ra, rb) = halves(*across, part, *r, c.gap as i32);
            let (a, b) = (self.to(ra), self.to(rb));
            let l = if *across { ((a.0 + a.2 + b.0) / 2 - 3, a.1, 6, a.3) } else { (a.0, (a.1 + a.3 + b.1) / 2 - 3, a.2, 6) };
            let hot = p.over(id, LINES + k) || d.drags(id, LINES + k);
            // a small grip, which gets longer under the hand
            let g = if hot { 26 } else { 12 };
            let g = g.min(if *across { l.3 } else { l.2 } - 4).max(4);
            let r = if *across { (l.0 + 1, l.1 + (l.3 - g) / 2, 4, g) } else { (l.0 + (l.2 - g) / 2, l.1 + 1, g, 4) };
            p.c.rect(r.0, r.1, r.2, r.3, if hot { TOP } else { ink });
            p.touch(l, id, LINES + k);
        }
        if let (Some(t), true, true) = (&with, calm, beat || !d.lively()) {
            if let Some((_, r)) = t.places(all, c.gap as i32).into_iter().find(|p| p.0 == NEXT) {
                let r = self.to(r);
                p.c.shade(r.0 + 3, r.1 + 3, r.2 - 6, r.3 - 6, SEL, 0.12);
                for q in 0..2 {
                    dashes(p, (r.0 + 2 + q, r.1 + 2 + q, r.2 - 4 - 2 * q, r.3 - 4 - 2 * q), SEL);
                }
            }
        }
        if let Some((i, at)) = self.hold {
            if let Some((_, _, r)) = self.target(at, i, &c.drop) {
                p.c.shade(r.0 + 1, r.1 + 1, r.2 - 2, r.3 - 2, SEL, 0.4);
                p.c.frame(r.0 + 1, r.1 + 1, r.2 - 2, r.3 - 2, TOP);
            }
            p.c.field(at.0 - 22, at.1 - 8, 44, 17, SEL, TOP, p.round);
            let t = short(p, &d.called(i).map_or(String::new(), |c| c.0), 38);
            p.c.middle(at.0 - 22, at.1 - 4, 44, &t, GROUND);
        }
        *self.panes.borrow_mut() = panes;
        *self.lines.borrow_mut() = lines;
        // what can be done with the chosen one
        let mut yy = y + ph + 17;
        if on && real.len() > 1 {
            let mut tx = x + 8;
            for (k, name) in ["Turn", "Make even", "Only this", "Let it float"].iter().enumerate() {
                tool(p, id, TURN + k, tx, yy, name, false);
                tx += p.c.wide(name) + 13;
            }
        } else {
            p.c.text(x + 8, yy + 4, "Pull the lines, carry the windows", quiet);
        }
        yy += 20;
        // the ways, as signs
        p.c.text(x + 8, yy, "Arrangement", quiet);
        yy += 11;
        let step = (lw - 16) / 6;
        for (k, (v, name)) in WAY.iter().enumerate() {
            let (bx, bw) = (x + 8 + k as i32 * step, step - 4);
            let (now, over) = (*v == c.way, p.over(id, WAYS + k));
            let down = (p.push(id, WAYS + k) * 2.) as i32 - (over && !now && d.lively()) as i32;
            p.c.field(bx, yy + down, bw, 26, if now { SEL } else { GROUND }, if now || over { TOP } else { line }, p.round);
            let t = if *v == "split" { Node::read("h40(a,v60(h50(a,a),a))", &mut |_| 1) } else { Node::laid(v, &[1, 2, 3, 4, 5][..if *v == "grid" { 4 } else if *v == "columns" || *v == "rows" { 3 } else { 4 }], 0.6) };
            if let Some(t) = t {
                sign(p, &t, (bx + 5, yy + 5 + down, bw - 9, 17), if now { GROUND } else if over { TOP } else { ink });
            }
            p.touch((bx, yy, bw, 28), id, WAYS + k);
            if over || now && !(0..6).any(|j| p.over(id, WAYS + j)) {
                p.c.right(x + lw - 10, yy - 11, name, TOP);
            }
        }
        yy += 34;
        // one's own
        p.c.text(x + 8, yy, "Saved", quiet);
        yy += 11;
        let saved = self.saved.borrow();
        let fits = ((lw - 16) / step - 1).max(1) as usize;
        for (k, (name, t)) in saved.iter().take(fits).enumerate() {
            let (bx, bw) = (x + 8 + k as i32 * step, step - 4);
            let over = p.over(id, SAVED + k) || p.over(id, AWAY + k);
            let down = (p.push(id, SAVED + k) * 2.) as i32 - (over && d.lively()) as i32;
            p.c.field(bx, yy + down, bw, 26, GROUND, if over { TOP } else { line }, p.round);
            if let Some(t) = Node::read(t, &mut |_| 1) {
                sign(p, &t, (bx + 5, yy + 5 + down, bw - 9, 17), if over { TOP } else { ink });
            }
            p.touch((bx, yy, bw, 28), id, SAVED + k);
            if over {
                let t = short(p, name, lw - 90);
                p.c.right(x + lw - 10, yy - 11, &t, TOP);
                p.c.rect(bx + bw - 9, yy - 3, 9, 9, SEL);
                p.c.text(bx + bw - 7, yy - 2, "x", GROUND);
                p.touch((bx + bw - 10, yy - 4, 11, 11), id, AWAY + k);
            }
        }
        match &self.naming {
            Some(n) => entry(p, (x + 8, yy + 5, lw - 16), n, "Its name, then Enter", front),
            None if on && !real.is_empty() => {
                let bx = x + 8 + saved.len().min(fits) as i32 * step;
                tool(p, id, TURN + 9, bx, yy + 6, if saved.is_empty() { "Save these windows" } else { "Save" }, false);
            }
            None => {}
        }
        // everything else at the right
        let (rx, rw) = (x + lw + 8, w - lw - 16);
        p.c.rect(x + lw, y, 1, h, line);
        let mut ry = y + 7;
        p.c.text(rx, ry + 4, "Tiles", TOP);
        tool(p, id, TURN + 8, rx + rw - 30, ry, if on { "On" } else { "Off" }, on);
        ry += 21;
        // a cross: where the next one goes
        let (bx, by, side) = (rx, ry, 15);
        let spots = [("left", 0, 1), ("auto", 1, 1), ("right", 2, 1), ("above", 1, 0), ("below", 1, 2)];
        for (k, (v, i, j)) in spots.iter().enumerate() {
            let (now, over) = (c.next == *v, p.over(id, SPOTS + k));
            let down = p.push(id, SPOTS + k).round() as i32;
            p.c.field(bx + i * side + down, by + j * side + down, side - 1, side - 1, if now { SEL } else { soft }, if now || over { TOP } else { line }, p.round);
            let (cx, cy, i2) = (bx + i * side + 7 + down, by + j * side + 7 + down, if now { GROUND } else if over { TOP } else { ink });
            match *v {
                "auto" => p.c.rect(cx - 2, cy - 2, 4, 4, i2),
                _ => {
                    for a in 0..3 {
                        let r = match *v { "left" => (cx - 2 + a, cy - a, 1, 2 * a), "right" => (cx + 1 - a, cy - a, 1, 2 * a), "above" => (cx - a, cy - 2 + a, 2 * a, 1), _ => (cx - a, cy + 1 - a, 2 * a, 1) };
                        p.c.rect(r.0, r.1, r.2.max(1), r.3.max(1), i2);
                    }
                }
            }
            p.touch((bx + i * side, by + j * side, side, side), id, SPOTS + k);
        }
        let (name, text) = match c.next.as_str() {
            "left" => ("At the left", "of it"),
            "right" => ("At the right", "of it"),
            "above" => ("Above", "it"),
            "below" => ("Below", "it"),
            _ => ("By itself", "the longer side is split"),
        };
        p.c.text(rx + 52, ry + 4, "The next window goes", quiet);
        p.c.text(rx + 52, ry + 17, name, TOP);
        let t = short(p, text, rw - 54);
        p.c.text(rx + 52, ry + 29, &t, quiet);
        ry += 53;
        let bar = |p: &mut Pen, k: usize, ry: i32| {
            let (path, name, low, high) = BAR[k];
            let v = match path { "tiles.share" => c.share, "tiles.gap" => c.gap, "tiles.edge" => c.edge, "tiles.alone" => c.alone, _ => c.most };
            p.c.text(rx, ry + 2, name, quiet);
            let (bx, bw) = (rx + 92, rw - 92 - 30);
            self.bars.borrow_mut().insert(k, (bx, bw));
            let hot = p.over(id, BARS + k) || d.drags(id, BARS + k);
            let to = ((v - low) * (bw - 1) as i64 / (high - low).max(1)) as i32;
            p.c.field(bx, ry + 2, bw, 7, soft, line, p.round);
            p.c.rect(bx + 1, ry + 3, to.max(1), 5, ink);
            let g = hot as i32;
            p.c.field(bx + to - 2 - g, ry - g, 5 + 2 * g, 11 + 2 * g, TOP, TOP, p.round);
            let t = match (path, v) {
                ("tiles.most", 0) => "any".into(),
                ("tiles.share" | "tiles.alone", v) => format!("{v}%"),
                (_, v) => v.to_string(),
            };
            p.c.right(rx + rw, ry + 2, &t, TOP);
            p.touch((bx - 4, ry - 3, bw + 8, 16), id, BARS + k);
        };
        bar(p, 0, ry);
        ry += 17;
        for (k, (path, name, all)) in PICK.iter().enumerate() {
            p.c.text(rx, ry, name, quiet);
            let now = match *path { "tiles.beside" => c.beside.clone(), "tiles.front" => c.front.to_string(), "tiles.close" => c.close.clone(), _ => c.drop.clone() };
            ry += 9 + chips(p, id, PICKS + k * 10, (rx, ry + 9, rw), all, &now) + 3;
        }
        for k in 1..BAR.len() {
            bar(p, k, ry + 3);
            ry += 15;
        }
    }
    fn key(&mut self, c: Code, m: u8) -> Reply {
        if let Some(n) = &mut self.naming {
            match c {
                Code::Esc => self.naming = None,
                Code::Enter => return self.save(),
                Code::Back => _ = n.pop(),
                Code::Char(c) if m & !SHIFT == 0 && n.len() < 24 && !c.is_control() => n.push(c),
                _ => {}
            }
            return None;
        }
        let at = self.at.get();
        let by = |id: u64, s: Side| -> Reply { Some(Say::Do(Box::new(move |d| d.nudge(id, s)))) };
        let side = match c {
            Code::Left => Side::Left,
            Code::Right => Side::Right,
            Code::Up => Side::Above,
            Code::Down => Side::Below,
            Code::Tab => {
                let ids = self.tree.borrow().as_ref().map_or(vec![], |t| t.ids());
                let n = ids.iter().position(|i| *i == at).map_or(0, |n| n + 1);
                self.at.set(ids.get(n % ids.len().max(1)).copied().unwrap_or(0));
                return None;
            }
            Code::Char('t') => return self.click(TURN, (0, 0), false),
            Code::Char('e') => return self.click(TURN + 1, (0, 0), false),
            Code::Char('s') => return self.click(TURN + 9, (0, 0), false),
            Code::Char('o') | Code::Char(' ') => return self.click(TURN + 8, (0, 0), false),
            Code::Char(c @ '1'..='6') => return self.click(WAYS + c as usize - '1' as usize, (0, 0), false),
            _ => return None,
        };
        if m & SHIFT != 0 {
            return by(at, side);
        }
        if let Some(to) = self.tree.borrow().as_ref().and_then(|t| next_to(&t.places(self.screen.get(), 0), at, side)) {
            self.at.set(to);
        }
        None
    }
    fn click(&mut self, n: usize, at: (i32, i32), twice: bool) -> Reply {
        self.hit = Some(Instant::now());
        let me = self.at.get();
        match n {
            LINES..PANES => self.drag(n, at, false),
            PANES..WAYS => {
                let (id, _) = *self.panes.borrow().get(n - PANES)?;
                self.at.set(id);
                if twice { Some(Say::Do(Box::new(move |d| d.raise(id)))) } else { None }
            }
            WAYS..SAVED => {
                cue(Cue::Drop);
                let v = WAY.get(n - WAYS)?.0;
                Some(Say::Do(Box::new(move |d| d.lay_all(v))))
            }
            SAVED..AWAY => {
                let name = self.saved.borrow().get(n - SAVED)?.0.clone();
                Some(Say::Do(Box::new(move |d| d.wear_layout(&name))))
            }
            AWAY..PICKS => {
                let name = self.saved.borrow().get(n - AWAY)?.0.clone();
                cue(Cue::Paper);
                Some(Say::Do(Box::new(move |d| d.store.put("tiles.layouts", &name, None))))
            }
            PICKS..BARS => {
                let (path, _, all) = PICK.get((n - PICKS) / 10)?;
                let v = all.get((n - PICKS) % 10)?.0;
                cue(Cue::On);
                set(path, if *path == "tiles.front" { (v == "true").into() } else { v.into() })
            }
            BARS..TURN => self.pull(n - BARS, at.0),
            SPOTS.. => {
                cue(Cue::On);
                set("tiles.next", (*["left", "auto", "right", "above", "below"].get(n - SPOTS)?).into())
            }
            _ => match n - TURN {
                0 => Some(Say::Do(Box::new(move |d| d.reshape(|t| t.turn(me))))),
                1 => Some(Say::Do(Box::new(move |d| d.reshape(|t| t.even())))),
                2 => Some(Say::Do(Box::new(move |d| {
                    d.raise(me);
                    d.command("focus");
                }))),
                3 => Some(Say::Do(Box::new(move |d| d.loosen(me)))),
                8 => Some(Say::Do(Box::new(|d| d.command("tiles")))),
                _ => {
                    self.naming = Some(String::new());
                    None
                }
            },
        }
    }
    fn drag(&mut self, n: usize, at: (i32, i32), done: bool) -> Reply {
        match n {
            LINES..PANES => {
                let (way, across, r) = self.lines.borrow().get(n - LINES)?.clone();
                let r = self.to(r);
                let part = if across { (at.0 - r.0) as f32 / r.2.max(1) as f32 } else { (at.1 - r.1) as f32 / r.3.max(1) as f32 };
                // it likes the middle and the thirds
                let part = [1. / 3., 0.5, 2. / 3.].into_iter().find(|v| (part - v).abs() < 0.015).unwrap_or(part);
                Some(Say::Do(Box::new(move |d| d.reshape(|t| t.pull(&way, part)))))
            }
            PANES..WAYS => {
                let (id, r) = *self.panes.borrow().get(n - PANES)?;
                if self.hold.is_none() && (done || inside((r.0 + 4, r.1 + 4, r.2 - 8, r.3 - 8), at) && self.hit.is_some_and(|h| h.elapsed().as_millis() < 120)) || id == FREE {
                    return None;
                }
                self.hold = Some((id, at));
                if !done {
                    return None;
                }
                self.hold = None;
                let panes = self.panes.borrow().iter().find(|(i, r)| *i != id && inside(*r, at)).copied();
                let (to, r) = panes?;
                cue(Cue::Drop);
                Some(Say::Do(Box::new(move |d| {
                    let side = edge_at(r, at).filter(|_| d.store.config.tiles.drop == "edges");
                    d.carry(id, to, side);
                })))
            }
            BARS..TURN => self.pull(n - BARS, at.0),
            _ => None,
        }
    }
    fn since(&self) -> Option<Instant> {
        self.from.borrow().2.max(self.hit)
    }
    fn loops(&self) -> bool {
        true
    }
    fn least(&self) -> (i32, i32) {
        (460, 302)
    }
}
fn glide(a: R, b: R, t: f32) -> R {
    let f = |a: i32, b: i32| a + ((b - a) as f32 * out(t)).round() as i32;
    (f(a.0, b.0), f(a.1, b.1), f(a.2, b.2), f(a.3, b.3))
}
fn dashes(p: &mut Pen, (x, y, w, h): R, l: u8) {
    for i in (0..w - 2).step_by(6) {
        p.c.rect(x + i, y, 3, 1, l);
        p.c.rect(x + i, y + h - 1, 3, 1, l);
    }
    for j in (0..h - 2).step_by(6) {
        p.c.rect(x, y + j, 1, 3, l);
        p.c.rect(x + w - 1, y + j, 1, 3, l);
    }
}
/// The nearest one on that side.
pub fn next_to(all: &[(u64, R)], id: u64, side: Side) -> Option<u64> {
    let me = all.iter().find(|p| p.0 == id)?.1;
    let mid = |r: R| (2 * r.0 + r.2, 2 * r.1 + r.3);
    all.iter()
        .filter(|(i, r)| {
            *i != id && *i != FREE && match side {
                Side::Left => r.0 + r.2 <= me.0,
                Side::Right => r.0 >= me.0 + me.2,
                Side::Above => r.1 + r.3 <= me.1,
                Side::Below => r.1 >= me.1 + me.3,
            }
        })
        .min_by_key(|(_, r)| {
            let (a, b) = (mid(me), mid(*r));
            if side.across() { ((a.0 - b.0).abs(), (a.1 - b.1).abs()) } else { ((a.1 - b.1).abs(), (a.0 - b.0).abs()) }
        })
        .map(|p| p.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    const ALL: R = (0, 2, 200, 50);
    fn c() -> Tiles {
        crate::config::Config::default().tiles
    }
    fn grow(n: u64, c: &Tiles) -> Node {
        (1..=n).fold(None, |t, i| tend(t, &(1..=i).collect::<Vec<_>>(), None, c, ALL, (8, 16))).unwrap()
    }
    #[test]
    fn splits_like_tmux() {
        let t = grow(3, &c());
        // the longer side first, then the one that had the keys
        assert_eq!(t.write(&|i| i.to_string()), "h50(1,v50(2,3))");
        assert_eq!(t.places(ALL, 0), [(1, (0, 2, 100, 50)), (2, (100, 2, 100, 25)), (3, (100, 27, 100, 25))]);
        let below = grow(3, &Tiles { next: "below".into(), share: 30, ..c() });
        assert_eq!(below.write(&|i| i.to_string()), "v70(1,v70(2,3))");
        let screen = grow(3, &Tiles { beside: "screen".into(), next: "left".into(), ..c() });
        assert_eq!(screen.write(&|i| i.to_string()), "h50(3,h50(2,1))");
    }
    #[test]
    fn closing() {
        let t = grow(3, &c());
        let end = |close: &str| tend(Some(t.clone()), &[2, 3], None, &Tiles { close: close.into(), ..c() }, ALL, (8, 16)).unwrap().write(&|i| i.to_string());
        assert_eq!((end("neighbor"), end("keep")), ("v50(2,3)".into(), "h50(0,v50(2,3))".into()));
        // the next one takes the free place
        let kept = tend(Some(t.clone()), &[2, 3], None, &Tiles { close: "keep".into(), ..c() }, ALL, (8, 16));
        assert_eq!(tend(kept, &[2, 3, 9], None, &c(), ALL, (8, 16)).unwrap().ids(), [9, 2, 3]);
        assert_eq!(tend(Some(t), &[], None, &c(), ALL, (8, 16)), None);
    }
    #[test]
    fn nothing_is_lost() {
        for (way, _) in WAY {
            for n in 1..9 {
                let c = Tiles { way: way.into(), ..c() };
                let mut t = grow(n, &c);
                let mut ids = t.ids();
                ids.sort();
                assert_eq!(ids, (1..=n).collect::<Vec<_>>(), "{way}");
                let room = |t: &Node| t.places(ALL, 0).iter().map(|p| p.1.2 * p.1.3).sum::<i32>();
                assert_eq!(room(&t), 200 * 50, "{way} {n}");
                t.even();
                assert_eq!(room(&t), 200 * 50);
                let w = t.write(&|i| i.to_string());
                assert_eq!(Node::read(&w, &mut |i| i.parse().unwrap()).unwrap().ids(), t.ids());
            }
        }
        for bad in ["", "h50(", "h50(a", "h50(a,b", "h50(a,b)c", "(a,b)", "h(,)"] {
            assert_eq!(Node::read(bad, &mut |_| 1), None, "{bad}");
        }
    }
    #[test]
    fn lines_and_neighbours() {
        let mut t = grow(3, &c());
        assert_eq!(t.line_at(3, Side::Above), Some(vec![true]));
        assert_eq!(t.line_at(3, Side::Left), Some(vec![]));
        assert_eq!((t.line_at(3, Side::Right), t.line_at(1, Side::Above)), (None, None));
        let p = t.places(ALL, 0);
        assert_eq!((next_to(&p, 1, Side::Right), next_to(&p, 2, Side::Below), next_to(&p, 3, Side::Left), next_to(&p, 1, Side::Left)), (Some(2), Some(3), Some(1), None));
        t.pull(&[], 0.3);
        t.turn(3);
        t.swap(1, 3);
        assert_eq!(t.write(&|i| i.to_string()), "h30(3,h50(2,1))");
        t.even();
        assert_eq!(t.places(ALL, 1).iter().map(|p| p.1.2).collect::<Vec<_>>(), [66, 65, 65]);
    }
}
