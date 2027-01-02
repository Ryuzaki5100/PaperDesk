//! Claude and OpenCode as programs of the desktop. Their own programs do the work and know who one is; here stand
//! the talks, what is being written, and what they do meanwhile. Nothing is asked of them that was not sent.

use crate::{
    apps::{tell, App, Reply, Say},
    draw::{short, tool, tools, Pen, TOOLS},
    keys::{Code, ALT, CMD, CTRL, SHIFT},
    kit::{self, Later, Pics, Roll},
    motion::{out, over, R},
    page::{marks, Block, Page, GOES},
    sound::{cue, Cue},
    theme::*,
    viewer::Wake,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    cell::Cell,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq)]
pub enum Who {
    Claude,
    Open,
}
impl Who {
    fn name(self) -> &'static str {
        if self == Who::Claude { "Claude" } else { "OpenCode" }
    }
    fn program(self) -> &'static str {
        if self == Who::Claude { "claude" } else { "opencode" }
    }
    /// What it may do, from little to much.
    fn ways(self) -> [(&'static str, &'static str); 3] {
        if self == Who::Claude { [("", "Reads"), ("acceptEdits", "Writes"), ("plan", "Plans")] } else { [("plan", "Reads"), ("build", "Writes"), ("auto", "Does all")] }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub enum Part {
    Text(String),
    /// what it used, and on what
    Did(String, String),
}
#[derive(Serialize, Deserialize, Clone, Default)]
struct Said {
    me: bool,
    when: i64,
    parts: Vec<Part>,
}
#[derive(Serialize, Deserialize, Clone, Default)]
struct Chat {
    id: u64,
    /// its own name for it, with which it goes on
    session: String,
    title: String,
    when: i64,
    dir: PathBuf,
    model: String,
    all: Vec<Said>,
}
#[derive(Debug, PartialEq)]
pub enum Ev {
    Session(String),
    /// more of the text that is being written
    More(String),
    /// a piece of text as a whole; in place of what came bit by bit
    Whole(String),
    Did(String, String),
    Wrong(String),
    End,
}

/// What a line of theirs means.
pub fn hear(who: Who, line: &str) -> Vec<Ev> {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return vec![] };
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    let mut out = vec![];
    if who == Who::Claude {
        if v["type"] == "system" && v["subtype"] == "init" {
            out.push(Ev::Session(text(&v["session_id"])));
        }
        // what helpers say among themselves is theirs
        if !v["parent_tool_use_id"].is_null() {
            return out;
        }
        match v["type"].as_str().unwrap_or("") {
            "stream_event" if v["event"]["delta"]["type"] == "text_delta" => out.push(Ev::More(text(&v["event"]["delta"]["text"]))),
            "assistant" => {
                for c in v["message"]["content"].as_array().into_iter().flatten() {
                    match c["type"].as_str().unwrap_or("") {
                        "text" => out.push(Ev::Whole(text(&c["text"]))),
                        "tool_use" => out.push(Ev::Did(text(&c["name"]), about(&c["input"]))),
                        _ => {}
                    }
                }
            }
            "result" if v["is_error"] == true => out.push(Ev::Wrong(Some(text(&v["result"])).filter(|t| !t.is_empty()).unwrap_or("It stopped".into()))),
            _ => {}
        }
        return out;
    }
    let p = &v["part"];
    if let Some(s) = v["sessionID"].as_str() {
        out.push(Ev::Session(s.into()));
    }
    match v["type"].as_str().unwrap_or("") {
        "text" => out.push(Ev::Whole(text(&p["text"]))),
        "tool_use" => out.push(Ev::Did(text(&p["tool"]), about(&p["state"]["input"]))),
        "error" => {
            let e = &v["error"];
            let t = [&e["data"]["message"], &e["message"], &e["name"]].into_iter().find_map(|t| t.as_str()).unwrap_or("It stopped");
            out.push(Ev::Wrong(t.into()));
        }
        _ => {}
    }
    out
}
fn about(v: &Value) -> String {
    let t = ["description", "file_path", "filePath", "path", "command", "pattern", "query", "url", "prompt"].iter().find_map(|k| v[*k].as_str()).unwrap_or("");
    let home = crate::files::home().display().to_string();
    t.lines().next().unwrap_or("").replace(&home, "~").chars().take(120).collect()
}
fn sign(tool: &str) -> &'static str {
    let t = tool.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| t.contains(w));
    if has(&["bash", "shell"]) { "shell" } else if has(&["edit", "write", "patch"]) { "write" } else if has(&["web", "fetch"]) { "web" } else if has(&["grep", "glob", "search"]) { "look" } else if has(&["read", "list"]) { "notes" } else { "runs" }
}

/// Something is being answered.
struct Run {
    chat: u64,
    pid: u32,
    heard: Arc<Mutex<Vec<Ev>>>,
    begun: Instant,
    stopped: bool,
}
impl Drop for Run {
    fn drop(&mut self) {
        if self.pid > 0 {
            unsafe { libc::kill(self.pid as i32, libc::SIGTERM) };
        }
    }
}

pub struct Talk {
    who: Who,
    wake: Wake,
    have: bool,
    all: Vec<Chat>,
    /// nothing: a new one that has not begun
    at: Option<u64>,
    dir: PathBuf,
    model: String,
    way: usize,
    typed: Vec<char>,
    cur: usize,
    run: Option<Run>,
    page: Page,
    pics: Pics,
    links: Vec<String>,
    /// it stays at the end while more comes
    low: Cell<bool>,
    list: Roll,
    models: Vec<String>,
    asked: Option<Later<Vec<String>>>,
    /// a model is being chosen: what was typed, and which
    pick: Option<(String, usize)>,
    /// the folder is being written
    place: Option<String>,
    sent: Instant,
    opened: Instant,
    out: bool,
}
fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs() as i64)
}

impl Talk {
    pub fn new(who: Who, wake: Wake) -> Talk {
        let dir = crate::files::home_data().join("talks").join(who.program());
        let mut all: Vec<Chat> = std::fs::read_dir(&dir).into_iter().flatten().flatten().filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()).collect();
        all.sort_by_key(|c: &Chat| -c.when);
        let last = all.first().map(|c| (c.model.clone(), c.dir.clone()));
        let have = kit::on_path(who.program()).is_some();
        let asked = (who == Who::Open && have).then(|| Later::start(&wake, || {
            let t = kit::run("opencode", &["models"], None).unwrap_or_default();
            String::from_utf8_lossy(&t).lines().map(|l| l.trim().to_string()).filter(|l| l.contains('/')).collect()
        }));
        let home = crate::files::home();
        let mut t = Talk {
            who, have, all, at: None, asked,
            dir: last.as_ref().map(|l| l.1.clone()).filter(|d| d.is_dir()).unwrap_or(home),
            model: last.map(|l| l.0).unwrap_or_default(),
            way: 0, typed: vec![], cur: 0, run: None,
            page: Page::new(vec![]), pics: Pics::new(wake.clone()), links: vec![], low: Cell::new(true), list: Roll::default(),
            models: if who == Who::Claude { ["opus", "sonnet", "haiku"].map(String::from).to_vec() } else { vec![] },
            pick: None, place: None, sent: Instant::now(), opened: Instant::now(), out: false, wake,
        };
        t.build(true);
        t
    }
    fn chat(&self) -> Option<&Chat> {
        self.all.iter().find(|c| Some(c.id) == self.at)
    }
    fn running(&self) -> bool {
        self.run.as_ref().is_some_and(|r| Some(r.chat) == self.at)
    }
    fn file(&self, id: u64) -> PathBuf {
        crate::files::home_data().join("talks").join(self.who.program()).join(format!("{id}.json"))
    }
    fn save(&self, id: u64) {
        if let Some(c) = self.all.iter().find(|c| c.id == id) {
            kit::keep(&self.file(id), &serde_json::to_vec(c).unwrap_or_default());
        }
    }
    /// The page with what was said.
    fn build(&mut self, new: bool) {
        let mut links = vec![String::new()];
        let mut b = vec![];
        if let Some(c) = self.chat() {
            for s in &c.all {
                let when = crate::machine::when(s.when);
                b.push(Block::Who { pic: String::new(), name: if s.me { "You".into() } else { self.who.name().into() }, when, go: 0 });
                b.push(Block::Gap(3));
                for p in &s.parts {
                    match p {
                        Part::Text(t) if s.me => b.extend([Block::Text(vec![crate::page::span(kit::bare(t), 1)], 0), Block::Gap(5)]),
                        Part::Text(t) => b.extend(marks(t, &mut |u| {
                            links.push(u.into());
                            links.len() - 1
                        }, &|a| a.into())),
                        Part::Did(n, a) => b.push(Block::Row { sign: sign(n), pic: String::new(), name: format!("{n}  {a}"), line: String::new(), right: String::new(), go: 0 }),
                    }
                }
            }
            if self.running() {
                b.push(Block::Gap(26));
            }
        }
        self.links = links;
        if new {
            self.page = Page::new(b);
            self.low.set(true);
        } else {
            self.page.renew(b);
        }
        if self.low.get() {
            self.page.roll.jump(1 << 20);
        }
    }
    fn open(&mut self, id: Option<u64>) {
        cue(if id.is_some() { Cue::Slide } else { Cue::Pop });
        self.at = id;
        if let Some((d, m)) = self.chat().map(|c| (c.dir.clone(), c.model.clone())) {
            (self.dir, self.model) = (d, m);
        }
        (self.pick, self.place, self.opened) = (None, None, Instant::now());
        self.build(true);
    }
    fn forget(&mut self, id: u64) -> Reply {
        if self.run.as_ref().is_some_and(|r| r.chat == id) {
            self.run = None;
        }
        self.all.retain(|c| c.id != id);
        let _ = std::fs::remove_file(self.file(id));
        cue(Cue::Paper);
        if self.at == Some(id) {
            self.at = None;
            self.build(true);
        }
        None
    }
    fn stop(&mut self) {
        if let Some(r) = &mut self.run {
            r.stopped = true;
            unsafe { libc::kill(r.pid as i32, libc::SIGTERM) };
            cue(Cue::Off);
        }
    }
    fn send(&mut self) -> Reply {
        if self.run.is_some() {
            return tell("It is still busy with the last one");
        }
        let t: String = self.typed.iter().collect::<String>().trim().into();
        if t.is_empty() {
            return None;
        }
        if !self.have {
            return self.get();
        }
        if !self.dir.is_dir() {
            return tell("That folder is not there");
        }
        (self.typed, self.cur) = (vec![], 0);
        if self.chat().is_none() {
            let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |t| t.as_millis() as u64);
            let title: String = t.split_whitespace().take(7).collect::<Vec<_>>().join(" ").chars().take(44).collect();
            self.all.insert(0, Chat { id, title, dir: self.dir.clone(), ..Default::default() });
            self.at = Some(id);
        }
        let (when, model) = (now(), self.model.clone());
        let Some(k) = self.all.iter().position(|c| Some(c.id) == self.at) else { return None };
        let c = &mut self.all[k];
        (c.when, c.model) = (when, model);
        c.all.push(Said { me: true, when, parts: vec![Part::Text(t.clone())] });
        c.all.push(Said { me: false, when, parts: vec![] });
        let (id, session, dir) = (c.id, c.session.clone(), c.dir.clone());
        let (way, model) = (self.who.ways()[self.way].0, self.model.clone());
        let mut args: Vec<&str> = vec![];
        if self.who == Who::Claude {
            args.extend(["-p", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--strict-mcp-config"]);
            if !session.is_empty() { args.extend(["--resume", &session]) }
            if !model.is_empty() { args.extend(["--model", &model]) }
            if !way.is_empty() { args.extend(["--permission-mode", way]) }
        } else {
            args.extend(["run", "--format", "json"]);
            if !session.is_empty() { args.extend(["--session", &session]) }
            if !model.is_empty() { args.extend(["--model", &model]) }
            if way == "auto" { args.push("--auto") } else { args.extend(["--agent", way]) }
            args.extend(["--", &t]);
        }
        let made = Command::new(self.who.program()).args(&args).current_dir(&dir)
            .env_remove("CLAUDECODE").env_remove("CLAUDE_CODE_ENTRYPOINT")
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
        let mut child = match made {
            Ok(c) => c,
            Err(e) => return tell(format!("{} does not start: {e}", self.who.name())),
        };
        let heard: Arc<Mutex<Vec<Ev>>> = Default::default();
        self.run = Some(Run { chat: id, pid: child.id(), heard: heard.clone(), begun: Instant::now(), stopped: false });
        let (who, wake) = (self.who, self.wake.clone());
        std::thread::spawn(move || {
            if let Some(mut i) = child.stdin.take() {
                let _ = if who == Who::Claude { i.write_all(t.as_bytes()) } else { Ok(()) };
            }
            // its complaints are read beside, else it could wait for that
            let mut err = child.stderr.take();
            let errs = std::thread::spawn(move || {
                let mut s = String::new();
                err.as_mut().map(|e| std::io::Read::read_to_string(e, &mut s));
                s
            });
            let (mut said, mut last) = (false, Instant::now());
            for l in BufReader::new(child.stdout.take().unwrap()).split(b'\n').map_while(Result::ok) {
                let v = hear(who, &String::from_utf8_lossy(&l));
                if v.is_empty() {
                    continue;
                }
                said |= v.iter().any(|e| !matches!(e, Ev::Session(_)));
                if let Ok(mut h) = heard.lock() {
                    h.extend(v);
                }
                // not for every letter
                if last.elapsed() > Duration::from_millis(70) {
                    last = Instant::now();
                    wake();
                }
            }
            let ok = child.wait().is_ok_and(|s| s.success());
            let e = errs.join().unwrap_or_default();
            if let Ok(mut h) = heard.lock() {
                if !ok && !said {
                    let t = e.lines().map(str::trim).filter(|l| !l.is_empty()).next_back().unwrap_or("It stopped without a word");
                    h.push(Ev::Wrong(t.chars().take(300).collect()));
                }
                h.push(Ev::End);
            }
            wake();
        });
        self.sent = Instant::now();
        cue(Cue::Sent);
        self.low.set(true);
        self.build(false);
        self.save(id);
        None
    }
    fn get(&self) -> Reply {
        Some(crate::store::fetch(self.who.program()))
    }
    fn found(&self) -> Vec<String> {
        let t = self.pick.as_ref().map_or("", |p| p.0.as_str()).to_lowercase();
        std::iter::once(String::new()).filter(|_| t.is_empty()).chain(self.models.iter().filter(|m| m.to_lowercase().contains(&t)).cloned()).collect()
    }
    fn take(&mut self, n: usize) {
        if let Some(m) = self.found().into_iter().nth(n) {
            self.model = m;
            cue(Cue::On);
        }
        self.pick = None;
    }
    fn put(&mut self, t: &str) {
        for c in t.chars().filter(|c| *c == '\n' || !c.is_control()) {
            self.typed.insert(self.cur, c);
            self.cur += 1;
        }
    }
    /// The lines of what is being written, and where each begins.
    fn rows(&self, cols: usize) -> Vec<(usize, usize)> {
        let (mut v, mut a, mut n) = (vec![], 0, 0);
        for (i, c) in self.typed.iter().enumerate() {
            if *c == '\n' {
                v.push((a, i));
                (a, n) = (i + 1, 0);
            } else {
                if n == cols {
                    v.push((a, i));
                    (a, n) = (i, 0);
                }
                n += 1;
            }
        }
        v.push((a, self.typed.len()));
        v
    }
}

/// Its own sign: Claude's is a small star whose rays breathe, OpenCode's a row of blocks along which a light runs.
fn sign_of(p: &mut Pen, who: Who, (x, y): (i32, i32), k: f32, moves: bool) {
    let t = if moves && p.d.lively() { (p.d.begun.elapsed().as_secs_f32() * 12.).floor() / 12. } else { 0.3 };
    let (ink, quiet) = (if p.paper { TOP } else { SEL }, p.quiet());
    if who == Who::Claude {
        for r in 0..10 {
            let a = r as f32 * 0.6283 + if moves { t * 0.5 } else { 0. };
            let long = k * (0.78 + 0.22 * (t * 5. + r as f32 * 2.4).sin());
            let n = (long * 1.5) as i32;
            for s in 0..n {
                let d = long * s as f32 / n as f32;
                let w = if k > 12. && d < k * 0.7 { 3 } else if k > 6. { 2 } else { 1 };
                p.c.rect(x + (a.cos() * d) as i32 - w / 2, y + (a.sin() * d) as i32 - w / 2, w, w, ink);
            }
        }
    } else {
        let s = (k * 0.42).max(2.) as i32;
        let run = ((t * 7.) as i32).rem_euclid(10);
        let on = if run < 6 { run } else { 10 - run };
        for i in 0..6 {
            let far = (i - on).abs();
            let c = if !moves && i < 4 || moves && far == 0 { TOP } else if moves && far == 1 { ink } else { quiet };
            let grow = (moves && far == 0) as i32;
            p.c.rect(x + (i - 3) * (s + 2) - grow, y - s / 2 - grow, s + 2 * grow, s + 2 * grow, c);
        }
    }
}

const NEW: usize = 0;
const SEND: usize = 1;
const MODEL: usize = 2;
const WAY: usize = 3;
const PLACE: usize = 4;
const SIGN: usize = 5;
const GET: usize = 6;
const FIELD: usize = 7;
const IDEA: usize = 20;
const CHAT: usize = 100;
const AWAY: usize = 400;
const PICK: usize = 700;
const IDEAS: [&str; 3] = ["What is in this folder?", "Help me plan my week", "Write a small poem about rain"];

impl App for Talk {
    fn name(&self) -> Option<String> {
        Some(self.chat().map_or(self.who.name().into(), |c| c.title.clone()))
    }
    fn least(&self) -> (i32, i32) {
        (230, 130)
    }
    fn tick(&mut self) -> bool {
        let mut new = self.pics.news();
        if new {
            self.page.stale();
        }
        if let Some(m) = self.asked.as_ref().and_then(|a| a.take()) {
            (self.models, self.asked) = (m, None);
            new = true;
        }
        let Some(r) = &self.run else { return new };
        let evs = r.heard.lock().map(|mut h| std::mem::take(&mut *h)).unwrap_or_default();
        if evs.is_empty() {
            return new;
        }
        let (id, stopped) = (r.chat, r.stopped);
        let Some(c) = self.all.iter_mut().find(|c| c.id == id) else { return new };
        let mut end = false;
        for e in evs {
            let Some(s) = c.all.last_mut() else { continue };
            match e {
                Ev::Session(s) => c.session = s,
                Ev::More(t) => match s.parts.last_mut() {
                    Some(Part::Text(l)) => l.push_str(&t),
                    _ => s.parts.push(Part::Text(t)),
                },
                Ev::Whole(t) => match s.parts.last_mut() {
                    // that is what came already
                    Some(Part::Text(l)) if t.starts_with(l.as_str()) || l.ends_with(t.as_str()) => if t.len() > l.len() { *l = t },
                    _ => s.parts.push(Part::Text(t)),
                },
                Ev::Did(n, a) => {
                    s.parts.push(Part::Did(n, a));
                    cue(Cue::Tick);
                }
                Ev::Wrong(t) => {
                    self.out = ["auth", "log in", "login", "sign in"].iter().any(|w| t.to_lowercase().contains(w));
                    if !stopped && !s.parts.iter().any(|p| matches!(p, Part::Text(l) if *l == t)) {
                        s.parts.push(Part::Text(t));
                    }
                    cue(Cue::Wrong);
                }
                Ev::End => {
                    if stopped {
                        s.parts.push(Part::Text("*Stopped.*".into()));
                    }
                    s.when = now();
                    end = true;
                }
            }
        }
        if end {
            if let Some(mut r) = self.run.take() {
                r.pid = 0;
                if r.begun.elapsed().as_secs() > 3 {
                    cue(Cue::Came);
                }
            }
            self.save(id);
        }
        if self.at == Some(id) {
            self.build(false);
        }
        true
    }
    fn since(&self) -> Option<Instant> {
        Some(self.page.since().max(self.opened).max(self.list.since()).max(self.sent))
    }
    fn dances(&self) -> bool {
        self.run.is_some()
    }
    fn loops(&self) -> bool {
        self.chat().is_none()
    }
    fn draw(&self, p: &mut Pen, id: u64, (x, y, w, h): R, front: bool) {
        let (plain, quiet, soft, line, ink) = (p.c.plain(), p.quiet(), p.soft(), p.line(), p.ink());
        let one = (p.c.wide("mm") - p.c.wide("m")).max(1);
        tools(p, (x, y, w));
        tool(p, id, NEW, x + 4, y, "write", false);
        p.c.text(x + 26, y + if plain { 1 } else { 5 }, "New", if p.over(id, NEW) { TOP } else { quiet });
        // what it may do, where, and who answers
        let mut rx = x + w - 4;
        let model = if self.model.is_empty() { "Usual model".into() } else { short(p, self.model.rsplit('/').next().unwrap_or(""), 110) };
        let dir = self.dir.display().to_string().replace(&crate::files::home().display().to_string(), "~");
        let dir = short(p, &dir.rsplit('/').next().map_or(dir.clone(), |d| if dir.len() > 18 { d.into() } else { dir.clone() }), 90);
        for (n, t) in [(MODEL, model.as_str()), (WAY, self.who.ways()[self.way].1), (PLACE, dir.as_str())] {
            let tw = p.c.wide(t) + 9;
            if rx - tw < x + 60 {
                break;
            }
            rx -= tw;
            tool(p, id, n, rx, y, t, n == MODEL && self.pick.is_some() || n == PLACE && self.place.is_some());
            rx -= 4;
        }
        let (y, h) = (y + TOOLS, h - TOOLS);
        // the talks
        let side = if w > 330 { 104 } else { 0 };
        if side > 0 {
            p.c.rect(x, y, side, h, p.ground());
            p.c.rect(x + side - 1, y, 1, h, line);
            p.touch((x, y, side, h), id, 99);
            let (step, fit) = (16, ((h - 6) / 16).max(1) as usize);
            let at = self.all.iter().position(|c| Some(c.id) == self.at);
            let first = (self.list.now().max(0) as usize / 16).min(self.all.len().saturating_sub(fit));
            if let Some(k) = at.filter(|k| *k >= first && *k < first + fit) {
                p.slab((id, "talk"), (x + 4, y + 4 + (k - first) as i32 * step, side - 9, step - 1), if p.paper { LIFT } else { DEEP }, ink);
            }
            for (k, c) in self.all.iter().enumerate().skip(first).take(fit) {
                let ry = p.glide((id, c.id), (y + 4 + (k - first) as i32 * step) as f32, 160.).round() as i32;
                let over = p.over(id, CHAT + k) || p.over(id, AWAY + k);
                let on = Some(k) == at;
                if over && !on {
                    p.c.field(x + 4, ry, side - 9, step - 1, soft, soft, p.round);
                }
                let busy = self.run.as_ref().is_some_and(|r| r.chat == c.id);
                let t = short(p, &c.title, side - 18 - if over || busy { 13 } else { 0 });
                p.c.text(x + 9, ry + if plain { 0 } else { 4 }, &t, if on { TOP } else { quiet });
                p.touch((x, ry, side - 1, step), id, CHAT + k);
                if over && !busy {
                    crate::draw::mark(p, "close", x + side - 17, ry + 4, if p.over(id, AWAY + k) { TOP } else { quiet });
                    p.touch((x + side - 20, ry, 15, step), id, AWAY + k);
                } else if busy && !plain {
                    sign_of(p, Who::Claude, (x + side - 13, ry + 7), 5., true);
                }
            }
            if self.all.is_empty() {
                p.c.text(x + 9, y + 8, "Your talks", quiet);
                p.c.text(x + 9, y + 20, "come here", quiet);
            }
        }
        let (x, w) = (x + side, w - side);
        // what is being written
        let cols = ((w - 46) / one).max(4) as usize;
        let rows = self.rows(cols);
        let lh = if plain { 8 } else { 11 };
        let most = rows.len().min(6);
        let here = rows.iter().rposition(|r| r.0 <= self.cur).unwrap_or(0);
        let top = (here + 1).saturating_sub(most);
        let fh = p.glide((id, "field"), (most as i32 * lh + 10) as f32, 120.).round() as i32;
        let fy = y + h - fh - 6;
        let ph = fy - 5 - y;
        // the talk, or a greeting
        if self.chat().is_some() {
            self.page.draw(p, id, (x, y, w, ph), &self.pics, front);
            let (to, now) = (self.page.end(), self.page.roll.now());
            self.low.set(now + ph >= to - 30);
            if self.running() && self.low.get() {
                let gy = y + ph - 14;
                sign_of(p, self.who, (x + 24, gy), if self.who == Who::Claude { 8. } else { 10. }, true);
                let what = self.chat().and_then(|c| c.all.last()).and_then(|s| s.parts.last());
                let t = match what { None => "Thinking".into(), Some(Part::Did(n, _)) => format!("{n}"), Some(Part::Text(_)) => "Writing".into() };
                let secs = self.run.as_ref().map_or(0, |r| r.begun.elapsed().as_secs());
                let t = if secs > 4 { format!("{t}  {secs} s") } else { t };
                p.c.text(x + 52, gy - 3, &t, quiet);
            }
            if self.out {
                tool(p, id, SIGN, x + w - p.c.wide("Sign in") - 16, fy - 20, "Sign in", true);
            }
        } else {
            let cy = y + ph / 2;
            if ph > 90 && !plain {
                let t = over(p.part(self.opened, 420., 0.));
                sign_of(p, self.who, (x + w / 2, cy - 34), 20. * t, true);
            }
            let hello = if self.have { "What shall we do?".to_string() } else { format!("{} is not on this machine yet", self.who.name()) };
            p.c.middle(x, cy - 2, w, &hello, TOP);
            if !self.have {
                tool(p, id, GET, x + w / 2 - 20, cy + 12, "Get it", true);
            } else if ph > 110 {
                for (k, t) in IDEAS.iter().enumerate() {
                    let u = out(p.part(self.opened, 220., 120. + k as f32 * 70.));
                    if u > 0. {
                        let tw = p.c.wide(t);
                        let (bx, by) = (x + (w - tw) / 2 - 6, cy + 14 + k as i32 * 16 + ((1. - u) * 10.) as i32);
                        let over = p.over(id, IDEA + k);
                        p.c.field(bx, by, tw + 12, 14, if over { soft } else { p.ground() }, if over { ink } else { line }, p.round);
                        p.c.text(bx + 6, by + 3, t, if over { TOP } else { quiet });
                        p.touch((bx, by, tw + 12, 15), id, IDEA + k);
                    }
                }
            }
        }
        // the field
        p.c.rect(x, fy - 5, w, y + h - fy + 5, p.ground());
        p.c.rect(x, fy - 5, w, 1, line);
        p.c.field(x + 6, fy, w - 34, fh, GROUND, if front && self.pick.is_none() && self.place.is_none() { TOP } else { line }, p.round);
        p.touch((x + 6, fy, w - 34, fh), id, FIELD);
        if self.typed.is_empty() {
            let t = short(p, &format!("Say something to {}", self.who.name()), w - 50);
            p.c.text(x + 13, fy + if plain { 0 } else { 6 }, &t, if plain { QUIET } else { quiet });
        }
        for (k, (a, b)) in rows.iter().enumerate().skip(top).take(most) {
            let ly = fy + if plain { 0 } else { 6 } + (k - top) as i32 * lh;
            if ly + 7 > fy + fh {
                break;
            }
            p.c.text(x + 12, ly, &self.typed[*a..*b].iter().collect::<String>(), TOP);
            if k == here && front {
                p.c.rect(x + 12 + (self.cur - a) as i32 * one - 1, ly - 1, if plain { 4 } else { 1 }, 9, TOP);
            }
        }
        // send, or stop
        let (bx, by) = (x + w - 24, y + h - 24);
        let down = (p.push(id, SEND) * 2.) as i32;
        let stop = self.running();
        let full = stop || !self.typed.is_empty();
        p.c.field(bx, by + down, 18, 18 - down, if full { SEL } else { soft }, if p.over(id, SEND) { TOP } else if full { SEL } else { line }, p.round);
        let c = if full { GROUND } else { quiet };
        if stop {
            p.c.rect(bx + 6, by + 6 + down, 6, 6, c);
        } else {
            // the arrow flies off as it is sent
            let fly = (self.sent.elapsed().as_secs_f32() / 0.25).min(1.);
            let up = if self.chat().is_some() && fly < 1. && p.d.lively() { ((1. - fly) * 5.) as i32 } else { 0 };
            for k in 0..4 {
                p.c.rect(bx + 9 - k, by + 4 + k - up + down, 2 * k, 1, c);
            }
            p.c.rect(bx + 8, by + 7 - up + down, 2, 7, c);
        }
        p.touch((bx - 3, by - 3, 24, 24), id, SEND);
        // models to choose from
        if let Some((t, at)) = &self.pick {
            let all = self.found();
            let (lw, step) = (190.min(w - 12), 14);
            let fit = (((ph - 30) / step).max(1) as usize).min(9).min(all.len().max(1));
            let (lx, ly, lh) = (x + w - lw - 5, y + 4, fit as i32 * step + 27);
            p.bare((lx, ly, lw, lh));
            p.c.field(lx, ly, lw, lh, p.ground(), ink, p.round);
            p.touch((lx, ly, lw, lh), id, 98);
            crate::draw::entry(p, (lx + 4, ly + 4, lw - 8), t, if self.asked.is_some() { "One moment" } else { "Which model?" }, true);
            let first = (at + 1).saturating_sub(fit);
            if !all.is_empty() {
                p.slab((id, "model"), (lx + 4, ly + 23 + (at - first) as i32 * step, lw - 8, step - 1), SEL, SEL);
            }
            for (k, m) in all.iter().enumerate().skip(first).take(fit) {
                let ry = ly + 23 + (k - first) as i32 * step;
                let t = short(p, if m.is_empty() { "Usual model" } else { m }, lw - 20);
                p.c.text(lx + 9, ry + 3, &t, if k == *at { GROUND } else if *m == self.model { TOP } else { quiet });
                p.touch((lx + 4, ry, lw - 8, step), id, PICK + k);
            }
        }
        if let Some(t) = &self.place {
            let lw = 220.min(w - 12);
            p.bare((x + w - lw - 5, y + 4, lw, 36));
            p.c.field(x + w - lw - 5, y + 4, lw, 36, p.ground(), ink, p.round);
            crate::draw::entry(p, (x + w - lw - 1, y + 8, lw - 8), t, "In which folder?", true);
            p.c.text(x + w - lw + 4, y + 27, "Enter takes it, Tab completes", quiet);
        }
    }
    fn key(&mut self, c: Code, m: u8) -> Reply {
        let typed = match c { Code::Char(l) if m & !SHIFT == 0 => Some(l), _ => None };
        if let Some((t, at)) = &mut self.pick {
            match c {
                Code::Esc => self.pick = None,
                Code::Up => *at = at.saturating_sub(1),
                Code::Down => *at += 1,
                Code::Enter => {
                    let n = *at;
                    self.take(n);
                }
                Code::Back => (_, *at) = (t.pop(), 0),
                _ => if let Some(l) = typed { t.push(l); *at = 0 },
            }
            let most = self.found().len().saturating_sub(1);
            if let Some(p) = &mut self.pick {
                p.1 = p.1.min(most);
            }
            return None;
        }
        if let Some(t) = &mut self.place {
            match c {
                Code::Esc => self.place = None,
                Code::Back => _ = t.pop(),
                Code::Tab => {
                    let p = full(t);
                    let (dir, start) = if t.ends_with('/') { (p.clone(), String::new()) } else { (p.parent().map(PathBuf::from).unwrap_or_default(), p.file_name().unwrap_or_default().to_string_lossy().to_string()) };
                    let mut v: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.starts_with(&start) && (!n.starts_with('.') || start.starts_with('.'))).collect();
                    v.sort();
                    if let Some(n) = v.first() {
                        t.push_str(&n[start.len()..]);
                        t.push('/');
                    }
                }
                Code::Enter => {
                    let p = full(t);
                    if !p.is_dir() {
                        return tell("There is no such folder");
                    }
                    self.place = None;
                    if p != self.dir {
                        // a talk stays where it began
                        self.dir = p;
                        if self.at.is_some() {
                            self.at = None;
                            self.build(true);
                        }
                    }
                }
                _ => if let Some(l) = typed { t.push(l) },
            }
            return None;
        }
        let ctrl = m & (CTRL | CMD) != 0;
        match c {
            Code::Char('n') if ctrl => self.open(None),
            Code::Char('m') if ctrl => self.pick = Some((String::new(), 0)),
            Code::Char('p') if ctrl => return self.click(WAY, (0, 0), false),
            Code::Char('o') if ctrl => return self.click(PLACE, (0, 0), false),
            Code::Char('u') if ctrl => (self.typed, self.cur) = (vec![], 0),
            Code::Char('j') if ctrl => self.put("\n"),
            Code::Char('c') if ctrl => self.stop(),
            Code::Enter if m & (SHIFT | ALT) != 0 => self.put("\n"),
            Code::Enter => return self.send(),
            Code::Esc => if self.running() { self.stop() },
            Code::Back if self.cur > 0 => {
                self.cur -= 1;
                self.typed.remove(self.cur);
            }
            Code::Delete if self.cur < self.typed.len() => _ = self.typed.remove(self.cur),
            Code::Left => self.cur = self.cur.saturating_sub(1),
            Code::Right => self.cur = (self.cur + 1).min(self.typed.len()),
            Code::Home => self.cur = 0,
            Code::End => self.cur = self.typed.len(),
            Code::Up | Code::Down if ctrl => {
                let k = self.all.iter().position(|c| Some(c.id) == self.at);
                let to = match (k, c == Code::Down) { (None, true) => Some(0), (None, _) => None, (Some(k), true) => Some((k + 1).min(self.all.len().saturating_sub(1))), (Some(k), _) => k.checked_sub(1) };
                let to = to.and_then(|k| self.all.get(k)).map(|c| c.id);
                self.open(to);
            }
            Code::Up => self.page.roll.by(-44),
            Code::Down => self.page.roll.by(44),
            Code::PageUp => self.page.leap(-1),
            Code::PageDown => self.page.leap(1),
            _ => if let Some(l) = typed { self.put(&l.to_string()) },
        }
        None
    }
    fn paste(&mut self, t: &str) {
        match (&mut self.place, &mut self.pick) {
            (Some(p), _) => p.push_str(t.trim()),
            (_, Some(p)) => p.0.push_str(t.trim()),
            _ => self.put(&t.replace("\r\n", "\n").replace('\r', "\n")),
        }
    }
    fn glides(&self) -> bool {
        true
    }
    fn wheel(&mut self, down: bool) {
        self.page.roll.by(if down { 44 } else { -44 });
    }
    fn click(&mut self, n: usize, _: (i32, i32), _: bool) -> Reply {
        if self.pick.is_some() && !(PICK..PICK + 400).contains(&n) && n != 98 {
            self.pick = None;
            if n == MODEL {
                return None;
            }
        }
        match n {
            NEW => self.open(None),
            SEND if self.running() => self.stop(),
            SEND => return self.send(),
            MODEL => self.pick = Some((String::new(), 0)),
            WAY => {
                self.way = (self.way + 1) % 3;
                cue(Cue::Drop);
                return tell(match self.who.ways()[self.way].1 { "Reads" => "It reads, and changes nothing", "Writes" => "It may change files in its folder", "Plans" => "It makes a plan first", _ => "It does everything without asking" });
            }
            PLACE => self.place = if self.place.is_some() { None } else { Some(format!("{}/", self.dir.display().to_string().trim_end_matches('/').replacen(&crate::files::home().display().to_string(), "~", 1))) },
            SIGN => {
                self.out = false;
                return Some(Say::Shell("Sign in".into(), if self.who == Who::Claude { "claude auth login" } else { "opencode auth login" }.into()));
            }
            GET => return self.get(),
            _ if (IDEA..IDEA + 3).contains(&n) => {
                (self.typed, self.cur) = (vec![], 0);
                self.put(IDEAS[n - IDEA]);
                cue(Cue::Pop);
            }
            _ if (PICK..PICK + 300).contains(&n) => self.take(n - PICK),
            _ if (AWAY..PICK).contains(&n) => if let Some(c) = self.all.get(n - AWAY) { return self.forget(c.id) },
            _ if (CHAT..AWAY).contains(&n) => if let Some(c) = self.all.get(n - CHAT) { let id = c.id; self.open(Some(id)) },
            _ if n > GOES => if let Some(u) = self.links.get(n - GOES).filter(|u| u.starts_with("http")) { return Some(Say::Web(u.clone())) },
            _ => {}
        }
        None
    }
}
fn full(t: &str) -> PathBuf {
    match t.strip_prefix('~') {
        Some(r) => crate::files::home().join(r.trim_start_matches('/')),
        None => t.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_claude_says() {
        let c = |l: &str| hear(Who::Claude, l);
        assert_eq!(c(r#"{"type":"system","subtype":"init","session_id":"a1"}"#), [Ev::Session("a1".into())]);
        assert_eq!(c(r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"He"}}}"#), [Ev::More("He".into())]);
        assert_eq!(c(r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Hello"},{"type":"tool_use","name":"Read","input":{"file_path":"/a/b"}}]}}"#), [Ev::Whole("Hello".into()), Ev::Did("Read".into(), "/a/b".into())]);
        assert_eq!(c(r#"{"type":"result","is_error":true,"result":"Failed to authenticate"}"#), [Ev::Wrong("Failed to authenticate".into())]);
        for odd in ["", "null", "[]", "{}", r#"{"type":"assistant"}"#, "no json"] {
            assert!(c(odd).is_empty() && hear(Who::Open, odd).is_empty());
        }
    }
    #[test]
    fn what_opencode_says() {
        let v = hear(Who::Open, r#"{"type":"tool_use","sessionID":"s","part":{"tool":"read","state":{"input":{"path":"/x"}}}}"#);
        assert_eq!(v, [Ev::Session("s".into()), Ev::Did("read".into(), "/x".into())]);
        assert_eq!(hear(Who::Open, r#"{"type":"text","sessionID":"s","part":{"text":"**hi**"}}"#)[1], Ev::Whole("**hi**".into()));
    }
}
