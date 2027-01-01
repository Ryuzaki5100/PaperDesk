//! The part that runs on: waits for keys, for what the shells write and for the clock, and sends pictures.

use crate::{
    client::{get, put},
    desk::Desk,
    keys::{In, Reader},
    screen::{Geo, Screen},
};
use std::{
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
}

struct Guest {
    id: u64,
    to: UnixStream,
    screen: Screen,
    reader: Reader,
    /// pictures on their way
    out: Vec<Instant>,
    /// the shortest time a picture took, there and back
    trip: Duration,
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
                .is_some_and(|g| g.reader.waiting() || !g.out.is_empty())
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
                        desk.resize(geo, fine, cell);
                        let (reader, out) = (Reader::default(), vec![]);
                        guest = Some(Guest {
                            id,
                            to: s,
                            screen: Screen::new(geo, png),
                            reader,
                            out,
                            trip: Duration::from_millis(100),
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
                                    In::Ack => {
                                        if !g.out.is_empty() {
                                            let t = g.out.remove(0).elapsed();
                                            // it may grow again, slowly, when the way has changed
                                            g.trip = t.min(g.trip + Duration::from_micros(200));
                                        }
                                    }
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
            // a terminal that never says that a picture is there gets one every now and then all the same
            g.out.retain(|t| t.elapsed() < Duration::from_millis(400));
            // what only moves by itself needs no more than the eye sees
            let early = !desk.dirty && !desk.written && drawn.elapsed() < Duration::from_millis(9);
            if !early && (desk.dirty || desk.written || desk.moving()) && g.out.len() < ahead(g.trip) {
                drawn = Instant::now();
                let extra = std::mem::take(&mut desk.say);
                let frame = desk.frame(&mut g.screen);
                g.out.push(Instant::now());
                if put(&mut g.to, b'O', &[extra, frame].concat()).is_err() {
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
