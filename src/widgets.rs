//! What lies on the desktop itself, under the windows. Each one can be taken by the hand and laid anywhere, comes in
//! three sizes, and says with the other button what can be changed. Those that were never moved stand in line at the
//! right.

use crate::{
    apps::{sheet, tick, when},
    config::Widget,
    days,
    desk::{Act, Desk},
    draw::{short, Pen},
    kit::{self, Pic},
    motion::{over, R},
    sky::{degrees, kind, large},
    theme::*,
};

/// Kind, name, the app behind it, and the icon in the gallery.
pub const KINDS: [(&str, &str, &str, &str); 10] = [
    ("weather", "Weather", "@weather", "partly"),
    ("calendar", "Calendar", "@calendar", "calendar"),
    ("reminders", "Reminders", "@reminders", "reminders"),
    ("machine", "Machine", "@machine", "machine"),
    ("clock", "Clock", "", "clock"),
    ("note", "Note", "", "notes"),
    ("music", "Music", "@music", "music"),
    ("picture", "Picture", "", "picture"),
    ("github", "GitHub", "@github", "github"),
    ("pet", "Pet", "", "ghost"),
];
pub fn of(kind: &str) -> (&'static str, &'static str, &'static str, &'static str) {
    KINDS.into_iter().find(|k| k.0 == kind).unwrap_or(KINDS[4])
}
/// How large it is, in our pixels.
pub fn size(d: &Desk, w: &Widget) -> (i32, i32) {
    let n = ["s", "m", "l"].iter().position(|s| *s == w.size).unwrap_or(1);
    let of = |v: [(i32, i32); 3]| v[n];
    let (ww, h) = match w.kind.as_str() {
        "weather" => of([(92, 46), (136, 56), (196, 112)]),
        "calendar" => {
            let weeks = sheet(days::now().0).1 as i32;
            of([(60, 58), (136, 29 + weeks * 11), (136, 29 + weeks * 11 + 46)])
        }
        "reminders" => {
            let open = d.book.borrow().tasks.iter().filter(|t| !t.done).count() as i32;
            let most = if n == 2 { 9 } else { 4 };
            let rows = 20 + open.clamp(1, most) * 13 + if open > most { 10 } else { 0 };
            of([(92, 44), (136, rows), (196, rows)])
        }
        "machine" => of([(92, 32), (136, 62), (196, 108)]),
        "clock" => of([(92, 36), (136, 54), (196, 76)]),
        "note" => of([(92, 62), (136, 86), (196, 134)]),
        "music" => of([(92, 46), (136, 62), (136, 184)]),
        "picture" => of([(92, 72), (136, 104), (196, 150)]),
        "github" => of([(92, 46), (136, 66), (196, 66)]),
        _ => of([(44, 40), (76, 72), (108, 104)]),
    };
    if d.canvas.plain() { ((ww + 3) / 4 * 4, (h + 7) / 8 * 8) } else { (ww, h) }
}
/// Where each one lies.
pub fn places(d: &Desk) -> Vec<(usize, R)> {
    let (x0, y0, w, h) = d.area();
    let g = &d.geo;
    let (ax, ay, aw, ah) = (x0 * g.cw / g.p, y0 * g.ch / g.p, w * g.cw / g.p, h * g.ch / g.p);
    let plain = d.canvas.plain();
    let (mut y, end) = (ay + 7, ay + ah - 3);
    let mut all = vec![];
    for (n, i) in d.store.config.widgets.all().iter().enumerate() {
        let (ww, hh) = size(d, i);
        let mut r = (ax + aw - ww - 8, y, ww, hh);
        if i.x >= 0 && i.y >= 0 {
            r.0 = ax + ((aw - ww).max(0) as i64 * i.x.min(1000) / 1000) as i32;
            r.1 = ay + ((ah - hh).max(0) as i64 * i.y.min(1000) / 1000) as i32;
        } else {
            if y + hh > end || r.0 < 110 {
                continue; // no room for it
            }
            y += hh + if plain { 8 } else { 7 };
        }
        if plain {
            r = (r.0 / 4 * 4, r.1 / 8 * 8, ww, hh);
        }
        all.push((n, r));
    }
    all
}
/// The place as it is written down.
pub fn place(d: &Desk, (x, y): (i32, i32), (w, h): (i32, i32)) -> (i64, i64) {
    let (x0, y0, aw, ah) = d.area();
    let g = &d.geo;
    let (ax, ay, aw, ah) = (x0 * g.cw / g.p, y0 * g.ch / g.p, aw * g.cw / g.p, ah * g.ch / g.p);
    let of = |v: i32, a: i32, room: i32| ((v - a).clamp(0, room.max(0)) as i64 * 1000 + room as i64 / 2) / room.max(1) as i64;
    (of(x, ax, aw - w), of(y, ay, ah - h))
}

pub fn all(p: &mut Pen) {
    let d = p.d;
    if !d.store.config.widgets.show {
        return;
    }
    let list = d.store.config.widgets.all();
    let plain = p.c.plain();
    for (k, (n, r)) in places(d).into_iter().enumerate() {
        if d.lifted().is_some_and(|l| l.0 == Some(n)) {
            continue;
        }
        // they come in from the side, one after the other, a little too far and back
        let come = p.part(d.widgets_since, 420., k as f32 * 70.);
        if come <= 0. {
            continue;
        }
        let off = if plain { 0 } else { ((1. - over(come)) * (p.c.w - r.0) as f32) as i32 };
        one(p, &list[n], (r.0 + off, r.1, r.2, r.3), Some(n));
    }
}
/// One of them; without a number it is only looked at.
pub fn one(p: &mut Pen, w: &Widget, r: R, n: Option<usize>) {
    let n = n.unwrap_or(usize::MAX);
    let act = Act::Widget(n);
    match w.back.as_str() {
        "none" => {}
        "solid" => {
            let (ground, line) = (p.ground(), p.line());
            p.c.field(r.0, r.1, r.2, r.3, ground, line, p.round);
        }
        _ => p.float(r),
    }
    p.hit(r, act.clone());
    if p.at(&act) && !p.c.plain() {
        p.c.frame(r.0 + 2, r.1 + 2, r.2 - 4, r.3 - 4, p.soft());
    }
    match w.kind.as_str() {
        "weather" => weather(p, r, &act),
        "calendar" => calendar(p, r, &act),
        "reminders" => reminders(p, r, &act),
        "machine" => machine(p, r),
        "clock" => clock(p, r),
        "note" => note(p, r, &w.text),
        "music" => music(p, r),
        "picture" => image(p, r, &w.text),
        "github" => github(p, r, &act),
        _ => pet(p, r, &w.text, &act),
    }
}

fn weather(p: &mut Pen, (x, y, w, h): R, act: &Act) {
    let (plain, quiet) = (p.c.plain(), p.quiet());
    let s = p.d.sky.borrow();
    let film = p.film(act);
    let (ix, iy) = if w < 100 { (x + 6, y + 7) } else { (x + 8, y + 12) };
    let Some(r) = &s.report else {
        let (a, b) = match (&s.trouble, s.place.is_empty()) {
            (_, true) => ("Weather", "Which town?"),
            (Some(_), _) => (s.place.as_str(), "No weather now"),
            _ => (s.place.as_str(), "One moment"),
        };
        p.c.icon(ix, iy, &crate::canvas::film("partly", film), 1, p.paper);
        let tx = ix + 38;
        let (a, b) = (short(p, a, x + w - tx - 6), short(p, b, x + w - tx - 6));
        p.c.text(tx, iy + 4, &a, TOP);
        return p.c.text(tx, iy + if plain { 12 } else { 17 }, &b, quiet);
    };
    let (pic, word) = kind(r.code, r.bright);
    p.c.icon(ix, iy, &crate::canvas::film(pic, film), 1, p.paper);
    if w < 100 {
        large(p, x + 46, y + if plain { 8 } else { 9 }, r.temp, 2);
        let name = short(p, &r.name, w - 50);
        return p.c.text(x + 46, y + 30, &name, quiet);
    }
    let name = short(p, &r.name, w - 56);
    p.c.text(x + 48, y + 8, &name, quiet);
    large(p, x + 48, y + if plain { 16 } else { 20 }, r.temp, 2);
    if let Some(t) = r.days.first() {
        p.c.right(x + w - 8, y + if plain { 16 } else { 27 }, &format!("{}/{}", degrees(t.2), degrees(t.3)), quiet);
    }
    let word = short(p, word, w - 52);
    p.c.text(x + 48, y + 40, &word, TOP);
    if h > 100 {
        let step = (w - 12) / 5;
        for (i, t) in r.days.iter().skip(1).take(5).enumerate() {
            let cx = x + 6 + i as i32 * step;
            p.c.middle(cx, y + 56, step, &days::week(t.0)[..3], quiet);
            if !plain {
                p.c.icon(cx + (step - 32) / 2, y + 64, &crate::canvas::film(kind(t.1, true).0, film.map(|k| k + i as i32 * 2)), 1, p.paper);
            }
            p.c.middle(cx, y + 99, step, &degrees(t.2), TOP);
        }
    }
}

fn calendar(p: &mut Pen, (x, y, w, h): R, act: &Act) {
    let (plain, quiet) = (p.c.plain(), p.quiet());
    let today = days::now().0;
    let (_, m, dd) = days::civil(today);
    if w < 100 {
        p.c.middle(x, y + if plain { 0 } else { 8 }, w, &days::week(today)[..3], quiet);
        let t = dd.to_string();
        p.c.text_k(x + (w - t.len() as i32 * if plain { 4 } else { 18 }) / 2, y + if plain { 16 } else { 21 }, &t, TOP, 3);
        return p.c.middle(x, y + 46, w, &days::month(m)[..3], quiet);
    }
    p.c.text(x + 9, y + if plain { 0 } else { 6 }, days::month(m), TOP);
    let (from, weeks) = sheet(today);
    let (step, top) = (17, y + if plain { 16 } else { 26 });
    let line = if plain { 8 } else { 11 };
    for i in 0..7 {
        p.c.middle(x + 9 + i * step, y + if plain { 8 } else { 16 }, step, &days::week(i as i64 - 3)[..1], quiet);
    }
    let b = p.d.book.borrow();
    let film = p.film(act);
    for i in 0..7 * weeks {
        let d = from + i;
        let (_, mm, dd) = days::civil(d);
        if mm != m {
            continue;
        }
        let (cx, cy) = (x + 9 + (i % 7) as i32 * step, top + (i / 7) as i32 * line);
        // a wave runs through the days under the hand
        let cy = cy - film.map_or(0, |n| ((n % 16) as i64 == i % 7 + i / 7) as i32 * 2);
        let any = !b.on(d).is_empty();
        if d == today {
            p.c.field(cx + 1, cy - if plain { 0 } else { 2 }, step - 2, if plain { 8 } else { 11 }, SEL, SEL, p.round);
        }
        p.c.middle(cx, cy, step, &dd.to_string(), if d == today { GROUND } else { TOP });
        if any && d != today && !plain {
            p.c.rect(cx + step / 2 - 2, cy + 8, 4, 1, TEXT);
        }
    }
    // the next things that are planned
    let mut ty = top + weeks as i32 * line + 5;
    let mut any = false;
    for d in today..today + 21 {
        for e in b.on(d).into_iter().map(|i| &b.events[i]) {
            if ty + 10 > y + h {
                return;
            }
            let when = if d == today { e.time.clone() } else { days::week(d)[..3].to_string() };
            p.c.text(x + 9, ty, &when, quiet);
            let t = short(p, &e.text, w - 54);
            p.c.text(x + 44, ty, &t, TOP);
            ty += if plain { 8 } else { 12 };
            any = true;
        }
    }
    if !any && ty + 10 < y + h {
        p.c.text(x + 9, ty, "Nothing planned", quiet);
    }
}

fn reminders(p: &mut Pen, (x, y, w, _): R, act: &Act) {
    let (plain, quiet) = (p.c.plain(), p.quiet());
    let b = p.d.book.borrow();
    let all: Vec<usize> = b.order().into_iter().filter(|i| !b.tasks[*i].done).collect();
    if w < 100 {
        p.icon(x + 6, y + 6, "reminders", p.film(act), 1);
        p.c.text_k(x + 48, y + 8, &all.len().to_string(), TOP, 2);
        return p.c.text(x + 48, y + if plain { 24 } else { 28 }, "to do", quiet);
    }
    p.c.text(x + 9, y + if plain { 0 } else { 6 }, "Reminders", quiet);
    let (top, step) = (y + if plain { 8 } else { 18 }, if plain { 8 } else { 13 });
    if all.is_empty() {
        return p.c.text(x + 9, top + if plain { 0 } else { 2 }, "Nothing to do", TOP);
    }
    let most = if w > 150 { 9 } else { 4 };
    for (k, i) in all.iter().take(most).enumerate() {
        let ry = top + k as i32 * step;
        let ry = ry - p.film(act).map_or(0, |n| [0, 1, 2, 1][((n + 8 - k as i32) % 8).clamp(0, 3) as usize]);
        tick(p, x + 9, ry, false, if when(&b.tasks[*i], "24").1 { TOP } else { TEXT });
        let t = short(p, &b.tasks[*i].text, w - 32);
        p.c.text(x + 23, ry + if plain { 0 } else { 1 }, &t, TOP);
    }
    if all.len() > most {
        p.c.text(x + 23, top + most as i32 * step, &format!("{} more", all.len() - most), quiet);
    }
}

fn machine(p: &mut Pen, (x, y, w, h): R) {
    let (plain, quiet, soft, ink) = (p.c.plain(), p.quiet(), p.soft(), p.ink());
    let m = p.d.machine.clone();
    let rows = [("Processor", m.load), ("Memory", m.memory.map(|(a, b)| a / b)), ("Disk", m.disk)];
    let few = if w < 100 { 1 } else { 3 };
    for (k, (name, v)) in rows.into_iter().take(few).enumerate() {
        let Some(v) = v else { continue };
        let ry = y + if plain { 16 * k as i32 } else { 7 + 18 * k as i32 };
        p.c.text(x + 9, ry, if few == 1 { "Load" } else { name }, quiet);
        p.c.right(x + w - 9, ry, &format!("{:.0}%", v * 100.), TOP);
        p.c.rect(x + 9, ry + 9, w - 18, if plain { 7 } else { 4 }, soft);
        p.c.rect(x + 9, ry + 9, ((w - 18) as f32 * v.clamp(0., 1.)) as i32, if plain { 7 } else { 4 }, ink);
    }
    if h > 100 {
        let (low, high) = (y + h - 7, 36.);
        for (i, v) in m.past.iter().rev().take(((w - 18) / 3) as usize).enumerate() {
            let b = ((v * high) as i32).max(1);
            p.c.rect(x + w - 11 - 3 * i as i32, low - b, 2, b, ink);
        }
    }
}

fn clock(p: &mut Pen, (x, y, w, h): R) {
    let how = match p.d.store.config.bar.clock.as_str() { "12" => "12", _ => "24" };
    let (time, date) = crate::machine::clock(how);
    let (t, more) = time.split_once(' ').unwrap_or((&time, ""));
    let k = if w < 100 { 2 } else if w < 150 { 4 } else { 6 };
    let quiet = p.quiet();
    if p.c.plain() {
        p.c.middle(x, y + 8, w, &time, TOP);
        return p.c.middle(x, y + 16, w, &date, quiet);
    }
    let tw = t.len() as i32 * 6 * k - k;
    let extra = if more.is_empty() || k < 4 { 0 } else { 14 };
    let tx = x + (w - tw - extra) / 2;
    let ty = y + if h < 40 { 7 } else { 9 };
    p.c.text_k(tx, ty, t, TOP, k);
    if extra > 0 {
        p.c.text(tx + tw + 3, ty, more, quiet);
    }
    p.c.middle(x, ty + 7 * k + 6, w, &date, quiet);
}

fn note(p: &mut Pen, (x, y, w, h): R, t: &str) {
    let (plain, quiet) = (p.c.plain(), p.quiet());
    let step = if plain { 8 } else { 11 };
    if !plain {
        // a turned corner
        for i in 0..8 {
            p.c.rect(x + w - 9 + i, y + 1, 1, 8 - i, p.soft());
            p.c.rect(x + w - 9 + i, y + 1 + i, 1, 1, p.line());
        }
    }
    let (t, ink) = if t.is_empty() { ("Right click, then write on it", quiet) } else { (t, TOP) };
    let cols = ((w - 18) / if plain { 4 } else { 6 }) as usize;
    for (i, l) in kit::lines(t, cols).iter().enumerate() {
        let ty = y + if plain { 0 } else { 8 } + i as i32 * step;
        if ty + step > y + h {
            return;
        }
        p.c.text(x + 9, ty, l, ink);
    }
}

/// Back, play, on.
pub fn buttons(p: &mut Pen, x: i32, y: i32, plays: bool) {
    for (i, s) in ["first", if plays { "pause" } else { "play" }, "last"].iter().enumerate() {
        let (act, bx) = (Act::Media(i as u8), x + i as i32 * 19);
        if p.at(&act) && !p.c.plain() {
            let (soft, line) = (p.soft(), p.line());
            p.c.field(bx, y, 17, 13, soft, line, p.round);
        }
        let ink = if p.at(&act) || i == 1 { TOP } else { p.ink() };
        crate::draw::mark(p, s, bx + 4, y + 3 - (p.at(&act) && !p.c.plain()) as i32, ink);
        p.hit((bx - 1, y - 2, 19, 17), act);
    }
}
fn music(p: &mut Pen, (x, y, w, h): R) {
    let quiet = p.quiet();
    let d = p.d;
    let m = d.media();
    let (title, by) = m.as_ref().map_or(("Nothing plays".into(), "Music".into()), |m| (m.title.clone(), m.by.clone()));
    let plays = m.as_ref().is_some_and(|m| m.plays);
    let cover = m.as_ref().and_then(|m| m.cover.clone());
    let tall = h > 100;
    let (tx, tw, ty) = if tall {
        crate::music::record(p, (x + if cover.is_some() { 8 } else { 18 }, y + 9, 100), cover.as_ref().map(|c| (&d.pics, c.as_str())), 0.4, 1.);
        (x + 8, w - 16, y + 120)
    } else if w > 100 {
        crate::music::record(p, (x + 7, y + 8, 30), cover.as_ref().map(|c| (&d.pics, c.as_str())), 0.4, 1.);
        (x + 52, w - 58, y + 9)
    } else {
        (x + 8, w - 14, y + 8)
    };
    let (title, by) = (short(p, &title, tw), short(p, &by, tw));
    p.c.text(tx, ty, &title, TOP);
    if w > 100 {
        p.c.text(tx, ty + 11, &by, quiet);
    }
    let by = y + h - if tall { 34 } else { 20 };
    let bx = if w > 100 && !tall { x + 50 } else { x + (w - 55) / 2 };
    buttons(p, bx, by, plays);
    if let Some(m) = m.filter(|m| w > 100 && m.long > 0.) {
        let (a, b, ly) = (x + 9, w - 18, y + h - if tall { 11 } else { 5 });
        let (soft, ink) = (p.soft(), p.ink());
        p.c.rect(a, ly, b, 2, soft);
        p.c.rect(a, ly, ((m.at / m.long).clamp(0., 1.) * b as f64) as i32, 2, ink);
    }
}

fn image(p: &mut Pen, (x, y, w, h): R, at: &str) {
    let quiet = p.quiet();
    let d = p.d;
    let (bw, bh) = (w - 8, h - 8);
    if p.c.plain() {
        return p.c.middle(x, y + h / 2, w, "A picture", quiet);
    }
    let at = at.strip_prefix("~/").map_or(at.to_string(), |r| crate::files::home().join(r).to_string_lossy().to_string());
    let size = (bw * p.g.p, bh * p.g.p);
    match d.pics.get(&at, size, true) {
        Pic::Here(f, _) => p.c.photo((x + 4, y + 4, bw, bh), &f, size),
        _ => {
            p.c.icon(x + w / 2 - 16, y + h / 2 - 22, &crate::canvas::icon("picture"), 1, p.paper);
            p.c.middle(x, y + h / 2 + 14, w, if at.is_empty() { "Right click" } else { "Not there" }, quiet);
        }
    }
}

fn github(p: &mut Pen, (x, y, w, h): R, act: &Act) {
    let quiet = p.quiet();
    let d = p.d;
    let (days, all) = d.garden.clone().unwrap_or_default();
    if days.is_empty() {
        p.icon(x + 6, y + (h - 32) / 2, "github", p.film(act), 1);
        let t = short(p, "Open it once", w - 48);
        return p.c.text(x + 44, y + h / 2 - 4, &t, quiet);
    }
    let t = if w < 100 { crate::kit::count(all) } else { format!("{} this year", crate::kit::count(all)) };
    p.c.text(x + 7, y + 5, &t, TOP);
    garden(p, (x + 7, y + if h < 50 { 15 } else { 17 }, w - 14), &days, if h < 50 { 4 } else { 6 }, p.film(act));
}
/// The days of a year as a garden: the more was done, the brighter.
pub fn garden(p: &mut Pen, (x, y, w): (i32, i32, i32), days: &[u8], step: i32, film: Option<i32>) {
    let cols = (w + 1) / step;
    let from = days.len().saturating_sub((cols * 7) as usize).next_multiple_of(7);
    for (i, v) in days[from.min(days.len())..].iter().enumerate() {
        let (i, j) = ((i / 7) as i32, (i % 7) as i32);
        let wave = film.is_some_and(|n| (n * 2 - i - j).rem_euclid(cols + 12) < 2);
        let l = if wave { TOP } else { [if p.paper { LIFT } else { DEEP }, QUIET, TEXT, if p.paper { TEXT } else { SEL }, TOP][(*v).min(4) as usize] };
        p.c.rect(x + i * step, y + j * step, step - 1, step - 1, l);
    }
}

/// It sleeps until somebody comes, or music plays.
fn pet(p: &mut Pen, (x, y, w, h): R, which: &str, act: &Act) {
    let film = p.film(act);
    let k = if w > 100 { 3 } else if w > 60 { 2 } else { 1 };
    if p.c.plain() {
        return p.c.middle(x, y + h / 2, w, if film.is_some() { "(o.o)" } else { "(-.-)" }, TOP);
    }
    if which == "ghost" {
        return p.c.icon(x + (w - 34 * k) / 2, y + (h - 34 * k) / 2, &crate::canvas::film("ghost", film), k, p.paper);
    }
    p.c.icon(x + (w - 34 * k) / 2, y + (h - 34 * k) / 2, &crate::canvas::film("cat", film), k, p.paper);
}
