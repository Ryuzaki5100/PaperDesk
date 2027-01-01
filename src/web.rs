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
    Frame { session: String, ack: i64, w: i32, h: i32, rgb: Vec<u8> },
    Gone,
}

pub struct Page {
    target: String,
    session: String,
    pub url: String,
    pub title: String,
    /// what is being typed in the address field
    pub typing: Option<String>,
    pub busy: bool,
    pub photo: Option<Photo>,
    size: (i32, i32),
    scale: f32,
    first: String,
    /// pictures that have come and were not answered yet; the browser stops when two are missing
    acks: Vec<i64>,
    /// a turn of the wheel, in the terminal's pixels
    pub step: i32,
    /// something was asked for that should bring a new picture
    want: Option<Instant>,
    held: u32,
    at: (f32, f32),
}
impl Page {
    pub fn new(url: String) -> Page {
        let typing = url.is_empty().then(String::new);
        Page {
            target: String::new(),
            session: String::new(),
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
        }
    }
}

enum Asked {
    Target(u64),
    Session(u64),
    Go,
    Copy,
}
/// What the desktop has to do about something the browser said.
pub enum Wish {
    Draw,
    Name(u64, String),
    Copy(String),
    Tell(String),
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
}

/// Greys become the look's tones, as light or dark as they were; what has a colour of its own keeps it.
#[derive(Clone)]
pub struct Dye(Option<Box<[Rgb; 256]>>);
impl Dye {
    fn new(l: &Look) -> Dye {
        if l.own {
            return Dye(None);
        }
        let light = |c: Rgb| (c[0] as f32 * 0.3 + c[1] as f32 * 0.59 + c[2] as f32 * 0.11) / 255.;
        let mut steps: Vec<(f32, Rgb)> = [theme::GROUND, theme::LIFT, theme::DEEP, theme::QUIET, theme::TEXT, theme::TOP].map(|i| l.pal[i as usize]).map(|c| (light(c), c)).to_vec();
        steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (lo, hi) = (steps[0].0, steps[5].0);
        // a dark page is hardly ever quite black
        let foot = if l.paper { 0. } else { 20. / 255. };
        Dye(Some(Box::new(std::array::from_fn(|i| {
            let v = lo + ((i as f32 / 255. - foot) / (1. - foot)).clamp(0., 1.) * (hi - lo);
            let k = (1..5).find(|k| v <= steps[*k].0).unwrap_or(5);
            let (a, b) = (steps[k - 1], steps[k]);
            theme::mix(a.1, b.1, ((v - a.0) / (b.0 - a.0).max(0.001)).clamp(0., 1.))
        }))))
    }
    fn on(&self, rgb: &mut [u8]) {
        let Some(t) = &self.0 else { return };
        for v in rgb.chunks_exact_mut(3) {
            let (r, g, b) = (v[0] as i32, v[1] as i32, v[2] as i32);
            let much = r.max(g).max(b) - r.min(g).min(b);
            if much >= 72 {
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

impl Browser {
    /// `dark`: whether pages should be dark; nothing if they stay as they are.
    pub fn start(program: &Path, c: &config::Web, dark: Option<bool>, heard: impl Fn(Ev) -> bool + Send + Sync + 'static) -> Result<Browser, String> {
        let say = |e: std::io::Error| format!("The browser does not start: {e}");
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let data = std::env::var_os("XDG_DATA_HOME").map_or(home.join(".local/share"), PathBuf::from).join("paperdesk/web");
        let dye = Arc::new(Mutex::new(Dye(None)));
        if crate::fox::is(program) {
            let (child, to) = crate::fox::start(program, &data.with_file_name("firefox"), c, dark, dye.clone(), Arc::new(heard)).map_err(say)?;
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
            "--mute-audio",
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
            while matches!(r.read_until(0, &mut b), Ok(1..)) {
                b.pop();
                let v: Value = serde_json::from_slice(&b).unwrap_or_default();
                b.clear();
                let e = if v["method"] == "Page.screencastFrame" { frame(&v, &with).unwrap_or(Ev::Json(Value::Null)) } else { Ev::Json(v) };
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

    pub fn open(&mut self, win: u64) {
        let id = self.say("", "Target.createTarget", json!({"url": "about:blank"}));
        self.asked.insert(id, Asked::Target(win));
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
        (p.size, p.scale) = (size, scale);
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
            *d = Dye::new(&l);
        }
        self.look = Some(l);
        for (_, p) in pages {
            self.wear(p);
            p.size = (0, 0); // a new picture
        }
    }
    fn wear(&mut self, p: &Page) {
        let Some(l) = self.look.clone() else { return };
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
        self.page(p, "Emulation.setEmulatedMedia", json!({"features": [{"name": "prefers-color-scheme", "value": scheme}]}));
        let dark = !l.own && !l.paper;
        self.page(p, "Emulation.setAutoDarkModeOverride", if dark { json!({"enabled": true}) } else { json!({}) });
        let back = if dark { json!({"color": {"r": 18, "g": 18, "b": 18, "a": 1}}) } else { json!({}) };
        self.page(p, "Emulation.setDefaultBackgroundColorOverride", back);
        let js = format!("(()=>{{try{{const s=new CSSStyleSheet();s.replaceSync({});document.adoptedStyleSheets=[...document.adoptedStyleSheets.filter(t=>!t.desk),s];s.desk=1}}catch(e){{}}}})()", json!(css));
        self.page(p, "Page.addScriptToEvaluateOnNewDocument", json!({"source": js}));
        self.page(p, "Runtime.evaluate", json!({"expression": js}));
    }
    /// Pages from which nothing has come for too long are asked again.
    pub fn nudge(&mut self, p: &mut Page) {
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
                let id = self.page(p, "Runtime.evaluate", json!({"expression": "String(getSelection())"}));
                self.asked.insert(id, Asked::Copy);
                return;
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
            Ev::Frame { session, ack, w, h, rgb } => {
                if let Some((_, p)) = pages.iter_mut().find(|p| p.1.session == session) {
                    p.photo = Some(Photo { w, h, rgb: Arc::new(rgb), ..Default::default() });
                    p.acks.push(ack);
                    p.want = None;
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
                Asked::Copy => return vec![Wish::Copy(text(&r["result"]["value"]))],
                Asked::Target(w) => {
                    if let Some((_, p)) = pages.iter_mut().find(|p| p.0 == w) {
                        p.target = text(&r["targetId"]);
                        let id = self.say("", "Target.attachToTarget", json!({"targetId": p.target, "flatten": true}));
                        self.asked.insert(id, Asked::Session(w));
                    }
                }
                Asked::Session(w) => {
                    if let Some((_, p)) = pages.iter_mut().find(|p| p.0 == w) {
                        p.session = text(&r["sessionId"]);
                        self.page(p, "Page.enable", json!({}));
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
                        return vec![Wish::Name(*w, p.title.clone()), Wish::Draw];
                    }
                } else if !url.is_empty() && url != "about:blank" && t["type"] == "page" {
                    // a page that wants a window of its own opens in the one it came from
                    let from = text(&t["openerId"]);
                    if let Some((_, p)) = pages.iter_mut().find(|p| p.1.target == from) {
                        self.say("", "Target.closeTarget", json!({"targetId": id}));
                        self.go(p, &url);
                    }
                }
            }
            "Page.frameStartedLoading" | "Page.frameStoppedLoading" => {
                // what is inside a page may load on for ever
                if let Some((_, p)) = pages.iter_mut().find(|p| p.1.session == session && q["frameId"] == p.1.target) {
                    p.busy = kind == "Page.frameStartedLoading";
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
            "Desk.tell" => return vec![Wish::Tell(text(&q["text"]))],
            "Page.downloadWillBegin" => return vec![Wish::Tell("Files are not loaded down from here".into())],
            _ => {}
        }
        vec![]
    }
}

static ENDING: Mutex<Vec<std::thread::JoinHandle<()>>> = Mutex::new(vec![]);
/// Before the desktop itself ends: no browser stays behind.
pub fn ended() {
    let all = ENDING.lock().map(|mut a| std::mem::take(&mut *a)).unwrap_or_default();
    all.into_iter().for_each(|t| _ = t.join());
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

fn frame(v: &Value, dye: &Mutex<Dye>) -> Option<Ev> {
    picture(v["params"]["data"].as_str()?, v["sessionId"].as_str()?, v["params"]["sessionId"].as_i64()?, dye)
}
pub fn picture(data: &str, session: &str, ack: i64, dye: &Mutex<Dye>) -> Option<Ev> {
    let d = BASE64_STANDARD.decode(data).ok()?;
    let i = image::load_from_memory(&d).ok()?.into_rgb8();
    let mut i = i;
    let dye = dye.lock().ok()?.clone();
    dye.on(&mut i);
    let (w, h) = (i.width() as i32, i.height() as i32);
    Some(Ev::Frame { session: session.into(), ack, w, h, rgb: i.into_raw() })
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
