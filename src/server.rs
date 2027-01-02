//! The part that runs on: waits for keys, for what the shells write and for the clock, and sends pictures.

use crate::{
    client::{get, put},
    desk::Desk,
    keys::{In, Reader},
    screen::{Geo, Screen},
};
use std::{
    collections::VecDeque,
    io,
    os::unix::net::{UnixListener, UnixStream},
    sync::mpsc,
    time::{Duration, Instant},
};

pub enum Msg {
    New(UnixStream, Vec<u8>),
    From(u64, u8, Vec<u8>),
    Gone(u64),
    Shell(u64, Option<Vec<u8>>),
    Web(crate::web::Ev),
    Quit(UnixStream),
    Sky(Result<crate::sky::Report, String>),
    /// something was done beside: what to say, where it happened, and what is there now
    Done(Result<(String, String), String>, std::path::PathBuf),
    /// a picture is there
    Wake,
    /// somebody pressed a button on the page with the sound
    Hand(String),
}

struct Guest {
    id: u64,
    to: UnixStream,
    screen: Screen,
    reader: Reader,
    way: Way,
    /// what of the terminal is known
    cell: (i32, i32),
    pixels: bool,
    png: bool,
}

/// So many pictures may be on their way at once: enough to fill the way there and back with one every 12 ms, and no
/// more, or the window would fall behind the hand.
fn ahead(there_and_back: Duration) -> usize {
    (there_and_back.as_millis() as usize / 12 + 1).clamp(2, 6)
}

/// The way to the terminal: how long it is, and how much goes through. Measured with every picture that arrives.
struct Way {
    /// what is on its way: since when, and how much
    out: VecDeque<(Instant, usize)>,
    /// there and back, the shortest of the last seconds: this spell and the one before
    trip: [Duration; 2],
    spell: Instant,
    last: Instant,
    /// bytes in a second
    rate: f64,
    answers: bool,
}
impl Way {
    fn new() -> Way {
        let (far, now) = (Duration::from_millis(100), Instant::now());
        Way { out: VecDeque::new(), trip: [far; 2], spell: now, last: now, rate: 4e6, answers: false }
    }
    fn trip(&self) -> Duration {
        self.trip[0].min(self.trip[1])
    }
    fn came(&mut self) {
        let Some((t, n)) = self.out.pop_front() else { return };
        let (now, took) = (Instant::now(), t.elapsed());
        self.answers = true;
        if self.spell.elapsed() > Duration::from_secs(6) {
            self.spell = now;
            self.trip = [took, self.trip[0]];
        }
        self.trip[0] = self.trip[0].min(took);
        // it got its turn when it was there, or when the one before it was through
        let begun = (t + self.trip()).max(self.last);
        let busy = now.saturating_duration_since(begun).as_secs_f64();
        if n > 6000 {
            let rate = (n as f64 / busy.max(0.0005)).min(60e6);
            self.rate += (rate - self.rate) * if rate < self.rate { 0.4 } else { 0.25 };
        }
        self.last = now;
    }
    /// May another picture go out? Never so many that they would wait for each other: the hand would be ahead of them.
    fn free(&mut self) -> bool {
        // a terminal that never says that a picture is there gets one every now and then all the same
        let most = if self.answers { 6000 } else { 400 };
        self.out.retain(|o| o.0.elapsed().as_millis() < most);
        let under: usize = self.out.iter().map(|o| o.1).sum();
        self.out.is_empty() || self.out.len() < ahead(self.trip()) && (under as f64) < self.rate * (self.trip().as_secs_f64() + 0.02)
    }
    /// So much may a picture weigh, as long as it can be finer later.
    fn budget(&self) -> usize {
        if self.rate > 7e6 { usize::MAX } else { ((self.rate * 0.05) as usize).max(10_000) }
    }
}

pub fn run() -> io::Result<()> {
    let at = crate::socket()?;
    if UnixStream::connect(&at).is_ok() {
        return Err(io::Error::other("already running"));
    }
    let _ = std::fs::remove_file(&at);
    let door = UnixListener::bind(&at)?;
    let (tx, rx) = mpsc::sync_channel::<Msg>(256);
    let t = tx.clone();
    std::thread::spawn(move || {
        for s in door.incoming().flatten() {
            let t = t.clone();
            std::thread::spawn(move || {
                let mut s = s;
                match get(&mut s) {
                    Ok((b'H', d)) if d.len() >= 10 => {
                        let _ = t.send(Msg::New(s, d));
                    }
                    Ok((b'Q', _)) => {
                        let _ = t.send(Msg::Quit(s));
                    }
                    Ok((b'?', _)) => {
                        let _ = put(&mut s, b'!', &[]);
                    }
                    _ => {}
                }
            });
        }
    });

    let mut desk = Desk::new(crate::config_dir(), tx.clone());
    let mut guest: Option<Guest> = None;
    let mut ids = 0;
    let mut next_tick = Instant::now();
    let mut drawn = Instant::now();
    loop {
        // wait for something to happen
        let now = Instant::now();
        let mut wait = next_tick.saturating_duration_since(now);
        if desk.moving()
            || guest
                .as_ref()
                .is_some_and(|g| g.reader.waiting() || !g.way.out.is_empty() || g.screen.rough)
            || desk.holding()
        {
            wait = wait.min(Duration::from_millis(12));
        }
        if desk.soon() {
            wait = wait.min(Duration::from_millis(40));
        }
        let mut first = match rx.recv_timeout(wait) {
            Ok(m) => Some(m),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(_) => return Ok(()),
        };
        let quiet = first.is_none();
        let mut n = 0;
        while let Some(m) = first.take() {
            match m {
                Msg::New(s, d) => {
                    if let Some(mut g) = guest.take() {
                        let _ = put(&mut g.to, b'B', b"The desktop is now open somewhere else.");
                        let _ = g.to.shutdown(std::net::Shutdown::Both);
                    }
                    ids += 1;
                    let id = ids;
                    let two = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]) as i32;
                    let (cols, rows, pixels, fine) = (two(0), two(2), d[4] & 1 == 1, d[5] == 1);
                    let png = d[4] & 2 != 0;
                    let cell = (two(6), two(8));
                    let _ = s.set_write_timeout(Some(Duration::from_secs(20)));
                    if let Ok(mut from) = s.try_clone() {
                        let t = tx.clone();
                        std::thread::spawn(move || {
                            while let Ok((k, d)) = get(&mut from) {
                                if t.send(Msg::From(id, k, d)).is_err() {
                                    return;
                                }
                            }
                            let _ = t.send(Msg::Gone(id));
                        });
                        let geo = Geo::new(cols, rows, cell, pixels);
                        desk.guest(&String::from_utf8_lossy(&d[10..]));
                        desk.resize(geo, fine, cell);
                        let reader = Reader::default();
                        guest = Some(Guest {
                            id,
                            to: s,
                            screen: Screen::new(geo, png),
                            reader,
                            way: Way::new(),
                            cell,
                            pixels,
                            png,
                        });
                    }
                }
                Msg::From(id, k, d) => {
                    if let Some(g) = guest.as_mut().filter(|g| g.id == id) {
                        if k == b'R' && d.len() == 4 {
                            let two = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]) as i32;
                            fit(g, &mut desk, two(0), two(2));
                        } else if k == b'I' {
                            for i in g.reader.read(&d) {
                                match i {
                                    In::Ack => g.way.came(),
                                    In::Cell(w, h) => {
                                        if (w, h) != g.cell && w > 2 && h > 4 {
                                            g.cell = (w, h);
                                            let Geo { cols, rows, .. } = desk.geo;
                                            fit(g, &mut desk, cols, rows);
                                        }
                                    }
                                    i => desk.input(i),
                                }
                            }
                        }
                    }
                }
                Msg::Gone(id) => {
                    if guest.as_ref().is_some_and(|g| g.id == id) {
                        guest = None;
                        desk.let_go();
                    }
                }
                Msg::Shell(id, b) => desk.heard(id, b),
                Msg::Web(e) => desk.heard_web(e),
                Msg::Sky(r) => desk.heard_sky(r),
                Msg::Done(r, at) => desk.done(r, at),
                Msg::Wake => desk.woken(),
                Msg::Hand(what) => desk.media_do(&what),
                Msg::Quit(mut s) => {
                    desk.quit = true;
                    let _ = put(&mut s, b'!', &[]);
                }
            }
            n += 1;
            if n < 512 {
                first = rx.try_recv().ok();
            }
        }
        if quiet {
            if let Some(i) = guest.as_mut().and_then(|g| g.reader.give_up()) {
                desk.input(i);
            }
        }
        if Instant::now() >= next_tick {
            next_tick = Instant::now() + Duration::from_millis(500);
            desk.tick();
        }
        desk.overdue();
        if desk.quit || desk.leave {
            let word: &[u8] = if desk.quit {
                b"The desktop is closed."
            } else {
                b"The desktop keeps running: desk brings you back."
            };
            if let Some(mut g) = guest.take() {
                let _ = put(&mut g.to, b'B', word);
                let _ = g.to.shutdown(std::net::Shutdown::Both);
            }
            desk.leave = false;
            desk.let_go();
            if desk.quit {
                let _ = std::fs::remove_file(&at);
                drop(desk);
                crate::web::ended();
                return Ok(());
            }
        }
        if let Some(g) = &mut guest {
            // what only moves by itself needs no more than the eye sees
            let early = !desk.dirty && !desk.written && !desk.paged && !desk.rim && drawn.elapsed() < Duration::from_millis(9);
            // what was sent in haste is made fine when the way is free
            let finer = g.screen.rough && g.way.out.is_empty();
            if !early && (desk.dirty || desk.written || desk.paged || desk.rim || desk.moving() || finer) && g.way.free() {
                drawn = Instant::now();
                let extra = std::mem::take(&mut desk.say);
                g.screen.budget = g.way.budget();
                desk.rim |= finer;
                let all = [extra, desk.frame(&mut g.screen)].concat();
                g.way.out.push_back((Instant::now(), all.len()));
                if put(&mut g.to, b'O', &all).is_err() {
                    guest = None;
                    desk.let_go();
                }
            }
        }
    }
}

fn fit(g: &mut Guest, desk: &mut Desk, cols: i32, rows: i32) {
    let geo = Geo::new(cols, rows, g.cell, g.pixels);
    desk.resize(geo, desk.fine, g.cell);
    g.screen = Screen::new(geo, g.png);
}
