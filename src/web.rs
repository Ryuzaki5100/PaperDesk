//! Web pages in a window: a real browser (Chromium) runs without a screen of its own and sends what it draws; keys and
//! the hand go back to it. One browser serves all web windows; it is started with the first and ends with the last.
//! They talk over two pipes in the browser's own debugging language, so no port is open to anybody.

use crate::{
    canvas::Photo,
    config,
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
    sync::{mpsc, Arc},
    time::Duration,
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
    ack: Option<i64>,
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
            ack: None,
            held: 0,
            at: (0., 0.),
        }
    }
}

enum Asked {
    Target(u64),
    Session(u64),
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
}

pub fn program(c: &config::Web) -> Option<PathBuf> {
    let is = |p: &Path| p.is_file();
    if !c.program.is_empty() {
        return Some(PathBuf::from(&c.program)).filter(|p| is(p));
    }
    let names = ["chromium", "chromium-browser", "google-chrome-stable", "google-chrome", "chrome-headless-shell"];
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    names
        .iter()
        .flat_map(|n| dirs.iter().map(move |d| d.join(n)))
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
    pub fn start(program: &Path, heard: impl Fn(Ev) -> bool + Send + 'static) -> Result<Browser, String> {
        let say = |e: std::io::Error| format!("The browser does not start: {e}");
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let data = std::env::var_os("XDG_DATA_HOME").map_or(home.join(".local/share"), PathBuf::from).join("paperdesk/web");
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
            "--disable-features=Translate,MediaRouter",
        ])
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
        std::thread::spawn(move || {
            let (mut r, mut b) = (BufReader::with_capacity(1 << 18, r2), vec![]);
            while matches!(r.read_until(0, &mut b), Ok(1..)) {
                b.pop();
                let v: Value = serde_json::from_slice(&b).unwrap_or_default();
                b.clear();
                let e = if v["method"] == "Page.screencastFrame" { picture(&v).unwrap_or(Ev::Json(Value::Null)) } else { Ev::Json(v) };
                if !heard(e) {
                    return;
                }
            }
            heard(Ev::Gone);
        });
        let mut b = Browser { child: Some(child), to, ids: 0, asked: HashMap::new() };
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
        p.url = url.into();
        if p.session.is_empty() {
            p.first = url.into();
        } else {
            self.page(p, "Page.navigate", json!({"url": url}));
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
        p.ack = None;
    }
    /// The last picture is on its way to the glass: the next may come.
    pub fn next(&mut self, p: &mut Page) {
        if let Some(n) = p.ack.take() {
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
        p.at = (at.0 as f32 / p.scale, at.1 as f32 / p.scale);
        let mods = [(8, 1), (16, 2), (4, 8)].iter().filter(|x| b & x.0 != 0).map(|x| x.1).sum::<i32>();
        let name = |b: u32| ["left", "middle", "right", "none"][(b & 3) as usize];
        let mut v = json!({"x": p.at.0, "y": p.at.1, "modifiers": mods, "button": "none", "buttons": p.held, "type": "mouseMoved"});
        if b & 64 != 0 {
            v["type"] = "mouseWheel".into();
            let by = if b & 1 == 0 { -100 } else { 100 };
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
                    p.ack = Some(ack);
                }
                return vec![Wish::Draw];
            }
            Ev::Gone => return vec![],
        };
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        if let Some(what) = v["id"].as_i64().and_then(|i| self.asked.remove(&i)) {
            let r = &v["result"];
            match what {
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
                if let Some((_, p)) = pages.iter_mut().find(|p| p.1.session == session) {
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
            "Page.downloadWillBegin" => return vec![Wish::Tell("Files are not loaded down from here".into())],
            _ => {}
        }
        vec![]
    }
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
            std::thread::spawn(end);
        }
    }
}

fn picture(v: &Value) -> Option<Ev> {
    let d = BASE64_STANDARD.decode(v["params"]["data"].as_str()?).ok()?;
    let i = image::load_from_memory(&d).ok()?.into_rgb8();
    let (w, h) = (i.width() as i32, i.height() as i32);
    let ack = v["params"]["sessionId"].as_i64()?;
    Some(Ev::Frame { session: v["sessionId"].as_str()?.into(), ack, w, h, rgb: i.into_raw() })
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
