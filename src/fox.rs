//! Firefox behind the web windows. Firefox speaks another debugging language (WebDriver BiDi,
//! over a socket that only this machine reaches) and sends no pictures by itself. What is here stands between the two: it
//! takes what `web.rs` says to Chromium, says it to Firefox, asks for the pictures, and answers as Chromium would.

use crate::config;
use crate::stage::{Area, Stage};
use crate::web::{picture, Dye, Ev, ADS};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    io::{BufRead, BufReader, Error, Read, Write},
    net::TcpStream,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

type Heard = Arc<dyn Fn(Ev) -> bool + Send + Sync>;

pub fn is(program: &Path) -> bool {
    let n = program.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    n.contains("fox") || n.contains("wolf")
}
/// Firefox as a program of the Mac, also where Nix puts it.
pub fn apps() -> Vec<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let mut all = vec![];
    for dir in [PathBuf::from("/Applications"), home.join("Applications"), home.join("Applications/Home Manager Apps"), "/Applications/Nix Apps".into()] {
        let Ok(d) = std::fs::read_dir(dir) else { continue };
        let mut names: Vec<PathBuf> = d.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Firefox"))).collect();
        names.sort();
        all.extend(names.iter().flat_map(|p| ["firefox", "firefox-esr"].map(|n| p.join("Contents/MacOS").join(n))));
    }
    all
}

/// A picture made larger or smaller, smoothly.
fn fitted(v: &[u8], (w, h): (i32, i32), (tw, th): (i32, i32)) -> Vec<u8> {
    let mut to = Vec::with_capacity((tw * th * 3) as usize);
    let along = |i: i32, a: i32, b: i32| {
        let p = ((i as f32 + 0.5) * a as f32 / b as f32 - 0.5).clamp(0., (a - 1) as f32);
        let k = p as usize;
        (k, (k + 1).min(a as usize - 1), (p.fract() * 256.) as u32)
    };
    let xs: Vec<_> = (0..tw).map(|x| along(x, w, tw)).collect();
    for y in 0..th {
        let (a, b, f) = along(y, h, th);
        for (l, r, g) in &xs {
            for c in 0..3 {
                let p = |x: usize, y: usize| v[(y * w as usize + x) * 3 + c] as u32;
                let top = p(*l, a) * (256 - g) + p(*r, a) * g;
                let low = p(*l, b) * (256 - g) + p(*r, b) * g;
                to.push(((top * (256 - f) + low * f) >> 16) as u8);
            }
        }
    }
    to
}
/// A light page becomes a dark one; its photos stay as they are. The page says in its first line of points that it
/// wants this, and where its photos are (see `MARK`): so both always belong to the same picture.
fn turned(v: &mut [u8], (w, h): (i32, i32), dye: &Dye, app: bool, last: &mut Vec<u32>) {
    let (wide, row) = (w as usize, w as usize * 3);
    if h < 4 || wide < 8 {
        return;
    }
    // 12 bits in every point, in the middle line of three
    let word = |i: usize| {
        let p = &v[row + i * 3..];
        let q = |v: u8| (v as u32 + 8) / 17;
        q(p[0]) << 8 | q(p[1]) << 4 | q(p[2])
    };
    let (kind, n) = (word(0), word(1) as usize);
    // a page that says nothing, as a film over all of the screen, is one without photos
    let mut all: Vec<u32> = vec![];
    if matches!(kind, 0xA5C | 0xA5D) && n <= 200 && 3 + n * 5 <= wide {
        all = (0..3 + n * 5).map(word).collect();
        if all[..2 + n * 5].iter().fold(0x5A3, |a, v| (a * 5 + v) & 0xFFF) != all[2 + n * 5] {
            all.clear();
        }
    }
    // caught while it was being written: then what it said before still holds
    let mut said = all.len();
    if matches!(kind, 0xA5C | 0xA5D) {
        if all.is_empty() {
            all.clone_from(last);
            said = all.len().max(3 + n.min(200) * 5).min(wide);
        } else {
            last.clone_from(&all);
        }
    }
    // one that is only coming, white or the light grey of an empty window, says nothing yet: it does not flash
    let spot = |x: usize, y: usize| <[u8; 3]>::try_from(&v[(y * wide + x) * 3..][..3]).unwrap_or_default();
    let (r, b) = (wide - 1, h as usize - 1);
    let first = spot(0, 0);
    let pale = |c: [u8; 3]| c.iter().all(|v| *v > 150) && c.iter().max().unwrap() - c.iter().min().unwrap() < 24;
    let blank = dye.dark && all.is_empty() && pale(first) && [(r, 0), (0, b), (r, b), (wide / 2, b / 2)].iter().all(|c| spot(c.0, c.1) == first);
    let turn = blank || kind == 0xA5C && !all.is_empty();
    let n = all.len().saturating_sub(3) / 5;
    let stay: Vec<[usize; 5]> = if all.is_empty() { vec![] } else { all[2..2 + n * 5].chunks_exact(5).map(|c| std::array::from_fn(|i| c[i] as usize)).collect() };
    // the page's own points come back from the line below
    let (top, low) = v.split_at_mut(row * 3);
    top.chunks_exact_mut(row).for_each(|l| l[..said * 3].copy_from_slice(&low[..said * 3]));
    let share = (h as usize).div_ceil(4);
    std::thread::scope(|s| {
        for (k, part) in v.chunks_mut(share * row).enumerate() {
            let stay = &stay;
            s.spawn(move || {
                let mut keep: Vec<(usize, usize, bool)> = vec![];
                for (j, line) in part.chunks_exact_mut(row).enumerate() {
                    let y = k * share + j;
                    keep.clear();
                    keep.extend(stay.iter().filter(|r| y >= r[1] && y < r[3]).map(|r| (r[0].min(wide), r[2].min(wide), r[4] == 1)));
                    keep.sort_unstable();
                    // what is no picture at all is turned; what is no photo takes the colours of the look
                    for photos in [false, true] {
                        if !turn && !photos {
                            continue;
                        }
                        let mut x = 0;
                        for (a, b) in keep.iter().filter(|k| k.2 || !photos).map(|k| (k.0, k.1)).chain([(wide, wide)]) {
                            if a > x {
                                let to = &mut line[x * 3..a * 3];
                                if photos { dye.on(to, app) } else { to.as_chunks_mut::<3>().0.iter_mut().for_each(|p| *p = dark(*p)) }
                            }
                            x = x.max(b);
                        }
                    }
                }
            });
        }
    });
}
/// Bright becomes dark, and a colour stays the colour it is.
fn dark([r, g, b]: [u8; 3]) -> [u8; 3] {
    let (r, g, b) = (r as i32, g as i32, b as i32);
    // the light of it is turned round, the distance of each from it stays
    let l = (r * 54 + g * 183 + b * 19) >> 8;
    let to = 238 - l * 220 / 255;
    [r, g, b].map(|v| (to + v - l).clamp(0, 255) as u8)
}
/// A computer like the Pi: few cores, and no one else who would draw for it.
pub fn small() -> bool {
    cfg!(target_os = "linux") && std::thread::available_parallelism().map_or(true, |n| n.get() <= 4)
}
/// What Firefox is told before it starts.
fn prefs(ads: bool, sound: bool, dark: Option<bool>, scale: Option<f32>) -> String {
    let mut p: Vec<(&str, Value)> = vec![
        ("remote.active-protocols", 1.into()),
        ("general.smoothScroll", false.into()),
        ("browser.shell.checkDefaultBrowser", false.into()),
        ("browser.startup.page", 0.into()),
        ("browser.startup.homepage_override.mstone", "ignore".into()),
        ("browser.aboutwelcome.enabled", false.into()),
        ("browser.sessionstore.resume_from_crash", false.into()),
        ("browser.tabs.warnOnClose", false.into()),
        ("datareporting.policy.dataSubmissionEnabled", false.into()),
        ("toolkit.telemetry.reportingpolicy.firstRun", false.into()),
        ("app.update.enabled", false.into()),
        ("media.volume_scale", if sound { "1.0" } else { "0.0" }.into()),
        // it would ask where to, and there is nobody to ask: nothing is written
        ("browser.download.useDownloadDir", false.into()),
        // 0 dark, 1 light, 2 as the system
        ("layout.css.prefers-color-scheme.content-override", dark.map_or(2, |d| if d { 0 } else { 1 }).into()),
        // what is behind a page that is only coming
        ("ui.systemUsesDarkTheme", dark.map_or(0, |d| d as i32).into()),
        ("privacy.trackingprotection.enabled", (!ads).into()),
        // on a screen of its own: as large as the terminal wants it, and nothing round the page
        // a page and where it is scrolled to come together
        ("layers.async-pan-zoom.enabled", scale.is_none().into()),
        ("layout.css.devPixelsPerPx", scale.map_or("-1.0".into(), |s| s.to_string()).into()),
        ("toolkit.legacyUserProfileCustomizations.stylesheets", scale.is_some().into()),
        ("browser.toolbars.bookmarks.visibility", "never".into()),
        // questions nobody would see: a page may keep what it needs, and its notes are ours to show
        ("permissions.default.persistent-storage", 1.into()),
        ("permissions.default.desktop-notification", 2.into()),
    ];
    if small() && scale.is_some() {
        // nobody gets to see more than that over a terminal, and it is half the work
        p.push(("layout.frame_rate", 30.into()));
    }
    if !ads {
        p.push(("network.dns.localDomains", ADS.map(|a| format!("{a},www.{a}")).join(",").into()));
    }
    p.iter().map(|(k, v)| format!("user_pref({}, {v});\n", json!(k))).collect()
}

/// Two Firefoxes never share a folder. One whose desktop has crashed is ended; beside a living one, another folder is used.
fn free(data: &Path) -> PathBuf {
    for i in 1..9 {
        let d = if i == 1 { data.to_path_buf() } else { data.with_file_name(format!("firefox-{i}")) };
        let Ok(pid) = std::fs::read_to_string(d.join("paperdesk.pid")) else { return d };
        let Ok(o) = Command::new("ps").args(["-ww", "-o", "ppid=,command=", "-p", pid.trim()]).output() else { return d };
        let o = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let ours = format!("--profile {}", d.display());
        if !o.ends_with(&ours) {
            return d;
        }
        if o.starts_with("1 ") {
            if let Ok(p) = pid.trim().parse::<i32>() {
                unsafe { libc::kill(p, libc::SIGKILL) };
                std::thread::sleep(Duration::from_millis(150));
            }
            return d;
        }
    }
    data.to_path_buf()
}

/// An ordinary Firefox with the same profile, for signing in where a steered one is refused: nothing steers it but the hand
/// and the keys of whoever sits there. On a screen of its own it is shown in a window of the desktop, with its address bar,
/// so that one sees where one is; without one (on a Mac) it simply opens. It speaks as the steered one does.
pub fn plain(program: PathBuf, data: PathBuf, url: String, room: (i32, i32), scale: f32, heard: Heard) -> mpsc::Sender<Vec<u8>> {
    let (to, from) = mpsc::channel::<Vec<u8>>();
    let before = crate::web::ending();
    let t = std::thread::spawn(move || {
        // the steered one first puts away what it knows
        before.into_iter().for_each(|t| _ = t.join());
        let mut stage = Stage::start(room);
        if !cfg!(target_os = "macos") && stage.is_none() {
            heard(Ev::Json(json!({"method": "Desk.tell", "params": {"text": "This needs Xvfb"}})));
            heard(Ev::Json(json!({"method": "Desk.done"})));
            return;
        }
        let _ = std::fs::create_dir_all(data.join("chrome"));
        let all = prefs(true, true, None, stage.is_some().then_some(scale)).lines().filter(|l| !l.contains("remote.active") && !l.contains("async-pan")).collect::<Vec<_>>().join("\n");
        let _ = std::fs::write(data.join("user.js"), all + "\n");
        let _ = std::fs::write(data.join("chrome/userChrome.css"), "#TabsToolbar,#sidebar-main,#sidebar-box,#PersonalToolbar{display:none!important}\n");
        let mut cmd = Command::new(&program);
        if let Some(s) = &stage {
            s.dress(&mut cmd);
            cmd.envs(crate::sound::ours());
        }
        cmd.args(["--no-remote", "--profile"]).arg(&data).arg(&url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        unsafe {
            cmd.pre_exec(|| {
                libc::setpgid(0, 0);
                Ok(())
            });
        }
        let Ok(mut child) = cmd.spawn() else {
            heard(Ev::Json(json!({"method": "Desk.done"})));
            return;
        };
        let (hurt, hurts) = mpsc::channel::<()>();
        if let Some(s) = &stage {
            s.watch(move |_| hurt.send(()).is_ok());
        }
        let mut lenses = Default::default();
        let (mut win, mut size, mut shown, mut dirty, mut buttons) = (None::<(u32, Area)>, (1, 1), 0u32, true, 0u8);
        let mut looked = Instant::now() - Duration::from_secs(1);
        let mut by = 1f32;
        'all: loop {
            let first = match from.recv_timeout(Duration::from_millis(if shown == 0 && stage.is_some() { 12 } else { 40 })) {
                Ok(v) => Some(v),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(_) => break,
            };
            for m in first.into_iter().chain(std::iter::from_fn(|| from.try_recv().ok())) {
                let v: Value = serde_json::from_slice(m.strip_suffix(&[0]).unwrap_or(&m)).unwrap_or_default();
                let (q, id) = (&v["params"], &v["id"]);
                match (v["method"].as_str().unwrap_or(""), &mut stage) {
                    ("Target.createTarget", _) => _ = heard(Ev::Json(json!({"id": id, "result": {"targetId": "plain"}}))),
                    ("Target.attachToTarget", _) => {
                        heard(Ev::Json(json!({"id": id, "result": {"sessionId": "plain"}})));
                        heard(Ev::Json(json!({"method": "Page.frameStoppedLoading", "sessionId": "plain", "params": {"frameId": "plain"}})));
                    }
                    ("Browser.close" | "Target.closeTarget", _) => break 'all,
                    ("Emulation.setDeviceMetricsOverride", _) => by = q["deviceScaleFactor"].as_f64().unwrap_or(1.) as f32,
                    ("Page.startScreencast", Some(s)) => {
                        size = (q["maxWidth"].as_i64().unwrap_or(1) as i32, q["maxHeight"].as_i64().unwrap_or(1) as i32);
                        win = win.and_then(|w| Some((w.0, s.place(w.0, size)?)));
                        (shown, dirty) = (0, true);
                    }
                    ("Page.screencastFrameAck", _) => shown = shown.saturating_sub(1),
                    ("Input.dispatchMouseEvent", Some(s)) => {
                        let Some((w, r)) = win else { continue };
                        let n = |k: &str, most: i32| ((q[k].as_f64().unwrap_or(0.) as f32 * by) as i32).clamp(0, most - 1);
                        let at = (r.0 + n("x", r.2), r.1 + n("y", r.3));
                        let b = match q["button"].as_str() { Some("middle") => 2, Some("right") => 3, _ => 1 };
                        match q["type"].as_str() {
                            Some("mousePressed") => {
                                s.front(w);
                                s.hand(at, Some((b, true)));
                                buttons = b;
                            }
                            Some("mouseReleased") => {
                                s.hand(at, Some((if buttons == 0 { b } else { buttons }, false)));
                                buttons = 0;
                            }
                            Some("mouseWheel") => {
                                let b = if q["deltaY"].as_f64().unwrap_or(0.) < 0. { 4 } else { 5 };
                                s.hand(at, Some((b, true)));
                                s.hand(at, Some((b, false)));
                            }
                            _ => s.hand(at, None),
                        }
                    }
                    ("Input.dispatchKeyEvent", Some(s)) if q["type"] != "keyUp" => {
                        let m = q["modifiers"].as_i64().unwrap_or(0);
                        if let Some(k) = q["key"].as_str().and_then(crate::stage::sym) {
                            s.key(k, [m & 8 != 0 && q["key"].as_str().is_some_and(|k| k.len() > 1), m & 6 != 0, m & 1 != 0]);
                        }
                    }
                    ("Input.insertText", Some(s)) => q["text"].as_str().unwrap_or("").chars().filter_map(|c| crate::stage::sym(&c.to_string())).for_each(|k| s.key(k, [false; 3])),
                    _ => {}
                }
            }
            if !matches!(child.try_wait(), Ok(None)) {
                break;
            }
            let Some(s) = &mut stage else { continue };
            if looked.elapsed() > Duration::from_millis(250) {
                looked = Instant::now();
                // the newest window is the one that is meant: a question to sign in often has its own
                let new = s.find(None);
                if new != win.map(|w| w.0) {
                    if let Some((w, _)) = win {
                        s.leave(w);
                    }
                    win = new.and_then(|w| Some((w, s.place(w, size)?)));
                    if let Some((w, _)) = win {
                        s.front(w);
                    }
                    dirty = true;
                }
            }
            dirty |= hurts.try_iter().count() > 0;
            if let (Some((_, r)), true, true) = (win, dirty, shown < 2 && size.0 > 40) {
                let v = s.glass.read(r);
                let v = if size == (r.2, r.3) { v } else { fitted(&v, (r.2, r.3), size) };
                (dirty, shown) = (false, shown + 1);
                if !heard(crate::web::plain(v, size, "plain", &mut lenses)) {
                    break;
                }
            }
        }
        if matches!(child.try_wait(), Ok(None)) {
            // asked kindly, it writes down who one is now
            unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
            for _ in 0..60 {
                if !matches!(child.try_wait(), Ok(None)) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = child.kill();
        } else {
            heard(Ev::Json(json!({"method": "Desk.done"})));
        }
        let _ = child.wait();
    });
    crate::web::wait_for(t);
    to
}
/// Starts it. What is sent into the first is heard as Chromium's language.
pub fn start(program: &Path, data: &Path, c: &config::Web, dark: Option<bool>, (room, scale): ((i32, i32), f32), dye: Arc<Mutex<Dye>>, heard: Heard) -> Result<(Child, mpsc::Sender<Vec<u8>>), Error> {
    let data = &free(data);
    std::fs::create_dir_all(data)?;
    let stage = Stage::start(room);
    std::fs::write(data.join("user.js"), prefs(c.ads, c.sound, dark, stage.is_some().then_some(scale)))?;
    if stage.is_some() {
        std::fs::create_dir_all(data.join("chrome"))?;
        std::fs::write(data.join("chrome/userChrome.css"), "#navigator-toolbox,#sidebar-main,#sidebar-box,#statuspanel{display:none!important} #tabbrowser-tabbox,#browser,.browserContainer,.browserStack{margin:0!important;padding:0!important;border:0!important;border-radius:0!important;outline:0!important}\n")?;
    }
    let mut cmd = Command::new(program);
    match &stage {
        Some(s) => s.dress(&mut cmd),
        None => _ = cmd.arg("--headless"),
    }
    cmd.args(["--no-remote", "--remote-debugging-port", "0", "--profile"])
        .arg(data)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if c.sound {
        cmd.envs(crate::sound::ours());
    }
    let small = stage.is_some();
    unsafe {
        cmd.pre_exec(move || {
            libc::setpgid(0, 0);
            // a page that comes takes all there is: the desktop and its hand go first
            if small {
                libc::setpriority(libc::PRIO_PROCESS, 0, 5);
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    let _ = std::fs::write(data.join("paperdesk.pid"), child.id().to_string());
    let err = child.stderr.take();
    let (to, said) = mpsc::channel::<Vec<u8>>();
    let more = Extensions { want: c.extensions.split([' ', ',']).filter(|e| !e.is_empty()).map(String::from).collect(), at: data.join("paperdesk-extensions.json") };
    std::thread::spawn(move || {
        let mut lines = BufReader::new(err.expect("asked for")).lines().map_while(Result::ok);
        let at = lines.find_map(|l| Some(l.split_once("listening on ws://")?.1.trim().to_string()));
        // what else it has to say is read and forgotten, or it would wait for a reader
        std::thread::spawn(move || lines.for_each(drop));
        if let Some(s) = at.and_then(|a| socket(&a).ok()) {
            talk(s, said, dye, &heard, more, stage.map(|s| (s, scale)));
        }
        heard(Ev::Gone);
    });
    Ok((child, to))
}

// the socket ----------------------------------------------------------------------------------------------------------
fn socket(at: &str) -> std::io::Result<TcpStream> {
    let mut s = TcpStream::connect(at)?;
    s.set_nodelay(true)?;
    write!(s, "GET /session HTTP/1.1\r\nHost: {at}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: cGFwZXJkZXNrLXdlYi0wMQ==\r\nSec-WebSocket-Version: 13\r\n\r\n")?;
    let (mut head, mut b) = (vec![], [0]);
    while !head.ends_with(b"\r\n\r\n") {
        s.read_exact(&mut b)?;
        head.push(b[0]);
    }
    if head.starts_with(b"HTTP/1.1 101") { Ok(s) } else { Err(Error::other("no socket")) }
}
fn frame(kind: u8, d: &[u8]) -> Vec<u8> {
    let mut f = vec![0x80 | kind];
    match d.len() {
        n @ ..126 => f.push(0x80 | n as u8),
        n @ ..65536 => {
            f.push(0x80 | 126);
            f.extend((n as u16).to_be_bytes());
        }
        n => {
            f.push(0x80 | 127);
            f.extend((n as u64).to_be_bytes());
        }
    }
    let mask = [0x5a, 0x1f, 0xc3, 0x77];
    f.extend(mask);
    f.extend(d.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    f
}
/// The next whole message: its kind and what is in it.
fn message(r: &mut impl Read) -> std::io::Result<(u8, Vec<u8>)> {
    let (mut kind, mut all) = (0, vec![]);
    loop {
        let mut h = [0; 2];
        r.read_exact(&mut h)?;
        let n = match h[1] & 127 {
            126 => {
                let mut b = [0; 2];
                r.read_exact(&mut b)?;
                u16::from_be_bytes(b) as u64
            }
            127 => {
                let mut b = [0; 8];
                r.read_exact(&mut b)?;
                u64::from_be_bytes(b)
            }
            n => n as u64,
        };
        if h[0] & 15 >= 8 {
            // a ping may come between two parts
            let mut d = vec![0; n as usize];
            r.read_exact(&mut d)?;
            return Ok((h[0] & 15, d));
        }
        if h[0] & 15 != 0 {
            kind = h[0] & 15;
        }
        if r.take(n).read_to_end(&mut all)? as u64 != n {
            return Err(Error::other("cut off"));
        }
        if h[0] & 128 != 0 {
            return Ok((kind, all));
        }
    }
}

struct Extensions {
    want: Vec<String>,
    at: PathBuf,
}
/// The files of an extension: one on this machine, a folder with some (as Nix has them), or by its name from Mozilla.
fn get(w: &str, data: &Path) -> Result<Vec<PathBuf>, String> {
    if w.contains('/') {
        let p = match w.strip_prefix("~/") {
            Some(r) => crate::files::home().join(r),
            None => PathBuf::from(w),
        };
        let (mut all, mut dirs) = (vec![], vec![p]);
        while let Some(p) = dirs.pop() {
            match std::fs::read_dir(&p) {
                Ok(d) if dirs.len() < 200 => dirs.extend(d.flatten().map(|e| e.path())),
                _ if p.extension().is_some_and(|e| e == "xpi") && p.is_file() => all.push(p),
                _ => {}
            }
        }
        return if all.is_empty() { Err("there is no .xpi file".into()) } else { Ok(all) };
    }
    if !w.chars().all(|c| c.is_alphanumeric() || "-_@.{}".contains(c)) {
        return Err("is not a name".into());
    }
    let to = data.join(format!("{w}.xpi"));
    let ok = Command::new("curl")
        .args(["-fsSL", "--proto", "=https", "--max-time", "90", "-o"])
        .arg(&to)
        .arg(format!("https://addons.mozilla.org/firefox/downloads/latest/{w}/latest.xpi"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if ok { Ok(vec![to]) } else { Err("not found at addons.mozilla.org".into()) }
}

// between the two -----------------------------------------------------------------------------------------------------
enum In {
    Chrome(Value),
    Fox(Value),
    Pong(Vec<u8>),
    /// something there has changed
    Hurt(Area),
    /// what was asked for, and the files it is; or why not
    Extension(String, Result<Vec<PathBuf>, String>),
    /// the desktop has gone, or Firefox
    End,
}
/// What an answer is for.
enum For {
    Nothing,
    Reply(i64),
    Made(i64),
    /// and whether it is a good one
    Shot(String, bool),
    Act(String),
    Title(String),
    /// how large the page is inside its window
    Size(String),
    Went(String),
    Script(String, bool),
    /// what was asked for, and what to call it
    Extension(String, String),
}
/// What the hand and the keys do; what comes faster than Firefox takes it is put together.
enum Act {
    Move(i32, i32),
    Wheel([i32; 4]),
    Other(Value),
}
struct Tab {
    size: (i32, i32),
    /// its window on the screen nobody sees, and where that lies
    win: Option<(u32, Area)>,
    /// how large its pictures are to be, and how much larger than usual it is drawn
    px: (i32, i32),
    scale: f32,
    /// when it is looked whether the window took its new size, how often that is done again, and whether it is pushed just now
    fit: Option<(Instant, u8, bool)>,
    hurt: bool,
    /// pictures are wanted
    on: bool,
    /// since when none are, and whether its window knows that
    off: Option<Instant>,
    rests: bool,
    /// a window of the desktop shows it
    ours: bool,
    asked: bool,
    /// so many pictures are on their way to the glass; while one is, the next is made
    shown: u8,
    /// so many more may be on their way while pictures wait for the sound
    more: u8,
    last: u64,
    due: Instant,
    /// until when something is likely to change
    lively: Instant,
    /// until when quick pictures are better than good ones
    quick: Instant,
    /// so many new ones came without a pause
    run: u32,
    busy: bool,
    /// a page is coming: until it is there the old one stays
    hold: Instant,
    acts: VecDeque<Act>,
    acting: bool,
    go: Option<i64>,
    opener: String,
    url: String,
    /// what it was called when that was last said, and when it is looked up again
    title: Option<(String, String)>,
    called: Instant,
    /// our own scripts in every page: the style, and the turning to dark
    scripts: [String; 2],
}
impl Tab {
    fn wants(&self) -> bool {
        self.on && !self.asked && self.shown < 2 + self.more && (self.win.is_none() || self.hurt)
    }
}

/// A picture on its way.
enum Shot {
    Packed(String, String, bool),
    /// lies there, and is to be so large
    There(Area, (i32, i32), String, Duration),
}

struct Between<'a> {
    s: TcpStream,
    ids: i64,
    asked: HashMap<i64, For>,
    tabs: HashMap<String, Tab>,
    /// windows that could not be opened yet, tried again then
    again: Option<(Instant, Vec<i64>)>,
    tries: u32,
    /// the extensions that are in, and what each is called inside Firefox
    has: HashMap<String, Vec<String>>,
    list: PathBuf,
    /// one after the other, so that none overtakes another
    shots: mpsc::Sender<Shot>,
    stage: Option<(Stage, f32)>,
    /// windows that are looked for there: the page, how it is called for that, what to answer, and until when
    seek: Vec<(String, String, i64, Instant)>,
    heard: &'a Heard,
    /// when a hand or a key last did something
    touched: Instant,
}

fn talk(s: TcpStream, said: mpsc::Receiver<Vec<u8>>, dye: Arc<Mutex<Dye>>, heard: &Heard, more: Extensions, stage: Option<(Stage, f32)>) {
    let (tx, rx) = mpsc::channel();
    let Ok(r) = s.try_clone() else { return };
    let (from, found) = (tx.clone(), tx.clone());
    std::thread::spawn(move || {
        let mut r = BufReader::with_capacity(1 << 18, r);
        loop {
            let m = match message(&mut r) {
                Ok((1, d)) => In::Fox(serde_json::from_slice(&d).unwrap_or_default()),
                Ok((9, d)) => In::Pong(d),
                Ok((8, _)) | Err(_) => In::End,
                Ok(_) => continue,
            };
            let end = matches!(m, In::End);
            if from.send(m).is_err() || end {
                return;
            }
        }
    });
    std::thread::spawn(move || {
        for mut l in said {
            l.pop();
            if tx.send(In::Chrome(serde_json::from_slice(&l).unwrap_or_default())).is_err() {
                return;
            }
        }
        let _ = tx.send(In::End);
    });
    let has: HashMap<String, Vec<String>> = std::fs::read(&more.at).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
    if let Some((s, _)) = &stage {
        let hurt = found.clone();
        s.watch(move |r| hurt.send(In::Hurt(r)).is_ok());
    }
    let glass = stage.as_ref().map(|s| s.0.glass.clone());
    let (shots, made) = mpsc::channel::<Shot>();
    let to = heard.clone();
    // what is seen waits here for what is heard; when a hand does something, nothing waits any longer
    let (line, next) = mpsc::channel::<(Instant, bool, Ev)>();
    std::thread::spawn(move || {
        let mut all: std::collections::VecDeque<(Instant, Ev)> = Default::default();
        loop {
            let got = match all.front() {
                Some((due, _)) => next.recv_timeout(due.saturating_duration_since(Instant::now())),
                None => next.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
            };
            match got {
                Ok((due, waits, e)) => {
                    all.push_back((due, e));
                    if !waits {
                        all.drain(..).for_each(|(_, e)| _ = to(e));
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if let Some((_, e)) = all.pop_front() {
                        to(e);
                    }
                }
                Err(_) => return,
            }
        }
    });
    std::thread::spawn(move || {
        let (mut lenses, mut marks) = (Default::default(), HashMap::<String, Vec<u32>>::new());
        for s in made {
            let wait = if let Shot::There(.., d) = &s { *d } else { Duration::ZERO };
            let due = Instant::now() + wait;
            let e = match s {
                Shot::Packed(data, tab, sharp) => picture(&data, &tab, 1, &dye, &mut lenses, sharp),
                Shot::There(r, size, tab, _) => glass.as_ref().and_then(|g| {
                    let t = Instant::now();
                    let mut v = g.read(r);
                    crate::pace::took("page: read", t);
                    let t = Instant::now();
                    let d = dye.lock().ok()?.clone();
                    turned(&mut v, (r.2, r.3), &d, d.apps.iter().any(|a| *a == tab), marks.entry(tab.clone()).or_default());
                    crate::pace::took("page: colour", t);
                    let v = if size == (r.2, r.3) { v } else { fitted(&v, (r.2, r.3), size) };
                    Some(crate::web::plain(v, size, &tab, &mut lenses))
                }),
            };
            if let Some(e) = e {
                let _ = line.send((due, !wait.is_zero(), e));
            }
        }
    });
    let mut b = Between { s, ids: 0, asked: HashMap::new(), tabs: HashMap::new(), again: None, tries: 0, has, list: more.at.clone(), shots, stage, seek: vec![], heard, touched: Instant::now() };
    b.say("session.new", json!({"capabilities": {"alwaysMatch": {"unhandledPromptBehavior": {"default": "ignore"}}}}), For::Nothing);
    let events = ["contextCreated", "contextDestroyed", "navigationStarted", "navigationFailed", "domContentLoaded", "load", "fragmentNavigated", "userPromptOpened"];
    b.say("session.subscribe", json!({"events": events.map(|e| format!("browsingContext.{e}")).into_iter().chain(["script.message".into()]).collect::<Vec<_>>()}), For::Nothing);
    // the newer ones one by one: an older Firefox refuses a list with a name it does not know
    for e in ["navigationAborted", "historyUpdated", "downloadWillBegin"] {
        b.say("session.subscribe", json!({"events": [format!("browsingContext.{e}")]}), For::Nothing);
    }
    // it would open a window to ask where to
    b.say("browser.setDownloadBehavior", json!({"downloadBehavior": {"type": "denied"}}), For::Nothing);
    // those that are no longer wanted first: another one may be a newer version of the same
    let old: Vec<String> = b.has.keys().filter(|k| !more.want.contains(k)).cloned().collect();
    let gone: Vec<String> = old.iter().filter_map(|k| b.has.remove(k)).flatten().collect();
    for id in gone {
        b.say("webExtension.uninstall", json!({"extension": id}), For::Nothing);
    }
    b.write();
    let new: Vec<String> = more.want.into_iter().filter(|w| !b.has.contains_key(w)).collect();
    std::thread::spawn(move || {
        for w in new {
            let files = get(&w, more.at.parent().unwrap_or(Path::new("/")));
            let _ = found.send(In::Extension(w, files));
        }
    });
    loop {
        let now = Instant::now();
        let due = b.tabs.values().filter(|t| t.wants()).map(|t| t.due.max(t.hold)).chain(b.again.iter().map(|a| a.0)).chain(b.seek.first().map(|_| now + Duration::from_millis(15))).chain(b.tabs.values().filter(|t| t.ours && !t.url.is_empty()).map(|t| t.called)).chain(b.tabs.values().filter_map(|t| t.fit.map(|f| f.0))).chain(b.tabs.values().filter_map(|t| t.off)).min();
        let m = match due {
            Some(d) => rx.recv_timeout(d.saturating_duration_since(now)),
            None => rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        match m {
            Ok(In::Chrome(v)) => b.chrome(&v),
            Ok(In::Fox(v)) => b.fox(v),
            Ok(In::Extension(w, Ok(files))) => {
                for f in files {
                    let name = f.file_stem().unwrap_or_default().to_string_lossy().split('@').next().unwrap_or("").to_string();
                    b.say("webExtension.install", json!({"extensionData": {"type": "archivePath", "path": f}, "moz:permanent": true}), For::Extension(w.clone(), name));
                }
            }
            Ok(In::Extension(w, Err(e))) => b.word(&format!("Extension {w}: {e}")),
            Ok(In::Hurt((x, y, w, h))) => {
                for t in b.tabs.values_mut() {
                    let Some((_, r)) = t.win else { continue };
                    if !t.hurt && x < r.0 + r.2 && y < r.1 + r.3 && x + w > r.0 && y + h > r.1 {
                        // what belongs to it comes right after
                        t.hurt = true;
                        t.due = t.due.max(Instant::now() + Duration::from_millis(3));
                    }
                }
            }
            Ok(In::Pong(d)) => _ = b.s.write_all(&frame(10, &d)),
            Ok(In::End) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        b.look();
    }
}

impl Between<'_> {
    fn say(&mut self, method: &str, params: Value, what: For) {
        self.ids += 1;
        self.asked.insert(self.ids, what);
        let _ = self.s.write_all(&frame(1, json!({"id": self.ids, "method": method, "params": params}).to_string().as_bytes()));
    }
    fn tell(&self, v: Value) {
        (self.heard)(Ev::Json(v));
    }
    fn word(&self, t: &str) {
        self.tell(json!({"method": "Desk.tell", "params": {"text": t}}));
    }
    fn write(&self) {
        let _ = std::fs::write(&self.list, json!(self.has).to_string());
    }
    fn run(&mut self, tab: &str, js: &str, what: For) {
        self.say("script.evaluate", json!({"expression": js, "target": {"context": tab}, "awaitPromise": false, "userActivation": true}), what);
    }
    /// A window that has just been opened, on the screen nobody sees.
    fn seek(&mut self) {
        let Some((stage, _)) = &mut self.stage else { return };
        let mut done = vec![];
        self.seek.retain(|(tab, name, id, until)| {
            let found = stage.find(Some(name));
            if found.is_none() && *until > Instant::now() {
                return true;
            }
            done.push((tab.clone(), *id, found));
            false
        });
        for (tab, id, found) in done {
            if let (Some(t), Some(w)) = (self.tabs.get_mut(&tab), found) {
                t.win = stage.place(w, (640, 480)).map(|r| (w, r));
            }
            (self.heard)(Ev::Json(json!({"id": id, "result": {"targetId": tab}})));
        }
    }
    /// Its window becomes as large as its pictures are to be.
    fn spread(&mut self, tab: &str) {
        let (Some((stage, by)), Some(t)) = (&mut self.stage, self.tabs.get_mut(tab)) else { return };
        let Some((w, _)) = t.win else { return };
        if std::mem::take(&mut t.rests) {
            stage.rest(w, false);
        }
        // drawn as large as it was when the browser began; if that is not right any more, the picture is made to fit
        let size = if (t.scale - *by).abs() < 0.02 { t.px } else { ((t.size.0 as f32 * *by) as i32, (t.size.1 as f32 * *by) as i32) };
        t.win = stage.place(w, size).map(|r| (w, r));
        t.hurt = true;
        t.fit = Some((Instant::now() + Duration::from_millis(500), 6, false));
    }
    /// Firefox sometimes misses a new size that comes soon after the one before; then it gets another one, and this again.
    fn fits(&mut self) {
        let now = Instant::now();
        let due: Vec<String> = self.tabs.iter().filter(|(_, t)| t.fit.is_some_and(|f| f.0 <= now)).map(|t| t.0.clone()).collect();
        for c in due {
            let (Some((stage, _)), Some(t)) = (&mut self.stage, self.tabs.get_mut(&c)) else { return };
            let (Some((_, n, pushed)), Some((w, r))) = (t.fit.take(), t.win) else { continue };
            if pushed {
                stage.place(w, (r.2, r.3));
                t.hurt = true;
                t.fit = (n > 0).then_some((now + Duration::from_millis(500), n, false));
            } else {
                self.run(&c, "[innerWidth*devicePixelRatio,innerHeight*devicePixelRatio].map(Math.round).join(' ')", For::Size(c.clone()));
                self.tabs.get_mut(&c).unwrap().fit = Some((now + Duration::from_secs(5), n, false));
            }
        }
    }
    /// Pictures that are due are asked for.
    fn look(&mut self) {
        if !self.seek.is_empty() {
            self.seek();
        }
        self.fits();
        let now = Instant::now();
        // one that is only given another size is back at once; what stays away draws no longer
        for t in self.tabs.values_mut().filter(|t| t.off.is_some_and(|o| o <= now)) {
            t.off = None;
            if let (Some((w, _)), Some((s, _))) = (t.win, &mut self.stage) {
                s.rest(w, true);
                // its place is for another one; it gets a new one when it comes back
                s.leave(w);
                (t.rests, t.fit) = (true, None);
            }
        }
        if self.again.as_ref().is_some_and(|a| a.0 <= now) {
            for id in self.again.take().unwrap().1 {
                self.say("browsingContext.create", json!({"type": "window"}), For::Made(id));
            }
        }
        let names: Vec<String> = self.tabs.iter().filter(|(_, t)| t.ours && !t.url.is_empty() && t.called <= now).map(|t| t.0.clone()).collect();
        for c in names {
            self.tabs.get_mut(&c).unwrap().called = now + NAMES;
            self.run(&c, "document.title", For::Title(c.clone()));
        }
        let due: Vec<String> = self.tabs.iter().filter(|(_, t)| t.wants() && t.due.max(t.hold) <= now).map(|t| t.0.clone()).collect();
        // films in a page: the sound takes its time on the way to where one sits, and to be picked up here
        let wait = if crate::sound::loud() && self.touched.elapsed().as_millis() > 1500 { Duration::from_millis((crate::sound::lag() + 120).min(1500)) } else { Duration::ZERO };
        for c in due {
            let t = self.tabs.get_mut(&c).unwrap();
            t.more = if wait.is_zero() { 0 } else { (wait.as_millis() / 30) as u8 + 1 };
            if let Some((_, r)) = t.win {
                t.hurt = false;
                t.shown += 1;
                t.due = now + Duration::from_millis(15);
                let _ = self.shots.send(Shot::There(r, t.px, c, wait));
                continue;
            }
            t.asked = true;
            let good = now >= t.quick && t.run < 3;
            self.say("browsingContext.captureScreenshot", json!({"context": c, "origin": "viewport", "format": if good { json!({"type": "image/png"}) } else { json!({"type": "image/jpeg", "quality": 0.55}) }}), For::Shot(c.clone(), good));
        }
    }
    /// A script for every page from now on, in place of the one before; and for the one that is there.
    fn script(&mut self, tab: &str, js: &str, turn: bool) {
        let Some(t) = self.tabs.get_mut(tab) else { return };
        let old = std::mem::take(&mut t.scripts[turn as usize]);
        if !old.is_empty() {
            self.say("script.removePreloadScript", json!({"script": old}), For::Nothing);
        }
        if !js.is_empty() {
            self.say("script.addPreloadScript", json!({"functionDeclaration": format!("(__said)=>{{const __say=t=>{{if(t)__said(t)}};{js}}}"), "contexts": [tab], "arguments": [{"type": "channel", "value": {"channel": "desk"}}]}), For::Script(tab.into(), turn));
        }
    }
    fn act(&mut self, tab: &str, a: Act) {
        let Some(t) = self.tabs.get_mut(tab) else { return };
        if !matches!(a, Act::Move(..)) {
            t.lively = Instant::now() + Duration::from_millis(1500);
            if matches!(a, Act::Wheel(_)) {
                t.quick = Instant::now() + Duration::from_millis(320);
            }
        }
        match (t.acts.back_mut(), a) {
            (Some(Act::Move(x, y)), Act::Move(to, down)) => (*x, *y) = (to, down),
            (Some(Act::Wheel(w)), Act::Wheel(n)) => *w = [n[0], n[1], w[2] + n[2], w[3] + n[3]],
            (_, a) => t.acts.push_back(a),
        }
        self.acts(tab);
    }
    fn acts(&mut self, tab: &str) {
        let Some(t) = self.tabs.get_mut(tab).filter(|t| !t.acting) else { return };
        let Some(a) = t.acts.pop_front() else { return };
        t.acting = true;
        let a = match a {
            Act::Move(x, y) => hand(json!([{"type": "pointerMove", "x": x, "y": y}])),
            Act::Wheel([x, y, dx, dy]) => json!([{"type": "wheel", "id": "wheel", "actions": [{"type": "scroll", "x": x, "y": y, "deltaX": dx, "deltaY": dy, "duration": 0}]}]),
            Act::Other(v) => v,
        };
        self.say("input.performActions", json!({"context": tab, "actions": a}), For::Act(tab.into()));
    }

    /// What is said to Chromium, said to Firefox.
    fn chrome(&mut self, v: &Value) {
        if v["method"].as_str().is_some_and(|m| m.starts_with("Input.")) {
            self.touched = Instant::now();
        }
        let (q, id) = (&v["params"], v["id"].as_i64().unwrap_or(0));
        let tab = v["sessionId"].as_str().unwrap_or("").to_string();
        let target = q["targetId"].as_str().unwrap_or("").to_string();
        match v["method"].as_str().unwrap_or("") {
            "Target.createTarget" => self.say("browsingContext.create", json!({"type": "window"}), For::Made(id)),
            "Target.attachToTarget" => self.tell(json!({"id": id, "result": {"sessionId": target}})),
            "Target.closeTarget" => {
                if let (Some((w, _)), Some((s, _))) = (self.tabs.remove(&target).and_then(|t| t.win), &mut self.stage) {
                    s.leave(w);
                }
                self.say("browsingContext.close", json!({"context": target}), For::Nothing);
            }
            "Browser.close" => self.say("browser.close", json!({}), For::Nothing),
            "Page.navigate" => {
                if let Some(t) = self.tabs.get_mut(&tab) {
                    t.go = Some(id);
                }
                self.say("browsingContext.navigate", json!({"context": tab, "url": q["url"], "wait": "none"}), For::Went(tab));
            }
            "Page.reload" => self.say("browsingContext.reload", json!({"context": tab, "wait": "none"}), For::Nothing),
            "Page.stopLoading" => self.run(&tab, "window.stop()", For::Nothing),
            "Page.handleJavaScriptDialog" => self.say("browsingContext.handleUserPrompt", json!({"context": tab, "accept": q["accept"]}), For::Nothing),
            "Emulation.setDeviceMetricsOverride" => {
                let n = |k: &str| q[k].as_i64().unwrap_or(1) as i32;
                if let Some(t) = self.tabs.get_mut(&tab) {
                    t.size = (n("width"), n("height"));
                    t.scale = q["deviceScaleFactor"].as_f64().unwrap_or(1.) as f32;
                    if t.win.is_some() {
                        return;
                    }
                }
                self.say(
                    "browsingContext.setViewport",
                    json!({"context": tab, "viewport": {"width": n("width"), "height": n("height")}, "devicePixelRatio": q["deviceScaleFactor"]}),
                    For::Nothing,
                );
            }
            "Page.startScreencast" => {
                if let Some(t) = self.tabs.get_mut(&tab) {
                    (t.on, t.shown, t.last, t.due, t.off) = (true, 0, 0, Instant::now(), None);
                    t.lively = Instant::now() + Duration::from_secs(1);
                    t.px = (q["maxWidth"].as_i64().unwrap_or(1) as i32, q["maxHeight"].as_i64().unwrap_or(1) as i32);
                }
                self.spread(&tab);
            }
            "Page.stopScreencast" => {
                if let Some(t) = self.tabs.get_mut(&tab) {
                    t.on = false;
                    t.off = Some(Instant::now() + Duration::from_millis(400));
                }
            }
            "Page.screencastFrameAck" => {
                if let Some(t) = self.tabs.get_mut(&tab) {
                    t.shown = t.shown.saturating_sub(1);
                }
            }
            "Emulation.setAutoDarkModeOverride" => {
                let on = q["enabled"] == true;
                if self.tabs.get(&tab).is_some_and(|t| t.win.is_some()) {
                    // on a screen of its own the colours are turned here, which costs the browser nothing
                    let mark = if q["photos"] == true { MARK.replace("TURNS", if on { "true" } else { "false" }) } else { String::new() };
                    self.run(&tab, BACK, For::Nothing);
                    self.script(&tab, &mark, true);
                    return self.run(&tab, &mark, For::Nothing);
                }
                self.script(&tab, if on { TURN } else { "" }, true);
                self.run(&tab, if on { TURN } else { BACK }, For::Nothing);
            }
            "Page.addScriptToEvaluateOnNewDocument" => self.script(&tab, q["source"].as_str().unwrap_or(""), false),
            "Runtime.evaluate" => self.run(&tab, q["expression"].as_str().unwrap_or(""), For::Reply(id)),
            "Input.insertText" => {
                let keys: Vec<Value> = q["text"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .map(|c| if c == '\n' { '\u{e007}' } else { c })
                    .flat_map(|c| ["keyDown", "keyUp"].map(|k| json!({"type": k, "value": c.to_string()})))
                    .collect();
                self.act(&tab, Act::Other(json!([{"type": "key", "id": "keys", "actions": keys}])));
            }
            "Input.dispatchKeyEvent" if q["type"] != "keyUp" => {
                if let Some(k) = key(q["key"].as_str().unwrap_or(""), q["modifiers"].as_i64().unwrap_or(0), cfg!(target_os = "macos")) {
                    self.act(&tab, Act::Other(json!([{"type": "key", "id": "keys", "actions": k}])));
                }
            }
            "Input.dispatchMouseEvent" => {
                let Some(t) = self.tabs.get(&tab) else { return };
                let n = |k: &str, most: i32| (q[k].as_f64().unwrap_or(0.) as i32).clamp(0, (most - 1).max(0));
                let (x, y) = (n("x", t.size.0), n("y", t.size.1));
                let button = ["left", "middle", "right"].iter().position(|b| q["button"] == *b).unwrap_or(0);
                let by = |k: &str| q[k].as_f64().unwrap_or(0.).round() as i32;
                if let (Some((w, _)), Some((s, _)), Some("mousePressed")) = (t.win, &mut self.stage, q["type"].as_str()) {
                    s.front(w);
                }
                let a = match q["type"].as_str() {
                    Some("mouseWheel") => Act::Wheel([x, y, by("deltaX"), by("deltaY")]),
                    Some("mousePressed") => Act::Other(hand(json!([{"type": "pointerMove", "x": x, "y": y}, {"type": "pointerDown", "button": button}]))),
                    Some("mouseReleased") => Act::Other(hand(json!([{"type": "pointerMove", "x": x, "y": y}, {"type": "pointerUp", "button": button}]))),
                    _ => Act::Move(x, y),
                };
                self.act(&tab, a);
            }
            _ => {}
        }
    }

    /// What Firefox says, told as Chromium would.
    fn fox(&mut self, v: Value) {
        if let Some(what) = v["id"].as_i64().and_then(|i| self.asked.remove(&i)) {
            return self.answer(what, v);
        }
        let q = &v["params"];
        let tab = q["context"].as_str().unwrap_or("").to_string();
        let kind = v["method"].as_str().unwrap_or("").trim_start_matches("browsingContext.");
        if kind == "script.message" {
            if let (Some(tab), Some(said)) = (q["source"]["context"].as_str(), q["data"]["value"].as_str()) {
                self.tell(json!({"method": "Runtime.bindingCalled", "sessionId": tab, "params": {"name": "__say", "payload": said}}));
            }
            return;
        }
        if kind == "contextCreated" {
            if q["parent"].is_null() {
                let opener = q["originalOpener"].as_str().unwrap_or("").to_string();
                let now = Instant::now();
                self.tabs.entry(tab).or_insert_with(|| Tab {
                    size: (1, 1), win: None, px: (1, 1), scale: 1., hurt: false, on: false, off: None, rests: false, ours: false, asked: false, shown: 0, more: 0, last: 0, due: now, lively: now, quick: now, run: 0, busy: false, hold: now,
                    acts: VecDeque::new(), acting: false, go: None, opener, url: String::new(), title: None, called: now + NAMES, fit: None, scripts: Default::default(),
                });
            }
            return;
        }
        // frames inside a page have a name of their own and are not asked about
        let Some(t) = self.tabs.get_mut(&tab) else { return };
        let url = q["url"].as_str().unwrap_or("").to_string();
        match kind {
            "contextDestroyed" => {
                if let (Some((w, _)), Some((s, _))) = (self.tabs.remove(&tab).and_then(|t| t.win), &mut self.stage) {
                    s.leave(w);
                }
            }
            // the greeting of a new extension would lie in front of the page that is open
            // (the first event of a tab may come before the news that there is one)
            "navigationStarted" | "domContentLoaded" if !t.ours && t.opener.is_empty() && ["http", "moz-extension"].iter().any(|s| url.starts_with(s)) => {
                self.tabs.remove(&tab);
                self.say("browsingContext.close", json!({"context": tab}), For::Nothing);
                let ours: Vec<String> = self.tabs.iter().filter(|t| t.1.ours).map(|t| t.0.clone()).collect();
                for c in ours {
                    self.say("browsingContext.activate", json!({"context": c}), For::Nothing);
                }
            }
            "navigationStarted" | "domContentLoaded" if !t.opener.is_empty() && url != "about:blank" => {
                let info = json!({"targetId": tab, "url": url, "type": "page", "openerId": t.opener});
                self.tell(json!({"method": "Target.targetInfoChanged", "params": {"targetInfo": info}}));
            }
            "navigationStarted" if url != "about:blank" => {
                t.busy = true;
                t.hold = Instant::now() + Duration::from_millis(if t.url.is_empty() { 8000 } else { 1500 });
                self.tell(json!({"method": "Page.frameStartedLoading", "sessionId": tab, "params": {"frameId": tab}}));
            }
            "navigationFailed" | "navigationAborted" | "load" => {
                t.busy = false;
                t.hold = Instant::now();
                t.lively = Instant::now() + Duration::from_secs(2);
                t.due = Instant::now();
                let go = t.go.take();
                if let Some(id) = go {
                    let e = if kind == "navigationFailed" { wrong(q["message"].as_str().unwrap_or("")) } else { String::new() };
                    self.tell(json!({"id": id, "result": {"errorText": e}}));
                }
                self.tell(json!({"method": "Page.frameStoppedLoading", "sessionId": tab, "params": {"frameId": tab}}));
                if kind == "load" {
                    self.name(&tab, url);
                }
            }
            "domContentLoaded" | "fragmentNavigated" | "historyUpdated" => self.name(&tab, url),
            "userPromptOpened" => self.tell(json!({"method": "Page.javascriptDialogOpening", "sessionId": tab, "params": {"type": q["type"], "message": q["message"]}})),
            "downloadWillBegin" => self.tell(json!({"method": "Page.downloadWillBegin", "params": {}})),
            _ => {}
        }
    }
    /// The page is somewhere: what is it called?
    fn name(&mut self, tab: &str, url: String) {
        if let Some(t) = self.tabs.get_mut(tab) {
            t.url = url;
            // the style is on a moment later
            t.hold = Instant::now() + Duration::from_millis(30);
            t.due = t.hold;
            t.lively = t.lively.max(Instant::now() + Duration::from_secs(1));
        }
        self.run(tab, "document.title", For::Title(tab.into()));
    }

    fn answer(&mut self, what: For, mut v: Value) {
        if let (For::Made(id), true, true) = (&what, v["type"] == "error", self.tries < 100) {
            // it has only just started, and is not ready for windows
            self.tries += 1;
            self.again.get_or_insert((Instant::now() + Duration::from_millis(80), vec![])).1.push(*id);
            return;
        }
        let r = &mut v["result"];
        match what {
            For::Nothing => {}
            For::Reply(id) => self.tell(json!({"id": id, "result": {"result": {"value": r["result"]["value"]}}})),
            For::Made(id) => {
                let Some(c) = r["context"].as_str().map(String::from) else { return };
                if let Some(t) = self.tabs.get_mut(&c) {
                    t.ours = true;
                }
                if self.stage.is_some() {
                    // which window is it? It gets a name by which it is found
                    let name = format!("paperdesk-{id}-");
                    self.run(&c, &format!("document.title='{name}'"), For::Nothing);
                    return self.seek.push((c, name, id, Instant::now() + Duration::from_secs(4)));
                }
                self.tell(json!({"id": id, "result": {"targetId": r["context"]}}));
            }
            For::Script(tab, turn) => {
                if let (Some(t), Some(s)) = (self.tabs.get_mut(&tab), r["script"].as_str()) {
                    t.scripts[turn as usize] = s.into();
                }
            }
            For::Extension(w, name) => match r["extension"].as_str() {
                Some(id) => {
                    self.has.entry(w.clone()).or_default().push(id.into());
                    self.write();
                    self.word(&format!("Extension {name} is in"));
                }
                None => {
                    let e: String = v["message"].as_str().unwrap_or("it was refused").chars().take(80).collect();
                    self.word(&format!("Extension {name}: {e}"));
                }
            },
            For::Title(tab) => {
                let title = r["result"]["value"].as_str().unwrap_or("").to_string();
                let Some(t) = self.tabs.get_mut(&tab).filter(|t| t.opener.is_empty()) else { return };
                let is = Some((t.url.clone(), title.clone()));
                if t.title == is {
                    return;
                }
                t.title = is;
                let info = json!({"targetId": tab, "url": t.url, "title": title, "type": "page"});
                self.tell(json!({"method": "Target.targetInfoChanged", "params": {"targetInfo": info}}));
            }
            For::Size(tab) => {
                let (Some((stage, _)), Some(t)) = (&mut self.stage, self.tabs.get_mut(&tab)) else { return };
                let (Some((_, n, false)), Some((w, r))) = (t.fit, t.win) else { return };
                t.fit = None;
                let Some(is) = v["result"]["result"]["value"].as_str().and_then(|s| s.split_once(' ')).and_then(|s| Some((s.0.parse::<i32>().ok()?, s.1.parse::<i32>().ok()?))) else {
                    // a page is just coming
                    t.fit = (n > 1).then_some((Instant::now() + Duration::from_millis(700), n - 1, false));
                    return;
                };
                if n > 0 && ((is.0 - r.2).abs() > 3 || (is.1 - r.3).abs() > 3) {
                    stage.place(w, (r.2 - 8, r.3 - 8));
                    t.fit = Some((Instant::now() + Duration::from_millis(90), n - 1, true));
                }
            }
            For::Went(tab) => {
                // an address it does not even try
                if v["type"] == "error" {
                    if let Some(id) = self.tabs.get_mut(&tab).and_then(|t| t.go.take()) {
                        let e = wrong(v["message"].as_str().unwrap_or(""));
                        self.tell(json!({"id": id, "result": {"errorText": e}}));
                        self.tell(json!({"method": "Page.frameStoppedLoading", "sessionId": tab, "params": {"frameId": tab}}));
                    }
                }
            }
            For::Act(tab) => {
                if let Some(t) = self.tabs.get_mut(&tab) {
                    t.acting = false;
                    t.due = t.due.min(Instant::now());
                }
                self.acts(&tab);
            }
            For::Shot(tab, good) => {
                let Some(t) = self.tabs.get_mut(&tab) else { return };
                t.asked = false;
                let now = Instant::now();
                let Value::String(data) = r["data"].take() else {
                    t.due = now + Duration::from_millis(300);
                    return;
                };
                let mut h = DefaultHasher::new();
                data.hash(&mut h);
                let h = h.finish() | 1;
                if h == t.last && !good {
                    // it has come to rest: once more, and better
                    t.run = 0;
                    t.due = now.max(t.quick);
                    return;
                }
                if h == t.last {
                    t.run = 0;
                    // nothing new: soon again while something may happen, seldom when it is quiet
                    t.due = now + Duration::from_millis(if now < t.lively { 40 } else if t.busy { 150 } else { 900 });
                    return;
                }
                (t.last, t.due) = (h, now);
                t.run += 1;
                if !good {
                    // a good one follows when it is quiet
                    t.lively = t.lively.max(now + Duration::from_millis(400));
                }
                t.shown += 1;
                if t.lively > now {
                    t.lively = t.lively.max(now + Duration::from_millis(400));
                }
                let _ = self.shots.send(Shot::Packed(data, tab, good));
            }
        }
    }
}

fn hand(a: Value) -> Value {
    json!([{"type": "pointer", "id": "hand", "parameters": {"pointerType": "mouse"}, "actions": a}])
}
/// A key, with those held beside it, pressed and let go.
fn key(name: &str, mods: i64, mac: bool) -> Option<Vec<Value>> {
    let code = match name {
        "Enter" => '\u{e007}',
        "Escape" => '\u{e00c}',
        "Tab" => '\u{e004}',
        "Backspace" => '\u{e003}',
        "ArrowUp" => '\u{e013}',
        "ArrowDown" => '\u{e015}',
        "ArrowLeft" => '\u{e012}',
        "ArrowRight" => '\u{e014}',
        "Home" => '\u{e011}',
        "End" => '\u{e010}',
        "PageUp" => '\u{e00e}',
        "PageDown" => '\u{e00f}',
        "Insert" => '\u{e016}',
        "Delete" => '\u{e017}',
        n if n.chars().count() == 1 => n.chars().next()?,
        n => char::from_u32(0xe030 + n.strip_prefix('F')?.parse::<u32>().ok()?)?,
    };
    let letter = name.chars().count() == 1;
    // all, cut, paste: on a Mac that is another key than elsewhere
    let ctrl = if mac { '\u{e03d}' } else { '\u{e009}' };
    let held: Vec<char> = [(1, '\u{e00a}'), (2, ctrl), (4, if mac { '\u{e03d}' } else { '\u{e009}' }), (8, '\u{e008}')]
        .iter()
        // a capital letter is one already
        .filter(|(m, _)| mods & m != 0 && !(*m == 8 && letter))
        .map(|x| x.1)
        .collect();
    let one = |k: &str, c: char| json!({"type": k, "value": c.to_string()});
    let mut all: Vec<Value> = held.iter().map(|c| one("keyDown", *c)).collect();
    all.extend([one("keyDown", code), one("keyUp", code)]);
    all.extend(held.iter().rev().map(|c| one("keyUp", *c)));
    Some(all)
}
/// Why a page did not open, in Chromium's words.
fn wrong(e: &str) -> String {
    let has = |w: &[&str]| w.iter().any(|w| e.contains(w));
    // without a word: another address was faster
    if e.trim().is_empty() || has(&["ABORTED"]) {
        "net::ERR_ABORTED".into()
    } else if has(&["UNKNOWN_HOST", "dnsNotFound"]) {
        "net::ERR_NAME_NOT_RESOLVED".into()
    } else if has(&["OFFLINE", "netOffline"]) {
        "net::ERR_INTERNET_DISCONNECTED".into()
    } else if has(&["REFUSED", "connectionFailure"]) {
        "net::ERR_CONNECTION_REFUSED".into()
    } else if has(&["TIMEOUT", "netTimeout"]) {
        "net::ERR_CONNECTION_TIMED_OUT".into()
    } else {
        let e = e.rsplit("NS_ERROR_").next().unwrap_or(e);
        format!("net::ERR_{}", e.chars().take(60).collect::<String>())
    }
}

/// Firefox makes no dark page of a light one. This turns its lightness round, and that of pictures back again.
/// A page may call itself something else at any time, and Firefox does not say so.
const NAMES: Duration = Duration::from_secs(4);
const TURN: &str = "(()=>{if(window.top!==window)return;const turn=()=>{const d=document.documentElement,b=document.body;if(!d||!b||window.__desk)return;\
const light=e=>{const c=(getComputedStyle(e).backgroundColor.match(/[\\d.]+/g)||[]).map(Number);return c.length<3||c[3]<.5?-1:c[0]*.3+c[1]*.59+c[2]*.11};\
let l=light(b);if(l<0)l=light(d);if(l<0)l=/dark/.test(getComputedStyle(d).colorScheme)&&matchMedia('(prefers-color-scheme:dark)').matches?20:255;\
if(l<140)return;const s=new CSSStyleSheet();s.replaceSync('html{filter:invert(.93) hue-rotate(180deg)!important;background-color:#fff}\
img,video,canvas,iframe,embed,object{filter:invert(1) hue-rotate(180deg)!important}:where(a:any-link){color:#22c}::selection{background:#aac8ff;color:#000}');\
document.adoptedStyleSheets=[...document.adoptedStyleSheets,s];window.__desk=s};\
if(document.readyState!=='loading')turn();else document.addEventListener('DOMContentLoaded',turn);window.addEventListener('load',()=>{turn();setTimeout(turn,600)})})()";
/// The same for a browser whose points are read: no filter, only word of where the photos are.
const MARK: &str = r"(()=>{if(window.top!==window)return;const go=()=>{const d=document.documentElement,b=document.body;if(!d||!b||window.__desk)return;
const light=e=>{const c=(getComputedStyle(e).backgroundColor.match(/[\d.]+/g)||[]).map(Number);return c.length<3||c[3]<.5?-1:c[0]*.3+c[1]*.59+c[2]*.11};
const isLight=()=>{let l=light(document.body);if(l<0)l=light(d);if(l<0)l=/dark/.test(getComputedStyle(d).colorScheme)&&matchMedia('(prefers-color-scheme:dark)').matches?20:255;if(l>=140)return true;let n=0;
for(const[x,y]of[[.1,.1],[.9,.1],[.5,.5],[.1,.9],[.9,.9]]){let e=document.elementFromPoint(innerWidth*x,innerHeight*y),v=-1;for(;e&&v<0;e=e.parentElement)v=light(e);n+=v>=170}return n>3};
let turn=TURNS&&isLight();
const s=new CSSStyleSheet();s.replaceSync(turn?':where(a:any-link){color:#22c}::selection{background:#aac8ff;color:#000}':'');document.adoptedStyleSheets=[...document.adoptedStyleSheets,s];window.__desk=s;
const c=document.createElement('canvas'),x=c.getContext('2d'),seen=new Map(),known=new WeakSet();let was='',late=0;
c.style.cssText='all:initial;position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none;image-rendering:pixelated;display:block';
const eye=new IntersectionObserver(l=>{for(const e of l){if(!e.isIntersecting){seen.delete(e.target);continue}const k=[];for(let p=e.target.parentElement;p&&p!==document.body;p=p.parentElement)if(getComputedStyle(p).overflow!=='visible')k.push(p);seen.set(e.target,k)}draw()},{rootMargin:'200px'});
const all=()=>{for(const e of document.querySelectorAll('img,video,canvas,iframe,embed,object'))if(e!==c&&!known.has(e)){known.add(e);eye.observe(e)}};
const draw=()=>{if(window.__desk!==s){c.remove();return}const k=devicePixelRatio,W=Math.round(innerWidth*k),H=Math.round(innerHeight*k),r=[];
for(const[e,over]of seen){if(!e.isConnected){seen.delete(e);continue}if(e.checkVisibility&&!e.checkVisibility({opacityProperty:true,visibilityProperty:true}))continue;const q=e.getBoundingClientRect();let a=q.left,t=q.top,z=q.right,u=q.bottom;for(const p of over){const o=p.getBoundingClientRect();a=Math.max(a,o.left);t=Math.max(t,o.top);z=Math.min(z,o.right);u=Math.min(u,o.bottom)}
a=Math.max(0,Math.round(a*k));t=Math.max(0,Math.round(t*k));z=Math.min(W,Math.round(z*k));u=Math.min(H,Math.round(u*k));if(z-a>2&&u-t>2)r.push([a,t,z,u,q.width>44||q.height>44?1:0])}
const n=Math.min(r.length,200,Math.floor((W-3)/5)),v=[turn?0xA5C:0xA5D,n,...r.slice(0,n).flat()];v.push(v.reduce((a,b)=>(a*5+b)&0xFFF,0x5A3));
const key=v.join();if(key===was&&c.isConnected)return;was=key;if(!c.isConnected)d.append(c);c.width=v.length;c.height=3;c.style.width=v.length/k+'px';c.style.height=3/k+'px';
v.forEach((p,i)=>{x.fillStyle=`rgb(${(p>>8)*17},${(p>>4&15)*17},${(p&15)*17})`;x.fillRect(i,0,1,3)})};
const soon=()=>{if(!late)late=requestAnimationFrame(()=>{late=0;draw()})};
addEventListener('scroll',draw,{capture:true,passive:true});addEventListener('resize',soon);
new MutationObserver(soon).observe(document.body,{childList:true,subtree:true});
const beat=setInterval(()=>{if(window.__desk!==s){clearInterval(beat);c.remove();return}if(document.hidden)return;if(TURNS&&isLight()!==turn){window.__desk=null;document.adoptedStyleSheets=document.adoptedStyleSheets.filter(t=>t!==s);c.remove();clearInterval(beat);go();return}all();draw()},400);all();draw()};
if(document.readyState!=='loading')go();else document.addEventListener('DOMContentLoaded',go);window.addEventListener('load',()=>{go();setTimeout(go,600)})})()";
const BACK: &str = "(()=>{const s=window.__desk;if(s){document.adoptedStyleSheets=document.adoptedStyleSheets.filter(t=>t!==s);window.__desk=null}})()";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_light_page_is_turned_and_its_photos_stay() {
        let (w, h) = (40usize, 12usize);
        let mut v = vec![255u8; w * h * 3];
        let mut all = vec![0xA5Cu32, 1, 20, 4, 30, 9, 1];
        all.push(all.iter().fold(0x5A3, |a, v| (a * 5 + v) & 0xFFF));
        let plain = v.clone();
        for (i, p) in all.iter().enumerate() {
            for y in 0..3 {
                let at = (y * w + i) * 3;
                v[at..at + 3].copy_from_slice(&[(p >> 8) as u8 * 17, (p >> 4 & 15) as u8 * 17, (p & 15) as u8 * 17]);
            }
        }
        turned(&mut v, (w as i32, h as i32), &Dye::default(), false, &mut vec![]);
        let at = |x: usize, y: usize| v[(y * w + x) * 3];
        assert_eq!((at(0, 0), at(39, 11), at(20, 4), at(29, 8), at(30, 8), at(20, 9)), (18, 18, 255, 255, 18, 18));
        let mut v = plain.clone();
        turned(&mut v, (w as i32, h as i32), &Dye::default(), false, &mut vec![]);
        assert_eq!(v, plain);
    }
    #[test]
    fn messages_there_and_back() {
        for n in [0, 5, 125, 126, 70000] {
            let d: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
            let f = frame(1, &d);
            let head = f.len() - n - 4;
            // as the other side sends them: without the mask
            let mut plain = f[..head].to_vec();
            plain[1] &= 127;
            plain.extend(&d);
            assert_eq!(message(&mut &plain[..]).unwrap(), (1, d.clone()));
            let mask: Vec<u8> = f[head..head + 4].to_vec();
            assert!(f[head + 4..].iter().enumerate().all(|(i, b)| b ^ mask[i % 4] == d[i]));
        }
    }
    #[test]
    fn keys_and_words() {
        let all = key("a", 2, false).unwrap();
        assert_eq!(all.iter().map(|k| k["value"].as_str().unwrap()).collect::<Vec<_>>(), ["\u{e009}", "a", "a", "\u{e009}"]);
        assert_eq!(key("A", 8, false).unwrap().len(), 2);
        assert_eq!(key("F5", 0, false).unwrap()[0]["value"], "\u{e035}");
        assert!(key("Nothing", 0, false).is_none());
        assert_eq!(wrong("NS_ERROR_UNKNOWN_HOST"), "net::ERR_NAME_NOT_RESOLVED");
    }
}
