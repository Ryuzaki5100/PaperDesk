//! Web pages in a window: a real browser (Chromium) runs without a screen of its own and sends what it draws; keys and
//! the hand go back to it. One browser serves all web windows; it is started with the first and ends with the last.
//! They talk over two pipes in the browser's own debugging language, so no port is open to anybody. This is
//! Chromium's language; a Firefox goes before it where there is one, see `fox.rs`.

use crate::{
    canvas::Photo,
    config,
    theme::{self, Palette, Rgb},
    keys::{Code, ALT, CMD, CTRL, SHIFT},
};
use base64::prelude::*;
use crate::lens::{Frame, Lens};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader, Write},
    os::fd::{AsRawFd, FromRawFd},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

pub enum Ev {
    Json(Value),
    Frame { session: String, ack: i64, w: i32, h: i32, seen: crate::lens::Seen },
    Gone,
}

pub struct Page {
    target: String,
    session: String,
    /// its own number, until the browser has given it a name
    pub key: u64,
    /// another one is in front of it
    pub back: bool,
    /// its window is not to be seen
    dozes: bool,
    /// something is heard from it
    pub sings: bool,
    pub url: String,
    pub title: String,
    /// what is being typed in the address field
    pub typing: Option<String>,
    pub busy: bool,
    pub photo: Option<Photo>,
    size: (i32, i32),
    scale: f32,
    pub first: String,
    /// pictures that have come and were not answered yet; the browser stops when two are missing
    acks: Vec<i64>,
    /// a turn of the wheel, in the terminal's pixels
    pub step: i32,
    /// something was asked for that should bring a new picture
    want: Option<Instant>,
    held: u32,
    at: (f32, f32),
    /// turns of the wheel that are not in the picture yet
    ahead: Vec<(Instant, i32)>,
    /// how it moves; nothing while that is not known
    how: Option<Frame>,
    /// how far down it is, and how far it could be
    down: Option<(i32, i32)>,
    asks: bool,
    /// how it is shown: the picture, gone as far as it will
    shown: Option<(i32, Photo)>,
    /// a program of its own, not a page one goes to: no address, its own clothes
    pub app: bool,
    /// a Firefox that is steered by nobody but the hand: for signing in
    pub plain: bool,
    /// where the link under the pointer leads
    pub link: String,
    /// the one that was under it when its menu was asked for
    pub aim: String,
}
static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
impl Page {
    pub fn new(url: String) -> Page {
        let typing = url.is_empty().then(String::new);
        Page {
            target: String::new(),
            session: String::new(),
            key: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            back: false,
            dozes: false,
            sings: false,
            url: url.clone(),
            title: "Web".into(),
            typing,
            busy: true,
            photo: None,
            size: (0, 0),
            scale: 1.,
            first: url,
            acks: vec![],
            step: 128,
            want: None,
            held: 0,
            at: (0., 0.),
            ahead: vec![],
            how: None,
            down: None,
            asks: false,
            shown: None,
            app: false,
            plain: false,
            link: String::new(),
            aim: String::new(),
        }
    }
    fn lead(&self) -> i32 {
        let s: i32 = self.ahead.iter().map(|a| a.1).sum();
        match (&self.how, self.down) {
            (Some(_), Some((y, end))) => s.clamp(-y, (end - y).max(0)),
            _ => 0,
        }
    }
    /// What is to be seen now.
    pub fn view(&self) -> Option<&Photo> {
        self.shown.as_ref().filter(|s| s.0 != 0).map(|s| &s.1).or(self.photo.as_ref())
    }
    /// Is there something new to be seen?
    fn slide(&mut self) -> bool {
        let to = self.lead();
        if to == self.shown.as_ref().map_or(0, |s| s.0) {
            return false;
        }
        self.shown = match (&self.photo, &self.how) {
            (Some(f), Some(how)) if to != 0 => Some((to, crate::lens::slide(f, to, how))),
            _ => None,
        };
        true
    }
    /// It went no further than it did: what was hoped for is taken back.
    pub fn settle(&mut self) -> bool {
        let n = self.ahead.len();
        self.ahead.retain(|a| a.0.elapsed() < Duration::from_millis(900));
        if self.ahead.len() == n {
            return false;
        }
        if self.ahead.is_empty() {
            self.how = None;
        }
        self.slide()
    }
    pub fn waits(&self) -> bool {
        !self.ahead.is_empty() || self.asks && self.photo.is_some()
    }
}

enum Asked {
    Target(u64),
    Session(u64),
    Go,
    Copy,
    Down(u64),
}
/// What the desktop has to do about something the browser said.
pub enum Wish {
    Draw,
    Name(u64, String),
    Copy(String),
    Tell(String),
    /// a page that wants a window of its own
    Open(u64, String),
    /// something happened in a page: press, on, off, show, send, sent, came, copy
    Did(u64, String),
}

pub struct Browser {
    child: Option<Child>,
    to: mpsc::Sender<Vec<u8>>,
    ids: i64,
    asked: HashMap<i64, Asked>,
    dye: Arc<Mutex<Dye>>,
    look: Option<Look>,
}

/// The desktop's look, as pages get it.
#[derive(Clone, PartialEq)]
pub struct Look {
    pub paper: bool,
    pub pal: Palette,
    /// pages as they are, or in the desktop's colours
    pub own: bool,
    /// in its whole design: its letters, edges, buttons
    pub full: bool,
    /// so many dots of the screen are one of the desktop's
    pub p: i32,
    /// things move
    pub lively: bool,
}

/// Greys become the look's tones, as light or dark as they were; what has a colour of its own keeps it.
#[derive(Clone, Default)]
pub struct Dye {
    to: Option<Box<[Rgb; 256]>>,
    /// pages that are programs here: their green becomes ours as well
    pub apps: Vec<String>,
    /// light pages are to be dark
    pub dark: bool,
}
impl Dye {
    fn new(l: &Look) -> Dye {
        if l.own {
            return Dye::default();
        }
        let light = |c: Rgb| (c[0] as f32 * 0.3 + c[1] as f32 * 0.59 + c[2] as f32 * 0.11) / 255.;
        let mut steps: Vec<(f32, Rgb)> = [theme::GROUND, theme::LIFT, theme::DEEP, theme::QUIET, theme::TEXT, theme::TOP].map(|i| l.pal[i as usize]).map(|c| (light(c), c)).to_vec();
        steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (lo, hi) = (steps[0].0, steps[5].0);
        // a dark page is hardly ever quite black
        let foot = if l.paper { 0. } else { 20. / 255. };
        let to = Box::new(std::array::from_fn(|i| {
            let v = lo + ((i as f32 / 255. - foot) / (1. - foot)).clamp(0., 1.) * (hi - lo);
            let k = (1..5).find(|k| v <= steps[*k].0).unwrap_or(5);
            let (a, b) = (steps[k - 1], steps[k]);
            theme::mix(a.1, b.1, ((v - a.0) / (b.0 - a.0).max(0.001)).clamp(0., 1.))
        }));
        Dye { to: Some(to), apps: vec![], dark: !l.paper }
    }
    /// The grey that becomes this tone of the look in the picture.
    fn grey(&self, c: Rgb) -> Rgb {
        let Some(t) = &self.to else { return c };
        let far = |a: Rgb| (0..3).map(|k| (a[k] as i32 - c[k] as i32).pow(2)).sum::<i32>();
        let i = (0..256).min_by_key(|i| far(t[*i])).unwrap_or(0) as u8;
        // what has a colour of its own goes through as it is
        if far(t[i as usize]) > 300 { c } else { [i; 3] }
    }
    pub fn on(&self, rgb: &mut [u8], app: bool) {
        let Some(t) = &self.to else { return };
        for v in rgb.chunks_exact_mut(3) {
            let (r, g, b) = (v[0] as i32, v[1] as i32, v[2] as i32);
            let much = r.max(g).max(b) - r.min(g).min(b);
            if much >= 72 {
                if app && g > r && g > b && (b - r) * 100 > much * 18 {
                    // light enough to be read on what lies behind it
                    (v[0], v[1], v[2]) = t[(((r * 77 + g * 151 + b * 28) >> 8) + 40).min(255) as usize].into();
                }
                continue;
            }
            let to = t[((r * 77 + g * 151 + b * 28) >> 8) as usize];
            let keep = ((much - 24) * 5).max(0); // of 240
            for (v, to) in v.iter_mut().zip(to) {
                *v = ((*v as i32 * keep + to as i32 * (240 - keep)) / 240) as u8;
            }
        }
    }
}

/// Who only counts and shows things for sale; pages come much sooner without them.
pub const ADS: [&str; 22] = [
    "doubleclick.net", "googlesyndication.com", "googletagmanager.com", "googletagservices.com", "google-analytics.com", "googleadservices.com",
    "adservice.google.com", "amazon-adsystem.com", "adnxs.com", "criteo.com", "criteo.net", "taboola.com", "outbrain.com", "pubmatic.com",
    "rubiconproject.com", "scorecardresearch.com", "quantserve.com", "hotjar.com", "moatads.com", "adsrvr.org", "openx.net", "casalemedia.com",
];

pub fn program(c: &config::Web) -> Option<PathBuf> {
    let is = |p: &Path| p.is_file();
    if !c.program.is_empty() {
        return Some(PathBuf::from(&c.program)).filter(|p| is(p));
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    let on = |names: &[&str]| names.iter().flat_map(|n| dirs.iter().map(move |d| d.join(n))).collect::<Vec<_>>();
    on(&["firefox", "firefox-esr", "librewolf"])
        .into_iter()
        .chain(crate::fox::apps())
        // without a Firefox a Chromium does it too, but takes no extensions
        .chain(on(&["chromium", "chromium-browser", "google-chrome-stable", "google-chrome", "chrome-headless-shell"]))
        .chain(["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/Applications/Chromium.app/Contents/MacOS/Chromium"].map(PathBuf::from))
        .find(|p| is(p))
}

/// Two ends of a pipe that no other program started from here gets, and out of the way of 3 and 4.
fn pipe() -> std::io::Result<(File, File)> {
    let mut p = [0; 2];
    if unsafe { libc::pipe(p.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let up = |fd: i32| unsafe {
        let n = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10);
        libc::close(fd);
        File::from_raw_fd(n)
    };
    Ok((up(p[0]), up(p[1])))
}

/// Where a browser keeps what it knows.
pub fn place(name: &str) -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    std::env::var_os("XDG_DATA_HOME").map_or(home.join(".local/share"), PathBuf::from).join("paperdesk").join(name)
}

impl Browser {
    /// `dark`: whether pages should be dark; nothing if they stay as they are.
    pub fn start(program: &Path, c: &config::Web, dark: Option<bool>, room: (i32, i32), scale: f32, heard: impl Fn(Ev) -> bool + Send + Sync + 'static) -> Result<Browser, String> {
        let say = |e: std::io::Error| format!("The browser does not start: {e}");
        let data = place("web");
        let dye = Arc::new(Mutex::new(Dye::default()));
        if crate::fox::is(program) {
            let (child, to) = crate::fox::start(program, &data.with_file_name("firefox"), c, dark, (room, scale), dye.clone(), Arc::new(heard)).map_err(say)?;
            return Ok(Browser { child: Some(child), to, ids: 0, asked: HashMap::new(), dye, look: None });
        }
        std::fs::create_dir_all(&data).map_err(say)?;
        let ((r1, mut w1), (r2, w2)) = (pipe().map_err(say)?, pipe().map_err(say)?);
        let (a, b) = (r1.as_raw_fd(), w2.as_raw_fd());
        let mut cmd = Command::new(program);
        cmd.args([
            "--headless",
            "--remote-debugging-pipe",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            // the system's one asks in a window for its password, and through SSH nobody sees that: no page would ever come
            "--password-store=basic",
            "--disable-features=Translate,MediaRouter",
            // there is no screen for a graphics card to draw on; it would be tried again and again
            "--disable-gpu",
            // steps of whole tiles, see `mouse`; what lies between them would have to be sent anew every time
            "--disable-smooth-scrolling",
            "--disable-extensions",
            "--disable-component-update",
            "--disable-sync",
        ])
        .args((!c.ads).then(|| format!("--host-rules={}", ADS.map(|a| format!("MAP {a} ~NOTFOUND, MAP *.{a} ~NOTFOUND")).join(", "))))
        .args((!c.sound).then_some("--mute-audio"))
        .envs(crate::sound::ours().filter(|_| c.sound))
        .arg(format!("--user-data-dir={}", data.display()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        unsafe {
            cmd.pre_exec(move || {
                if libc::dup2(a, 3) < 0 || libc::dup2(b, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                libc::setpgid(0, 0);
                Ok(())
            });
        }
        let child = cmd.spawn().map_err(say)?;
        drop((r1, w2));
        let (to, lines) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            for l in lines {
                if w1.write_all(&l).is_err() {
                    return;
                }
            }
        });
        let with = dye.clone();
        std::thread::spawn(move || {
            let (mut r, mut b) = (BufReader::with_capacity(1 << 18, r2), vec![]);
            let mut lenses = Lenses::default();
            while matches!(r.read_until(0, &mut b), Ok(1..)) {
                b.pop();
                let v: Value = serde_json::from_slice(&b).unwrap_or_default();
                b.clear();
                let e = if v["method"] == "Page.screencastFrame" { frame(&v, &with, &mut lenses).unwrap_or(Ev::Json(Value::Null)) } else { Ev::Json(v) };
                if !heard(e) {
                    return;
                }
            }
            heard(Ev::Gone);
        });
        let mut b = Browser { child: Some(child), to, ids: 0, asked: HashMap::new(), dye, look: None };
        b.say("", "Target.setDiscoverTargets", json!({"discover": true}));
        b.say("", "Browser.setDownloadBehavior", json!({"behavior": "deny"}));
        Ok(b)
    }

    /// An ordinary one, with the same profile.
    pub fn plain(program: &Path, url: &str, room: (i32, i32), scale: f32, heard: impl Fn(Ev) -> bool + Send + Sync + 'static) -> Browser {
        let to = crate::fox::plain(program.to_path_buf(), place("firefox"), url.into(), room, scale, Arc::new(heard));
        Browser { child: None, to, ids: 0, asked: HashMap::new(), dye: Default::default(), look: None }
    }

    fn say(&mut self, session: &str, method: &str, params: Value) -> i64 {
        self.ids += 1;
        let mut v = json!({"id": self.ids, "method": method, "params": params});
        if !session.is_empty() {
            v["sessionId"] = session.into();
        }
        let mut b = v.to_string().into_bytes();
        b.push(0);
        let _ = self.to.send(b);
        self.ids
    }
    fn page(&mut self, p: &Page, method: &str, params: Value) -> i64 {
        if p.session.is_empty() { 0 } else { self.say(&p.session, method, params) }
    }

    /// `key`: of the page it is for.
    pub fn open(&mut self, win: u64) {
        let id = self.say("", "Target.createTarget", json!({"url": "about:blank"}));
        self.asked.insert(id, Asked::Target(win));
    }
    /// It goes behind another one: it lives on and is not drawn.
    pub fn rest(&mut self, p: &mut Page) {
        (p.back, p.size, p.want) = (true, (0, 0), None);
        p.ahead.clear();
        p.link.clear();
        if !p.session.is_empty() {
            self.page(p, "Page.stopScreencast", json!({}));
        }
    }
    /// Its window is put away, or nobody is here: nothing is drawn until it is to be seen again (see `fit`).
    pub fn doze(&mut self, p: &mut Page) {
        if !p.dozes && !p.session.is_empty() {
            (p.dozes, p.size, p.want) = (true, (0, 0), None);
            p.ahead.clear();
            self.page(p, "Page.stopScreencast", json!({}));
        }
    }
    pub fn close(&mut self, p: &Page) {
        if !p.target.is_empty() {
            self.say("", "Target.closeTarget", json!({"targetId": p.target}));
        }
    }
    pub fn go(&mut self, p: &mut Page, url: &str) {
        p.typing = None;
        p.busy = true;
        p.want = Some(Instant::now());
        p.url = url.into();
        if p.session.is_empty() {
            p.first = url.into();
        } else {
            let id = self.page(p, "Page.navigate", json!({"url": url}));
            self.asked.insert(id, Asked::Go);
        }
    }
    /// How large the page is, in the terminal's pixels, and how much larger than usual it is drawn.
    pub fn fit(&mut self, p: &mut Page, size: (i32, i32), scale: f32) {
        if p.session.is_empty() || (p.size == size && p.scale == scale) || size.0 < 40 || size.1 < 40 {
            return;
        }
        (p.size, p.scale, p.dozes) = (size, scale, false);
        let (w, h) = ((size.0 as f32 / scale).round(), (size.1 as f32 / scale).round());
        self.page(
            p,
            "Emulation.setDeviceMetricsOverride",
            json!({"width": w as i32, "height": h as i32, "deviceScaleFactor": scale, "mobile": false}),
        );
        self.page(p, "Page.stopScreencast", json!({}));
        self.page(p, "Page.startScreencast", json!({"format": "jpeg", "quality": 85, "maxWidth": size.0, "maxHeight": size.1}));
        p.acks.clear();
    }

    /// Pages follow the look, now and from now on.
    pub fn dress(&mut self, l: Look, pages: Vec<(u64, &mut Page)>) {
        if self.look.as_ref() == Some(&l) {
            return;
        }
        if let Ok(mut d) = self.dye.lock() {
            let apps = std::mem::take(&mut d.apps);
            *d = Dye::new(&l);
            d.apps = apps;
        }
        self.look = Some(l);
        for (_, p) in pages {
            self.wear(p);
            p.size = (0, 0); // a new picture
        }
    }
    fn wear(&mut self, p: &Page) {
        let Some(l) = self.look.clone() else { return };
        if let (true, Ok(mut d)) = (p.app, self.dye.lock()) {
            if !d.apps.contains(&p.session) {
                d.apps.push(p.session.clone());
            }
        }
        let (scheme, css) = if l.own {
            ("", String::new())
        } else {
            let c = |i: u8| { let c = l.pal[i as usize]; format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]) };
            (
                if l.paper { "light" } else { "dark" },
                format!(
                    ":where(a:any-link){{color:{0}}} :where(html){{accent-color:{0};scrollbar-color:{1} {2}}} ::selection{{background:{0};color:{2}}}",
                    c(theme::TEXT), c(theme::QUIET), c(theme::GROUND)
                ),
            )
        };
        let dye = Dye::new(&l);
        let (css, taught) = if p.app { clothes(if p.url.is_empty() { &p.first } else { &p.url }, &l.pal, &dye) } else { (css, String::new()) };
        self.page(p, "Emulation.setEmulatedMedia", json!({"features": [{"name": "prefers-color-scheme", "value": scheme}]}));
        let dark = !l.own && !l.paper;
        self.page(p, "Emulation.setAutoDarkModeOverride", json!({"enabled": dark, "photos": !l.own}));
        let back = if dark { json!({"color": {"r": 18, "g": 18, "b": 18, "a": 1}}) } else { json!({}) };
        self.page(p, "Emulation.setDefaultBackgroundColorOverride", back);
        let c = |i: u8| { let c = l.pal[i as usize]; format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]) };
        let more = include_str!("layer.js").replace("SMALL", if crate::fox::small() { "true" } else { "false" }).replace("LIVELY", if l.lively { "true" } else { "false" }).replace("APP", if p.app { "true" } else { "false" }).replace("DARK", if l.paper { "false" } else { "true" }).replace("INK", &c(theme::TEXT)) + &taught + &design(&l, &dye, p.app);
        let js = format!("{more};(()=>{{try{{const s=new CSSStyleSheet();s.replaceSync({});document.adoptedStyleSheets=[...document.adoptedStyleSheets.filter(t=>!t.desk),s];s.desk=1}}catch(e){{}}}})()", json!(css));
        self.page(p, "Page.addScriptToEvaluateOnNewDocument", json!({"source": js}));
        self.page(p, "Runtime.evaluate", json!({"expression": js + &format!(";if(window.__deskLayer)Object.assign(window.__deskLayer,{{lively:{},dark:{}}})", l.lively, !l.paper)}));
    }
    /// Pages from which nothing has come for too long are asked again.
    pub fn nudge(&mut self, p: &mut Page) {
        if p.asks && p.ahead.is_empty() && !p.session.is_empty() && p.photo.is_some() {
            // where it is and where it ends, so that it never goes ahead further than that
            p.asks = false;
            let js = "(()=>{const e=document.scrollingElement||document.documentElement;return [Math.round(scrollY),Math.max(0,e.scrollHeight-innerHeight)].join(' ')})()";
            let id = self.page(p, "Runtime.evaluate", json!({"expression": js}));
            self.asked.insert(id, Asked::Down(p.key));
        }
        if p.want.is_some_and(|t| t.elapsed() > Duration::from_millis(2500)) {
            p.want = p.busy.then(Instant::now);
            p.size = (0, 0);
        }
    }
    pub fn stop(&mut self, p: &mut Page) {
        p.busy = false;
        self.page(p, "Page.stopLoading", json!({}));
    }
    /// The last picture is on its way to the glass: the next may come.
    pub fn next(&mut self, p: &mut Page) {
        for n in std::mem::take(&mut p.acks) {
            self.page(p, "Page.screencastFrameAck", json!({"sessionId": n}));
        }
    }

    pub fn back(&mut self, p: &Page, by: i32) {
        self.page(p, "Runtime.evaluate", json!({"expression": format!("history.go({by})")}));
    }
    pub fn reload(&mut self, p: &mut Page) {
        p.busy = true;
        self.page(p, "Page.reload", json!({}));
    }
    /// What is chosen on the page goes to the clipboard.
    pub fn copy(&mut self, p: &Page) {
        let js = "(()=>{const a=document.activeElement;return a&&typeof a.selectionStart==='number'&&a.type!=='password'&&a.selectionEnd>a.selectionStart?a.value.slice(a.selectionStart,a.selectionEnd):String(getSelection())})()";
        let id = self.page(p, "Runtime.evaluate", json!({"expression": js}));
        self.asked.insert(id, Asked::Copy);
    }
    pub fn insert(&mut self, p: &Page, t: &str) {
        self.page(p, "Input.insertText", json!({"text": t}));
    }

    pub fn key(&mut self, p: &mut Page, c: Code, m: u8) {
        p.want.get_or_insert_with(Instant::now);
        let ctrl = m & (CTRL | CMD) != 0;
        match c {
            Code::Left if m == ALT => return self.back(p, -1),
            Code::Right if m == ALT => return self.back(p, 1),
            Code::F(5) => return self.reload(p),
            Code::Char('r') if ctrl => return self.reload(p),
            Code::Char('l') if ctrl => {
                p.typing = Some(String::new());
                return;
            }
            Code::Char('c') if ctrl => {
                return self.copy(p);
            }
            _ => {}
        }
        let (name, code, n): (String, String, u32) = match c {
            Code::Char(l) => {
                let up = l.to_ascii_uppercase();
                let code = if l.is_ascii_alphabetic() { format!("Key{up}") } else if l == ' ' { "Space".into() } else { String::new() };
                (l.to_string(), code, if up.is_ascii_alphanumeric() || l == ' ' { up as u32 } else { 0 })
            }
            Code::F(k) => (format!("F{k}"), format!("F{k}"), 111 + k as u32),
            c => {
                let (n, k) = match c {
                    Code::Enter => ("Enter", 13),
                    Code::Esc => ("Escape", 27),
                    Code::Tab => ("Tab", 9),
                    Code::Back => ("Backspace", 8),
                    Code::Up => ("ArrowUp", 38),
                    Code::Down => ("ArrowDown", 40),
                    Code::Left => ("ArrowLeft", 37),
                    Code::Right => ("ArrowRight", 39),
                    Code::Home => ("Home", 36),
                    Code::End => ("End", 35),
                    Code::PageUp => ("PageUp", 33),
                    Code::PageDown => ("PageDown", 34),
                    Code::Insert => ("Insert", 45),
                    _ => ("Delete", 46),
                };
                (n.into(), n.into(), k)
            }
        };
        let mods = [(ALT, 1), (CTRL, 2), (CMD, 4), (SHIFT, 8)].iter().filter(|x| m & x.0 != 0).map(|x| x.1).sum::<i32>();
        let mut v = json!({"type": "keyDown", "key": name, "code": code, "windowsVirtualKeyCode": n, "modifiers": mods});
        let text = match c {
            Code::Char(l) if !ctrl && m & ALT == 0 => l.to_string(),
            Code::Enter => "\r".into(),
            _ => String::new(),
        };
        if text.is_empty() {
            v["type"] = "rawKeyDown".into();
        } else {
            v["text"] = text.into();
        }
        if ctrl && c == Code::Char('a') {
            v["commands"] = json!(["selectAll"]);
        }
        self.page(p, "Input.dispatchKeyEvent", v.clone());
        v["type"] = "keyUp".into();
        v["text"] = "".into();
        self.page(p, "Input.dispatchKeyEvent", v);
    }

    /// The hand, as the terminal tells it, at a place in the page in the terminal's pixels.
    pub fn mouse(&mut self, p: &mut Page, b: u32, at: (i32, i32), down: bool, count: u32) {
        if b & 32 == 0 {
            p.want.get_or_insert_with(Instant::now);
        }
        p.at = (at.0 as f32 / p.scale, at.1 as f32 / p.scale);
        let mods = [(8, 1), (16, 2), (4, 8)].iter().filter(|x| b & x.0 != 0).map(|x| x.1).sum::<i32>();
        let name = |b: u32| ["left", "middle", "right", "none"][(b & 3) as usize];
        let mut v = json!({"x": p.at.0, "y": p.at.1, "modifiers": mods, "button": "none", "buttons": p.held, "type": "mouseMoved"});
        if b & 64 != 0 {
            v["type"] = "mouseWheel".into();
            if b & 2 == 0 {
                p.ahead.push((Instant::now(), if b & 1 == 0 { -p.step } else { p.step }));
                p.slide();
            }
            // so far that every tile lies where another one was: then only the new ones are sent
            let by = p.step as f32 / p.scale * if b & 1 == 0 { -1. } else { 1. };
            (v["deltaX"], v["deltaY"]) = if b & 2 != 0 { (by.into(), 0.into()) } else { (0.into(), by.into()) };
        } else if b & 32 != 0 {
            if p.held != 0 {
                v["button"] = name(b).into();
            }
        } else {
            p.held = if down { [1, 4, 2, 0][(b & 3) as usize] } else { 0 };
            v["type"] = if down { "mousePressed" } else { "mouseReleased" }.into();
            v["button"] = name(b).into();
            v["buttons"] = p.held.into();
            v["clickCount"] = count.into();
        }
        self.page(p, "Input.dispatchMouseEvent", v);
    }

    /// Something came from the browser. `pages`: the web windows.
    pub fn heard(&mut self, e: Ev, mut pages: Vec<(u64, &mut Page)>) -> Vec<Wish> {
        let v = match e {
            Ev::Json(v) => v,
            Ev::Frame { session, ack, w, h, seen } => {
                if let Some((_, p)) = pages.iter_mut().find(|p| p.1.session == session) {
                    p.acks.push(ack);
                    p.want = None;
                    if seen.same {
                        // nothing to draw: the next one may come right away
                        self.next(p);
                        return vec![];
                    }
                    p.photo = Some(Photo { w, h, rgb: seen.rgb, show: (w, h), quick: true, ..Default::default() });
                    match seen.slid {
                        None => {
                            p.ahead.clear();
                            (p.how, p.down, p.asks) = (None, None, true);
                        }
                        Some(0) => {}
                        Some(s) => {
                            let mut left = s;
                            while let Some(a) = p.ahead.first_mut().filter(|a| left != 0 && a.1.signum() == left.signum()) {
                                let took = if left > 0 { left.min(a.1) } else { left.max(a.1) };
                                a.1 -= took;
                                left -= took;
                                if a.1 == 0 {
                                    p.ahead.remove(0);
                                }
                            }
                            p.how = Some(seen.how);
                            match &mut p.down {
                                Some(d) => d.0 = (d.0 + s).max(0),
                                None => p.asks = true,
                            }
                            p.asks |= p.ahead.is_empty();
                        }
                    }
                    p.shown = None;
                    p.slide();
                }
                return vec![Wish::Draw];
            }
            Ev::Gone => return vec![],
        };
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        if let Some(what) = v["id"].as_i64().and_then(|i| self.asked.remove(&i)) {
            let r = &v["result"];
            match what {
                Asked::Go => {
                    let e = text(&r["errorText"]);
                    if !e.is_empty() && e != "net::ERR_ABORTED" {
                        return vec![Wish::Tell(match e.as_str() {
                            "net::ERR_NAME_NOT_RESOLVED" => "There is no such address".into(),
                            "net::ERR_INTERNET_DISCONNECTED" => "This machine is not connected".into(),
                            e => format!("It does not open: {}", e.trim_start_matches("net::ERR_").replace('_', " ").to_lowercase()),
                        })];
                    }
                }
                Asked::Down(w) => {
                    if let Some((_, p)) = pages.iter_mut().find(|p| p.1.key == w) {
                        let t = text(&r["result"]["value"]);
                        let v: Vec<f32> = t.split(' ').filter_map(|t| t.parse().ok()).collect();
                        if let ([y, end], true) = (&v[..], p.ahead.is_empty()) {
                            p.down = Some(((y * p.scale) as i32, (end * p.scale) as i32));
                        }
                    }
                }
                Asked::Copy => return vec![Wish::Copy(text(&r["result"]["value"]))],
                Asked::Target(w) => {
                    if let Some((_, p)) = pages.iter_mut().find(|p| p.1.key == w) {
                        p.target = text(&r["targetId"]);
                        let id = self.say("", "Target.attachToTarget", json!({"targetId": p.target, "flatten": true}));
                        self.asked.insert(id, Asked::Session(w));
                    }
                }
                Asked::Session(w) => {
                    if let Some((_, p)) = pages.iter_mut().find(|p| p.1.key == w) {
                        p.session = text(&r["sessionId"]);
                        self.page(p, "Page.enable", json!({}));
                        self.page(p, "Runtime.enable", json!({}));
                        self.page(p, "Runtime.addBinding", json!({"name": "__say"}));
                        self.wear(p);
                        if p.first.is_empty() {
                            p.busy = false;
                        } else {
                            let to = p.first.clone();
                            self.go(p, &to);
                        }
                        return vec![Wish::Draw];
                    }
                }
            }
            return vec![];
        }
        let (kind, q) = (v["method"].as_str().unwrap_or(""), &v["params"]);
        let session = text(&v["sessionId"]);
        match kind {
            "Target.targetInfoChanged" => {
                let t = &q["targetInfo"];
                let (id, url) = (text(&t["targetId"]), text(&t["url"]));
                if let Some((w, p)) = pages.iter_mut().find(|p| p.1.target == id) {
                    if url != "about:blank" {
                        p.url = url;
                        p.title = text(&t["title"]);
                        return if p.back { vec![Wish::Draw] } else { vec![Wish::Name(*w, p.title.clone()), Wish::Draw] };
                    }
                } else if !url.is_empty() && url != "about:blank" && t["type"] == "page" {
                    // a page that wants a window of its own opens in the one it came from
                    let from = text(&t["openerId"]);
                    if let Some((w, _)) = pages.iter_mut().find(|p| p.1.target == from) {
                        self.say("", "Target.closeTarget", json!({"targetId": id}));
                        return vec![Wish::Open(*w, url)];
                    }
                }
            }
            "Page.frameStartedLoading" | "Page.frameStoppedLoading" => {
                // what is inside a page may load on for ever
                if let Some((_, p)) = pages.iter_mut().find(|p| p.1.session == session && q["frameId"] == p.1.target) {
                    p.busy = kind == "Page.frameStartedLoading";
                    if p.busy { (p.how, p.down) = (None, None) } else { p.asks = true }
                    return vec![Wish::Draw];
                }
            }
            "Page.javascriptDialogOpening" => {
                if let Some((_, p)) = pages.iter_mut().find(|p| p.1.session == session) {
                    // only a message can be agreed to without asking; a question gets a no
                    let only = q["type"] == "alert" || q["type"] == "beforeunload";
                    self.page(p, "Page.handleJavaScriptDialog", json!({"accept": only}));
                    return vec![Wish::Tell(text(&q["message"]))];
                }
            }
            "Inspector.targetCrashed" => {
                if let Some((_, p)) = pages.iter_mut().find(|p| p.1.session == session) {
                    p.size = (0, 0);
                    self.reload(p);
                    return vec![Wish::Tell("The page had stopped and is loaded again".into())];
                }
            }
            "Runtime.bindingCalled" if q["name"] == "__say" => {
                if let Some((w, p)) = pages.iter_mut().find(|p| p.1.session == session) {
                    // only what we know; a page could say anything
                    let t: String = text(&q["payload"]).chars().take(2000).collect();
                    match t.strip_prefix("link ") {
                        Some(l) => {
                            p.link = l.to_string();
                            return vec![Wish::Draw];
                        }
                        None if t == "link" => p.link.clear(),
                        None if t == "plays" || t == "rests" => {
                            p.sings = t == "plays";
                            return vec![Wish::Draw];
                        }
                        None if p.back && t != "came" => {}
                        None => return vec![Wish::Did(*w, t)],
                    }
                }
            }
            "Desk.tell" => return vec![Wish::Tell(text(&q["text"]))],
            "Page.downloadWillBegin" => return vec![Wish::Tell("Files are not loaded down from here".into())],
            _ => {}
        }
        vec![]
    }
}

/// Something that has to be over before the next browser starts.
pub fn wait_for(t: std::thread::JoinHandle<()>) {
    if let Ok(mut all) = ENDING.lock() {
        all.push(t);
    }
}
static ENDING: Mutex<Vec<std::thread::JoinHandle<()>>> = Mutex::new(vec![]);
/// Those that are still on their way out.
pub fn ending() -> Vec<std::thread::JoinHandle<()>> {
    ENDING.lock().map(|mut a| std::mem::take(&mut *a)).unwrap_or_default()
}
/// Before the desktop itself ends: no browser stays behind.
pub fn ended() {
    ending().into_iter().for_each(|t| _ = t.join());
}

impl Drop for Browser {
    fn drop(&mut self) {
        // asked to end, it writes down what it wants to remember; if it does not, it is stopped
        self.say("", "Browser.close", json!({}));
        if let Some(mut c) = self.child.take() {
            let end = move || {
                for _ in 0..30 {
                    if !matches!(c.try_wait(), Ok(None)) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                let _ = c.kill();
                let _ = c.wait();
            };
            if let Ok(mut all) = ENDING.lock() {
                all.push(std::thread::spawn(end));
            }
        }
    }
}

fn frame(v: &Value, dye: &Mutex<Dye>, lenses: &mut Lenses) -> Option<Ev> {
    picture(v["params"]["data"].as_str()?, v["sessionId"].as_str()?, v["params"]["sessionId"].as_i64()?, dye, lenses, true)
}
pub type Lenses = HashMap<String, Lens>;
pub fn picture(data: &str, session: &str, ack: i64, dye: &Mutex<Dye>, lenses: &mut Lenses, sharp: bool) -> Option<Ev> {
    let d = BASE64_STANDARD.decode(data).ok()?;
    let i = image::load_from_memory(&d).ok()?.into_rgb8();
    let mut i = i;
    let dye = dye.lock().ok()?.clone();
    dye.on(&mut i, dye.apps.iter().any(|a| a == session));
    let (w, h) = (i.width() as i32, i.height() as i32);
    Some(through(i.into_raw(), (w, h), session, ack, lenses, sharp, d.starts_with(b"\x89PNG")))
}
/// The same for one that is not packed and has its colours.
pub fn plain(rgb: Vec<u8>, size: (i32, i32), session: &str, lenses: &mut Lenses) -> Ev {
    through(rgb, size, session, 1, lenses, true, true)
}
fn through(rgb: Vec<u8>, (w, h): (i32, i32), session: &str, ack: i64, lenses: &mut Lenses, sharp: bool, exact: bool) -> Ev {
    if lenses.len() > 12 {
        lenses.clear(); // of windows that are long gone
    }
    let t = Instant::now();
    let lens = lenses.entry(session.into()).or_default();
    lens.exact = exact;
    let seen = lens.look(rgb, w as usize, h as usize, sharp);
    crate::pace::took("page: compare", t);
    Ev::Frame { session: session.into(), ack, w, h, seen }
}

/// Google lets nobody in through a browser that is steered. Where it asks who one is: the address that asks the same in an
/// ordinary one, and where the page wanted to go.
pub fn asks_who(url: &str) -> Option<(String, String)> {
    let (path, q) = url.strip_prefix("https://accounts.google.com/")?.split_once('?').unwrap_or((url, ""));
    if !["signin/identifier", "signin/rejected", "signin/oauth/identifier"].iter().any(|p| path.ends_with(p)) {
        return None;
    }
    let raw = q.split(['&', '#']).find_map(|p| p.strip_prefix("continue=")).unwrap_or("");
    let (mut b, mut i) = (vec![], 0);
    while i < raw.len() {
        let hex = (raw.as_bytes()[i] == b'%').then(|| raw.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        b.push(hex.unwrap_or(raw.as_bytes()[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    let back = String::from_utf8(b).ok().filter(|t| t.starts_with("https://")).unwrap_or_default();
    // a site that only asks Google who one is asks again by itself; here it is enough to be known
    let ask = "https://accounts.google.com/ServiceLogin".to_string();
    if back.is_empty() {
        return Some((ask, "https://myaccount.google.com/".into()));
    }
    Some((if back.starts_with("https://accounts.google.com/") { ask } else { format!("{ask}?continue={raw}") }, back))
}
const DOTS: &[u8] = include_bytes!("fonts/dots.bin");
/// The letters for pages as the script wants them: kind, height, the font.
fn letters() -> &'static str {
    static ALL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let n = DOTS[0] as usize;
        let mut at = 1 + n * 6;
        let all: Vec<Value> = DOTS[1..at].chunks_exact(6).map(|h| {
            let len = u32::from_le_bytes([h[2], h[3], h[4], h[5]]) as usize;
            at += len;
            json!([h[0], h[1], BASE64_STANDARD.encode(&DOTS[at - len..at])])
        }).collect();
        json!(all).to_string()
    })
}
/// The script that gives a page the desktop's design, or takes it away again.
fn design(l: &Look, dye: &Dye, app: bool) -> String {
    if l.own || !(l.full || app) {
        return ";window.__deskDots&&window.__deskDots.off();".into();
    }
    let hex = |c: Rgb| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let sum = |c: Rgb| (c[0] as i32 * 54 + c[1] as i32 * 183 + c[2] as i32 * 19) >> 8;
    // what becomes this once the page is turned to dark
    let before = |c: Rgb| { let to = (238 - sum(c)) * 255 / 220; c.map(|v| (v as i32 + to - sum(c)).clamp(0, 255) as u8) };
    let tone = |i: u8| dye.grey(l.pal[i as usize]);
    let (ink, bg, soft, line, main) = (tone(theme::TOP), tone(theme::GROUND), tone(theme::LIFT), tone(theme::QUIET), tone(theme::TEXT));
    let on = if (sum(main) - sum(ink)).abs() > (sum(main) - sum(bg)).abs() { ink } else { bg };
    // on a light desktop a dark page stays a dark one
    let one = [("INK", ink), ("BG", bg), ("SOFT", soft), ("LINE", line), ("MAIN", main), ("ON", on)].map(|(n, c)| (n, if l.paper { c } else { before(c) }));
    let two = if l.paper { [("INK", bg), ("BG", ink), ("SOFT", main), ("LINE", line), ("MAIN", bg), ("ON", ink)] } else { [("INK", ink), ("BG", bg), ("SOFT", soft), ("LINE", line), ("MAIN", main), ("ON", on)] };
    let mut css = if app { String::new() } else { include_str!("page.css").to_string() };
    for (k, all) in [(1, one), (2, two)] {
        for (n, c) in all {
            css = css.replace(&format!(": {n}{k};"), &format!(": {};", hex(c)));
        }
    }
    include_str!("dots.js")
        .replace("unit = UNIT", &format!("unit = {}", l.p))
        .replace("app = APP", &format!("app = {app}"))
        .replace("turn = TURN", &format!("turn = {}", !l.paper))
        .replace("css = CSS", &format!("css = {}", json!(css)))
        .replace("[3, 9, PIXEL]", &format!("[3, 9, '{}']", BASE64_STANDARD.encode(include_bytes!("fonts/pixel.ttf"))))
        .replace("fonts = FONTS", &format!("fonts = {}", letters()))
}
/// The clothes of a website that is a program here, and what it is taught: what all get, what we know of this one, and
/// what lies in `~/.config/paperdesk/web/<its host>.css` and `.js`. Colours go by their names: GROUND LIFT DEEP QUIET TEXT TOP SEL.
fn clothes(url: &str, pal: &Palette, dye: &Dye) -> (String, String) {
    let host = url.split("//").nth(1).unwrap_or(url).split(['/', ':', '?']).next().unwrap_or("").trim_start_matches("www.");
    let (mut css, mut js) = (include_str!("dress.css").to_string(), String::new());
    if host == "web.whatsapp.com" {
        css += include_str!("chat.css");
        js += include_str!("chat.js");
    }
    let own = crate::config_dir().join("web");
    if !host.is_empty() && !host.contains("..") {
        css += &std::fs::read_to_string(own.join(format!("{host}.css"))).unwrap_or_default();
        js += &std::fs::read_to_string(own.join(format!("{host}.js"))).unwrap_or_default();
    }
    for (name, i) in [("GROUND", theme::GROUND), ("LIFT", theme::LIFT), ("DEEP", theme::DEEP), ("QUIET", theme::QUIET), ("TEXT", theme::TEXT), ("TOP", theme::TOP), ("SEL", theme::SEL)] {
        let c = dye.grey(pal[i as usize]);
        css = css.replace(name, &format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]));
    }
    (css.replace("FONT", &BASE64_STANDARD.encode(include_bytes!("fonts/pixel.ttf"))), js)
}

/// An address, so long that it still fits.
pub fn short(t: &str, n: usize) -> String {
    let t = t.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.").trim_end_matches('/');
    if t.chars().count() > n { t.chars().take(n - 2).collect::<String>() + ".." } else { t.into() }
}
/// What was typed in the address field: a place, or words to look for.
pub fn address(t: &str, search: &str) -> String {
    let t = t.trim();
    let host = t.split(['/', ':', '?']).next().unwrap_or("");
    if t.contains("://") || t.starts_with("about:") {
        t.into()
    } else if host == "localhost" || (host.contains('.') && host.chars().all(|c| c.is_ascii_digit() || c == '.')) {
        format!("http://{t}")
    } else if !t.contains(' ') && host.contains('.') && !host.ends_with('.') {
        format!("https://{t}")
    } else {
        let q: String = t
            .bytes()
            .map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") })
            .collect();
        format!("{search}{q}")
    }
}

#[cfg(test)]
mod tests {
    use super::address;
    #[test]
    fn google_asks_who_one_is() {
        let (ask, back) = crate::web::asks_who("https://accounts.google.com/v3/signin/rejected?continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Fa%3D1%26next%3D%252F&hl=en").unwrap();
        assert_eq!(ask, "https://accounts.google.com/ServiceLogin?continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Fa%3D1%26next%3D%252F");
        assert_eq!(back, "https://www.youtube.com/signin?a=1&next=%2F");
        let o = crate::web::asks_who("https://accounts.google.com/v3/signin/identifier?continue=https%3A%2F%2Faccounts.google.com%2Fsignin%2Foauth%3Fx").unwrap();
        assert_eq!(o, ("https://accounts.google.com/ServiceLogin".into(), "https://accounts.google.com/signin/oauth?x".into()));
        assert!(crate::web::asks_who("https://accounts.google.com/v3/signin/identifier?continue=%2").is_some());
        for u in ["https://accounts.google.com.evil.com/v3/signin/identifier?a", "https://www.youtube.com/", "https://accounts.google.com/signin/oauth/consent?a=1"] {
            assert!(crate::web::asks_who(u).is_none());
        }
    }
    #[test]
    fn places_and_words() {
        for (t, to) in [
            ("example.com", "https://example.com"),
            ("192.168.0.2:8080/a", "http://192.168.0.2:8080/a"),
            ("localhost:3000", "http://localhost:3000"),
            ("https://a.b/c d", "https://a.b/c d"),
            ("what is 1.5 & more?", "S:what%20is%201%2E5%20%26%20more%3F"),
            ("cats", "S:cats"),
        ] {
            assert_eq!(address(t, "S:"), to);
        }
    }
}
