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
    pub fn canvas(&self) -> Canvas {
        let (w, h) = (
            (self.cols * self.cw + self.p - 1) / self.p,
            (self.rows * self.ch + self.p - 1) / self.p,
        );
        Canvas::new(w, h, (!self.pixels).then_some((self.cols, self.rows)))
    }
}

const TW: i32 = 8;
const TH: i32 = 4;
const KEEP: usize = 500; // pictures the terminal is asked to remember
const UNDER: i32 = -1073741825; // under every character that has a ground of its own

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
}

impl Screen {
    /// For a terminal of which nothing is known: the first picture is a whole one.
    pub fn new(geo: Geo) -> Screen {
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
        if self.geo.pixels {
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
        let mut n = 0;
        for ty in (0..rows).step_by(TH as usize) {
            for tx in (0..cols).step_by(TW as usize) {
                let (x0, y0) = (tx * cw, ty * ch);
                let (w, h) = (TW.min(cols - tx) * cw, TH.min(rows - ty) * ch);
                let mut key = Key(0);
                let (mut photo, mut only) = (false, true);
                for y in y0 / p..=(y0 + h - 1) / p {
                    let row = &c.a[(y * c.w + x0 / p) as usize..=(y * c.w + (x0 + w - 1) / p) as usize];
                    photo |= row.iter().any(|l| *l >= PHOTO);
                    only &= row.iter().all(|l| *l >= PHOTO); // our own drawing always comes sharp
                    key.add(row);
                }
                if photo {
                    self.of_photo(c, (x0, y0, w, h), &mut key);
                }
                let half = photo && only && soft && w % 2 == 0 && h % 2 == 0;
                let mut all = DefaultHasher::new();
                (x0 % p, y0 % p, w, h, lines, half, pal, key.0).hash(&mut all);
                let key = all.finish();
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
                n += 1;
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
        // much to do is shared between the processor's cores
        let share = if jobs.len() > 8 { jobs.len().div_ceil(4) } else { jobs.len().max(1) };
        let make = |j: &[Job]| {
            let mut o = vec![];
            j.iter().for_each(|j| send(&mut o, j, c, pal, lines, p));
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
struct Key(u64);
impl Key {
    #[inline]
    fn add(&mut self, b: &[u8]) {
        let mut it = b.chunks_exact(8);
        for w in &mut it {
            self.one(u64::from_le_bytes(w.try_into().unwrap()));
        }
        it.remainder().iter().for_each(|b| self.one(*b as u64 + 256));
    }
    #[inline]
    fn one(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(29) ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 ^= self.0 >> 32;
    }
}

fn send(out: &mut Vec<u8>, job: &Job, c: &Canvas, pal: &Palette, lines: bool, p: i32) {
    let (id, (x0, y0, mut w, mut h)) = (job.id, job.r);
    let mut z = flate2::write::ZlibEncoder::new(Vec::with_capacity(4096), flate2::Compression::new(if job.photo { 1 } else { 2 }));
    let mut row = Vec::with_capacity(w as usize * 3);
    let by = 1 + job.half as i32;
    for y in (y0..y0 + h).step_by(by as usize) {
        let dark = lines && !job.photo && (y % (2 * p)) >= p;
        row.clear();
        for x in (x0..x0 + w).step_by(by as usize) {
            let mut v = c.color(x, y, p, pal);
            if job.half {
                // the mean of four, in fewer steps, so that it is short
                let q = [c.color(x + 1, y, p, pal), c.color(x, y + 1, p, pal), c.color(x + 1, y + 1, p, pal)];
                v = std::array::from_fn(|i| ((v[i] as u16 + q[0][i] as u16 + q[1][i] as u16 + q[2][i] as u16 + 2) / 4) as u8 & 0xFC);
            }
            if dark {
                v = v.map(|v| (v as u16 * 7 / 10) as u8);
            }
            row.extend_from_slice(&v);
        }
        let _ = z.write_all(&row);
    }
    (w, h) = (w / by, h / by);
    let data = base64(&z.finish().unwrap_or_default());
    let mut parts = data.as_bytes().chunks(4096).peekable();
    let mut first = true;
    while let Some(d) = parts.next() {
        let more = parts.peek().is_some() as u8;
        if first {
            let _ = write!(out, "\x1b_Ga=t,q=2,f=24,o=z,s={w},v={h},i={id},m={more};");
        } else {
            let _ = write!(out, "\x1b_Gq=2,m={more};");
        }
        first = false;
        out.extend_from_slice(d);
        out.extend(b"\x1b\\");
    }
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
