//! Firefox behind the web windows. Firefox speaks another debugging language (WebDriver BiDi,
//! over a socket that only this machine reaches) and sends no pictures by itself. What is here stands between the two: it
//! takes what `web.rs` says to Chromium, says it to Firefox, asks for the pictures, and answers as Chromium would.

use crate::config;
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

/// What Firefox is told before it starts.
fn prefs(ads: bool, dark: Option<bool>) -> String {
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
        ("media.volume_scale", "0.0".into()),
        // it would ask where to, and there is nobody to ask: nothing is written
        ("browser.download.useDownloadDir", false.into()),
        // 0 dark, 1 light, 2 as the system
        ("layout.css.prefers-color-scheme.content-override", dark.map_or(2, |d| if d { 0 } else { 1 }).into()),
        ("privacy.trackingprotection.enabled", (!ads).into()),
    ];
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

/// Starts it. What is sent into the first is heard as Chromium's language.
pub fn start(program: &Path, data: &Path, c: &config::Web, dark: Option<bool>, dye: Arc<Mutex<Dye>>, heard: Heard) -> Result<(Child, mpsc::Sender<Vec<u8>>), Error> {
    let data = &free(data);
    std::fs::create_dir_all(data)?;
    std::fs::write(data.join("user.js"), prefs(c.ads, dark))?;
    let mut cmd = Command::new(program);
    cmd.args(["--headless", "--no-remote", "--remote-debugging-port", "0", "--profile"])
        .arg(data)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    unsafe {
        cmd.pre_exec(|| {
            libc::setpgid(0, 0);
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
            talk(s, said, dye, &heard, more);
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
    Shot(String),
    Act(String),
    Title(String),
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
    /// pictures are wanted
    on: bool,
    /// a window of the desktop shows it
    ours: bool,
    asked: bool,
    /// so many pictures are on their way to the glass; while one is, the next is made
    shown: u8,
    last: u64,
    due: Instant,
    /// until when something is likely to change
    lively: Instant,
    busy: bool,
    /// a page is coming: until it is there the old one stays
    hold: Instant,
    acts: VecDeque<Act>,
    acting: bool,
    go: Option<i64>,
    opener: String,
    url: String,
    /// our own scripts in every page: the style, and the turning to dark
    scripts: [String; 2],
}
impl Tab {
    fn wants(&self) -> bool {
        self.on && !self.asked && self.shown < 2
    }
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
    shots: mpsc::Sender<(String, String)>,
    heard: &'a Heard,
}

fn talk(s: TcpStream, said: mpsc::Receiver<Vec<u8>>, dye: Arc<Mutex<Dye>>, heard: &Heard, more: Extensions) {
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
    let (shots, made) = mpsc::channel::<(String, String)>();
    let to = heard.clone();
    std::thread::spawn(move || {
        for (data, tab) in made {
            if let Some(e) = picture(&data, &tab, 1, &dye) {
                to(e);
            }
        }
    });
    let mut b = Between { s, ids: 0, asked: HashMap::new(), tabs: HashMap::new(), again: None, tries: 0, has, list: more.at.clone(), shots, heard };
    b.say("session.new", json!({"capabilities": {"alwaysMatch": {"unhandledPromptBehavior": {"default": "ignore"}}}}), For::Nothing);
    let events = ["contextCreated", "contextDestroyed", "navigationStarted", "navigationFailed", "domContentLoaded", "load", "fragmentNavigated", "userPromptOpened"];
    b.say("session.subscribe", json!({"events": events.map(|e| format!("browsingContext.{e}"))}), For::Nothing);
    // the newer ones one by one: an older Firefox refuses a list with a name it does not know
    for e in ["navigationAborted", "historyUpdated", "downloadWillBegin"] {
        b.say("session.subscribe", json!({"events": [format!("browsingContext.{e}")]}), For::Nothing);
    }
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
        let due = b.tabs.values().filter(|t| t.wants()).map(|t| t.due.max(t.hold)).chain(b.again.iter().map(|a| a.0)).min();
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
    /// Pictures that are due are asked for.
    fn look(&mut self) {
        let now = Instant::now();
        if self.again.as_ref().is_some_and(|a| a.0 <= now) {
            for id in self.again.take().unwrap().1 {
                self.say("browsingContext.create", json!({"type": "window"}), For::Made(id));
            }
        }
        let due: Vec<String> = self.tabs.iter().filter(|(_, t)| t.wants() && t.due.max(t.hold) <= now).map(|t| t.0.clone()).collect();
        for c in due {
            self.tabs.get_mut(&c).unwrap().asked = true;
            self.say("browsingContext.captureScreenshot", json!({"context": c, "origin": "viewport", "format": {"type": "image/jpeg", "quality": 0.85}}), For::Shot(c.clone()));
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
            self.say("script.addPreloadScript", json!({"functionDeclaration": format!("()=>{{{js}}}"), "contexts": [tab]}), For::Script(tab.into(), turn));
        }
    }
    fn act(&mut self, tab: &str, a: Act) {
        let Some(t) = self.tabs.get_mut(tab) else { return };
        if !matches!(a, Act::Move(..)) {
            t.lively = Instant::now() + Duration::from_millis(1500);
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
        let (q, id) = (&v["params"], v["id"].as_i64().unwrap_or(0));
        let tab = v["sessionId"].as_str().unwrap_or("").to_string();
        let target = q["targetId"].as_str().unwrap_or("").to_string();
        match v["method"].as_str().unwrap_or("") {
            "Target.createTarget" => self.say("browsingContext.create", json!({"type": "window"}), For::Made(id)),
            "Target.attachToTarget" => self.tell(json!({"id": id, "result": {"sessionId": target}})),
            "Target.closeTarget" => {
                self.tabs.remove(&target);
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
                }
                self.say(
                    "browsingContext.setViewport",
                    json!({"context": tab, "viewport": {"width": n("width"), "height": n("height")}, "devicePixelRatio": q["deviceScaleFactor"]}),
                    For::Nothing,
                );
            }
            "Page.startScreencast" => {
                if let Some(t) = self.tabs.get_mut(&tab) {
                    (t.on, t.shown, t.last, t.due) = (true, 0, 0, Instant::now());
                    t.lively = Instant::now() + Duration::from_secs(1);
                }
            }
            "Page.screencastFrameAck" => {
                if let Some(t) = self.tabs.get_mut(&tab) {
                    t.shown = t.shown.saturating_sub(1);
                }
            }
            "Emulation.setAutoDarkModeOverride" => {
                let on = q["enabled"] == true;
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
        if kind == "contextCreated" {
            if q["parent"].is_null() {
                let opener = q["originalOpener"].as_str().unwrap_or("").to_string();
                let now = Instant::now();
                self.tabs.entry(tab).or_insert_with(|| Tab {
                    size: (1, 1), on: false, ours: false, asked: false, shown: 0, last: 0, due: now, lively: now, busy: false, hold: now,
                    acts: VecDeque::new(), acting: false, go: None, opener, url: String::new(), scripts: Default::default(),
                });
            }
            return;
        }
        // frames inside a page have a name of their own and are not asked about
        let Some(t) = self.tabs.get_mut(&tab) else { return };
        let url = q["url"].as_str().unwrap_or("").to_string();
        match kind {
            "contextDestroyed" => _ = self.tabs.remove(&tab),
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
                if let Some(t) = r["context"].as_str().and_then(|c| self.tabs.get_mut(c)) {
                    t.ours = true;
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
                let Some(t) = self.tabs.get(&tab).filter(|t| t.opener.is_empty()) else { return };
                let info = json!({"targetId": tab, "url": t.url, "title": title, "type": "page"});
                self.tell(json!({"method": "Target.targetInfoChanged", "params": {"targetInfo": info}}));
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
            For::Shot(tab) => {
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
                if h == t.last {
                    // nothing new: soon again while something may happen, seldom when it is quiet
                    t.due = now + Duration::from_millis(if now < t.lively { 40 } else if t.busy { 150 } else { 900 });
                    return;
                }
                (t.last, t.due) = (h, now);
                t.shown += 1;
                if t.lively > now {
                    t.lively = t.lively.max(now + Duration::from_millis(400));
                }
                let _ = self.shots.send((data, tab));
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
    if has(&["ABORTED"]) {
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
const TURN: &str = "(()=>{if(window.top!==window)return;const turn=()=>{const d=document.documentElement,b=document.body;if(!d||!b||window.__desk)return;\
const light=e=>{const c=(getComputedStyle(e).backgroundColor.match(/[\\d.]+/g)||[]).map(Number);return c.length<3||c[3]<.5?-1:c[0]*.3+c[1]*.59+c[2]*.11};\
let l=light(b);if(l<0)l=light(d);if(l<0)l=/dark/.test(getComputedStyle(d).colorScheme)&&matchMedia('(prefers-color-scheme:dark)').matches?20:255;\
if(l<140)return;const s=new CSSStyleSheet();s.replaceSync('html{filter:invert(.93) hue-rotate(180deg)!important;background-color:#fff}\
img,video,canvas,iframe,embed,object{filter:invert(1) hue-rotate(180deg)!important}:where(a:any-link){color:#22c}::selection{background:#aac8ff;color:#000}');\
document.adoptedStyleSheets=[...document.adoptedStyleSheets,s];window.__desk=s};\
if(document.readyState!=='loading')turn();else document.addEventListener('DOMContentLoaded',turn);window.addEventListener('load',()=>{turn();setTimeout(turn,600)})})()";
const BACK: &str = "(()=>{const s=window.__desk;if(s){document.adoptedStyleSheets=document.adoptedStyleSheets.filter(t=>t!==s);window.__desk=null}})()";

#[cfg(test)]
mod tests {
    use super::*;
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
