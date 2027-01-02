//! The desktop's own small programs: calendar, reminders, notes. What they know lies in plain files under
//! ~/.local/share/paperdesk, written whole and then put in place of the old one.

use crate::{
    days,
    draw::{entry, short, tool, tools, Pen, TOOLS},
    keys::{Code, ALT, CMD, CTRL, SHIFT},
    motion::{out, over, R},
    sound::{cue, Cue},
    theme::*,
};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::Instant,
};

pub enum Say {
    Tell(String),
    Set(&'static str, String),
    /// a page in a web window
    Web(String),
    /// name and command of a shell
    Shell(String, String),
    Copy(String),
    /// what `menu` has, where the hand is
    Menu,
    /// anything else
    Do(Box<dyn FnOnce(&mut crate::desk::Desk)>),
}
/// What a small program wants from the desktop.
pub type Reply = Option<Say>;
pub fn tell(t: impl Into<String>) -> Reply {
    Some(Say::Tell(t.into()))
}

pub trait App {
    fn draw(&self, p: &mut Pen, id: u64, r: R, front: bool);
    fn key(&mut self, c: Code, m: u8) -> Reply;
    /// `n` is what was given with the place that was hit, `at` where, in the canvas's pixels.
    fn click(&mut self, n: usize, at: (i32, i32), twice: bool) -> Reply;
    /// The hand goes on after a click on `n`, and is lifted in the end.
    fn drag(&mut self, _n: usize, _at: (i32, i32), _done: bool) -> Reply {
        None
    }
    fn wheel(&mut self, _down: bool) {}
    /// Does the wheel move a `Roll`? Else it goes in whole steps.
    fn glides(&self) -> bool {
        false
    }
    /// A file that was opened elsewhere and is for this one.
    fn take(&mut self, _p: &Path) {}
    fn paste(&mut self, _t: &str) {}
    /// Twice a second. Is there something new to see?
    fn tick(&mut self) -> bool {
        false
    }
    /// After `tick`: something to say that nobody clicked for.
    fn news(&mut self) -> Reply {
        None
    }
    /// What the window is called, if that changes.
    fn name(&self) -> Option<String> {
        None
    }
    /// When something began to move that soon comes to rest again.
    fn since(&self) -> Option<Instant> {
        None
    }
    /// It goes on moving, in steps, for as long as somebody looks.
    fn loops(&self) -> bool {
        false
    }
    /// It moves for as long as it can be seen, also when no hand is near.
    fn dances(&self) -> bool {
        false
    }
    /// What it plays, for the control center; and what that wants of it.
    fn media(&self) -> Option<crate::desk::Media> {
        None
    }
    fn steer(&mut self, _what: &str, _to: f64) {}
    /// It plays: pictures may come less fine.
    fn plays(&self) -> bool {
        false
    }
    /// Twice: it was clicked with the other button.
    fn other(&mut self, _n: usize, _at: (i32, i32)) -> Reply {
        None
    }
    /// What can be done with what was clicked with the other button: name, a word on it, and what `click` gets.
    fn menu(&self) -> Vec<(String, String, usize)> {
        vec![]
    }
    fn least(&self) -> (i32, i32) {
        (170, 110)
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map_or(crate::files::home().join(".local/share"), PathBuf::from).join("paperdesk")
}
fn write(to: &Path, t: &str) -> std::io::Result<()> {
    if let Some(d) = to.parent() {
        fs::create_dir_all(d)?;
    }
    let new = to.with_extension("new");
    fs::write(&new, t)?;
    fs::rename(new, to)
}
/// A letter that is to be written, and no command.
fn letter(c: Code, m: u8) -> Option<char> {
    match c {
        Code::Char(c) if m & !SHIFT == 0 && !c.is_control() => Some(c),
        _ => None,
    }
}

// what was written down -----------------------------------------------------------------------------------------------
#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Event {
    pub day: String,
    pub time: String,
    pub text: String,
    told: bool,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Task {
    pub text: String,
    pub day: String,
    pub time: String,
    pub done: bool,
    told: bool,
}
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Diary {
    pub events: Vec<Event>,
    pub tasks: Vec<Task>,
    #[serde(skip)]
    at: PathBuf,
    #[serde(skip)]
    pub trouble: Option<String>,
    /// what rang last
    #[serde(skip)]
    rung: Option<String>,
}
pub type Book = Rc<RefCell<Diary>>;

fn minutes(t: &str) -> Option<i32> {
    let (h, m) = t.split_once(':')?;
    Some(h.parse::<i32>().ok()? * 60 + m.parse::<i32>().ok()?)
}
impl Diary {
    pub fn open(at: PathBuf) -> Diary {
        let (mut d, mut trouble) = (Diary::default(), None);
        if let Ok(t) = fs::read_to_string(&at) {
            match serde_json::from_str(&t) {
                Ok(v) => d = v,
                Err(_) => {
                    // never written over
                    let aside = at.with_extension("broken");
                    let _ = fs::rename(&at, &aside);
                    trouble = Some(format!("The calendar could not be read, and lies in {}", aside.display()));
                }
            }
        }
        (d.at, d.trouble) = (at, trouble);
        d
    }
    fn save(&mut self) -> Reply {
        let t = serde_json::to_string_pretty(self).unwrap_or_default();
        write(&self.at, &t).err().and_then(|e| tell(format!("Not written down: {e}")))
    }
    /// The events of a day, those with a time in their order.
    pub fn on(&self, day: i64) -> Vec<usize> {
        let d = days::iso(day);
        let mut v: Vec<usize> = (0..self.events.len()).filter(|i| self.events[*i].day == d).collect();
        v.sort_by_key(|i| minutes(&self.events[*i].time).unwrap_or(-1));
        v
    }
    /// What is to be done, the next first, and then what is done.
    pub fn order(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.tasks.len()).collect();
        v.sort_by_key(|i| {
            let t = &self.tasks[*i];
            (t.done, t.day.is_empty(), t.day.clone(), minutes(&t.time).unwrap_or(-1))
        });
        v
    }
    fn add_event(&mut self, t: &str, day: i64) -> Reply {
        cue(Cue::Came);
        let (text, d, m) = days::read(t, days::now());
        // the day that is open, unless another one was said
        self.events.push(Event { day: days::iso(d.unwrap_or(day)), time: m.map_or(String::new(), |m| days::clock(m, "24")), text, told: false });
        self.save()
    }
    fn add_task(&mut self, t: &str) -> Reply {
        cue(Cue::Came);
        let now = days::now();
        let (text, d, m) = days::read(t, now);
        // a time alone: today, or tomorrow if it is past
        let d = d.or(m.map(|m| now.0 + (m <= now.1) as i64));
        self.tasks.push(Task { text, day: d.map_or(String::new(), days::iso), time: m.map_or(String::new(), |m| days::clock(m, "24")), ..Default::default() });
        self.save()
    }
    /// The one that rang last is done, or comes again a little later.
    pub fn answer(&mut self, done: bool) -> Reply {
        let text = self.rung.take()?;
        let t = self.tasks.iter_mut().rev().find(|t| t.told && !t.done && t.text == text)?;
        if done {
            t.done = true;
        } else {
            let (day, min) = days::now();
            let m = min + 10;
            (t.day, t.time, t.told) = (days::iso(day + (m / 1440) as i64), days::clock(m % 1440, "24"), false);
        }
        self.save()
    }
    /// What has come due since the last time.
    pub fn due(&mut self) -> Vec<String> {
        let (today, min) = days::now();
        let (day, mut out) = (days::iso(today), vec![]);
        let past = |d: &str, t: &str, early: i32| !d.is_empty() && (d < day.as_str() || d == day && minutes(t).unwrap_or(9 * 60) <= min + early);
        for t in self.tasks.iter_mut().filter(|t| !t.done && !t.told) {
            if past(&t.day, &t.time, 0) {
                t.told = true;
                self.rung = Some(t.text.clone());
                out.push(format!("Reminder: {}", t.text));
            }
        }
        for e in self.events.iter_mut().filter(|e| !e.told && !e.time.is_empty()) {
            if past(&e.day, &e.time, 10) {
                e.told = true;
                // what was over before anybody looked is no news
                if e.day == day && minutes(&e.time).is_some_and(|t| t + 5 >= min) {
                    out.push(format!("{} {}", e.time, e.text));
                }
            }
        }
        if !out.is_empty() {
            self.save();
        }
        out
    }
}

// calendar ------------------------------------------------------------------------------------------------------------
pub struct Calendar {
    book: Book,
    day: i64,
    text: String,
    pick: Option<usize>,
    /// the month came, and from which side; the day was chosen; something was written down
    turned: (Instant, bool),
    chosen: Instant,
    wrote: Option<Instant>,
}
impl Calendar {
    pub fn new(book: Book) -> Calendar {
        let now = Instant::now();
        Calendar { book, day: days::now().0, text: String::new(), pick: None, turned: (now, true), chosen: now, wrote: None }
    }
    fn to(&mut self, day: i64) {
        cue(Cue::Tick);
        if day == self.day {
            return;
        }
        if days::civil(day).1 != days::civil(self.day).1 {
            self.turned = (Instant::now(), day > self.day);
        }
        (self.day, self.pick, self.chosen) = (day, None, Instant::now());
    }
    /// The one before or after among the events of the day.
    fn next(&mut self, by: i32) {
        cue(Cue::Paper);
        let on = self.book.borrow().on(self.day);
        let at = self.pick.and_then(|p| on.iter().position(|i| *i == p));
        self.pick = match at {
            None => if by > 0 { on.first() } else { on.last() }.copied(),
            Some(a) => on.get((a as i32 + by).rem_euclid(on.len() as i32) as usize).copied(),
        };
    }
}
/// The month a day lies in: its first field, a Monday, and how many weeks are shown.
pub fn sheet(day: i64) -> (i64, i64) {
    let (y, m, _) = days::civil(day);
    let one = days::day(y, m, 1);
    let from = one - days::weekday(one);
    (from, (one + days::length(y, m) - from + 6) / 7)
}
impl App for Calendar {
    fn name(&self) -> Option<String> {
        let (y, m, _) = days::civil(self.day);
        Some(format!("{} {y}", days::month(m)))
    }
    fn since(&self) -> Option<Instant> {
        Some(self.turned.0.max(self.chosen).max(self.wrote.unwrap_or(self.chosen)))
    }
    fn least(&self) -> (i32, i32) {
        (200, 140)
    }
    fn draw(&self, p: &mut Pen, id: u64, (x, y, w, h): R, front: bool) {
        let (plain, quiet, soft) = (p.c.plain(), p.quiet(), p.soft());
        let (today, _) = days::now();
        let how = p.d.store.config.bar.clock.clone();
        let (yy, m, _) = days::civil(self.day);
        tools(p, (x, y, w));
        tool(p, id, 0, x + 6, y, "back", false);
        tool(p, id, 1, x + 24, y, "next", false);
        tool(p, id, 2, x + 42, y, "Today", false);
        p.c.middle(x + 80, y + if plain { 1 } else { 5 }, w - 84, &format!("{} {yy}", days::month(m)), TOP);
        let (y, h) = (y + TOOLS, h - TOOLS);
        let side = if w > 300 { 150 } else { 0 };
        let (gw, book) = (w - side, self.book.borrow());
        // the month
        let (from, weeks) = sheet(self.day);
        let head = if plain { 8 } else { 13 };
        let (cw, ch) = (gw / 7, ((h - head) / weeks as i32).max(8));
        let ch = if plain { ch / 8 * 8 } else { ch };
        for i in 0..7 {
            p.c.middle(x + i * cw, y + if plain { 0 } else { 4 }, cw, &days::week(i as i64 - 3)[..if cw > 30 { 3 } else { 2 }], quiet);
        }
        for i in 0..7 * weeks {
            let d = from + i;
            let (cx, cy) = (x + (i % 7) as i32 * cw, y + head + (i / 7) as i32 * ch);
            let (_, mm, dd) = days::civil(d);
            let n = 100 + i as usize;
            p.touch((cx, cy, cw, ch), id, n);
            // the days fall into their places, one slant after the other
            let late = (i % 7 + i / 7) as f32;
            let late = if self.turned.1 { late } else { 6. + weeks as f32 - 1. - late };
            let come = p.part(self.turned.0, 210., late * 24.);
            let y0 = cy;
            let cy = cy - ((1. - over(come)) * 9.) as i32;
            if come <= 0. {
                continue;
            }
            if !plain {
                p.c.rect(cx, y0, cw, 1, soft);
                if i % 7 > 0 {
                    p.c.rect(cx, y0, 1, ch, soft);
                }
            }
            if d == self.day {
                // the field springs up from the middle
                let t = over(p.part(self.chosen, 190., 0.)).clamp(0., 1.2);
                let (w, h) = (((cw - 3) as f32 * t) as i32, ((ch - 3) as f32 * t) as i32);
                if w > 6 && h > 6 {
                    p.c.field(cx + 2 + (cw - 3 - w) / 2, cy + 2 + (ch - 3 - h) / 2, w, h, soft, if front { p.line() } else { soft }, p.round);
                }
            } else if p.over(id, n) {
                p.c.field(cx + 2, cy + 2, cw - 3, ch - 3, p.ground(), soft, p.round);
            }
            let t = dd.to_string();
            let ty = cy + if plain { 0 } else { 5 };
            if d == today {
                p.c.field(cx + cw - 19, cy + if plain { 0 } else { 3 }, 16, if plain { 8 } else { 11 }, SEL, SEL, p.round);
            }
            let ink = if d == today { GROUND } else if mm == m { TOP } else { QUIET };
            p.c.text(cx + cw - 11 - p.c.wide(&t) / 2, ty, &t, ink);
            let on = book.on(d);
            let fit = ((ch - 17) / 9).max(0) as usize;
            if fit > 0 && cw >= 34 && !plain {
                for (k, e) in on.iter().take(fit).enumerate() {
                    let t = if k + 1 == fit && on.len() > fit { format!("+{}", on.len() - k) } else { book.events[*e].text.clone() };
                    let ey = cy + 16 + k as i32 * 9;
                    p.c.rect(cx + 4, ey, 2, 7, p.ink());
                    let t: String = t.chars().take(((cw - 11) / 6).max(1) as usize).collect();
                    p.c.text(cx + 8, ey, &t, if mm == m { TEXT } else { QUIET });
                }
            } else if !on.is_empty() {
                p.c.rect(cx + 4, ty + 2, 3, 3, p.ink());
            }
            if let Some(t) = self.wrote.filter(|_| d == self.day) {
                p.burst(cx + cw / 2, cy + ch / 2, p.part(t, 480., 0.));
            }
        }
        if side == 0 {
            return;
        }
        // the day
        let x = x + gw;
        let x0 = x;
        p.c.rect(x, y, side, h, p.ground());
        p.c.rect(x, y, 1, h, p.line());
        p.touch((x, y, side, h), id, 9);
        let (_, _, dd) = days::civil(self.day);
        p.c.text(x + 9, y + if plain { 0 } else { 7 }, &days::said(self.day, today), quiet);
        p.c.text_k(x + 9, y + if plain { 8 } else { 18 }, &format!("{dd}"), TOP, 2);
        p.c.text(x + 38, y + if plain { 8 } else { 25 }, &format!("{}", days::month(m)), TOP);
        entry(p, (x + 7, y + 40, side - 14), &self.text, "14:30 Lunch", front);
        let (step, mut ry) = (if plain { 16 } else { 24 }, y + 60);
        let on = book.on(self.day);
        if on.is_empty() {
            p.c.text(x + 9, ry + 2, "Nothing that day", quiet);
        }
        for (k, i) in on.into_iter().enumerate() {
            if ry + step > y + h {
                break;
            }
            let x = x + ((1. - out(p.part(self.chosen, 180., k as f32 * 45.))) * 30.) as i32;
            if x > x0 + 24 {
                ry += step;
                continue;
            }
            let (e, n) = (&book.events[i], 1000 + i);
            if self.pick == Some(i) || p.over(id, n) {
                p.c.field(x + 5, ry - 2, side - 10, step - 1, soft, if self.pick == Some(i) { p.line() } else { soft }, p.round);
            }
            p.c.rect(x + 9, ry + 1, 2, step - 7, p.ink());
            let t = short(p, &e.text, side - 42);
            p.c.text(x + 15, ry + if plain { 0 } else { 1 }, &t, TOP);
            let when = minutes(&e.time).map_or("All day".into(), |m| days::clock(m, &how));
            p.c.text(x + 15, ry + if plain { 8 } else { 11 }, &when, quiet);
            p.touch((x + 5, ry - 2, side - 10, step), id, n);
            if self.pick == Some(i) || p.over(id, n) || p.over(id, 100_000 + i) {
                tool(p, id, 100_000 + i, x + side - 20, ry - if plain { 1 } else { 0 }, "close", false);
            }
            ry += step;
        }
    }
    fn key(&mut self, c: Code, m: u8) -> Reply {
        if let Some(l) = letter(c, m).filter(|l| *l != ' ' || !self.text.is_empty()) {
            self.text.push(l);
            return None;
        }
        match c {
            Code::Enter if !self.text.trim().is_empty() => {
                let t = std::mem::take(&mut self.text);
                self.wrote = Some(Instant::now());
                return self.book.borrow_mut().add_event(&t, self.day);
            }
            Code::Back if !self.text.is_empty() => _ = self.text.pop(),
            Code::Esc => self.text.clear(),
            Code::Left if m == ALT => self.to(days::months_on(self.day, -1)),
            Code::Right if m == ALT => self.to(days::months_on(self.day, 1)),
            Code::Left => self.to(self.day - 1),
            Code::Right => self.to(self.day + 1),
            Code::Up => self.to(self.day - 7),
            Code::Down => self.to(self.day + 7),
            Code::PageUp => self.to(days::months_on(self.day, -1)),
            Code::PageDown => self.to(days::months_on(self.day, 1)),
            Code::Home => self.to(days::now().0),
            Code::Tab => self.next(if m & SHIFT != 0 { -1 } else { 1 }),
            Code::Delete | Code::Back => {
                let Some(i) = self.pick.take() else { return tell("Tab chooses an event, Delete takes it away") };
                return self.click(100_000 + i, (0, 0), false);
            }
            _ => {}
        }
        None
    }
    fn click(&mut self, n: usize, _: (i32, i32), _: bool) -> Reply {
        match n {
            0 | 1 => self.to(days::months_on(self.day, n as i64 * 2 - 1)),
            2 => self.to(days::now().0),
            100..=199 => self.to(sheet(self.day).0 + n as i64 - 100),
            100_000.. => {
                let mut b = self.book.borrow_mut();
                if n - 100_000 < b.events.len() {
                    b.events.remove(n - 100_000);
                    self.pick = None;
                    return b.save();
                }
            }
            1000.. => self.pick = Some(n - 1000),
            _ => {}
        }
        None
    }
    fn wheel(&mut self, down: bool) {
        self.to(days::months_on(self.day, if down { 1 } else { -1 }));
    }
    fn paste(&mut self, t: &str) {
        self.text.extend(t.chars().filter(|c| !c.is_control()));
    }
}

// reminders -----------------------------------------------------------------------------------------------------------
pub struct Reminders {
    book: Book,
    at: usize,
    text: String,
    born: Instant,
    /// one that was ticked stays where it is until its line is drawn
    ticked: Option<(usize, Vec<usize>, Instant)>,
    added: Option<Instant>,
}
impl Reminders {
    pub fn new(book: Book) -> Reminders {
        Reminders { book, at: 0, text: String::new(), born: Instant::now(), ticked: None, added: None }
    }
    fn order(&self) -> Vec<usize> {
        match &self.ticked {
            Some((_, v, t)) if t.elapsed().as_millis() < 620 => v.clone(),
            _ => self.book.borrow().order(),
        }
    }
    fn turn(&mut self, i: usize) -> Reply {
        cue(if self.book.borrow().tasks.get(i).is_some_and(|t| t.done) { Cue::Off } else { Cue::On });
        self.ticked = Some((i, self.order(), Instant::now()));
        let mut b = self.book.borrow_mut();
        let t = b.tasks.get_mut(i)?;
        t.done = !t.done;
        b.save()
    }
    fn away(&mut self, i: usize) -> Reply {
        cue(Cue::Paper);
        self.ticked = None;
        let mut b = self.book.borrow_mut();
        if i < b.tasks.len() {
            b.tasks.remove(i);
            self.at = self.at.min(b.tasks.len().saturating_sub(1));
            return b.save();
        }
        None
    }
}
/// When, in words; and whether that is past.
pub fn when(t: &Task, how: &str) -> (String, bool) {
    let (today, min) = days::now();
    let Some(d) = days::from_iso(&t.day) else { return (String::new(), false) };
    let m = minutes(&t.time);
    let said = days::said(d, today);
    (m.map_or(said.clone(), |m| format!("{said} {}", days::clock(m, how))), d < today || d == today && m.is_some_and(|m| m < min))
}
/// A round box, ticked or not.
pub fn tick(p: &mut Pen, x: i32, y: i32, on: bool, ink: u8) {
    if p.c.plain() {
        return p.c.text(x, y, if on { "x" } else { "o" }, ink);
    }
    for (j, row) in ["..#####..", ".#.....#.", "#.......#", "#.......#", "#.......#", "#.......#", "#.......#", ".#.....#.", "..#####.."].iter().enumerate() {
        for (i, c) in row.bytes().enumerate() {
            let full = on && (2..7).contains(&i) && (2..7).contains(&j);
            if c == b'#' || full {
                p.c.dot(x + i as i32, y + j as i32, ink);
            }
        }
    }
}
impl App for Reminders {
    fn since(&self) -> Option<Instant> {
        [Some(self.born), self.ticked.as_ref().map(|t| t.2), self.added].into_iter().flatten().max()
    }
    fn draw(&self, p: &mut Pen, id: u64, (x, y, w, h): R, front: bool) {
        let (plain, quiet, soft) = (p.c.plain(), p.quiet(), p.soft());
        let how = p.d.store.config.bar.clock.clone();
        let b = self.book.borrow();
        let order = self.order();
        let open = order.iter().filter(|i| !b.tasks[**i].done).count();
        tools(p, (x, y, w));
        p.c.text(x + 9, y + if plain { 1 } else { 5 }, &if open == 1 { "1 to do".into() } else { format!("{open} to do") }, quiet);
        if open < order.len() {
            tool(p, id, 1, x + w - 72, y, "Clear done", false);
        }
        entry(p, (x + 8, y + TOOLS + 6, w - 16), &self.text, "New: Call Mia tomorrow 9:00", front);
        let (top, step) = (y + TOOLS + if plain { 24 } else { 28 }, if plain { 16 } else { 24 });
        if order.is_empty() {
            p.c.middle(x, y + h / 2 + 10, w, "Nothing to do", quiet);
        }
        let fit = ((y + h - top) / step).max(1) as usize;
        let first = (self.at + 1).saturating_sub(fit);
        if self.at < order.len() && p.part(self.born, 1., 0.) >= 1. {
            let line = if front { p.line() } else { soft };
            p.slab((id, "task"), (x + 5, top + (self.at - first) as i32 * step, w - 10, step - 1), soft, line);
        }
        for (k, i) in order.iter().enumerate().skip(first).take(fit) {
            let (t, ry) = (&b.tasks[*i], top + (k - first) as i32 * step);
            let on = k == self.at;
            // at first they come in one after the other, later only the new one
            let new = self.added.filter(|_| *i + 1 == b.tasks.len());
            let come = new.map_or(p.part(self.born, 240., (k - first) as f32 * 40.), |t| p.part(t, 320., 0.));
            if come <= 0. {
                continue;
            }
            let (x, w) = (x, w);
            let x0 = x;
            let x = x + ((1. - over(come)) * 36.) as i32;
            if !on && p.over(id, 1000 + k) {
                p.c.field(x0 + 5, ry, w - 10, step - 1, soft, soft, p.round);
            }
            let since = self.ticked.as_ref().filter(|v| v.0 == *i).map(|v| v.2);
            let strike = since.map_or(1., |v| out(p.part(v, 320., 60.)));
            // the box gives way, and springs back
            let hop = since.map_or(0., |v| (p.part(v, 260., 0.) * std::f32::consts::PI).sin() * 4.) as i32;
            tick(p, x + 11, ry + if plain { 0 } else { 7 - hop }, t.done, if t.done { quiet } else { p.ink() });
            let (said, late) = when(t, &how);
            let name = short(p, &t.text, w - 62);
            let ty = ry + if plain { 0 } else if said.is_empty() { 8 } else { 3 };
            p.c.text(x + 27, ty, &name, if t.done { QUIET } else { TOP });
            if t.done && !plain {
                p.c.rect(x + 26, ty + 3, ((p.c.wide(&name) + 2) as f32 * strike) as i32, 1, QUIET);
            }
            let said = if late && !t.done { format!("{said} !") } else { said };
            p.c.text(x + 27, ry + if plain { 8 } else { 13 }, &said, if late && !t.done { TOP } else { quiet });
            if let Some(v) = since.filter(|_| t.done) {
                p.burst(x + 15, ry + 11, p.part(v, 520., 40.));
            }
            p.touch((x0 + 24, ry, w - 30, step), id, 1000 + k);
            p.touch((x0 + 5, ry, 19, step), id, 100_000 + i);
            if on || p.over(id, 1000 + k) || p.over(id, 200_000 + i) {
                tool(p, id, 200_000 + i, x0 + w - 24, ry + if plain { 0 } else { 3 }, "close", false);
            }
        }
    }
    fn key(&mut self, c: Code, m: u8) -> Reply {
        if let Some(l) = letter(c, m).filter(|l| *l != ' ' || !self.text.is_empty()) {
            self.text.push(l);
            return None;
        }
        let order = self.order();
        match c {
            Code::Enter if !self.text.trim().is_empty() => {
                let t = std::mem::take(&mut self.text);
                (self.added, self.ticked) = (Some(Instant::now()), None);
                return self.book.borrow_mut().add_task(&t);
            }
            Code::Back if !self.text.is_empty() => _ = self.text.pop(),
            Code::Esc => self.text.clear(),
            Code::Up => self.at = self.at.saturating_sub(1),
            Code::Down => self.at = (self.at + 1).min(order.len().saturating_sub(1)),
            Code::Char(' ') | Code::Enter => return order.get(self.at).copied().and_then(|i| self.turn(i)),
            Code::Delete | Code::Back => return order.get(self.at).copied().and_then(|i| self.away(i)),
            _ => {}
        }
        None
    }
    fn click(&mut self, n: usize, _: (i32, i32), _: bool) -> Reply {
        match n {
            1 => {
                self.ticked = None;
                let mut b = self.book.borrow_mut();
                b.tasks.retain(|t| !t.done);
                self.at = 0;
                return b.save();
            }
            200_000.. => return self.away(n - 200_000),
            100_000.. => return self.turn(n - 100_000),
            1000.. => self.at = n - 1000,
            _ => {}
        }
        None
    }
    fn wheel(&mut self, down: bool) {
        self.key(if down { Code::Down } else { Code::Up }, 0);
    }
    fn paste(&mut self, t: &str) {
        self.text.extend(t.chars().filter(|c| !c.is_control()));
    }
}

// notes ---------------------------------------------------------------------------------------------------------------
struct Note {
    at: PathBuf,
    when: i64,
    lines: Vec<Vec<char>>,
}
impl Note {
    fn title(&self) -> String {
        let t: String = self.lines.iter().find(|l| !l.iter().all(|c| c.is_whitespace())).map(|l| l.iter().collect()).unwrap_or_default();
        let t = t.trim_start_matches(['#', ' ']).trim().to_string();
        if t.is_empty() { "New note".into() } else { t }
    }
    fn second(&self) -> String {
        let t: Vec<String> = self.lines.iter().filter(|l| !l.iter().all(|c| c.is_whitespace())).skip(1).take(1).map(|l| l.iter().collect()).collect();
        t.concat().trim().to_string()
    }
    fn empty(&self) -> bool {
        self.lines.iter().all(|l| l.is_empty())
    }
}
pub struct Notes {
    dir: PathBuf,
    all: Vec<Note>,
    at: usize,
    /// line, and place in it
    cur: (usize, usize),
    /// the column up and down try to keep
    goal: Option<usize>,
    changed: bool,
    /// another note was opened; a letter was typed
    opened: Instant,
    typed: Option<Instant>,
    cols: Cell<usize>,
    top: Cell<usize>,
    fit: Cell<usize>,
    /// where the first letter stands, and how large one is
    origin: Cell<(i32, i32, i32, i32)>,
}
impl Notes {
    pub fn new(dir: PathBuf) -> Notes {
        let mut all = vec![];
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|e| e == "md" || e == "txt") {
                let Ok(t) = fs::read_to_string(&p) else { continue };
                use std::os::unix::fs::MetadataExt;
                let when = e.metadata().map_or(0, |m| m.mtime());
                all.push(Note { at: p, when, lines: split(&t) });
            }
        }
        all.sort_by_key(|n| -n.when);
        let mut n = Notes {
            dir, all, at: 0, cur: (0, 0), goal: None, changed: false, opened: Instant::now(), typed: None, cols: Cell::new(40), top: Cell::new(0), fit: Cell::new(10), origin: Cell::new((0, 0, 6, 11)),
        };
        if n.all.is_empty() {
            n.fresh();
        }
        n
    }
    fn fresh(&mut self) {
        cue(Cue::Pop);
        self.leave();
        let name = crate::machine::stamp().replace(':', "-");
        let free = |i: &usize| !self.dir.join(format!("{name}-{i}.md")).exists() && !self.all.iter().any(|n| n.at.ends_with(format!("{name}-{i}.md")));
        let i = (1..).find(free).unwrap_or(1);
        self.all.insert(0, Note { at: self.dir.join(format!("{name}-{i}.md")), when: now(), lines: vec![vec![]] });
        self.show(0);
    }
    fn show(&mut self, i: usize) {
        cue(Cue::Slide);
        (self.at, self.cur, self.goal) = (i.min(self.all.len().saturating_sub(1)), (0, 0), None);
        self.top.set(0);
        (self.opened, self.typed) = (Instant::now(), None);
    }
    /// Before another one is shown: written down, and none without a word is kept.
    fn leave(&mut self) {
        self.save();
        if self.all.get(self.at).is_some_and(|n| n.empty() && !n.at.exists()) {
            self.all.remove(self.at);
            self.at = 0;
        }
    }
    fn save(&mut self) -> Reply {
        if !std::mem::take(&mut self.changed) {
            return None;
        }
        let n = self.all.get(self.at)?;
        let t: Vec<String> = n.lines.iter().map(|l| l.iter().collect()).collect();
        let r = write(&n.at, &(t.join("\n") + "\n"));
        r.err().and_then(|e| {
            self.changed = true;
            tell(format!("The note is not written down: {e}"))
        })
    }
    fn away(&mut self) -> Reply {
        cue(Cue::Paper);
        if self.at >= self.all.len() {
            return None;
        }
        self.save();
        let n = self.all.remove(self.at);
        let r = if n.at.exists() { crate::files::bin_it(&n.at) } else { Ok(String::new()) };
        if self.all.is_empty() {
            self.fresh();
        }
        self.show(self.at);
        match r {
            Ok(t) if t.is_empty() => None,
            Ok(_) => tell(format!("{} is in the trash", n.title())),
            Err(e) => tell(e),
        }
    }
    /// A change: the note goes to the top of the list.
    fn touch(&mut self) {
        self.changed = true;
        self.goal = None;
        if let Some(n) = self.all.get_mut(self.at) {
            n.when = now();
        }
        if self.at > 0 {
            let n = self.all.remove(self.at);
            self.all.insert(0, n);
            self.at = 0;
        }
    }
    /// The rows as they are seen: line, from, to.
    fn rows(&self) -> Vec<(usize, usize, usize)> {
        self.all.get(self.at).map_or(vec![], |n| wrap(&n.lines, self.cols.get()))
    }
    fn row(&self, rows: &[(usize, usize, usize)]) -> usize {
        rows.iter().rposition(|r| r.0 == self.cur.0 && r.1 <= self.cur.1).unwrap_or(0)
    }
    fn up_down(&mut self, by: i32) {
        let rows = self.rows();
        let at = self.row(&rows);
        let col = self.goal.unwrap_or(self.cur.1 - rows.get(at).map_or(0, |r| r.1));
        let to = (at as i32 + by).clamp(0, rows.len() as i32 - 1) as usize;
        self.place(&rows, to, col);
        self.goal = Some(col);
    }
    fn place(&mut self, rows: &[(usize, usize, usize)], row: usize, col: usize) {
        let Some(r) = rows.get(row) else { return };
        // the end of a row that goes on below belongs to the next one
        let more = rows.get(row + 1).is_some_and(|n| n.0 == r.0);
        self.cur = (r.0, (r.1 + col).min(if more { r.2.saturating_sub(1).max(r.1) } else { r.2 }));
    }
    fn put(&mut self, c: char) {
        let (l, k) = self.cur;
        let Some(n) = self.all.get_mut(self.at) else { return };
        if c == '\n' {
            let rest = n.lines[l].split_off(k);
            // a list goes on; an empty point ends it
            let start: String = n.lines[l].iter().take(2).collect();
            if start == "- " && n.lines[l].len() > 2 {
                let mut new = vec!['-', ' '];
                new.extend(rest);
                n.lines.insert(l + 1, new);
                self.cur = (l + 1, 2);
            } else if start == "- " && rest.is_empty() {
                n.lines[l].clear();
                self.cur = (l, 0);
            } else {
                n.lines.insert(l + 1, rest);
                self.cur = (l + 1, 0);
            }
        } else {
            n.lines[l].insert(k, c);
            self.cur.1 += 1;
            self.typed = (c != ' ').then(Instant::now);
        }
        self.touch();
    }
}
fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs() as i64)
}
fn split(t: &str) -> Vec<Vec<char>> {
    let t = t.strip_suffix('\n').unwrap_or(t);
    t.split('\n').map(|l| l.trim_end_matches('\r').replace('\t', "    ").chars().collect()).collect()
}
/// Long lines go on below, if possible between two words.
fn wrap(lines: &[Vec<char>], cols: usize) -> Vec<(usize, usize, usize)> {
    let (cols, mut out) = (cols.max(4), vec![]);
    for (i, l) in lines.iter().enumerate() {
        let mut from = 0;
        while l.len() - from > cols {
            let to = (from + 1..=from + cols).rev().find(|k| l[k - 1] == ' ').unwrap_or(from + cols);
            out.push((i, from, to));
            from = to;
        }
        out.push((i, from, l.len()));
    }
    out
}
impl Drop for Notes {
    fn drop(&mut self) {
        self.save();
    }
}
impl App for Notes {
    fn name(&self) -> Option<String> {
        self.all.get(self.at).map(|n| n.title().chars().take(40).collect())
    }
    fn least(&self) -> (i32, i32) {
        (200, 120)
    }
    fn tick(&mut self) -> bool {
        self.save();
        false
    }
    fn since(&self) -> Option<Instant> {
        // a letter falls for a moment only
        let t = self.typed.and_then(|t| t.checked_sub(std::time::Duration::from_millis(760)));
        Some(t.map_or(self.opened, |t| t.max(self.opened)))
    }
    fn draw(&self, p: &mut Pen, id: u64, (x, y, w, h): R, front: bool) {
        let (plain, quiet, soft) = (p.c.plain(), p.quiet(), p.soft());
        tools(p, (x, y, w));
        let n = self.all.len();
        p.c.text(x + 9, y + if plain { 1 } else { 5 }, &if n == 1 { "1 note".into() } else { format!("{n} notes") }, quiet);
        tool(p, id, 0, x + w - 42, y, "write", false);
        tool(p, id, 1, x + w - 22, y, "trash", false);
        let (y, h) = (y + TOOLS, h - TOOLS);
        // the list
        let side = if w > 260 { 118 } else { 84 };
        p.c.rect(x, y, side, h, p.ground());
        p.c.rect(x + side - 1, y, 1, h, p.line());
        p.touch((x, y, side, h), id, 9);
        let step = if plain { 24 } else { 27 };
        let fit = ((h - 4) / step).max(1) as usize;
        let first = (self.at + 1).saturating_sub(fit);
        if !self.all.is_empty() {
            let line = p.line();
            p.slab((id, "note"), (x + 4, y + if plain { 0 } else { 3 } + (self.at - first) as i32 * step, side - 9, step - 1), soft, line);
        }
        for (k, n) in self.all.iter().enumerate().skip(first).take(fit) {
            let ry = y + if plain { 0 } else { 3 } + (k - first) as i32 * step;
            let on = k == self.at;
            if !on && p.over(id, 1000 + k) {
                p.c.field(x + 4, ry, side - 9, step - 1, soft, soft, p.round);
            }
            let t = short(p, &n.title(), side - 20);
            p.c.text(x + 10, ry + if plain { 0 } else { 5 }, &t, TOP);
            let day = crate::machine::when(n.when);
            // today the time, else the day
            let (date, time) = day.rsplit_once(' ').unwrap_or((&day, ""));
            let today = crate::machine::clock("24").1;
            let day = if date == today { time } else if time.contains(':') { date } else { &day };
            let t = short(p, &format!("{day} {}", n.second()), side - 20);
            p.c.text(x + 10, ry + if plain { 8 } else { 15 }, &t, quiet);
            p.touch((x, ry, side - 1, step), id, 1000 + k);
        }
        // the note
        let (x, w) = (x + side, w - side);
        let (lw, lh) = (if plain { p.c.wide("m") } else { 6 }, if plain { 8 } else { 11 });
        let (ox, oy) = (x + 10, y + if plain { 8 } else { 9 });
        self.cols.set(((w - 20) / lw).max(4) as usize);
        self.fit.set(((h - 12) / lh).max(1) as usize);
        self.origin.set((ox, oy, lw, lh));
        p.touch((x, y, w, h), id, 2);
        let rows = self.rows();
        let (at, fit) = (self.row(&rows), self.fit.get());
        // what is written is always seen
        let top = self.top.get().min(rows.len().saturating_sub(1)).min(at).max((at + 1).saturating_sub(fit));
        self.top.set(top);
        let Some(n) = self.all.get(self.at) else { return };
        for (k, r) in rows.iter().enumerate().skip(top).take(fit) {
            let ty = oy + (k - top) as i32 * lh;
            // the note writes itself, line by line
            let come = p.part(self.opened, 260., (k - top) as f32 * 38.);
            let long = ((r.2 - r.1) as f32 * come).ceil() as usize;
            let mut t: String = n.lines[r.0][r.1..r.1 + long].iter().collect();
            // and the letter just typed drops into its place
            let fall = self.typed.map_or(1., |t| p.part(t, 120., 0.));
            if k == at && fall < 1. && self.cur.1 > r.1 && come >= 1. {
                let c = self.cur.1 - 1;
                let l = n.lines[r.0][c];
                t = t.chars().enumerate().map(|(i, x)| if i == c - r.1 { ' ' } else { x }).collect();
                p.c.text(ox + (c - r.1) as i32 * lw, ty - ((1. - out(fall)) * 7.) as i32, &l.to_string(), TOP);
            }
            let head = r.0 == 0 || t.starts_with("# ");
            p.c.text(ox, ty, &t, TOP);
            if head && !plain {
                p.c.text(ox + 1, ty, &t, TOP); // thicker
            }
            if k == at && front {
                let cx = ox + (self.cur.1 - r.1) as i32 * lw;
                if plain {
                    let c = n.lines[r.0].get(self.cur.1).copied().unwrap_or(' ');
                    p.c.rect(cx, ty, lw, lh, SEL);
                    p.c.text(cx, ty, &c.to_string(), GROUND);
                } else {
                    p.c.rect(cx - 1, ty - 2, 1, 11, p.ink());
                }
            }
        }
        if n.empty() && !front {
            p.c.text(ox, oy, "Write here", quiet);
        }
        if rows.len() > fit {
            let all = h - 6;
            let b = (all * fit as i32 / rows.len() as i32).max(8);
            p.c.rect(x + w - 4, y + 3 + (all - b) * top as i32 / (rows.len() - fit).max(1) as i32, 2, b, QUIET);
        }
    }
    fn key(&mut self, c: Code, m: u8) -> Reply {
        if let Some(l) = letter(c, m) {
            self.put(l);
            return None;
        }
        let (l, k) = self.cur;
        let len = self.all.get(self.at).map_or(0, |n| n.lines[l].len());
        let lines = self.all.get(self.at).map_or(1, |n| n.lines.len());
        match c {
            Code::Char('n') if m & (CTRL | CMD) != 0 => self.fresh(),
            Code::Delete | Code::Back if m & (CTRL | CMD) != 0 => return self.away(),
            Code::Up | Code::Down if m == ALT => {
                let to = if c == Code::Up { self.at.saturating_sub(1) } else { (self.at + 1).min(self.all.len() - 1) };
                if to != self.at {
                    return self.click(1000 + to, (0, 0), false);
                }
            }
            Code::Enter => self.put('\n'),
            Code::Tab => (0..4).for_each(|_| self.put(' ')),
            Code::Back | Code::Delete => {
                let (l, k) = match c {
                    Code::Delete if k < len => (l, k + 1),
                    Code::Delete if l + 1 < lines => (l + 1, 0),
                    Code::Delete => return None,
                    _ => (l, k),
                };
                let n = self.all.get_mut(self.at)?;
                if k > 0 {
                    n.lines[l].remove(k - 1);
                    self.cur = (l, k - 1);
                } else if l > 0 {
                    let rest = n.lines.remove(l);
                    self.cur = (l - 1, n.lines[l - 1].len());
                    n.lines[l - 1].extend(rest);
                } else {
                    return None;
                }
                self.touch();
            }
            Code::Left => {
                self.goal = None;
                if k > 0 {
                    self.cur.1 -= 1;
                } else if l > 0 {
                    self.cur = (l - 1, self.all[self.at].lines[l - 1].len());
                }
            }
            Code::Right => {
                self.goal = None;
                if k < len {
                    self.cur.1 += 1;
                } else if l + 1 < lines {
                    self.cur = (l + 1, 0);
                }
            }
            Code::Up => self.up_down(-1),
            Code::Down => self.up_down(1),
            Code::PageUp => self.up_down(-(self.fit.get() as i32)),
            Code::PageDown => self.up_down(self.fit.get() as i32),
            Code::Home if m & (CTRL | CMD) != 0 => self.cur = (0, 0),
            Code::End if m & (CTRL | CMD) != 0 => self.cur = (lines - 1, self.all[self.at].lines[lines - 1].len()),
            Code::Home => (self.cur.1, self.goal) = (0, None),
            Code::End => (self.cur.1, self.goal) = (len, None),
            _ => {}
        }
        None
    }
    fn click(&mut self, n: usize, at: (i32, i32), _: bool) -> Reply {
        match n {
            0 => self.fresh(),
            1 => return self.away(),
            2 => {
                let (x, y, w, h) = self.origin.get();
                let (rows, row) = (self.rows(), self.top.get() + ((at.1 - y).max(0) / h) as usize);
                self.place(&rows, row.min(rows.len().saturating_sub(1)), ((at.0 - x + w / 2).max(0) / w) as usize);
                self.goal = None;
            }
            1000.. => {
                // one that was left empty is gone, and the others move up
                let to = self.all.get(n - 1000)?.at.clone();
                let said = self.save();
                self.leave();
                let i = self.all.iter().position(|n| n.at == to).unwrap_or(0);
                self.show(i);
                return said;
            }
            _ => {}
        }
        None
    }
    fn wheel(&mut self, down: bool) {
        (0..3).for_each(|_| self.up_down(if down { 1 } else { -1 }));
    }
    fn paste(&mut self, t: &str) {
        for c in t.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ").chars().filter(|c| *c == '\n' || !c.is_control()) {
            self.put(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn place(n: &str) -> PathBuf {
        std::env::temp_dir().join(format!("paperdesk-{n}-{}", std::process::id()))
    }
    #[test]
    fn what_is_written_stays() {
        let at = place("diary").join("diary.json");
        let b: Book = Rc::new(RefCell::new(Diary::open(at.clone())));
        let mut c = Calendar::new(b.clone());
        c.to(days::day(2027, 3, 5));
        "14:30 Lunch".chars().for_each(|l| _ = c.key(Code::Char(l), 0));
        c.key(Code::Enter, 0);
        "Early 8:00".chars().for_each(|l| _ = c.key(Code::Char(l), 0));
        c.key(Code::Enter, 0);
        let mut r = Reminders::new(b.clone());
        for t in ["Later", "Milk tomorrow 9:00"] {
            r.paste(t);
            r.key(Code::Enter, 0);
        }
        r.key(Code::Char(' '), 0); // the one with a day stands first
        let d = Diary::open(at.clone());
        let on: Vec<_> = d.on(days::day(2027, 3, 5)).iter().map(|i| d.events[*i].text.clone()).collect();
        assert_eq!(on, ["Early", "Lunch"]);
        assert_eq!(d.order().iter().map(|i| (d.tasks[*i].text.as_str(), d.tasks[*i].done)).collect::<Vec<_>>(), [("Later", false), ("Milk", true)]);
        fs::write(&at, "{ not").unwrap();
        let d = Diary::open(at.clone());
        assert!(d.trouble.is_some() && at.with_extension("broken").exists() && !at.exists());
        fs::remove_file(at.with_extension("broken")).unwrap();
        fs::remove_dir(at.parent().unwrap()).unwrap();
    }
    #[test]
    fn due_once() {
        let at = place("due").join("diary.json");
        let mut d = Diary::open(at.clone());
        d.tasks.push(Task { text: "Old".into(), day: "2020-01-01".into(), ..Default::default() });
        d.tasks.push(Task { text: "Far".into(), day: "2999-01-01".into(), ..Default::default() });
        assert_eq!(d.due(), ["Reminder: Old"]);
        assert!(d.due().is_empty());
        fs::remove_file(&at).unwrap();
        fs::remove_dir(at.parent().unwrap()).unwrap();
    }
    #[test]
    fn a_note() {
        let dir = place("notes");
        let mut n = Notes::new(dir.clone());
        n.paste("Shopping\n- milk");
        n.key(Code::Enter, 0);
        n.paste("bread");
        assert_eq!(n.name().unwrap(), "Shopping");
        n.key(Code::Home, 0);
        n.key(Code::Back, 0);
        assert_eq!(n.all[0].lines.len(), 2);
        n.key(Code::Char('n'), CTRL);
        assert_eq!(n.all.len(), 2);
        n.click(1001, (0, 0), false); // the empty one goes
        assert_eq!((n.all.len(), n.name().unwrap().as_str()), (1, "Shopping"));
        drop(n);
        let n = Notes::new(dir.clone());
        assert_eq!(n.all[0].lines[1].iter().collect::<String>(), "- milk- bread");
        fs::remove_file(&n.all[0].at).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn lines_go_on() {
        let l = split("one two three\n\nabcdefghij");
        assert_eq!(wrap(&l, 8), [(0, 0, 8), (0, 8, 13), (1, 0, 0), (2, 0, 8), (2, 8, 10)]);
    }
}
