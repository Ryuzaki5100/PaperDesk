//! The pixel layer: everything the desktop draws itself, in square pixels of the palette's steps. It lies under the
//! characters; where a character has a ground of its own (inside a shell) nothing of it is seen. For terminals without
//! pictures the letters are kept as characters too (`chars`), and the rest is shown in half blocks.

use crate::theme::*;
use std::sync::Arc;

const FONT: &[u8] = b"\
0000000000 00005F0000 0007000700 147F147F14 242A7F2A12 2313086462 3649552250 0005030000 001C224100 0041221C00 \
14083E0814 08083E0808 0050300000 0808080808 0060600000 2010080402 3E5149453E 00427F4000 4261514946 2141454B31 \
1814127F10 2745454539 3C4A494930 0171090503 3649494936 064949291E 0036360000 0056360000 0814224100 1414141414 \
0041221408 0201510906 324979413E 7E1111117E 7F49494936 3E41414122 7F4141221C 7F49494941 7F09090901 3E4149497A \
7F0808087F 00417F4100 2040413F01 7F08142241 7F40404040 7F020C027F 7F0408107F 3E4141413E 7F09090906 3E4151215E \
7F09192946 4649494931 01017F0101 3F4040403F 1F2040201F 3F4038403F 6314081463 0708700807 6151494543 007F414100 \
0204081020 0041417F00 0402010204 4040404040 0001020400 2054545478 7F48444438 3844444420 384444487F 3854545418 \
087E090102 18A4A49C78 7F08040478 00447D4000 2040443D00 7F10284400 00417F4000 7C04180478 7C08040478 3844444438 \
FC18242418 18242418FC 7C08040408 4854545420 043F444020 3C4040207C 1C2040201C 3C4030403C 4428102844 4C9090907C \
4464544C44 0836414100 00007F0000 0041413608 1008081008 ";

pub fn glyph(c: char) -> [u8; 5] {
    let hex = |b: u8| if b > b'9' { b - b'A' + 10 } else { b - b'0' };
    let c = match c {
        '–' | '—' => '-',
        '‘' | '’' => '\'',
        '“' | '”' => '"',
        '…' => '.',
        '•' | '·' | '✳' => '*',
        c => c,
    };
    let n = (c as usize).wrapping_sub(32);
    if n >= 95 {
        return crate::letters::tiny(c);
    }
    let at = if n < 95 { n } else { 31 } * 11;
    std::array::from_fn(|i| hex(FONT[at + i * 2]) << 4 | hex(FONT[at + i * 2 + 1]))
}

pub struct Chars {
    pub cols: i32,
    pub rows: i32,
    pub cell: (f32, f32), // art pixels to a character
    pub v: Vec<Option<(char, u8)>>,
}
/// A picture in full colour, as fine as the terminal's own pixels. In the canvas its place is marked with a number from
/// PHOTO on, so that whatever is drawn later covers it like anything else.
#[derive(Default, Clone)]
pub struct Photo {
    pub x: i32, // in the canvas
    pub y: i32,
    pub w: i32, // its own pixels
    pub h: i32,
    pub show: (i32, i32), // over so many of the terminal's
    pub rgb: Arc<Vec<u8>>,
    /// a film, a page, a window on its way: where much of it changes at once it may come at half its size. All else, and
    /// letters above all, is always sharp
    pub quick: bool,
}
impl Photo {
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> Rgb {
        let (mut x, mut y) = (x, y);
        if self.show != (self.w, self.h) {
            (x, y) = (x * self.w / self.show.0.max(1), y * self.h / self.show.1.max(1));
        }
        let i = ((y.clamp(0, self.h - 1) * self.w + x.clamp(0, self.w - 1)) * 3) as usize;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }
}
pub const PHOTO: u8 = 10;

#[derive(Default)]
pub struct Canvas {
    pub photos: Vec<Photo>,
    pub w: i32,
    pub h: i32,
    pub a: Vec<u8>,
    pub chars: Option<Chars>,
    /// Only letters in the terminal's own cells are new: whatever is drawn here is there already.
    pub still: bool,
    /// where icons are, while a window is drawn on glass: they stay solid
    pub solid: Vec<bool>,
}

const B4: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
pub fn bayer(x: i32, y: i32) -> f32 {
    B4[(y & 3) as usize][(x & 3) as usize] as f32 / 16. + 1. / 32.
}
/// between 0 and 1, always the same for the same place
pub fn hash(x: i32, y: i32, seed: i32) -> f32 {
    let v = (x as f32 * 12.9898 + y as f32 * 78.233 + seed as f32 * 37.719).sin() * 43758.547;
    v - v.floor()
}

pub fn wide(t: &str) -> i32 {
    t.chars().count() as i32 * 6 - 1
}

impl Canvas {
    pub fn new(w: i32, h: i32, chars: Option<(i32, i32)>) -> Canvas {
        let chars = chars.map(|(cols, rows)| Chars {
            cols,
            rows,
            cell: (w as f32 / cols as f32, h as f32 / rows as f32),
            v: vec![None; (cols * rows) as usize],
        });
        Canvas {
            photos: vec![],
            w,
            h,
            a: vec![0; (w * h) as usize],
            chars,
            still: false,
            solid: vec![],
        }
    }
    /// The same once more.
    pub fn twin(&self) -> Canvas {
        Canvas { photos: self.photos.clone(), w: self.w, h: self.h, a: self.a.clone(), chars: None, still: false, solid: vec![] }
    }
    pub fn copy(&mut self, o: &Canvas) {
        if self.still {
            return;
        }
        self.a.copy_from_slice(&o.a);
        self.photos.clone_from(&o.photos);
        if let Some(c) = &mut self.chars {
            c.v.fill(None);
        }
    }
    #[inline]
    pub fn dot(&mut self, x: i32, y: i32, l: u8) {
        if !self.still && x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.a[(y * self.w + x) as usize] = l;
        }
    }
    pub fn at(&self, x: i32, y: i32) -> u8 {
        self.a[(y.clamp(0, self.h - 1) * self.w + x.clamp(0, self.w - 1)) as usize]
    }
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, l: u8) {
        if self.still {
            return;
        }
        let (x0, x1) = (x.clamp(0, self.w), (x + w).clamp(0, self.w));
        for j in y.max(0)..(y + h).min(self.h) {
            if x1 > x0 {
                self.a[(j * self.w + x0) as usize..(j * self.w + x1) as usize].fill(l);
            }
        }
        if w >= 6 && h >= 6 {
            if let Some(c) = &mut self.chars {
                let (cw, ch) = c.cell;
                for j in 0..c.rows {
                    let m = (j as f32 + 0.5) * ch;
                    if m < y as f32 || m >= (y + h) as f32 {
                        continue;
                    }
                    for i in 0..c.cols {
                        let n = (i as f32 + 0.5) * cw;
                        if n >= x as f32 && n < (x + w) as f32 {
                            c.v[(j * c.cols + i) as usize] = None;
                        }
                    }
                }
            }
        }
    }
    pub fn frame(&mut self, x: i32, y: i32, w: i32, h: i32, l: u8) {
        self.rect(x, y, w, 1, l);
        self.rect(x, y + h - 1, w, 1, l);
        self.rect(x, y, 1, h, l);
        self.rect(x + w - 1, y, 1, h, l);
    }
    /// A filled field with a frame; round corners go in steps.
    pub fn field(&mut self, x: i32, y: i32, w: i32, h: i32, fill: u8, edge: u8, round: bool) {
        if self.still {
            return;
        }
        let cut: &[i32] = if !round {
            &[0]
        } else if h < 30 {
            &[2, 1]
        } else {
            &[5, 3, 2, 1, 1]
        };
        if w >= 6 && h >= 6 {
            self.rect(
                x + 1,
                y + cut.len() as i32,
                w - 2,
                h - 2 * cut.len() as i32,
                fill,
            ); // takes the letters away
        }
        let n = cut.len() as i32;
        for j in 0..h {
            let k = j.min(h - 1 - j);
            let c = if k < n { cut[k as usize] } else { 0 };
            self.row(x + c, y + j, w - 2 * c, if k == 0 { edge } else { fill });
            if k > 0 {
                let p = if k <= n {
                    (cut[k as usize - 1] - c).max(1)
                } else {
                    1
                };
                self.row(x + c, y + j, p, edge);
                self.row(x + w - c - p, y + j, p, edge);
            }
        }
    }
    fn row(&mut self, x: i32, y: i32, w: i32, l: u8) {
        if self.still || y < 0 || y >= self.h {
            return;
        }
        let (a, b) = (x.clamp(0, self.w), (x + w).clamp(0, self.w));
        if b > a {
            self.a[(y * self.w + a) as usize..(y * self.w + b) as usize].fill(l);
        }
    }
    pub fn shade(&mut self, x: i32, y: i32, w: i32, h: i32, l: u8, amount: f32) {
        if self.still {
            return;
        }
        for j in y..y + h {
            for i in x..x + w {
                if bayer(i, j) < amount {
                    self.dot(i, j, l);
                }
            }
        }
    }
    pub fn text(&mut self, x: i32, y: i32, t: &str, l: u8) {
        self.text_k(x, y, t, l, 1);
    }
    pub fn text_k(&mut self, x: i32, y: i32, t: &str, l: u8, k: i32) {
        if self.still {
            return;
        }
        if let Some(c) = &mut self.chars {
            // from the same place, in the terminal's own letters
            let j = ((y as f32 + 3.5 * k as f32) / c.cell.1) as i32;
            let i0 = (x as f32 / c.cell.0).round() as i32;
            for (i, ch) in t.chars().enumerate() {
                let i = i0 + i as i32;
                if i >= 0 && j >= 0 && i < c.cols && j < c.rows {
                    c.v[(j * c.cols + i) as usize] = Some((ch, l));
                }
            }
            return;
        }
        for (n, ch) in t.chars().enumerate() {
            for (i, col) in glyph(ch).iter().enumerate() {
                for j in 0..8 {
                    if col >> j & 1 == 1 {
                        for q in 0..k * k {
                            self.dot(
                                x + (n as i32 * 6 + i as i32) * k + q % k,
                                y + j * k + q / k,
                                l,
                            );
                        }
                    }
                }
            }
        }
    }
    pub fn middle(&mut self, x: i32, y: i32, w: i32, t: &str, l: u8) {
        self.text(x + (w - self.wide(t)) / 2, y, t, l);
    }
    /// Text that ends at x.
    pub fn right(&mut self, x: i32, y: i32, t: &str, l: u8) {
        self.text(x - self.wide(t), y, t, l);
    }
    /// Takes away the letters under a field, also where it covers only a part of them.
    pub fn wipe(&mut self, (x, y, w, h): (i32, i32, i32, i32)) {
        if let Some(c) = &mut self.chars {
            let near = |v: i32, by: f32, n: i32| (v as f32 / by).clamp(0., n as f32);
            let (x0, x1) = (near(x, c.cell.0, c.cols) as i32, near(x + w, c.cell.0, c.cols).ceil() as i32);
            for j in near(y, c.cell.1, c.rows) as i32..near(y + h, c.cell.1, c.rows).ceil() as i32 {
                c.v[(j * c.cols + x0) as usize..(j * c.cols + x1) as usize].fill(None);
            }
        }
    }
    pub fn photo(&mut self, (x, y, w, h): (i32, i32, i32, i32), p: &Photo, show: (i32, i32)) {
        if !self.still && self.photos.len() < 200 {
            self.rect(x, y, w, h, PHOTO + self.photos.len() as u8);
            self.photos.push(Photo { x, y, show, ..p.clone() });
        }
    }
    /// The same, but only as much of it as lies in `c`.
    pub fn photo_in(&mut self, (x, y, w, h): (i32, i32, i32, i32), c: (i32, i32, i32, i32), p: &Photo, show: (i32, i32)) {
        let (x0, y0, x1, y1) = (x.max(c.0), y.max(c.1), (x + w).min(c.0 + c.2), (y + h).min(c.1 + c.3));
        if x1 > x0 && y1 > y0 && !self.still && self.photos.len() < 200 {
            self.rect(x0, y0, x1 - x0, y1 - y0, PHOTO + self.photos.len() as u8);
            self.photos.push(Photo { x, y, show, ..p.clone() });
        }
    }
    /// The colour at one of the terminal's pixels.
    #[inline]
    pub fn color(&self, x: i32, y: i32, p: i32, pal: &Palette) -> Rgb {
        let l = self.a[(y / p * self.w + x / p) as usize];
        if l < PHOTO {
            pal[l as usize]
        } else {
            let f = &self.photos[(l - PHOTO) as usize];
            f.at(x - f.x * p, y - f.y * p)
        }
    }
    /// A row of the terminal's pixels: the same as `color` for each of them, only quicker.
    pub fn row_into(&self, out: &mut Vec<u8>, x0: i32, y: i32, w: i32, p: i32, pal: &Palette) {
        let row = &self.a[(y / p * self.w) as usize..][..self.w as usize];
        let (mut x, end) = (x0, x0 + w);
        while x < end {
            let l = row[(x / p) as usize];
            let mut to = (x / p + 1) * p;
            while to < end && row[(to / p) as usize] == l {
                to += p;
            }
            let to = to.min(end);
            if l < PHOTO {
                (x..to).for_each(|_| out.extend_from_slice(&pal[l as usize]));
            } else {
                let f = &self.photos[(l - PHOTO) as usize];
                let (fx, fy) = (f.x * p, y - f.y * p);
                let fits = x >= fx && fy >= 0 && to - fx <= f.show.0 && fy < f.show.1;
                if fits && f.show == (f.w, f.h) {
                    let at = (fy * f.w + x - fx) as usize * 3;
                    out.extend_from_slice(&f.rgb[at..at + (to - x) as usize * 3]);
                } else if fits && f.show == (f.w * p, f.h * p) {
                    for x in x..to {
                        let at = (fy / p * f.w + (x - fx) / p) as usize * 3;
                        out.extend_from_slice(&f.rgb[at..at + 3]);
                    }
                } else {
                    (x..to).for_each(|x| out.extend_from_slice(&f.at(x - fx, fy)));
                }
            }
            x = to;
        }
    }
    pub fn plain(&self) -> bool {
        self.chars.is_some()
    }
    /// How wide a text comes out.
    pub fn wide(&self, t: &str) -> i32 {
        match &self.chars {
            Some(c) => (t.chars().count() as f32 * c.cell.0) as i32,
            None => wide(t),
        }
    }
    /// An arrow in a small cap.
    pub fn arrow(&mut self, x: i32, y: i32, right: bool, fill: u8, l: u8) {
        if self.plain() {
            return self.text(
                x + 3,
                y - 2,
                if right { ">" } else { "<" },
                if l == GROUND { fill } else { l },
            );
        }
        self.field(x, y, 11, 11, fill, fill, true);
        for i in 0..4 {
            let q = if right { x + 4 + i } else { x + 6 - i };
            self.row_v(q, y + 2 + i, 7 - 2 * i, l);
        }
    }
    fn row_v(&mut self, x: i32, y: i32, h: i32, l: u8) {
        for j in y..y + h {
            self.dot(x, j, l);
        }
    }
    /// An icon: on the light look in ink on paper with an outline, on the dark one in light.
    pub fn icon(&mut self, x: i32, y: i32, g: &Icon, k: i32, paper: bool) {
        if self.still {
            return;
        }
        let map = tones(paper);
        let n = g.n as i32;
        let on =
            |i: i32, j: i32| i >= 0 && j >= 0 && i < n && j < n && g.p[(j * n + i) as usize] >= 0;
        for j in -1..=n {
            for i in -1..=n {
                let l = if on(i, j) {
                    map[g.p[(j * n + i) as usize] as usize]
                } else if paper && (on(i - 1, j) || on(i + 1, j) || on(i, j - 1) || on(i, j + 1)) {
                    TOP
                } else {
                    continue;
                };
                for q in 0..k * k {
                    let (a, b) = (x + i * k + q % k, y + j * k + q / k);
                    self.dot(a, b, l);
                    if !self.solid.is_empty() && a >= 0 && b >= 0 && a < self.w && b < self.h {
                        self.solid[(b * self.w + a) as usize] = true;
                    }
                }
            }
        }
    }
}

impl Canvas {
    /// One of the fine ones, `k` times as large; `p` is how many of the terminal's pixels one of ours has.
    pub fn art(&mut self, x: i32, y: i32, g: &crate::icons::Art, k: i32, p: i32) {
        if self.still || self.photos.len() >= 200 {
            return;
        }
        let l = PHOTO + self.photos.len() as u8;
        let (n, fine) = (crate::icons::N / 2, p * k > 1);
        for j in 0..n * k {
            for i in 0..n * k {
                if g.on[(j / k * n + i / k) as usize] {
                    let (a, b) = (x + i, y + j);
                    self.dot(a, b, l);
                    if !self.solid.is_empty() && a >= 0 && b >= 0 && a < self.w && b < self.h {
                        self.solid[(b * self.w + a) as usize] = true;
                    }
                }
            }
        }
        let (w, rgb) = if fine { (2 * n, g.fine.clone()) } else { (n, g.half.clone()) };
        self.photos.push(Photo { x, y, w, h: w, show: (n * k * p, n * k * p), rgb, quick: false });
    }
}

/// What an icon's four tones are on each look.
pub fn tones(paper: bool) -> [u8; 4] {
    if paper {
        [TOP, QUIET, LIFT, GROUND]
    } else {
        [GROUND, QUIET, TEXT, TOP]
    }
}

// Icons ------------------------------------------------------------------------------------------------------------
pub struct Icon {
    pub n: usize,
    pub p: Vec<i8>,
}
impl Icon {
    fn new(n: usize) -> Icon {
        Icon {
            n,
            p: vec![-1; n * n],
        }
    }
    fn r(&mut self, x: i32, y: i32, w: i32, h: i32, l: i8) {
        for j in y..y + h {
            for i in x..x + w {
                if i >= 0 && j >= 0 && (i as usize) < self.n && (j as usize) < self.n {
                    self.p[j as usize * self.n + i as usize] = l;
                }
            }
        }
    }
    fn sun(&mut self, x0: f32, y0: f32, r: f32, step: Option<i32>) {
        let turn = step.unwrap_or(0) as f32 * 0.1;
        self.each(|x, y| {
            let (x, y) = (x - x0, y - y0);
            let (d, a) = (x.hypot(y), y.atan2(x) + turn);
            (d <= r || (d > r + 1.8 && d <= r + 5.5 && (a * 8.).cos() > 0.45)).then_some(if d <= r { 3 } else { 2 })
        });
    }
    fn cloud(&mut self, dx: i32, dy: i32, l: i8) {
        self.each(|x, y| {
            let (x, y) = (x - dx as f32, y - dy as f32);
            let on = (x + 6.).hypot(y - 2.) <= 5.5 || (x - 1.).hypot(y + 1.) <= 7.5 || (x - 8.).hypot(y - 3.) <= 4.8 || (x.abs() <= 9. && (2. ..7.6).contains(&y));
            (on && y < 7.6).then_some(l)
        });
    }
    fn each(&mut self, f: impl Fn(f32, f32) -> Option<i8>) {
        let m = (self.n as f32 - 1.) / 2.;
        for j in 0..self.n {
            for i in 0..self.n {
                if let Some(l) = f(i as f32 - m, j as f32 - m) {
                    self.p[j * self.n + i] = l;
                }
            }
        }
    }
}

#[cfg(test)]
pub const ICONS: [&str; 29] = [
    "files", "shell", "editor", "machine", "settings", "notes", "web", "keys", "chat", "music", "books", "trash", "picture", "calendar",
    "reminders", "film", "partly", "sun", "moon", "cloud", "fog", "rain", "snow", "storm", "ghost", "github", "spotify", "clock", "cat",
];

pub fn icon(name: &str) -> Icon {
    film(name, None)
}
/// The same as a small film of its own: what the thing does, in steps, over and over. At rest it is the icon.
pub fn film(name: &str, step: Option<i32>) -> Icon {
    let mut g = Icon::new(32);
    let of = |v: &[i32]| step.map_or(v[0], |n| v[n.max(0) as usize % v.len()]);
    let n = step.unwrap_or(0);
    match name {
        "files" => {
            g.r(3, 6, 12, 4, 2);
            g.r(3, 9, 26, 18, 2);
            // a sheet looks out
            let up = of(&[0, 1, 3, 4, 4, 3, 4, 4, 3, 1, 0, 0]);
            g.r(7, 4 - up, 18, 10 + up, 3);
            g.r(10, 7 - up, 9, 2, 0);
            g.r(10, 10 - up, 12, 2, 0);
            g.r(1, 13, 30, 15, 2);
            g.r(1, 13, 30, 2, 3);
            g.r(1, 26, 30, 2, 1);
            g.r(12, 18, 8, 4, 0);
            g.r(13, 19, 6, 2, 3);
        }
        "editor" => {
            g.r(4, 2, 20, 28, 3);
            g.r(19, 2, 5, 5, 1);
            // the pen writes the lines anew
            let (row, far) = (of(&[9, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 9]), of(&[0, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 0]));
            for (i, (j, w)) in [(8, 10), (12, 14), (16, 9), (20, 12), (24, 7)].into_iter().enumerate() {
                let i = i as i32;
                g.r(7, j, if i < row { w } else if i == row { w * far / 2 } else { 0 }, 2, 1);
            }
            let (dx, dy) = if row < 9 { (far * 3 - 8, row * 3 - 8) } else { (0, 0) };
            for i in 0..13 {
                g.r(28 - i + dx, 9 + i + dy, 3, 3, 2);
            }
            g.r(14 + dx, 22 + dy, 3, 3, 0);
            g.r(28 + dx, 7 + dy, 3, 3, 3);
        }
        "machine" => {
            g.each(|x, y| {
                let d = x.hypot(y - 2.5);
                (d <= 14. && y < 9.5).then_some(if d > 11. { 2 } else { 0 })
            });
            g.r(3, 25, 26, 3, 3);
            for a in [180f32, 225., 270., 315., 360.] {
                let (s, c) = a.to_radians().sin_cos();
                g.r((15. + 9. * c) as i32, (17. + 9. * s) as i32, 2, 2, 1);
            }
            // the needle goes up, trembles, falls
            let lean = of(&[72, 20, -40, -90, -110, -60, 10, 70, 110, 104, 110, 90, 72]) as f32 / 100.;
            for i in 0..10 {
                g.r(15 + (i as f32 * lean) as i32, 19 - i, 2, 2, 3);
            }
            g.r(14, 18, 5, 4, 3);
        }
        "settings" => g.each(|x, y| {
            let (d, a) = (x.hypot(y), y.atan2(x) + (n % 8) as f32 * 0.0982);
            if d <= 4.6 {
                Some(0)
            } else if d <= 8. {
                Some(2)
            } else {
                (d <= 11. || (d <= 15. && (a * 8.).cos() > 0.15)).then_some(3)
            }
        }),
        "notes" => {
            g.r(5, 3, 23, 27, 2);
            g.r(7, 3, 21, 25, 3);
            g.r(3, 3, 4, 27, 1);
            for j in (5..29).step_by(5) {
                g.r(1, j, 5, 2, 3);
            }
            let on = of(&[99, 2, 6, 10, 13, 18, 22, 26, 30, 34, 38, 99, 99]);
            for (j, w, from) in [(8, 13, 0), (13, 15, 13), (18, 9, 28)] {
                g.r(10, j, w.min((on - from).max(0)), 2, 1);
            }
            if on < 99 {
                let (j, x) = if on < 13 { (8, on) } else if on < 28 { (13, on - 13) } else { (18, on - 28) };
                g.r(10 + x, j - 2, 2, 5, 0);
            }
        }
        "web" => g.each(|x, y| {
            let d = x.hypot(y);
            (d <= 14.5).then_some(if d > 12.7 {
                3
            } else if (if step.is_none() {
                x.abs() < 1. || ((x / 6.).hypot(y / 14.) - 1.).abs() < 0.16
            } else {
                // it turns
                (0..3).any(|k| {
                    let a = (k as f32 * 1.0472 + n as f32 * 0.17) % std::f32::consts::PI;
                    (x - a.cos() * (1. - (y / 14.).powi(2)).max(0.).sqrt() * 13.).abs() < 0.9
                })
            }) || y.abs() < 1.
                || (y.abs() - 7.).abs() < 1.
            {
                2
            } else {
                0
            })
        }),
        "keys" => {
            g.r(3, 4, 26, 24, 2);
            g.r(3, 26, 26, 3, 1);
            let k = of(&[0, 2, 3, 1, 0, 0, 2, 3, 1, 0, 0, 0]);
            g.r(6, 5 + k, 20, 17, 3);
            for i in 0..5 {
                g.r(15 - i, 9 + i + k, 2 + 2 * i, 1, 0);
            }
            g.r(14, 14 + k, 4, 5, 0);
        }
        "chat" => {
            g.r(2, 4, 28, 18, 3);
            g.r(7, 22, 6, 5, 3);
            for i in 0..3 {
                let up = if step.is_some() && n % 8 == i * 2 + 1 { 3 } else { 0 };
                g.r(8 + i * 6, 11 - up, 4, 4, 1);
            }
        }
        "trash" => {
            // it opens its mouth, twice
            let up = of(&[0, 2, 4, 2, 0, 2, 4, 2, 0, 0, 0, 0]);
            g.r(12, 2 - up, 8, 2, 2);
            for i in 0..11 {
                g.r(5 + 2 * i, 4 - up * i / 10, 2, 3, 3);
            }
            g.r(7, 9, 18, 20, 2);
            for x in [10, 15, 20] {
                g.r(x, 11, 2, 15, 0);
            }
            g.r(7, 28, 18, 2, 3);
        }
        "picture" => {
            g.r(2, 4, 28, 24, 3);
            g.r(4, 6, 24, 20, 0);
            let sun = of(&[9, 11, 13, 16, 19, 21, 21, 18, 15, 12, 9, 7, 8, 9]);
            g.r(20, sun, 4, 4, 3);
            for i in 0..8 {
                g.r(5 + i, 24 - i, 1, 2 + i, 2);
                g.r(20 - i, 24 - i, 1, 2 + i, 2);
            }
            for i in 0..5 {
                g.r(17 + i, 25 - i, 1, 1 + i, 1);
                g.r(27 - i, 25 - i, 1, 1 + i, 1);
            }
        }
        "colors" => {
            // a palette; its drops hop one after the other
            g.each(|x, y| {
                let d = (x / 1.08).hypot(y);
                (d <= 13.5 && (x - 7.).hypot(y - 6.) > 3.6).then_some(if d > 12. { 2 } else { 3 })
            });
            for (i, (x, y)) in [(6, 15), (9, 8), (16, 5), (22, 9)].into_iter().enumerate() {
                let up = if step.is_some() && n % 8 == i as i32 * 2 { 2 } else { 0 };
                g.r(x, y - up, 4, 4, [1, 2, 1, 2][i]);
                g.r(x + 1, y - up, 1, 1, 3);
            }
        }
        "tiling" => {
            // the line between them goes to and fro
            let by = of(&[0, 1, 2, 3, 3, 2, 1, 0, -1, -2, -2, -1]);
            g.r(2, 4, 28, 24, 2);
            g.r(4, 6, 24, 20, 0);
            g.r(5, 7, 10 + by, 18, 3);
            g.r(17 + by, 7, 10 - by, 8, 2);
            g.r(17 + by, 17, 10 - by, 8, 3);
        }
        "books" => {
            let c = of(&[11, 8, 3, -3, -8, -11]);
            g.r(3, 7, 12, 18, 3);
            g.r(17, 7, 12, 18, 3);
            g.r(15, 9, 2, 18, 1);
            for j in (11..22).step_by(4) {
                g.r(6, j, 7, 1, 1);
                g.r(19, j, 7, 1, 1);
            }
            if step.is_some() {
                g.r(if c > 0 { 17 } else { 15 + c }, 6, c.abs(), 18, 2);
            }
        }
        "music" => {
            let (a, b) = (of(&[0, -2, -3, -1, 0, 1]), of(&[0, 1, 0, -2, -3, -1]));
            g.r(10, 4 + a.min(b), 18, 4, 3);
            g.r(10, 4 + a, 3, 20, 3);
            g.r(25, 4 + b, 3, 17, 3);
            g.r(4, 21 + a, 9, 7, 2);
            g.r(19, 18 + b, 9, 7, 2);
        }
        "clock" => {
            g.each(|x, y| (x.hypot(y) <= 14.).then_some(if x.hypot(y) > 12. { 2 } else { 3 }));
            let (a, b) = (n as f32 * 0.5, n as f32 * 0.5 / 12. - 1.);
            for (a, far, l) in [(a, 10., 0i8), (b, 6.5, 0)] {
                g.each(|x, y| {
                    let (u, v) = (x * a.sin() - y * a.cos(), x * a.cos() + y * a.sin());
                    ((-1. ..far).contains(&u) && v.abs() < 1.1).then_some(l)
                });
            }
        }
        // it sleeps, and runs off when somebody comes
        "cat" => {
            if step.is_none() {
                g.each(|x, y| ((x / 12.).powi(2) + ((y - 8.) / 6.).powi(2) <= 1.).then_some(3));
                g.each(|x, y| ((x + 7.).hypot(y - 8.) <= 5.5).then_some(3));
                for x in [4, 10] {
                    g.r(x, 17, 2, 3, 3);
                }
                g.r(5, 24, 2, 1, 0);
                g.r(9, 24, 2, 1, 0);
                g.r(12, 29, 15, 2, 2);
                for (x, y, k) in [(18, 12, 3), (22, 6, 4)] {
                    for i in 0..k {
                        g.r(x + i, y, 1, 1, 2);
                        g.r(x + k - 1 - i, y + i, 1, 1, 2);
                        g.r(x + i, y + k - 1, 1, 1, 2);
                    }
                }
            } else {
                let up = of(&[0, 1, 2, 1]);
                g.r(7, 14 - up, 15, 8, 3);
                g.r(19, 9 - up, 9, 9, 3);
                g.r(19, 6 - up, 2, 3, 3);
                g.r(26, 6 - up, 2, 3, 3);
                g.r(22, 12 - up, 1, 2, 0);
                g.r(26, 12 - up, 1, 2, 0);
                for i in 0..5 {
                    g.r(6 - i, 13 - up - of(&[i, i / 2, 0, i / 2]), 2, 2, 3);
                }
                for (i, x) in of(&[0, 1, 2, 3]).checked_rem(4).map_or([8, 11, 17, 20], |k| [[8, 11, 17, 20], [6, 13, 15, 22], [10, 9, 19, 18], [13, 6, 22, 15]][k as usize]).into_iter().enumerate() {
                    g.r(x, 22 - up, 2, 5 + if (n + i as i32) % 2 == 0 { 1 } else { -1 }, 3);
                }
            }
        }
        // a tree of commits: one runs up along its branch
        "github" => {
            g.each(|x, y| (x.abs().max(y.abs()) <= 14. && x.abs() + y.abs() <= 25.).then_some(3));
            g.r(10, 8, 2, 17, 0);
            for (x, y) in [(20, 14), (19, 15), (18, 16), (17, 17), (15, 18), (13, 19), (12, 20)] {
                g.r(x, y, 2, 2, 0);
            }
            g.r(20, 9, 2, 6, 0);
            for (i, (x, y)) in [(11, 24), (11, 8), (21, 9)].into_iter().enumerate() {
                let big = step.is_some() && (n / 2) % 4 == [0, 1, 2][i];
                let k = 2 + big as i32;
                g.r(x - k, y - k, 2 * k, 2 * k, 0);
                g.r(x - 1, y - 1, 2, 2, if big { 3 } else { 2 });
            }
        }
        // three waves in a round field
        "spotify" => {
            g.each(|x, y| (x.hypot(y) <= 14.5).then_some(3));
            for (i, (y0, half)) in [(-5.5f32, 9.5f32), (0.5, 8.), (6., 6.)].into_iter().enumerate() {
                let swing = if step.is_some() { (n as f32 * 0.7 + i as f32).sin() * 1.6 } else { 0. };
                g.each(|x, y| {
                    let c = y0 + (x + 3.).powi(2) * 0.022 + (x * 0.5 + n as f32 * 0.6).sin() * swing * 0.5;
                    (x.abs() <= half && (y - c).abs() <= 1.3 && x.hypot(y) <= 14.5).then_some(0)
                });
            }
        }
        "calendar" => {
            g.r(3, 5, 26, 25, 3);
            g.r(3, 5, 26, 7, 2);
            for x in [9, 20] {
                g.r(x, 2, 3, 6, 3);
                g.r(x + 1, 3, 1, 4, 0);
            }
            // a day after the other, and then the page turns
            let now = of(&[7, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 99, 98, 97, 7, 7]);
            for i in 0..12 {
                let (x, y) = (6 + i % 4 * 5, 15 + i / 4 * 5);
                g.r(x, y, 3, 3, 1);
                if i == now {
                    g.r(x - 1, y - 1, 5, 5, 0);
                }
            }
            if now > 90 {
                let k = (now - 96) * 6;
                g.r(3, 12, 26, 18, 3);
                g.r(3, 30 - k, 26, k, 1);
                g.r(3, 29 - k, 26, 1, 0);
            }
        }
        // it rings: shakes from step to step, and sends its waves out at both sides
        "reminders" => {
            let c = n % 24;
            let rings = step.is_some() && c < 14;
            let x = if rings { [-2, 0, 2, 0][c as usize % 4] } else { 0 };
            g.each(|u, v| {
                let (u, v) = (u - x as f32 * (v + 13.) / 18., v);
                let w = if v < -2. { 7.5 * (1. - ((v + 2.) / 9.5).powi(2)).max(0.).sqrt() } else { 7.5 + (v + 2.).max(0.) * 0.32 };
                (v > -11.5 && v < 8. && u.abs() <= w).then_some(if u < -w + 3. { 2 } else { 3 })
            });
            g.r(14, 2, 4, 4, 2);
            g.r(4 + x, 23, 24, 3, 2);
            g.r(13 - x, 27, 6, 3, 3);
            if rings {
                for i in 0..2 {
                    let l = if c / 2 % 3 > i { 3 } else { 1 };
                    g.r(4 - i * 4, 11 - i * 3, 2, 7 + i * 6, l as i8);
                    g.r(26 + i * 4, 11 - i * 3, 2, 7 + i * 6, l as i8);
                }
            }
        }
        "film" => {
            g.r(2, 13, 28, 17, 3);
            g.r(2, 13, 28, 5, 1);
            for i in 0..4 {
                g.r(4 + i * 7, 13, 4, 5, 3);
            }
            g.r(6, 21, 15, 2, 1);
            g.r(6, 25, 10, 2, 1);
            // the clapper
            let up = of(&[3, 5, 7, 8, 8, 4, 0, 0, 1, 0, 0, 2, 3, 3]);
            for i in 0..14 {
                let y = 8 - up * i / 13;
                g.r(2 + 2 * i, y, 2, 4, if (i / 2) % 2 == 0 { 3 } else { 1 });
            }
        }
        "sun" => g.sun(0., 0., 7.5, step),
        "moon" => {
            g.each(|x, y| (x.hypot(y) <= 11. && (x - 5.).hypot(y + 3.) > 9.5).then_some(3));
            for (i, (x, y)) in [(22, 6), (26, 14), (19, 12)].into_iter().enumerate() {
                let l = if step.is_some() && (n / 2 + i as i32) % 3 == 0 { 3 } else { 1 };
                g.r(x, y, 2, 2, l);
            }
        }
        "partly" => {
            g.sun(5., -5., 5., step);
            g.cloud(-3 + of(&[0, 0, 1, 1, 2, 2, 2, 1, 1, 0, 0, -1, -1, -1]), 6, 3);
        }
        "cloud" => {
            g.cloud(4 + of(&[0, 0, -1, -1, -2, -2, -1, -1, 0, 0, 1, 1]), -5, 1);
            g.cloud(-2 + of(&[0, 1, 1, 2, 2, 1, 1, 0, 0, -1, -1, 0]), 3, 3);
        }
        "fog" => {
            g.cloud(0, -5, 2);
            for i in 0..3 {
                let k = of(&[0, 1, 2, 3, 2, 1, 0, -1, -2, -3, -2, -1]) * if i == 1 { -1 } else { 1 };
                g.r(4 + k + i % 2 * 3, 21 + i * 4, 21, 2, 3 - (i == 1) as i8);
            }
        }
        "rain" | "storm" | "snow" => {
            for i in 0..5 {
                let (x, k) = (6 + i * 5, (i * 7 + n * if name == "snow" { 1 } else { 2 }) % 13);
                if name == "snow" {
                    let x = x + [0, 1, 1, 0, -1, -1][(k as usize / 2) % 6];
                    g.r(x, 18 + k, 2, 2, 3);
                } else if name == "rain" || i % 4 != 2 {
                    g.r(x - k / 4, 18 + k, 1, 4, 2);
                }
            }
            g.cloud(0, -3, 3);
            if name == "storm" && (step.is_none() || ![2, 3, 5, 6, 7, 8, 9].contains(&(n % 14))) {
                for (x, y, w) in [(16, 18, 5), (14, 21, 5), (13, 23, 7), (15, 25, 3), (13, 27, 3), (12, 29, 2)] {
                    g.r(x, y, w, 3, 3);
                }
            }
        }
        // for a folder with nothing in it
        "ghost" => {
            let y = of(&[0, 0, -1, -2, -2, -3, -3, -2, -2, -1]);
            g.each(|u, v| {
                let v = v - y as f32;
                let w = if v < -3. { 9.5 * (1. - ((v + 3.) / 9.5).powi(2)).max(0.).sqrt() } else { 9.5 };
                let hem = 10. + if ((u + 20.) as i32 / 3 + n / 2) % 2 == 0 { 2. } else { 0. };
                (v > -12.5 && v < hem && u.abs() <= w).then_some(3)
            });
            if of(&[1, 1, 1, 1, 1, 1, 1, 0, 1, 1]) == 1 {
                g.r(11, 11 + y, 3, 4, 0);
                g.r(18, 11 + y, 3, 4, 0);
            } else {
                g.r(11, 13 + y, 3, 1, 0);
                g.r(18, 13 + y, 3, 1, 0);
            }
            g.r(15, 18 + y, 2, 2, 1);
        }
        _ => {
            g.r(1, 3, 30, 22, 3);
            g.r(3, 5, 26, 18, 0);
            for i in 0..4 {
                g.r(6 + i, 8 + i, 2, 1, 3);
                g.r(6 + i, 14 - i, 2, 1, 3);
            }
            g.r(14, 15, of(&[8, 0, 2, 2, 4, 6, 6, 8, 8, 0, 8, 0, 8]), 2, 2);
            g.r(12, 25, 8, 3, 1);
            g.r(7, 28, 18, 2, 2);
        }
    }
    g
}

pub fn lens() -> Icon {
    let mut g = Icon::new(16);
    g.each(|x, y| {
        let d = (x + 1.5).hypot(y + 1.5);
        (d <= 6. && d > 4.).then_some(3)
    });
    for i in 0..5 {
        g.r(10 + i, 10 + i, 2, 2, 3);
    }
    g
}

// Wallpapers: each a drawing in the colour's own steps, worked out for the size of the screen ------------------------
pub const WALLPAPERS: [(&str, &str); 8] = [
    ("mountains", "MOUNTAINS"),
    ("globe", "GLOBE"),
    ("stars", "STARS"),
    ("waves", "WAVES"),
    ("city", "CITY"),
    ("weave", "WEAVE"),
    ("plain", "PLAIN"),
    ("picture", "MY PICTURE"),
];

pub fn wallpaper(c: &mut Canvas, name: &str, word: &str, paper: bool) {
    let (w, h) = (c.w, c.h);
    // from dark to light, as light falls; on paper the night is only a grey
    let [dark, mid, hill, edge, light] = if paper {
        [LIFT, MIST, DEEP, QUIET, GROUND]
    } else {
        [GROUND, DEEP, DEEP, QUIET, TOP]
    };
    c.rect(0, 0, w, h, dark);
    let sky = |c: &mut Canvas, top: f32, end: f32| {
        for y in 0..h {
            let v = ((y as f32 / h as f32 - top) / (end - top))
                .clamp(0., 1.)
                .powf(1.8)
                * 0.9;
            for x in 0..w {
                if bayer(x, y) < v {
                    c.dot(x, y, mid);
                }
            }
        }
    };
    let stars = |c: &mut Canvas, n: i32, low: f32| {
        for i in 0..n * w / 560 {
            let (x, y) = (
                (hash(i, 1, 4) * w as f32) as i32,
                (hash(i, 2, 4) * h as f32 * low) as i32,
            );
            c.dot(
                x,
                y,
                if paper {
                    light
                } else {
                    [QUIET, TEXT, TOP][(i % 3) as usize]
                },
            );
        }
    };
    let moon = |c: &mut Canvas, cx: i32, cy: i32, r: i32| {
        for y in -r..=r {
            for x in -r..=r {
                let d = (x as f32).hypot(y as f32);
                if d <= r as f32 {
                    let q = |a: f32, b: f32, s: f32| {
                        (x as f32 - a * r as f32).hypot(y as f32 - b * r as f32) <= s * r as f32
                    };
                    let hole = q(-0.36, -0.28, 0.22)
                        || q(0.36, 0.36, 0.28)
                        || q(0.2, -0.57, 0.12)
                        || q(-0.42, 0.42, 0.11);
                    let l = if d > r as f32 - 1. && paper {
                        edge
                    } else if hole {
                        if paper {
                            LIFT
                        } else {
                            TEXT
                        }
                    } else {
                        light
                    };
                    c.dot(cx + x, cy + y, l);
                }
            }
        }
    };
    match name {
        "mountains" => {
            sky(c, 0.05, 0.78);
            stars(c, 90, 0.45);
            moon(c, w - w / 9, h / 6 + 4, (h / 13).max(8));
            let ridge = |c: &mut Canvas, base: f32, amp: f32, seed: i32, l: u8, hl: u8| {
                let top: Vec<i32> = (0..=w)
                    .map(|x| {
                        let v: f32 = (0..5)
                            .map(|k| {
                                let t = x as f32 / (170. / (k + 1) as f32) + hash(k, seed, 9) * 6.;
                                ((t.rem_euclid(2.)) - 1.).abs() * amp / (k as f32 + 1.3)
                            })
                            .sum();
                        (base - v) as i32
                    })
                    .collect();
                for x in 0..w {
                    let (t, n) = (top[x as usize], top[x as usize + 1]);
                    for y in t..h {
                        c.dot(x, y, l);
                    }
                    if n > t {
                        for y in t..t + (4. + amp * 0.25) as i32 {
                            if bayer(x, y) < 0.5 {
                                c.dot(x, y, hl);
                            }
                        }
                    }
                    c.dot(x, t, hl);
                }
            };
            let k = h as f32 / 368.;
            ridge(
                c,
                268. * k,
                60. * k,
                3,
                hill,
                if paper { edge } else { TEXT },
            );
            ridge(
                c,
                300. * k,
                42. * k,
                8,
                if paper { MIST } else { LIFT },
                edge,
            );
            let y0 = (304. * k) as i32;
            for y in y0..h {
                for x in 0..w {
                    c.dot(x, y, if bayer(x, y) < 0.18 { mid } else { dark });
                }
            }
            for (i, y) in (y0 + 2..h).step_by(5).enumerate() {
                let (i, y) = (i as i32, y);
                let half = 12 + (y - y0) * 7 / 10;
                c.rect(
                    w - w / 9 - half + (i * 7 % 9),
                    y,
                    half * 2 - (i * 5 % 14),
                    1,
                    if i % 2 == 0 {
                        edge
                    } else if paper {
                        light
                    } else {
                        TEXT
                    },
                );
            }
        }
        "globe" => {
            let (cx, cy, b) = (w / 2, h * 45 / 100, h * 30 / 100);
            let a = (b * 9 / 5).min(w * 42 / 100);
            let [thin, thick, bright] = if paper {
                [DEEP, QUIET, TOP]
            } else {
                [QUIET, TEXT, TOP]
            };
            let band = b * 3 / 10;
            let ring = |c: &mut Canvas, rx: f32, l: u8, all: bool| {
                let n = 8 * a;
                for i in 0..n {
                    let (s, k) = (i as f32 / n as f32 * std::f32::consts::TAU).sin_cos();
                    let (x, y) = ((rx * k).round() as i32, (b as f32 * s).round() as i32);
                    if all || y.abs() > band {
                        c.dot(cx + x, cy + y, l);
                    }
                }
            };
            ring(c, a as f32 * 0.3, thin, false);
            ring(c, a as f32 * 0.64, thin, false);
            ring(c, a as f32, thick, true);
            let half = (a as f32 * (1. - (band as f32 / b as f32).powi(2)).sqrt()) as i32;
            for y in [-band, band] {
                c.rect(cx - half, cy + y, half * 2, 1, thick);
            }
            let n = word.chars().count().clamp(1, 16) as i32;
            let k = (band * 3 / 2 / 7).min(half * 9 / 5 / (n * 6)).max(1);
            let word: String = word.chars().take(16).collect();
            c.text_k(cx - (n * 6 - 1) * k / 2, cy - 7 * k / 2, &word, bright, k);
        }
        "stars" => {
            sky(c, 0.5, 1.4);
            stars(c, 420, 1.);
            for i in 0..w / 40 {
                let (x, y) = (
                    (hash(i, 5, 1) * w as f32) as i32,
                    (hash(i, 6, 1) * h as f32) as i32,
                );
                for (dx, dy) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                    c.dot(x + dx, y + dy, light);
                }
            }
        }
        "waves" => {
            for y in 0..h {
                for x in 0..w {
                    let t = y as f32 / 26.
                        + (x as f32 / 46.).sin() * 0.9
                        + (x as f32 / 131. + 1.).sin() * 1.4;
                    let v = (t - t.floor()) * (0.25 + 0.6 * y as f32 / h as f32);
                    if bayer(x, y) < v {
                        c.dot(x, y, mid);
                    }
                    if t - t.floor() > 0.94 {
                        c.dot(x, y, edge);
                    }
                }
            }
        }
        "city" => {
            sky(c, 0., 0.8);
            stars(c, 70, 0.4);
            moon(c, w / 7, h / 5, (h / 16).max(7));
            for (layer, l) in [(0, hill), (1, if paper { MIST } else { LIFT })] {
                let mut x = -6;
                let mut i = 0;
                while x < w {
                    let bw = 18 + (hash(i, layer, 2) * 26.) as i32;
                    let bh = h * (22 + layer * -6 + (hash(i, layer, 3) * 26.) as i32) / 100;
                    let y = h - h / 8 - bh;
                    c.rect(x, y, bw, h, l);
                    c.rect(x, y, bw, 1, edge);
                    c.rect(x, y, 1, h, edge);
                    for wy in (y + 5..h - 4).step_by(7) {
                        for wx in (x + 4..x + bw - 3).step_by(5) {
                            if hash(wx, wy, 7 + layer) > 0.72 {
                                c.rect(
                                    wx,
                                    wy,
                                    2,
                                    3,
                                    if paper {
                                        light
                                    } else if hash(wx, wy, 5) > 0.7 {
                                        TOP
                                    } else {
                                        TEXT
                                    },
                                );
                            }
                        }
                    }
                    x += bw + (hash(i, layer, 5) * 5.) as i32;
                    i += 1;
                }
            }
        }
        "weave" => {
            let (a, b) = if paper { (LIFT, DEEP) } else { (GROUND, DEEP) };
            for y in 0..h {
                for x in 0..w {
                    c.dot(
                        x,
                        y,
                        if (x + y) & 1 == 0 && (paper || (x & 2) == 0) {
                            b
                        } else {
                            a
                        },
                    );
                }
            }
        }
        _ => c.rect(0, 0, w, h, if paper { LIFT } else { GROUND }),
    }
}

/// Somebody's own picture in the colour's own steps, as large as the screen.
pub fn picture(c: &mut Canvas, path: &str, paper: bool, pal: &Palette) -> Result<(), String> {
    let path = match (path.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(h)) => format!("{h}/{rest}"),
        _ => path.to_string(),
    };
    let i = image::ImageReader::open(&path)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| format!("Picture: {e}"))?
        .decode()
        .map_err(|e| format!("Picture: {e}"))?;
    let g = i
        .resize_to_fill(
            c.w as u32,
            c.h as u32,
            image::imageops::FilterType::Triangle,
        )
        .to_luma8();
    // spread over all the light there is
    let mut all: Vec<u8> = g.pixels().map(|p| p.0[0]).collect();
    all.sort_unstable();
    let (lo, hi) = (all[all.len() / 50] as f32, all[all.len() * 49 / 50] as f32);
    let mut steps = if paper {
        [TOP, QUIET, DEEP, LIFT, GROUND]
    } else {
        [GROUND, DEEP, QUIET, TEXT, TOP]
    };
    steps.sort_by(|a, b| light(pal[*a as usize]).total_cmp(&light(pal[*b as usize])));
    let tone = steps.map(|s| light(pal[s as usize]));
    for (x, y, p) in g.enumerate_pixels() {
        let v = ((p.0[0] as f32 - lo) / (hi - lo).max(1.)).clamp(0., 1.);
        let v = tone[0] + v * (tone[4] - tone[0]);
        let k = (1..5).find(|k| v <= tone[*k]).unwrap_or(4);
        let part = (v - tone[k - 1]) / (tone[k] - tone[k - 1]).max(0.001);
        c.dot(
            x as i32,
            y as i32,
            steps[if part > bayer(x as i32, y as i32) {
                k
            } else {
                k - 1
            }],
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn everything_can_be_drawn() {
        for i in ICONS {
            assert!(icon(i).p.iter().any(|p| *p >= 0), "{i}");
        }
        for (w, h) in [(80, 60), (400, 300), (900, 500)] {
            for (id, _) in WALLPAPERS {
                wallpaper(&mut Canvas::new(w, h, None), id, "HELLO", false);
                wallpaper(&mut Canvas::new(w, h, None), id, "", true);
            }
        }
    }
}

#[cfg(test)]
mod font {
    /// For `src/fonts/pixel.py`, which makes a font for web pages out of these.
    #[test]
    #[ignore]
    fn font_dots() {
        for c in (0x21..0x7f).chain(0xa1..0x180).chain(0x370..0x3ff).chain(0x400..0x460).chain([0x2013, 0x2014, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2026, 0x20ac, 0x20b9, 0x2190, 0x2192, 0x2713]).filter_map(char::from_u32) {
            println!("dots {} {:?}", c as u32, super::glyph(c));
        }
    }
}
