//! A screen nobody sees, for a Firefox that draws as it does everywhere: only what has changed, as fast as it can. Asked
//! for pictures it would paint everything anew each time. Its pixels lie in a file in memory and are read from there. What
//! is spoken here is X11, as little of it as is needed: where windows are, what has changed, a hand and keys.

use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Write},
    os::{fd::AsRawFd, unix::net::UnixStream, unix::process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{mpsc, Arc},
    time::Duration,
};

pub type Area = (i32, i32, i32, i32);
/// So many pages have a place beside each other; more are asked for pictures as before.
const PLACES: usize = 5;

/// The pixels themselves.
pub struct Glass {
    at: *const u8,
    len: usize,
    from: usize,
    line: usize,
}
unsafe impl Send for Glass {}
unsafe impl Sync for Glass {}
impl Glass {
    fn of(f: &Path, h: usize) -> Option<Glass> {
        let f = File::open(f).ok()?;
        let len = f.metadata().ok()?.len() as usize;
        let at = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, f.as_raw_fd(), 0) };
        if at == libc::MAP_FAILED {
            return None;
        }
        let at = at as *const u8;
        // a picture of a window as X writes it: a head, the colours, the lines
        let n = |i: usize| unsafe { u32::from_be_bytes(std::ptr::read_unaligned(at.add(i * 4) as *const [u8; 4])) } as usize;
        let (line, bits) = if len > 100 { (n(12), n(11)) } else { (0, 0) };
        let g = Glass { at, len, from: len.checked_sub(line * h).unwrap_or(0), line };
        (bits == 32 && g.from > 0).then_some(g)
    }
    /// What is there now, as red, green, blue.
    pub fn read(&self, (x, y, w, h): Area) -> Vec<u8> {
        let (x, y, w, h) = (x as usize, y as usize, w as usize, h as usize);
        let mut v = vec![0u8; w * h * 3];
        for (j, to) in v.chunks_exact_mut(w * 3).enumerate() {
            let a = self.from + (y + j) * self.line + x * 4;
            if a + w * 4 > self.len {
                break;
            }
            let from = unsafe { std::slice::from_raw_parts(self.at.add(a), w * 4) };
            for (t, f) in to.as_chunks_mut::<3>().0.iter_mut().zip(from.as_chunks::<4>().0) {
                *t = [f[2], f[1], f[0]];
            }
        }
        v
    }
}
impl Drop for Glass {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.at as *mut _, self.len) };
    }
}

/// What is said to the screen, and what it answers.
struct Wire {
    s: UnixStream,
    seq: u16,
    /// the first name we may give to something
    base: u32,
    root: u32,
    keys: (u8, u8),
}
fn n32(v: &[u8], at: usize) -> u32 {
    v.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn n16(v: &[u8], at: usize) -> u16 {
    v.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}
fn words(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|n| n.to_le_bytes()).collect()
}
fn pad(v: &mut Vec<u8>) {
    v.resize(v.len().div_ceil(4) * 4, 0);
}
const WORD: &[u8] = b"MIT-MAGIC-COOKIE-1";
impl Wire {
    fn open(display: u32, word: &[u8; 16]) -> Option<Wire> {
        let mut s = UnixStream::connect(format!("/tmp/.X11-unix/X{display}")).ok()?;
        let mut v = vec![b'l', 0, 11, 0, 0, 0, WORD.len() as u8, 0, 16, 0, 0, 0];
        v.extend(WORD);
        pad(&mut v);
        v.extend(word);
        s.write_all(&v).ok()?;
        let mut h = [0u8; 8];
        s.read_exact(&mut h).ok()?;
        let mut b = vec![0u8; n16(&h, 6) as usize * 4];
        s.read_exact(&mut b).ok()?;
        (h[0] == 1 && b.len() > 32).then_some(())?;
        let root = n32(&b, 32 + (n16(&b, 16) as usize).div_ceil(4) * 4 + b[21] as usize * 8);
        Some(Wire { s, seq: 0, base: n32(&b, 4), root, keys: (b[26], b[27]) })
    }
    fn tell(&mut self, op: u8, sub: u8, rest: &[u8]) {
        let mut v = vec![op, sub, 0, 0];
        v.extend(rest);
        pad(&mut v);
        let n = (v.len() / 4) as u16;
        v[2..4].copy_from_slice(&n.to_le_bytes());
        self.seq = self.seq.wrapping_add(1);
        let _ = self.s.write_all(&v);
    }
    /// The next thing it has to say.
    fn next(&mut self) -> Option<Vec<u8>> {
        let mut b = vec![0u8; 32];
        self.s.read_exact(&mut b).ok()?;
        if b[0] == 1 {
            let more = n32(&b, 4) as usize * 4;
            b.resize(32 + more, 0);
            self.s.read_exact(&mut b[32..]).ok()?;
        }
        Some(b)
    }
    fn ask(&mut self, op: u8, sub: u8, rest: &[u8]) -> Option<Vec<u8>> {
        self.tell(op, sub, rest);
        loop {
            let b = self.next()?;
            // what went wrong with something else before this is of no interest
            if b[0] < 2 && n16(&b, 2) == self.seq {
                return (b[0] == 1).then_some(b);
            }
        }
    }
    /// How an extension is called here, and its first event.
    fn extension(&mut self, name: &str) -> Option<(u8, u8)> {
        let mut v = vec![name.len() as u8, 0, 0, 0];
        v.extend(name.as_bytes());
        self.ask(98, 0, &v).filter(|b| b[8] != 0).map(|b| (b[9], b[10]))
    }
}

pub struct Stage {
    child: Child,
    dir: PathBuf,
    display: u32,
    word: [u8; 16],
    pub glass: Arc<Glass>,
    /// how large a place is
    pub room: (i32, i32),
    /// whose window lies in which place
    used: [u32; PLACES],
    wire: Wire,
    test: u8,
    /// what the keys say: two meanings for each, from the first key on
    keys: Vec<[u32; 2]>,
    /// keys that say nothing, and which of them is next to be given a meaning
    spare: Vec<u8>,
    turn: usize,
    /// how the screen calls what windows are told
    names: Option<[u32; 3]>,
}
impl Stage {
    /// `room`: how large a page can become, in pixels. Nothing where there is no Xvfb.
    pub fn start(room: (i32, i32)) -> Option<Stage> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let program = crate::kit::on_path("Xvfb")?;
        let room = (room.0.clamp(640, 5200), room.1.clamp(480, 3600));
        let all = room.1 * PLACES as i32;
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = PathBuf::from("/dev/shm").join(format!("paperdesk-{}-{}-{n}", unsafe { libc::getuid() }, std::process::id()));
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        std::fs::DirBuilder::new().mode(0o700).create(&dir).ok()?;
        // only who knows this word may look at it
        let mut word = [0u8; 16];
        File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut word)).ok()?;
        let mut a = vec![0xff, 0xff, 0, 0, 0, 0, 0, WORD.len() as u8];
        a.extend(WORD);
        a.extend([0, 16]);
        a.extend(word);
        std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(dir.join("auth")).and_then(|mut f| f.write_all(&a)).ok()?;
        let mut cmd = Command::new(program);
        cmd.args(["-displayfd", "1", "-screen", "0", &format!("{}x{all}x24", room.0), "-nolisten", "tcp", "-nocursor", "-noreset", "-fbdir"])
            .arg(&dir)
            .arg("-auth")
            .arg(dir.join("auth"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        unsafe {
            cmd.pre_exec(|| {
                libc::setpgid(0, 0);
                #[cfg(target_os = "linux")]
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        let mut child = cmd.spawn().ok()?;
        let out = child.stdout.take()?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            // it says which one it is as soon as it is there
            let (mut r, mut l) = (BufReader::new(out), String::new());
            let _ = r.read_line(&mut l);
            let _ = tx.send(l.trim().parse::<u32>().ok());
            let _ = std::io::copy(&mut r, &mut std::io::sink());
        });
        let display = rx.recv_timeout(Duration::from_secs(8)).ok().flatten();
        let made = display.and_then(|d| Some((d, Wire::open(d, &word)?, Glass::of(&dir.join("Xvfb_screen0"), all as usize)?)));
        let Some((display, mut wire, glass)) = made else {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_dir_all(&dir);
            return None;
        };
        let test = wire.extension("XTEST").map_or(0, |e| e.0);
        let (first, last) = wire.keys;
        let (mut keys, mut spare) = (vec![], vec![]);
        if let Some(m) = wire.ask(101, 0, &[first, last - first + 1, 0, 0]) {
            for (i, k) in m[32..].chunks_exact(4 * m[1].max(1) as usize).enumerate() {
                keys.push([n32(k, 0), n32(k, 4)]);
                if k.iter().all(|b| *b == 0) && spare.len() < 12 {
                    spare.push(first + i as u8);
                }
            }
        }
        Some(Stage { child, dir, display, word, glass: Arc::new(glass), room, used: [0; PLACES], wire, test, keys, spare, turn: 0, names: None })
    }
    /// For whoever is to draw here.
    pub fn dress(&self, c: &mut Command) {
        c.env("DISPLAY", format!(":{}", self.display)).env("XAUTHORITY", self.dir.join("auth")).env("MOZ_ENABLE_WAYLAND", "0").env("GDK_BACKEND", "x11").env_remove("WAYLAND_DISPLAY");
    }
    /// From now on this hears where something has changed, until it does not want to any more.
    pub fn watch(&self, hurt: impl Fn(Area) -> bool + Send + 'static) {
        let Some(mut w) = Wire::open(self.display, &self.word) else { return };
        std::thread::spawn(move || {
            let Some((op, event)) = w.extension("DAMAGE") else { return };
            w.ask(op, 0, &words(&[1, 1]));
            let id = w.base | 1;
            // everything, told as the box round it
            w.tell(op, 1, &words(&[id, w.root, 2]));
            while let Some(b) = w.next() {
                if b[0] & 127 != event {
                    continue;
                }
                w.tell(op, 3, &words(&[id, 0, 0]));
                if !hurt((n16(&b, 16) as i16 as i32, n16(&b, 18) as i16 as i32, n16(&b, 20) as i32, n16(&b, 22) as i32)) {
                    return;
                }
            }
        });
    }
    fn windows(&mut self) -> Vec<u32> {
        let root = self.wire.root;
        self.wire.ask(15, 0, &words(&[root])).map_or(vec![], |b| b[32..].chunks_exact(4).map(|c| n32(c, 0)).collect())
    }
    /// The window that is called like this, or one that has any name at all.
    pub fn find(&mut self, name: Option<&str>) -> Option<u32> {
        self.windows().into_iter().rev().find(|w| {
            // 39: its name; whatever it is written in
            let b = self.wire.ask(20, 0, &words(&[*w, 39, 0, 0, 64])).unwrap_or_default();
            let t = String::from_utf8_lossy(b.get(32..).unwrap_or(&[])).to_string();
            match name {
                Some(n) => t.contains(n),
                None => t.contains("Firefox"),
            }
        })
    }
    /// Gives a window its place, or its new size there.
    pub fn place(&mut self, win: u32, size: (i32, i32)) -> Option<Area> {
        let i = self.used.iter().position(|u| *u == win).or_else(|| self.used.iter().position(|u| *u == 0))?;
        self.used[i] = win;
        let r = (0, i as i32 * self.room.1, size.0.clamp(64, self.room.0), size.1.clamp(64, self.room.1));
        // where, how large, and above all others
        let mut v = words(&[win]);
        v.extend([0x4f, 0, 0, 0]);
        v.extend(words(&[r.0 as u32, r.1 as u32, r.2 as u32, r.3 as u32, 0]));
        self.wire.tell(12, 0, &v);
        Some(r)
    }
    /// Nobody looks at it: it is told so, as the one who looks after windows elsewhere tells one that was put away. Then it
    /// draws nothing, and its pages know that they are not seen; what they play goes on.
    pub fn rest(&mut self, win: u32, on: bool) {
        if self.names.is_none() {
            let mut name = |t: &str| {
                let v = [&(t.len() as u16).to_le_bytes()[..], &[0, 0], t.as_bytes()].concat();
                self.wire.ask(16, 0, &v).map_or(0, |b| n32(&b, 8))
            };
            self.names = Some(["_NET_WM_STATE", "_NET_WM_STATE_HIDDEN", "WM_STATE"].map(&mut name));
        }
        let Some([state, hidden, old]) = self.names.filter(|n| !n.contains(&0)) else { return };
        // 4: a name
        for (what, kind, v) in [(state, 4, if on { vec![hidden] } else { vec![] }), (old, old, vec![if on { 3 } else { 1 }, 0])] {
            let mut b = words(&[win, what, kind]);
            b.extend([32, 0, 0, 0]);
            b.extend(words(&[v.len() as u32]));
            b.extend(words(&v));
            self.wire.tell(18, 0, &b);
        }
    }
    pub fn leave(&mut self, win: u32) {
        self.used.iter_mut().filter(|u| **u == win).for_each(|u| *u = 0);
    }
    /// The keys go there.
    pub fn front(&mut self, win: u32) {
        self.wire.tell(42, 1, &words(&[win, 0]));
    }
    fn fake(&mut self, kind: u8, what: u8, at: (i32, i32)) {
        if self.test != 0 {
            let mut v = vec![kind, what, 0, 0];
            v.extend(words(&[0, 0, 0, 0]));
            v.extend((at.0 as i16).to_le_bytes());
            v.extend((at.1 as i16).to_le_bytes());
            v.extend([0; 8]);
            self.wire.tell(self.test, 2, &v);
        }
    }
    /// The hand goes there; `button` from 1, and whether it is pressed or let go.
    pub fn hand(&mut self, at: (i32, i32), button: Option<(u8, bool)>) {
        self.fake(6, 0, at);
        if let Some((b, down)) = button {
            self.fake(if down { 4 } else { 5 }, b, (0, 0));
        }
    }
    fn code(&mut self, sym: u32) -> Option<(u8, bool)> {
        let first = self.wire.keys.0;
        for side in 0..2 {
            if let Some(i) = self.keys.iter().position(|k| k[side] == sym) {
                return Some((first + i as u8, side == 1));
            }
        }
        // no key says that: one of those that say nothing learns it
        let k = *self.spare.get(self.turn % self.spare.len().max(1))?;
        self.turn += 1;
        let mut v = vec![k, 2, 0, 0];
        v.extend(words(&[sym, sym]));
        self.wire.tell(100, 1, &v);
        self.keys[(k - first) as usize] = [sym, sym];
        std::thread::sleep(Duration::from_millis(30));
        Some((k, false))
    }
    /// A key, pressed and let go, with others held: shift, ctrl, alt.
    pub fn key(&mut self, sym: u32, held: [bool; 3]) {
        let Some((code, shift)) = self.code(sym) else { return };
        let held = [(held[0] || shift, 0xffe1), (held[1], 0xffe3), (held[2], 0xffe9)];
        let held: Vec<u8> = held.iter().filter(|h| h.0).filter_map(|h| self.keys.iter().position(|k| k[0] == h.1)).map(|i| self.wire.keys.0 + i as u8).collect();
        held.iter().for_each(|k| self.fake(2, *k, (0, 0)));
        self.fake(2, code, (0, 0));
        self.fake(3, code, (0, 0));
        held.iter().rev().for_each(|k| self.fake(3, *k, (0, 0)));
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // made by us, a moment ago, and only these two lie in it
        for f in ["Xvfb_screen0", "auth"] {
            let _ = std::fs::remove_file(self.dir.join(f));
        }
        let _ = std::fs::remove_dir(&self.dir);
    }
}

/// How X calls a key that our side calls like this.
pub fn sym(key: &str) -> Option<u32> {
    let mut c = key.chars();
    if let (Some(l), None) = (c.next(), c.next()) {
        let n = l as u32;
        return Some(if l == '\n' { 0xff0d } else if n < 0x100 { n } else { 0x0100_0000 | n });
    }
    Some(match key {
        "Enter" => 0xff0d,
        "Escape" => 0xff1b,
        "Tab" => 0xff09,
        "Backspace" => 0xff08,
        "Delete" => 0xffff,
        "Insert" => 0xff63,
        "Home" => 0xff50,
        "ArrowLeft" => 0xff51,
        "ArrowUp" => 0xff52,
        "ArrowRight" => 0xff53,
        "ArrowDown" => 0xff54,
        "PageUp" => 0xff55,
        "PageDown" => 0xff56,
        "End" => 0xff57,
        k => 0xffbd + k.strip_prefix('F')?.parse::<u32>().ok().filter(|n| (1..=12).contains(n))?,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys_of_x() {
        assert_eq!(["a", "ß", "€", "Enter", "F1", "Nothing"].map(super::sym), [Some(97), Some(223), Some(0x010020ac), Some(0xff0d), Some(0xffbe), None]);
    }
}
