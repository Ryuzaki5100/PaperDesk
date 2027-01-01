//! One thing at a time, as on a Mac's stage: the windows one works with stand in the middle, all others wait at the
//! side as small pictures. A click changes them; one that is carried into the middle joins what is there, and a
//! window carried to the side goes there.

use crate::{
    desk::{Act, Desk},
    canvas::Photo,
    draw::Pen,
    motion::{Sheet, R},
    theme::*,
};
use std::{collections::HashMap, time::Instant};

/// The room at the side, in our pixels.
pub const WIDE: i32 = 82;
const PIC: (i32, i32) = (64, 46);

#[derive(Default)]
pub struct Wings {
    /// what stands in the middle of each space
    pub on: [u64; 4],
    /// small pictures of those that wait, and how old they are
    pub seen: HashMap<u64, (Sheet, Instant)>,
}

/// Where the picture of a group is: the n-th of `all`.
pub fn place(d: &Desk, n: usize, all: usize) -> R {
    let (w, h, p) = (d.canvas.w, d.geo.rows * d.geo.ch / d.geo.p, d.geo.p);
    let (_, ay, _, ah) = d.area();
    let (top, high) = (ay * d.geo.ch / p, (ah * d.geo.ch / p).min(h));
    let step = (high / all.max(1) as i32).min(PIC.1 + 20);
    let y = top + (high - step * all as i32) / 2 + step * n as i32 + (step - PIC.1) / 2;
    (if d.store.config.windows.stage_at == "right" { w - PIC.0 - 9 } else { 9 }, y, PIC.0, PIC.1)
}
/// How a window lies in the room of its picture.
fn fit((w, h): (i32, i32), r: R) -> R {
    let k = (r.2 as f32 / w.max(1) as f32).min(r.3 as f32 / h.max(1) as f32);
    let (pw, ph) = ((w as f32 * k) as i32, (h as f32 * k) as i32);
    (r.0 + (r.2 - pw) / 2, r.1 + (r.3 - ph) / 2, pw.max(4), ph.max(4))
}

/// A window as small as it will be: every point is the mean of those it stands for.
pub fn shrink(s: &Sheet, p: i32) -> Sheet {
    let r = fit((s.w, s.h), (0, 0, PIC.0 * p, PIC.1 * p));
    let (w, h) = (r.2, r.3);
    let mut dots = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let (x0, y0) = (x * s.w / w, y * s.h / h);
            let (x1, y1) = (((x + 1) * s.w / w).max(x0 + 1).min(s.w), ((y + 1) * s.h / h).max(y0 + 1).min(s.h));
            let (mut sum, mut n, mut all) = ([0u32; 3], 0, 0);
            for v in y0..y1 {
                for u in x0..x1 {
                    all += 1;
                    if let Some(c) = s.dots[(v * s.w + u) as usize] {
                        (0..3).for_each(|k| sum[k] += c[k] as u32);
                        n += 1;
                    }
                }
            }
            dots.push((n * 2 > all).then(|| sum.map(|v| (v / n) as u8)));
        }
    }
    Sheet { w, h, dots }
}
/// Lays it there, as fine as the terminal can, turned a little away.
fn paste(p: &mut Pen, r: R, s: &Sheet, tilt: f32, right: bool) {
    let k = p.g.p;
    let r = (r.0, r.1, r.2.min(p.c.w - r.0), r.3.min(p.c.h - r.1));
    if r.0 < 0 || r.1 < 0 || r.2 < 2 || r.3 < 2 {
        return;
    }
    let (w, h) = (r.2 * k, r.3 * k);
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let high = 1. - tilt * if right { 1. - u } else { u };
            let v = ((y as f32 + 0.5) / h as f32 - 0.5) / high + 0.5;
            let c = if (0. ..1.).contains(&v) { s.dots[((v * s.h as f32) as i32 * s.w + (u * s.w as f32) as i32) as usize] } else { None };
            rgb.extend(c.unwrap_or_else(|| p.c.color(r.0 * k + x, r.1 * k + y, k, &p.d.pal)));
        }
    }
    p.bare(r);
    p.c.photo(r, &Photo { w, h, rgb: std::sync::Arc::new(rgb), show: (w, h), ..Default::default() }, (w, h));
}

/// `held`: only the one in the hand, which lies over everything, or only the others.
pub fn draw(p: &mut Pen, held: bool) {
    let d = p.d;
    let all = d.waiting();
    let right = d.store.config.windows.stage_at == "right";
    for (n, (group, wins)) in all.iter().enumerate() {
        let to = place(d, n, all.len());
        let y = p.glide(("wing", group), to.1 as f32, 220.).round() as i32;
        let act = Act::Wing(*group);
        let over = p.glide(("wing over", group), p.at(&act) as i32 as f32, 140.);
        let carried = d.wing_held(*group);
        if carried.is_some() != held {
            continue;
        }
        // those of one group lie a little beside each other, at most three
        let most = wins.len().min(3);
        for (k, i) in wins.iter().rev().take(3).rev().enumerate() {
            let w = &d.wins[*i];
            let Some((s, _)) = d.wings.seen.get(&w.id) else { continue };
            let back = (most - 1 - k) as i32;
            let grow = (over * 3.) as i32;
            let room = (to.0 + back * 4 - grow, y - back * 4 - grow, PIC.0 + 2 * grow, PIC.1 + 2 * grow);
            let mut r = fit((s.w, s.h), room);
            if let Some((x, y)) = carried {
                (r.0, r.1) = (x - r.2 / 2, y - r.3 / 2);
            }
            // it is seen a little from the side, until the hand comes
            let tilt = (1. - over) * if carried.is_some() { 0. } else { 0.16 };
            paste(p, r, s, tilt, right);
        }
        // whose it is
        if let Some(i) = wins.last() {
            let (ix, iy) = if let Some((x, y)) = carried { (x - 9, y + 12) } else { (to.0 - 5, y + PIC.1 - 14) };
            p.icon_of(ix, iy, 18, &d.wins[*i].icon);
        }
        p.hit((to.0 - 6, y - 4, PIC.0 + 12, PIC.1 + 10), act);
        if over > 0.5 && carried.is_none() {
            if let Some(i) = wins.last() {
                let t = crate::draw::short(p, &d.wins[*i].name, 130);
                let w = t.chars().count() as i32 * 6 + 8;
                let x = if right { to.0 - w - 6 } else { to.0 + PIC.0 + 8 };
                p.bare((x, y + 16, w, 13));
                p.c.field(x, y + 16, w, 13, if p.paper { TOP } else { SEL }, if p.paper { TOP } else { SEL }, p.round);
                p.c.text(x + 4, y + 19, &t, GROUND);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_and_whole() {
        let s = Sheet { w: 300, h: 100, dots: (0..30000).map(|i| (i % 300 > 2).then_some([9, 9, 9])).collect() };
        let t = shrink(&s, 2);
        assert_eq!((t.w, t.h, t.dots.len()), (128, 42, 128 * 42));
        assert_eq!((t.dots[0], t.dots[5]), (None, Some([9, 9, 9])));
    }
}
