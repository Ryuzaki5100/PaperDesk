//! The apps' icons, twice as fine as everything else: rounded tiles in the theme's own colours, each with a small film of
//! what the thing does. Where only characters can be shown, and for what has no picture here, canvas.rs has simpler ones.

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
    /// in large pixels, as the icons of old
    pub big: bool,
}
impl Paints {
    /// The theme's own colours, a little fuller, as so small a thing needs it; or all out of its one hue.
    pub fn new(pal: &Palette, s: &Shell, real: bool, big: bool, today: (i64, i64)) -> Paints {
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
            white: mix(high, [255; 3], 0.5), gray: mix(low, high, 0.5), black: mix(low, [0; 3], 0.35), today, edge: !dark, big,
        };
        if real {
            return p;
        }
        // where what is chosen is as dark as the ink, a grey between takes its place
        let main = if (light(c(SEL)) - light(low)).abs() < 0.25 { mix(low, high, 0.52) } else { c(SEL) };
        let one = |t: f32| if t < 0.5 { mix(low, main, t * 2.) } else { mix(main, high, t * 2. - 1.) };
        Paints {
            red: one(0.42), orange: one(0.55), yellow: one(0.74), green: one(0.5), cyan: one(0.62), blue: one(0.46), violet: one(0.38),
            white: mix(high, main, if dark { 0.22 } else { 0. }), gray: one(0.3), black: mix(low, main, 0.14), today, edge: !dark, big,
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
    /// the shades of the ground: whatever lies on it goes first
    low: Vec<Rgb>,
}
type P = (f32, f32);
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
    /// Drawn in large pixels, as large as the desktop's own: what most of the four points are, a dark line round the whole,
    /// light falling on it from above. As the icons of old were.
    fn chunky(&mut self) {
        let m = N / 2;
        let mut often: HashMap<Rgb, i32> = HashMap::new();
        self.v.iter().flatten().for_each(|c| *often.entry(*c).or_default() += 1);
        self.low.iter().for_each(|c| _ = often.insert(*c, i32::MAX));
        let cell = |v: &[Option<Rgb>], i: i32, j: i32| -> Option<Rgb> {
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(a, b)| v[((j * 2 + b) * N + i * 2 + a) as usize]);
            if four.iter().flatten().count() < 2 {
                return None;
            }
            let many = |c: &Rgb| four.iter().flatten().filter(|o| *o == c).count();
            // of what fills half of it the rarest in the picture, so that thin lines stay
            let of = |c: &Rgb| often.get(c).copied().unwrap_or(0);
            four.iter().flatten().filter(|c| many(c) > 1).min_by_key(|c| of(c)).or(four.iter().flatten().min_by_key(|c| of(c))).copied()
        };
        let c: Vec<Option<Rgb>> = (0..m * m).map(|k| cell(&self.v, k % m, k / m)).collect();
        let at = |i: i32, j: i32| if i < 0 || j < 0 || i >= m || j >= m { None } else { c[(j * m + i) as usize] };
        for k in 0..m * m {
            let (i, j) = (k % m, k / m);
            let new = at(i, j).map(|c| {
                let bare = |a: i32, b: i32| at(i + a, j + b).is_none();
                if bare(-1, 0) || bare(1, 0) || bare(0, -1) || bare(0, 1) {
                    mix(c, [0; 3], 0.74)
                } else if bare(0, -2) || bare(-2, 0) {
                    mix(c, [255; 3], 0.34)
                } else if bare(0, 2) || bare(2, 0) {
                    mix(c, [0; 3], 0.26)
                } else {
                    c
                }
            });
            for (a, b) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                self.v[((j * 2 + b) * N + i * 2 + a) as usize] = new;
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
    /// Outlines, each inside another one cutting a hole into it.
    fn shape(&mut self, parts: &[Vec<P>], c: impl Fn(f32, f32) -> Rgb) {
        const K: i32 = 6;
        let mut on = vec![0u8; (N * N) as usize];
        for j in 0..N * K {
            let y = (j as f32 + 0.5) / K as f32;
            let mut at: Vec<f32> = vec![];
            for p in parts {
                for k in 0..p.len() {
                    let (a, b) = (p[k], p[(k + 1) % p.len()]);
                    if (a.1 > y) != (b.1 > y) {
                        at.push(a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1));
                    }
                }
            }
            at.sort_by(f32::total_cmp);
            for s in at.chunks_exact(2) {
                let (a, b) = ((s[0] * K as f32).round() as i32, (s[1] * K as f32).round() as i32);
                for i in a.max(0)..b.min(N * K) {
                    on[(j / K * N + i / K) as usize] += 1;
                }
            }
        }
        // dots that are there or not: no soft edges
        for (k, _) in on.into_iter().enumerate().filter(|o| o.1 as i32 * 2 >= K * K) {
            self.v[k] = Some(c((k as i32 % N) as f32, (k as i32 / N) as f32));
        }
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
        self.low.extend((0..=3).map(|t| mix(top, low, t as f32 / 3.)));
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
    match name {
        "files" => {
            g.tile(lit(p.blue, 0.25), dim(p.blue, 0.12));
            // a folder that looks about
            let look = of(&[0, -1, -2, -2, -1, 0, 1, 2, 2, 1, 0, 0]);
            g.rr(11., 15., 22., 12., 4., dim(p.white, 0.14));
            g.rr(11., 19., 42., 31., 5., p.white);
            g.r(11., 24., 42., 2., dim(p.white, 0.12));
            for x in [24., 40.] {
                if blink { g.r(x - 2. + look, 34., 5., 2., ink) } else { g.rr(x - 1.5 + look, 30., 4., 8., 2., ink) }
            }
            g.each(|x, y| (y > 40. && (4.6..=7.).contains(&(x - 32.5 - look).hypot(y - 38.5))).then_some(ink));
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
        "shell" => {
            g.tile(mix(p.black, p.gray, 0.5), mix(p.black, p.gray, 0.28));
            g.rr(6., 6., 52., 52., 10., p.black);
            g.line((15., 17.), (23., 24.), 4., p.white);
            g.line((23., 24.), (15., 31.), 4., p.white);
            // it types
            let far = of(&[0, 0, 1, 2, 3, 4, 5, 5, 5, 5, 0, 0]);
            for k in 0..far as i32 {
                g.r(13. + k as f32 * 7., 41., 5., 4., [p.green, p.cyan, p.yellow][k as usize % 3]);
            }
            if step.is_none() || n % 6 < 4 {
                if far > 0. { g.r(13. + far * 7., 38., 4., 9., p.green) } else { g.r(28., 29., 14., 4., p.white) }
            }
        }
        "editor" => {
            g.tile(p.white, mix(p.white, p.gray, 0.22));
            let row = of(&[4, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 4]) as i32;
            let far = of(&[2, 1, 2, 1, 2, 1, 2, 1, 2, 2, 2, 2]) / 2.;
            for (k, (w, c)) in [(30., p.violet), (40., p.blue), (24., p.green), (34., p.orange)].into_iter().enumerate() {
                let w = if (k as i32) < row { w } else if k as i32 == row { w * far } else { 0. };
                g.r(12., 15. + k as f32 * 9., 3., 3., soft);
                g.rr(18., 15. + k as f32 * 9., w.max(0.1), 3.5, 1.5, c);
            }
            let (dx, dy) = if row < 4 { (far * 14. - 16., row as f32 * 9. - 26.) } else { (0., 0.) };
            let (a, b) = ((54. + dx, 19. + dy), (34. + dx, 46. + dy));
            g.line(a, b, 8.5, dim(p.orange, 0.15));
            g.line((a.0 - 1.2, a.1 - 0.9), (b.0 - 1.2, b.1 - 0.9), 4., lit(p.yellow, 0.1));
            g.disc((a.0 + 0.6, a.1 - 0.8), 4.6, p.red);
            g.poly(&[(b.0 - 3.8, b.1 - 1.), (b.0 + 3.6, b.1 + 4.), (b.0 - 5., b.1 + 8.5)], mix(p.yellow, p.white, 0.6));
            g.disc((b.0 - 4., b.1 + 7.), 1.7, ink);
        }
        "web" => {
            g.tile(p.white, mix(p.white, p.gray, 0.25));
            let c = (32., 32.);
            g.disc(c, 25.5, dim(p.blue, 0.12));
            g.each(|x, y| {
                let d = (x - 32.).hypot(y - 32.);
                (d <= 24.).then(|| mix(lit(p.cyan, 0.15), p.blue, (((y - 8.) / 48. * 5. + bayer(x as i32 / 2, y as i32 / 2)).floor() / 5.).clamp(0., 1.)))
            });
            g.on(|x, y, _| {
                let (d, a) = ((x - 32.).hypot(y - 32.), (y - 32.).atan2(x - 32.) / TAU * 24.);
                let long = (a.round() as i32).rem_euclid(2) == 0;
                ((a - a.round()).abs() < 0.16 && d <= 22.5 && d > if long { 18. } else { 20. }).then_some(p.white)
            });
            // the needle finds its way
            let a = step.map_or(0., |_| (t * 0.55).sin() * 1.1 * (1. - (t % 24.) / 40.)) - TAU / 8.;
            let (s, k) = a.sin_cos();
            let at = |f: f32, q: f32| (32. + k * f - s * q, 32. + s * f + k * q);
            g.poly(&[at(19., 0.), at(0., 4.2), at(0., -4.2)], p.red);
            g.poly(&[at(-19., 0.), at(0., 4.2), at(0., -4.2)], p.white);
            g.disc(c, 1.8, dim(p.blue, 0.3));
        }
        "notes" => {
            g.tile(p.white, mix(p.white, p.yellow, 0.12));
            g.on(|_, y, c| (y < 19.).then_some(if y > 17. { dim(p.yellow, 0.25) } else { mix(c, p.yellow, 0.92) }));
            g.on(|x, y, _| ((20. ..22.).contains(&y) && (x as i32 / 2) % 3 == 0).then_some(soft));
            let w = of(&[3, 0, 0, 1, 1, 2, 2, 3, 3, 3]) as i32;
            for (k, far) in [(0, 36.), (1, 30.), (2, 22.)] {
                let y = 28. + k as f32 * 9.;
                g.r(12., y + 4., 40., 1., mix(p.white, p.gray, 0.3));
                if k <= w - (w < 3) as i32 || w == 3 {
                    let half = if k == w && n % 2 == 1 { 0.5 } else { 1. };
                    g.r(12., y, far * half, 3., mix(ink, p.gray, 0.4));
                }
            }
        }
        "calendar" => {
            g.tile(p.white, mix(p.white, p.gray, 0.14));
            let day = ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"][p.today.1.rem_euclid(7) as usize];
            g.on(|_, y, c| (y < 20.).then_some(mix(c, p.red, 0.94)));
            g.text(day, 15, 6, 2, p.white);
            // the sheet is torn off, and there is another
            let turn = of(&[0, 0, 3, 9, 18, 30, 0, 0, 0, 0, 0, 0]);
            let t = p.today.0.to_string();
            let w = t.len() as i32 * 24 - 4;
            g.text(&t, 32 - w / 2, 25, 4, ink);
            if turn > 0. {
                let y = 20. + turn;
                g.on(|x, j, _| (j > 20. && j < y + 3.).then_some(if j > y { dim(p.white, 0.25) } else { mix(p.white, p.gray, 0.1 + 0.1 * ((x + j) as i32 / 3 % 2) as f32) }));
            }
        }
        "reminders" => {
            g.tile(p.white, mix(p.white, p.gray, 0.14));
            let done = of(&[1, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3]) as usize;
            for (k, c) in [p.blue, p.orange, p.red].into_iter().enumerate() {
                let y = 17. + k as f32 * 15.;
                g.disc((16., y), 5.5, c);
                if k < done {
                    g.line((13.5, y), (15.5, y + 2.2), 1.9, p.white);
                    g.line((15.5, y + 2.2), (19., y - 2.), 1.9, p.white);
                } else {
                    g.disc((16., y), 3.6, p.white);
                }
                g.rr(26., y - 1.7, [26., 20., 24.][k], 3.5, 1.5, if k < done { soft } else { mix(ink, p.gray, 0.5) });
            }
        }
        "music" => {
            g.tile(lit(mix(p.red, p.violet, 0.25), 0.18), dim(p.red, 0.05));
            let (a, b) = (of(&[0, -3, -5, -2, 0, 1]), of(&[0, 1, 0, -3, -5, -2]));
            let (ya, yb) = (44. + a, 40. + b);
            g.disc((21., ya), 6.2, p.white);
            g.disc((42., yb), 6.2, p.white);
            g.r(23.4, 18. + a, 4., 26., p.white);
            g.r(44.4, 14. + b, 4., 26., p.white);
            g.poly(&[(23.4, 16. + a), (48.4, 11. + b), (48.4, 19. + b), (23.4, 24. + a)], p.white);
        }
        "books" => {
            // an open book, whose leaf turns over
            g.tile(lit(mix(p.orange, p.yellow, 0.2), 0.12), dim(p.orange, 0.08));
            let side = |s: f32, far: f32, up: f32| [(32., 20. - up), (32. + s * far * 0.5, 15. - up), (32. + s * far, 18. - up), (32. + s * far, 45. - up), (32. + s * far * 0.5, 42. - up), (32., 47. - up)];
            g.poly(&side(-1., 21., 0.), p.white);
            g.poly(&side(1., 21., 0.), p.white);
            let c = of(&[21, 17, 11, 4, -4, -11, -17, -21, 99, 99]);
            if step.is_some() && c < 99. {
                g.poly(&side(c.signum(), c.abs(), 3.5 * (1. - c.abs() / 21.)), mix(p.white, p.gray, 0.28));
            }
            g.r(31.2, 20., 1.6, 27., dim(p.orange, 0.3));
            let words = mix(p.white, p.gray, 0.75);
            for j in 0..3 {
                let y = 24. + j as f32 * 6.;
                g.line((16., y), (27., y + 0.6), 1.7, words);
                if step.is_none() || c < 0. || c > 90. {
                    g.line((37., y + 0.6), (48., y), 1.7, words);
                }
            }
        }
        "github" => {
            g.tile(mix(p.black, p.gray, 0.3), p.black);
            // a cat of our own, whose tail waves and whose ears listen
            let ear = if step.is_some() && n % 9 < 2 { 2. } else { 0. };
            let tail = of(&[0, 3, 5, 3, 0, -3, -4, -2]);
            g.line((44., 48.), (51. + tail / 2., 40.), 4.5, p.white);
            g.line((51. + tail / 2., 40.), (49. + tail, 33.), 4.5, p.white);
            g.poly(&[(17., 28.), (18. - ear, 11. + ear), (30., 19.)], p.white);
            g.poly(&[(47., 28.), (46. + ear, 11. + ear), (34., 19.)], p.white);
            g.each(|x, y| (((x - 32.) / 16.5).powi(2) + ((y - 29.) / 13.).powi(2) <= 1.).then_some(p.white));
            g.rr(23., 38., 18., 16., 6., p.white);
            g.r(31., 47., 2., 8., p.black);
            for x in [25., 39.] {
                if blink { g.r(x - 3., 29., 6., 2., p.black) } else { g.each(|i, j| (((i - x) / 3.2).powi(2) + ((j - 29.) / 4.4).powi(2) <= 1.).then_some(p.black)) }
            }
            g.disc((32., 35.), 1.6, p.red);
        }
        "spotify" => {
            g.tile(mix(p.black, p.gray, 0.28), p.black);
            // the real one, its waves a little thinner and further apart, as it is seen so small; they run through it
            g.each(|x, y| ((x - 32.).hypot(y - 32.) <= 24.6).then_some(p.green));
            for (k, s) in SPOTIFY.iter().enumerate() {
                let (mid, apart) = ([8.65, 12.5, 16.1][k], [-0.45, 0., 0.45][k]);
                let sway = if step.is_none() { 0. } else { (t * 0.8 + k as f32 * 1.1).sin() * 0.5 };
                let s: Vec<P> = s.iter().map(|p| (p.0 as f32 * 0.0205 + 7.4, ((p.1 as f32 * 0.01 - mid) * 0.95 + mid + apart + sway) * 2.05 + 7.4)).collect();
                g.shape(&[s], |_, _| mix(p.black, p.gray, 0.1));
            }
        }
        "chat" => {
            g.tile(lit(p.green, 0.22), dim(p.green, 0.1));
            // the handset rings in its bubble
            let ring = if step.is_some() && n % 12 < 7 { (t * 2.4).sin() * 0.2 } else { 0. };
            let parts: Vec<Vec<P>> = WHATSAPP.iter().enumerate().map(|(k, s)| {
                s.iter().map(|p| {
                    let (x, y) = (p.0 as f32 * 0.01 - 12., p.1 as f32 * 0.01 - 12.);
                    let (s, c) = if k == 0 { ring.sin_cos() } else { (0., 1.) };
                    ((x * c - y * s) * 1.94 + 32., (x * s + y * c) * 1.94 + 32.)
                }).collect()
            }).collect();
            g.shape(&parts, |_, _| p.white);
        }
        "machine" => {
            g.tile(mix(p.black, p.gray, 0.42), mix(p.black, p.gray, 0.2));
            g.rr(7., 10., 50., 44., 7., p.black);
            g.on(|x, y, c| (c == p.black && ((x as i32 - 7) % 10 == 0 || (y as i32 - 10) % 10 == 0) && round((8., 11., 48., 42.), 6., x, y)).then_some(mix(p.black, p.green, 0.22)));
            // a heart that beats from right to left
            let at = |x: f32| {
                let q = (x + t * 4.).rem_euclid(40.);
                33. + if (14. ..17.).contains(&q) { -(q - 14.) * 5. } else if (17. ..22.).contains(&q) { -15. + (q - 17.) * 5.6 } else if (22. ..25.).contains(&q) { 13. - (q - 22.) * 4.3 } else if (32. ..36.).contains(&q) { -3. } else { 0. }
            };
            for x in 9..54 {
                g.line((x as f32, at(x as f32)), (x as f32 + 1., at(x as f32 + 1.)), 2.6, p.green);
            }
        }
        "settings" => {
            g.tile(mix(p.white, p.gray, 0.55), mix(p.gray, p.black, 0.25));
            let (turn, back) = (t * 0.13, -t * 0.21);
            let wheel = |x: f32, y: f32, r: f32, teeth: f32, turn: f32, deep: f32| {
                let (d, a) = ((x - 32.).hypot(y - 32.), (y - 32.).atan2(x - 32.) + turn);
                d <= r - if (a * teeth).cos() > 0. { 0. } else { deep }
            };
            g.each(|x, y| wheel(x, y, 24.5, 24., turn, 2.6).then_some(mix(p.black, p.gray, 0.25)));
            g.ring((32., 32.), 15.5, 19.5, mix(p.white, p.gray, 0.2));
            g.each(|x, y| wheel(x, y, 13., 10., back, 2.6).then_some(mix(p.white, p.gray, 0.1)));
            g.on(|x, y, c| {
                let (d, a) = ((x - 32.).hypot(y - 32.), (y - 32.).atan2(x - 32.) - back);
                (d < 16. && d > 3. && (a * 1.5).cos().abs() < 0.16).then_some(mix(c, p.black, 0.75))
            });
            g.disc((32., 32.), 4., mix(p.black, p.gray, 0.25));
        }
        "trash" => {
            let up = of(&[0, 3, 6, 8, 6, 3, 0, 3, 6, 3, 0, 0]);
            let (a, b) = (mix(p.white, p.gray, 0.18), mix(p.white, p.gray, 0.62));
            g.poly(&[(13., 17.), (51., 17.), (47., 60.), (17., 60.)], a);
            g.each(|x, y| (((x - 32.) / 15.).powi(2) + ((y - 58.) / 3.5).powi(2) <= 1.).then_some(a));
            g.on(|x, y, _| {
                let q = (x - 32.) / (19. - (y - 17.) * 0.095);
                (y > 21. && ((q * 5.).rem_euclid(1.) < 0.34 || (y as i32) % 13 < 2)).then_some(b)
            });
            g.on(|x, y, c| (x < 20. + (y - 17.) * 0.09 && y > 20.).then_some(lit(c, 0.35)));
            g.rr(9., 11. - up, 46., 7., 3., mix(p.white, p.gray, 0.36));
            g.rr(11., 12. - up, 42., 2.5, 1., p.white);
            g.rr(26., 6. - up.min(5.), 12., 6., 2., mix(p.white, p.gray, 0.5));
        }
        "partly" => {
            g.tile(p.blue, lit(p.cyan, 0.25));
            let (sun, far) = (of(&[0, 0, 1, 1, 2, 2, 1, 1]), of(&[0, 1, 2, 3, 4, 3, 2, 1]));
            g.each(|x, y| {
                let (dx, dy) = (x - 25., y - 23.);
                let (d, a) = (dx.hypot(dy), dy.atan2(dx) + t * 0.1);
                (d <= 9. || (d > 11.5 && d <= 15. + sun && (a * 8.).cos() > 0.45)).then_some(p.yellow)
            });
            for (x, y, r) in [(27., 43., 8.), (38., 38., 11.), (48., 44., 7.)] {
                g.disc((x + far, y), r, p.white);
            }
            g.rr(21. + far, 43., 32., 8., 4., p.white);
        }
        "colors" => {
            g.tile(p.white, mix(p.white, p.gray, 0.2));
            let all = [p.red, p.orange, p.yellow, p.green, p.cyan, p.blue, p.violet];
            g.each(|x, y| {
                let (d, a) = ((x - 32.).hypot(y - 32.), ((y - 32.).atan2(x - 32.) / TAU * 7. + t * 0.25).rem_euclid(7.));
                let c = mix(all[a as usize % 7], all[(a as usize + 1) % 7], (a.fract() * 4.).floor() / 4.);
                (d <= 24. && d > 8.).then(|| mix(p.white, c, (((d - 4.) / 12. * 4.).floor() / 4.).clamp(0.25, 1.)))
            });
            g.disc((32., 32.), 6., p.white);
            g.ring((32., 32.), 23.4, 25., mix(p.white, p.gray, 0.5));
        }
        "tiling" => {
            g.tile(mix(p.violet, p.blue, 0.3), dim(p.blue, 0.2));
            let by = of(&[0, 2, 4, 6, 6, 4, 2, 0, -2, -4, -4, -2]);
            let r = 32. + by;
            g.rr(11., 12., r - 13., 40., 4., p.white);
            g.rr(r + 1., 12., 52. - r, 19., 4., p.yellow);
            g.rr(r + 1., 34., 52. - r, 18., 4., p.cyan);
            g.r(14., 17., r - 19., 2., soft);
        }
        "keys" => {
            g.tile(mix(p.white, p.gray, 0.3), p.gray);
            for k in 0..9 {
                let (i, j) = ((k % 3) as f32, (k / 3) as f32);
                let down = if step.is_some() && n % 9 == k { 2. } else { 0. };
                g.rr(9. + i * 16., 11. + j * 15., 14., 13., 3., mix(p.black, p.gray, 0.5));
                g.rr(9. + i * 16., 10. + j * 15. + down, 14., 11., 3., if down > 0. { p.yellow } else { p.white });
            }
        }
        "clock" => {
            g.tile(mix(p.black, p.gray, 0.25), p.black);
            g.disc((32., 32.), 24., p.white);
            for k in 0..12 {
                let (s, c) = (k as f32 * TAU / 12.).sin_cos();
                g.line((32. + c * 19., 32. + s * 19.), (32. + c * 21.5, 32. + s * 21.5), if k % 3 == 0 { 2.6 } else { 1.4 }, ink);
            }
            for (a, l, w, c) in [(t * TAU / 144. + 5.3, 11., 3.4, ink), (t * TAU / 12. + 0.6, 17., 2.6, ink), (t * 0.5 - 2.4, 19., 1.2, p.red)] {
                let (s, k) = a.sin_cos();
                g.line((32., 32.), (32. + k * l, 32. + s * l), w, c);
            }
            g.disc((32., 32.), 2.4, p.red);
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
            g.tile(lit(p.orange, 0.1), dim(p.orange, 0.15));
            // a star whose rays breathe
            for r in 0..10 {
                let a = r as f32 * TAU / 10. + 0.1 + t * 0.05;
                let long = 20. + if step.is_some() { (t * 0.9 + r as f32 * 2.4).sin() * 4. } else { [2., -1., 1., -2., 0.][r % 5] };
                g.line((32. + a.cos() * 3., 32. + a.sin() * 3.), (32. + a.cos() * long, 32. + a.sin() * long), 4.6, p.white);
            }
        }
        "opencode" => {
            g.tile(mix(p.black, p.gray, 0.42), mix(p.black, p.gray, 0.16));
            // a square room, and somebody who walks in it
            g.r(18., 13., 28., 38., p.white);
            g.r(25., 20., 14., 24., mix(p.black, p.gray, 0.2));
            let y = of(&[0, 0, 2, 5, 8, 11, 13, 13, 11, 8, 5, 2]);
            g.r(25., 20. + y, 14., 11., mix(p.gray, p.cyan, 0.5));
        }
        "store" => {
            g.tile(lit(p.cyan, 0.15), p.blue);
            // a bag, and something good hops in it
            let up = of(&[0, 2, 5, 8, 9, 8, 5, 2, 0, 1, 2, 1]);
            g.ring((32., 24.), 7., 10.5, p.white);
            g.rr(24., 17. - up, 16., 16., 3., mix(p.yellow, p.white, 0.25));
            g.r(30.5, 17. - up, 3., 16., p.red);
            g.rr(14., 24., 36., 28., 5., p.white);
            g.r(14., 24., 36., 3., dim(p.white, 0.12));
            for x in [25., 36.] {
                if blink { g.r(x - 1., 36., 5., 2., ink) } else { g.rr(x, 33., 3.5, 6., 1.5, ink) }
            }
            for (x, y) in [(28., 43.), (30., 45.), (32., 45.5), (34., 45.), (36., 43.)] {
                g.r(x - 1., y, 2.5, 2., ink);
            }
        }
        n if n.starts_with("letter-") || n == "program" => {
            let l = n.strip_prefix("letter-").and_then(|n| n.chars().next()).unwrap_or('W');
            let c = [p.red, p.blue, p.green, p.violet, p.orange, p.cyan][l as usize % 6];
            g.tile(lit(c, 0.12), dim(c, 0.14));
            let y = of(&[0, -1, -3, -4, -3, -1, 0, 0, 1, 1, 0, 0]);
            g.text(&l.to_string(), 20, 15 + y as i32 + 1, 5, dim(c, 0.4));
            g.text(&l.to_string(), 20, 14 + y as i32, 5, p.white);
        }
        _ => return None,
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
            if p.big {
                a.chunky();
            }
            Rc::new(a.done())
        })).clone()
    })
}

// The outlines of two well known signs, after the files of Simple Icons (CC0), in hundredths of a box of 24.
const SPOTIFY: [&[(i16, i16)]; 3] = [
    &[(1908, 1068), (1807, 1015), (1697, 971), (1580, 934), (1458, 906), (1332, 884), (1205, 871), (1079, 864), (954, 864), (834, 871), (720, 885), (613, 904), (501, 933), (472, 934), (431, 921), (399, 895), (378, 858), (374, 814), (381, 786), (394, 761), (413, 741), (437, 725), (562, 692), (684, 670), (813, 655), (948, 647), (1088, 647), (1229, 655), (1371, 670), (1512, 695), (1649, 728), (1781, 770), (1906, 821), (2035, 890), (2064, 924), (2077, 965), (2075, 1010), (2064, 1038), (2035, 1065), (1995, 1080), (1951, 1082), (1908, 1068)],
    &[(1896, 1404), (1879, 1423), (1849, 1442), (1826, 1448), (1803, 1448), (1781, 1441), (1686, 1387), (1595, 1347), (1500, 1312), (1400, 1284), (1298, 1261), (1193, 1246), (1087, 1237), (982, 1234), (876, 1239), (773, 1251), (673, 1270), (576, 1296), (540, 1298), (506, 1288), (478, 1267), (462, 1236), (460, 1200), (475, 1155), (491, 1138), (511, 1126), (633, 1093), (748, 1072), (865, 1060), (984, 1055), (1103, 1058), (1222, 1068), (1339, 1086), (1454, 1111), (1566, 1144), (1673, 1184), (1776, 1230), (1872, 1284), (1895, 1304), (1909, 1335), (1911, 1358), (1907, 1382), (1896, 1404)],
    &[(1752, 1734), (1739, 1750), (1714, 1766), (1678, 1769), (1503, 1682), (1425, 1653), (1344, 1630), (1260, 1612), (1174, 1600), (1084, 1593), (896, 1597), (798, 1607), (584, 1646), (564, 1646), (538, 1635), (517, 1615), (504, 1590), (502, 1560), (519, 1526), (549, 1503), (671, 1477), (888, 1451), (993, 1446), (1095, 1448), (1194, 1456), (1290, 1470), (1383, 1490), (1473, 1516), (1559, 1548), (1642, 1587), (1732, 1637), (1747, 1650), (1761, 1686), (1761, 1705), (1752, 1734)],
];
const WHATSAPP: [&[(i16, i16)]; 3] = [
    &[(1747, 1438), (1553, 1345), (1508, 1334), (1482, 1350), (1379, 1478), (1361, 1489), (1345, 1489), (1269, 1458), (1209, 1427), (1108, 1357), (1058, 1313), (1002, 1251), (945, 1176), (908, 1113), (911, 1086), (984, 998), (1004, 960), (1007, 941), (1003, 920), (908, 692), (890, 660), (872, 645), (784, 640), (747, 647), (712, 670), (666, 722), (632, 779), (613, 829), (602, 890), (603, 961), (609, 997), (642, 1097), (670, 1153), (708, 1213), (829, 1371), (916, 1464), (969, 1512), (1090, 1605), (1157, 1646), (1247, 1689), (1352, 1728), (1434, 1753), (1500, 1761), (1560, 1759), (1619, 1747), (1678, 1720), (1736, 1680), (1779, 1631), (1792, 1597), (1804, 1549), (1807, 1483), (1796, 1464), (1747, 1438)],
    &[(1205, 2178), (1099, 2173), (995, 2156), (893, 2128), (795, 2090), (665, 2019), (291, 2118), (391, 1753), (322, 1635), (285, 1550), (255, 1463), (234, 1373), (221, 1282), (217, 1189), (226, 1055), (252, 927), (294, 805), (352, 691), (423, 586), (507, 491), (602, 407), (707, 336), (821, 279), (943, 236), (1071, 210), (1205, 201), (1271, 203), (1400, 220), (1462, 235), (1584, 276), (1699, 333), (1753, 367), (1856, 446), (1904, 491), (1970, 563), (2027, 640), (2077, 724), (2119, 811), (2152, 903), (2175, 997), (2189, 1093), (2194, 1190), (2184, 1324), (2158, 1453), (2116, 1574), (2058, 1689), (1987, 1794), (1903, 1889), (1808, 1972), (1703, 2043), (1589, 2101), (1467, 2143), (1339, 2169), (1205, 2179)],
    &[(2046, 349), (1960, 270), (1866, 200), (1766, 140), (1661, 90), (1551, 51), (1437, 22), (1322, 5), (1205, 0), (1044, 11), (889, 43), (743, 94), (605, 163), (479, 248), (365, 349), (264, 463), (179, 589), (109, 727), (58, 873), (27, 1028), (16, 1189), (20, 1293), (34, 1396), (56, 1497), (87, 1596), (127, 1692), (174, 1784), (6, 2400), (636, 2235), (743, 2286), (854, 2327), (969, 2356), (1086, 2373), (1204, 2379), (1366, 2369), (1521, 2337), (1667, 2286), (1805, 2217), (1931, 2131), (2045, 2031), (2146, 1916), (2231, 1790), (2301, 1653), (2352, 1506), (2383, 1351), (2394, 1190), (2389, 1073), (2372, 958), (2344, 845), (2305, 735), (2255, 629), (2195, 529), (2125, 435), (2046, 349)],
];

#[cfg(test)]
mod tests {
    use super::*;
    pub const ALL: [&str; 33] = ["books", "doc-book", "claude", "opencode", "store", "letter-Y", "files", "shell", "editor", "web", "notes", "calendar", "reminders", "partly", "colors", "tiling", "music", "github", "spotify", "chat", "machine", "settings", "trash", "keys", "clock", "folder", "doc-notes", "doc-web", "doc-picture", "doc-film", "doc-music", "doc-shell", "doc-editor"];
    #[test]
    fn all_are_there_and_move() {
        let (pal, sh) = crate::config::Config::default().palette();
        for real in [false, true] {
            let p = Paints::new(&pal, &sh, real, false, (28, 4));
            for n in ALL {
                let a = paint(n, None, &p).unwrap();
                assert!(a.v.iter().flatten().count() > 1200, "{n}");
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
            let p = match r { 0..=2 => Paints::new(&pal, &sh, true, false, (28, 4)), 3 => Paints::new(&pal, &sh, false, false, (28, 4)), 4 => Paints::new(&worn(&s), &inside(&s), true, false, (2, 5)), _ => Paints::new(&worn(&s), &inside(&s), false, false, (2, 5)) };
            for (k, n) in ALL.iter().enumerate() {
                let mut a = paint(n, [None, Some(3), Some(7), None, None, None][r as usize], &p).unwrap();
                if std::env::var_os("PAPERDESK_CHUNKY").is_some() {
                    a.chunky();
                }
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
