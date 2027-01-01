//! The part in the terminal: asks it what it can do, then passes bytes through in both directions.

use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub fn put(s: &mut impl Write, kind: u8, data: &[u8]) -> io::Result<()> {
    let mut b = Vec::with_capacity(data.len() + 5);
    b.push(kind);
    b.extend((data.len() as u32).to_le_bytes());
    b.extend(data);
    s.write_all(&b)
}
pub fn get(s: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut h = [0; 5];
    s.read_exact(&mut h)?;
    let n = u32::from_le_bytes([h[1], h[2], h[3], h[4]]) as usize;
    if n > 64 << 20 {
        return Err(io::Error::other("too long"));
    }
    let mut d = vec![0; n];
    s.read_exact(&mut d)?;
    Ok((h[0], d))
}

pub fn order(what: u8) -> io::Result<()> {
    let mut s = UnixStream::connect(crate::socket()?)
        .map_err(|_| io::Error::other("the desktop is not running"))?;
    // to end takes a while when a browser has to put its things away
    s.set_read_timeout(Some(Duration::from_secs(if what == b'Q' { 20 } else { 5 })))?;
    put(&mut s, what, &[])?;
    get(&mut s).map(|_| ())
}

fn size() -> (u16, u16) {
    let mut w: libc::winsize = unsafe { std::mem::zeroed() };
    unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut w) };
    if w.ws_col == 0 {
        (80, 24)
    } else {
        (w.ws_col, w.ws_row)
    }
}

struct Raw(libc::termios);
impl Raw {
    fn new() -> io::Result<Raw> {
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            if libc::isatty(0) != 1 || libc::isatty(1) != 1 || libc::tcgetattr(0, &mut t) != 0 {
                return Err(io::Error::other(
                    "run this in a terminal (with ssh: ssh -t)",
                ));
            }
            let old = Raw(t);
            libc::cfmakeraw(&mut t);
            libc::tcsetattr(0, libc::TCSANOW, &t);
            Ok(old)
        }
    }
}
impl Drop for Raw {
    fn drop(&mut self) {
        say(b"\x1b[?2026l\x1b_Ga=d,d=A,q=2\x1b\\\x1b[?1003l\x1b[?1006l\x1b[?1016l\x1b[?2004l\x1b[<u\x1b]111\x1b\\\x1b[0 q\x1b[0m\x1b[?25h\x1b[?1049l");
        unsafe { libc::tcsetattr(0, libc::TCSAFLUSH, &self.0) };
    }
}
fn say(b: &[u8]) {
    let mut o = io::stdout().lock();
    let _ = o.write_all(b).and_then(|_| o.flush());
}

static OVER: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: libc::c_int) {
    OVER.store(true, Ordering::Relaxed);
}

fn ready(ms: i32) -> bool {
    let mut p = libc::pollfd {
        fd: 0,
        events: libc::POLLIN,
        revents: 0,
    };
    unsafe { libc::poll(&mut p, 1, ms) > 0 && p.revents & (libc::POLLIN | libc::POLLHUP) != 0 }
}
fn read(b: &mut [u8]) -> usize {
    unsafe { libc::read(0, b.as_mut_ptr().cast(), b.len()).max(0) as usize }
}

/// What the terminal can do. The last question is one that every terminal answers.
fn ask(plain: bool) -> [u8; 6] {
    say(b"\x1b[16t\x1b[?1016$p\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b_Gi=32,a=q,t=d,f=100;iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAMAAAAoyzS7AAAAA1BMVEUAAACnej3aAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==\x1b\\\x1b[c");
    let (mut all, begun) = (vec![], Instant::now());
    let mut b = [0; 4096];
    let has = |all: &[u8], w: &[u8]| all.windows(w.len()).any(|x| x == w);
    while begun.elapsed() < Duration::from_secs(3) && !OVER.load(Ordering::Relaxed) {
        if ready(100) {
            let n = read(&mut b);
            all.extend_from_slice(&b[..n]);
        }
        let s = String::from_utf8_lossy(&all);
        if s.rsplit_once("\x1b[?")
            .is_some_and(|(_, r)| r.ends_with('c'))
        {
            break;
        }
    }
    let s = String::from_utf8_lossy(&all).to_string();
    let cell = s
        .split("\x1b[6;")
        .nth(1)
        .and_then(|r| r.split_once('t'))
        .and_then(|(r, _)| {
            let (h, w) = r.split_once(';')?;
            Some((w.parse::<u16>().ok()?, h.parse::<u16>().ok()?))
        });
    let pictures = !plain && has(&all, b"i=31;OK") && cell.is_some_and(|c| c.0 > 2 && c.1 > 4);
    let fine = ["1", "2", "3"]
        .iter()
        .any(|n| s.contains(&format!("\x1b[?1016;{n}$y")))
        && cell.is_some();
    let (w, h) = cell.unwrap_or((8, 16));
    [
        pictures as u8 | (has(&all, b"i=32;OK") as u8) << 1, // the second: pictures packed as PNG
        fine as u8,
        w as u8,
        (w >> 8) as u8,
        h as u8,
        (h >> 8) as u8,
    ]
}

fn connect() -> io::Result<UnixStream> {
    let to = crate::socket()?;
    if let Ok(s) = UnixStream::connect(&to) {
        return Ok(s);
    }
    // not running yet: start it, apart from this terminal
    use std::os::unix::process::CommandExt;
    let log = std::fs::File::create(to.with_extension("log"))?;
    let mut cmd = std::process::Command::new(std::env::current_exe()?);
    cmd.arg("serve")
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn()?;
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(30));
        if let Ok(s) = UnixStream::connect(&to) {
            return Ok(s);
        }
    }
    Err(io::Error::other(format!(
        "the desktop does not start; see {}",
        to.with_extension("log").display()
    )))
}

pub fn run(plain: bool) -> io::Result<()> {
    if std::env::var_os("PAPERDESK").is_some() {
        return Err(io::Error::other("this shell is already inside the desktop"));
    }
    let raw = Raw::new()?;
    unsafe {
        for s in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
            libc::signal(s, stop as extern "C" fn(libc::c_int) as libc::sighandler_t);
        }
    }
    say(b"\x1b[?1049h\x1b[2J\x1b[?25l");
    let can = ask(plain);
    let mut s = connect()?;
    let (cols, rows) = size();
    let mut hello = vec![];
    for v in [cols, rows] {
        hello.extend(v.to_le_bytes());
    }
    hello.extend(can);
    // where one sits, for the sound
    hello.extend(std::env::var("SSH_CONNECTION").unwrap_or_default().bytes());
    put(&mut s, b'H', &hello)?;
    // the mouse with every move, in pixels where possible; keys told apart; pasted text marked
    say(b"\x1b[?1003h\x1b[?1006h\x1b[?2004h\x1b[>1u");
    if can[1] == 1 {
        say(b"\x1b[?1016h");
    }

    let mut from = s.try_clone()?;
    let bye = std::thread::spawn(move || {
        let mut word = String::from("The desktop is gone.");
        while let Ok((kind, d)) = get(&mut from) {
            match kind {
                b'O' => say(&d),
                b'B' => {
                    word = String::from_utf8_lossy(&d).into();
                    break;
                }
                _ => {}
            }
        }
        OVER.store(true, Ordering::Relaxed);
        word
    });
    let mut b = [0; 65536];
    let mut last = (cols, rows);
    while !OVER.load(Ordering::Relaxed) {
        if ready(100) {
            let n = read(&mut b);
            if n == 0 || put(&mut s, b'I', &b[..n]).is_err() {
                break;
            }
        }
        let now = size();
        if now != last {
            last = now;
            say(b"\x1b[16t"); // the letters may have another size now
            let d = [now.0.to_le_bytes(), now.1.to_le_bytes()].concat();
            let _ = put(&mut s, b'R', &d);
        }
    }
    let _ = s.shutdown(std::net::Shutdown::Both);
    let word = bye.join().unwrap_or_default();
    // what is still on its way (the mouse) must not land in the shell
    say(b"\x1b[?1003l\x1b[?1016l\x1b[?1006l");
    while ready(60) && read(&mut b) > 0 {}
    drop(raw);
    println!("{word}");
    Ok(())
}
