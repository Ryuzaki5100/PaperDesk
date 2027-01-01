//! Text in any size. The letters in a shell are the terminal's own, and how large those are only the terminal decides;
//! so a shell in another size is drawn here, as a picture as fine as the terminal's pixels.

use crate::{canvas::Photo, screen::Cursor, theme::Rgb};
use ab_glyph::{Font, FontRef, Glyph, PxScale};
use ratatui_core::{
    buffer::Buffer,
    style::{Color, Modifier},
};
use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc, sync::OnceLock};

/// Percent of the terminal's own size.
pub const SIZES: [i64; 15] = [50, 60, 70, 80, 90, 100, 110, 125, 140, 160, 180, 200, 250, 300, 400];

/// The next size up or down.
pub fn step(now: i64, up: bool) -> i64 {
    if up {
        SIZES.into_iter().find(|s| *s > now).unwrap_or(SIZES[14])
    } else {
        SIZES.into_iter().rev().find(|s| *s < now).unwrap_or(SIZES[0])
    }
}
/// How large a character is then, in the terminal's pixels.
pub fn cell((cw, ch): (i32, i32), size: i64) -> (i32, i32) {
    let of = |v: i32| (v as f32 * size as f32 / 100.).round() as i32;
    (of(cw).max(4), of(ch).max(7))
}

fn fonts() -> &'static [FontRef<'static>; 2] {
    static ALL: OnceLock<[FontRef<'static>; 2]> = OnceLock::new();
    ALL.get_or_init(|| {
        [include_bytes!("fonts/regular.ttf").as_slice(), include_bytes!("fonts/bold.ttf").as_slice()]
            .map(|b| FontRef::try_from_slice(b).expect("the font is part of the program"))
    })
}

/// A letter that the desktop's own small font does not have, as five columns of dots. Strange signs become a small box.
pub fn tiny(c: char) -> [u8; 5] {
    thread_local!(static ALL: RefCell<HashMap<char, [u8; 5]>> = Default::default());
    ALL.with(|a| {
        *a.borrow_mut().entry(c).or_insert_with(|| {
            let f = &fonts()[0];
            let g = f.glyph_id(c);
            let mut v = [0u8; 5];
            if g.0 == 0 {
                return if c.is_whitespace() || c.is_control() || c == '\u{200d}' || c == '\u{fe0f}' { v } else { [0x3C, 0x24, 0x24, 0x3C, 0] };
            }
            // drawn eight times finer, each dot then takes the mean of its field
            let mut fine = vec![0f32; 5 * 8 * 8 * 8];
            let g = g.with_scale_and_position(PxScale { x: 76., y: 76. }, ab_glyph::point(0., 56.));
            if let Some(o) = f.outline_glyph(g) {
                let b = o.px_bounds();
                o.draw(|x, y, k| {
                    let (x, y) = (x as i32 + b.min.x as i32, y as i32 + b.min.y as i32);
                    if (0..40).contains(&x) && (0..64).contains(&y) {
                        fine[(y * 40 + x) as usize] = k;
                    }
                });
            }
            for (i, col) in v.iter_mut().enumerate() {
                for j in 0..8 {
                    let sum: f32 = (0..64).map(|k| fine[(j * 8 + k / 8) * 40 + i * 8 + k % 8]).sum();
                    *col |= ((sum > 24.) as u8) << j;
                }
            }
            v
        })
    })
}

/// How much of every pixel of a character (one or two places wide) is ink.
type Shape = Rc<Vec<u8>>;

/// What was drawn last; only rows that are new are drawn again.
#[derive(Default)]
pub struct Sheet {
    cell: (i32, i32),
    size: (i32, i32),
    last: Option<Buffer>,
    cursor: Option<(i32, i32, u8)>,
    rgb: Arc<Vec<u8>>,
    shapes: RefCell<HashMap<(char, bool, bool, bool), Shape>>,
}

impl Sheet {
    /// `buf` holds the characters, `size` is the picture's in pixels, the rest of it gets the ground.
    pub fn draw(&mut self, buf: Buffer, cell: (i32, i32), size: (i32, i32), ground: Rgb, cursor: Option<Cursor>) -> Photo {
        let (cols, rows) = (buf.area().width as i32, buf.area().height as i32);
        let at = cursor.map(|k| (k.x, k.y, k.shape));
        if self.cell != cell {
            self.shapes.borrow_mut().clear();
        }
        let corner = |b: &Buffer| b[(0u16, 0u16)].bg;
        let all = self.cell != cell
            || self.size != size
            || self.last.as_ref().is_none_or(|l| l.area() != buf.area() || corner(l) != corner(&buf));
        (self.cell, self.size) = (cell, size);
        let (w, h) = size;
        if all {
            self.rgb = Arc::new(ground.repeat((w * h).max(0) as usize));
        }
        for y in 0..rows {
            let same = !all
                && self.last.as_ref().is_some_and(|l| (0..cols).all(|x| l[(x as u16, y as u16)] == buf[(x as u16, y as u16)]))
                && (self.cursor == at || [self.cursor, at].iter().flatten().all(|k| k.1 != y));
            if !same {
                self.row(&buf, y, at);
            }
        }
        (self.last, self.cursor) = (Some(buf), at);
        Photo { w, h, rgb: self.rgb.clone(), ..Default::default() }
    }
    fn row(&mut self, buf: &Buffer, y: i32, cursor: Option<(i32, i32, u8)>) {
        let ((cw, ch), (w, h)) = (self.cell, self.size);
        let shapes = &self.shapes;
        let rgb = Arc::make_mut(&mut self.rgb);
        let of = |c: Color| if let Color::Rgb(r, g, b) = c { [r, g, b] } else { [0; 3] };
        let cols = buf.area().width as i32;
        let mut fill = |(x, y, fw, fh): (i32, i32, i32, i32), c: Rgb| {
            let (a, b) = (x.clamp(0, w), (x + fw).clamp(0, w));
            for j in y.max(0)..(y + fh).min(h) {
                for px in rgb[((j * w + a) * 3) as usize..((j * w + b) * 3) as usize].chunks_exact_mut(3) {
                    px.copy_from_slice(&c);
                }
            }
        };
        let (y0, line) = (y * ch, (ch / 16).max(1));
        // grounds first: a wide sign goes over two of them
        let colors: Vec<(Rgb, Rgb)> = (0..cols)
            .map(|x| {
                let c = &buf[(x as u16, y as u16)];
                let (mut fg, mut bg) = (of(c.fg), of(c.bg));
                if c.modifier.contains(Modifier::DIM) {
                    fg = mix(fg, bg, 150);
                }
                if cursor.is_some_and(|k| (k.0, k.1) == (x, y) && k.2 < 3) {
                    (fg, bg) = (bg, fg);
                }
                fill((x * cw, y0, cw, ch), bg);
                (fg, bg)
            })
            .collect();
        for x in 0..cols {
            let (c, (fg, _)) = (&buf[(x as u16, y as u16)], colors[x as usize]);
            let (x0, m) = (x * cw, c.modifier);
            if m.contains(Modifier::UNDERLINED) {
                fill((x0, y0 + ch - 2 * line, cw, line), fg);
            }
            if m.contains(Modifier::CROSSED_OUT) {
                fill((x0, y0 + ch / 2, cw, line), fg);
            }
            match cursor {
                Some((kx, ky, 3 | 4)) if (kx, ky) == (x, y) => fill((x0, y0 + ch - 2 * line, cw, 2 * line), of(c.fg)),
                Some((kx, ky, 5 | 6)) if (kx, ky) == (x, y) => fill((x0, y0, (cw / 7).max(1), ch), of(c.fg)),
                _ => {}
            }
        }
        for x in 0..cols {
            let c = &buf[(x as u16, y as u16)];
            let Some(sign) = c.symbol().chars().next().filter(|s| *s != ' ' && *s != '\u{a0}') else { continue };
            let wide = is_wide(sign);
            let key = (sign, c.modifier.contains(Modifier::BOLD), c.modifier.contains(Modifier::ITALIC), wide);
            let shape = shapes.borrow_mut().entry(key).or_insert_with(|| Rc::new(shape(key, (cw, ch)))).clone();
            let sw = if wide { 2 * cw } else { cw };
            let fg = colors[x as usize].0;
            for j in 0..ch.min(h - y0) {
                for i in 0..sw.min(w - x * cw) {
                    let a = shape[(j * sw + i) as usize];
                    if a > 0 {
                        let k = (((y0 + j) * w + x * cw + i) * 3) as usize;
                        let was = [rgb[k], rgb[k + 1], rgb[k + 2]];
                        rgb[k..k + 3].copy_from_slice(&mix(fg, was, a));
                    }
                }
            }
        }
    }
}
fn mix(a: Rgb, b: Rgb, much: u8) -> Rgb {
    let m = much as u32;
    std::array::from_fn(|i| ((a[i] as u32 * m + b[i] as u32 * (255 - m) + 127) / 255) as u8)
}
fn is_wide(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe6f
        | 0xff00..=0xff60 | 0xffe0..=0xffe6 | 0x1f300..=0x1f64f | 0x1f900..=0x1f9ff | 0x20000..=0x3fffd)
}

fn shape((c, bold, italic, wide): (char, bool, bool, bool), (cw, ch): (i32, i32)) -> Vec<u8> {
    let w = if wide { 2 * cw } else { cw };
    let mut v = vec![0u8; (w * ch) as usize];
    let [regular, heavy] = fonts();
    let font = if bold && heavy.glyph_id(c).0 != 0 { heavy } else { regular };
    let id = font.glyph_id(c);
    if id.0 == 0 {
        // not in the font: an empty box
        let (l, x, y) = ((ch / 20).max(1), w / 6, ch / 5);
        for j in y..ch - y {
            for i in x..w - x {
                if j < y + l || j >= ch - y - l || i < x + l || i >= w - x - l {
                    v[(j * w + i) as usize] = 150;
                }
            }
        }
        return v;
    }
    // the font's own cell, for a height of 1
    let high = font.height_unscaled();
    let wide_one = font.h_advance_unscaled(font.glyph_id('m')) / high;
    // lines, blocks and the pointed ends of bars have to meet their neighbours: they fill the cell whatever its form
    let joins = matches!(c as u32, 0x2500..=0x259f | 0xe0b0..=0xe0d4);
    let scale = if joins {
        PxScale { x: cw as f32 / wide_one, y: ch as f32 }
    } else {
        let s = (cw as f32 / wide_one).min(ch as f32 * 1.06);
        PxScale { x: s, y: s }
    };
    let (up, down) = (font.ascent_unscaled() / high * scale.y, -font.descent_unscaled() / high * scale.y);
    let base = (ch as f32 - up - down) / 2. + up;
    let left = (w as f32 - wide_one * scale.x) / 2.;
    let base = if joins { base } else { base.round() };
    let g = Glyph { id, scale, position: ab_glyph::point(left, base) };
    if let Some(o) = font.outline_glyph(g) {
        let b = o.px_bounds();
        o.draw(|x, y, a| {
            let (mut x, y) = (x as i32 + b.min.x as i32, y as i32 + b.min.y as i32);
            if italic && !joins {
                x += ((base - y as f32) * 0.2).round() as i32;
            }
            if x >= 0 && y >= 0 && x < w && y < ch {
                let k = &mut v[(y * w + x) as usize];
                // a little more than the plain share: thin light strokes on a dark ground look too weak otherwise
                *k = (*k).max((a.clamp(0., 1.).powf(0.85) * 255.) as u8);
            }
        });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui_core::layout::Rect;
    #[test]
    fn letters_fit_and_lines_meet() {
        for cell in [(8, 16), (11, 27), (23, 41)] {
            let a = shape(('g', false, false, false), cell);
            assert!(a.iter().any(|v| *v > 200));
            let bar = shape(('│', false, false, false), cell);
            assert!((0..cell.1).all(|y| (0..cell.0).any(|x| bar[(y * cell.0 + x) as usize] > 90)), "{cell:?}");
            let dash = shape(('─', false, false, false), cell);
            assert!((0..cell.0).all(|x| (0..cell.1).any(|y| dash[(y * cell.0 + x) as usize] > 90)), "{cell:?}");
            assert!(shape(('█', false, false, false), cell).iter().all(|v| *v > 250));
            // the signs of the editor are there
            assert!(shape(('\u{f0219}', false, false, false), cell).iter().any(|v| *v > 200));
        }
    }
    #[test]
    fn only_what_is_new() {
        let mut s = Sheet::default();
        let mut b = Buffer::empty(Rect::new(0, 0, 4, 3));
        b[(1, 1)].set_char('x').set_fg(Color::Rgb(255, 255, 255)).set_bg(Color::Rgb(0, 0, 0));
        let one = s.draw(b.clone(), (10, 20), (45, 66), [9, 9, 9], None);
        assert!(one.rgb.len() == 45 * 66 * 3 && one.rgb[one.rgb.len() - 1] == 9);
        let same = s.draw(b.clone(), (10, 20), (45, 66), [9, 9, 9], None);
        assert!(Arc::ptr_eq(&one.rgb, &same.rgb));
        b[(1, 1)].set_char(' ');
        let none = s.draw(b, (10, 20), (45, 66), [9, 9, 9], Some(Cursor { x: 0, y: 2, shape: 1 }));
        assert!(none.rgb != one.rgb);
    }
    #[test]
    fn sizes() {
        assert_eq!((step(100, true), step(100, false), step(400, true), step(50, false), step(105, true)), (110, 90, 400, 50, 110));
        assert_eq!(cell((16, 32), 125), (20, 40));
    }
}
