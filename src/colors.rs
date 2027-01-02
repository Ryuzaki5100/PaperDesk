//! Colors: every theme there is, a field to find any shade in, and themes of one's own. Whatever is chosen is worn at once,
//! and a roller paints the small desktop at the top in it.

use crate::{
    apps::{tell, App, Reply, Say},
    canvas::Photo,
    config::Theme,
    desk::Desk,
    draw::{entry, short, tool, Pen},
    keys::{Code, CTRL, SHIFT},
    kit::Roll,
    motion::{both, R},
    music::slider,
    sound::{cue, Cue},
    theme::*,
};
use std::{
    cell::{Cell, RefCell},
    time::Instant,
};

const ROW: i32 = 15;
const LIST: i32 = 168;
/// What can be hit: from here on the rows of the list, and the seventeen colours.
const ROWS: usize = 1000;
const SLOTS: usize = 100;
/// The leading colour is the last one.
const LEAD: usize = 16;
const NAMES: [&str; 17] = ["Ground", "Raised", "Chosen", "Quiet", "Soft text", "Text", "Bright text", "Brightest", "Red", "Orange", "Yellow", "Green", "Cyan", "Blue", "Violet", "Brown", "Main color"];

struct Line {
    id: String,
    name: String,
    dots: [Rgb; 6],
    /// 0 one colour, 1 one's own, 2 brought along
    kind: u8,
}
type Worn = (Palette, [Rgb; 16]);

pub struct Colors {
    find: String,
    name: Option<String>,
    roll: Roll,
    slot: usize,
    /// hue, strength, brightness, as the hand left them: of grey no hue could be read back
    hsv: Cell<[f32; 3]>,
    of: Cell<Rgb>,
    lines: RefCell<Vec<Line>>,
    /// for what the lines were made
    made: RefCell<Option<(String, usize, bool)>>,
    now: RefCell<String>,
    scheme: Cell<Option<Scheme>>,
    mine: Cell<bool>,
    high: Cell<i32>,
    places: [Cell<R>; 2],
    /// the desktop at the top: as it was, as it is, and since when
    paint: RefCell<Option<(Worn, Worn, Instant)>>,
    sent: Instant,
    hit: Instant,
    show: Cell<bool>,
}
pub fn hsv([r, g, b]: Rgb) -> [f32; 3] {
    let (r, g, b) = (r as f32 / 255., g as f32 / 255., b as f32 / 255.);
    let (top, low) = (r.max(g).max(b), r.min(g).min(b));
    let d = top - low;
    let h = if d <= 0. { 0. } else if top == r { ((g - b) / d).rem_euclid(6.) } else if top == g { (b - r) / d + 2. } else { (r - g) / d + 4. };
    [h / 6., if top > 0. { d / top } else { 0. }, top]
}
pub fn rgb([h, s, v]: [f32; 3]) -> Rgb {
    let f = |n: f32| {
        let k = (n + h * 6.).rem_euclid(6.);
        ((v - v * s * k.min(4. - k).clamp(0., 1.)) * 255.).round() as u8
    };
    [f(5.), f(3.), f(1.)]
}
/// A picture out of our own pixels, in any colours.
fn paint(p: &mut Pen, r: R, f: impl Fn(i32, i32) -> Rgb) {
    if r.2 <= 0 || r.3 <= 0 {
        return;
    }
    let v: Vec<u8> = (0..r.2 * r.3).flat_map(|i| f(i % r.2, i / r.2)).collect();
    let g = p.g.p;
    p.c.photo(r, &Photo { w: r.2, h: r.3, rgb: std::sync::Arc::new(v), ..Default::default() }, (r.2 * g, r.3 * g));
}
/// A desktop, very small.
fn desktop((p, a): &Worn, (w, h): (i32, i32), x: i32, y: i32, t: i32) -> Rgb {
    let c = |i: u8| p[i as usize];
    let within = |(a, b, w, h): R| x >= a && y >= b && x < a + w && y < b + h;
    if y < 7 {
        return if y > 1 && y < 5 && (x > 4 && x < 9 || x > 13 && x < 27 || x > 31 && x < 44 || x > w - 24 && x < w - 6) { c(TEXT) } else { c(LIFT) };
    }
    let dock = (w / 2 - 44, h - 13, 88, 11);
    if within(dock) {
        let (i, j) = ((x - dock.0 - 4) / 12, (x - dock.0 - 4) % 12);
        return if x >= dock.0 + 4 && i < 7 && j < 8 && y > dock.1 + 1 && y < dock.1 + 9 { if i == 2 { a[13] } else if i == 4 { a[11] } else if i == 5 { a[8] } else if i % 2 == 0 { c(TOP) } else { c(TEXT) } } else if x == dock.0 || y == dock.1 { c(TEXT) } else { c(LIFT) };
    }
    // the shell, with its letters in all colours
    let s = (w * 4 / 10, 13, w / 2, h - 32);
    if within(s) {
        let (i, j) = (x - s.0, y - s.1);
        if i == 0 || j == 0 || i == s.2 - 1 || j == s.3 - 1 {
            return c(TEXT);
        }
        if j < 8 {
            return if j > 2 && j < 6 && i > 2 && i < 15 && i % 4 != 2 { c(TOP) } else { c(DEEP) };
        }
        let (row, k) = ((j - 10) / 5, (j - 10) % 5);
        if j >= 10 && k < 2 && i > 4 {
            const WORDS: [&[(i32, i32, usize)]; 6] = [&[(0, 10, 14), (13, 30, 13), (33, 38, 5)], &[(6, 20, 8), (22, 26, 5), (29, 52, 11)], &[(6, 14, 14), (17, 24, 9), (26, 31, 12)], &[(12, 40, 3)], &[(6, 18, 13), (21, 40, 10)], &[(0, 4, 5)]];
            let i = i - 5;
            let word = WORDS.get(row as usize).and_then(|l| l.iter().find(|w| i >= w.0 && i < w.1));
            if let Some(w) = word.filter(|_| i % 5 != 4) {
                return a[w.2];
            }
            if row == 5 && (7..10).contains(&i) && t % 10 < 6 {
                return c(TEXT);
            }
        }
        return a[0];
    }
    let n = (w / 12, 20, w * 4 / 10, h - 44);
    if within(n) {
        let (i, j) = (x - n.0, y - n.1);
        if i == 0 || j == 0 || i == n.2 - 1 || j == n.3 - 1 {
            return c(QUIET);
        }
        return if j < 7 { c(LIFT) } else if j > 9 && j < 15 && i > 3 && i < 30 { c(SEL) } else if j > 17 && j % 5 < 2 && i > 3 && i < n.2 - 6 - j % 7 * 2 { c(QUIET) } else { c(GROUND) };
    }
    let hill = h - 20 - ((x as f32 * 0.045).sin() * 7. + (x as f32 * 0.11).sin() * 3.) as i32;
    if y > hill { c(DEEP) } else if crate::canvas::hash(x, y, 4) > 0.992 { c(TEXT) } else { c(MIST) }
}

impl Default for Colors {
    fn default() -> Self {
        Colors::new()
    }
}
impl Colors {
    pub fn new() -> Colors {
        Colors {
            find: String::new(), name: None, roll: Roll::default(), slot: LEAD, hsv: Cell::new([0.; 3]), of: Cell::new([0; 3]), lines: Default::default(), made: Default::default(), now: Default::default(),
            scheme: Cell::new(None), mine: Cell::new(false), high: Cell::new(100), places: Default::default(), paint: Default::default(), sent: Instant::now(), hit: Instant::now(), show: Cell::new(true),
        }
    }
    /// The list and the colours as they are at this moment.
    fn learn(&self, d: &Desk) {
        let c = &d.store.config;
        let id = c.look().color.clone();
        let goal = c.palette();
        let scheme = c.scheme_of(&id).unwrap_or_else(|| Scheme { lead: if id == "own" { hex(&c.look().own).unwrap_or(goal.0[TEXT as usize]) } else { goal.0[TEXT as usize] }, ..Scheme::of(&goal.0, &goal.1) });
        self.mine.set(c.themes.contains_key(&id));
        let mine: usize = c.themes.iter().map(|(k, t)| k.len() + t.name.len() * 31 + t.base.bytes().fold(7, |a: usize, b| a.wrapping_mul(33) ^ b as usize) % 99_991).sum();
        let key = (self.find.to_lowercase(), mine, c.paper());
        if self.made.borrow().as_ref() != Some(&key) {
            let of = |s: &Scheme| [s.base[0], s.lead, s.base[8], s.base[11], s.base[10], s.base[14]];
            let one = |id: &str| {
                let p = palette(c.paper(), match c.themes.get(id).map(|t| (hex(&t.core), hex(&t.glow))) { Some((Some(a), Some(b))) => (a, b), Some((Some(a), _) | (_, Some(a))) => own(a), _ if id == "own" => hex(&c.look().own).map_or(hue(""), own), _ => hue(id) });
                [GROUND, TEXT, QUIET, DEEP, LIFT, TOP].map(|i| p[i as usize])
            };
            let mut v: Vec<Line> = c.themes.iter().map(|(k, t)| Line { id: k.clone(), name: t.name.clone(), dots: Scheme::read(&t.base).map_or_else(|| one(k), |s| of(&s)), kind: 1 }).collect();
            v.extend(HUES.iter().map(|h| Line { id: h.id.into(), name: crate::desk::small(h.name), dots: one(h.id), kind: 0 }));
            v.push(Line { id: "own".into(), name: "My one color".into(), dots: one("own"), kind: 0 });
            v.extend(schemes().iter().map(|s| Line { id: s.0.into(), name: s.1.into(), dots: of(&s.2), kind: 2 }));
            let words: Vec<&str> = key.0.split_whitespace().filter(|w| !w.starts_with('#')).collect();
            v.retain(|l| words.iter().all(|w| l.name.to_lowercase().contains(w) || l.id.contains(w) || *w == "light" && light(l.dots[0]) > 0.5 || *w == "dark" && light(l.dots[0]) < 0.5));
            *self.lines.borrow_mut() = v;
            *self.made.borrow_mut() = Some(key);
        }
        if *self.now.borrow() != id {
            *self.now.borrow_mut() = id;
            self.show.set(true);
        }
        self.scheme.set(Some(scheme));
        let now = self.color();
        if self.of.get() != now {
            self.of.set(now);
            let (new, old) = (hsv(now), self.hsv.get());
            self.hsv.set([if new[1] < 0.02 { old[0] } else { new[0] }, new[1], new[2]]);
        }
        let worn = (goal.0, goal.1.ansi);
        let worn = (worn.0, { let mut a = worn.1; (a[0], a[5]) = (goal.1.bg, goal.1.fg); a });
        let mut paint = self.paint.borrow_mut();
        match &mut *paint {
            None => *paint = Some((worn, worn, Instant::now() - std::time::Duration::from_secs(9))),
            Some(p) if p.1 != worn => {
                // while a hand is looking for a shade nothing rolls
                let still = self.sent.elapsed().as_millis() < 400;
                *p = (if still { worn } else { p.1 }, worn, Instant::now());
            }
            _ => {}
        }
    }
    fn color(&self) -> Rgb {
        self.scheme.get().map_or([0; 3], |s| if self.slot >= LEAD { s.lead } else { s.base[self.slot] })
    }
    /// Another colour in the place that is chosen.
    fn mix(&mut self, to: Rgb, done: bool) -> Reply {
        if !done && self.sent.elapsed().as_millis() < 120 {
            return None;
        }
        self.sent = Instant::now();
        self.of.set(to);
        let (id, slot) = (self.now.borrow().clone(), self.slot);
        let mut s = self.scheme.get()?;
        let whole = self.mine.get() || slot < LEAD || schemes().iter().any(|s| s.0 == id);
        if slot >= LEAD { s.lead = to } else { s.base[slot] = to }
        self.scheme.set(Some(s));
        Some(Say::Do(Box::new(move |d| {
            if whole {
                // the one before may have become a copy meanwhile
                let id = d.store.config.look().color.clone();
                return keep(d, &id, s, None);
            }
            // from one hue everything else follows
            let l = if d.store.config.paper() { "paper" } else { "night" };
            d.store.set(&format!("{l}.own"), format!("#{:02x}{:02x}{:02x}", to[0], to[1], to[2]).into());
            d.wear("own");
        })))
    }
    fn wear(&mut self, n: usize) -> Reply {
        let id = self.lines.borrow().get(n)?.id.clone();
        self.roll.show(n as i32 * ROW, ROW, self.high.get());
        self.hit = Instant::now();
        cue(Cue::Drop);
        Some(Say::Do(Box::new(move |d| d.wear(&id))))
    }
    fn at(&self) -> Option<usize> {
        let now = self.now.borrow();
        self.lines.borrow().iter().position(|l| l.id == *now)
    }
    fn pick(&mut self, n: usize, at: (i32, i32), done: bool) -> Reply {
        let r = self.places[(n == 2) as usize].get();
        let (x, y) = (((at.0 - r.0) as f32 / (r.2 - 1).max(1) as f32).clamp(0., 1.), ((at.1 - r.1) as f32 / (r.3 - 1).max(1) as f32).clamp(0., 1.));
        let old = self.hsv.get();
        let to = if n == 2 { [x.min(0.9999), if old[1] < 0.02 { 0.6 } else { old[1] }, old[2].max(0.15)] } else { [old[0], x, 1. - y] };
        self.hsv.set(to);
        self.mix(rgb(to), done)
    }
    fn act(&mut self, n: usize) -> Reply {
        match n {
            3 => {
                let (id, s) = (self.now.borrow().clone(), self.scheme.get()?);
                cue(Cue::Paper);
                Some(Say::Do(Box::new(move |d| {
                    keep(d, &id, s, Some(true));
                    d.tell("This theme is yours: change any of its colors");
                })))
            }
            4 => {
                self.name = self.lines.borrow().iter().find(|l| l.id == *self.now.borrow()).map(|l| l.name.clone());
                None
            }
            5 if self.mine.get() => {
                let id = self.now.borrow().clone();
                cue(Cue::Paper);
                Some(Say::Do(Box::new(move |d| d.keep_theme(&id, None))))
            }
            _ => None,
        }
    }
}
/// The theme with its new colours. One that is not one's own yet becomes a copy first, and so does any with `copy`.
fn keep(d: &mut Desk, id: &str, s: Scheme, copy: Option<bool>) {
    let all = &d.store.config.themes;
    let name = d.store.config.color_name(id);
    let (id, name) = if all.contains_key(id) && copy.is_none() {
        (id.to_string(), name)
    } else {
        let id = (1..).map(|n| format!("mine-{n}")).find(|k| !all.contains_key(k)).unwrap();
        let name = crate::desk::small(name.trim_start_matches("My "));
        (id, format!("My {}", name.to_lowercase()))
    };
    d.keep_theme(&id, Some(Theme { name, base: s.write(), ..Default::default() }));
}

impl App for Colors {
    fn draw(&self, p: &mut Pen, id: u64, (x, y, w, h): R, front: bool) {
        self.learn(p.d);
        let (plain, line, quiet) = (p.c.plain(), p.line(), p.quiet());
        let row = if plain { 8 } else { ROW };
        // all of them at the left
        let lw = LIST.min(w * 2 / 5);
        p.c.rect(x, y, lw, h, p.ground());
        p.c.rect(x + lw, y, 1, h, line);
        entry(p, (x + 5, y + 4, lw - 10), &self.find, "Find, or #ff8800", front && self.name.is_none());
        let (ty, th) = (y + if plain { 16 } else { 24 }, h - if plain { 16 } else { 25 });
        self.high.set(th * ROW / row);
        let lines = self.lines.borrow();
        let all = lines.len() as i32 * ROW;
        if self.show.replace(false) {
            if let Some(n) = self.at() {
                self.roll.show(n as i32 * ROW, ROW, self.high.get());
            }
        }
        let top = self.roll.fit(all, self.high.get()) * row / ROW;
        let now = self.now.borrow();
        if lines.is_empty() {
            p.c.middle(x, ty + 20, lw, "No theme is called that", quiet);
        }
        for n in (top / row).max(0)..((top + th) / row + 1).min(lines.len() as i32) {
            let (l, ry) = (&lines[n as usize], ty + n * row - top);
            if ry < ty || ry + row > ty + th + 2 {
                continue;
            }
            let (on, over) = (l.id == *now, p.over(id, ROWS + n as usize));
            let down = (p.push(id, ROWS + n as usize) * 2.) as i32;
            if on || over {
                p.c.field(x + 3 + down, ry, lw - 9 - 2 * down, row, if on { SEL } else { p.soft() }, if on { SEL } else { line }, p.round);
            }
            let ink = if on { GROUND } else if over || l.kind == 1 { TOP } else { quiet };
            // the little drops lean towards the hand
            let lean = (over && p.d.lively()) as i32 * 2;
            let name = short(p, &l.name, lw - 72);
            p.c.text(x + 8 + lean, ry + if plain { 0 } else { 4 }, &name, ink);
            if !plain {
                let dots = l.dots;
                paint(p, (x + lw - 56, ry + 4, 48, 7), |i, j| if (j == 0 || j == 6) && (i == 0 || i == 47) { dots[(i / 8) as usize].map(|v| v / 2 + 40) } else { dots[(i / 8) as usize] });
            }
            p.touch((x, ry, lw - 4, row), id, ROWS + n as usize);
        }
        slider(p, (x + lw - 4, ty, th - 2), all, self.high.get(), self.roll.now());
        // the desktop in it at the right
        let (rx, rw) = (x + lw + 8, w - lw - 16);
        let ph = if plain { 0 } else { (h - 158).clamp(60, 120) };
        if let (Some((old, new, since)), false) = (&*self.paint.borrow(), plain) {
            let t = p.part(*since, 620., 60.);
            let edge = (both(t) * (rw + 24) as f32) as i32 - 12;
            let beat = p.d.begun.elapsed().as_millis() as i32 / 120;
            let (ink, top) = (p.d.pal[p.ink() as usize], p.d.pal[TOP as usize]);
            paint(p, (rx, y + 7, rw, ph), |i, j| {
                // the roller, its handle, and the wet edge behind it
                if t > 0. && t < 1. && (i - edge).abs() < 5 {
                    return if (i + j / 3 + beat) % 4 == 0 { top } else { new.0[TEXT as usize] };
                }
                if t > 0. && t < 1. && (5..9).contains(&(i - edge)) && (j - ph / 2).abs() < 2 {
                    return ink;
                }
                let wet = (crate::canvas::hash(j / 3, 8, 1) * 9.) as i32;
                desktop(if i < edge - wet || t >= 1. { new } else { old }, (rw, ph), i, j, beat)
            });
            p.c.frame(rx - 1, y + 6, rw + 2, ph + 2, line);
        }
        // every shade: strength from left to right, brightness from below, the hues in a strip
        let fy = y + 7 + ph + if plain { 0 } else { 8 };
        let fh = y + h - fy - 22;
        let fw = (rw * 11 / 20).max(60);
        let at = self.hsv.get();
        if !plain {
            paint(p, (rx, fy, fw, fh), |i, j| rgb([at[0], i as f32 / (fw - 1) as f32, 1. - j as f32 / (fh - 1) as f32]));
            paint(p, (rx, fy + fh + 5, fw, 9), |i, _| rgb([i as f32 / fw as f32, 0.85, 1.]));
            p.c.frame(rx - 1, fy - 1, fw + 2, fh + 2, line);
            p.c.frame(rx - 1, fy + fh + 4, fw + 2, 11, line);
            let big = (p.over(id, 1) || p.d.drags(id, 1)) as i32;
            let (cx, cy) = (rx + (at[1] * (fw - 1) as f32) as i32, fy + ((1. - at[2]) * (fh - 1) as f32) as i32);
            let c = self.color();
            let ring = if light(c) > 0.5 { [0; 3] } else { [255; 3] };
            let k = 4 + big * 2;
            let r = ((cx - k).max(rx), (cy - k).max(fy), 0, 0);
            let r = (r.0, r.1, (cx + k + 1).min(rx + fw) - r.0, (cy + k + 1).min(fy + fh) - r.1);
            paint(p, r, |i, j| {
                let d = (((r.0 + i - cx).pow(2) + (r.1 + j - cy).pow(2)) as f32).sqrt();
                if d <= k as f32 - 1.5 { c } else if d <= k as f32 + 0.3 { ring } else { rgb([at[0], (r.0 + i - rx) as f32 / (fw - 1) as f32, 1. - (r.1 + j - fy) as f32 / (fh - 1) as f32]) }
            });
            let hx = rx + (at[0] * fw as f32) as i32;
            let big = (p.over(id, 2) || p.d.drags(id, 2)) as i32;
            p.c.field(hx - 2 - big, fy + fh + 2 - big, 5 + 2 * big, 15 + 2 * big, TOP, GROUND, p.round);
        }
        self.places[0].set((rx, fy, fw, fh));
        self.places[1].set((rx, fy + fh + 5, fw, 9));
        p.touch((rx, fy, fw, fh), id, 1);
        p.touch((rx, fy + fh + 2, fw, 16), id, 2);
        // the colours of the theme, each of which can be put there
        let (gx, gw) = (rx + fw + 9, rw - fw - 9);
        let c = self.color();
        p.c.text(gx, fy, &short(p, NAMES[self.slot], gw), TOP);
        p.c.text(gx, fy + if plain { 8 } else { 11 }, &format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]), quiet);
        if let (Some(s), false) = (self.scheme.get(), plain) {
            let side = ((gw - 2) / 6).clamp(9, 17);
            // the main one is large, the others stand below it
            for n in (0..17).rev() {
                let color = if n == LEAD { s.lead } else { s.base[n] };
                let (cx, cy) = if n == LEAD { (gx, fy + 24) } else { (gx + n as i32 % 6 * side, fy + 41 + n as i32 / 6 * side) };
                let wide = if n == LEAD { 6 * side - 3 } else { side - 3 };
                let tall = if n == LEAD { 13 } else { side - 3 };
                let (on, over) = (n == self.slot, p.over(id, SLOTS + n));
                let up = if p.d.lively() && over { 1 } else { 0 };
                p.c.field(cx, cy - up, wide + 2, tall + 2, if on { TOP } else if over { p.ink() } else { p.soft() }, if on { TOP } else if over { p.ink() } else { p.soft() }, p.round);
                paint(p, (cx + 1 + on as i32, cy + 1 - up + on as i32, wide - 2 * on as i32, tall - 2 * on as i32), |_, _| color);
                p.touch((cx, cy, wide + 3, tall + 3), id, SLOTS + n);
            }
        }
        let by = y + h - 21;
        match &self.name {
            Some(n) => entry(p, (gx, by + 1, gw), n, "Its name", front),
            None if self.mine.get() => {
                tool(p, id, 4, gx, by, "Rename", false);
                tool(p, id, 3, gx + 48, by, "Copy", false);
                tool(p, id, 5, gx + gw - 18, by, "trash", false);
            }
            None => tool(p, id, 3, gx, by, "Make it mine", false),
        }
    }
    fn key(&mut self, c: Code, m: u8) -> Reply {
        if let Some(n) = &mut self.name {
            match c {
                Code::Esc => self.name = None,
                Code::Back => _ = n.pop(),
                Code::Enter => {
                    let (n, id) = (n.trim().to_string(), self.now.borrow().clone());
                    self.name = None;
                    if n.is_empty() {
                        return None;
                    }
                    cue(Cue::On);
                    return Some(Say::Do(Box::new(move |d| {
                        if let Some(t) = d.store.config.themes.get(&id).cloned() {
                            d.keep_theme(&id, Some(Theme { name: n, ..t }));
                        }
                    })));
                }
                Code::Char(c) if m & !SHIFT == 0 && n.len() < 30 => n.push(c),
                _ => {}
            }
            return None;
        }
        let some = self.lines.borrow().len();
        let shade = |me: &mut Colors, k: usize, by: f32| {
            let mut v = me.hsv.get();
            v[k] = if k == 0 { (v[k] + by).rem_euclid(1.) } else { (v[k] + by).clamp(0., 1.) };
            me.hsv.set(v);
            me.mix(rgb(v), true)
        };
        match c {
            Code::Up | Code::Down if m & SHIFT != 0 => return shade(self, 2, if c == Code::Up { 0.03 } else { -0.03 }),
            Code::Left | Code::Right if m & SHIFT != 0 => return shade(self, 1, if c == Code::Right { 0.03 } else { -0.03 }),
            Code::Left | Code::Right => return shade(self, 0, if c == Code::Right { 0.01 } else { -0.01 }),
            Code::Up => return self.wear(self.at().map_or(0, |n| n.saturating_sub(1))),
            Code::Down if some > 0 => return self.wear(self.at().map_or(0, |n| (n + 1).min(some - 1))),
            Code::Tab => self.slot = (self.slot + if m & SHIFT != 0 { 16 } else { 1 }) % 17,
            Code::F(2) if self.mine.get() => return self.act(4),
            Code::Delete => return self.act(5),
            Code::Char('n') if m & CTRL != 0 => return self.act(3),
            Code::Enter if self.find.starts_with('#') => {
                return match hex(&self.find) {
                    Some(c) => {
                        self.find.clear();
                        self.mix(c, true)
                    }
                    None => tell("Six signs, as in #ff8800"),
                };
            }
            Code::Enter => return self.wear(0),
            Code::Esc => self.find.clear(),
            Code::Back => _ = self.find.pop(),
            Code::Char(c) if m & !SHIFT == 0 => {
                self.find.push(c);
                self.roll.set(0);
            }
            _ => {}
        }
        None
    }
    fn click(&mut self, n: usize, at: (i32, i32), _: bool) -> Reply {
        match n {
            1 | 2 => self.pick(n, at, false),
            3..=5 => self.act(n),
            SLOTS..ROWS => {
                self.slot = (n - SLOTS).min(LEAD);
                None
            }
            _ => self.wear(n.checked_sub(ROWS)?),
        }
    }
    fn drag(&mut self, n: usize, at: (i32, i32), done: bool) -> Reply {
        if matches!(n, 1 | 2) { self.pick(n, at, done) } else { None }
    }
    fn glides(&self) -> bool {
        true
    }
    fn wheel(&mut self, down: bool) {
        self.roll.by(if down { 3 * ROW } else { -3 * ROW });
    }
    fn paste(&mut self, t: &str) {
        self.find = t.trim().chars().take(40).collect();
    }
    fn since(&self) -> Option<Instant> {
        let a = self.paint.borrow().as_ref().map(|p| p.2);
        a.max(Some(self.roll.since())).max(Some(self.hit))
    }
    fn least(&self) -> (i32, i32) {
        (400, 236)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn there_and_back() {
        for c in [[0, 0, 0], [255, 255, 255], [255, 136, 0], [12, 200, 199], [90, 20, 250]] {
            let b = rgb(hsv(c));
            assert!((0..3).all(|i| b[i].abs_diff(c[i]) <= 1), "{c:?} {b:?}");
        }
    }
}
