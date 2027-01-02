//! Glass is dear to make and rarely changes: what lies below it is blurred once and kept until something there is new.

use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::Arc,
};

use ratatui_core::buffer::Buffer;

use crate::{
    canvas::Canvas,
    motion::R,
    screen::{Geo, Key},
    theme::*,
};

/// What is seen through a window: out of focus, and with a coat of each of its three grounds as soon as one is needed.
pub struct Soft {
    pub r: R,
    pub v: Vec<Rgb>,
    pub coats: [OnceCell<Vec<Rgb>>; 3],
}
#[derive(Clone)]
pub enum Pane {
    Soft(Rc<Soft>),
    /// a whole one, as it is laid there
    Done(Arc<Vec<u8>>),
    /// an icon on what lies below; it is held, so that no other one gets its address
    Icon(Arc<Vec<u8>>, Rc<crate::icons::Art>),
}
/// The pictures a pane was made of are held as long as it is: so their addresses stay theirs, and tell them apart.
type Under = Vec<Arc<Vec<u8>>>;
#[derive(Default)]
pub struct Panes {
    all: RefCell<HashMap<u64, (Pane, u64, Under)>>,
    beat: std::cell::Cell<u64>,
}
impl Panes {
    /// Another picture of the whole screen begins: what was not needed for a while goes.
    /// `low`: the windows are not drawn this time, so nobody asks for what lies below them.
    pub fn next(&self, low: bool) {
        let b = self.beat.get() + 1;
        self.beat.set(b);
        self.all.borrow_mut().retain(|_, p| {
            if low && matches!(p.0, Pane::Soft(_)) {
                p.1 += 1;
            }
            p.1 + 4 > b
        });
    }
    /// What was made of exactly this, or it is made now. `how` is whatever else it depends on.
    pub fn get(&self, c: &Canvas, buf: &Buffer, pal: &Palette, g: &Geo, r: R, how: &[i64], make: impl FnOnce() -> Pane) -> Pane {
        let (key, under) = name(c, buf, pal, g, r, how);
        if let Some(p) = self.all.borrow_mut().get_mut(&key) {
            p.1 = self.beat.get();
            return p.0.clone();
        }
        let p = make();
        self.all.borrow_mut().insert(key, (p.clone(), self.beat.get(), under));
        p
    }
}
fn name(c: &Canvas, buf: &Buffer, pal: &Palette, g: &Geo, r: R, how: &[i64]) -> (u64, Under) {
    let (mut k, mut under) = (Key(0), vec![]);
    for v in [r.0, r.1, r.2, r.3] {
        k.one(v as u64);
    }
    how.iter().for_each(|v| k.one(*v as u64));
    k.add(pal.as_flattened());
    for y in r.1..r.1 + r.3 {
        k.add(&c.a[(y * c.w + r.0) as usize..(y * c.w + r.0 + r.2) as usize]);
    }
    for (i, f) in c.photos.iter().enumerate() {
        if f.x < r.0 + r.2 && f.y < r.1 + r.3 && f.x + f.show.0 / g.p + 1 > r.0 && f.y + f.show.1 / g.p + 1 > r.1 {
            for v in [i as i32, f.x, f.y, f.w, f.h, f.show.0, f.show.1] {
                k.one(v as u64);
            }
            k.one(Arc::as_ptr(&f.rgb) as u64);
            under.push(f.rgb.clone());
        }
    }
    let area = *buf.area();
    let (x0, y0) = (r.0 * g.p / g.cw, r.1 * g.p / g.ch);
    let (x1, y1) = (((r.0 + r.2) * g.p / g.cw + 1).min(area.width as i32), ((r.1 + r.3) * g.p / g.ch + 1).min(area.height as i32));
    use ratatui_core::style::Color;
    let color = |c: Color| if let Color::Rgb(r, g, b) = c { (r as u64) << 16 | (g as u64) << 8 | b as u64 } else { 1 << 30 };
    for j in y0..y1 {
        for i in x0..x1 {
            let l = &buf[(i as u16, j as u16)];
            if l.symbol() != " " || l.bg != Color::Reset {
                k.one((j * 4096 + i) as u64);
                k.one(color(l.fg) << 32 | color(l.bg));
                k.add(l.symbol().as_bytes());
            }
        }
    }
    (k.0, under)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn it_notices_what_is_new_below() {
        let g = Geo::new(40, 12, (8, 16), true);
        let (mut c, mut b) = (g.canvas(), Buffer::empty(ratatui_core::layout::Rect::new(0, 0, 40, 12)));
        let (pal, all, made) = (crate::config::Config::default().palette().0, Panes::default(), std::cell::Cell::new(0));
        let mut is_new = |c: &Canvas, b: &Buffer, how: i64| {
            let n = made.get();
            all.get(c, b, &pal, &g, (8, 8, 40, 20), &[how], || {
                made.set(n + 1);
                Pane::Done(Default::default())
            });
            made.get() > n
        };
        assert!(is_new(&c, &b, 1) && !is_new(&c, &b, 1) && is_new(&c, &b, 2));
        c.dot(0, 0, 3);
        assert!(!is_new(&c, &b, 1), "that is not below it");
        c.dot(20, 20, 3);
        assert!(is_new(&c, &b, 1));
        b[(5, 2)].set_symbol("a");
        assert!(is_new(&c, &b, 1));
        for _ in 0..3 {
            let f = crate::canvas::Photo { w: 2, h: 2, rgb: Arc::new(vec![0; 12]), ..Default::default() };
            c.photos.clear();
            c.photo((10, 10, 2, 2), &f, (4, 4));
            drop(f);
            assert!(is_new(&c, &b, 1), "another picture, perhaps where the old one was");
        }
    }
}
