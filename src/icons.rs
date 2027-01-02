//! The apps' icons, twice as fine as everything else: a small cast of characters. Each is one flat, bold shape in one of
//! the theme's colours, with a face and next to nothing else, and a small film of what it does. Where only characters can be shown, and for what has no picture here, canvas.rs has simpler ones.

use crate::{canvas::bayer, colors, theme::*};
use std::{sync::Arc, cell::RefCell, collections::HashMap, f32::consts::TAU, rc::Rc};

/// So many points to a side.
pub const N: i32 = 64;

/// What they are painted with.
#[derive(Clone, Copy, PartialEq)]
pub struct Paints {
    pub red: Rgb,
    pub orange: Rgb,
    pub yellow: Rgb,
    pub green: Rgb,
    pub cyan: Rgb,
    pub blue: Rgb,
    pub violet: Rgb,
    pub white: Rgb,
    pub gray: Rgb,
    pub black: Rgb,
    /// the day of the month, which the calendar shows, and the weekday
    pub today: (i64, i64),
    /// on a light ground what is white needs a line round it
    pub edge: bool,
}
impl Paints {
    /// The theme's own colours, a little fuller, as so small a thing needs it; or all out of its one hue.
    pub fn new(pal: &Palette, s: &Shell, real: bool, today: (i64, i64)) -> Paints {
        let full = |c: Rgb| {
            let [h, s, v] = colors::hsv(c);
            colors::rgb([h, (s * 1.45).min(0.86), v.clamp(0.62, 0.95)])
        };
        let a = &s.ansi;
        let c = |i: u8| pal[i as usize];
        let dark = light(c(GROUND)) < 0.5;
        let (low, high) = if dark { (c(GROUND), c(TOP)) } else { (c(TOP), c(GROUND)) };
        let p = Paints {
            red: full(a[1]), orange: full(mix(a[1], a[3], 0.5)), yellow: full(a[3]), green: full(a[2]), cyan: full(a[6]), blue: full(a[4]), violet: full(a[5]),
            white: mix(high, [255; 3], 0.5), gray: mix(low, high, 0.5), black: mix(low, [0; 3], 0.35), today, edge: !dark,
        };
        if real {
            return p;
        }
        // where what is chosen is as dark as the ink, it is made lighter, but stays of its colour
        let mut main = c(SEL);
        for _ in 0..12 {
            if (light(main) - light(low)).abs() < 0.3 {
                main = mix(main, high, 0.09);
            }
        }
        let one = |t: f32| if t < 0.5 { mix(low, main, t * 2.) } else { mix(main, high, t * 2. - 1.) };
        Paints {
            red: one(0.42), orange: one(0.55), yellow: one(0.74), green: one(0.5), cyan: one(0.62), blue: one(0.46), violet: one(0.38),
            white: mix(high, main, if dark { 0.22 } else { 0. }), gray: one(0.3), black: mix(low, main, 0.14), today, edge: !dark,
        }
    }
}

#[derive(Default)]
pub struct Art {
    pub v: Vec<Option<Rgb>>,
    /// the same for the canvas: where our own, larger pixels are to be, and all points, at the full size and at half of it
    pub on: Vec<bool>,
    pub fine: Arc<Vec<u8>>,
    pub half: Arc<Vec<u8>>,
}
type P = (f32, f32);
#[derive(Clone, Copy, PartialEq)]
enum Mood {
    Open,
    Shut,
    Happy,
}
#[derive(Clone, Copy, PartialEq)]
enum Mouth {
    None,
    Smile,
    Oh,
}
impl Art {
    fn outline(&mut self, c: Rgb) {
        let old = self.v.clone();
        let on = |x: i32, y: i32| x >= 0 && y >= 0 && x < N && y < N && old[(y * N + x) as usize].is_some();
        for k in 0..N * N {
            let (x, y) = (k % N, k / N);
            if on(x, y) && [(1, 0), (-1, 0), (0, 1), (0, -1), (2, 0), (0, 2), (-2, 0), (0, -2)].iter().any(|d| !on(x + d.0, y + d.1)) {
                self.v[k as usize] = Some(c);
            }
        }
    }
    fn done(mut self) -> Art {
        let n = (N / 2) as usize;
        let (mut fine, mut half) = (vec![0; (N * N * 3) as usize], vec![]);
        for k in 0..n * n {
            let at = [0, 1, N as usize, N as usize + 1].map(|d| k / n * 2 * N as usize + k % n * 2 + d);
            let some: Vec<Rgb> = at.iter().filter_map(|i| self.v[*i]).collect();
            self.on.push(some.len() > 1);
            let mid: Rgb = std::array::from_fn(|c| (some.iter().map(|s| s[c] as u32).sum::<u32>() / some.len().max(1) as u32) as u8);
            half.extend(mid);
            for i in at {
                fine[i * 3..i * 3 + 3].copy_from_slice(&self.v[i].unwrap_or(mid));
            }
        }
        (self.fine, self.half) = (Arc::new(fine), Arc::new(half));
        self
    }
    fn each(&mut self, f: impl Fn(f32, f32) -> Option<Rgb>) {
        for j in 0..N {
            for i in 0..N {
                if let Some(c) = f(i as f32 + 0.5, j as f32 + 0.5) {
                    self.v[(j * N + i) as usize] = Some(c);
                }
            }
        }
    }
    /// Only where there is something already.
    fn on(&mut self, f: impl Fn(f32, f32, Rgb) -> Option<Rgb>) {
        for j in 0..N {
            for i in 0..N {
                let k = (j * N + i) as usize;
                if let Some(c) = self.v[k].and_then(|c| f(i as f32 + 0.5, j as f32 + 0.5, c)) {
                    self.v[k] = Some(c);
                }
            }
        }
    }
    fn r(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgb) {
        self.each(|i, j| (i >= x && j >= y && i < x + w && j < y + h).then_some(c));
    }
    /// With round corners.
    fn rr(&mut self, x: f32, y: f32, w: f32, h: f32, k: f32, c: Rgb) {
        self.each(|i, j| round((x, y, w, h), k, i, j).then_some(c));
    }
    fn disc(&mut self, at: P, r: f32, c: Rgb) {
        self.each(|i, j| ((i - at.0).hypot(j - at.1) <= r).then_some(c));
    }
    fn ring(&mut self, at: P, r0: f32, r1: f32, c: Rgb) {
        self.each(|i, j| (r0..=r1).contains(&(i - at.0).hypot(j - at.1)).then_some(c));
    }
    /// A stroke with round ends.
    fn line(&mut self, a: P, b: P, wide: f32, c: Rgb) {
        self.each(|i, j| (away(a, b, (i, j)) <= wide / 2.).then_some(c));
    }
    /// The lower half of a ring, with round ends: a smile.
    fn arc(&mut self, at: P, r: f32, wide: f32, c: Rgb) {
        self.bow(at, r, wide, 1., c);
    }
    fn bow(&mut self, at: P, r: f32, wide: f32, way: f32, c: Rgb) {
        let p = |k: i32| {
            let a = TAU * (0.07 + 0.36 * k as f32 / 10.);
            (at.0 + a.cos() * r, at.1 + a.sin() * r * way)
        };
        (0..10).for_each(|k| self.line(p(k), p(k + 1), wide, c));
    }
    /// Two eyes, so far from the middle between them, and a mouth below: as large as they stand apart.
    fn face(&mut self, at: P, apart: f32, mood: Mood, mouth: Mouth, c: Rgb) {
        let k = apart / 8.;
        for x in [at.0 - apart, at.0 + apart] {
            match mood {
                Mood::Open => self.each(|i, j| (((i - x) / (3.1 * k.max(0.8))).powi(2) + ((j - at.1) / (4.6 * k.max(0.75))).powi(2) <= 1.).then_some(c)),
                Mood::Shut => self.rr(x - 3.6 * k, at.1 - 0.5, 7.2 * k, 2.8, 1.4, c),
                Mood::Happy => self.bow((x, at.1 + 2. * k), 3.8 * k.max(0.7), 2.8, -1., c),
            }
        }
        match mouth {
            Mouth::Smile => self.arc((at.0, at.1 + 6.2 * k), 4.4 * k.max(0.8), 2.8, c),
            Mouth::Oh => self.each(|i, j| (((i - at.0) / (3.2 * k)).powi(2) + ((j - at.1 - 10. * k) / (4. * k)).powi(2) <= 1.).then_some(c)),
            Mouth::None => {}
        }
    }
    /// Wider or narrower, higher or lower, standing where it stands.
    fn soft(&mut self, kx: f32, ky: f32) {
        let old = std::mem::take(&mut self.v);
        self.v = (0..N * N)
            .map(|k| {
                let (x, y) = (((k % N) as f32 + 0.5 - 32.) / kx + 32., 59. - (59. - (k / N) as f32 - 0.5) / ky);
                let (x, y) = (x.floor() as i32, y.floor() as i32);
                if x < 0 || y < 0 || x >= N || y >= N { None } else { old[(y * N + x) as usize] }
            })
            .collect();
    }
    fn poly(&mut self, p: &[P], c: Rgb) {
        self.each(|x, y| {
            let mut on = false;
            for k in 0..p.len() {
                let (a, b) = (p[k], p[(k + 1) % p.len()]);
                if (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0 {
                    on = !on;
                }
            }
            on.then_some(c)
        });
    }
    /// The tile everything lies on: lighter above, in steps as our pixels make them, with a lit edge.
    fn tile(&mut self, top: Rgb, low: Rgb) {
        let r = (2., 2., 60., 60.);
        self.each(|x, y| {
            if !round(r, 14., x, y) {
                return None;
            }
            let t = (y - 2.) / 60. * 3.;
            let t = ((t.floor() + (t.fract() > bayer(x as i32 / 2, y as i32 / 2)) as i32 as f32) / 3.).min(1.);
            let c = mix(top, low, t);
            let edge = !round((4., 4., 56., 56.), 12., x, y);
            Some(if edge && y < 12. { mix(c, [255; 3], 0.3) } else if edge && y > 52. { mix(c, [0; 3], 0.25) } else { c })
        });
    }
    fn text(&mut self, t: &str, x: i32, y: i32, k: i32, c: Rgb) {
        for (n, ch) in t.chars().enumerate() {
            let g = crate::canvas::glyph(ch);
            for (i, col) in g.iter().enumerate() {
                for j in 0..8 {
                    if col >> j & 1 == 1 {
                        self.r((x + (n as i32 * 6 + i as i32) * k) as f32, (y + j * k) as f32, k as f32, k as f32, c);
                    }
                }
            }
        }
    }
}
fn round((x, y, w, h): (f32, f32, f32, f32), k: f32, i: f32, j: f32) -> bool {
    if i < x || j < y || i > x + w || j > y + h {
        return false;
    }
    let (dx, dy) = ((x + k - i).max(i - (x + w - k)).max(0.), (y + k - j).max(j - (y + h - k)).max(0.));
    // a little fuller than a circle
    (dx / k).powf(2.5) + (dy / k).powf(2.5) <= 1.
}
fn away(a: P, b: P, p: P) -> f32 {
    let (d, e) = ((b.0 - a.0, b.1 - a.1), (p.0 - a.0, p.1 - a.1));
    let t = ((d.0 * e.0 + d.1 * e.1) / (d.0 * d.0 + d.1 * d.1).max(0.001)).clamp(0., 1.);
    (e.0 - d.0 * t).hypot(e.1 - d.1 * t)
}

/// The icon; with a step it is in the middle of its film, which goes round.
pub fn paint(name: &str, step: Option<i32>, p: &Paints) -> Option<Art> {
    let mut g = Art { v: vec![None; (N * N) as usize], ..Default::default() };
    let n = step.unwrap_or(0);
    let of = |v: &[i32]| step.map_or(v[0], |n| v[n.max(0) as usize % v.len()]) as f32;
    let t = n as f32;
    let dim = |c: Rgb, by: f32| mix(c, [0; 3], by);
    let lit = |c: Rgb, by: f32| mix(c, [255; 3], by);
    let (ink, soft) = (mix(p.black, p.gray, 0.15), mix(p.white, p.gray, 0.45));
    let blink = step.is_some() && matches!(n % 14, 3 | 4);
    // the darkest of them, where the ground is not dark itself
    let night = if p.edge { mix(p.black, p.gray, 0.16) } else { mix(p.white, p.gray, 0.3) };
    // what can be seen on this colour
    let on = |c: Rgb| if light(c) > 0.5 { mix(p.black, c, 0.08) } else { mix(p.white, c, 0.04) };
    match name {
        "files" => {
            // a folder: a sheet looks out of it
            let up = of(&[3, 4, 6, 9, 11, 11, 11, 9, 6, 4, 3, 3]);
            g.rr(20., 14. - up, 25., 30., 4., dim(p.cyan, 0.12));
            g.r(25., 19. - up, 14., 2.5, dim(p.cyan, 0.4));
            g.r(25., 24. - up, 9., 2.5, dim(p.cyan, 0.4));
            g.rr(5., 14., 24., 20., 6., p.blue);
            g.rr(5., 20., 54., 38., 9., p.blue);
            let look = of(&[0, 0, -2, -3, -3, -2, 0, 2, 3, 3, 1, 0]);
            g.face((32. + look, 37.), 9., if blink { Mood::Shut } else { Mood::Open }, Mouth::Smile, on(p.blue));
        }
        "shell" => {
            // he has a prompt for a face
            let c = if p.edge { night } else { mix(p.gray, p.black, 0.45) };
            g.rr(5., 9., 54., 47., 13., c);
            let (a, w) = (on(c), of(&[14, 14, 0, 0, 14, 14, 0, 0, 5, 9, 14, 14]));
            let x = of(&[0, 0, 0, 1, 2, 2, 1, 0, 0, 0, 0, 0]);
            g.line((17. + x, 23.), (26. + x, 32.), 5.5, a);
            g.line((26. + x, 32.), (17. + x, 41.), 5.5, a);
            if w > 0. {
                g.rr(33., 38.5, w, 5.5, 2.5, lit(p.green, 0.3));
            }
        }
        "editor" => {
            // a pencil who dances on the line he draws
            let far = of(&[10, 0, 3, 6, 9, 12, 15, 18, 15, 12, 11, 10]);
            let x = far - 10.;
            let at = |u: f32, v: f32| (20. + x + (u + v) * 0.7071, 53. + (v - u) * 0.7071);
            let bar = |a: f32, b: f32, w: f32| [at(a, -w), at(b, -w), at(b, w), at(a, w)];
            g.rr(8., 55., 12. + far + 8., 4., 2., p.violet);
            g.poly(&[at(0., 0.), at(15., -9.5), at(15., 9.5)], mix(p.yellow, p.white, 0.55));
            g.poly(&[at(0., 0.), at(6., -3.8), at(6., 3.8)], ink);
            g.poly(&bar(14., 46., 9.5), p.yellow);
            g.poly(&bar(46., 50., 9.5), mix(p.yellow, p.white, 0.55));
            let (a, b) = (at(51., 0.), at(53., 0.));
            g.poly(&bar(50., 54., 9.5), p.red);
            g.disc(a, 9.5, p.red);
            g.disc(b, 8.5, p.red);
            let e = at(33., 0.);
            g.face((e.0 + 0.5, e.1 - 2.), 5., if blink { Mood::Shut } else { Mood::Open }, Mouth::Smile, on(p.yellow));
        }
        "web" => {
            // a small planet, and its moon goes round it
            let a = t * 0.45 + 0.5;
            let at = |a: f32| (32. + a.cos() * 29. * 0.94 + a.sin() * 8. * 0.34, 32. - a.cos() * 29. * 0.34 + a.sin() * 8. * 0.94);
            let ring = mix(p.orange, p.white, 0.15);
            let arc = |g: &mut Art, from: f32| (0..40).for_each(|k| {
                let (a, b) = (from + k as f32 * TAU / 80., from + (k + 1) as f32 * TAU / 80.);
                g.line(at(a), at(b), 3.2, ring);
            });
            arc(&mut g, TAU / 2.);
            let back = a.sin() < 0.;
            if back { g.disc(at(a), 5.2, p.red) }
            g.disc((32., 32.), 20.5, p.cyan);
            g.on(|x, y, c| (c == p.cyan && (x - 27.).hypot(y - 26.) > 23.5).then_some(dim(c, 0.14)));
            g.face((31., 29.), 7.5, if blink { Mood::Shut } else { Mood::Open }, Mouth::Smile, on(p.cyan));
            arc(&mut g, 0.);
            if !back { g.disc(at(a), 5.2, p.red) }
        }
        "notes" => {
            // a sheet with a turned corner; a line is written on its forehead
            g.rr(9., 6., 46., 52., 8., p.yellow);
            g.poly(&[(40., 58.5), (55.5, 43.), (56., 59.)], [0; 3]);
            g.v.iter_mut().for_each(|c| if *c == Some([0; 3]) { *c = None });
            g.poly(&[(40., 58.), (40., 47.), (44., 43.), (55., 43.)], dim(p.yellow, 0.24));
            let far = of(&[28, 0, 6, 12, 18, 24, 28, 28, 28, 28, 28, 28]);
            let l = dim(p.yellow, 0.24);
            g.rr(18., 14., 28., 3.5, 1.7, l);
            if far > 0. { g.rr(18., 14., far, 3.5, 1.7, on(p.yellow)) }
            g.face((30., 32.), 8., if blink { Mood::Shut } else { Mood::Open }, Mouth::Smile, on(p.yellow));
        }
        "calendar" => {
            // the day itself, with two ears
            let hop = of(&[0, 0, -2, -4, -2, 0, 0, -2, -4, -2, 0, 0]);
            for x in [19., 39.] {
                g.rr(x, 4. + if x < 30. { hop / 2. } else { -hop / 2. - 2. }, 6., 14., 3., p.red);
            }
            g.rr(6., 10., 52., 48., 11., p.red);
            let a = on(p.red);
            let w = p.today.0.to_string();
            let wide = w.len() as i32 * 24 - 4;
            g.text(&w, 32 - wide / 2, 14 + (hop / 2.) as i32, 4, a);
            g.arc((32., 47.), 5., 2.6, a);
        }
        "reminders" => {
            // whoever has done it grins
            let c = p.green;
            g.disc((32., 32.), 26., c);
            let far = of(&[10, 0, 0, 2, 5, 8, 10, 10, 10, 10, 10, 10]) / 10.;
            let (a, b, d) = ((20., 37.), (28., 45.), (45., 28.));
            let go = |a: P, b: P, t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            if far > 0. { g.line(a, go(a, b, (far * 3.).min(1.)), 6., on(c)) }
            if far > 0.34 { g.line(b, go(b, d, (far - 0.33) / 0.67), 6., on(c)) }
            let m = if far == 1. { Mood::Happy } else { Mood::Open };
            g.face((28., 21.), 7., m, Mouth::None, on(c));
        }
        "music" => {
            // two who sing together
            let (a, b) = (of(&[0, -3, -5, -2, 0, 1]), of(&[0, 1, 0, -3, -5, -2]));
            let c = p.red;
            g.r(23., 16. + a, 6., 30., c);
            g.r(51., 12. + b, 6., 28., c);
            g.poly(&[(23., 13. + a), (57., 6. + b), (57., 18. + b), (23., 25. + a)], c);
            g.disc((18., 47. + a), 11.5, c);
            g.disc((46., 42. + b), 11.5, c);
            g.face((17., 45.5 + a), 3.8, if n % 14 == 9 { Mood::Shut } else { Mood::Open }, Mouth::None, on(c));
            g.face((45., 40.5 + b), 3.8, if blink { Mood::Shut } else { Mood::Open }, Mouth::None, on(c));
        }
        "books" => {
            // a book that shows its ribbon like a tongue
            let c = p.orange;
            let long = of(&[0, 1, 3, 4, 3, 1, 0, 1, 2, 1, 0, 0]);
            let sway = of(&[0, 0, 1, 2, 1, 0, -1, -2, -1, 0, 0, 0]);
            g.poly(&[(36., 46.), (46., 46.), (46. + sway, 59. + long), (41. + sway, 55. + long), (36. + sway, 59. + long)], p.red);
            g.rr(10., 5., 46., 50., 7., c);
            g.rr(10., 5., 12., 50., 6., dim(c, 0.2));
            g.r(18., 5., 4., 50., dim(c, 0.2));
            g.rr(14., 46., 42., 6., 3., mix(p.white, c, 0.08));
            g.face((38.5, 23.), 7., if blink { Mood::Shut } else { Mood::Open }, Mouth::Smile, on(c));
        }
        "github" => {
            // a cat of our own, whose ears listen
            let c = night;
            let ear = if step.is_some() && n % 9 < 2 { 3. } else { 0. };
            g.poly(&[(8., 34.), (10. - ear, 5. + ear), (31., 18.)], c);
            g.poly(&[(56., 34.), (54. + ear, 5. + ear), (33., 18.)], c);
            g.each(|x, y| (((x - 32.) / 26.).abs().powf(2.4) + ((y - 36.) / 21.5).abs().powf(2.4) <= 1.).then_some(c));
            let a = on(c);
            for x in [21., 43.] {
                if blink { g.rr(x - 5., 33., 10., 3., 1.5, a) } else {
                    g.each(|i, j| (((i - x) / 5.2).powi(2) + ((j - 34.) / 6.2).powi(2) <= 1.).then_some(a));
                    let q = of(&[0, 0, 1, 2, 2, 1, 0, -1, -2, -2, -1, 0]);
                    g.each(|i, j| (((i - x - q) / 1.9).powi(2) + ((j - 34.) / 5.).powi(2) <= 1.).then_some(c));
                }
            }
            g.poly(&[(29., 42.), (35., 42.), (32., 45.5)], p.red);
            g.arc((29.2, 45.), 2.9, 2., a);
            g.arc((34.8, 45.), 2.9, 2., a);
        }
        "spotify" => {
            // somebody who hears nothing but the song
            let c = p.green;
            let nod = of(&[0, 1, 3, 1, 0, 1, 3, 1]);
            let wave = (t * 0.8).sin();
            g.ring((32., 31. + nod), 24., 28.5, night);
            g.on(|_, y, c| (c == night && y > 31. + nod).then_some([0; 3]));
            g.v.iter_mut().for_each(|c| if *c == Some([0; 3]) { *c = None });
            g.disc((32., 35. + nod), 21.5, c);
            for x in [3.5, 49.5] {
                g.rr(x, 25. + nod, 11., 20., 5., night);
            }
            g.face((32. + wave, 33. + nod), 8., Mood::Happy, if n % 8 < 4 { Mouth::Smile } else { Mouth::Oh }, on(c));
        }
        "chat" => {
            // a bubble that has something to say
            let c = lit(p.green, 0.12);
            g.poly(&[(12., 40.), (30., 50.), (9., 60.)], c);
            g.rr(4., 7., 56., 44., 19., c);
            let m = [Mouth::Smile, Mouth::Smile, Mouth::Oh, Mouth::Smile, Mouth::Oh, Mouth::Oh, Mouth::Smile, Mouth::Oh, Mouth::Smile, Mouth::Smile, Mouth::Smile, Mouth::Smile][n.rem_euclid(12) as usize];
            g.face((32., 25.), 9., if blink { Mood::Shut } else { Mood::Open }, m, on(c));
        }
        "machine" => {
            // its heart
            let k = 1. + of(&[0, 8, 4, 0, 6, 2, 0, 0, 0, 0]) / 100.;
            let c = p.red;
            let at = |x: f32, y: f32| ((x - 32.) / k + 32., (y - 32.) / k + 32.);
            g.each(|x, y| {
                let (x, y) = at(x, y);
                let low = y >= 27. && (x - 32.).abs() <= (57. - y) * 0.9 && y > 30.;
                ((x - 19.5).hypot(y - 22.) <= 14.3 || (x - 44.5).hypot(y - 22.) <= 14.3 || low || ((x - 32.).abs() < 12. && (18. ..34.).contains(&y) && y > 18. + 0.) ).then_some(c)
            });
            g.face((32., 27.), 9., if blink { Mood::Shut } else { Mood::Open }, if k > 1.05 { Mouth::Oh } else { Mouth::Smile }, on(c));
        }
        "settings" => {
            // a wheel that turns round its face
            let c = mix(p.gray, p.violet, 0.45);
            let turn = t * 0.1;
            g.each(|x, y| {
                let (d, a) = ((x - 32.).hypot(y - 32.), (y - 32.).atan2(x - 32.) + turn);
                (d <= 23.5 + 5. * ((a * 8.).cos() * 2.2).clamp(-1., 1.)).then_some(c)
            });
            g.disc((32., 32.), 15.5, lit(c, 0.3));
            g.face((32., 30.), 6., if blink { Mood::Shut } else { Mood::Open }, Mouth::Smile, on(lit(c, 0.3)));
        }
        "trash" => {
            // it lifts its lid to see whether there is something
            let up = of(&[0, 3, 6, 8, 8, 6, 3, 0, 0, 0, 0, 0]);
            let c = mix(p.gray, p.white, 0.3);
            g.poly(&[(11., 22.), (53., 22.), (49., 54.), (15., 54.)], c);
            g.rr(15., 48., 34., 11., 5., c);
            g.rr(7., 12. - up, 50., 8., 4., dim(c, 0.3));
            g.rr(25., 7. - up, 14., 8., 3., dim(c, 0.3));
            g.face((32., 35.), 7.5, if blink { Mood::Shut } else { Mood::Open }, if up > 4. { Mouth::Oh } else { Mouth::Smile }, on(c));
        }
        "partly" => {
            // a cloud, and behind it the sun
            let (far, c) = (of(&[0, 1, 2, 3, 4, 3, 2, 1]), lit(p.blue, 0.25));
            g.each(|x, y| {
                let (dx, dy) = (x - 42., y - 21.);
                let (d, a) = (dx.hypot(dy), dy.atan2(dx) + t * 0.1);
                (d <= 12. || (d > 14.5 && d <= 19. && (a * 8.).cos() > 0.3)).then_some(p.yellow)
            });
            for (x, y, r) in [(17., 44., 13.), (31., 35., 16.), (47., 45., 12.)] {
                g.disc((x - far / 2., y), r, c);
            }
            g.rr(8. - far / 2., 42., 48., 15., 7.5, c);
            g.face((31. - far / 2., 41.), 7.5, if blink { Mood::Shut } else { Mood::Open }, Mouth::Smile, on(c));
        }
        "colors" => {
            // a drop that is never of one colour
            let all = [p.violet, p.blue, p.cyan, p.green, p.yellow, p.orange, p.red];
            let k = (n / 3).rem_euclid(7) as usize;
            let (a, b) = (all[k], all[(k + 1) % 7]);
            let high = 60. - of(&[4, 6, 8]) * 2.5 - 8.;
            g.each(|x, y| {
                let body = (x - 32.).hypot(y - 38.) <= 21.;
                let tip = y < 32. && y > 4. && (x - 32.).abs() <= 20. * ((y - 4.) / 28.).powf(1.25);
                (body || tip).then_some(if y > high + (x * 0.22 + t).sin() * 2. { b } else { a })
            });
            g.face((32., 35.), 7.5, if blink { Mood::Shut } else { Mood::Open }, Mouth::Smile, on(a));
        }
        "tiling" => {
            // three who always find room
            let by = of(&[0, 2, 4, 6, 6, 4, 2, 0, -2, -4, -4, -2]);
            let r = 35. + by;
            g.rr(5., 7., r - 7., 50., 9., p.violet);
            g.rr(r + 1., 7., 58. - r, 23. - by / 2., 8., p.yellow);
            g.rr(r + 1., 33. - by / 2., 58. - r, 24. + by / 2., 8., p.cyan);
            g.face((5. + (r - 7.) / 2., 28.), 5.5, if blink { Mood::Shut } else { Mood::Open }, Mouth::Smile, on(p.violet));
        }
        "keys" => {
            // a key that likes to be pressed
            let c = p.blue;
            let down = of(&[0, 0, 4, 7, 7, 4, 0, 0, 0, 0, 0, 0]);
            g.rr(6., 14., 52., 44., 11., dim(c, 0.32));
            g.rr(6., 6. + down, 52., 43., 11., c);
            g.face((32., 23. + down), 9., if down > 3. { Mood::Happy } else if blink { Mood::Shut } else { Mood::Open }, Mouth::Smile, on(c));
        }
        "clock" => {
            // a clock on two feet; its hands are its nose
            let c = p.orange;
            let ring = if step.is_some() && n % 12 < 4 { (n % 2) as f32 * 2. - 1. } else { 0. };
            g.line((18., 50.), (12., 59.), 6., dim(c, 0.3));
            g.line((46., 50.), (52., 59.), 6., dim(c, 0.3));
            g.disc((15. + ring, 12.), 8., dim(c, 0.3));
            g.disc((49. + ring, 12.), 8., dim(c, 0.3));
            g.disc((32., 33.), 25., c);
            g.disc((32., 33.), 19.5, lit(c, 0.45));
            let a = on(lit(c, 0.45));
            g.face((32., 27.), 8., if blink { Mood::Shut } else { Mood::Open }, Mouth::None, a);
            let (s, k) = (t * TAU / 24. + 0.5).sin_cos();
            g.line((32., 37.), (32. + k * 11., 37. + s * 11.), 3.6, a);
            g.line((32., 37.), (32., 30.), 3.6, a);
        }
        "folder" => {
            let up = of(&[0, 2, 4, 6, 6, 5, 6, 6, 4, 2, 0, 0]);
            g.rr(5., 12., 26., 16., 5., dim(p.blue, 0.2));
            g.rr(5., 17., 54., 36., 5., dim(p.blue, 0.2));
            g.rr(11., 17. - up, 42., 26., 3., p.white);
            for k in 0..3 {
                g.r(16., 22. - up + k as f32 * 5., [30., 24., 28.][k], 2., soft);
            }
            g.rr(3., 24., 58., 32., 6., lit(p.blue, 0.12));
            g.on(|x, y, c| (c == lit(p.blue, 0.12) && y < 27.).then_some(lit(p.blue, 0.4)));
            g.on(|x, y, c| (c == lit(p.blue, 0.12) && y > 46. && (y - 46.) / 10. > bayer(x as i32 / 2, y as i32 / 2)).then_some(p.blue));
        }
        // what lies in a folder: a sheet with what it is
        "doc" | "doc-notes" | "doc-web" | "doc-picture" | "doc-film" | "doc-music" | "doc-book" | "doc-shell" | "doc-editor" => {
            let up = of(&[0, 1, 2, 2, 1, 0, 0, 0]);
            let y0 = 4. - up;
            if name == "doc-picture" {
                g.rr(4., 11. - up, 56., 42., 3., p.white);
                g.each(|x, y| ((8. ..56.).contains(&x) && (15. - up..49. - up).contains(&y)).then(|| mix(p.blue, p.cyan, ((y / 34. * 4.).floor() / 4.).min(1.))));
                g.disc((44. + up, 23. - up), 4.5, p.yellow);
                g.each(|x, y| ((8. ..56.).contains(&x) && y < 49. - up && (y > 30. - up + (x - 24.).abs() * 0.8 || y > 36. - up + (x - 44.).abs() * 0.7)).then_some(if y > 36. - up + (x - 44.).abs() * 0.7 { p.green } else { dim(p.green, 0.25) }));
                return Some(g);
            }
            g.rr(11., y0, 42., 56., 4., p.white);
            g.each(|x, y| (x > 41. && y >= y0 && y < y0 + 12. && x - 41. > y - y0 && x < 53.).then_some(p.white));
            for j in 0..12 {
                for i in 0..12 {
                    let k = ((y0 as i32 + j).clamp(0, N - 1) * N + 41 + i) as usize;
                    g.v[k] = if i > j { None } else { Some(mix(p.white, p.gray, 0.4)) };
                }
            }
            let c = match name { "doc-notes" => p.yellow, "doc-web" => p.blue, "doc-film" => p.violet, "doc-music" => p.red, "doc-book" => p.orange, "doc-shell" => p.green, _ => p.cyan };
            match name {
                "doc-film" => {
                    g.rr(18., y0 + 20., 28., 22., 4., c);
                    let d = of(&[0, 1, 2, 1]);
                    g.poly(&[(27. + d, y0 + 25.), (38. + d, y0 + 31.), (27. + d, y0 + 37.)], p.white);
                }
                "doc-music" => {
                    let d = of(&[0, -2, -3, -1]);
                    g.disc((27., y0 + 40. + d), 5., c);
                    g.r(29., y0 + 18. + d, 3.4, 22., c);
                    g.poly(&[(29., y0 + 17. + d), (41., y0 + 21. + d), (41., y0 + 28. + d), (29., y0 + 24. + d)], c);
                }
                "doc-book" => {
                    let d = of(&[0, 1, 2, 1]);
                    g.poly(&[(32., y0 + 24.), (20., y0 + 21. - d), (20., y0 + 39. - d), (32., y0 + 42.)], c);
                    g.poly(&[(32., y0 + 24.), (44., y0 + 21. - d), (44., y0 + 39. - d), (32., y0 + 42.)], dim(c, 0.2));
                }
                "doc-web" => {
                    g.disc((32., y0 + 31.), 12., c);
                    let q = step.map_or(0., |_| (t * 0.4).sin() * 4.);
                    g.ring((32. + q, y0 + 31.), 4.6, 6., p.white);
                    g.on(|x, y, old| (old == c && (y - y0 - 31.).abs() < 0.8).then_some(p.white));
                }
                "doc-shell" => {
                    g.rr(17., y0 + 19., 30., 23., 4., p.black);
                    g.line((22., y0 + 26.), (27., y0 + 30.), 2.6, c);
                    g.line((27., y0 + 30.), (22., y0 + 34.), 2.6, c);
                    if n % 4 < 2 {
                        g.r(31., y0 + 33., 9., 2.5, p.white);
                    }
                }
                _ => {
                    for k in 0..6 {
                        let w = [26., 20., 24., 14., 25., 18.][k] * if step.is_some() && n % 8 == k as i32 { 0.5 } else { 1. };
                        g.r(18., y0 + 17. + k as f32 * 6., w, 2.5, if k == 0 { c } else { soft });
                    }
                }
            }
        }
        "claude" => {
            // a star whose rays breathe
            let c = p.orange;
            for r in 0..9 {
                let a = r as f32 * TAU / 9. - 0.35 + t * 0.03;
                let long = 23. + if step.is_some() { (t * 0.9 + r as f32 * 2.4).sin() * 3. } else { [1., -1., 2., -2., 0.][r % 5] };
                g.line((32., 32.), (32. + a.cos() * long, 32. + a.sin() * long), 9., c);
            }
            g.disc((32., 32.), 16.5, c);
            g.face((32., 30.), 6.5, if blink { Mood::Shut } else { Mood::Open }, Mouth::Smile, on(c));
        }
        "opencode" => {
            // one who reads what he writes: his eyes go along the lines
            let c = mix(p.gray, p.black, 0.35);
            let x = of(&[-6, -4, -2, 0, 2, 4, 6, 6, 0, -6, -6, -6]);
            let y = of(&[0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 2, 1]);
            g.line((32., 15.), (32., 7.), 4., c);
            g.disc((32., 6.5), 4.5, p.cyan);
            g.rr(6., 14., 52., 43., 11., c);
            g.rr(13., 22., 38., 20., 7., mix(p.black, c, 0.15));
            for d in [-6., 6.] {
                if blink { g.rr(29. + d + x, 31. + y, 6., 2.6, 1.3, p.cyan) } else { g.rr(29. + d + x, 26. + y, 6., 10., 2.5, p.cyan) }
            }
            g.rr(24., 48., 16., 3.6, 1.8, on(c));
        }
        "store" => {
            // a bag that is glad about what comes
            let c = p.violet;
            let up = of(&[0, 1, 3, 4, 4, 3, 1, 0, 0, 1, 1, 0]);
            g.ring((32., 19. - up / 2.), 8.5, 13., dim(c, 0.28));
            g.poly(&[(10., 20.), (54., 20.), (58., 50.), (6., 50.)], c);
            g.rr(6., 42., 52., 17., 8., c);
            g.face((32., 34.), 9., if up > 2. { Mood::Happy } else if blink { Mood::Shut } else { Mood::Open }, Mouth::Smile, on(c));
        }
        n if n.starts_with("letter-") || n == "program" => {
            // its first letter, in a soft stone
            let l = n.strip_prefix("letter-").and_then(|n| n.chars().next()).unwrap_or('W');
            let c = [p.red, p.blue, p.green, p.violet, p.orange, p.cyan][l as usize % 6];
            g.rr(5., 6., 54., 52., 20., c);
            let y = of(&[0, -1, -3, -4, -3, -1, 0, 0, 1, 1, 0, 0]);
            g.text(&l.to_string(), 20, 14 + y as i32, 5, on(c));
        }
        _ => return None,
    }
    // all of the cast are a little soft: they stretch and sink down again
    if step.is_some() && !name.starts_with("doc") && name != "folder" {
        let k = [0., 0.05, 0.07, 0.03, -0.03, -0.05, -0.02, 0.02, 0.03, 0.01, 0., 0.][n.rem_euclid(12) as usize];
        g.soft(1. - k * 0.7, 1. + k);
    }
    Some(g)
}
/// The name of the one in a folder.
pub fn sheet(kind: &str) -> String {
    if kind == "files" { "folder".into() } else { format!("doc-{kind}") }
}

thread_local! {
    static KEPT: RefCell<(Option<Paints>, HashMap<(String, Option<i32>), Option<Rc<Art>>>)> = Default::default();
}
/// Painted once, as long as the colours stay.
pub fn get(name: &str, step: Option<i32>, p: &Paints) -> Option<Rc<Art>> {
    KEPT.with_borrow_mut(|(of, all)| {
        if *of != Some(*p) || all.len() > 300 {
            all.clear();
            *of = Some(*p);
        }
        // the films are short and go round; the clock and the wheels are the longest
        let step = step.map(|s| s.rem_euclid(240));
        all.entry((name.into(), step)).or_insert_with(|| paint(name, step, p).map(|mut a| {
            if p.edge && (name.starts_with("doc") || name == "trash") {
                a.outline(mix(p.black, p.gray, 0.5));
            }
            Rc::new(a.done())
        })).clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    pub const ALL: [&str; 33] = ["books", "doc-book", "claude", "opencode", "store", "letter-Y", "files", "shell", "editor", "web", "notes", "calendar", "reminders", "partly", "colors", "tiling", "music", "github", "spotify", "chat", "machine", "settings", "trash", "keys", "clock", "folder", "doc-notes", "doc-web", "doc-picture", "doc-film", "doc-music", "doc-shell", "doc-editor"];
    #[test]
    fn all_are_there_and_move() {
        let (pal, sh) = crate::config::Config::default().palette();
        for real in [false, true] {
            let p = Paints::new(&pal, &sh, real, (28, 4));
            for n in ALL {
                let a = paint(n, None, &p).unwrap();
                assert!(a.v.iter().flatten().count() > 900, "{n}");
                assert!((0..14).any(|s| paint(n, Some(s), &p).unwrap().v != a.v), "{n} stands still");
            }
        }
    }
    /// All of them in one picture, to look at: PAPERDESK_SHEET=/tmp/a.ppm cargo test sheet -- --ignored
    #[test]
    #[ignore]
    fn contact_sheet() {
        let (w, rows) = (ALL.len() as i32 * 66, 6);
        let mut v = vec![40u8; (w * rows * 66 * 3) as usize];
        let c = crate::config::Config::default();
        let (pal, sh) = c.palette();
        let s = schemes().iter().find(|s| s.0 == "gruvbox-dark-hard").unwrap().2;
        for r in 0..rows {
            let p = match r { 0..=2 => Paints::new(&pal, &sh, true, (28, 4)), 3 => Paints::new(&pal, &sh, false, (28, 4)), 4 => Paints::new(&worn(&s), &inside(&s), true, (2, 5)), _ => Paints::new(&worn(&s), &inside(&s), false, (2, 5)) };
            for (k, n) in ALL.iter().enumerate() {
                let a = paint(n, [None, Some(3), Some(7), None, None, None][r as usize], &p).unwrap();
                for i in 0..N * N {
                    if let Some(c) = a.v[i as usize] {
                        let at = (((r * 66 + i / N) * w + k as i32 * 66 + i % N) * 3) as usize;
                        v[at..at + 3].copy_from_slice(&c);
                    }
                }
            }
        }
        std::fs::write(std::env::var("PAPERDESK_SHEET").unwrap(), [format!("P6 {w} {} 255\n", rows * 66).into_bytes(), v].concat()).unwrap();
    }
}
