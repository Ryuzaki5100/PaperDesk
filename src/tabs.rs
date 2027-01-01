//! The tabs of a web window, after the manner of Zen: they stand beside the page, in spaces; some are pinned, some
//! are always there as small tiles, and those nobody looks at go to sleep. Only the one in front draws.

use crate::{
    config,
    draw::{short, Pen},
    motion::{self, out, R},
    theme::*,
    web::Page,
};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::atomic::{AtomicU64, Ordering::Relaxed}, time::Instant};

pub const NEW: usize = 900;
pub const CLOSE: usize = 1000;
pub const SPACE: usize = 2000;
pub const MORE: usize = 2999;
pub const SIDE: usize = 3000;
pub const HIT: usize = 3100;

pub struct Tab {
    id: u64,
    pub title: String,
    pub url: String,
    /// 0 an ordinary one, 1 pinned, 2 one of the tiles on top, which are in every space
    pub kind: u8,
    pub space: usize,
    /// it was given this name by hand
    pub named: bool,
    /// it is awake, and not the one in front
    pub page: Option<Box<Page>>,
    pub used: Instant,
    born: Instant,
}
impl Tab {
    pub fn new(url: &str, title: &str, kind: u8, space: usize) -> Tab {
        static N: AtomicU64 = AtomicU64::new(1);
        Tab { id: N.fetch_add(1, Relaxed), title: title.into(), url: url.into(), kind, space, named: false, page: None, used: Instant::now(), born: Instant::now() }
    }
    pub fn called(&self) -> String {
        let t = self.title.trim();
        if !t.is_empty() && t != "Web" {
            t.into()
        } else if self.url.is_empty() {
            "New tab".into()
        } else {
            host(&self.url).into()
        }
    }
}
pub struct Rack {
    pub all: Vec<Tab>,
    pub at: usize,
    pub space: usize,
    pub spaces: Vec<String>,
    /// closed ones, to be brought back
    pub gone: Vec<(String, String)>,
    /// the one whose menu is open: a tab, or a space
    pub aim: Option<usize>,
    /// a new name is being written: of a space, or of a tab
    pub naming: Option<(usize, String)>,
    /// these are kept for the next time
    pub keeps: bool,
    /// the bar looks out, while the hand is there
    pub peek: bool,
    /// what is chosen under the address
    pub pick: Option<usize>,
    /// the page gets so much less
    pub side: i32,
    pub right: bool,
}
pub struct Hit {
    pub tab: Option<usize>,
    pub url: String,
    pub title: String,
}
fn host(u: &str) -> &str {
    u.split("//").nth(1).unwrap_or(u).split(['/', '?']).next().unwrap_or("").trim_start_matches("www.")
}
fn file() -> PathBuf {
    crate::files::home_data().join("web.json")
}

impl Rack {
    pub fn new(url: &str) -> Rack {
        Rack { all: vec![Tab::new(url, "", 0, 0)], at: 0, space: 0, spaces: vec!["Home".into()], gone: vec![], aim: None, naming: None, keeps: false, peek: false, pick: None, side: 0, right: false }
    }
    /// Those of last time; the one in front first. `all`: the ordinary ones as well.
    pub fn kept(start: &str, all: bool) -> Rack {
        let v: Value = std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        Self::read(&v, start, all)
    }
    fn read(v: &Value, start: &str, all: bool) -> Rack {
        let mut r = Rack::new(start);
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        let spaces: Vec<String> = v["spaces"].as_array().into_iter().flatten().map(text).filter(|t| !t.is_empty()).take(9).collect();
        if !spaces.is_empty() {
            r.spaces = spaces;
        }
        let n = r.spaces.len();
        r.space = (v["space"].as_u64().unwrap_or(0) as usize).min(n - 1);
        let mut front = None;
        let mut tabs = vec![];
        for (k, t) in v["tabs"].as_array().into_iter().flatten().enumerate().take(300) {
            let kind = t["kind"].as_u64().unwrap_or(0).min(2) as u8;
            if text(&t["url"]).is_empty() || kind == 0 && !all {
                continue;
            }
            if v["at"].as_u64() == Some(k as u64) {
                front = Some(tabs.len());
            }
            let mut one = Tab::new(&text(&t["url"]), &text(&t["title"]), kind, (t["space"].as_u64().unwrap_or(0) as usize).min(n - 1));
            one.named = t["named"] == true;
            tabs.push(one);
        }
        match front {
            Some(f) if all => (r.all, r.at) = (tabs, f),
            _ => {
                r.all[0].space = r.space;
                r.all.splice(0..0, tabs);
                r.at = r.all.len() - 1;
            }
        }
        r.keeps = true;
        r
    }
    fn written(&self) -> Value {
        let all: Vec<&Tab> = self.all.iter().filter(|t| !t.url.is_empty()).collect();
        let at = all.iter().position(|t| t.id == self.all[self.at].id);
        json!({"spaces": self.spaces, "space": self.space, "at": at, "tabs": all.iter().map(|t| json!({"url": t.url, "title": t.title, "kind": t.kind, "space": t.space, "named": t.named})).collect::<Vec<_>>()})
    }
    pub fn save(&self) {
        if self.keeps {
            crate::kit::keep(&file(), self.written().to_string().as_bytes());
        }
    }
    /// What the page in front is called now.
    pub fn learn(&mut self, p: &Page) -> bool {
        let t = &mut self.all[self.at];
        if t.url == p.url && (t.named || t.title == p.title) {
            return false;
        }
        t.url = p.url.clone();
        if !t.named {
            t.title = p.title.clone();
        }
        true
    }
    /// As they stand there: the tiles, the pinned ones, the others.
    pub fn shown(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.all.len()).filter(|i| self.all[*i].kind == 2 || self.all[*i].space == self.space).collect();
        v.sort_by_key(|i| 2 - self.all[*i].kind);
        v
    }
    pub fn beside(&self, by: i32) -> usize {
        let v = self.shown();
        let k = v.iter().position(|i| *i == self.at).unwrap_or(0) as i32;
        v.get((k + by).rem_euclid(v.len().max(1) as i32) as usize).copied().unwrap_or(self.at)
    }
    /// A new one, asleep; where it is now.
    pub fn insert(&mut self, t: Tab, beside: bool) -> usize {
        let n = if beside && self.all[self.at].kind == 0 { self.at + 1 } else { self.all.len() };
        self.all.insert(n, t);
        self.at += (n <= self.at) as usize;
        n
    }
    pub fn remove(&mut self, n: usize) -> Tab {
        let t = self.all.remove(n);
        self.at -= (n < self.at) as usize;
        self.at = self.at.min(self.all.len().saturating_sub(1));
        t
    }
    /// It takes the place of another one, and becomes what that is.
    pub fn carry(&mut self, n: usize, to: usize) {
        if n == to || n.max(to) >= self.all.len() {
            return;
        }
        let front = self.all[self.at].id;
        let (kind, mut t) = (self.all[to].kind, self.all.remove(n));
        t.kind = kind;
        self.all.insert(to, t);
        self.at = self.all.iter().position(|t| t.id == front).unwrap_or(0);
    }
    /// What fits to what is being written: open ones first.
    pub fn hits(&self, t: &str, visited: &[(String, String)]) -> Vec<Hit> {
        let words: Vec<String> = t.to_lowercase().split_whitespace().map(String::from).collect();
        let fits = |u: &str, n: &str| { let l = format!("{u} {n}").to_lowercase(); words.iter().all(|w| l.contains(w)) };
        let mut v: Vec<Hit> = vec![];
        if !words.is_empty() {
            v.extend(self.all.iter().enumerate().filter(|(i, t)| *i != self.at && fits(&t.url, &t.title)).take(3).map(|(i, t)| Hit { tab: Some(i), url: t.url.clone(), title: t.called() }));
        }
        for (u, n) in visited.iter().rev().filter(|(u, n)| fits(u, n)) {
            if v.len() >= 6 {
                break;
            }
            if !v.iter().any(|h| h.url == *u) {
                v.push(Hit { tab: None, url: u.clone(), title: n.clone() });
            }
        }
        v
    }
    pub fn awake(&mut self) -> impl Iterator<Item = &mut Page> {
        self.all.iter_mut().filter_map(|t| t.page.as_deref_mut())
    }
    /// How wide the bar is, and whether the page makes room for it.
    pub fn fit(&mut self, c: &config::Web) {
        self.right = c.tabs_at == "right";
        self.side = if c.tabs == "side" { c.tabs_wide.clamp(60, 200) as i32 } else { 0 };
        if c.tabs == "side" {
            self.peek = false;
        }
    }
}

/// The bar with the tabs. `r` is the page with the room for it; what it says is what is left of it.
pub fn bar(p: &mut Pen, id: u64, k: &Rack, front: &Page, r: R, wide: i32, over_page: bool) {
    let (soft, ink, quiet, line) = (p.soft(), p.ink(), p.quiet(), p.line());
    let (_, y, _, h) = r;
    let x = if k.right { r.0 + r.2 - wide } else { r.0 };
    if over_page {
        p.bare((x, y, wide, h));
    }
    p.c.rect(x, y, wide, h, p.ground());
    p.c.rect(if k.right { x } else { x + wide - 1 }, y, 1, h, line);
    p.touch_leaf((x, y, wide, h), id, MORE - 1);
    let shown = k.shown();
    let letter = |t: &Tab| host(&t.url).chars().chain(t.title.chars()).find(|c| c.is_alphanumeric()).unwrap_or('+').to_uppercase().to_string();
    let bottom = y + h - 18;
    // the tiles
    let (mut tx, mut ty) = (x + 5, y + 5);
    let tiles = shown.iter().filter(|i| k.all[**i].kind == 2).count() as i32;
    let across = ((wide - 8) / 22).max(1);
    for (n, i) in shown.iter().filter(|i| k.all[**i].kind == 2).enumerate() {
        let t = &k.all[*i];
        (tx, ty) = (x + 5 + n as i32 % across * 22, y + 5 + n as i32 / across * 22);
        if ty + 20 > bottom {
            break;
        }
        let here = *i == k.at;
        let gx = p.glide((id, t.id, "x"), tx as f32, 160.).round() as i32;
        let up = (p.leaf_push(id, *i) * 2.) as i32;
        let (fill, edge) = if here { (SEL, SEL) } else if p.leaf(id, *i) { (soft, ink) } else { (soft, line) };
        p.c.field(gx, ty + up, 20, 20, fill, edge, p.round);
        p.c.text_k(gx + 5, ty + 3 + up, &letter(t), if here { GROUND } else { TOP }, 2);
        if here || t.page.is_some() {
            p.c.rect(gx + 7, ty + 21, 6, 1, if here { SEL } else { quiet });
        }
        p.touch_leaf((tx, ty, 21, 22), id, *i);
    }
    let mut at = if tiles > 0 { ty + 27 } else { y + 5 };
    // the space's name
    let name = match &k.naming {
        Some((n, t)) if *n == SPACE + k.space => format!("{t}_"),
        _ => k.spaces.get(k.space).cloned().unwrap_or_default(),
    };
    let name = short(p, &name, wide - 16);
    p.c.text(x + 7, at, &name, quiet);
    at += 12;
    let rows: Vec<usize> = shown.into_iter().filter(|i| k.all[*i].kind < 2).collect();
    let fit = ((bottom - at - 20) / 15).max(1) as usize;
    let here = rows.iter().position(|i| *i == k.at).unwrap_or(0);
    let first = (here + 1).saturating_sub(fit);
    if let Some(n) = rows.iter().position(|i| *i == k.at) {
        let gap = if k.all[k.at].kind == 0 && rows.iter().any(|i| k.all[*i].kind == 1) { 5 } else { 0 };
        p.slab((id, "tab"), (x + 4, at + (n - first) as i32 * 15 + gap, wide - 9, 14), if p.paper { LIFT } else { DEEP }, ink);
    }
    let mut was = 1;
    for i in rows.iter().skip(first).take(fit) {
        let t = &k.all[*i];
        if t.kind == 0 && was == 1 && rows.iter().any(|i| k.all[*i].kind == 1) {
            p.c.rect(x + 8, at + 2, wide - 17, 1, line);
            at += 5;
        }
        was = t.kind;
        let on = *i == k.at;
        let come = if p.d.lively() { 1. - out(motion::part(t.born, 180.)) } else { 0. };
        let gy = p.glide((id, t.id, "y"), at as f32, 140.).round() as i32;
        let gx = x + 4 + if p.held_leaf(id, *i) { 3 } else { 0 } - (come * 14.) as i32 * if k.right { -1 } else { 1 };
        let gx = gx.max(x);
        let over = p.leaf(id, *i) || p.leaf(id, CLOSE + i);
        if !on && over {
            p.c.field(x + 4, gy, wide - 9, 14, soft, soft, p.round);
        }
        // its sign: the first letter of where it is
        let asleep = !on && t.page.is_none();
        p.c.field(gx + 2, gy + 2, 10, 10, if on { SEL } else if asleep { p.ground() } else { soft }, if on { SEL } else { line }, false);
        let busy = if on { front.busy } else { t.page.as_ref().is_some_and(|p| p.busy) };
        if busy {
            let s = (p.d.begun.elapsed().as_millis() / 110 % 8) as usize;
            let (dx, dy) = [(0, -3), (2, -2), (3, 0), (2, 2), (0, 3), (-2, 2), (-3, 0), (-2, -2)][s];
            p.c.rect(gx + 6 + dx, gy + 6 + dy, 2, 2, if on { GROUND } else { TOP });
        } else {
            p.c.text(gx + 4, gy + 3, &letter(t), if on { GROUND } else if asleep { quiet } else { TOP });
        }
        let sings = if on { front.sings } else { t.page.as_ref().is_some_and(|p| p.sings) };
        let text = match &k.naming {
            Some((n, t)) if n == i => format!("{t}_"),
            _ => t.called(),
        };
        let room = wide - 34 - if sings { 9 } else { 0 };
        let text = short(p, &text, room + if over { 0 } else { 8 });
        p.c.text(gx + 16, gy + 3, &text, if on { TOP } else if asleep { quiet } else { ink });
        if sings {
            let b = p.d.begun.elapsed().as_millis() / 130;
            for s in 0..3 {
                let up = [2, 5, 3, 6, 4][((b + s * 2) % 5) as usize];
                p.c.rect(x + wide - 26 + s as i32 * 2, gy + 10 - up, 1, up, TOP);
            }
        }
        p.touch_leaf((x, at, wide - 1, 15), id, *i);
        if over {
            let cx = x + wide - 15;
            let c = if p.leaf(id, CLOSE + i) { TOP } else { quiet };
            for d in 0..5 {
                p.c.rect(cx + d, gy + 5 + d, 1, 1, c);
                p.c.rect(cx + 4 - d, gy + 5 + d, 1, 1, c);
            }
            p.touch_leaf((cx - 3, at, 12, 15), id, CLOSE + i);
        }
        at += 15;
    }
    // a new one
    if at + 15 <= bottom {
        if p.leaf(id, NEW) {
            p.c.field(x + 4, at, wide - 9, 14, soft, soft, p.round);
        }
        let c = if p.leaf(id, NEW) { TOP } else { quiet };
        let up = (p.leaf_push(id, NEW) * 2.) as i32;
        p.c.rect(x + 8, at + 6 + up, 7, 1, c);
        p.c.rect(x + 11, at + 3 + up, 1, 7, c);
        p.c.text(x + 20, at + 3 + up, "New tab", c);
        p.touch_leaf((x, at, wide - 1, 15), id, NEW);
    }
    // the spaces
    p.c.rect(x + 5, bottom, wide - 11, 1, line);
    let sx = p.glide((id, "space"), (x + 6 + k.space as i32 * 13) as f32, 160.).round() as i32;
    p.c.field(sx, bottom + 4, 12, 11, SEL, SEL, p.round);
    for (n, s) in k.spaces.iter().enumerate() {
        let bx = x + 6 + n as i32 * 13;
        let l = s.chars().next().unwrap_or('.').to_uppercase().to_string();
        p.c.text(bx + 4, bottom + 6, &l, if n == k.space { GROUND } else if p.leaf(id, SPACE + n) { TOP } else { quiet });
        p.touch_leaf((bx, bottom + 1, 13, 17), id, SPACE + n);
    }
    let bx = x + 6 + k.spaces.len() as i32 * 13;
    if k.spaces.len() < 9 && bx + 12 < x + wide {
        p.c.text(bx + 4, bottom + 6, "+", if p.leaf(id, MORE) { TOP } else { quiet });
        p.touch_leaf((bx, bottom + 1, 13, 17), id, MORE);
    }
}
/// What fits to what is being written, under the address.
pub fn hits(p: &mut Pen, id: u64, k: &Rack, typed: &str, (x, y, w): (i32, i32, i32)) {
    let all = k.hits(typed, &p.d.visited);
    if all.is_empty() {
        return;
    }
    let (soft, quiet, line) = (p.soft(), p.quiet(), p.line());
    let h = all.len() as i32 * 15 + 6;
    p.bare((x, y, w, h));
    p.c.field(x, y, w, h, p.ground(), line, p.round);
    if let Some(n) = k.pick.filter(|n| *n < all.len()) {
        p.slab((id, "hit"), (x + 3, y + 3 + n as i32 * 15, w - 6, 14), SEL, SEL);
    }
    for (n, t) in all.iter().enumerate() {
        let (ry, on) = (y + 3 + n as i32 * 15, k.pick == Some(n));
        if !on && p.leaf(id, HIT + n) {
            p.c.field(x + 3, ry, w - 6, 14, soft, soft, p.round);
        }
        let end = if t.tab.is_some() { "open" } else { "" };
        let title = short(p, if t.title.is_empty() { host(&t.url) } else { &t.title }, w * 3 / 5);
        let next = x + 10 + title.chars().count() as i32 * 6 + 8;
        p.c.text(x + 8, ry + 3, &title, if on { GROUND } else { TOP });
        let at = short(p, host(&t.url), x + w - 40 - next);
        p.c.text(next, ry + 3, &at, if on { GROUND } else { quiet });
        p.c.right(x + w - 8, ry + 3, end, if on { GROUND } else { quiet });
        p.touch_leaf((x, ry, w, 15), id, HIT + n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rack() -> Rack {
        let mut r = Rack::new("https://a.de/");
        for (u, k, s) in [("https://b.de/", 2, 0), ("https://c.de/", 1, 0), ("https://d.de/", 0, 0), ("https://e.de/", 0, 1)] {
            r.all.push(Tab::new(u, u, k, s));
        }
        r.spaces.push("Work".into());
        r
    }
    #[test]
    fn their_order() {
        let mut r = rack();
        assert_eq!(r.shown(), [1, 2, 0, 3]);
        assert_eq!((r.beside(1), r.beside(-1), r.beside(2)), (3, 2, 1));
        r.carry(0, 2); // it takes the pinned one's place and is pinned
        assert_eq!((r.at, r.all[r.at].kind, r.all[r.at].url.as_str()), (2, 1, "https://a.de/"));
        r.remove(0);
        assert_eq!(r.all[r.at].url, "https://a.de/");
        let n = r.insert(Tab::new("x", "", 0, 0), true);
        assert_eq!((n, r.all[r.at].url.as_str()), (4, "https://a.de/"));
    }
    #[test]
    fn they_come_back() {
        let mut r = rack();
        r.at = 3;
        let back = Rack::read(&r.written(), "s", true);
        assert_eq!((back.all.len(), back.at, back.spaces.len()), (5, 3, 2));
        let few = Rack::read(&r.written(), "s", false);
        assert_eq!((few.all.len(), few.all[few.at].url.as_str()), (3, "s"));
        for odd in [Value::Null, json!({"tabs": 3, "spaces": [1, ""]}), json!({"tabs": [null, {"url": "u", "space": 99, "kind": 77}], "at": 50, "space": 8})] {
            let r = Rack::read(&odd, "s", true);
            assert!(r.at < r.all.len() && r.space < r.spaces.len());
        }
    }
    #[test]
    fn what_fits() {
        let r = rack();
        let seen = vec![("https://news.de/x".to_string(), "News".to_string()), ("https://d.de/".into(), "D".into())];
        let h = r.hits("d.de", &seen);
        assert_eq!((h.len(), h[0].tab), (1, Some(3)));
        assert_eq!(r.hits("new", &seen)[0].url, "https://news.de/x");
        assert_eq!(r.hits("", &seen).len(), 2);
    }
}
