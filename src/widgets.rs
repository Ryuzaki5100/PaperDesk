//! What lies on the desktop itself, under the windows, at the right: the weather, the month, what is to be done, how
//! the machine is. A click opens the program behind it.

use crate::{
    apps::{sheet, tick, when},
    days,
    desk::Act,
    draw::{short, Pen},
    motion::over,
    sky::{degrees, kind, large},
    theme::*,
};

pub const APPS: [&str; 4] = ["@weather", "@calendar", "@reminders", "@machine"];
const WIDE: i32 = 136;

pub fn all(p: &mut Pen) {
    let d = p.d;
    let c = d.store.config.widgets.clone();
    if !c.show {
        return;
    }
    let (x0, y0, w, h) = d.area();
    let (cw, ch, g) = (p.g.cw, p.g.ch, p.g.p);
    let x = (x0 + w) * cw / g - WIDE - 8;
    let (mut y, end) = (y0 * ch / g + 7, (y0 + h) * ch / g - 3);
    if x < 120 {
        return; // no room beside the windows
    }
    let plain = p.c.plain();
    let today = days::now().0;
    let weeks = sheet(today).1 as i32;
    let open = d.book.borrow().tasks.iter().filter(|t| !t.done).count() as i32;
    let high = [56, 26 + weeks * 11 + 3, 20 + open.clamp(1, 4) * 13 + if open > 4 { 10 } else { 0 }, 62];
    for (n, on) in [c.weather, c.calendar, c.reminders, c.machine].into_iter().enumerate() {
        let hh = if plain { (high[n] + 7) / 8 * 8 } else { high[n] };
        if !on || y + hh > end {
            continue;
        }
        let y1 = if plain { y / 8 * 8 } else { y };
        // they come in from the side, one after the other, a little too far and back
        let come = p.part(d.widgets_since, 420., n as f32 * 90.);
        let off = ((1. - over(come)) * (WIDE + 12) as f32) as i32;
        y = y1 + hh + if plain { 8 } else { 7 };
        if come <= 0. {
            continue;
        }
        let r = (if plain { x / 4 * 4 } else { x + off }, y1, WIDE, hh);
        p.float(r);
        p.hit(r, Act::Widget(n));
        if p.at(&Act::Widget(n)) && !plain {
            p.c.frame(r.0 + 2, r.1 + 2, r.2 - 4, r.3 - 4, p.soft());
        }
        match n {
            0 => weather(p, r.0, r.1),
            1 => calendar(p, r.0, r.1, today),
            2 => reminders(p, r.0, r.1),
            _ => machine(p, r.0, r.1),
        }
    }
}

fn weather(p: &mut Pen, x: i32, y: i32) {
    let (plain, quiet) = (p.c.plain(), p.quiet());
    let s = p.d.sky.borrow();
    let Some(r) = &s.report else {
        let (a, b) = match (&s.trouble, s.place.is_empty()) {
            (_, true) => ("Weather", "Which town?"),
            (Some(_), _) => (s.place.as_str(), "No weather now"),
            _ => (s.place.as_str(), "One moment"),
        };
        let a = short(p, a, 90);
        p.c.icon(x + 8, y + 12, &crate::canvas::film("partly", p.film(&Act::Widget(0))), 1, p.paper);
        p.c.text(x + 46, y + 16, &a, TOP);
        return p.c.text(x + 46, y + if plain { 24 } else { 29 }, &short(p, b, 84), quiet);
    };
    let (pic, word) = kind(r.code, r.bright);
    p.c.icon(x + 8, y + 12, &crate::canvas::film(pic, p.film(&Act::Widget(0))), 1, p.paper);
    let name = short(p, &r.name, 80);
    p.c.text(x + 48, y + 8, &name, quiet);
    large(p, x + 48, y + if plain { 16 } else { 20 }, r.temp, 2);
    if let Some(t) = r.days.first() {
        p.c.right(x + WIDE - 8, y + if plain { 16 } else { 27 }, &format!("{}/{}", degrees(t.2), degrees(t.3)), quiet);
    }
    let word = short(p, word, 84);
    p.c.text(x + 48, y + 40, &word, TOP);
}

fn calendar(p: &mut Pen, x: i32, y: i32, today: i64) {
    let (plain, quiet) = (p.c.plain(), p.quiet());
    let (_, m, _) = days::civil(today);
    p.c.text(x + 9, y + if plain { 0 } else { 6 }, days::month(m), TOP);
    let (from, weeks) = sheet(today);
    let (step, top) = (17, y + if plain { 16 } else { 26 });
    let line = if plain { 8 } else { 11 };
    for i in 0..7 {
        p.c.middle(x + 9 + i * step, y + if plain { 8 } else { 16 }, step, &days::week(i as i64 - 3)[..1], quiet);
    }
    let b = p.d.book.borrow();
    for i in 0..7 * weeks {
        let d = from + i;
        let (_, mm, dd) = days::civil(d);
        if mm != m {
            continue;
        }
        let (cx, cy) = (x + 9 + (i % 7) as i32 * step, top + (i / 7) as i32 * line);
        // a wave runs through the days under the hand
        let cy = cy - p.film(&Act::Widget(1)).map_or(0, |n| ((n % 16) as i64 == i % 7 + i / 7) as i32 * 2);
        let any = !b.on(d).is_empty();
        if d == today {
            p.c.field(cx + 1, cy - if plain { 0 } else { 2 }, step - 2, if plain { 8 } else { 11 }, SEL, SEL, p.round);
        }
        p.c.middle(cx, cy, step, &dd.to_string(), if d == today { GROUND } else { TOP });
        if any && d != today && !plain {
            p.c.rect(cx + step / 2 - 2, cy + 8, 4, 1, TEXT);
        }
    }
}

fn reminders(p: &mut Pen, x: i32, y: i32) {
    let (plain, quiet) = (p.c.plain(), p.quiet());
    p.c.text(x + 9, y + if plain { 0 } else { 6 }, "Reminders", quiet);
    let b = p.d.book.borrow();
    let all: Vec<usize> = b.order().into_iter().filter(|i| !b.tasks[*i].done).collect();
    let (top, step) = (y + if plain { 8 } else { 18 }, if plain { 8 } else { 13 });
    if all.is_empty() {
        return p.c.text(x + 9, top + if plain { 0 } else { 2 }, "Nothing to do", TOP);
    }
    for (k, i) in all.iter().take(4).enumerate() {
        let ry = top + k as i32 * step;
        let ry = ry - p.film(&Act::Widget(2)).map_or(0, |n| [0, 1, 2, 1][((n + 8 - k as i32) % 8).min(3) as usize]);
        tick(p, x + 9, ry, false, if when(&b.tasks[*i], "24").1 { TOP } else { TEXT });
        let t = short(p, &b.tasks[*i].text, WIDE - 32);
        p.c.text(x + 23, ry + if plain { 0 } else { 1 }, &t, TOP);
    }
    if all.len() > 4 {
        p.c.text(x + 23, top + 4 * step, &format!("{} more", all.len() - 4), quiet);
    }
}

fn machine(p: &mut Pen, x: i32, y: i32) {
    let (plain, quiet, soft, ink) = (p.c.plain(), p.quiet(), p.soft(), p.ink());
    let m = p.d.machine.clone();
    let rows = [("Processor", m.load), ("Memory", m.memory.map(|(a, b)| a / b)), ("Disk", m.disk)];
    for (k, (name, v)) in rows.into_iter().enumerate() {
        let Some(v) = v else { continue };
        let ry = y + if plain { 16 * k as i32 } else { 6 + 18 * k as i32 };
        p.c.text(x + 9, ry, name, quiet);
        p.c.right(x + WIDE - 9, ry, &format!("{:.0}%", v * 100.), TOP);
        p.c.rect(x + 9, ry + 9, WIDE - 18, if plain { 7 } else { 4 }, soft);
        p.c.rect(x + 9, ry + 9, ((WIDE - 18) as f32 * v.clamp(0., 1.)) as i32, if plain { 7 } else { 4 }, ink);
    }
}
