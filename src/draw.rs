//! What the desktop looks like. Two ways of thinking, one set of parts:
//!   night  a dark screen that glows: round fields, a lit frame round the window in front, dithered shadows
//!   paper  ink on paper: hard shadows, striped title bars, outlined icons
//! From the back to the front; whatever is drawn also says what a click there does (`hits`).

use crate::{
    canvas::{icon, lens, picture, wallpaper, wide, Canvas},
    desk::{small, Act, Desk, Hit, Inside, Mode, Win, ZOOM_MS},
    screen::{Cursor, Geo, Screen},
    settings::{self, Kind},
    theme::*,
    files::Files,
    web::Page,
};
use ratatui_core::{buffer::Buffer, layout::Rect, style::Color};

type R = (i32, i32, i32, i32);

struct Pen<'a> {
    c: Canvas,
    buf: Buffer,
    hits: Vec<Hit>,
    g: Geo,
    paper: bool,
    round: bool,
    caps: bool,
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
        self.clear(r);
        self.shadow(r);
        let edge = if self.paper { TOP } else { TEXT };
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
}

pub fn all(d: &mut Desk, s: &mut Screen, soft: bool) -> Vec<u8> {
    let g = d.geo;
    let (paper, look) = (d.store.config.paper(), d.store.config.look().clone());
    if d.paper.is_none() {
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
        d,
    };
    let here = d.here();
    let front = d.front();
    let alone = d.alone();
    let mut cursor = None;
    if let Some(i) = alone {
        cursor = focus(&mut p, &d.wins[i]);
    } else {
        for i in here {
            cursor = window(&mut p, &d.wins[i], Some(i) == front); // only the one in front has one, and it comes last
        }
        if d.dock_seen() {
            dock(&mut p);
        }
        bar(&mut p);
    }
    for z in &d.zooms {
        let t = (z.begun.elapsed().as_millis() as f32 / ZOOM_MS).min(1.);
        let t = 1. - (1. - t).powi(3);
        let mix = |a: i32, b: i32, unit: i32| {
            ((a as f32 + (b - a) as f32 * t) * unit as f32) as i32 / g.p
        };
        let (a, b) = (z.from, z.to);
        p.c.frame(
            mix(a.0, b.0, g.cw),
            mix(a.1, b.1, g.ch),
            mix(a.2, b.2, g.cw).max(4),
            mix(a.3, b.3, g.ch).max(4),
            if paper { TOP } else { TEXT },
        );
    }
    match &d.mode {
        Mode::Menu { open, at } => menu(&mut p, *open, *at),
        Mode::Control { at } => control(&mut p, *at),
        Mode::Search { text, at } => search(&mut p, text, *at),
        _ => {}
    }
    if let Some((t, _)) = &d.note {
        let t: String = t.chars().take(((p.c.w - 24) / 6) as usize).collect();
        let w = wide(&t) + 16;
        let y = 2 * g.ch / g.p + 6;
        let r = (p.c.w - w - 8, y, w, 17);
        p.float(r);
        p.c.text(r.0 + 8, y + 5, &t, TOP);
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
fn control(p: &mut Pen, at: usize) {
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
    for (i, it) in all.iter().enumerate() {
        let (x, y) = (
            r.0 + 6 + i as i32 % 2 * (tw + gap),
            r.1 + if plain { 8 } else { 6 } + i as i32 / 2 * (th + gap),
        );
        let (here, on) = (i == at, it.icon == "on");
        let fill = if on { SEL } else { GROUND };
        if plain {
            p.c.rect(
                x,
                y,
                tw,
                th,
                if on {
                    SEL
                } else if here {
                    DEEP
                } else {
                    GROUND
                },
            );
        } else {
            p.c.field(
                x,
                y,
                tw,
                th,
                fill,
                if here {
                    TOP
                } else if p.paper {
                    TOP
                } else {
                    QUIET
                },
                p.round,
            );
        }
        if here && plain {
            p.c.text(x, y + 1, ">", if on { GROUND } else { TOP });
        } else if here {
            p.c.frame(x + 3, y + 3, tw - 6, th - 6, if on { GROUND } else { TOP });
        }
        let (a, b) = if on {
            (GROUND, GROUND)
        } else {
            (TOP, if p.paper { QUIET } else { TEXT })
        };
        let cut = |t: &str| t.chars().take(14).collect::<String>();
        let (n, l) = (p.say(&cut(&it.name)), p.say(&cut(&it.line)));
        p.c.text(x + 8, y + if plain { 1 } else { 7 }, &n, a);
        p.c.text(x + 8, y + if plain { 9 } else { 17 }, &l, b);
        p.hit((x, y, tw, th), Act::Control(i));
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
}

fn window(p: &mut Pen, w: &Win, front: bool) -> Option<Cursor> {
    let g = p.g;
    let look = p.d.store.config.look();
    let (x, y) = (
        (w.x * g.cw + w.off.0).div_euclid(g.p),
        (w.y * g.ch + w.off.1).div_euclid(g.p),
    );
    let (ww, h) = (w.w * g.cw / g.p, w.h * g.ch / g.p);
    let bar = 2 * g.ch / g.p - 1;
    let r = (x, y, ww, h);
    p.clear(r);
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
    p.c.field(x, y, ww, h, inside, edge, p.round);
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
        let over = p.d.over.as_ref() == Some(&act);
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
            return t
                .draw(&mut p.buf, ix, iy, w.w - 2, w.h - 3, &p.d.colors)
                .filter(|_| front);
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

fn folder(p: &mut Pen, id: u64, f: &Files, (x, y, w, h): R, front: bool) {
    let plain = p.c.plain();
    let quiet = if p.paper { QUIET } else { TEXT };
    let n = f.all.len();
    p.c.text(x + 9, y + 4, &if n == 1 { "1 thing".to_string() } else { format!("{n} things") }, quiet);
    let home = crate::files::home();
    let path = match f.dir.strip_prefix(&home) {
        Ok(r) if r.as_os_str().is_empty() => "~".to_string(),
        Ok(r) => format!("~/{}", r.display()),
        _ => f.dir.display().to_string(),
    };
    let room = ((w - 100) / 6).max(4) as usize;
    let path: String = path.chars().skip(path.chars().count().saturating_sub(room)).collect();
    p.c.right(x + w - 9, y + 4, &path, quiet);
    if !plain {
        p.c.rect(x, y + 14, w, 1, if p.paper { TOP } else { QUIET });
    }
    if let Some(t) = &f.trouble {
        p.c.middle(x, y + h / 2, w, t, quiet);
        return;
    }
    let (cols, step, top) = (across(w + 2), if plain { 56 } else { 54 }, y + 21);
    let fit = ((h - 21) / step).max(1) as usize;
    let row = f.at / cols as usize;
    let rows = n.div_ceil(cols as usize);
    // the chosen one is always seen
    let first = (row + 1).saturating_sub(fit.max(1)).max(row.saturating_sub(fit / 2).min(rows.saturating_sub(fit)));
    let wide_one = w / cols;
    for (k, e) in f.all.iter().enumerate().skip(first * cols as usize).take(fit * cols as usize) {
        let (i, j) = (k as i32 % cols, k as i32 / cols - first as i32);
        let (cx, cy) = (x + i * wide_one + wide_one / 2, top + j * step);
        p.c.icon(cx - 16, cy, &icon(e.icon), 1, p.paper);
        let most = ((wide_one - 6) / 6) as usize;
        let long = e.name.chars().count() > most;
        let name: String = if long { e.name.chars().take(most - 2).chain("..".chars()).collect() } else { e.name.clone() };
        let ww = p.c.wide(&name);
        let on = k == f.at;
        if on && front {
            p.c.field(cx - ww / 2 - 4, cy + 34, ww + 8, 11, SEL, SEL, p.round);
        } else if on {
            p.c.field(cx - ww / 2 - 4, cy + 34, ww + 8, 11, if p.paper { LIFT } else { DEEP }, if p.paper { LIFT } else { DEEP }, p.round);
        }
        p.c.text(cx - ww / 2, cy + 36, &name, if on && front { GROUND } else { TOP });
        p.hit((x + i * wide_one, cy - 2, wide_one, step), Act::Row(id, k));
    }
    if rows > fit {
        let all = h - 24;
        let (a, b) = (all * first as i32 / rows as i32, (all * fit as i32 / rows as i32).max(8));
        p.c.rect(x + w - 4, y + 18 + a, 2, b, QUIET);
    }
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
        for k in 0..5 {
            p.c.rect(if right { bx + 4 + k } else { bx + 4 - k }, y + 4 + k, 1, 9 - 2 * k, ink);
        }
        p.hit((bx - 4, y, 16, TOOLS), Act::Web(w.id, i as u8));
    }
    // again: a ring with a gap and a point
    let bx = x + 38;
    p.c.frame(bx, y + 4, 9, 9, ink);
    p.c.rect(bx + 5, y + 4, 4, 3, if p.paper { GROUND } else { LIFT });
    for k in 0..3 {
        p.c.rect(bx + 5 + k, y + 2 + k, 1, 5 - 2 * k, ink);
    }
    p.hit((bx - 4, y, 16, TOOLS), Act::Web(w.id, 2));
    let (ax, aw) = (x + 54, r.2 - 60);
    p.c.field(ax, y + 2, aw, 13, GROUND, if t.typing.is_some() { TOP } else { QUIET }, p.round);
    p.hit((ax, y, aw, TOOLS), Act::Web(w.id, 3));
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
    p.clear((0, 0, w, h - 1));
    p.c.rect(0, 0, w, h, GROUND);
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
                p.c.frame(sx, y, 6, 7, QUIET);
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
    let gap = 8 * apps.iter().any(apart) as i32;
    let long = n * 42 + 6 + gap;
    let front = d.front().map(|i| d.wins[i].icon.clone());
    let up = c.place != "bottom";
    let bar = 2 * p.g.ch / p.g.p;
    if n == 0 || long > if up { p.c.h - bar } else { p.c.w } {
        return;
    }
    let (x, y) = match c.place.as_str() {
        "left" => (3, bar + (p.c.h - bar - long) / 2),
        "right" => (p.c.w - 47, bar + (p.c.h - bar - long) / 2),
        _ => ((p.c.w - long) / 2, p.c.h - 48),
    };
    let r = if up {
        (x, y, 44, long)
    } else {
        (x, y, long, 44)
    };
    p.clear(r);
    if c.frame {
        if p.paper {
            p.shadow(r);
        }
        let edge = if p.paper { TOP } else { TEXT };
        p.c.field(
            r.0,
            r.1,
            r.2,
            r.3,
            if p.paper { GROUND } else { LIFT },
            edge,
            p.round,
        );
    }
    p.hit(r, Act::Nothing);
    let chosen = if let Mode::Dock { at } = d.mode {
        Some(at)
    } else {
        None
    };
    for (i, id) in apps.iter().enumerate() {
        let a = &d.store.config.apps[id];
        let k = i as i32 * 42 + 3 + if apart(id) { gap } else { 0 };
        let (ix, iy) = if up { (x + 1, y + k) } else { (x + k, y + 1) };
        let on = chosen == Some(i);
        if apart(id) && i > 0 {
            let l = if p.paper { TOP } else { QUIET };
            if up {
                p.c.rect(x + if p.paper { 0 } else { 6 }, iy - 5, if p.paper { 44 } else { 32 }, 1, l);
            } else {
                p.c.rect(ix - 5, y + if p.paper { 0 } else { 6 }, 1, if p.paper { 44 } else { 32 }, l);
            }
        }
        // on paper the one in front is turned over
        let ink = p.paper && !on && front.as_ref() == Some(&a.icon);
        if ink {
            p.c.rect(ix + 1, iy + 1, 40, 40, TOP);
        }
        if on {
            p.c.field(
                ix + 1,
                iy + 1,
                40,
                40,
                if p.paper { DEEP } else { DEEP },
                TOP,
                p.round,
            );
        }
        p.c.icon(ix + 5, iy + 3, &icon(&a.icon), 1, p.paper);
        if d.wins.iter().any(|w| w.icon == a.icon) {
            p.c.rect(ix + 19, iy + 38, 4, 2, if ink { GROUND } else { TOP });
        }
        p.hit((ix, iy, 42, 42), Act::Dock(i));
        if on || (c.labels && d.over == Some(Act::Dock(i))) {
            let t = p.say(&a.name);
            let w = wide(&t) + 9;
            let (lx, ly) = match c.place.as_str() {
                "left" => (x + 50, iy + 14),
                "right" => (x - w - 6, iy + 14),
                _ => (ix + 21 - w / 2, y - 17),
            };
            p.clear((lx, ly, w, 13));
            p.c.field(lx, ly, w, 13, SEL, SEL, p.round);
            p.c.text(lx + 5, ly + 3, &t, GROUND);
        }
    }
}

fn menu(p: &mut Pen, open: usize, at: usize) {
    let menus = p.d.menus();
    let x = 19 + menus[..open].iter().map(|m| wide(m.0) + 10).sum::<i32>();
    let rows = &menus[open].1;
    let longest =
        |f: fn(&crate::desk::Item) -> &String| rows.iter().map(|r| wide(f(r))).max().unwrap_or(0);
    let w = longest(|r| &r.name) + longest(|r| &r.line).max(0) + 40;
    let plain = p.c.plain();
    let step = if plain { 8 } else { 13 };
    let y = 2 * p.g.ch / p.g.p - if plain { 3 } else { 1 };
    let r = (x.min(p.c.w - w), y, w, rows.len() as i32 * step + 7);
    p.float(r);
    p.hit(r, Act::Nothing);
    for (i, it) in rows.iter().enumerate() {
        let ry = y + 3 + i as i32 * step;
        let on = i == at;
        if on {
            p.chosen((r.0 + 3, ry, w - 6, step));
        }
        let (n, l) = (p.say(&it.name), p.say(&it.line));
        p.c.text(
            r.0 + 10,
            ry + (step - 7) / 2,
            &n,
            if on { GROUND } else { TOP },
        );
        p.c.right(
            r.0 + w - 10,
            ry + (step - 7) / 2,
            &l,
            if on {
                GROUND
            } else if p.paper {
                QUIET
            } else {
                TEXT
            },
        );
        p.hit((r.0, ry, w, step), Act::Item(i));
    }
}

fn search(p: &mut Pen, text: &str, at: usize) {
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
                if on { SEL } else { LIFT },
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
