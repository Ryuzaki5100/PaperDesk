//! What the desktop looks like. Two ways of thinking, one set of parts:
//!   night  a dark screen that glows: round fields, a lit frame round the window in front, dithered shadows
//!   paper  ink on paper: hard shadows, striped title bars, outlined icons
//! From the back to the front; whatever is drawn also says what a click there does (`hits`).

use crate::{
    canvas::{icon, lens, picture, tones, wallpaper, wide, Canvas, Icon, Photo},
    desk::{small, Act, Desk, Do, Hit, Inside, Mode, Win},
    motion::{self, both, melt, out, over, part, photo, seen, shape, sheet, whole, Come, From, Go, Sheet, Way, R},
    screen::{Cursor, Geo, Screen},
    settings::{self, Kind},
    theme::*,
    files::Files,
    web::Page,
};
use ratatui_core::{buffer::Buffer, layout::Rect, style::Color};

struct Pen<'a> {
    c: Canvas,
    buf: Buffer,
    hits: Vec<Hit>,
    g: Geo,
    paper: bool,
    round: bool,
    caps: bool,
    /// 0 none, 1 what floats, 2 shells too
    glass: u8,
    /// the screen before a panel came, while it comes
    before: Option<(Canvas, Buffer)>,
    d: &'a Desk,
}

/// The first character inside a window.
pub fn inner(w: &Win, g: &Geo) -> (i32, i32) {
    let (x, y) = (w.x * g.cw + w.off.0, w.y * g.ch + w.off.1);
    (
        (x + g.cw / 2).div_euclid(g.cw) + 1,
        (y + g.ch - 1).div_euclid(g.ch) + 2,
    )
}

/// So many icons stand side by side in a folder.
pub fn across(w: i32) -> i32 {
    (w / 74).max(1)
}
/// Where a web page lies in its window, in our pixels.
pub fn page(w: &Win, g: &Geo, alone: bool) -> R {
    if alone {
        let (cw, ch) = (g.cols * g.cw / g.p, g.rows * g.ch / g.p);
        return (0, TOOLS, cw, ch - TOOLS);
    }
    let (x, y) = ((w.x * g.cw + w.off.0).div_euclid(g.p), (w.y * g.ch + w.off.1).div_euclid(g.p));
    let (ww, h, bar) = (w.w * g.cw / g.p, w.h * g.ch / g.p, 2 * g.ch / g.p);
    (x + 1, y + bar + TOOLS, ww - 2, h - bar - TOOLS - 5)
}
const TOOLS: i32 = 18;

impl Pen<'_> {
    fn hit(&mut self, r: R, act: Act) {
        self.hits.push(Hit { r, act });
    }
    /// Takes away the characters under a field, so that it can be seen.
    fn clear(&mut self, (x, y, w, h): R) {
        self.c.wipe((x, y, w, h));
        let g = self.g;
        let (x0, x1) = (
            (x * g.p).div_euclid(g.cw),
            ((x + w) * g.p + g.cw - 1).div_euclid(g.cw),
        );
        let (y0, y1) = (
            (y * g.p).div_euclid(g.ch),
            ((y + h) * g.p + g.ch - 1).div_euclid(g.ch),
        );
        for y in y0.max(0)..y1.min(g.rows) {
            for x in x0.max(0)..x1.min(g.cols) {
                // the other half of a wide sign cannot stay
                self.buf[(x as u16, y as u16)].reset();
            }
        }
    }
    fn say(&self, t: &str) -> String {
        if self.caps {
            t.to_uppercase()
        } else {
            t.to_string()
        }
    }
    fn shadow(&mut self, (x, y, w, h): R) {
        if !self.d.store.config.look().shadow {
            return;
        }
        if self.paper {
            self.c.rect(x + w, y + 3, 3, h, SHADE);
            self.c.rect(x + 3, y + h, w, 3, SHADE);
        } else {
            self.c.shade(x + w, y + 5, 5, h, SHADE, 0.6);
            self.c.shade(x + 5, y + h, w - 5, 5, SHADE, 0.6);
            // letters of the windows below lie in the shadow as well
            let g = self.g;
            let dark = |c: Color| match c {
                Color::Rgb(r, g, b) => Color::Rgb(r / 5 * 2, g / 5 * 2, b / 5 * 2),
                c => c,
            };
            for (x, y, w, h) in [(x + w, y + 5, 5, h), (x + 5, y + h, w - 5, 5)] {
                let near = |v: i32, unit: i32| ((v * g.p + unit / 2).div_euclid(unit)).max(0);
                for j in near(y, g.ch)..near(y + h, g.ch).min(g.rows) {
                    for i in near(x, g.cw)..near(x + w, g.cw).min(g.cols) {
                        let c = &mut self.buf[(i as u16, j as u16)];
                        (c.fg, c.bg) = (dark(c.fg), dark(c.bg));
                    }
                }
            }
        }
    }
    /// A field that floats: a menu, the search, a note.
    fn float(&mut self, r: R) {
        let edge = if self.paper { TOP } else { TEXT };
        if self.glass > 0 {
            self.shadow(r);
            return self.pane(r, if self.paper { GROUND } else { LIFT }, Some(edge), 0.62);
        }
        self.clear(r);
        self.shadow(r);
        self.c.field(
            r.0,
            r.1,
            r.2,
            r.3,
            if self.paper { GROUND } else { LIFT },
            edge,
            self.round,
        );
    }
    fn chosen(&mut self, (x, y, w, h): R) {
        self.c.field(x, y, w, h, SEL, SEL, self.round);
    }
    fn at(&self, a: &Act) -> bool {
        self.d.over.as_ref() == Some(a)
    }
    /// How far a click on this is past, 1 right after it.
    fn pressed(&self, a: &Act) -> f32 {
        self.d.press.as_ref().filter(|p| p.0 == *a).map_or(0., |p| 1. - part(p.1, motion::PRESS))
    }
    /// Puts a picture there, in our pixels, instead of whatever there is.
    fn lay(&mut self, r: R, v: &[Rgb]) {
        self.clear(r);
        let w = whole(r, &self.g, &self.c);
        self.c.photo(w, &photo(v, w.2, w.3), (w.2 * self.g.p, w.3 * self.g.p));
    }
    fn seen(&self, r: R) -> Vec<Rgb> {
        seen(&self.c, &self.buf, &self.d.pal, &self.g, r)
    }
    /// A pane of glass: what lies below out of focus, a coat of `base` over it, light along its upper edge.
    fn pane(&mut self, r: R, base: u8, edge: Option<u8>, coat: f32) {
        if self.c.still {
            return self.clear(r);
        }
        let w = whole(r, &self.g, &self.c);
        let clear = self.seen(w);
        let mut soft = clear.clone();
        motion::blur(&mut soft, w.2, w.3, 4);
        let pal = &self.d.pal;
        let (base, light) = (pal[base as usize], if self.paper { [255; 3] } else { pal[TOP as usize] });
        let v: Vec<Rgb> = (0..w.2 * w.3)
            .map(|i| {
                let (x, y) = (w.0 + i % w.2 - r.0, w.1 + i / w.2 - r.1);
                let (a, b) = (clear[i as usize], soft[i as usize]);
                // letters have to be read on it, whatever lies below
                let b = if self.paper { mix(b, [255; 3], 0.25) } else { b.map(|v| if v > 90 { 90 + (v - 90) / 3 } else { v }) };
                let mut kind = shape(x, y, r.2, r.3, self.round && edge.is_some());
                if edge.is_none() && kind == 1 {
                    kind = 2;
                }
                match kind {
                    0 => a,
                    1 => mix(b, pal[edge.unwrap_or(TOP) as usize], 0.8),
                    _ => {
                        // thinner at the top, where the light falls in
                        let down = y as f32 / r.3 as f32;
                        let c = mix(b, base, coat - 0.10 * (1. - down));
                        let shine = if edge.is_some() && y == 1 { 0.30 } else { 0.06 * (1. - down * 2.).max(0.) };
                        mix(c, light, shine).map(|v| v & 0xFC)
                    }
                }
            })
            .collect();
        self.lay(r, &v);
    }
    /// A picture on its way: `f` says for every point which one of it is seen there.
    fn blit(&mut self, r: R, s: &Sheet, f: impl Fn(f32, f32) -> From) {
        let (x0, y0) = (r.0.max(0), r.1.max(0));
        let r = (x0, y0, (r.0 + r.2).min(self.c.w) - x0, (r.1 + r.3).min(self.c.h) - y0);
        if r.2 <= 0 || r.3 <= 0 {
            return;
        }
        let w = whole(r, &self.g, &self.c);
        let mut v = self.seen(w);
        for j in 0..w.3 {
            for i in 0..w.2 {
                let Some((a, b, much)) = f((w.0 + i) as f32 + 0.5, (w.1 + j) as f32 + 0.5) else { continue };
                if !(0. ..1.).contains(&a) || !(0. ..1.).contains(&b) {
                    continue;
                }
                let k = (b * s.h as f32) as i32 * s.w + (a * s.w as f32) as i32;
                if let Some(Some(c)) = s.dots.get(k as usize) {
                    let to = &mut v[(j * w.2 + i) as usize];
                    *to = melt(*to, *c, much);
                }
            }
        }
        self.lay(r, &v);
    }
    /// What was drawn since `before`, in `r`, comes from (dx, dy) away and out of nothing.
    fn arrive(&mut self, r: R, before: &(Canvas, Buffer), t: f32, (dx, dy): (i32, i32)) {
        let t = out(t);
        let (dx, dy) = ((dx as f32 * (1. - t)) as i32, (dy as f32 * (1. - t)) as i32);
        let top = r.1.min(2 * self.g.ch / self.g.p);
        let r = (r.0 - 6, r.1.max(top), r.2 + 14, r.3 + 8);
        let w = whole(r, &self.g, &self.c);
        let (new, old) = (self.seen(w), seen(&before.0, &before.1, &self.d.pal, &self.g, w));
        let v: Vec<Rgb> = (0..w.2 * w.3)
            .map(|i| {
                let (x, y) = (i % w.2 - dx, i / w.2 - dy);
                let i = i as usize;
                if x < 0 || y < 0 || x >= w.2 || y >= w.3 {
                    return old[i];
                }
                melt(old[i], new[(y * w.2 + x) as usize], t)
            })
            .collect();
        self.lay(r, &v);
    }
    /// An icon of any size, at a place between our pixels: as fine as the terminal draws.
    fn stamp(&mut self, x: f32, y: f32, k: f32, g: &Icon) {
        let gp = self.g.p;
        let n = g.n as i32;
        let side = (n + 2) as f32 * k;
        let r = (x.floor() as i32, y.floor() as i32, side.ceil() as i32 + 1, side.ceil() as i32 + 1);
        let w = whole(r, &self.g, &self.c);
        if self.c.still || w.2 <= 0 || w.3 <= 0 {
            return;
        }
        let map = tones(self.paper);
        let on = |i: i32, j: i32| i >= 0 && j >= 0 && i < n && j < n && g.p[(j * n + i) as usize] >= 0;
        let below = self.seen(w);
        let (pw, ph) = (w.2 * gp, w.3 * gp);
        let mut v: Vec<Rgb> = Vec::with_capacity((pw * ph) as usize);
        for j in 0..ph {
            for i in 0..pw {
                let a = (((w.0 as f32 + (i as f32 + 0.5) / gp as f32) - x) / k).floor() as i32 - 1;
                let b = (((w.1 as f32 + (j as f32 + 0.5) / gp as f32) - y) / k).floor() as i32 - 1;
                let l = if on(a, b) {
                    Some(map[g.p[(b * n + a) as usize] as usize])
                } else if self.paper && (on(a - 1, b) || on(a + 1, b) || on(a, b - 1) || on(a, b + 1)) {
                    Some(TOP)
                } else {
                    None
                };
                v.push(l.map_or(below[(j / gp * w.2 + i / gp) as usize], |l| self.d.pal[l as usize]));
            }
        }
        self.clear(r);
        self.c.photo(w, &Photo { w: pw, h: ph, ..photo(&v, pw, ph) }, (pw, ph));
    }
}

/// A window by itself, as it is now, and where it stands.
pub fn snap(d: &Desk, i: usize) -> (Sheet, R) {
    let (s, r, _) = alone(d, i, d.front() == Some(i));
    (s, r)
}
fn alone(d: &Desk, i: usize, front: bool) -> (Sheet, R, Vec<Hit>) {
    let (g, look) = (d.geo, d.store.config.look());
    let mut c = g.canvas();
    c.a.fill(motion::NONE);
    let w = &d.wins[i];
    let mut p = Pen {
        c,
        buf: Buffer::empty(Rect::new(0, 0, g.cols as u16, g.rows as u16)),
        hits: vec![],
        g,
        paper: d.store.config.paper(),
        round: look.corners == "round",
        caps: look.letters == "capitals",
        glass: 0,
        before: None,
        d,
    };
    window(&mut p, w, front);
    let r = frame_of(w, &g);
    (sheet(&p.c, &p.buf, &d.pal, &g, r), r, p.hits)
}
fn frame_of(w: &Win, g: &Geo) -> R {
    (
        (w.x * g.cw + w.off.0).div_euclid(g.p),
        (w.y * g.ch + w.off.1).div_euclid(g.p),
        w.w * g.cw / g.p,
        w.h * g.ch / g.p,
    )
}
/// A window that comes.
fn come(p: &mut Pen, i: usize, front: bool, c: &Come) {
    let (s, to, hits) = alone(p.d, i, front);
    let t = part(c.begun, c.ms());
    p.hits.extend(hits);
    match c.way {
        Way::Open => {
            let (r, f) = motion::scaled(c.from, to, over(t));
            p.blit(r, &s, |x, y| f(x, y).map(|v| (v.0, v.1, (t * 3.).min(1.))));
        }
        Way::Show if p.d.store.config.dock.place == "bottom" => {
            let (r, f) = motion::genie(to, c.from, 1. - t);
            p.blit(r, &s, f);
        }
        _ => {
            let (r, f) = motion::scaled(c.from, to, out(t));
            p.blit(r, &s, f);
        }
    }
}

pub fn all(d: &mut Desk, s: &mut Screen, soft: bool) -> Vec<u8> {
    let g = d.geo;
    let (paper, look) = (d.store.config.paper(), d.store.config.look().clone());
    if d.paper.is_none() {
        d.canvas.still = false;
        let mut c = g.canvas();
        wallpaper(&mut c, &look.wallpaper, &look.word, paper);
        if look.wallpaper == "picture" && !look.picture.is_empty() {
            if let Err(e) = picture(&mut c, &look.picture, paper, &d.pal) {
                d.tell(e);
                d.dirty = false;
            }
        }
        c.chars = None;
        d.paper = Some(c);
    }
    // another space: its windows push the ones that were there out at the side
    let mut offs = vec![];
    let mut gone = vec![];
    if let Some((old, since)) = d.slide {
        let far = g.cols * g.cw;
        let way = if d.space > old { far } else { -far };
        let on = (way as f32 * out(part(since, motion::SLIDE))) as i32;
        for (i, w) in d.wins.iter_mut().enumerate().filter(|(_, w)| !w.hidden) {
            if w.space == old || w.space == d.space {
                offs.push((i, w.off));
                w.off.0 += if w.space == old { -on } else { way - on };
            }
            if w.space == old {
                gone.push(i);
            }
        }
    }
    let mut c = std::mem::take(&mut d.canvas);
    c.copy(d.paper.as_ref().unwrap());
    let mut p = Pen {
        c,
        buf: Buffer::empty(Rect::new(0, 0, g.cols as u16, g.rows as u16)),
        hits: vec![],
        g,
        paper,
        round: look.corners == "round",
        caps: look.letters == "capitals",
        glass: if g.pixels { match look.glass.as_str() { "off" => 0, "all" => 2, _ => 1 } } else { 0 },
        before: None,
        d,
    };
    let here = d.here();
    let front = d.front();
    let alone = d.alone();
    let mut cursor = None;
    if let Some(i) = alone {
        cursor = focus(&mut p, &d.wins[i]);
    } else {
        for i in gone {
            window(&mut p, &d.wins[i], false);
        }
        for i in here {
            match d.comes.iter().find(|c| c.id == d.wins[i].id) {
                Some(k) => {
                    come(&mut p, i, Some(i) == front, k);
                    cursor = None;
                }
                None => cursor = window(&mut p, &d.wins[i], Some(i) == front), // only the one in front has one, and it comes last
            }
        }
        for k in &d.ghosts {
            let t = part(k.begun, k.ms());
            match k.go {
                Go::Hide(to, true) => {
                    let (r, f) = motion::genie(k.r, to, t);
                    p.blit(r, &k.sheet, f);
                }
                Go::Hide(to, _) => {
                    let (r, f) = motion::scaled(k.r, to, both(t));
                    p.blit(r, &k.sheet, f);
                }
                Go::Close => {
                    // it falls to dust
                    let (x, y, w, h) = k.r;
                    let by = |v: i32| (v as f32 * 0.05 * out(t)) as i32;
                    let (r, f) = motion::scaled(k.r, (x + by(w), y + by(h), w - 2 * by(w), h - 2 * by(h)), 1.);
                    p.blit(r, &k.sheet, |x, y| f(x, y).filter(|_| crate::canvas::bayer((x / 2.) as i32, (y / 2.) as i32) > t));
                }
                Go::Fade(..) => {}
            }
        }
        if d.dock_seen() {
            dock(&mut p);
        }
        bar(&mut p);
    }
    for k in &d.ghosts {
        if let Go::Fade(dx, dy) = k.go {
            let t = part(k.begun, k.ms());
            let (x, y, w, h) = k.r;
            let (dx, dy) = ((dx as f32 * t) as i32, (dy as f32 * t) as i32);
            let (r, f) = motion::scaled((x + dx, y + dy, w, h), k.r, 0.);
            p.blit(r, &k.sheet, |x, y| f(x, y).map(|v| (v.0, v.1, 1. - t)));
        }
    }
    let lively = d.lively();
    let coming = part(d.panel_since, motion::PANEL);
    if lively && coming < 1. && !matches!(d.mode, Mode::Plain | Mode::Dock { .. } | Mode::Arrange) {
        p.before = Some((p.c.twin(), p.buf.clone()));
    }
    let (r, from) = match &d.mode {
        Mode::Menu { open, at } => (Some(menu(&mut p, *open, *at)), (0, -8)),
        Mode::Control { at } => (Some(control(&mut p, *at)), (16, -4)),
        Mode::Search { text, at } => (Some(search(&mut p, text, *at)), (0, -12)),
        Mode::Icon { n, at } => (icon_menu(&mut p, *n, *at), (0, 8)),
        _ => (None, (0, 0)),
    };
    if let (Some(r), Some(b)) = (r, p.before.take()) {
        p.arrive(r, &b, coming, from);
    }
    let panel = r;
    let mut noted = None;
    if let Some((t, since)) = &d.note {
        let t: String = t.chars().take(((p.c.w - 24) / 6) as usize).collect();
        let w = wide(&t) + 16;
        let y = 2 * g.ch / g.p + 6;
        let r = (p.c.w - w - 8, y, w, 17);
        let come = part(*since, motion::PANEL);
        let before = (lively && come < 1.).then(|| (p.c.twin(), p.buf.clone()));
        p.float(r);
        p.c.text(r.0 + 8, y + 5, &t, TOP);
        if let Some(b) = before {
            p.arrive(r, &b, come, (18, 0));
        }
        noted = Some(r);
    }
    // where it was clicked, or a program begins: a few pixels fly off
    for (at, since) in &d.sparks {
        let t = part(*since, motion::SPARK);
        for i in 0..9 {
            let (a, far) = (i as f32 * 0.698 + crate::canvas::hash(i, at.0, 3), 5. + 13. * crate::canvas::hash(i, at.1, 7));
            let (x, y) = (at.0 as f32 / g.p as f32 + a.cos() * far * out(t), at.1 as f32 / g.p as f32 + a.sin() * far * out(t) + 6. * t * t);
            let n = if t < 0.55 { 2 } else { 1 };
            p.c.rect(x as i32, y as i32, n, n, if i % 3 == 0 { TEXT } else { TOP });
        }
    }
    if !matches!(d.mode, Mode::Plain) {
        cursor = None;
    }
    // a cursor under something else would shine through
    if let Some(k) = &cursor {
        let (x, y) = ((k.x * g.cw + g.cw / 2) / g.p, (k.y * g.ch + g.ch / 2) / g.p);
        let top = p
            .hits
            .iter()
            .rev()
            .find(|h| x >= h.r.0 && y >= h.r.1 && x < h.r.0 + h.r.2 && y < h.r.1 + h.r.3);
        if !matches!(top.map(|h| &h.act), Some(Act::Inside(_)))
            || k.x < 0
            || k.y < 0
            || k.x >= g.cols
            || k.y >= g.rows
        {
            cursor = None;
        }
    }
    let Pen { c, buf, hits, .. } = p;
    d.hits = hits;
    d.panel_at = panel;
    d.note_at = noted;
    for (w, off) in offs {
        d.wins[w].off = off;
    }
    let out = s.frame(&c, buf, &d.pal, look.lines, soft, cursor);
    d.canvas = c;
    out
}

/// One window and nothing else.
fn focus(p: &mut Pen, w: &Win) -> Option<Cursor> {
    let r = (0, 0, p.c.w, p.c.h);
    p.c.rect(
        0,
        0,
        r.2,
        r.3,
        if matches!(w.inside, Inside::Shell(_)) {
            TERM
        } else {
            GROUND
        },
    );
    p.hit(r, Act::Inside(w.id));
    match &w.inside {
        Inside::Shell(t) => return t.draw(&mut p.buf, 0, 0, p.g.cols, p.g.rows, &p.d.colors),
        Inside::Settings { tab, row, catching } => {
            let ww = r.2.min(340);
            settings_page(
                p,
                w.id,
                ((r.2 - ww) / 2, 6, ww, r.3 - 12),
                *tab,
                *row,
                *catching,
                true,
            )
        }
        Inside::Web(t) => web(p, w, t, true),
        Inside::Files(f) => folder(p, w.id, f, (0, 0, r.2, r.3), true),
        Inside::Machine => machine(p, (r.2 / 4, r.3 / 5, r.2 / 2, r.3 * 3 / 5)),
    }
    None
}

/// What one wants to change quickly, and how the machine is.
fn control(p: &mut Pen, at: usize) -> R {
    let all = p.d.controls();
    let plain = p.c.plain();
    let (w, tw, th, gap) = (
        212,
        if plain { 96 } else { 98 },
        if plain { 16 } else { 31 },
        if plain { 8 } else { 4 },
    );
    let down = (all.len() as i32 + 1) / 2;
    let m = p.d.machine.clone();
    let meters: Vec<(&str, f32, String)> = [
        m.load
            .map(|v| ("Processor", v, format!("{:.0}%", v * 100.))),
        m.memory
            .map(|(a, b)| ("Memory", a / b, format!("{a:.1} GB"))),
        m.disk.map(|v| ("Disk", v, format!("{:.0}%", v * 100.))),
    ]
    .into_iter()
    .flatten()
    .collect();
    let h = down * (th + gap) + meters.len() as i32 * if plain { 24 } else { 20 } + 22;
    let mut r = (p.c.w - w - 6, 2 * p.g.ch / p.g.p + 2, w, h);
    if plain {
        r = (r.0 / 4 * 4, r.1 / 8 * 8, w, h);
    }
    p.float(r);
    p.hit(r, Act::Nothing);
    let since = p.d.panel_since.elapsed().as_secs_f32() * 1000.;
    for (i, it) in all.iter().enumerate() {
        let (x, y) = (
            r.0 + 6 + i as i32 % 2 * (tw + gap),
            r.1 + if plain { 8 } else { 6 } + i as i32 / 2 * (th + gap),
        );
        let (here, on) = (i == at, it.icon == "on");
        let act = Act::Control(i);
        let (mut a, mut b) = if on { (GROUND, GROUND) } else { (TOP, if p.paper { QUIET } else { TEXT }) };
        if plain {
            p.c.rect(x, y, tw, th, if on { SEL } else if here { DEEP } else { GROUND });
            if here {
                p.c.text(x, y + 1, ">", if on { GROUND } else { TOP });
            }
        } else {
            // they come one after the other, and give way under the finger
            let come = if p.d.lively() { ((since - i as f32 * 20.) / 170.).clamp(0., 1.) } else { 1. };
            let less = ((1. - over(come)) * 14.) as i32 + (p.pressed(&act) * 2.5).round() as i32;
            let (x, y, tw, th) = (x + less, y + less / 2, tw - 2 * less, th - less / 2 * 2);
            let edge = if here || p.at(&act) || p.paper { TOP } else { QUIET };
            let flip = p.d.flips.iter().rev().find(|f| f.0 == i).map(|f| out(part(f.1, motion::FLIP)));
            p.c.field(x, y, tw, th, if on && flip.is_none() { SEL } else { GROUND }, edge, p.round);
            if let Some(t) = flip.filter(|_| on) {
                // the colour runs in from the left
                p.c.rect(x + 1, y + 2, ((tw - 2) as f32 * t) as i32, th - 4, SEL);
                if t < 0.5 {
                    (a, b) = (TOP, TOP);
                }
            } else if let Some(t) = flip.filter(|_| it.what != Do::Command("settings")) {
                let w = ((tw - 2) as f32 * (1. - t)) as i32;
                p.c.rect(x + 1, y + 2, w, th - 4, if p.paper { LIFT } else { DEEP });
            }
            if here {
                p.c.frame(x + 3, y + 3, tw - 6, th - 6, if on { GROUND } else { TOP });
            }
            if come < 0.5 {
                p.hit((x, y, tw, th), act);
                continue;
            }
        }
        let cut = |t: &str| t.chars().take(14).collect::<String>();
        let (n, l) = (p.say(&cut(&it.name)), p.say(&cut(&it.line)));
        p.c.text(x + 8, y + if plain { 1 } else { 7 }, &n, a);
        p.c.text(x + 8, y + if plain { 9 } else { 17 }, &l, b);
        p.hit((x, y, tw, th), act);
    }
    let mut y = r.1 + if plain { 9 } else { 10 } + down * (th + gap);
    for (name, v, value) in meters {
        let name = p.say(name);
        p.c.text(r.0 + 8, y, &name, TEXT);
        p.c.right(r.0 + w - 8, y, &value, TOP);
        for i in 0..28 {
            let on = (i as f32) < v * 28.;
            p.c.rect(
                r.0 + 8 + i * 7,
                y + 10,
                6,
                4,
                if on {
                    if p.paper {
                        TOP
                    } else {
                        TEXT
                    }
                } else if p.paper {
                    LIFT
                } else {
                    DEEP
                },
            );
        }
        y += if plain { 24 } else { 20 };
    }
    let foot: String = p.d.host.chars().take(32).collect();
    p.c.text(r.0 + 8, y, &foot, if p.paper { QUIET } else { TEXT });
    r
}

fn window(p: &mut Pen, w: &Win, front: bool) -> Option<Cursor> {
    let g = p.g;
    let look = p.d.store.config.look();
    let (x, y, ww, h) = frame_of(w, &g);
    let bar = 2 * g.ch / g.p - 1;
    let r = (x, y, ww, h);
    if p.glass < 2 {
        p.clear(r);
    }
    p.shadow(r);
    let term = matches!(w.inside, Inside::Shell(_));
    let inside = if term { TERM } else { GROUND };
    let edge = if p.paper {
        TOP
    } else if front {
        TEXT
    } else {
        QUIET
    };
    let glass = p.glass == 2 && term;
    if glass {
        p.pane(r, TERM, Some(edge), 0.80);
    } else {
        p.c.field(x, y, ww, h, inside, edge, p.round);
    }
    p.hit(r, Act::Inside(w.id));
    // the edges, a little wider than they look
    for (r, l, q, b) in [
        ((x - 1, y + bar, 4, h - bar), true, false, false),
        ((x + ww - 3, y + bar, 4, h - bar), false, true, false),
        ((x, y + h - 4, ww, 5), false, false, true),
        ((x - 1, y + h - 8, 10, 9), true, false, true),
        ((x + ww - 9, y + h - 8, 10, 9), false, true, true),
    ] {
        p.hit(r, Act::Edge(w.id, l, q, b));
    }

    // the title bar
    let left = look.buttons == "left";
    let bx = |i: i32| {
        if left {
            x + 7 + i * 12
        } else {
            x + ww - 14 - i * 12
        }
    };
    let name = p.say(&w.name);
    let room = ((ww - 90) / 6).max(3) as usize;
    let name: String = if name.chars().count() > room {
        name.chars().take(room - 1).chain(['.']).collect()
    } else {
        name
    };
    let plain = p.c.plain();
    let tx = if look.title == "middle" {
        x + (ww - p.c.wide(&name)) / 2
    } else if left {
        x + 48
    } else {
        x + 9
    };
    let ty = y + (bar - 7) / 2 + 1;
    if p.paper {
        fill_top(p, r, bar, if front && plain { DEEP } else { GROUND }, edge);
        p.c.rect(x, y + bar, ww, 1, TOP);
        if front && !plain {
            for j in (3..bar - 1).step_by(2) {
                p.c.rect(x + 4, y + j, ww - 8, 1, TOP);
            }
            p.c.rect(tx - 5, y + 2, wide(&name) + 10, bar - 3, GROUND);
        }
    } else {
        fill_top(p, r, bar, if front { DEEP } else { LIFT }, edge);
    }
    p.c.text(tx, ty, &name, if front { TOP } else { TEXT });
    p.hit((x, y, ww, bar + 1), Act::Title(w.id));
    for (i, act) in [Act::Close(w.id), Act::Hide(w.id), Act::Full(w.id)]
        .into_iter()
        .enumerate()
    {
        let (i, bx) = (i as i32, bx(i as i32));
        let any = [Act::Close(w.id), Act::Hide(w.id), Act::Full(w.id)].iter().any(|a| p.at(a));
        let over = if plain { p.at(&act) } else { any }; // near one of them, all say what they do
        if plain {
            if front {
                p.c.text(
                    bx,
                    ty,
                    ["x", "-", "+"][i as usize],
                    if over { TEXT } else { TOP },
                );
            }
        } else if p.paper {
            if front {
                p.c.rect(bx - 3, y + 2, 13, bar - 3, GROUND);
                let by = y + (bar - 8) / 2 + 1;
                p.c.frame(bx, by, 8, 8, TOP);
                if over {
                    p.c.rect(bx + 1, by + 1, 6, 6, TOP);
                }
                let l = if over { GROUND } else { TOP };
                match i {
                    0 => p.c.rect(bx + 3, by + 3, 2, 2, l),
                    1 => p.c.rect(bx + 2, by + 5, 4, 1, l),
                    _ => p.c.frame(bx + 2, by + 2, 4, 4, l),
                }
            }
        } else {
            let l = if !front {
                QUIET
            } else {
                [TOP, TEXT, QUIET][i as usize]
            };
            let by = y + (bar - 7) / 2 + 1;
            p.c.rect(bx + 1, by, 5, 7, l);
            p.c.rect(bx, by + 1, 7, 5, l);
            if over {
                match i {
                    0 => p.c.rect(bx + 2, by + 2, 3, 3, GROUND),
                    1 => p.c.rect(bx + 1, by + 3, 5, 1, GROUND),
                    _ => p.c.frame(bx + 1, by + 1, 5, 5, GROUND),
                }
            }
        }
        p.hit((bx - 2, y, 12, bar + 1), act);
    }

    match &w.inside {
        Inside::Shell(t) => {
            let (ix, iy) = inner(w, &g);
            let k = t.draw(&mut p.buf, ix, iy, w.w - 2, w.h - 3, &p.d.colors);
            if glass {
                // the shell's own ground is left out, so that the pane is seen
                let bg = p.d.colors.bg;
                let bg = Color::Rgb(bg[0], bg[1], bg[2]);
                for j in iy.max(0)..(iy + w.h - 3).min(g.rows) {
                    for i in ix.max(0)..(ix + w.w - 2).min(g.cols) {
                        let c = &mut p.buf[(i as u16, j as u16)];
                        if c.bg == bg {
                            c.bg = Color::Reset;
                        }
                    }
                }
            }
            return k.filter(|_| front);
        }
        Inside::Settings { tab, row, catching } => settings_page(
            p,
            w.id,
            (x + 2, y + bar + 2, ww - 4, h - bar - 4),
            *tab,
            *row,
            *catching,
            front,
        ),
        Inside::Web(t) => web(p, w, t, false),
        Inside::Files(f) => folder(p, w.id, f, (x + 1, y + bar + 1, ww - 2, h - bar - 6), front),
        Inside::Machine => machine(p, (x + 8, y + bar + 8, ww - 16, h - bar - 14)),
    }
    None
}

/// A small sign, 9 by 8.
fn sign(name: &str) -> [&'static str; 8] {
    match name {
        "home" => ["....#....", "...###...", "..#####..", ".#######.", "#########", ".###.###.", ".###.###.", ".###.###."],
        "desktop" => ["#########", "#.......#", "#.......#", "#.......#", "#########", "....#....", "..#####..", "........."],
        "down" => ["....#....", "....#....", "....#....", ".#..#..#.", "..#.#.#..", "...###...", "....#....", "#########"],
        "picture" => ["#########", "#.......#", "#.##....#", "#.##..#.#", "#....####", "#.#.#####", "#########", "........."],
        "music" => ["...#####.", "...#...#.", "...#...#.", "...#...#.", ".###.###.", "####.###.", ".##...#..", "........."],
        "disk" => [".#######.", "#.......#", "#.......#", "#########", "#.......#", "#.....#.#", "#########", "........."],
        "trash" => ["...###...", "#########", ".#.....#.", ".#.#.#.#.", ".#.#.#.#.", ".#.#.#.#.", ".#.....#.", ".#######."],
        "notes" => [".#######.", ".#.....#.", ".#.###.#.", ".#.....#.", ".#.###.#.", ".#.....#.", ".#######.", "........."],
        "web" => ["..#####..", ".#..#..#.", "#...#...#", "#########", "#...#...#", ".#..#..#.", "..#####..", "........."],
        "shell" => ["#########", "#.......#", "#.#.....#", "#..#....#", "#.#..##.#", "#.......#", "#########", "........."],
        "files" => [".###.....", "#########", "#########", "#########", "#########", "#########", "#########", "........."],
        "icons" => ["###...###", "###...###", "###...###", ".........", ".........", "###...###", "###...###", "###...###"],
        "list" => ["#.#######", ".........", "#.#######", ".........", ".........", "#.#######", ".........", "#.#######"],
        _ => [".#####...", ".#...##..", ".#...###.", ".#.....#.", ".#.....#.", ".#.....#.", ".#######.", "........."],
    }
}
fn mark(p: &mut Pen, name: &str, x: i32, y: i32, ink: u8) {
    for (j, row) in sign(name).iter().enumerate() {
        for (i, _) in row.bytes().enumerate().filter(|d| d.1 == b'#') {
            p.c.dot(x + i as i32, y + j as i32, ink);
        }
    }
}
/// What does not fit ends in two dots.
fn short(p: &Pen, t: &str, room: i32) -> String {
    if p.c.wide(t) <= room {
        return t.into();
    }
    let most = (room as usize / (p.c.wide("mm") - p.c.wide("m")).max(1) as usize).max(3);
    t.chars().take(most - 2).chain("..".chars()).collect()
}

fn folder(p: &mut Pen, id: u64, f: &Files, (x, y, w, h): R, front: bool) {
    let plain = p.c.plain();
    let quiet = if p.paper { QUIET } else { TEXT };
    let (ground, line) = if p.paper { (GROUND, TOP) } else { (LIFT, QUIET) };
    let soft = if p.paper { LIFT } else { DEEP };
    let list = p.d.store.config.folders.view == "list";
    // above: back, forward, how many there are, and how they are shown
    p.c.rect(x, y, w, TOOLS, ground);
    p.c.rect(x, y + TOOLS - 1, w, 1, line);
    p.hit((x, y, w, TOOLS), Act::Nothing);
    for (k, right) in [(0, false), (1, true)] {
        let (bx, act, can) = (x + 6 + k * 16, Act::Folder(id, k as u8), f.can(!right));
        if can && p.at(&act) {
            p.c.field(bx - 3, y + 2, 15, 13, soft, soft, p.round);
        }
        let ink = if !can { soft } else if p.paper { TOP } else { TEXT };
        if plain {
            p.c.text(bx, y + 1, if right { ">" } else { "<" }, if can { TOP } else { QUIET });
        } else {
            for k in 0..5 {
                p.c.rect(if right { bx + 4 + k } else { bx + 4 - k }, y + 4 + k, 1, 9 - 2 * k, ink);
            }
        }
        p.hit((bx - 4, y, 16, TOOLS), act);
    }
    let n = f.all.len();
    p.c.text(x + 44, y + if plain { 1 } else { 5 }, &if n == 1 { "1 thing".to_string() } else { format!("{n} things") }, quiet);
    for (k, name) in [(2, "icons"), (3, "list")] {
        let (bx, act, on) = (x + w - 42 + (k - 2) * 20, Act::Folder(id, k as u8), list == (k == 3));
        if on || p.at(&act) {
            p.c.field(bx - 4, y + 2, 17, 13, soft, if on { line } else { soft }, p.round);
        }
        if plain {
            p.c.text(bx, y + 1, if k == 2 { "#" } else { "=" }, if on { TOP } else { QUIET });
        } else {
            mark(p, name, bx, y + 4, if on { TOP } else { quiet });
        }
        p.hit((bx - 5, y, 19, TOOLS), act);
    }
    // below: where this folder lies
    let foot = if plain { 16 } else { 15 };
    let fy = y + h - foot;
    p.c.rect(x, fy, w, foot, ground);
    p.c.rect(x, fy, w, 1, line);
    p.hit((x, fy, w, foot), Act::Nothing);
    let crumbs = f.crumbs();
    let wide = |p: &Pen, t: &str| p.c.wide(&t.chars().take(24).collect::<String>()) + 14;
    // the last ones matter most
    let mut from = crumbs.len() - 1;
    let mut all = wide(p, &crumbs[from].0);
    while from > 0 && all + wide(p, &crumbs[from - 1].0) < w - 16 {
        from -= 1;
        all += wide(p, &crumbs[from].0);
    }
    let mut cx = x + 9;
    for (k, (name, _)) in crumbs.iter().enumerate().skip(from) {
        let (last, name, act) = (k + 1 == crumbs.len(), name.chars().take(24).collect::<String>(), Act::Crumb(id, k));
        let nw = p.c.wide(&name);
        if !last && p.at(&act) {
            p.c.field(cx - 3, fy + 2, nw + 6, 11, soft, soft, p.round);
        }
        p.c.text(cx, fy + if plain { 1 } else { 5 }, &name, if last { TOP } else { quiet });
        if !last {
            if plain {
                p.c.text(cx + nw + 2, fy + 1, ">", QUIET);
            } else {
                for j in 0..3 {
                    p.c.rect(cx + nw + 4 + j, fy + 5 + j, 1, 5 - 2 * j, quiet);
                }
            }
        }
        p.hit((cx - 3, fy, nw + 8, foot), act);
        cx += nw + 14;
    }
    let (mut x, y, mut w, h) = (x, y + TOOLS, w, h - TOOLS - foot);
    // at the side: places
    if w >= 250 {
        let (side, step) = (88, if plain { 16 } else { 15 });
        p.c.rect(x, y, side, h, ground);
        p.c.rect(x + side - 1, y, 1, h, line);
        p.hit((x, y, side, h), Act::Nothing);
        p.c.text(x + 8, y + if plain { 0 } else { 5 }, "Places", quiet);
        for (k, e) in f.places.iter().enumerate() {
            let (ry, act, here) = (y + 16 + k as i32 * step, Act::Place(id, k), e.to == f.dir);
            if ry + step > y + h {
                break;
            }
            if here || p.at(&act) {
                p.c.field(x + 4, ry, side - 9, step - 1, soft, if here { line } else { soft }, p.round);
            }
            if !plain {
                mark(p, e.sign, x + 9, ry + 3, if here { TOP } else { quiet });
            }
            p.c.text(x + if plain { 8 } else { 23 }, ry + if plain { 0 } else { 4 }, e.name, if here || p.paper { TOP } else { TEXT });
            p.hit((x, ry, side - 1, step), act);
        }
        x += side;
        w -= side;
    }
    f.across.set(if list { 1 } else { across(w) as usize });
    if let Some(t) = &f.trouble {
        p.c.middle(x, y + h / 2, w, t, quiet);
        return;
    }
    if n == 0 {
        p.c.middle(x, y + h / 2, w, "Nothing in here", quiet);
        return;
    }
    let bar = |p: &mut Pen, first: usize, fit: usize, rows: usize, top: i32| {
        if rows > fit {
            let all = y + h - 3 - top;
            let b = (all * fit as i32 / rows as i32).max(8);
            let a = (all - b) * first as i32 / (rows - fit).max(1) as i32;
            p.c.rect(x + w - 4, top + a, 2, b, QUIET);
        }
    };
    // the chosen one is always seen
    let see = |row: usize, fit: usize, rows: usize| (row + 1).saturating_sub(fit).max(row.saturating_sub(fit / 2).min(rows.saturating_sub(fit)));
    if list {
        let step = if plain { 16 } else { 14 };
        let (date, size, sort) = (w >= 170, w >= 230, w >= 290);
        // from the right: kind, size, when it was changed
        let sx = x + w - 10 - if sort { 52 } else { 0 };
        let dx = sx - if size { 50 } else { 0 };
        let end = dx - if date { 76 } else { 0 };
        let ty = y + if plain { 0 } else { 4 };
        p.c.text(x + 24, ty, "Name", quiet);
        if date {
            p.c.text(end + 6, ty, "Changed", quiet);
        }
        if size {
            p.c.right(sx - 4, ty, "Size", quiet);
        }
        if sort {
            p.c.text(sx + 6, ty, "Kind", quiet);
        }
        if !plain {
            p.c.rect(x, y + 14, w, 1, line);
        }
        let top = y + 16;
        let fit = ((h - 17) / step).max(1) as usize;
        let first = see(f.at, fit, n);
        for (k, e) in f.all.iter().enumerate().skip(first).take(fit) {
            let (ry, on, act) = (top + (k - first) as i32 * step, k == f.at, Act::Row(id, k));
            if on {
                let c = if front { SEL } else { soft };
                p.c.field(x + 4, ry, w - 11, step, c, c, p.round);
            } else if p.at(&act) {
                p.c.field(x + 4, ry, w - 11, step, soft, soft, p.round);
            }
            let (ink, dim) = if on && front { (GROUND, GROUND) } else { (TOP, quiet) };
            if !plain {
                mark(p, e.icon, x + 9, ry + 3, if on && front { GROUND } else { TEXT });
            }
            let ty = ry + if plain { 0 } else { 4 };
            let name = short(p, &e.name, end - x - 26);
            p.c.text(x + 24, ty, &name, ink);
            if date {
                p.c.text(end + 6, ty, &crate::machine::when(e.when), dim);
            }
            if size {
                let s = if e.dir { "--".into() } else { crate::files::size(e.size) };
                p.c.right(sx - 4, ty, &s, dim);
            }
            if sort {
                p.c.text(sx + 6, ty, crate::files::sort(e), dim);
            }
            p.hit((x, ry, w, step), act);
        }
        return bar(p, first, fit, n, top);
    }
    let (cols, step, top) = (across(w), if plain { 56 } else { 54 }, y + 7);
    let fit = ((h - 7) / step).max(1) as usize;
    let rows = n.div_ceil(cols as usize);
    let first = see(f.at / cols as usize, fit, rows);
    let wide_one = w / cols;
    for (k, e) in f.all.iter().enumerate().skip(first * cols as usize).take(fit * cols as usize) {
        let (i, j) = (k as i32 % cols, k as i32 / cols - first as i32);
        let (cx, cy) = (x + i * wide_one + wide_one / 2, top + j * step);
        if p.at(&Act::Row(id, k)) && !plain {
            p.c.field(cx - 21, cy - 4, 42, 38, soft, soft, p.round);
        }
        p.c.icon(cx - 16, cy, &icon(e.icon), 1, p.paper);
        let name = short(p, &e.name, wide_one - 6);
        let ww = p.c.wide(&name);
        let on = k == f.at;
        if on {
            let c = if front { SEL } else { soft };
            p.c.field(cx - ww / 2 - 4, cy + 34, ww + 8, 11, c, c, p.round);
        }
        p.c.text(cx - ww / 2, cy + 36, &name, if on && front { GROUND } else { TOP });
        p.hit((x + i * wide_one, cy - 2, wide_one, step), Act::Row(id, k));
    }
    bar(p, first, fit, rows, top);
}

fn web(p: &mut Pen, w: &Win, t: &Page, alone: bool) {
    let g = p.g;
    let r = page(w, &g, alone);
    let (x, y) = (r.0, r.1 - TOOLS);
    p.c.rect(x, y, r.2, TOOLS, if p.paper { GROUND } else { LIFT });
    p.c.rect(x, y + TOOLS - 1, r.2, 1, if p.paper { TOP } else { QUIET });
    p.hit((x, y, r.2, TOOLS), Act::Nothing);
    let ink = if p.paper { TOP } else { TEXT };
    for (i, right) in [(0, false), (1, true)] {
        let bx = x + 6 + i * 16;
        if p.at(&Act::Web(w.id, i as u8)) {
            p.c.field(bx - 3, y + 2, 15, 13, if p.paper { LIFT } else { DEEP }, if p.paper { LIFT } else { DEEP }, p.round);
        }
        for k in 0..5 {
            p.c.rect(if right { bx + 4 + k } else { bx + 4 - k }, y + 4 + k, 1, 9 - 2 * k, ink);
        }
        p.hit((bx - 4, y, 16, TOOLS), Act::Web(w.id, i as u8));
    }
    // again: a round arrow; while it loads: a cross that ends it
    let bx = x + 38;
    if p.at(&Act::Web(w.id, 2)) {
        p.c.field(bx - 3, y + 2, 15, 13, if p.paper { LIFT } else { DEEP }, if p.paper { LIFT } else { DEEP }, p.round);
    }
    let sign = if t.busy {
        [".........", ".##...##.", "..##.##..", "...###...", "...###...", "..##.##..", ".##...##.", "........."]
    } else {
        ["..####..#", ".#....#.#", "#......##", "#....####", "#........", "#.......#", ".#.....#.", "..#####.."]
    };
    for (j, row) in sign.iter().enumerate() {
        for (i, _) in row.bytes().enumerate().filter(|d| d.1 == b'#') {
            p.c.dot(bx + i as i32, y + 4 + j as i32, ink);
        }
    }
    if t.busy {
        // a light that runs along under the address
        let long = r.2 / 4;
        let t = (p.d.begun.elapsed().as_millis() % 1300) as f32 / 1300.;
        let a = (both(t) * (r.2 + long) as f32) as i32 - long;
        let (a, b) = (a.max(0), (a + long).min(r.2));
        p.c.rect(x + a, y + TOOLS - 2, b - a, 2, if p.paper { TOP } else { TEXT });
    }
    p.hit((bx - 4, y, 16, TOOLS), Act::Web(w.id, 2));
    let (ax, aw) = (x + 54, r.2 - 60);
    p.c.field(ax, y + 2, aw, 13, GROUND, if t.typing.is_some() { TOP } else { QUIET }, p.round);
    p.hit((ax, y, aw, TOOLS), Act::Web(w.id, 3));
    if p.at(&Act::Web(w.id, 3)) && t.typing.is_none() {
        p.c.field(ax, y + 2, aw, 13, GROUND, TOP, p.round);
    }
    let room = ((aw - 20) / 6).max(1) as usize;
    let url = t.url.trim_start_matches("https://").trim_start_matches("www.").trim_end_matches('/');
    match &t.typing {
        Some(s) => {
            let s: String = s.chars().skip(s.chars().count().saturating_sub(room)).collect();
            p.c.text(ax + 5, y + 5, &s, TOP);
            if s.is_empty() {
                p.c.text(ax + 13, y + 5, "An address, or words to look for", QUIET);
            }
            p.c.rect(ax + 6 + s.chars().count() as i32 * 6, y + 4, 5, 9, ink);
        }
        None => {
            p.c.text(ax + 5, y + 5, &url.chars().take(room).collect::<String>(), if t.busy { QUIET } else { TOP });
            if t.busy {
                p.c.text(ax + aw - 22, y + 5, "...", ink);
            }
        }
    }
    match &t.photo {
        Some(f) => p.c.photo(r, f, (r.2 * g.p, r.3 * g.p)),
        None => {
            let t = if t.typing.is_some() { "" } else { "One moment" };
            p.c.middle(r.0, r.1 + r.3 / 2, r.2, t, QUIET);
        }
    }
}

/// Fills a title bar inside its frame, round corners and all.
fn fill_top(p: &mut Pen, (x, y, w, _): R, bar: i32, l: u8, edge: u8) {
    let cut: &[i32] = if p.round { &[5, 3, 2, 1, 1] } else { &[] };
    for j in 1..=bar {
        let c = match (cut.get(j as usize - 1), cut.get(j as usize)) {
            (Some(a), Some(b)) => b + (a - b).max(1),
            (Some(a), None) => (*a).max(1),
            _ => 1,
        };
        for i in x + c..x + w - c {
            p.c.dot(i, y + j, l);
        }
    }
    let _ = edge;
}

fn bar(p: &mut Pen) {
    let (g, d) = (p.g, p.d);
    let h = 2 * g.ch / g.p;
    let w = p.c.w;
    let y = (h - 7) / 2;
    if p.glass > 0 {
        p.pane((0, 0, w, h), GROUND, None, 0.60);
    } else {
        p.clear((0, 0, w, h - 1));
        p.c.rect(0, 0, w, h, GROUND);
    }
    if p.paper {
        p.c.rect(0, h - 1, w, 1, TOP);
    }
    p.hit((0, 0, w, h), Act::Nothing);
    // the sign at the left: a moon, or a small sheet
    if p.c.plain() {
        p.c.text(8, y, "*", TOP);
    } else if p.paper {
        p.c.frame(6, y - 1, 9, 9, TOP);
        p.c.frame(7, y, 7, 7, TOP);
    } else {
        for j in 0..9 {
            for i in 0..9 {
                let (a, b) = ((i - 4) as f32, (j - 4) as f32);
                if a.hypot(b) <= 4.2 && (a - 2.4).hypot(b + 1.4) > 3.6 {
                    p.c.dot(6 + i, y - 1 + j, TOP);
                }
            }
        }
    }
    p.hit((0, 0, 20, h), Act::Bar(0));
    let open = if let Mode::Menu { open, .. } = d.mode {
        Some(open)
    } else {
        None
    };
    let mut x = 20;
    for (i, (name, _)) in d.menus().iter().enumerate() {
        let t = p.say(name);
        let ww = wide(&t);
        if open == Some(i) {
            p.c.rect(x - 1, 0, ww + 10, h - 1, SEL);
        } else if p.at(&Act::Bar(i)) && !p.c.plain() {
            p.c.field(x, 1, ww + 8, h - 3, if p.paper { LIFT } else { DEEP }, if p.paper { LIFT } else { DEEP }, p.round);
        }
        p.c.text(
            x + 4,
            y,
            &t,
            if open == Some(i) {
                GROUND
            } else if i == 0 {
                TOP
            } else {
                TEXT
            },
        );
        p.hit((x - 1, 0, ww + 10, h), Act::Bar(i));
        x += ww + 10;
    }
    // at the right: what is known without asking, as long as there is room
    let c = &d.store.config.bar;
    let (time, date) = d.clock().clone();
    let mut parts: Vec<(String, u8)> = vec![];
    if c.clock != "off" {
        parts.push((time, TOP));
    }
    if c.date {
        parts.push((date, TOP));
    }
    if let (true, Some(t)) = (c.temperature, d.machine.heat) {
        parts.push((format!("{t} C"), TEXT));
    }
    if let (true, Some(l)) = (c.load, d.machine.load) {
        parts.push((format!("{:.0}%", l * 100.), TEXT));
    }
    let mut r = w - 7;
    for (t, l) in parts {
        let ww = wide(&t);
        if r - ww < x + 50 {
            break;
        }
        let t = p.say(&t);
        p.c.right(r, y, &t, l);
        r -= ww;
        r -= 14;
    }
    if r - 26 > x {
        // two sliders: the control center
        r -= 12;
        let open = matches!(d.mode, Mode::Control { .. });
        if open {
            p.c.rect(r - 4, 0, 20, h - 1, SEL);
        } else if p.at(&Act::Center) && !p.c.plain() {
            p.c.field(r - 4, 1, 20, h - 3, if p.paper { LIFT } else { DEEP }, if p.paper { LIFT } else { DEEP }, p.round);
        }
        let l = if open { GROUND } else { TOP };
        if p.c.plain() {
            p.c.text(r + 4, y, "=", l);
        } else {
            for (j, k) in [(1, 7), (5, 2)] {
                p.c.rect(r, y + j, 12, 1, l);
                p.c.rect(r + k, y + j - 1, 3, 3, l);
            }
        }
        p.hit((r - 5, 0, 22, h), Act::Center);
        r -= 14;
    }
    if c.spaces && r - 44 > x {
        r -= 40;
        for i in 0..4 {
            let sx = if p.c.plain() { r / 4 * 4 + i * 8 } else { r + i * 10 };
            let used = d.wins.iter().any(|w| w.space == i as usize);
            if p.c.plain() {
                let (n, on) = ((i + 1).to_string(), d.space == i as usize);
                p.c.text(
                    sx,
                    y,
                    &n,
                    if on {
                        TOP
                    } else if used {
                        TEXT
                    } else {
                        QUIET
                    },
                );
            } else if d.space == i as usize {
                p.c.rect(sx, y, 6, 7, if p.paper { TOP } else { TEXT });
            } else {
                p.c.frame(sx, y, 6, 7, if p.at(&Act::Space(i as usize)) { TOP } else { QUIET });
                if used {
                    p.c.rect(sx + 2, y + 2, 2, 3, QUIET);
                }
            }
            p.hit((sx - 2, 0, 10, h), Act::Space(i as usize));
        }
    }
}

fn dock(p: &mut Pen) {
    let d = p.d;
    let apps = d.dock_apps();
    let c = &d.store.config.dock;
    let n = apps.len() as i32;
    // the trash stands apart
    let apart = |id: &String| d.store.config.apps[id].command == "@trash";
    let last = apps.iter().position(apart).is_some_and(|i| i as i32 == n - 1);
    let gap = 8 * last as i32;
    let front = d.front().map(|i| d.wins[i].icon.clone());
    let up = c.place != "bottom";
    let bar = 2 * p.g.ch / p.g.p;
    let rest = n * 42 + 6 + gap;
    if n == 0 || rest > if up { p.c.h - bar } else { p.c.w } {
        return;
    }
    // as it is at rest: where each one begins
    let first = if up { bar + (p.c.h - bar - rest) / 2 } else { (p.c.w - rest) / 2 };
    let base = |i: usize| (first + 3 + i as i32 * 42 + if last && i as i32 == n - 1 { gap } else { 0 }) as f32;
    // the pointer makes the ones near it larger; they push the others aside, and stay under it themselves
    let hand = (if up { d.pointer.1 } else { d.pointer.0 }) as f32 / p.g.p as f32;
    let size: Vec<f32> = (0..apps.len())
        .map(|i| {
            let far = (hand - base(i) - 21.).abs() / 42. / 2.6;
            let near = if far < 1. { (far * std::f32::consts::FRAC_PI_2).cos().powi(2) } else { 0. };
            let z = 1. + c.grow.clamp(0, 150) as f32 / 100. * d.swell * near;
            // sixteenths: so that a small step of the hand does not change everything
            (z * 16.).round() / 16.
        })
        .collect();
    let left: f32 = (0..apps.len()).map(|i| 42. * (size[i] - 1.) * ((hand - base(i)) / 42.).clamp(0., 1.)).sum();
    let mut place = vec![];
    let mut more = -left;
    for (i, z) in size.iter().enumerate() {
        place.push(base(i) + more);
        more += 42. * (z - 1.);
    }
    let (from, to) = (place[0] as i32 - 3, (place[apps.len() - 1] + 42. * size[apps.len() - 1]) as i32 + 3);
    let (x, y) = match c.place.as_str() {
        "left" => (3, from),
        "right" => (p.c.w - 47, from),
        _ => (from, p.c.h - 48),
    };
    let r = if up { (x, y, 44, to - from) } else { (x, y, to - from, 44) };
    if c.frame {
        let edge = if p.paper { TOP } else { TEXT };
        let fill = if p.paper { GROUND } else { LIFT };
        if p.glass > 0 {
            if p.paper {
                p.shadow(r);
            }
            p.pane(r, fill, Some(edge), 0.50);
        } else {
            p.clear(r);
            if p.paper {
                p.shadow(r);
            }
            p.c.field(r.0, r.1, r.2, r.3, fill, edge, p.round);
        }
    } else {
        p.clear(r);
    }
    p.hit(r, Act::Tray);
    let chosen = match d.mode {
        Mode::Dock { at } => Some(at),
        Mode::Icon { n, .. } => Some(n),
        _ => None,
    };
    let mut names = vec![];
    for (i, id) in apps.iter().enumerate() {
        let a = &d.store.config.apps[id];
        let (at, z) = (place[i], size[i]);
        let wide_one = (42. * z).round() as i32;
        let k = at.round() as i32;
        let (ix, iy) = if up { (x + 1, k) } else { (k, y + 1) };
        let (cell_w, cell_h) = if up { (42, wide_one) } else { (wide_one, 42) };
        let on = chosen == Some(i);
        if last && i as i32 == n - 1 && i > 0 {
            let l = if p.paper { TOP } else { QUIET };
            let (s, long) = (if p.paper { 0 } else { 6 }, if p.paper { 44 } else { 32 });
            if up {
                p.c.rect(x + s, iy - 5, long, 1, l);
            } else {
                p.c.rect(ix - 5, y + s, 1, long, l);
            }
        }
        // on paper the one in front is turned over
        let ink = p.paper && !on && front.as_ref() == Some(&a.icon);
        if ink {
            p.c.rect(ix + 1, iy + 1, cell_w - 2, cell_h - 2, TOP);
        }
        if on {
            p.c.field(ix + 1, iy + 1, cell_w - 2, cell_h - 2, DEEP, TOP, p.round);
        }
        if d.wins.iter().any(|w| w.icon == a.icon) {
            p.c.rect(ix + cell_w / 2 - 2, iy + if up { cell_h - 4 } else { 38 }, 4, 2, if ink { GROUND } else { TOP });
        }
        // a program that starts hops twice, one that is pressed gives way
        let hop = d.hops.iter().rev().find(|h| h.0 == a.icon).map_or(0., |h| {
            let t = part(h.1, motion::HOP);
            (t * std::f32::consts::TAU).sin().abs() * (1. - t) * 13.
        });
        let held = p.pressed(&Act::Dock(i));
        let z2 = z * (1. - 0.16 * held);
        let g = icon(&a.icon);
        let side = 34. * z2;
        let mut top = iy;
        if p.c.plain() || (z2 == 1. && hop < 0.5) {
            p.c.icon(ix + 5, iy + 3, &g, 1, p.paper);
        } else {
            // it stands on the edge of the screen and grows away from it
            let (sx, sy) = match c.place.as_str() {
                "left" => (x as f32 + 5. + hop, at + (wide_one as f32 - side) / 2.),
                "right" => (x as f32 + 39. - side - hop, at + (wide_one as f32 - side) / 2.),
                _ => (at + (wide_one as f32 - side) / 2., y as f32 + 37. - side - hop),
            };
            p.stamp(sx, sy, z2, &g);
            top = sy as i32;
        }
        let hit = match c.place.as_str() {
            "left" => (ix, iy, (side as i32 + 8).max(42), wide_one),
            "right" => (x + 43 - (side as i32 + 8).max(42), iy, (side as i32 + 8).max(42), wide_one),
            _ => (ix, top.min(iy), wide_one, y + 44 - top.min(iy)),
        };
        p.hit(hit, Act::Dock(i));
        let menu = matches!(d.mode, Mode::Icon { .. });
        if !menu && (on || (c.labels && d.over == Some(Act::Dock(i)))) {
            let t = p.say(&a.name);
            let w = wide(&t) + 9;
            let grown = (34. * (z - 1.)) as i32;
            names.push((
                t,
                match c.place.as_str() {
                    "left" => (x + 50 + grown, iy + cell_h / 2 - 7, w, 13),
                    "right" => (x - w - 6 - grown, iy + cell_h / 2 - 7, w, 13),
                    _ => (ix + cell_w / 2 - w / 2, y - 17 - (grown - 2).max(0), w, 13),
                },
            ));
        }
    }
    for (t, r) in names {
        p.clear(r);
        p.c.field(r.0, r.1, r.2, r.3, SEL, SEL, p.round);
        p.c.text(r.0 + 5, r.1 + 3, &t, GROUND);
    }
}

fn menu(p: &mut Pen, open: usize, at: usize) -> R {
    let menus = p.d.menus();
    let x = 19 + menus[..open].iter().map(|m| wide(m.0) + 10).sum::<i32>();
    let rows = &menus[open].1;
    let (w, h) = rows_size(p, rows);
    let y = 2 * p.g.ch / p.g.p - if p.c.plain() { 3 } else { 1 };
    let r = (x.min(p.c.w - w), y, w, h);
    menu_rows(p, r, rows, at);
    r
}
/// What an icon of the dock can do, beside it.
fn icon_menu(p: &mut Pen, n: usize, at: usize) -> Option<R> {
    let i = p.hits.iter().find(|h| h.act == Act::Dock(n))?.r;
    let tray = p.hits.iter().find(|h| h.act == Act::Tray)?.r;
    let rows = p.d.icon_menu(n);
    let (w, h) = rows_size(p, &rows);
    let gap = 8;
    let (mx, my) = (i.0 + i.2 / 2, i.1 + i.3 / 2);
    let mut r = match p.d.store.config.dock.place.as_str() {
        "left" => (tray.0 + tray.2 + gap, my - h / 2, w, h),
        "right" => (tray.0 - w - gap, my - h / 2, w, h),
        _ => (mx - w / 2, tray.1.min(i.1) - h - gap, w, h),
    };
    r.0 = r.0.clamp(2, (p.c.w - w - 2).max(2));
    r.1 = r.1.clamp(2 * p.g.ch / p.g.p, (p.c.h - h - 2).max(1));
    if p.c.plain() {
        r = (r.0 / 4 * 4, r.1 / 8 * 8, w, h);
    }
    menu_rows(p, r, &rows, at);
    // a tip that shows which icon is meant
    if p.d.store.config.dock.place == "bottom" && !p.c.plain() {
        let (y, l) = (r.1 + h, if p.paper { TOP } else { TEXT });
        for k in 0..5 {
            p.c.rect(mx - 5 + k, y + k - 1, 11 - 2 * k, 1, l);
        }
    }
    Some(r)
}
fn rows_size(p: &Pen, rows: &[crate::desk::Item]) -> (i32, i32) {
    let longest = |f: fn(&crate::desk::Item) -> &String| rows.iter().map(|r| wide(f(r))).max().unwrap_or(0);
    let w = longest(|r| &r.name) + longest(|r| &r.line).max(0) + 40;
    (w, rows.len() as i32 * if p.c.plain() { 8 } else { 13 } + 7)
}
fn menu_rows(p: &mut Pen, r: R, rows: &[crate::desk::Item], at: usize) {
    let (_, y, w, _) = r;
    let step = if p.c.plain() { 8 } else { 13 };
    p.float(r);
    p.hit(r, Act::Nothing);
    for (i, it) in rows.iter().enumerate() {
        let ry = y + 3 + i as i32 * step;
        let on = i == at;
        if on {
            p.chosen((r.0 + 3, ry, w - 6, step));
        }
        let (n, l) = (p.say(&it.name), p.say(&it.line));
        p.c.text(r.0 + 10, ry + (step - 7) / 2, &n, if on { GROUND } else { TOP });
        let quiet = if p.paper { QUIET } else { TEXT };
        p.c.right(r.0 + w - 10, ry + (step - 7) / 2, &l, if on { GROUND } else { quiet });
        p.hit((r.0, ry, w, step), Act::Item(i));
    }
}

fn search(p: &mut Pen, text: &str, at: usize) -> R {
    let all = p.d.found(text);
    let w = 300.min(p.c.w - 8);
    let plain = p.c.plain();
    let step = if plain { 16 } else { 25 };
    let h = 38 + (all.len() as i32 * step).max(80);
    let mut r = (
        (p.c.w - w) / 2,
        ((p.c.h - h) / 4).max(2 * p.g.ch / p.g.p + 2),
        w,
        h,
    );
    if plain {
        r = (r.0 / 4 * 4, r.1 / 8 * 8, w, h);
    }
    p.float(r);
    p.hit(r, Act::Nothing);
    let (x, y) = (r.0, r.1);
    p.c.icon(x + 10, y + 8, &lens(), 1, p.paper);
    let shown: String = text
        .chars()
        .skip(text.chars().count().saturating_sub(20))
        .collect();
    p.c.text_k(x + 34, y + if plain { 5 } else { 9 }, &shown, TOP, 2);
    let end = if plain { p.c.wide(&shown) } else { shown.chars().count() as i32 * 12 };
    p.c.rect(
        x + 34 + end,
        y + 8,
        if plain { 4 } else { 8 },
        if plain { 8 } else { 16 },
        if p.paper { QUIET } else { TEXT },
    );
    p.c.rect(x + 1, y + 29, w - 2, 1, if p.paper { TOP } else { QUIET });
    let list = w - 92;
    for (i, it) in all.iter().enumerate() {
        let ry = y + 32 + i as i32 * step;
        let on = i == at;
        if on {
            p.chosen((x + 5, ry, list, step - !plain as i32));
        }
        let room = (list / 6 - 3) as usize;
        let cut = |t: &str| t.chars().take(room).collect::<String>();
        p.c.text(
            x + 12,
            ry + if plain { 1 } else { 4 },
            &cut(&it.name),
            if on { GROUND } else { TOP },
        );
        p.c.text(
            x + 12,
            ry + if plain { 9 } else { 14 },
            &cut(&it.line),
            if on {
                GROUND
            } else if p.paper {
                QUIET
            } else {
                TEXT
            },
        );
        p.hit((x, ry, w, step), Act::Found(i));
    }
    p.c.rect(x + list + 10, y + 36, 1, h - 42, QUIET);
    if let Some(it) = all.get(at) {
        p.c.icon(x + w - 72, y + 42, &icon(&it.icon), 2, p.paper);
    }
    r
}

fn machine(p: &mut Pen, (x, y, w, h): R) {
    let y = if p.c.plain() { y / 8 * 8 } else { y };
    let m = p.d.machine.clone();
    let mut j = y;
    let mut row = |p: &mut Pen, name: &str, value: String, share: Option<f32>| {
        let need = if share.is_some() {
            24
        } else if p.c.plain() {
            16
        } else {
            13
        };
        if j + need > y + h + 6 {
            return;
        }
        let name = p.say(name);
        p.c.text(x, j, &name, TEXT);
        p.c.right(x + w, j, &value, TOP);
        if let Some(v) = share {
            let n = w / 10;
            for i in 0..n {
                let on = (i as f32) < v * n as f32;
                p.c.rect(
                    x + i * 10,
                    j + 10,
                    9,
                    6,
                    if !on {
                        LIFT
                    } else if p.paper {
                        TOP
                    } else if i as f32 + 1. < v * n as f32 {
                        TEXT
                    } else {
                        TOP
                    },
                );
            }
        }
        j += need;
    };
    if let Some(v) = m.load {
        row(p, "Processor", format!("{:.0}%", v * 100.), Some(v));
    }
    if let Some((a, b)) = m.memory {
        row(p, "Memory", format!("{a:.1} of {b:.1} GB"), Some(a / b));
    }
    if let Some(v) = m.disk {
        row(p, "Disk", format!("{:.0}% full", v * 100.), Some(v));
    }
    if let Some(v) = m.heat {
        row(p, "Temperature", format!("{v} C"), None);
    }
    if let Some(s) = m.up {
        let (d, h, m) = (s / 86400, s / 3600 % 24, s / 60 % 60);
        row(
            p,
            "Running for",
            if d > 0 {
                format!("{d} days {h} h")
            } else {
                format!("{h} h {m} min")
            },
            None,
        );
    }
}

fn settings_page(
    p: &mut Pen,
    id: u64,
    (x, y, w, h): R,
    tab: usize,
    row: usize,
    catching: bool,
    front: bool,
) {
    let d = p.d;
    let plain = p.c.plain();
    let (y, h) = if plain {
        ((y + 7) / 8 * 8, h - 8)
    } else {
        (y, h)
    };
    // the tabs
    let mut tx = x + 5;
    for (i, t) in settings::TABS.iter().enumerate() {
        let t = p.say(t);
        let ww = wide(&t) + 9;
        let on = i == tab;
        if plain {
            p.c.rect(tx, y, ww, 8, if on { SEL } else { LIFT });
        } else {
            p.c.field(
                tx,
                y + 3,
                ww,
                13,
                if on { SEL } else { LIFT },
                if on { SEL } else if p.at(&Act::Tab(id, i)) { TOP } else { LIFT },
                p.round,
            );
        }
        p.c.text(
            tx + 5,
            y + if plain { 1 } else { 6 },
            &t,
            if on { GROUND } else { TEXT },
        );
        p.hit((tx - 1, y, ww + 3, 19), Act::Tab(id, i));
        tx += ww + 3;
    }
    p.c.rect(
        x + 2,
        y + 20,
        if plain { 0 } else { w - 4 },
        1,
        if p.paper { TOP } else { QUIET },
    );
    // at the left the rows, at the right one drawing that shows what they do
    let side = if w > 270 { 92 } else { 0 };
    let list = w - side - 8;
    let (y0, step) = (y + if plain { 16 } else { 24 }, if plain { 24 } else { 23 });
    let foot = 14;
    let fit = ((h - 24 - foot) / step).max(1) as usize;
    let rows = settings::rows(tab, &d.store);
    let row = row.min(rows.len().saturating_sub(1));
    let first = row.saturating_sub(fit - 1).max(
        (row + fit / 2 + 1)
            .saturating_sub(fit)
            .min(rows.len().saturating_sub(fit)),
    );
    for (k, (i, r)) in rows.iter().enumerate().skip(first).take(fit).enumerate() {
        let ry = y0 + k as i32 * step;
        let on = i == row;
        if on {
            if plain {
                p.c.rect(x + 4, ry, list, 16, if p.paper { LIFT } else { DEEP });
            } else if p.paper {
                p.c.field(x + 4, ry, list, step - 1, GROUND, TOP, p.round);
            } else {
                p.c.field(
                    x + 4,
                    ry,
                    list,
                    step - 1,
                    if front { DEEP } else { LIFT },
                    if front { TEXT } else { QUIET },
                    p.round,
                );
            }
        } else if p.at(&Act::Row(id, i)) && !plain {
            p.c.field(x + 4, ry, list, step - 1, if p.paper { MIST } else { LIFT }, if p.paper { MIST } else { LIFT }, p.round);
        } else if k > 0 && i != row + 1 && !plain {
            p.c.rect(x + 10, ry - 1, list - 12, 1, LIFT);
        }
        let changed = !r.path.is_empty() && d.store.changed(&r.path);
        if changed && plain {
            p.c.text(x + 8, ry + 1, "*", TOP);
        } else if changed {
            p.c.rect(x + 8, ry + 5, 3, 3, TOP); // set on this machine
        }
        let name = p.say(&r.name);
        p.c.text(x + 14, ry + if plain { 1 } else { 3 }, &name, TOP);
        p.hit((x + 4, ry, list, step), Act::Row(id, i));
        let v = settings::value(r, &d.store);
        let v = if on && catching {
            "press keys".to_string()
        } else {
            p.say(&v)
        };
        let v: String = v.chars().take(18).collect();
        let vw = 108.min(list / 2);
        let vx = x + list - vw;
        let quiet = if on && !p.paper {
            TOP
        } else if p.paper {
            QUIET
        } else {
            TEXT
        };
        let room = ((list - vw - 16) / 6).max(0) as usize;
        p.c.text(
            x + 14,
            ry + if plain { 9 } else { 12 },
            &r.line.chars().take(room).collect::<String>(),
            quiet,
        );
        match r.kind {
            Kind::Choice(_) => {
                let (cap, l) = if p.paper {
                    (TOP, GROUND)
                } else if on {
                    (SEL, GROUND)
                } else {
                    (LIFT, TEXT)
                };
                p.c.arrow(vx, ry + 5, false, cap, l);
                p.c.arrow(vx + vw - 13, ry + 5, true, cap, l);
                p.c.middle(vx + 11, ry + if plain { 3 } else { 7 }, vw - 24, &v, TOP);
                p.hit((vx - 5, ry, 24, step), Act::Step(id, i, -1));
                p.hit((vx + 19, ry, vw - 12, step), Act::Step(id, i, 1));
            }
            _ if plain => p.c.right(vx + vw - 2, ry + 3, &v, TOP),
            _ => {
                let cap = p.c.wide(&v) + 9;
                let fx = vx + vw - cap - 2;
                p.c.field(
                    fx,
                    ry + 4,
                    cap,
                    13,
                    if p.paper { GROUND } else { LIFT },
                    if p.paper { TOP } else { QUIET },
                    p.round,
                );
                p.c.text(fx + 5, ry + 7, &v, TOP);
            }
        }
    }
    if rows.len() > fit {
        // how far down it goes
        let all = fit as i32 * step - 2;
        let (a, b) = (
            all * first as i32 / rows.len() as i32,
            (all * fit as i32 / rows.len() as i32).max(6),
        );
        p.c.rect(x + list + 6, y0, 1, all, LIFT);
        p.c.rect(x + list + 5, y0 + a, 3, b, QUIET);
    }
    if side > 0 {
        preview(p, (x + w - side + 6, y0 + 4, side - 12, 60));
        let t = match tab {
            0 => small(if p.paper { "paper" } else { "night" }),
            _ => settings::TABS[tab].to_string(),
        };
        p.c.middle(
            x + w - side + 6,
            y0 + 70,
            side - 12,
            &p.say(&t),
            if p.paper { QUIET } else { TEXT },
        );
    }
    let hint = if catching {
        "Esc: as it was   Backspace: none"
    } else {
        "Tab page   Arrows choose, change"
    };
    p.c.text(x + 8, y + h - 9, hint, if p.paper { QUIET } else { TEXT });
}

/// The desktop in small, with everything as it is set now.
fn preview(p: &mut Pen, (x, y, w, h): R) {
    let c = &p.d.store.config;
    let ink = if p.paper { TOP } else { TEXT };
    if let Some(wall) = &p.d.paper {
        for j in 0..h {
            for i in 0..w {
                let l = wall.at(i * wall.w / w, j * wall.h / h);
                p.c.dot(x + i, y + j, l);
            }
        }
    }
    p.c.rect(x, y, w, 5, GROUND);
    p.c.rect(x + 3, y + 1, 8, 2, ink);
    if c.bar.clock != "off" {
        p.c.rect(x + w - 10, y + 1, 7, 2, ink);
    }
    let round = p.round;
    let win = |p: &mut Pen, wx: i32, wy: i32, ww: i32, wh: i32, on: bool| {
        if c.look().shadow {
            p.c.rect(wx + 2, wy + 2, ww, wh, SHADE);
        }
        p.c.field(
            wx,
            wy,
            ww,
            wh,
            TERM,
            if on || p.paper { ink } else { QUIET },
            false,
        );
        p.c.rect(
            wx + 1,
            wy + 1,
            ww - 2,
            5,
            if p.paper {
                GROUND
            } else if on {
                DEEP
            } else {
                LIFT
            },
        );
        let bx = if c.look().buttons == "left" {
            wx + 3
        } else {
            wx + ww - 9
        };
        for i in 0..3 {
            p.c.rect(bx + i * 2 + i / 9, wy + 3, 1, 1, TOP);
        }
        let t = if c.look().title == "middle" {
            wx + ww / 2 - 4
        } else {
            wx + 11
        };
        p.c.rect(t, wy + 3, 8, 1, TOP);
        if round {
            let back = if p.paper { LIFT } else { GROUND };
            for (a, b) in [
                (wx, wy),
                (wx + ww - 1, wy),
                (wx, wy + wh - 1),
                (wx + ww - 1, wy + wh - 1),
            ] {
                p.c.dot(a, b, back);
            }
        }
    };
    win(p, x + 6, y + 9, 40, 28, false);
    win(p, x + 27, y + 17, 46, 30, true);
    // the cursor as it will be
    let (cx, cy) = (x + 32, y + 26);
    p.c.rect(cx, cy, 12, 2, QUIET);
    match c.shell.cursor.as_str() {
        "line" => p.c.rect(cx + 14, cy - 1, 1, 5, ink),
        "low" => p.c.rect(cx + 14, cy + 3, 4, 1, ink),
        _ => p.c.rect(cx + 14, cy - 1, 4, 5, ink),
    }
    if c.dock.show != "never" {
        let (l, s) = (34, 7);
        let r = match c.dock.place.as_str() {
            "left" => (x + 1, y + 14, s, l),
            "right" => (x + w - s - 1, y + 14, s, l),
            _ => (x + (w - l) / 2, y + h - s - 1, l, s),
        };
        if c.dock.frame {
            p.c.field(r.0, r.1, r.2, r.3, GROUND, ink, false);
        }
        for i in 0..5 {
            let (a, b) = if r.2 > r.3 {
                (r.0 + 4 + i * 6, r.1 + 2)
            } else {
                (r.0 + 2, r.1 + 4 + i * 6)
            };
            p.c.rect(a, b, 3, 3, ink);
        }
    }
    p.c.frame(x - 1, y - 1, w + 2, h + 2, ink);
}
