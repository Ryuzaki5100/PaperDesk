//! What goes out to the terminal: only what is different from last time. The pixel layer is cut into tiles of 8 x 4
//! characters; a tile that has been sent before is only told where to be. Everything goes out as one whole picture.

use crate::{canvas::{Canvas, PHOTO}, keys::base64, theme::*};
use ratatui_core::{
    buffer::{Buffer, Cell},
    layout::Rect,
    style::{Color, Modifier},
};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    io::Write,
};

/// How large everything is: characters, their pixels on the glass, and how many of those a pixel of ours has.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Geo {
    pub cols: i32,
    pub rows: i32,
    pub cw: i32,
    pub ch: i32,
    pub p: i32,
    pub pixels: bool,
}
impl Geo {
    pub fn new(cols: i32, rows: i32, cell: (i32, i32), pixels: bool) -> Geo {
        let (cw, ch) = if pixels && cell.0 > 2 && cell.1 > 4 {
            cell
        } else {
            (8, 16)
        };
        Geo {
            cols: cols.max(20),
            rows: rows.max(8),
            cw,
            ch,
            p: ((ch + 4) / 8).max(1),
            pixels,
        }
    }
    /// So many characters are at least so many of our pixels.
    pub fn cells(&self, w: i32, h: i32) -> (i32, i32) {
        (
            (w * self.p + self.cw - 1) / self.cw,
            (h * self.p + self.ch - 1) / self.ch,
        )
    }
    /// The whole of it, in our pixels.
    pub fn size(&self) -> (i32, i32) {
        ((self.cols * self.cw + self.p - 1) / self.p, (self.rows * self.ch + self.p - 1) / self.p)
    }
    pub fn canvas(&self) -> Canvas {
        let (w, h) = self.size();
        Canvas::new(w, h, (!self.pixels).then_some((self.cols, self.rows)))
    }
}

const TW: i32 = 8;
pub const TH: i32 = 4;
const KEEP: usize = 500; // pictures the terminal is asked to remember
const UNDER: i32 = -1073741825; // under every character that has a ground of its own

#[derive(Clone)]
pub struct Cursor {
    pub x: i32,
    pub y: i32,
    pub shape: u8, // as DECSCUSR has them
}

pub struct Screen {
    geo: Geo,
    last: Buffer,
    tiles: Vec<u32>, // the picture at each place
    known: HashMap<u64, (u32, u64)>,
    next: u32,
    beat: u64,
    shape: u8,
    ground: Option<Rgb>,
    png: bool,
    /// how much one picture of the whole may weigh
    pub budget: usize,
    /// something is there only at half its size
    pub rough: bool,
    /// what a fine tile of a photo weighs, by experience
    weight: f32,
}

impl Screen {
    /// For a terminal of which nothing is known: the first picture is a whole one.
    pub fn new(geo: Geo, png: bool) -> Screen {
        let n = ((geo.cols + TW - 1) / TW * ((geo.rows + TH - 1) / TH)) as usize;
        Screen {
            geo,
            last: Buffer::empty(Rect::new(0, 0, geo.cols as u16, geo.rows as u16)),
            tiles: vec![0; n],
            known: HashMap::new(),
            next: 1,
            beat: 0,
            shape: 255,
            ground: None,
            png,
            budget: usize::MAX,
            rough: false,
            weight: 3000.,
        }
    }

    pub fn frame(
        &mut self,
        c: &Canvas,
        mut buf: Buffer,
        pal: &Palette,
        lines: bool,
        soft: bool, // photos may come at half their size, for speed
        cursor: Option<Cursor>,
    ) -> Vec<u8> {
        let mut out: Vec<u8> = b"\x1b[?2026h\x1b[?25l".to_vec();
        self.beat += 1;
        let g = pal[GROUND as usize];
        if self.ground != Some(g) {
            let _ = write!(
                out,
                "\x1b]11;rgb:{:02x}/{:02x}/{:02x}\x1b\\",
                g[0], g[1], g[2]
            );
        }
        if self.beat == 1 {
            // clearing throws the terminal's pictures away as well, so it happens only here
            out.extend(b"\x1b_Ga=d,d=A,q=2\x1b\\\x1b[0m\x1b[2J");
        }
        self.ground = Some(g);
        if self.geo.pixels && c.still && self.beat > 1 {
            // the pictures are as they were
        } else if self.geo.pixels {
            self.pictures(c, pal, lines, soft, &mut out);
        } else {
            self.blocks(c, pal, &mut buf);
        }
        let mut pen = Pen::default();
        for (x, y, cell) in self.last.diff(&buf) {
            pen.put(&mut out, x, y, cell);
        }
        out.extend(b"\x1b[0m");
        if let Some(k) = cursor {
            if k.shape != self.shape {
                let _ = write!(out, "\x1b[{} q", k.shape);
                self.shape = k.shape;
            }
            let _ = write!(out, "\x1b[{};{}H\x1b[?25h", k.y + 1, k.x + 1);
        }
        out.extend(b"\x1b[?2026l\x1b[5n"); // and: say when it is there
        self.last = buf;
        out
    }

    fn pictures(&mut self, c: &Canvas, pal: &Palette, lines: bool, soft: bool, out: &mut Vec<u8>) {
        let Geo { cols, rows, cw, ch, p, .. } = self.geo;
        let (mut jobs, mut places): (Vec<Job>, Vec<u8>) = (vec![], vec![]);
        // on a narrow way pictures come at half their size first, and are made fine bit by bit when nothing else is to do
        let narrow = self.budget != usize::MAX;
        let poor = self.budget < 20_000;
        let mut left = self.budget as f32;
        self.rough = false;
        let t = std::time::Instant::now();
        // what there is to compare is much, and goes to all of the processor's cores
        let ys: Vec<i32> = (0..rows).step_by(TH as usize).collect();
        let this = &*self;
        let look = &|ys: &[i32]| {
            let mut all = vec![];
            for ty in ys.iter().copied() {
            for tx in (0..cols).step_by(TW as usize) {
                let (x0, y0) = (tx * cw, ty * ch);
                let (w, h) = (TW.min(cols - tx) * cw, TH.min(rows - ty) * ch);
                let mut key = Key(0);
                let (mut photo, mut only) = (false, true);
                for y in y0 / p..=(y0 + h - 1) / p {
                    let row = &c.a[(y * c.w + x0 / p) as usize..=(y * c.w + (x0 + w - 1) / p) as usize];
                    photo |= row.iter().any(|l| *l >= PHOTO);
                    // letters and our own drawing always come sharp
                    only &= row.iter().all(|l| *l >= PHOTO && c.photos[(*l - PHOTO) as usize].quick);
                    key.add(row);
                }
                if photo {
                    this.of_photo(c, (x0, y0, w, h), &mut key);
                }
                let name = |half: bool| {
                    let mut all = DefaultHasher::new();
                    (x0 % p, y0 % p, w, h, lines, half, pal, key.0).hash(&mut all);
                    all.finish()
                };
                // what the terminal has already comes sharp at no cost
                let fine = name(false);
                let can = photo && only && w % 2 == 0 && h % 2 == 0 && !this.known.contains_key(&fine) && !this.few(c, (x0, y0, w, h));
                all.push(((tx, ty), (x0, y0, w, h), photo, can, fine, name(true)));
            }
            }
            all
        };
        let all: Vec<_> = if c.photos.is_empty() {
            look(&ys)
        } else {
            std::thread::scope(|s| {
                let (first, rest) = ys.split_at(ys.len().div_ceil(4));
                let rest: Vec<_> = rest.chunks(ys.len().div_ceil(4)).map(|y| s.spawn(move || look(y))).collect();
                let mut all = look(first);
                rest.into_iter().for_each(|t| all.extend(t.join().unwrap_or_default()));
                all
            })
        };
        crate::pace::took("picture: compare", t);
        // a button that lights up, a few letters: that comes sharp at once; only when much moves, speed goes first
        let fresh = all.iter().filter(|t| t.3).count();
        let much = fresh * if poor { 12 } else { 3 } > self.tiles.len();
        let soft = soft && much;
        for (n, ((tx, ty), (x0, y0, w, h), photo, can, fine, coarse)) in all.into_iter().enumerate() {
            {
                let mut half = can && soft;
                if can && !soft && narrow {
                    // the coarse one is there already: now the fine one, as far as it goes
                    let there = self.known.contains_key(&coarse);
                    half = if there { left <= 0. } else { much };
                    self.rough |= half;
                    left -= if half { self.weight / 4. } else { self.weight };
                }
                let key = if half { coarse } else { fine };
                let old = self.tiles[n];
                let id = match self.known.get_mut(&key) {
                    Some(k) => {
                        k.1 = self.beat;
                        k.0
                    }
                    None => {
                        let id = self.next;
                        self.next += 1;
                        self.known.insert(key, (id, self.beat));
                        jobs.push(Job { id, r: (x0, y0, w, h), half, photo });
                        id
                    }
                };
                let n = n + 1;
                if id != old {
                    let _ = write!(places, "\x1b[{};{}H\x1b_Ga=p,q=2,C=1,i={id},p={n},z={UNDER}", ty + 1, tx + 1);
                    if half {
                        let _ = write!(places, ",c={},r={}", w / cw, h / ch); // drawn larger by the terminal
                    }
                    places.extend(b"\x1b\\");
                    if old != 0 {
                        let _ = write!(places, "\x1b_Ga=d,d=i,q=2,i={old},p={n}\x1b\\");
                    }
                    self.tiles[n - 1] = id;
                }
            }
        }
        let png = self.png;
        let pack = if self.budget < 200_000 { 5 } else if narrow { 3 } else { 2 };
        let (before, fine) = (out.len(), jobs.iter().filter(|j| j.photo && !j.half).count());
        // much to do is shared between the processor's cores
        let share = if jobs.len() > 8 { jobs.len().div_ceil(4) } else { jobs.len().max(1) };
        let make = |j: &[Job]| {
            let mut o = vec![];
            j.iter().for_each(|j| send(&mut o, j, c, pal, lines, p, png, pack));
            o
        };
        if jobs.len() > 8 {
            std::thread::scope(|s| {
                let all: Vec<_> = jobs.chunks(share).map(|j| s.spawn(move || make(j))).collect();
                all.into_iter().for_each(|t| out.extend(t.join().unwrap_or_default()));
            });
        } else {
            out.extend(make(&jobs));
        }
        if fine > 3 && fine == jobs.len() {
            self.weight += ((out.len() - before) as f32 / fine as f32 - self.weight) * 0.3;
        }
        out.extend(places);
        if self.known.len() > KEEP + self.tiles.len() {
            let mut all: Vec<_> = self
                .known
                .iter()
                .map(|(k, v)| (v.1, v.0, *k))
                .filter(|v| v.0 < self.beat)
                .collect();
            all.sort_unstable();
            for (_, id, key) in all.into_iter().take(KEEP / 2) {
                self.known.remove(&key);
                let _ = write!(out, "\x1b_Ga=d,d=I,q=2,i={id}\x1b\\");
            }
        }
    }

    /// What of the photos lies in a tile.
    fn of_photo(&self, c: &Canvas, (x0, y0, w, h): (i32, i32, i32, i32), key: &mut Key) {
        let p = self.geo.p;
        for f in &c.photos {
            let (fx, fy) = (f.x * p, f.y * p);
            let (a, b) = (x0.max(fx) - fx, (x0 + w).min(fx + f.show.0) - fx);
            if a >= b || f.w <= 0 || f.show.0 <= 0 {
                continue;
            }
            key.one((x0 - fx) as u64);
            for y in y0.max(fy) - fy..(y0 + h).min(fy + f.show.1) - fy {
                let y = (y * f.h / f.show.1).clamp(0, f.h - 1);
                let (a, b) = ((a * f.w / f.show.0).min(f.w - 1), (b * f.w / f.show.0).clamp(1, f.w));
                key.add(&f.rgb[((y * f.w + a) * 3) as usize..((y * f.w + b) * 3) as usize]);
            }
        }
    }

    /// Writing in a few clear colours weighs no more sharp than it does blurred: then it comes sharp at once.
    fn few(&self, c: &Canvas, (x0, y0, w, h): (i32, i32, i32, i32)) -> bool {
        let p = self.geo.p;
        let (mut seen, mut n) = ([[0u8; 3]; 16], 0);
        for f in &c.photos {
            let (fx, fy) = (f.x * p, f.y * p);
            let (a, b) = (x0.max(fx) - fx, (x0 + w).min(fx + f.show.0) - fx);
            let (up, down) = (y0.max(fy) - fy, (y0 + h).min(fy + f.show.1) - fy);
            if a >= b || up >= down {
                continue;
            }
            if f.show != (f.w, f.h) {
                return false;
            }
            for y in up..down {
                let mut last = None;
                for v in f.rgb[((y * f.w + a) * 3) as usize..((y * f.w + b) * 3) as usize].as_chunks::<3>().0 {
                    if last == Some(*v) || seen[..n].contains(v) {
                        last = Some(*v);
                        continue;
                    }
                    if n == seen.len() {
                        return false;
                    }
                    seen[n] = *v;
                    n += 1;
                    last = Some(*v);
                }
            }
        }
        true
    }

    /// Without pictures: every character shows four fields in two colours, each colour the mean of what lies there, so
    /// that fine lines and dots become tones and do not get lost. Our letters are the terminal's own.
    fn blocks(&self, c: &Canvas, pal: &Palette, buf: &mut Buffer) {
        let Geo { cols, rows, cw, ch, p, .. } = self.geo;
        let Some(chars) = &c.chars else { return };
        let rgb = |[r, g, b]: Rgb| Color::Rgb(r, g, b);
        let (w, h) = (cw / p, ch / p); // 4 x 8
        const SIGNS: [char; 8] = [' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛']; // which fields have the first colour
        for y in 0..rows {
            for x in 0..cols {
                let cell = &mut buf[(x as u16, y as u16)];
                if cell.bg != Color::Reset {
                    continue;
                }
                let (x0, y0) = (x * w, y * h);
                if let Some((l, tone)) = chars.v[(y * cols + x) as usize] {
                    // the ground of a letter is what most of its field is
                    let mut n = [0; 10];
                    for j in 0..h {
                        for i in 0..w {
                            n[c.at(x0 + i, y0 + j).min(9) as usize] += 1;
                        }
                    }
                    let most = (0..10).max_by_key(|i| n[*i]).unwrap_or(0);
                    cell.set_char(l).set_fg(rgb(pal[tone as usize])).set_bg(rgb(pal[most]));
                    continue;
                }
                let q: [[f32; 3]; 4] = std::array::from_fn(|k| {
                    let (qx, qy) = (x0 + k as i32 % 2 * w / 2, y0 + k as i32 / 2 * h / 2);
                    let mut sum = [0.; 3];
                    for j in 0..h / 2 {
                        for i in 0..w / 2 {
                            let v = c.color(((qx + i) * p).min(c.w * p - 1), ((qy + j) * p).min(c.h * p - 1), p, pal);
                            for (s, v) in sum.iter_mut().zip(v) {
                                *s += v as f32;
                            }
                        }
                    }
                    sum.map(|v| v / (w / 2 * (h / 2)) as f32)
                });
                // of all ways to share four fields between two colours, the one that is nearest
                let mean = |m: usize, on: bool| {
                    let (mut n, mut sum) = (0f32, [0f32; 3]);
                    for (k, v) in q.iter().enumerate() {
                        if (m >> k & 1 == 1) == on {
                            n += 1.;
                            (0..3).for_each(|i| sum[i] += v[i]);
                        }
                    }
                    sum.map(|v| v / n.max(1.))
                };
                let off = |m: usize| -> f32 {
                    let (a, b) = (mean(m, true), mean(m, false));
                    let far = |k: usize| (0..3).map(|i| (q[k][i] - if m >> k & 1 == 1 { a[i] } else { b[i] }).powi(2)).sum::<f32>();
                    (0..4).map(far).sum()
                };
                let mut best = 0;
                let mut least = off(0);
                for m in 1..8 {
                    let o = off(m);
                    if o + 30. < least {
                        (best, least) = (m, o);
                    }
                }
                let col = |v: [f32; 3]| rgb(v.map(|v| v.round() as u8));
                cell.set_char(SIGNS[best]).set_fg(col(mean(best, best > 0))).set_bg(col(mean(best, false)));
            }
        }
    }
}

struct Job {
    id: u32,
    r: (i32, i32, i32, i32),
    half: bool,
    photo: bool,
}
/// Tells pictures apart, quickly.
pub struct Key(pub u64);
impl Key {
    #[inline]
    pub fn add(&mut self, b: &[u8]) {
        let mut it = b.chunks_exact(8);
        for w in &mut it {
            self.one(u64::from_le_bytes(w.try_into().unwrap()));
        }
        it.remainder().iter().for_each(|b| self.one(*b as u64 + 256));
    }
    #[inline]
    pub fn one(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(29) ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 ^= self.0 >> 32;
    }
}

/// The photo that fills a tile, if it is only one and lies there point for point.
fn whole_photo(c: &Canvas, (x0, y0, w, h): (i32, i32, i32, i32), p: i32) -> Option<&crate::canvas::Photo> {
    let l = c.a[(y0 / p * c.w + x0 / p) as usize];
    let f = c.photos.get(l.checked_sub(PHOTO)? as usize)?;
    let inside = f.show == (f.w, f.h) && x0 >= f.x * p && y0 >= f.y * p && x0 + w <= f.x * p + f.w && y0 + h <= f.y * p + f.h;
    (inside && (y0 / p..=(y0 + h - 1) / p).all(|y| c.a[(y * c.w + x0 / p) as usize..=(y * c.w + (x0 + w - 1) / p) as usize].iter().all(|v| *v == l))).then_some(f)
}

/// One tile, packed. Where the terminal reads PNG: with a table of its colours as long as there are at most 256, which is
/// the case for nearly everything but photos, and makes it several times shorter.
fn send(out: &mut Vec<u8>, job: &Job, c: &Canvas, pal: &Palette, lines: bool, p: i32, png: bool, pack: u32) {
    let (id, (x0, y0, w, h)) = (job.id, job.r);
    let by = 1 + job.half as i32;
    let (tw, th) = ((w / by) as usize, (h / by) as usize);
    let mut rgb: Vec<u8> = Vec::with_capacity(tw * th * 3);
    let plain = (!lines).then(|| whole_photo(c, job.r, p)).flatten();
    if let Some(f) = plain {
        // nothing but one photo as large as it is: its rows as they are
        let row = f.w as usize * 3;
        let from = |y: i32| (y - f.y * p) as usize * row + (x0 - f.x * p) as usize * 3;
        for y in (y0..y0 + h).step_by(by as usize) {
            let a = &f.rgb[from(y)..][..w as usize * 3];
            if !job.half {
                rgb.extend_from_slice(a);
                continue;
            }
            let b = &f.rgb[from(y + 1)..][..w as usize * 3];
            for (a, b) in a.as_chunks::<6>().0.iter().zip(b.as_chunks::<6>().0) {
                rgb.extend_from_slice(&std::array::from_fn::<u8, 3, _>(|i| ((a[i] as u16 + a[i + 3] as u16 + b[i] as u16 + b[i + 3] as u16 + 2) / 4) as u8 & 0xF8));
            }
        }
    }
    for y in (y0..if plain.is_some() { y0 } else { y0 + h }).step_by(by as usize) {
        let dark = lines && !job.photo && (y % (2 * p)) >= p;
        if y > y0 && by == 1 && y % p != 0 && !job.photo && !lines {
            let from = rgb.len() - tw * 3; // the same row of ours once more
            rgb.extend_from_within(from..);
            continue;
        }
        if by == 1 && !dark {
            c.row_into(&mut rgb, x0, y, w, p, pal);
            continue;
        }
        for x in (x0..x0 + w).step_by(by as usize) {
            let mut v = c.color(x, y, p, pal);
            if job.half {
                // the mean of four, in fewer steps, so that it is short
                let q = [c.color(x + 1, y, p, pal), c.color(x, y + 1, p, pal), c.color(x + 1, y + 1, p, pal)];
                v = std::array::from_fn(|i| ((v[i] as u16 + q[0][i] as u16 + q[1][i] as u16 + q[2][i] as u16 + 2) / 4) as u8 & 0xF8);
            }
            if dark {
                v = v.map(|v| (v as u16 * 7 / 10) as u8);
            }
            rgb.extend_from_slice(&v);
        }
    }
    let level = flate2::Compression::new(if job.photo && pack == 2 { 1 } else { pack });
    let mut z = flate2::write::ZlibEncoder::new(Vec::with_capacity(4096), level);
    let data = if png {
        let table = table(&rgb);
        let (kind, wide, raw) = match &table {
            Some((_, at)) => (3u8, tw, at),
            None => (2, tw * 3, &rgb),
        };
        let mut row = vec![0u8; wide + 1];
        for j in 0..th {
            let now = &raw[j * wide..(j + 1) * wide];
            let up = (j > 0).then(|| &raw[(j - 1) * wide..j * wide]);
            if up == Some(now) {
                row.fill(0);
                row[0] = 2; // as the one above
            } else if kind == 3 {
                row[0] = 0;
                row[1..].copy_from_slice(now);
            } else {
                row[0] = 1; // what is different from the point at the left
                for (i, v) in now.iter().enumerate() {
                    row[i + 1] = v.wrapping_sub(if i < 3 { 0 } else { now[i - 3] });
                }
            }
            let _ = z.write_all(&row);
        }
        let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut part = |name: &[u8; 4], d: &[u8]| {
            let mut crc = flate2::Crc::new();
            crc.update(name);
            crc.update(d);
            b.extend((d.len() as u32).to_be_bytes());
            b.extend(name);
            b.extend(d);
            b.extend(crc.sum().to_be_bytes());
        };
        let mut head = [(tw as u32).to_be_bytes(), (th as u32).to_be_bytes()].concat();
        head.extend([8, kind, 0, 0, 0]);
        part(b"IHDR", &head);
        if let Some((colors, _)) = &table {
            part(b"PLTE", colors);
        }
        part(b"IDAT", &z.finish().unwrap_or_default());
        part(b"IEND", &[]);
        b
    } else {
        let _ = z.write_all(&rgb);
        z.finish().unwrap_or_default()
    };
    let data = base64(&data);
    let mut parts = data.as_bytes().chunks(4096).peekable();
    let mut first = true;
    while let Some(d) = parts.next() {
        let more = parts.peek().is_some() as u8;
        if first && png {
            let _ = write!(out, "\x1b_Ga=t,q=2,f=100,i={id},m={more};");
        } else if first {
            let _ = write!(out, "\x1b_Ga=t,q=2,f=24,o=z,s={tw},v={th},i={id},m={more};");
        } else {
            let _ = write!(out, "\x1b_Gq=2,m={more};");
        }
        first = false;
        out.extend_from_slice(d);
        out.extend(b"\x1b\\");
    }
}

/// The colours of a picture and which of them each point has; nothing if there are more than 256.
fn table(rgb: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut seen = [(u32::MAX, 0u8); 1024];
    let (mut colors, mut at) = (vec![], Vec::with_capacity(rgb.len() / 3));
    let mut last = (u32::MAX, 0u8);
    for v in rgb.chunks_exact(3) {
        let c = (v[0] as u32) << 16 | (v[1] as u32) << 8 | v[2] as u32;
        if c != last.0 {
            let mut k = (c.wrapping_mul(0x9E37_79B1) >> 22) as usize;
            while seen[k].0 != c {
                if seen[k].0 == u32::MAX {
                    if colors.len() == 768 {
                        return None;
                    }
                    seen[k] = (c, (colors.len() / 3) as u8);
                    colors.extend_from_slice(v);
                    break;
                }
                k = (k + 1) % 1024;
            }
            last = seen[k];
        }
        at.push(last.1);
    }
    Some((colors, at))
}

#[derive(Default)]
struct Pen {
    at: Option<(u16, u16)>,
    fg: Option<Color>,
    bg: Option<Color>,
    how: Modifier,
}
impl Pen {
    fn put(&mut self, out: &mut Vec<u8>, x: u16, y: u16, c: &Cell) {
        if self.at != Some((x, y)) {
            let _ = write!(out, "\x1b[{};{}H", y + 1, x + 1);
        }
        if self.how != c.modifier || self.fg.is_none() {
            out.extend(b"\x1b[0");
            for (m, n) in [
                (Modifier::BOLD, "1"),
                (Modifier::DIM, "2"),
                (Modifier::ITALIC, "3"),
                (Modifier::UNDERLINED, "4"),
                (Modifier::CROSSED_OUT, "9"),
            ] {
                if c.modifier.contains(m) {
                    let _ = write!(out, ";{n}");
                }
            }
            out.push(b'm');
            (self.fg, self.bg) = (Some(Color::Reset), Some(Color::Reset));
            self.how = c.modifier;
        }
        for (now, want, n) in [(&mut self.fg, c.fg, 38), (&mut self.bg, c.bg, 48)] {
            if *now != Some(want) {
                let _ = match want {
                    Color::Rgb(r, g, b) => write!(out, "\x1b[{n};2;{r};{g};{b}m"),
                    _ => write!(out, "\x1b[{}m", n + 1),
                };
                *now = Some(want);
            }
        }
        out.extend(c.symbol().as_bytes());
        // a wide sign may be drawn otherwise than counted: say the place again after anything but plain letters
        self.at = (c.symbol().len() == 1).then_some((x + 1, y));
    }
}

#[cfg(test)]
mod speed {
    use super::*;
    /// How long each step of a picture of a moving page takes. Only looked at by hand.
    #[test]
    #[ignore]
    fn steps() {
        let geo = Geo::new(140, 46, (16, 32), true);
        let (w, h) = (1700usize, 950usize);
        let page = |n: usize| -> Vec<u8> {
            (0..w * h).flat_map(|i| {
                let (x, y) = (i % w, i / w + n * 128);
                let v = if (x / 3 * 7 + y / 3 * 13) % 11 < 3 && y / 20 % 2 == 0 { 220u8 } else { 18 };
                [v, v / 2, v]
            }).collect()
        };
        let pages: Vec<_> = (0..6).map(page).collect();
        let mut pal: Palette = Default::default();
        pal.iter_mut().enumerate().for_each(|(i, c)| *c = [i as u8 * 25; 3]);
        let (mut lens, mut s) = (crate::lens::Lens::default(), Screen::new(geo, false));
        s.frame(&geo.canvas(), Buffer::empty(Rect::new(0, 0, 140, 46)), &pal, false, false, None);
        for soft in [false, true] {
            let mut all = [0u128; 4];
            let mut bytes = 0;
            for v in &pages {
                let t = std::time::Instant::now();
                let seen = lens.look(v.clone(), w, h, true);
                all[0] += t.elapsed().as_micros();
                let t = std::time::Instant::now();
                let mut c = geo.canvas();
                let f = crate::canvas::Photo { w: w as i32, h: h as i32, rgb: seen.rgb, show: (w as i32, h as i32), quick: true, ..Default::default() };
                c.photo((20, 40, w as i32 / geo.p, h as i32 / geo.p), &f, f.show);
                all[1] += t.elapsed().as_micros();
                let t = std::time::Instant::now();
                bytes += s.frame(&c, Buffer::empty(Rect::new(0, 0, 140, 46)), &pal, false, soft, None).len();
                all[2] += t.elapsed().as_micros();
            }
            println!("soft {soft}: comparing {} drawing {} packing {} us, {} KB", all[0] / 6, all[1] / 6, all[2] / 6, bytes / 6000);
        }
    }
}
