//! What moves by itself: windows that come and go, menus that open, icons that hop. And the glass: what lies below, out
//! of focus, under a thin coat of the look's own colour. All of it works on our pixels; letters that stand in the
//! terminal's cells are redrawn in pixels for as long as something passes over them.

use crate::{
    canvas::{glyph, Canvas, Photo},
    screen::Geo,
    theme::{mix, Palette, Rgb},
};
use ratatui_core::{buffer::Buffer, style::Color};
use std::time::Instant;

pub type R = (i32, i32, i32, i32); // in our pixels

pub const OPEN: f32 = 240.;
pub const GENIE: f32 = 300.;
pub const PLACE: f32 = 170.;
pub const CLOSE: f32 = 200.;
pub const PANEL: f32 = 150.;
pub const FADE: f32 = 110.;
pub const HOP: f32 = 700.;
pub const SPARK: f32 = 380.;
pub const FLIP: f32 = 170.;
pub const PRESS: f32 = 130.;
pub const SLIDE: f32 = 260.;

/// Everything that moves is this far on already when it begins (ms): the first picture after a tap has to show something.
const AHEAD: f32 = 22.;
/// How far a thing is that takes so many milliseconds.
pub fn part(begun: Instant, ms: f32) -> f32 {
    ((begun.elapsed().as_secs_f32() * 1000. + AHEAD) / ms).min(1.)
}
/// Quick at first, then gently to its end.
pub fn out(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}
pub fn both(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
/// A little too far, and back.
pub fn over(t: f32) -> f32 {
    let t = t.clamp(0., 1.) - 1.;
    1. + 1.8 * t * t * t + 0.8 * t * t
}
fn lerp(a: i32, b: i32, t: f32) -> f32 {
    a as f32 + (b - a) as f32 * t
}

/// A picture of something of ours; where there is nothing, what lies below is seen.
pub struct Sheet {
    pub w: i32,
    pub h: i32,
    pub dots: Vec<Option<Rgb>>,
}

pub enum Way {
    /// out of the dock, for the first time
    Open,
    /// out of the dock, as it went in
    Show,
    /// from where it was
    Place,
}
pub struct Come {
    pub id: u64,
    pub way: Way,
    pub from: R,
    pub begun: Instant,
}
impl Come {
    pub fn ms(&self) -> f32 {
        match self.way {
            Way::Open => OPEN,
            Way::Show => GENIE,
            Way::Place => PLACE,
        }
    }
}
pub enum Go {
    /// into the dock; at a side it only gets smaller
    Hide(R, bool),
    Close,
    /// away in this direction
    Fade(i32, i32),
}
pub struct Ghost {
    pub sheet: Sheet,
    pub r: R,
    pub go: Go,
    pub begun: Instant,
}
impl Ghost {
    pub fn ms(&self) -> f32 {
        match self.go {
            Go::Hide(..) => GENIE,
            Go::Close => CLOSE,
            Go::Fade(..) => FADE,
        }
    }
}

/// Where a point of the picture comes from: across and down between 0 and 1, and how much of it is there.
pub type From = Option<(f32, f32, f32)>;

/// From one rectangle to another.
pub fn scaled(a: R, b: R, t: f32) -> (R, impl Fn(f32, f32) -> From) {
    let (x, y, w, h) = (lerp(a.0, b.0, t), lerp(a.1, b.1, t), lerp(a.2, b.2, t).max(2.), lerp(a.3, b.3, t).max(2.));
    let r = (x.floor() as i32, y.floor() as i32, w.ceil() as i32 + 1, h.ceil() as i32 + 1);
    (r, move |px, py| Some(((px - x) / w, (py - y) / h, 1.)))
}
/// The lower edge goes first and pulls the rest behind it through a narrowing neck.
pub fn genie(a: R, b: R, t: f32) -> (R, impl Fn(f32, f32) -> From) {
    let (low, up) = (both(t / 0.62), both((t - 0.3) / 0.7));
    let (y0, y1) = (lerp(a.1, b.1, up), lerp(a.1 + a.3, b.1 + b.3, low));
    let h = (y1 - y0).max(1.);
    let (x0, x1) = (a.0.min(b.0), (a.0 + a.2).max(b.0 + b.2));
    let r = (x0, y0.floor() as i32, x1 - x0, h.ceil() as i32 + 1);
    (r, move |px, py| {
        let v = (py - y0) / h;
        let q = both(up + (low - up) * v);
        let (x, w) = (lerp(a.0, b.0, q), lerp(a.2, b.2, q).max(2.));
        Some(((px - x) / w, v, 1.))
    })
}

fn rgb(c: Color) -> Option<Rgb> {
    match c {
        Color::Rgb(r, g, b) => Some([r, g, b]),
        _ => None,
    }
}

/// The part of the screen that takes whole characters around `r`, and no more than there is.
pub fn whole(r: R, g: &Geo, c: &Canvas) -> R {
    let lo = |v: i32, unit: i32| ((v * g.p).div_euclid(unit) * unit).div_euclid(g.p).max(0);
    let hi = |v: i32, unit: i32, most: i32| (((v * g.p + unit - 1).div_euclid(unit) * unit + g.p - 1).div_euclid(g.p)).min(most);
    let (x0, y0) = (lo(r.0, g.cw).min(c.w), lo(r.1, g.ch).min(c.h));
    let (x1, y1) = (hi(r.0 + r.2, g.cw, c.w), hi(r.1 + r.3, g.ch, c.h));
    (x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
}

/// What is seen in a part of the screen, letters and all. `r` has to lie on it.
pub fn seen(c: &Canvas, buf: &Buffer, pal: &Palette, g: &Geo, r: R) -> Vec<Rgb> {
    let mut v = Vec::with_capacity((r.2 * r.3).max(0) as usize);
    for y in r.1..r.1 + r.3 {
        for x in r.0..r.0 + r.2 {
            v.push(c.color(x * g.p, y * g.p, g.p, pal));
        }
    }
    letters(buf, g, r, |i, c| v[i] = c);
    v
}
/// The terminal's letters in our pixels.
fn letters(buf: &Buffer, g: &Geo, r: R, mut put: impl FnMut(usize, Rgb)) {
    let area = *buf.area();
    let (x0, y0) = (r.0 * g.p / g.cw, r.1 * g.p / g.ch);
    let (x1, y1) = (((r.0 + r.2) * g.p / g.cw + 1).min(area.width as i32), ((r.1 + r.3) * g.p / g.ch + 1).min(area.height as i32));
    for j in y0..y1 {
        for i in x0..x1 {
            let k = &buf[(i as u16, j as u16)];
            let bg = rgb(k.bg);
            let l = k.symbol().chars().next().unwrap_or(' ');
            if bg.is_none() && l == ' ' {
                continue;
            }
            let (ax, ay) = (i * g.cw / g.p, j * g.ch / g.p);
            let (w, h) = ((i + 1) * g.cw / g.p - ax, (j + 1) * g.ch / g.p - ay);
            let form = glyph(if l.is_ascii() { l } else { '-' });
            let fg = rgb(k.fg);
            let n = (w - 1).max(1);
            for y in 0..h {
                for x in 0..w {
                    let (px, py) = (ax + x - r.0, ay + y - r.1);
                    if px < 0 || py < 0 || px >= r.2 || py >= r.3 {
                        continue;
                    }
                    let on = l != ' ' && x < n && y < 8 && form[(x * 5 / n).min(4) as usize] >> y & 1 == 1;
                    if let Some(c) = if on { fg } else { bg } {
                        put((py * r.2 + px) as usize, c);
                    }
                }
            }
        }
    }
}
/// The same, where nothing stays nothing: `NONE` on the canvas.
pub const NONE: u8 = 255;
pub fn sheet(c: &Canvas, buf: &Buffer, pal: &Palette, g: &Geo, r: R) -> Sheet {
    let mut dots = Vec::with_capacity((r.2 * r.3).max(0) as usize);
    for y in r.1..r.1 + r.3 {
        for x in r.0..r.0 + r.2 {
            let on = x >= 0 && y >= 0 && x < c.w && y < c.h && c.at(x, y) != NONE;
            dots.push(on.then(|| c.color(x * g.p, y * g.p, g.p, pal)));
        }
    }
    letters(buf, g, r, |i, c| dots[i] = Some(c));
    Sheet { w: r.2, h: r.3, dots }
}

pub fn photo(v: &[Rgb], w: i32, h: i32) -> Photo {
    Photo { w, h, rgb: std::sync::Arc::new(v.as_flattened().to_vec()), ..Default::default() }
}

/// The mean of what is round every point, twice, so that no corners are left.
pub fn blur(v: &mut Vec<Rgb>, w: i32, h: i32, by: i32) {
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 {
        return;
    }
    let mut line = vec![];
    let mut along = |v: &mut Vec<Rgb>, start: usize, step: usize, n: usize| {
        line.clear();
        line.extend((0..n).map(|i| v[start + i * step]));
        let at = |i: i32| line[i.clamp(0, n as i32 - 1) as usize];
        let mut sum = [0i32; 3];
        for i in -by..=by {
            let c = at(i);
            (0..3).for_each(|k| sum[k] += c[k] as i32);
        }
        for i in 0..n {
            v[start + i * step] = std::array::from_fn(|k| (sum[k] / (2 * by + 1)) as u8);
            let (a, b) = (at(i as i32 - by), at(i as i32 + by + 1));
            (0..3).for_each(|k| sum[k] += b[k] as i32 - a[k] as i32);
        }
    };
    for _ in 0..2 {
        (0..h).for_each(|y| along(v, y * w, 1, w));
        (0..w).for_each(|x| along(v, x, w, h));
    }
}

pub fn cuts(h: i32, round: bool) -> &'static [i32] {
    match (round, h < 30) {
        (false, _) => &[0],
        (_, true) => &[2, 1],
        _ => &[5, 3, 2, 1, 1],
    }
}
/// Of a field with a frame, as `Canvas::field` draws it: 0 outside, 1 the frame, 2 inside.
pub fn shape(x: i32, y: i32, w: i32, h: i32, round: bool) -> u8 {
    if x < 0 || y < 0 || x >= w || y >= h {
        return 0;
    }
    let cut = cuts(h, round);
    let n = cut.len() as i32;
    let k = y.min(h - 1 - y);
    let c = if k < n { cut[k as usize] } else { 0 };
    let i = x.min(w - 1 - x);
    if i < c {
        0
    } else if k == 0 || i < c + if k <= n { (cut[k as usize - 1] - c).max(1) } else { 1 } {
        1
    } else {
        2
    }
}

/// What comes out where two pictures are laid over one another.
pub fn melt(a: Rgb, b: Rgb, t: f32) -> Rgb {
    if t >= 1. {
        b
    } else if t <= 0. {
        a
    } else {
        mix(a, b, t).map(|v| v & 0xFC)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ways_begin_and_end_where_they_should() {
        let (a, b) = ((10, 20, 200, 100), (150, 300, 34, 34));
        for (t, r) in [(0., a), (1., b)] {
            for (x, y) in [(0.1, 0.1), (0.5, 0.5), (0.9, 0.9)] {
                let at = (r.0 as f32 + x * r.2 as f32, r.1 as f32 + y * r.3 as f32);
                for f in [scaled(a, b, t).1(at.0, at.1), genie(a, b, t).1(at.0, at.1)] {
                    let (u, v, _) = f.unwrap();
                    assert!((u - x).abs() < 0.02 && (v - y).abs() < 0.02, "{t} {u} {v}");
                }
            }
        }
    }
    #[test]
    fn the_shape_is_the_one_of_a_field() {
        for (w, h, round) in [(60, 40, true), (60, 40, false), (40, 13, true)] {
            let mut c = Canvas::new(w, h, None);
            c.a.fill(9);
            c.field(0, 0, w, h, 2, 1, round);
            for y in 0..h {
                for x in 0..w {
                    let want = match shape(x, y, w, h, round) { 0 => 9, n => n };
                    assert_eq!(c.at(x, y), want, "{x} {y} of {w} {h} {round}");
                }
            }
        }
    }
    #[test]
    fn what_is_even_stays_even() {
        let mut v = vec![[40, 50, 60]; 20 * 9];
        blur(&mut v, 20, 9, 3);
        assert!(v.iter().all(|c| *c == [40, 50, 60]));
    }
}
