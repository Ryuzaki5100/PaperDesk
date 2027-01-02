//! What makes the web feel close: a page that is scrolled moves on the glass at once, long before the browser has made
//! the picture of it. When that comes, it is laid over what is there, and only what is really new is sent.

use std::sync::Arc;

use crate::canvas::Photo;

const BANDS: usize = 32;
/// Pictures are compared in squares of this size, as the browser packs them.
const Q: usize = 16;

/// How a page moved: what stands at the head and the foot, and the columns that stood still.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Frame {
    pub head: i32,
    pub foot: i32,
    pub still: u32,
}
pub struct Seen {
    pub rgb: Arc<Vec<u8>>,
    /// so far it went down since the last one; nothing if that cannot be said
    pub slid: Option<i32>,
    pub how: Frame,
    pub same: bool,
}
/// Remembers the last picture of a page.
#[derive(Default)]
pub struct Lens {
    w: usize,
    h: usize,
    rgb: Arc<Vec<u8>>,
    sign: Vec<[u8; BANDS]>,
    sharp: Vec<bool>,
    /// the pictures come as they are: a small difference is one
    pub exact: bool,
}
fn sign(rgb: &[u8], w: usize) -> Vec<[u8; BANDS]> {
    rgb.chunks_exact(w * 3)
        .map(|r| {
            std::array::from_fn(|b| {
                let (from, to) = (b * w / BANDS, (b + 1) * w / BANDS);
                let (mut s, mut n) = (0u32, 0);
                for x in (from..to).step_by(3) {
                    s += r[x * 3] as u32 + 2 * r[x * 3 + 1] as u32 + r[x * 3 + 2] as u32;
                    n += 4;
                }
                (s / n.max(1)) as u8
            })
        })
        .collect()
}
/// How much does not fit if it went down by `s`; of what can be compared.
fn odds(old: &[[u8; BANDS]], new: &[[u8; BANDS]], s: i32, step: usize) -> f32 {
    let h = old.len() as i32;
    let (mut bad, mut n) = (0u32, 0u32);
    for y in (0.max(-s)..h.min(h - s)).step_by(step) {
        let (a, b) = (&old[(y + s) as usize], &new[y as usize]);
        bad += a.iter().zip(b).filter(|(a, b)| a.abs_diff(**b) > 5).count() as u32;
        n += BANDS as u32;
    }
    bad as f32 / n.max(1) as f32
}
impl Lens {
    pub fn look(&mut self, rgb: Vec<u8>, w: usize, h: usize, sharp: bool) -> Seen {
        let new = sign(&rgb, w);
        let all = w.div_ceil(Q) * h.div_ceil(Q);
        if (self.w, self.h) != (w, h) || w < 64 || h < 64 {
            *self = Lens { w, h, rgb: Arc::new(rgb), sign: new, sharp: vec![sharp; all], exact: self.exact };
            return Seen { rgb: self.rgb.clone(), slid: None, how: Frame::default(), same: false };
        }
        let old = &self.sign;
        let most = h as i32 * 9 / 10;
        let none = odds(old, &new, 0, 2);
        let mut slid = Some(0);
        if none > 0.01 {
            let best = |by: usize, step: usize| (-most..=most).step_by(by).filter(|s| *s != 0).map(|s| (odds(old, &new, s, step), s)).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.abs().cmp(&b.1.abs()))).unwrap_or((1., 0));
            let fits = |f: f32| f < 0.3 && f < none * 0.5;
            let start = most % Q as i32;
            // in whole squares, as we ask for it; else anything
            let whole = (-most + start..=most).step_by(Q).filter(|s| *s != 0).map(|s| (odds(old, &new, s, 5), s)).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.abs().cmp(&b.1.abs()))).unwrap_or((1., 0));
            let b = if fits(whole.0) { whole } else { best(1, 23) };
            slid = if fits(b.0) && fits(odds(old, &new, b.1, 3)) {
                Some(b.1)
            } else if none < 0.35 {
                Some(0) // something in it changed
            } else {
                None
            };
        }
        let s = slid.unwrap_or(0);
        let how = if s != 0 { self.stands(&new, s) } else { Frame::default() };
        // what is as it was stays to the last bit: then nothing of it has to be sent again
        let mut out = rgb;
        let (cols, rows) = (w.div_ceil(Q), h.div_ceil(Q));
        let mut fine = vec![sharp; cols * rows];
        let (far, near) = if sharp && self.exact { (0, 0) } else if sharp { (16, 2) } else { (52, 6) };
        let mut same = slid == Some(0);
        if let Some(s) = slid {
            for by in 0..rows {
                let (y0, y1) = (by * Q, ((by + 1) * Q).min(h));
                for bx in 0..cols {
                    let (x0, x1) = (bx * Q * 3, ((bx + 1) * Q).min(w) * 3);
                    let try_at = |s: i32| {
                        let from = y0 as i32 + s;
                        if from < 0 || from as usize + (y1 - y0) > h {
                            return None;
                        }
                        let from = from as usize;
                        // a square that lies across two counts as the worse of them
                        let was = self.sharp[(from / Q) * cols + bx] && self.sharp[((from + y1 - y0 - 1) / Q) * cols + bx];
                        if sharp && !was {
                            return None;
                        }
                        let mut sum = 0u32;
                        for k in 0..y1 - y0 {
                            let a = &self.rgb[(from + k) * w * 3 + x0..(from + k) * w * 3 + x1];
                            let b = &out[(y0 + k) * w * 3 + x0..(y0 + k) * w * 3 + x1];
                            let mut worst = 0;
                            for (a, b) in a.iter().zip(b) {
                                let d = a.abs_diff(*b);
                                worst = worst.max(d);
                                sum += d as u32;
                            }
                            if worst > far {
                                return None;
                            }
                        }
                        (sum / ((y1 - y0) * (x1 - x0)) as u32 <= near).then_some((from, was))
                    };
                    let got = try_at(s).or_else(|| if s != 0 { try_at(0) } else { None });
                    let Some((from, was)) = got else {
                        same = false;
                        continue;
                    };
                    for k in 0..y1 - y0 {
                        let (a, b) = ((from + k) * w * 3, (y0 + k) * w * 3);
                        out[b + x0..b + x1].copy_from_slice(&self.rgb[a + x0..a + x1]);
                    }
                    fine[by * cols + bx] = was;
                }
            }
        }
        if !same {
            (self.rgb, self.sign, self.sharp) = (Arc::new(out), new, fine);
        }
        Seen { rgb: self.rgb.clone(), slid, how, same }
    }
    /// The bars of a page that stay where they are while it goes.
    fn stands(&self, new: &[[u8; BANDS]], s: i32) -> Frame {
        let (old, h) = (&self.sign, self.h as i32);
        let as_was = |y: i32| odds(&old[y as usize..=y as usize], &new[y as usize..=y as usize], 0, 1) < 0.07;
        let went = |y: i32| (0..h).contains(&(y + s)) && old[(y + s) as usize].iter().zip(&new[y as usize]).filter(|(a, b)| a.abs_diff(**b) > 5).count() < 3;
        let bar = |at: &dyn Fn(i32) -> i32| {
            let (mut n, mut odd) = (0, 0);
            while n < h / 3 && as_was(at(n)) {
                if !went(at(n)) {
                    odd = n + 1;
                }
                n += 1;
            }
            // a line or two that look alike by chance are no bar
            if odd >= 12 { n } else { 0 }
        };
        let (head, foot) = (bar(&|n| n), bar(&|n| h - 1 - n));
        let mut still = 0;
        for b in 0..BANDS {
            let (mut stood, mut gone, mut n) = (0, 0, 0);
            for y in (head.max(-s)..(h - foot).min(h - s)).step_by(4) {
                stood += (old[y as usize][b].abs_diff(new[y as usize][b]) <= 5) as i32;
                gone += (old[(y + s) as usize][b].abs_diff(new[y as usize][b]) <= 5) as i32;
                n += 1;
            }
            if stood > gone && stood * 10 > n * 9 {
                still |= 1 << b;
            }
        }
        Frame { head, foot, still }
    }
}

/// The picture as it will be when it has gone down by `by`.
pub fn slide(f: &Photo, by: i32, how: &Frame) -> Photo {
    let (w, h, row) = (f.w as usize, f.h, f.w as usize * 3);
    if by == 0 || f.rgb.len() < row * h as usize || w < BANDS {
        return f.clone();
    }
    let mut out = (*f.rgb).clone();
    let (top, end) = (how.head.clamp(0, h), (h - how.foot).clamp(0, h));
    let paint: [u8; 3] = {
        let k = (h / 2) as usize * row + 6;
        [f.rgb[k], f.rgb[k + 1], f.rgb[k + 2]]
    };
    for y in top..end {
        let (to, from) = (y as usize * row, y + by);
        let there = (top..end).contains(&from);
        let from = from.max(0) as usize * row;
        if how.still == 0 && there {
            out[to..to + row].copy_from_slice(&f.rgb[from..from + row]);
            continue;
        }
        for b in (0..BANDS).filter(|b| how.still >> b & 1 == 0) {
            let (a, z) = (b * w / BANDS * 3, (b + 1) * w / BANDS * 3);
            if there {
                out[to + a..to + z].copy_from_slice(&f.rgb[from + a..from + z]);
            } else {
                out[to + a..to + z].chunks_exact_mut(3).for_each(|c| c.copy_from_slice(&paint));
            }
        }
    }
    Photo { rgb: Arc::new(out), ..f.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;
    const W: usize = 320;
    const H: usize = 400;
    /// A page with a bar on top, seen from `at` on; with the small faults of a packed picture.
    fn page(at: usize, fault: u8) -> Vec<u8> {
        let mut o = vec![];
        for y in 0..H {
            for x in 0..W {
                let v = if y < 32 {
                    if (x / 9 + y / 7) % 2 == 0 { 30 } else { 60 }
                } else {
                    let (r, c) = ((y + at) / 11, x / 10);
                    if ((r * 64 + c) as u32).wrapping_mul(2_654_435_769).rotate_left(13).wrapping_mul(1_540_483_477) >> 30 < 2 { 200 } else { 20 }
                };
                let v = v + if fault > 0 { ((x * 7 + y * 13) as u8) % fault } else { 0 };
                o.extend([v, v, v]);
            }
        }
        o
    }
    #[test]
    fn finds_how_far() {
        let mut l = Lens::default();
        assert!(l.look(page(0, 0), W, H, true).slid.is_none());
        let s = l.look(page(128, 5), W, H, false);
        assert_eq!((s.slid, s.how.head, s.how.still), (Some(128), 32, 0));
        // what was there is kept to the bit
        assert!(s.rgb[40 * W * 3..200 * W * 3] == page(128, 0)[40 * W * 3..200 * W * 3]);
        assert_eq!(l.look(page(85, 0), W, H, false).slid, Some(-43));
        let s = l.look(page(85, 5), W, H, false);
        assert!(s.same && s.slid == Some(0));
        // another page altogether
        assert!(!l.look(page(9000, 0), W, H, false).same);
        l.look(page(85, 0), W, H, false);
        // the sharp one at the end takes the place of the others
        assert!(!l.look(page(85, 3), W, H, true).same);
        assert!(l.look(page(85, 0), W, H, true).same);
    }
    #[test]
    fn goes_ahead() {
        let f = Photo { w: W as i32, h: H as i32, rgb: Arc::new(page(0, 0)), show: (W as i32, H as i32), x: 0, y: 0, quick: true };
        let g = slide(&f, 64, &Frame { head: 32, foot: 0, still: 0 });
        assert!(g.rgb[..336 * W * 3] == page(64, 0)[..336 * W * 3]);
        slide(&f, -5000, &Frame { head: 10, foot: 10, still: 7 });
    }
}
