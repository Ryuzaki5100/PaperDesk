//! Sound. A terminal cannot carry any, so it takes a way of its own: everything that plays here is put together by one
//! mixer, which hands it to the speakers of this machine, or to a small page that the iPad (or whatever one sits at)
//! opens in its own browser. That page is served only to the address the desktop's guest has come from, only at the
//! address it has come to, and only to whoever knows the secret word in its address.
//!
//! On Linux, programs that make their own sound (the browser, Spotify) play into a sink of ours, `paperdesk`, and are
//! heard the same way.

use crate::kit;
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Read, Write},
    net::{IpAddr, SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst},
        mpsc, Arc, Condvar, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

pub const RATE: u64 = 48_000;
const PORT: u16 = 7420;
/// Frames in one turn of the mixer: 20 ms.
const TURN: usize = 960;

/// Something that plays: what it has to say waits here until the mixer takes it.
pub struct Source {
    ring: Mutex<VecDeque<i16>>,
    room: Condvar,
    /// of 100
    pub volume: AtomicU32,
    pub paused: AtomicBool,
    /// nothing more comes
    fed: AtomicBool,
    gone: AtomicBool,
    taken: AtomicU64,
    /// gone by itself when it was heard
    small: bool,
}
/// Held by whoever started it; let go, it is silent.
pub struct Voice {
    pub s: Arc<Source>,
    child: Option<Child>,
}
impl Voice {
    /// A program that writes its sound out: 48000 a second, two channels, 16 bits. `ended` is called when all was heard.
    pub fn start(c: Command, most: f32, ended: impl FnOnce() + Send + 'static) -> Option<Voice> {
        Voice::at_rate(c, RATE as u32, most, ended)
    }
    /// The same, for one that has so many a second.
    pub fn at_rate(mut c: Command, rate: u32, most: f32, ended: impl FnOnce() + Send + 'static) -> Option<Voice> {
        let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let mut from = child.stdout.take()?;
        let s = Arc::new(Source {
            ring: Default::default(), room: Condvar::new(), volume: AtomicU32::new(100), paused: AtomicBool::new(false), fed: AtomicBool::new(false), gone: AtomicBool::new(false), taken: AtomicU64::new(0), small: false,
        });
        let me = s.clone();
        let most = (RATE as f32 * 2. * most) as usize;
        std::thread::spawn(move || {
            let mut b = [0u8; 7680];
            let mut odd = 0;
            let mut smooth = Stretch::new(rate);
            while let Ok(n @ 1..) = from.read(&mut b[odd..]) {
                let n = n + odd;
                let Ok(mut r) = me.ring.lock() else { return };
                while r.len() > most && !me.gone.load(SeqCst) {
                    match me.room.wait_timeout(r, Duration::from_millis(200)) {
                        Ok(g) => r = g.0,
                        Err(_) => return,
                    }
                }
                if me.gone.load(SeqCst) {
                    return;
                }
                let v = b[..n / 4 * 4].chunks_exact(4).map(|v| [i16::from_le_bytes([v[0], v[1]]), i16::from_le_bytes([v[2], v[3]])]);
                if rate == RATE as u32 {
                    r.extend(v.flatten());
                } else {
                    v.for_each(|v| smooth.next(v, |v| r.extend(v)));
                }
                odd = n % 4;
                b.copy_within(n - odd..n, 0);
            }
            me.fed.store(true, SeqCst);
            while !me.gone.load(SeqCst) {
                if me.ring.lock().is_ok_and(|r| r.len() < 8) {
                    return ended();
                }
                std::thread::sleep(Duration::from_millis(30));
            }
        });
        let m = mixer();
        m.all.lock().ok()?.push(s.clone());
        m.wake.notify_all();
        Some(Voice { s, child: Some(child) })
    }
    /// What of a file is heard from there on.
    pub fn file(p: &std::path::Path, from: f64, ended: impl FnOnce() + Send + 'static) -> Option<Voice> {
        let mut c = Command::new("ffmpeg");
        c.args(["-nostdin", "-v", "quiet", "-ss", &format!("{from:.2}"), "-i"]).arg(p).args(["-vn", "-sn", "-f", "s16le", "-ar", "48000", "-ac", "2", "-"]);
        Voice::start(c, 1., ended)
    }
    /// Seconds that were heard.
    pub fn at(&self) -> f64 {
        self.s.taken.load(SeqCst) as f64 / RATE as f64
    }
    pub fn pause(&self, on: bool) {
        self.s.paused.store(on, SeqCst);
        mixer().wake.notify_all();
    }
}
/// From one number of values a second to ours, in curves from value to value.
struct Stretch {
    step: f32,
    at: f32,
    v: [[f32; 2]; 4],
}
impl Stretch {
    fn new(rate: u32) -> Stretch {
        Stretch { step: rate as f32 / RATE as f32, at: 0., v: [[0.; 2]; 4] }
    }
    fn next(&mut self, v: [i16; 2], mut out: impl FnMut([i16; 2])) {
        self.v.rotate_left(1);
        self.v[3] = v.map(|v| v as f32);
        while self.at < 1. {
            let (t, [a, b, c, d]) = (self.at, self.v);
            out([0, 1].map(|i| {
                let (a, b, c, d) = (a[i], b[i], c[i], d[i]);
                (b + 0.5 * t * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))).clamp(-32768., 32767.) as i16
            }));
            self.at += self.step;
        }
        self.at -= 1.;
    }
}
impl Source {
    pub fn ended(&self) -> bool {
        self.fed.load(SeqCst)
    }
    /// Seconds that have left here.
    pub fn at(&self) -> f64 {
        self.taken.load(SeqCst) as f64 / RATE as f64
    }
}
impl Drop for Voice {
    fn drop(&mut self) {
        self.s.gone.store(true, SeqCst);
        self.s.room.notify_all();
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            std::thread::spawn(move || c.wait());
        }
    }
}

// small sounds of the desktop itself, all made here ----------------------------------------------------------------------
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cue {
    Tick,
    Press,
    Open,
    Close,
    Hide,
    Show,
    Panel,
    Away,
    On,
    Off,
    Lift,
    Drop,
    Note,
    Bell,
    Slide,
    Paper,
    Wrong,
    /// a word that goes, one that comes, something that pops up, a copy
    Sent,
    Came,
    Pop,
    Copy,
}
/// Pages that play the small sounds themselves.
static FAR: Mutex<Vec<mpsc::SyncSender<(u8, u32)>>> = Mutex::new(vec![]);
const ALL: [Cue; 21] = [Cue::Tick, Cue::Press, Cue::Open, Cue::Close, Cue::Hide, Cue::Show, Cue::Panel, Cue::Away, Cue::On, Cue::Off, Cue::Lift, Cue::Drop, Cue::Note, Cue::Bell, Cue::Slide, Cue::Paper, Cue::Wrong, Cue::Sent, Cue::Came, Cue::Pop, Cue::Copy];
/// One of them as a file.
fn wave(c: Cue) -> Vec<u8> {
    let d: Vec<u8> = sing(c).iter().step_by(2).flat_map(|v| v.to_le_bytes()).collect();
    let mut b = b"RIFF".to_vec();
    b.extend((d.len() as u32 + 36).to_le_bytes());
    b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    b.extend((RATE as u32).to_le_bytes());
    b.extend((RATE as u32 * 2).to_le_bytes());
    b.extend(b"\x02\0\x10\0data");
    b.extend((d.len() as u32).to_le_bytes());
    b.extend(d);
    b
}
static CUES: AtomicU32 = AtomicU32::new(0);
/// How loud they are, of 100; 0: none.
pub fn cues(v: u32) {
    CUES.store(v, SeqCst);
}
/// Notes of a small music box: when (ms), how high (Hz), where it slides to, how long (ms), how loud, and its kind:
/// 0 round, 1 like a marimba, 2 a breath, 3 as from an old game.
type Tone = (f32, f32, f32, f32, f32, u8);
fn tones(c: Cue) -> &'static [Tone] {
    match c {
        Cue::Tick => &[(0., 1568., 1568., 26., 0.16, 1)],
        Cue::Press => &[(0., 784., 620., 42., 0.34, 1), (0., 2400., 1800., 9., 0.12, 2)],
        Cue::Open => &[(0., 523., 523., 110., 0.30, 1), (48., 659., 659., 110., 0.30, 1), (96., 988., 988., 190., 0.32, 1)],
        Cue::Close => &[(0., 784., 784., 90., 0.28, 1), (52., 523., 494., 150., 0.28, 1)],
        Cue::Hide => &[(0., 880., 260., 170., 0.24, 0), (0., 1800., 500., 150., 0.07, 2)],
        Cue::Show => &[(0., 300., 920., 150., 0.24, 0), (0., 500., 1900., 140., 0.06, 2)],
        Cue::Panel => &[(0., 659., 659., 60., 0.22, 1), (34., 880., 880., 110., 0.22, 1)],
        Cue::Away => &[(0., 740., 587., 70., 0.18, 1)],
        Cue::On => &[(0., 659., 659., 50., 0.24, 3), (45., 1047., 1047., 90., 0.24, 3)],
        Cue::Off => &[(0., 880., 880., 50., 0.22, 3), (45., 587., 587., 90., 0.22, 3)],
        Cue::Lift => &[(0., 420., 760., 80., 0.26, 0)],
        Cue::Drop => &[(0., 520., 180., 90., 0.40, 0), (0., 1200., 600., 20., 0.14, 2), (70., 784., 784., 90., 0.18, 1)],
        Cue::Note => &[(0., 1047., 1047., 120., 0.24, 1), (70., 1319., 1319., 190., 0.24, 1)],
        Cue::Bell => &[(0., 1319., 1319., 260., 0.34, 1), (150., 1568., 1568., 260., 0.34, 1), (300., 1319., 1319., 260., 0.34, 1), (450., 2093., 2093., 420., 0.34, 1)],
        Cue::Slide => &[(0., 900., 2600., 170., 0.10, 2), (20., 440., 560., 110., 0.12, 0)],
        Cue::Paper => &[(0., 3200., 1400., 120., 0.22, 2), (60., 2600., 900., 130., 0.20, 2)],
        Cue::Sent => &[(0., 520., 1180., 90., 0.24, 0), (30., 900., 2800., 90., 0.08, 2), (80., 1568., 1568., 90., 0.16, 1)],
        Cue::Came => &[(0., 1175., 1175., 70., 0.26, 1), (62., 880., 880., 60., 0.20, 1), (118., 1319., 1319., 130., 0.26, 1)],
        Cue::Pop => &[(0., 380., 920., 55., 0.24, 0), (8., 1900., 1500., 18., 0.08, 2)],
        Cue::Copy => &[(0., 1319., 1319., 34., 0.20, 3), (52., 1760., 1760., 60., 0.20, 3)],
        Cue::Wrong => &[(0., 330., 330., 90., 0.24, 3), (110., 247., 247., 160., 0.24, 3)],
    }
}
fn sing(c: Cue) -> Vec<i16> {
    let all = tones(c);
    let end = all.iter().map(|t| t.0 + t.3).fold(0., f32::max) + 30.;
    let n = (end / 1000. * RATE as f32) as usize;
    let mut v = vec![0f32; n];
    for &(at, from, to, long, loud, kind) in all {
        let (a, l) = ((at / 1000. * RATE as f32) as usize, long / 1000. * RATE as f32);
        let (mut turn, mut low, mut seed) = (0f32, 0f32, 0x2545_F491u32);
        // it rings out a little longer than it is held
        for i in 0..((l * 1.25) as usize).min(n - a) {
            let t = i as f32 / l;
            let hz = from * (to / from).powf(t.min(1.));
            turn = (turn + hz / RATE as f32).fract();
            let w = (turn * std::f32::consts::TAU).sin();
            let s = match kind {
                1 => w + 0.28 * (turn * 4. * std::f32::consts::TAU).sin() * (-t * 9.).exp(),
                2 => {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    low += (seed as f32 / u32::MAX as f32 * 2. - 1. - low) * (hz / 7000.).min(1.);
                    low * 1.8
                }
                3 => (if turn < 0.5 { 0.42 } else { -0.42 }) + 0.3 * w,
                _ => w,
            };
            let shape = (i as f32 / 110.).min(1.) * if kind == 2 { (1. - t).max(0.) } else { (-t * 3.6).exp() } * ((1.25 - t) * 6.).clamp(0., 1.);
            v[a + i] += s * shape * loud;
        }
    }
    v.iter().flat_map(|s| [(s.clamp(-1., 1.) * 15_000.) as i16; 2]).collect()
}
/// One of the small sounds, if they are wanted. Never more than a few at once.
pub fn cue(c: Cue) {
    static MADE: OnceLock<Mutex<std::collections::HashMap<u8, Vec<i16>>>> = OnceLock::new();
    static LAST: Mutex<Option<(Cue, Instant)>> = Mutex::new(None);
    let v = CUES.load(SeqCst);
    if v == 0 {
        return;
    }
    let Ok(mut l) = LAST.lock() else { return };
    let gap = if c == Cue::Tick { 45 } else { 25 };
    if l.is_some_and(|l| l.1.elapsed().as_millis() < gap) {
        return;
    }
    *l = Some((c, Instant::now()));
    drop(l);
    // whoever sits elsewhere has them there already, and only needs to know which: so they come at once
    if let Ok(mut far) = FAR.lock() {
        if !far.is_empty() {
            let loud = mixer().volume.load(SeqCst);
            far.retain(|t| t.try_send((c as u8, v * loud * loud / 10_000)).is_ok());
            if !far.is_empty() {
                return;
            }
        }
    }
    // where nobody would hear it, nothing is put in line
    let m = mixer();
    let Ok(mut all) = m.all.lock() else { return };
    if all.len() > 12 {
        return;
    }
    let Ok(mut made) = MADE.get_or_init(Default::default).lock() else { return };
    let ring = made.entry(c as u8).or_insert_with(|| sing(c)).iter().copied().collect();
    all.push(Arc::new(Source {
        ring: Mutex::new(ring), room: Condvar::new(), volume: AtomicU32::new(v), paused: AtomicBool::new(false), fed: AtomicBool::new(true), gone: AtomicBool::new(false), taken: AtomicU64::new(0), small: true,
    }));
    drop(all);
    m.wake.notify_all();
}

struct Mixer {
    all: Mutex<Vec<Arc<Source>>>,
    wake: Condvar,
    /// of 100, for everything
    volume: AtomicU32,
    /// the newest of what is heard, both channels as one, for the dancing bars
    tap: Mutex<Vec<f32>>,
    loud: AtomicU32,
    /// those who listen from elsewhere
    ears: Mutex<Vec<mpsc::SyncSender<Arc<Vec<u8>>>>>,
    count: AtomicU32,
    encoder: Mutex<Option<mpsc::SyncSender<Vec<i16>>>>,
    /// those who get it as it is, unpacked: nearer, for a browser on a computer
    raw: Mutex<Vec<mpsc::SyncSender<Arc<Vec<u8>>>>>,
    raws: AtomicU32,
    lag: AtomicU64,
    speaker: AtomicBool,
}
fn mixer() -> &'static Mixer {
    static M: OnceLock<Mixer> = OnceLock::new();
    static ON: OnceLock<()> = OnceLock::new();
    let m = M.get_or_init(|| Mixer {
        all: Default::default(), wake: Condvar::new(), volume: AtomicU32::new(80), tap: Default::default(), loud: AtomicU32::new(0), ears: Default::default(), count: AtomicU32::new(0), encoder: Default::default(), raw: Default::default(), raws: AtomicU32::new(0), lag: AtomicU64::new(1500), speaker: AtomicBool::new(false),
    });
    ON.get_or_init(|| _ = std::thread::spawn(mix));
    m
}
pub fn volume(v: i64) {
    mixer().volume.store(v.clamp(0, 100) as u32, SeqCst);
}
/// How many listen from elsewhere, and whether this machine's own speakers play.
pub fn ears() -> (u32, bool) {
    (mixer().count.load(SeqCst) + mixer().raws.load(SeqCst), mixer().speaker.load(SeqCst))
}
/// So long after it left here sound is heard, in ms.
pub fn lag() -> u64 {
    if ears().0 > 0 { mixer().lag.load(SeqCst) } else if cfg!(target_os = "macos") { 45 } else { 120 }
}
/// A hand moves: what it touches may sound in a moment, so the loudspeaker of a Mac is made ready. Waking it takes a while.
pub fn warm() {
    if cfg!(target_os = "macos") && CUES.load(SeqCst) > 0 && !WARM.swap(true, SeqCst) && ears() == (0, false) {
        // with the lock, or the word could be lost
        let _all = mixer().all.lock();
        mixer().wake.notify_all();
    }
}
static WARM: AtomicBool = AtomicBool::new(false);
/// Is anything heard at this moment?
pub fn loud() -> bool {
    mixer().loud.load(SeqCst) > 200
}

fn mix() {
    let m = mixer();
    let mut speaker: Option<(mpsc::SyncSender<Vec<i16>>, Instant)> = None;
    let mut tried: Option<Instant> = None;
    let mut due = Instant::now();
    let mut still = 0u32;
    loop {
        let (list, listened) = {
            let Ok(mut all) = m.all.lock() else { return };
            loop {
                all.retain(|s| !s.gone.load(SeqCst) && !(s.small && s.ring.lock().is_ok_and(|r| r.is_empty())));
                let any = all.iter().any(|s| !s.paused.load(SeqCst) && s.ring.lock().is_ok_and(|r| !r.is_empty() || !s.fed.load(SeqCst)));
                let listened = m.count.load(SeqCst) + m.raws.load(SeqCst) > 0;
                let warm = WARM.swap(false, SeqCst);
                if let Some(s) = speaker.as_mut().filter(|_| warm) {
                    s.1 = Instant::now();
                }
                if any || listened || warm && speaker.is_none() && tried.is_none_or(|t| t.elapsed().as_secs() > 30) {
                    break (all.clone(), listened);
                }
                m.loud.store(0, SeqCst);
                if speaker.as_ref().is_some_and(|s| s.1.elapsed().as_secs() > if cfg!(target_os = "macos") { 40 } else { 120 }) {
                    speaker = None;
                    m.speaker.store(false, SeqCst);
                }
                let t = Duration::from_millis(if speaker.is_some() { 10_000 } else { 60_000 });
                all = match m.wake.wait_timeout(all, t) {
                    Ok(a) => a.0,
                    Err(_) => return,
                };
                // two pieces at once: so the second is there in time without the first having to wait
                due = Instant::now() - Duration::from_millis(20);
            }
        };
        let now = Instant::now();
        if due > now {
            std::thread::sleep(due - now);
        } else if now - due > Duration::from_millis(300) {
            due = now; // the machine has slept
        }
        due += Duration::from_micros(20_000);
        let mut sum = [0i32; TURN * 2];
        for s in &list {
            if s.paused.load(SeqCst) {
                continue;
            }
            let Ok(mut r) = s.ring.lock() else { continue };
            let n = r.len().min(TURN * 2);
            let v = s.volume.load(SeqCst) as i32;
            for (to, a) in sum.iter_mut().zip(r.drain(..n)) {
                *to += a as i32 * v / 100;
            }
            s.taken.fetch_add(n as u64 / 2, SeqCst);
            drop(r);
            s.room.notify_one();
        }
        // as an ear has it: half of the way sounds half as loud
        let v = m.volume.load(SeqCst) as i64;
        let out: Vec<i16> = sum.iter().map(|a| (*a as i64 * v * v / 10_000).clamp(-32768, 32767) as i16).collect();
        m.loud.store(sum.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0), SeqCst);
        if let Ok(mut t) = m.tap.lock() {
            t.extend(sum.chunks_exact(2).map(|v| (v[0] + v[1]) as f32 / 65536.));
            let n = t.len().saturating_sub(2048);
            t.drain(..n);
        }
        if listened {
            if speaker.take().is_some() {
                m.speaker.store(false, SeqCst);
            }
            still = if m.loud.load(SeqCst) == 0 { still.saturating_add(1) } else { 0 };
            if m.raws.load(SeqCst) > 0 && (still < 25 || still % 250 == 0) {
                // silence is not sent, only a sign of life now and then
                let b: Arc<Vec<u8>> = Arc::new(out.iter().flat_map(|v| v.to_le_bytes()).collect());
                if let Ok(mut all) = m.raw.lock() {
                    all.retain(|t| !matches!(t.try_send(b.clone()), Err(mpsc::TrySendError::Disconnected(_))));
                    m.raws.store(all.len() as u32, SeqCst);
                }
            }
            if let Ok(e) = m.encoder.lock() {
                if let Some(e) = &*e {
                    let _ = e.try_send(out);
                }
            }
        } else {
            if speaker.is_none() && tried.is_none_or(|t| t.elapsed().as_secs() > 30) {
                tried = Some(Instant::now());
                speaker = speakers().map(|s| (s, Instant::now()));
                m.speaker.store(speaker.is_some(), SeqCst);
            }
            if let Some(s) = &mut speaker {
                s.1 = Instant::now();
                if matches!(s.0.try_send(out), Err(mpsc::TrySendError::Disconnected(_))) {
                    speaker = None;
                    m.speaker.store(false, SeqCst);
                }
            }
        }
    }
}
fn feed(mut child: Child, ahead: usize) -> Option<mpsc::SyncSender<Vec<i16>>> {
    let mut to = child.stdin.take()?;
    let (tx, rx) = mpsc::sync_channel::<Vec<i16>>(ahead);
    std::thread::spawn(move || {
        for v in rx {
            let b: Vec<u8> = v.iter().flat_map(|v| v.to_le_bytes()).collect();
            if to.write_all(&b).is_err() {
                break;
            }
        }
        drop(to);
        let _ = child.wait();
    });
    Some(tx)
}
/// The sink of this machine that is no stand-in, if it has one.
fn sink() -> Option<String> {
    let o = Command::new("pw-dump").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).ok()?;
    v.as_array()?.iter().find_map(|n| {
        let p = &n["info"]["props"];
        let name = p["node.name"].as_str()?;
        (p["media.class"] == "Audio/Sink" && !["paperdesk", "auto_null"].contains(&name)).then(|| name.to_string())
    })
}
fn speakers() -> Option<mpsc::SyncSender<Vec<i16>>> {
    if let Some(f) = std::env::var_os("PAPERDESK_SOUND_TO") {
        // for tests: into a file, or nowhere
        let c = Command::new("sh").args(["-c", "cat > \"$0\""]).arg(f).stdin(Stdio::piped()).spawn().ok()?;
        return feed(c, 50);
    }
    #[cfg(target_os = "macos")]
    if let Some(s) = crate::speaker::open() {
        return Some(s);
    }
    let mut c = if cfg!(target_os = "macos") {
        let mut c = Command::new("ffmpeg");
        c.args(["-nostdin", "-v", "quiet", "-f", "s16le", "-ar", "48000", "-ac", "2", "-i", "-", "-f", "audiotoolbox", "-"]);
        c
    } else {
        let mut c = Command::new("pw-play");
        c.args(["--target", &sink()?, "--raw", "--rate", "48000", "--channels", "2", "--format", "s16", "--latency", "60ms", "-"]);
        c
    };
    let child = c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()?;
    let to = feed(child, 12)?;
    let _ = to.try_send(vec![0; TURN * 2 * 4]); // a little ahead, so that nothing is ever missing
    Some(to)
}
/// How strong each of so many pitches is at this moment, 0 to 1, low ones first.
pub fn bars(n: usize) -> Vec<f32> {
    let m = mixer();
    let Some(t) = m.tap.lock().ok().filter(|t| t.len() >= 1024 && m.loud.load(SeqCst) > 0).map(|t| t[t.len() - 1024..].to_vec()) else { return vec![0.; n] };
    (0..n)
        .map(|i| {
            // one wave of each pitch is laid beside it
            let hz = 60. * (9000f32 / 60.).powf(i as f32 / (n.max(2) - 1) as f32);
            let k = 2. * (std::f32::consts::TAU * hz / RATE as f32).cos();
            let (mut a, mut b) = (0., 0.);
            for (j, v) in t.iter().enumerate() {
                let w = 0.5 - 0.5 * (std::f32::consts::TAU * j as f32 / 1024.).cos();
                (a, b) = (v * w + k * a - b, a);
            }
            let p = (a * a + b * b - k * a * b).max(0.).sqrt() / 256.;
            ((p.max(1e-5).log10() * 20. + 52.) / 48. + i as f32 / n as f32 * 0.14).clamp(0., 1.)
        })
        .collect()
}

// what other programs play --------------------------------------------------------------------------------------------
pub const BROWSER: u32 = 1;
pub const SPOTIFY: u32 = 2;
static HEAR: Mutex<Option<Voice>> = Mutex::new(None);
/// Programs started with this play into our own sink. Only on Linux, where there is such a thing.
pub fn ours() -> Option<(&'static str, &'static str)> {
    if cfg!(target_os = "macos") || kit::on_path("pw-record").is_none() {
        return None;
    }
    static MADE: OnceLock<bool> = OnceLock::new();
    let made = *MADE.get_or_init(|| {
        let there = |w: &str| Command::new("pw-cli").args(["ls", "Node"]).stderr(Stdio::null()).output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(w));
        there("\"paperdesk\"")
            || Command::new("pw-cli")
                .args(["create-node", "adapter", "{ factory.name=support.null-audio-sink node.name=paperdesk node.description=PaperDesk media.class=Audio/Sink object.linger=true audio.position=[FL FR] audio.rate=48000 priority.session=1 }"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
    });
    made.then_some(("PULSE_SINK", "paperdesk"))
}
/// Whether there are programs that play into it: then it is listened to. May take a moment, so not while drawing.
pub fn hear(who: u32, on: bool) {
    static WHO: AtomicU32 = AtomicU32::new(0);
    let Ok(mut h) = HEAR.lock() else { return };
    let all = if on { WHO.load(SeqCst) | who } else { WHO.load(SeqCst) & !who };
    WHO.store(all, SeqCst);
    let on = all != 0;
    if on == h.as_ref().is_some_and(|v| !v.s.ended()) {
        return;
    }
    tap(&mut h, on);
}
/// Something plays, and is to be heard: if nothing arrived for a while, it is listened to anew. Asked again and again.
pub fn mend() {
    static LAST: Mutex<Option<(u64, Instant)>> = Mutex::new(None);
    let (Ok(mut h), Ok(mut last)) = (HEAR.lock(), LAST.lock()) else { return };
    let Some(v) = h.as_ref() else { return };
    let now = v.s.taken.load(SeqCst);
    // what waits has arrived, whether anybody takes it or not
    let waits = v.s.ring.lock().is_ok_and(|r| !r.is_empty());
    match *last {
        Some((n, t)) if n == now && !waits || v.s.ended() => {
            if v.s.ended() || t.elapsed() > Duration::from_secs(3) {
                tap(&mut h, true);
                *last = None;
            }
        }
        _ => *last = Some((now, Instant::now())),
    }
}
fn tap(h: &mut Option<Voice>, on: bool) {
    *h = None;
    if on && ours().is_some() {
        let mut c = Command::new("pw-record");
        c.args(["--target", "paperdesk", "-P", "{ stream.capture.sink=true }", "--raw", "--rate", "48000", "--channels", "2", "--format", "s16", "--latency", "40ms", "-"]);
        *h = Voice::start(c, 0.15, || {});
    }
}

// for the one who sits elsewhere --------------------------------------------------------------------------------------
/// What the page shows, and what it may ask for.
#[derive(Clone, Default, PartialEq)]
pub struct Shown {
    pub title: String,
    pub by: String,
    pub plays: bool,
    pub cover: Option<PathBuf>,
    /// ground, text, top
    pub colors: [crate::theme::Rgb; 3],
}
static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);
pub fn show(s: Shown) {
    if let Ok(mut n) = SHOWN.lock() {
        if n.as_ref() != Some(&s) {
            *n = Some(s);
        }
    }
}
type Hands = Box<dyn Fn(&str) + Send + Sync>;
static HANDS: OnceLock<Hands> = OnceLock::new();
pub fn obey(f: impl Fn(&str) + Send + Sync + 'static) {
    let _ = HANDS.set(Box::new(f));
}
/// Where the guest sits, and the address it has come to: both from SSH.
static WAY: Mutex<Option<(IpAddr, IpAddr)>> = Mutex::new(None);
static DOOR: Mutex<Option<SocketAddr>> = Mutex::new(None);

fn address(t: &str) -> Option<IpAddr> {
    t.split('%').next()?.parse::<IpAddr>().ok().map(|a| a.to_canonical())
}
fn of(a: *const libc::sockaddr) -> Option<IpAddr> {
    unsafe {
        match a.as_ref()?.sa_family as i32 {
            libc::AF_INET => Some(IpAddr::from((*a.cast::<libc::sockaddr_in>()).sin_addr.s_addr.to_ne_bytes())),
            libc::AF_INET6 => Some(IpAddr::from((*a.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr)),
            _ => None,
        }
    }
}
/// The machine's own addresses: on which wire, and how much of them all in that net share.
fn mine() -> Vec<(String, IpAddr, Option<IpAddr>)> {
    let (mut v, mut list) = (vec![], std::ptr::null_mut());
    unsafe {
        if libc::getifaddrs(&mut list) != 0 {
            return v;
        }
        let mut at = list;
        while let Some(i) = at.as_ref() {
            if let Some(a) = of(i.ifa_addr) {
                v.push((std::ffi::CStr::from_ptr(i.ifa_name).to_string_lossy().into_owned(), a, of(i.ifa_netmask)));
            }
            at = i.ifa_next;
        }
        libc::freeifaddrs(list);
    }
    v
}
fn near(a: &IpAddr) -> bool {
    matches!(a, IpAddr::V6(a) if a.is_unicast_link_local())
}
/// A name like "pi.local" often leads to an address that no browser can open. The same wire has another one.
fn usual(me: IpAddr) -> IpAddr {
    if !near(&me) {
        return me;
    }
    let all = mine();
    // some systems write the number of the wire into it
    let same = |a: &IpAddr| matches!((a, &me), (IpAddr::V6(a), IpAddr::V6(m)) if near(&IpAddr::V6(*a)) && a.segments()[4..] == m.segments()[4..]);
    let wire = all.iter().find(|i| same(&i.1)).map(|i| &i.0);
    all.iter().find(|i| Some(&i.0) == wire && i.1.is_ipv4()).map_or(me, |i| i.1)
}
fn together(a: IpAddr, me: IpAddr) -> bool {
    let mask = mine().into_iter().find(|i| i.1 == me).and_then(|i| i.2);
    match (a, me, mask) {
        (IpAddr::V4(a), IpAddr::V4(b), Some(IpAddr::V4(m))) => m.to_bits() != 0 && a.to_bits() & m.to_bits() == b.to_bits() & m.to_bits(),
        _ => false,
    }
}
/// "client port server port", as SSH says it.
pub fn guest(way: &str) {
    let w: Vec<&str> = way.split(' ').collect();
    let way = if let [c, _, s, _] = w[..] { address(c).zip(address(s).map(usual)) } else { None };
    if let Ok(mut w) = WAY.lock() {
        *w = way;
    }
}
pub fn afar() -> bool {
    WAY.lock().is_ok_and(|w| w.is_some())
}
fn key() -> String {
    let at = crate::apps::home().join("sound-key");
    if let Some(k) = std::fs::read_to_string(&at).ok().filter(|k| k.len() == 20 && k.bytes().all(|b| b.is_ascii_alphanumeric())) {
        return k;
    }
    let mut b = [0u8; 20];
    let _ = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b));
    let k: String = b.iter().map(|b| b"abcdefghijkmnpqrstuvwxyz23456789"[(b % 32) as usize] as char).collect();
    use std::os::unix::fs::OpenOptionsExt;
    let _ = std::fs::create_dir_all(crate::apps::home());
    let _ = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(at).and_then(|mut f| f.write_all(k.as_bytes()));
    k
}
/// Opens the door, and says under which address. One that is open where it should be stays so.
pub fn open() -> Result<String, String> {
    let way = WAY.lock().ok().and_then(|w| *w);
    let me = way.map_or(IpAddr::from([127, 0, 0, 1]), |w| w.1);
    let key = key();
    let mut door = DOOR.lock().map_err(|_| "The sound has a fault")?;
    if door.is_none_or(|d| d.ip() != me) {
        // the old one is told to close by knocking at it
        if let Some(old) = door.take() {
            let _ = TcpStream::connect_timeout(&old, Duration::from_millis(300));
        }
        let l = (PORT..PORT + 8).find_map(|p| TcpListener::bind((me, p)).ok()).ok_or("There is no free door for the sound")?;
        let at = l.local_addr().map_err(|e| e.to_string())?;
        *door = Some(at);
        let k = key.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                if DOOR.lock().is_ok_and(|d| *d != Some(at)) {
                    return;
                }
                let guest = WAY.lock().ok().and_then(|w| *w).map(|w| w.0);
                let from = s.peer_addr().map(|a| a.ip().to_canonical());
                // who came by name is known by another address here: then the net and the key have to do
                if !from.is_ok_and(|f| Some(f) == guest || f.is_loopback() || guest.is_some_and(|g| near(&g)) && together(f, at.ip())) {
                    continue;
                }
                let k = k.clone();
                std::thread::spawn(move || serve(s, &k));
            }
        });
    }
    Ok(format!("http://{}/{key}/", door.unwrap()))
}
fn answer(s: &mut TcpStream, kind: &str, b: &[u8]) {
    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n", b.len()).and_then(|_| s.write_all(b));
}
fn serve(mut s: TcpStream, key: &str) -> Option<()> {
    let _ = s.set_read_timeout(Some(Duration::from_secs(8)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(8)));
    let _ = s.set_nodelay(true);
    let mut r = BufReader::new(s.try_clone().ok()?.take(16_384));
    let mut first = String::new();
    r.read_line(&mut first).ok()?;
    loop {
        let mut l = String::new();
        if r.read_line(&mut l).ok()? < 3 {
            break;
        }
    }
    let path = first.split(' ').nth(1)?;
    let Some(rest) = path.strip_prefix(&format!("/{key}/")) else {
        let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    };
    let (what, ask) = rest.split_once('?').unwrap_or((rest, ""));
    let n = SHOWN.lock().ok()?.clone().unwrap_or_default();
    match what {
        "" => answer(&mut s, "text/html; charset=utf-8", include_str!("sound.html").as_bytes()),
        "now" => {
            let c = n.colors.map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]));
            let id = n.cover.as_ref().map(|c| kit::name_of(&c.to_string_lossy()));
            let b: Vec<u8> = bars(16).iter().map(|v| (v * 15.) as u8).collect();
            answer(&mut s, "application/json", serde_json::json!({"title": n.title, "by": n.by, "plays": n.plays, "loud": loud(), "late": mixer().lag.load(SeqCst), "cover": id, "colors": c, "bars": b}).to_string().as_bytes());
        }
        "cover" => answer(&mut s, "image/png", &std::fs::read(n.cover?).ok()?),
        "do" => {
            if ["next", "previous", "toggle", "play", "pause"].contains(&ask) {
                HANDS.get()?(ask);
            }
            answer(&mut s, "text/plain", b"ok");
        }
        "late" => {
            if let Ok(ms) = ask.parse::<u64>() {
                mixer().lag.store(ms.clamp(50, 8000), SeqCst);
            }
            answer(&mut s, "text/plain", b"ok");
        }
        "cue" => answer(&mut s, "audio/wav", &wave(*ALL.get(ask.parse::<usize>().ok()?)?)),
        "cues" => {
            let (tx, rx) = mpsc::sync_channel(32);
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n: here\n\n").ok()?;
            FAR.lock().ok()?.push(tx);
            loop {
                // now and then a word, to notice when nobody is there any more
                let t = match rx.recv_timeout(Duration::from_secs(5)) {
                    Ok((c, v)) => format!("data: {c} {v}\n\n"),
                    Err(mpsc::RecvTimeoutError::Timeout) => ": still\n\n".into(),
                    Err(_) => return None,
                };
                s.write_all(t.as_bytes()).ok()?;
            }
        }
        "sound.mp3" => listen(s),
        "sound.pcm" => {
            let m = mixer();
            let (tx, rx) = mpsc::sync_channel(40);
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n").ok()?;
            {
                let mut all = m.raw.lock().ok()?;
                all.push(tx);
                m.raws.store(all.len() as u32, SeqCst);
            }
            m.wake.notify_all();
            while let Ok(b) = rx.recv_timeout(Duration::from_secs(12)) {
                if s.write_all(&b).is_err() {
                    break;
                }
            }
        }
        _ => {}
    }
    None
}
/// One more pair of ears; while there is one, the encoder runs.
fn listen(mut s: TcpStream) {
    let m = mixer();
    let (tx, rx) = mpsc::sync_channel::<Arc<Vec<u8>>>(64);
    {
        let Ok(mut e) = m.encoder.lock() else { return };
        if e.is_none() {
            *e = encoder();
        }
        if e.is_none() {
            return;
        }
        if let Ok(mut all) = m.ears.lock() {
            all.push(tx);
            m.count.store(all.len() as u32, SeqCst);
        }
    }
    m.wake.notify_all();
    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nCache-Control: no-store\r\nAccept-Ranges: none\r\nConnection: close\r\n\r\n");
    while let Ok(b) = rx.recv_timeout(Duration::from_secs(10)) {
        if s.write_all(&b).is_err() {
            break;
        }
    }
    drop(rx);
}
fn encoder() -> Option<mpsc::SyncSender<Vec<i16>>> {
    let mut c = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "quiet", "-probesize", "32", "-analyzeduration", "0", "-f", "s16le", "-ar", "48000", "-ac", "2", "-i", "-"])
        .args(["-c:a", "libmp3lame", "-b:a", "160k", "-reservoir", "0", "-write_xing", "0", "-id3v2_version", "0", "-flush_packets", "1", "-f", "mp3", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut from = c.stdout.take()?;
    std::thread::spawn(move || {
        let m = mixer();
        let mut b = [0u8; 4096];
        while let Ok(n @ 1..) = from.read(&mut b) {
            let part = Arc::new(b[..n].to_vec());
            let Ok(mut e) = m.encoder.lock() else { return };
            let Ok(mut all) = m.ears.lock() else { return };
            // one that does not keep up is let go, and comes again by itself
            all.retain(|t| t.try_send(part.clone()).is_ok());
            m.count.store(all.len() as u32, SeqCst);
            if all.is_empty() {
                *e = None;
                return;
            }
        }
        if let (Ok(mut e), Ok(mut all)) = (m.encoder.lock(), m.ears.lock()) {
            (*e, *all) = (None, vec![]);
            m.count.store(0, SeqCst);
        }
    });
    feed(c, 50)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_way_through_ssh() {
        guest("fe80::1%en0 5 ::ffff:10.0.0.2 22");
        assert!(afar());
        assert_eq!(WAY.lock().unwrap().unwrap().1, IpAddr::from([10, 0, 0, 2]));
        guest("");
        assert!(!afar());
        // whichever wire has both kinds of address leads to the usual one
        let all = mine();
        for (wire, a, _) in all.iter().filter(|i| near(&i.1)) {
            if all.iter().any(|i| &i.0 == wire && i.1.is_ipv4()) {
                assert!(usual(*a).is_ipv4());
            }
        }
        assert!(together([127, 0, 0, 1].into(), [127, 0, 0, 1].into()));
        assert!(!together([10, 1, 2, 3].into(), [127, 0, 0, 1].into()));
    }
    #[test]
    fn stretched() {
        let (mut s, mut n, mut worst) = (Stretch::new(44_100), 0, 0f32);
        for i in 0..44_100 {
            let v = ((i as f32 / 44_100. * 440. * std::f32::consts::TAU).sin() * 10_000.) as i16;
            s.next([v, -v], |[a, b]| {
                let want = (((n as f32 / 48_000.) - 2. / 44_100.) * 440. * std::f32::consts::TAU).sin() * 10_000.;
                if n > 20 {
                    worst = worst.max((a as f32 - want).abs()).max((b as f32 + want).abs());
                }
                n += 1;
            });
        }
        assert!((47_990..48_010).contains(&n) && worst < 60., "{n} {worst}");
    }
    #[test]
    fn small_sounds() {
        for c in ALL {
            let v = sing(c);
            let loud = v.iter().map(|v| v.unsigned_abs()).max().unwrap();
            assert!((600..32_000).contains(&loud) && v.len() < RATE as usize * 3, "{c:?} {loud}");
            // it ends in silence, without a crack
            assert!(v[v.len() - 200..].iter().all(|v| v.abs() < 400), "{c:?}");
            assert_eq!(ALL[c as usize], c);
        }
        assert_eq!(wave(Cue::Tick).len() % 2, 0);
    }
}
