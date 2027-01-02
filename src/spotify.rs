//! Spotify. The music comes from Spotify's own player for web pages (tuner.rs), which plays into the desktop's mixer, so it
//! is heard wherever the desktop is heard. Where no Firefox can do that, from `librespot`, which Spotify no longer lets
//! play for many accounts. What there is is asked from `spotify_player`, which runs unseen.
//! Nobody's password is ever seen here: one signs in on Spotify's own page.

use std::{
    cell::{Cell, RefCell},
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

use serde_json::{json, Value};

use crate::{
    apps::{App, Reply, Say},
    desk::Media,
    draw::{entry, short, tool, tools, Pen, TOOLS},
    keys::{Code, ALT, CTRL, SHIFT},
    kit::{self, cache, keep, name_of, on_path, run_for, Later, Pics},
    motion::{out, R},
    music::{dance, hands, hint, record, said},
    page::{span, Block, Key, Page, ALBUM, GOES, LIKE, MAKER, PLAY},
    sound::{cue, Cue, Voice},
    theme::*,
    tuner::Tuner,
    viewer::Wake,
};

const NAME: &str = "PaperDesk";
const PORT: u16 = 7433;

fn home() -> PathBuf {
    crate::apps::home().join("spotify")
}
fn kept() -> PathBuf {
    home().join("login")
}
/// Its own settings, away from those of somebody who uses the program by itself.
fn settle() {
    let t = format!("# Written by PaperDesk.\nclient_port = {PORT}\nenable_streaming = \"Never\"\nenable_notify = false\nenable_media_control = false\nenable_cover_image_cache = false\napp_refresh_duration_in_ms = 5000\nplayback_refresh_duration_in_ms = 0\n");
    let to = home().join("app.toml");
    if std::fs::read_to_string(&to).ok().as_ref() != Some(&t) {
        keep(&to, t.as_bytes());
    }
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::create_dir_all(kept());
    let _ = std::fs::set_permissions(kept(), std::fs::Permissions::from_mode(0o700));
}
fn signed_in() -> bool {
    std::fs::read(kept().join("credentials.json")).is_ok_and(|b| serde_json::from_slice::<Value>(&b).is_ok()) && token().is_some()
}
/// What the program keeps from signing in, renewed by it.
fn token() -> Option<String> {
    pass().map(|p| p.0)
}
/// And whether it still lets one in.
fn pass() -> Option<(String, bool)> {
    let all = std::fs::read_dir(kept()).ok()?.flatten().filter(|f| f.file_name().to_string_lossy().ends_with("_token.json"));
    let f = all.max_by_key(|f| f.metadata().and_then(|m| m.modified()).ok())?;
    let v: Value = serde_json::from_slice(&std::fs::read(f.path()).ok()?).ok()?;
    let age = f.metadata().and_then(|m| m.modified()).ok()?.elapsed().map_or(0, |a| a.as_secs());
    Some((v["access_token"].as_str()?.to_string(), age + 120 < v["expires_in"].as_u64().unwrap_or(3600)))
}
fn fresh() -> Option<String> {
    match pass()? {
        (t, true) => Some(t),
        // any question makes the program get a new one
        _ => {
            let _ = ask(&["get", "key", "devices"]);
            token()
        }
    }
}
/// Asks Spotify itself. What is secret goes in by the back door, not in the list of programs.
fn api(how: &str, at: &str, body: Option<Value>) -> Result<Value, String> {
    let t = fresh().ok_or("not signed in")?;
    let mut c = format!("url = \"https://api.spotify.com/v1/{at}\"\nrequest = \"{how}\"\nheader = \"Authorization: Bearer {t}\"\nheader = \"Content-Type: application/json\"\nwrite-out = \"\\n%{{http_code}}\"\n");
    if how != "GET" {
        c += &format!("data = {}\n", json!(body.map_or(String::new(), |b| b.to_string())));
    }
    let b = kit::run("curl", &["-sS", "--max-time", "10", "-K", "-"], Some(c.as_bytes()))?;
    let b = String::from_utf8_lossy(&b);
    let (b, code) = b.rsplit_once('\n').unwrap_or(("", &b));
    let v = serde_json::from_str::<Value>(b).unwrap_or(Value::Null);
    if code.starts_with('2') {
        Ok(v)
    } else {
        Err(v["error"]["message"].as_str().map_or(format!("no answer ({code})"), |m| m.trim_start_matches("Player command failed: ").into()))
    }
}
/// The songs one likes, from Spotify itself: as one answer from the program it is too long, and comes in pieces.
fn liked() -> Result<Value, String> {
    let page = |n: usize| api("GET", &format!("me/tracks?limit=50&offset={}", n * 50), None);
    let first = page(0)?;
    let pages = (first["total"].as_u64().unwrap_or(0) as usize).div_ceil(50).min(60);
    let mut all: Vec<Value> = vec![first];
    // a few at once
    for from in (1..pages).step_by(4) {
        let some: Vec<_> = std::thread::scope(|s| {
            let t: Vec<_> = (from..(from + 4).min(pages)).map(|n| s.spawn(move || page(n).or_else(|_| {
                std::thread::sleep(Duration::from_secs(1));
                page(n)
            }))).collect();
            t.into_iter().map(|t| t.join().unwrap_or_else(|_| Err(String::new()))).collect()
        });
        for p in some {
            all.push(p?);
        }
    }
    let slim = |t: &Value| json!({ "id": t["id"], "name": t["name"], "duration_ms": t["duration_ms"], "artists": t["artists"].as_array().map(|a| a.iter().map(|a| json!({ "id": a["id"], "name": a["name"] })).collect::<Vec<_>>()), "album": { "id": t["album"]["id"], "name": t["album"]["name"] } });
    Ok(all.iter().flat_map(|p| p["items"].as_array().map_or(&[][..], |v| v)).map(|i| slim(&i["track"])).collect::<Vec<_>>().into())
}
/// Songs like these, chosen by Spotify. It wants up to five songs, or a band, to start from.
fn radio(t: &str, i: &str) -> Result<Value, String> {
    let (me, seed, first) = match t {
        "track" => {
            let me = api("GET", &format!("tracks/{i}"), None)?;
            (me.clone(), format!("seed_tracks={i}"), vec![me])
        }
        "artist" => (api("GET", &format!("artists/{i}"), None)?, format!("seed_artists={i}"), vec![]),
        _ => {
            let v = ask(&["get", "item", t, "--id", i])?;
            let all = inside(&v, "tracks").and_then(|a| a.as_array()).map_or(vec![], |a| a.iter().map(id).filter(|i| !i.is_empty()).take(5).collect::<Vec<_>>());
            if all.is_empty() {
                return Err("there is no song to start from".into());
            }
            (inside(&v, t).unwrap_or(&v).clone(), format!("seed_tracks={}", all.join(",")), vec![])
        }
    };
    let v = api("GET", &format!("recommendations?limit=50&{seed}"), None)?;
    let mut all = first;
    all.extend(v["tracks"].as_array().cloned().unwrap_or_default().into_iter().filter(|t| id(t) != i));
    if all.len() < 2 {
        return Err("Spotify knows no songs like this".into());
    }
    Ok(json!({ "name": me["name"], "cover": id(&all[0]["album"]), "songs": all }))
}
static COMES: AtomicBool = AtomicBool::new(false);
fn ask(args: &[&str]) -> Result<Value, String> {
    let (c, l) = (home(), kept());
    let (c, l) = (c.to_string_lossy(), l.to_string_lossy());
    let mut a = vec!["-c", &*c, "-C", &*l];
    a.extend(args);
    // the one that runs all the time has to have its door first: two that open it at once are in each other's way
    let begun = Instant::now();
    while COMES.load(SeqCst) && begun.elapsed().as_secs() < 8 {
        if std::net::UdpSocket::bind(("127.0.0.1", PORT)).is_err() {
            COMES.store(false, SeqCst);
        } else {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    COMES.store(false, SeqCst);
    // and none is waited for without end
    let b = run_for("spotify_player", &a, None, Some(Duration::from_secs(15))).map_err(|e| e.trim_start_matches("Error: ").trim_start_matches("Bad request: ").to_string())?;
    Ok(serde_json::from_slice(&b).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&b).into())))
}

// what plays ----------------------------------------------------------------------------------------------------------
#[derive(Clone, Default, PartialEq)]
pub struct Now {
    id: String,
    title: String,
    by: String,
    plays: bool,
    at: f64,
    long: f64,
    cover: String,
    mix: bool,
    /// 0 no, 1 the list, 2 this song
    again: u8,
    /// out of which list
    list: String,
    /// of 100, where it is known
    loud: Option<u32>,
    /// the loudspeaker it comes from
    on: String,
}
fn now_of(v: &Value) -> Option<Now> {
    let i = &v["item"];
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let title = s(&i["name"]);
    if title.is_empty() {
        return None;
    }
    let cover = [&i["album"]["images"], &i["images"]].iter().find_map(|l| l.as_array()?.iter().find(|i| i["width"].as_i64().unwrap_or(0) < 400).or(l.as_array()?.first())?["url"].as_str()).unwrap_or("").to_string();
    Some(Now {
        id: s(&i["id"]).rsplit(':').next().unwrap_or("").into(),
        title,
        by: names(&i["artists"]),
        plays: v["is_playing"] == true,
        at: v["progress_ms"].as_f64().unwrap_or(0.) / 1000.,
        long: i["duration_ms"].as_f64().unwrap_or(0.) / 1000.,
        cover,
        mix: v["shuffle_state"] == true,
        again: match v["repeat_state"].as_str() { Some("context") => 1, Some("track") => 2, _ => 0 },
        list: s(&v["context"]["uri"]),
        loud: v["device"]["volume_percent"].as_u64().map(|v| v as u32),
        on: s(&v["device"]["name"]),
    })
}
fn names(v: &Value) -> String {
    v.as_array().map_or(String::new(), |a| a.iter().filter_map(|a| a["name"].as_str()).collect::<Vec<_>>().join(", "))
}

enum Order {
    Look,
    Do(Vec<String>),
    /// this song of that list, and then what comes after it
    From(String, String),
    /// a list from its beginning, or mixed
    All(String, bool),
    /// how, where, and what is said when it is done
    /// what is heard goes on, here
    Here,
    Ask(&'static str, String, &'static str),
}
struct Shared {
    now: Mutex<(Option<Now>, Instant, bool)>,
    trouble: Mutex<Option<String>>,
    /// until when somebody wants to know, in seconds since the start
    wanted: AtomicU64,
    /// the page that plays; the number Spotify knows it by; whether it is the one that plays now
    tuner: Mutex<Option<Tuner>>,
    device: Mutex<Option<String>>,
    ours: AtomicBool,
    over: AtomicBool,
    done: Mutex<Option<&'static str>>,
}
impl Shared {
    fn new(n: Instant) -> Shared {
        Shared { now: Mutex::new((None, n, false)), trouble: Mutex::new(None), wanted: AtomicU64::new(0), tuner: Mutex::new(None), device: Mutex::new(None), ours: AtomicBool::new(false), over: AtomicBool::new(false), done: Mutex::new(None) }
    }
    fn wrong(&self, t: String) {
        if let Ok(mut w) = self.trouble.lock() {
            *w = Some(t);
        }
    }
    /// What the page says.
    fn heard(&self, k: &str, v: &str) {
        match k {
            "ready" => _ = self.device.lock().map(|mut d| *d = Some(v.into())),
            "away" => _ = self.device.lock().map(|mut d| *d = None),
            "wrong" => self.wrong(plainly(v)),
            "state" => {
                let n = serde_json::from_str::<Value>(v).ok().and_then(|v| said_by(&v));
                let was = self.ours.swap(n.is_some(), SeqCst);
                if n.is_none() && !was {
                    return;
                }
                crate::sound::hear(crate::sound::SPOTIFY, n.as_ref().is_some_and(|n| n.plays));
                if let Ok(mut g) = self.now.lock() {
                    *g = (n, Instant::now(), true);
                }
            }
            _ => {}
        }
    }
    fn tell(&self, w: &str) -> bool {
        self.ours.load(SeqCst) && self.tuner.lock().is_ok_and(|t| t.as_ref().map(|t| t.tell(w)).is_some())
    }
    fn close(&self) {
        let t = self.tuner.lock().ok().and_then(|mut t| t.take());
        self.ours.store(false, SeqCst);
        let _ = self.device.lock().map(|mut d| *d = None);
        if t.is_some() {
            crate::sound::hear(crate::sound::SPOTIFY, false);
        }
    }
}
fn said_by(v: &Value) -> Option<Now> {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    v.is_object().then(|| Now { id: s("id"), title: s("title"), by: s("by"), plays: v["plays"] == true && v["loads"] != true, at: v["at"].as_f64().unwrap_or(0.), long: v["long"].as_f64().unwrap_or(0.), cover: s("cover"), mix: v["mix"] == true, again: v["again"].as_u64().unwrap_or(0).min(2) as u8, list: s("list"), loud: None, on: NAME.into() })
}
pub struct Player {
    pub trouble: Option<String>,
    /// something was done that cannot be seen
    pub done: Option<&'static str>,
    wake: Wake,
    to: Option<mpsc::Sender<Order>>,
    shared: Arc<Shared>,
    begun: Instant,
    now: Option<Now>,
    seen: Instant,
    pub since: Instant,
    speaker: Option<Voice>,
    unseen: Option<Box<dyn portable_pty::Child + Send + Sync>>,
    hold: Option<Box<dyn portable_pty::MasterPty + Send>>,
    tried: Instant,
    /// of 100
    loud: u32,
}
pub type Spots = Rc<RefCell<Player>>;
impl Drop for Player {
    fn drop(&mut self) {
        if let Some(mut c) = self.unseen.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.shared.over.store(true, SeqCst);
        self.shared.close();
    }
}
impl Player {
    pub fn shared(wake: Wake) -> Spots {
        let n = Instant::now();
        Rc::new(RefCell::new(Player {
            trouble: None, wake, to: None, shared: Arc::new(Shared::new(n)), done: None, begun: n, now: None, seen: n, since: n, speaker: None, unseen: None, hold: None, tried: n, loud: 100,
        }))
    }
    pub fn media(&self) -> Option<Media> {
        let n = self.now.as_ref()?;
        Some(Media { title: n.title.clone(), by: n.by.clone(), plays: n.plays, at: self.place(), long: n.long, cover: (!n.cover.is_empty()).then(|| n.cover.clone()), app: "@spotify" })
    }
    fn place(&self) -> f64 {
        let Some(n) = &self.now else { return 0. };
        (n.at + if n.plays { self.seen.elapsed().as_secs_f64() } else { 0. }).min(n.long)
    }
    fn tell(&self, o: Order) {
        if let Some(t) = &self.to {
            let _ = t.send(o);
        }
    }
    fn say(&self, w: &[&str]) {
        self.tell(Order::Do(w.iter().map(|s| s.to_string()).collect()));
    }
    /// What is clicked shows at once; whether it is so comes a moment later.
    pub fn order(&mut self, what: &str) {
        let Some(n) = &mut self.now else { return };
        n.at = (n.at + if n.plays { self.seen.elapsed().as_secs_f64() } else { 0. }).min(n.long);
        self.seen = Instant::now();
        let w = match what {
            "toggle" => if n.plays { "pause" } else { "play" },
            w => w,
        };
        match w {
            "play" => n.plays = true,
            "pause" => n.plays = false,
            _ => n.at = 0.,
        }
        if w == "play" && !self.shared.ours.load(SeqCst) {
            // without a word about where, it would go on wherever Spotify was heard last
            self.tell(Order::Here);
        } else if !self.shared.tell(w) {
            let how = if matches!(w, "play" | "pause") { "PUT" } else { "POST" };
            self.tell(Order::Ask(how, format!("me/player/{w}"), ""));
        }
    }
    pub fn seek(&mut self, to: f64) {
        if let Some(n) = &mut self.now {
            (n.at, self.seen) = (to, Instant::now());
        }
        let ms = (to.max(0.) * 1000.) as i64;
        if !self.shared.tell(&format!("seek {ms}")) {
            self.tell(Order::Ask("PUT", format!("me/player/seek?position_ms={ms}"), ""));
        }
    }
    fn volume(&mut self, v: u32, last: bool) {
        self.loud = v.min(100);
        if !self.shared.tell(&format!("volume {}", self.loud)) && last {
            self.tell(Order::Ask("PUT", format!("me/player/volume?volume_percent={}", self.loud), ""));
        }
    }
    /// What is heard: the song, the list it is from, and whether it goes on.
    fn heard(&self) -> (String, String, bool) {
        self.now.as_ref().map_or_else(Default::default, |n| (n.id.clone(), n.list.clone(), n.plays))
    }
    /// As long as it runs, every question is answered at once; one that ended is started again.
    fn runs(&mut self) {
        if self.unseen.as_mut().is_some_and(|c| !matches!(c.try_wait(), Ok(None))) && self.tried.elapsed().as_secs() > 5 {
            self.unseen = None;
        }
        if self.unseen.is_none() {
            self.tried = Instant::now();
            // as long as it runs, every question is answered at once
            if let Some(p) = on_path("spotify_player") {
                let pty = portable_pty::native_pty_system().openpty(portable_pty::PtySize { rows: 24, cols: 80, pixel_width: 0, pixel_height: 0 });
                if let Ok(pty) = pty {
                    let mut c = portable_pty::CommandBuilder::new(p);
                    c.args(["-c", &*home().to_string_lossy(), "-C", &*kept().to_string_lossy()]);
                    c.env("TERM", "xterm-256color");
                    self.unseen = pty.slave.spawn_command(c).ok();
                    COMES.store(self.unseen.is_some(), SeqCst);
                    let mut say = pty.master.take_writer().ok();
                    if let Ok(mut r) = pty.master.try_clone_reader() {
                        std::thread::spawn(move || {
                            let mut b = [0u8; 8192];
                            while let Some(n) = r.read(&mut b).ok().filter(|n| *n > 0) {
                                // it asks where its cursor is, and without an answer it gives up
                                if let (true, Some(w)) = (b[..n].windows(4).any(|w| w == b"\x1b[6n"), &mut say) {
                                    let _ = w.write_all(b"\x1b[1;1R").and_then(|_| w.flush());
                                }
                            }
                        });
                    }
                    self.hold = Some(pty.master);
                }
            }
        }
    }
    /// The app is open: everything it needs starts, if it does not run already.
    fn open(&mut self) {
        settle();
        self.shared.wanted.store(self.begun.elapsed().as_secs() + 20, SeqCst);
        // without somebody signed in it would only wait to be found
        if self.speaker.is_none() && signed_in() && crate::tuner::firefox().is_none() {
            if let Some(p) = on_path("librespot") {
                let (l, mut c) = (kept(), Command::new(p));
                // it is found through the account. Were it to call out on the network as well, it would do so in the
                // machine's own name, and the machine would take it for another one and call itself "-2"
                c.args(["--name", NAME, "--backend", "pipe", "--format", "S16", "--bitrate", "320", "--device-type", "speaker", "--initial-volume", "100", "--disable-audio-cache", "--quiet", "--disable-discovery", "--system-cache"]).arg(&l);
                self.speaker = Voice::at_rate(c, 44_100, 0.35, || {});
            }
        }
        if !signed_in() {
            return;
        }
        self.runs();
        if self.to.is_none() {
            let (tx, rx) = mpsc::channel();
            (self.to, self.seen) = (Some(tx), Instant::now());
            let (s, wake, begun) = (self.shared.clone(), self.wake.clone(), self.begun);
            std::thread::spawn(move || watch(&rx, &s, &wake, begun));
        }
    }
    pub fn tick(&mut self) -> bool {
        if self.to.is_some() {
            self.runs();
        }
        if let Ok(mut t) = self.shared.trouble.try_lock() {
            if t.is_some() {
                self.trouble = t.take();
            }
        }
        if let Ok(mut t) = self.shared.done.try_lock() {
            if t.is_some() {
                self.done = t.take();
            }
        }
        let new = match self.shared.now.try_lock() {
            Ok(mut g) if g.2 => {
                g.2 = false;
                Some((g.0.clone(), g.1))
            }
            _ => None,
        };
        // a loudspeaker that ended is started again when it is wanted
        if self.speaker.as_ref().is_some_and(|v| v.s.ended()) {
            self.speaker = None;
        }
        let Some((n, when)) = new else { return false };
        let other = n.as_ref().map(|n| &n.id) != self.now.as_ref().map(|n| &n.id);
        if other {
            self.since = Instant::now();
        }
        let change = other || n.as_ref().map(|n| (n.plays, n.mix, n.again)) != self.now.as_ref().map(|n| (n.plays, n.mix, n.again));
        // elsewhere it is as loud as it is there
        let there = n.as_ref().filter(|n| n.on != NAME).and_then(|n| n.loud);
        if let Some(v) = there {
            self.loud = v;
        } else if self.now.as_ref().is_some_and(|o| o.on != NAME) {
            self.loud = 100;
        }
        (self.now, self.seen) = (n, when);
        change
    }
}
/// Starts the page that plays, if there is none, and waits until Spotify knows it.
fn ready(s: &Arc<Shared>, wake: &Wake, wait: bool) -> Result<String, String> {
    let alive = s.tuner.lock().is_ok_and(|mut t| t.as_mut().is_some_and(|t| !t.ended()));
    if !alive {
        s.close();
        let f = crate::tuner::firefox().ok_or("This needs Firefox")?;
        let (h, w) = (Arc::downgrade(s), wake.clone());
        let t = Tuner::start(&f, &home().join("player"), fresh, Arc::new(move |k, v| {
            if let Some(s) = h.upgrade() {
                s.heard(k, v);
                w();
            }
        }));
        let t = t.map_err(|e| format!("The player does not start: {e}"))?;
        if s.over.load(SeqCst) {
            return Err(String::new());
        }
        if let Ok(mut to) = s.tuner.lock() {
            *to = Some(t);
        }
    }
    let begun = Instant::now();
    loop {
        if let Some(d) = s.device.lock().ok().and_then(|d| d.clone()) {
            return Ok(d);
        }
        if !wait || s.over.load(SeqCst) {
            return Err(String::new());
        }
        if begun.elapsed().as_secs() > 45 {
            return Err("The player does not get ready".into());
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}
/// Beside everything: does what was ordered, one after the other, and looks what plays.
fn watch(rx: &mpsc::Receiver<Order>, s: &Arc<Shared>, wake: &Wake, begun: Instant) {
    let (mut next, mut first, mut idle) = (Instant::now(), true, Instant::now());
    let page = crate::tuner::firefox().is_some();
    if page {
        let _ = ready(s, wake, false);
    }
    // where it plays: where it plays already, and else here
    let device = |s: &Arc<Shared>| -> Result<String, String> {
        if s.now.lock().is_ok_and(|n| n.0.as_ref().is_some_and(|n| n.plays && n.on != NAME)) {
            return Ok(String::new());
        }
        if page {
            // on a small computer this takes a while: then one hears why it is still quiet
            if s.device.lock().is_ok_and(|d| d.is_none()) {
                let _ = s.done.lock().map(|mut d| *d = Some("The player gets ready, then it plays"));
                wake();
            }
            return ready(s, wake, true).map(|d| format!("?device_id={d}"));
        }
        if s.now.lock().is_ok_and(|n| n.0.is_none()) {
            ask(&["connect", "--name", NAME])?;
            std::thread::sleep(Duration::from_millis(700));
        }
        Ok(String::new())
    };
    loop {
        let order = match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(o) => o,
            Err(mpsc::RecvTimeoutError::Timeout) => Order::Look,
            Err(_) => return,
        };
        let r = match &order {
            Order::Look => Ok(Value::Null),
            Order::Here if page => ready(s, wake, true).and_then(|d| api("PUT", "me/player", Some(json!({ "device_ids": [d], "play": true })))),
            Order::Here => api("PUT", "me/player/play", None),
            Order::Do(a) => {
                let go = if a.get(1).is_some_and(|a| a == "start") {
                    // it starts where Spotify plays last: that is to be here
                    device(s).and_then(|d| match d.strip_prefix("?device_id=") {
                        Some(d) if !s.ours.load(SeqCst) => api("PUT", "me/player", Some(json!({ "device_ids": [d], "play": false }))),
                        _ => Ok(Value::Null),
                    })
                } else {
                    Ok(Value::Null)
                };
                go.and_then(|_| ask(&a.iter().map(|s| s.as_str()).collect::<Vec<_>>()))
            }
            Order::From(list, song) => device(s).and_then(|d| api("PUT", &format!("me/player/play{d}"), Some(from(list, song)))),
            Order::All(list, mix) => device(s).and_then(|d| {
                let _ = api("PUT", &format!("me/player/shuffle{}{}state={mix}", d, if d.is_empty() { '?' } else { '&' }), None);
                api("PUT", &format!("me/player/play{d}"), Some(json!({ "context_uri": list })))
            }),
            Order::Ask(how, at, _) => api(how, at, None),
        };
        match (r, &order) {
            (Err(e), _) if !e.is_empty() => {
                s.wrong(plainly(&e));
                wake();
            }
            (Ok(_), Order::Ask(_, _, t)) if !t.is_empty() => {
                let _ = s.done.lock().map(|mut d| *d = Some(t));
                wake();
            }
            _ => {}
        }
        if !matches!(order, Order::Look) {
            // it takes a moment until Spotify knows it itself
            (next, first) = (Instant::now() + Duration::from_millis(450), true);
            continue;
        }
        let wanted = s.wanted.load(SeqCst) > begun.elapsed().as_secs();
        let plays = s.now.lock().is_ok_and(|n| n.0.as_ref().is_some_and(|n| n.plays));
        // the page says by itself what it does: then nobody has to be asked
        let ours = s.ours.load(SeqCst);
        if !ours && (wanted || plays || first) {
            let v = api("GET", "me/player", None);
            if let (Ok(v), Ok(mut g)) = (v, s.now.lock()) {
                // unless the page began meanwhile
                if !s.ours.load(SeqCst) {
                    *g = (now_of(&v), Instant::now(), true);
                    drop(g);
                    wake();
                }
            }
        }
        if wanted || plays {
            idle = Instant::now();
            if ours && plays {
                crate::sound::mend();
            }
            if page && wanted {
                let _ = ready(s, wake, false);
            }
        } else if idle.elapsed().as_secs() > 300 {
            s.close();
        }
        next = Instant::now() + Duration::from_millis(if ours && plays { 2000 } else if ours { 8000 } else if first { 1200 } else if plays || wanted { 5000 } else { 15_000 });
        first = false;
    }
}
fn plainly(e: &str) -> String {
    let l = e.to_lowercase();
    if l.contains("premium") {
        "Spotify lets only Premium accounts do that".into()
    } else if l.contains("restriction") {
        "Spotify does not allow that just now".into()
    } else if l.contains("no active device") || l.contains("no device") || l.contains("no playback") {
        "Nothing plays yet: choose a song".into()
    } else {
        format!("Spotify: {}", e.chars().take(70).collect::<String>())
    }
}
/// A list from one of its songs on.
fn from(list: &str, song: &str) -> Value {
    if list.starts_with("spotify:") {
        json!({ "context_uri": list, "offset": { "uri": format!("spotify:track:{song}") } })
    } else {
        json!({ "uris": list.split(' ').skip_while(|i| *i != song).take(100).map(|i| format!("spotify:track:{i}")).collect::<Vec<_>>() })
    }
}

// pages ---------------------------------------------------------------------------------------------------------------
#[derive(Clone, PartialEq, Debug)]
enum Place {
    Home,
    Liked,
    Lists,
    Albums,
    People,
    Next,
    Words(String),
    Thing(&'static str, String), // playlist, album, artist
    /// songs like this one, or like those of a playlist, album, artist
    Radio(&'static str, String),
    Find(String),
    /// before one has searched: kinds of music
    Browse,
    Speakers,
}
#[derive(Clone, PartialEq, Debug)]
enum Go {
    To(Place),
    Play(&'static str, String, bool),
    /// out of which list; its album and who made it
    Song(String, String, String, String),
    Radio(&'static str, String),
    Liked(bool),
    Speaker(String),
    /// what the library shows
    Only(usize),
    /// what else can be done with it
    Menu(&'static str, String),
    /// into which list this song is to go
    Into(String),
}
type Made = (Vec<Block>, Vec<Go>);
fn key(p: &Place) -> String {
    format!("{p:?}")
}
fn fetch(p: &Place) -> Result<Value, String> {
    let k = |k: &str| ask(&["get", "key", k]);
    Ok(match p {
        Place::Home => std::thread::scope(|s| {
            let [a, b, c] = ["user-playlists", "user-saved-albums", "user-top-tracks"].map(|n| s.spawn(move || k(n))).map(|h| h.join().unwrap_or(Err("".into())));
            // what was heard last, each album once
            let last = api("GET", "me/player/recently-played?limit=50", None).unwrap_or_default();
            let mut seen = std::collections::HashSet::new();
            let last: Vec<Value> = last["items"].as_array().map_or(&[][..], |v| v).iter().map(|i| i["track"]["album"].clone()).filter(|a| seen.insert(id(a))).collect();
            a.map(|a| json!({ "lists": a, "albums": b.unwrap_or_default(), "top": c.unwrap_or_default(), "last": last }))
        })?,
        Place::Liked => liked()?,
        Place::Lists => k("user-playlists")?,
        Place::Albums => k("user-saved-albums")?,
        Place::People => k("user-followed-artists")?,
        Place::Next => k("queue")?,
        Place::Speakers => k("devices")?,
        Place::Words(_) => ask(&["lyrics"])?,
        Place::Thing(t, id) => {
            // now and then something else than the list comes back: then once more, and never an empty page that looks true
            let once = || ask(&["get", "item", t, "--id", id]).and_then(|v| if inside(&v, t).unwrap_or(&v)["name"].is_string() { Ok(v) } else { Err(v.as_str().unwrap_or("").trim().to_string()) });
            once().or_else(|_| {
                std::thread::sleep(Duration::from_millis(1200));
                once()
            })
            .map_err(|e| if e.is_empty() { "it gave no answer, try again".into() } else { e })?
        }
        Place::Radio(t, i) => radio(t, i)?,
        Place::Find(t) => ask(&["search", t])?,
        Place::Browse => api("GET", "browse/categories?limit=40", None)?,
    })
}
fn id(v: &Value) -> String {
    v["id"].as_str().unwrap_or("").rsplit(':').next().unwrap_or("").to_string()
}
fn st(v: &Value, k: &str) -> String {
    kit::bare(v[k].as_str().unwrap_or(""))
}
/// Found by what it is: the thing whose fields these are, however deep it is wrapped.
fn inside<'a>(v: &'a Value, want: &str) -> Option<&'a Value> {
    match v {
        Value::Object(o) => o.get(want).or_else(|| o.values().find_map(|v| if v.is_object() { inside(v, want) } else { None })),
        _ => None,
    }
}
fn secs(t: &Value) -> f64 {
    t["duration"]["secs"].as_f64().or(t["duration_ms"].as_f64().map(|m| m / 1000.)).unwrap_or(0.)
}
fn songs(v: &Value, list: &str, b: &mut Vec<Block>, g: &mut Vec<Go>, most: usize) {
    let all = v.as_array().map_or(&[][..], |v| v);
    let own = if list.is_empty() { all.iter().take(300).map(id).collect::<Vec<_>>().join(" ") } else { list.to_string() };
    for (n, t) in all.iter().take(most).enumerate() {
        let al = id(&t["album"]);
        g.push(Go::Song(own.clone(), id(t), al.clone(), id(&t["artists"][0])));
        b.push(Block::Song { n: n + 1, id: id(t), pic: if al.is_empty() { String::new() } else { format!("sp:album/{al}") }, name: st(t, "name"), line: kit::bare(&names(&t["artists"])), album: st(&t["album"], "name"), right: said(secs(t)), go: g.len() - 1 });
    }
}
/// Things beside each other: picture, name, what is below it.
fn cards(v: &Value, kind: &'static str, g: &mut Vec<Go>, most: usize) -> Vec<(String, String, String, usize)> {
    v.as_array()
        .map_or(&[][..], |v| v)
        .iter()
        .take(most)
        .map(|a| {
            g.push(Go::To(Place::Thing(kind, id(a))));
            let line = match kind {
                "album" => names(&a["artists"]),
                "playlist" => a["owner"][0].as_str().map_or(String::new(), |o| format!("By {o}")),
                _ => "Artist".into(),
            };
            (format!("sp:{kind}/{}", id(a)), st(a, "name"), kit::bare(&line), g.len() - 1)
        })
        .collect()
}
fn shelf(b: &mut Vec<Block>, g: &mut Vec<Go>, title: &str, v: &Value, kind: &'static str, more: Option<Place>) {
    let c = cards(v, kind, g, 12);
    if !c.is_empty() {
        let n = more.map_or(usize::MAX, |p| {
            g.push(Go::To(p));
            g.len() - 1
        });
        b.push(Block::More(title.into(), n));
        b.push(Block::Shelf(c, kind == "artist"));
    }
}
fn covers(v: &Value, kind: &'static str, b: &mut Vec<Block>, g: &mut Vec<Go>, most: usize) {
    let c = cards(v, kind, g, most);
    if !c.is_empty() {
        b.push(Block::Covers(c));
    }
}
/// "108 songs, 5 h 12 min"
fn how_much(v: &Value, n: usize) -> String {
    let m = (v.as_array().map_or(0., |a| a.iter().map(secs).sum::<f64>()) / 60.) as u64;
    format!("{n} songs, {}", if m < 60 { format!("{m} min") } else { format!("{} h {} min", m / 60, m % 60) })
}
/// What one has put aside: lists, albums, people, and the songs one likes.
#[derive(Default)]
struct Lib {
    me: String,
    /// kind, id, name, whose; and whether one can put songs into it
    all: Vec<(&'static str, String, String, String, bool)>,
    liked: Rc<std::collections::HashSet<String>>,
}
impl Lib {
    /// First what there is of lists, albums and people, then which songs are liked, which takes longer.
    /// One question after the other: only one can be asked at a time.
    fn ask(part: u8) -> Result<Value, String> {
        let k = |k: &str| ask(&["get", "key", k]);
        if part == 1 {
            let v = liked()?;
            return Ok(json!({ "liked": v.as_array().ok_or("no answer")?.iter().map(id).collect::<Vec<_>>() }));
        }
        let short = |v: Value| -> Vec<Value> { v.as_array().map_or(vec![], |a| a.iter().map(|a| json!({ "id": id(a), "name": a["name"], "owner": a["owner"], "artists": a["artists"].as_array().map(|a| a.iter().take(2).map(|a| json!({ "name": a["name"] })).collect::<Vec<_>>()), "collaborative": a["collaborative"] })).collect()) };
        let me = api("GET", "me", None).map(|v| st(&v, "id")).unwrap_or_default();
        let lists = k("user-playlists")?;
        if !lists.is_array() {
            return Err("no answer".into());
        }
        Ok(json!({ "me": me, "lists": short(lists), "albums": short(k("user-saved-albums")?), "people": short(k("user-followed-artists")?) }))
    }
    fn read(v: &Value) -> Lib {
        let me = st(v, "me");
        let mut all = vec![];
        for (k, kind) in [("lists", "playlist"), ("albums", "album"), ("people", "artist")] {
            for a in v[k].as_array().map_or(&[][..], |v| v) {
                let whose = match kind { "playlist" => a["owner"][0].as_str().unwrap_or("").to_string(), "album" => names(&a["artists"]), _ => String::new() };
                let mine = kind == "playlist" && (!me.is_empty() && a["owner"][1] == me.as_str() || a["collaborative"] == true);
                all.push((kind, id(a), st(a, "name"), kit::bare(&whose), mine));
            }
        }
        Lib { me, all, liked: Rc::new(v["liked"].as_array().map_or(&[][..], |v| v).iter().filter_map(|i| i.as_str().map(String::from)).collect()) }
    }
    fn write(&self, only: usize, slim: bool) -> Made {
        let (mut b, mut g) = (vec![], vec![Go::Only(1), Go::Only(2), Go::Only(3), Go::To(Place::Liked)]);
        if !slim {
            b.push(Block::Keys([("Lists", 0), ("People", 1), ("Albums", 2)].map(|(t, k)| Key(t.into(), k, only == k + 1)).to_vec()));
        }
        if only < 2 {
            b.push(Block::Row { sign: "", pic: "=heart".into(), name: "Liked Songs".into(), line: if self.liked.is_empty() { "Playlist".into() } else { format!("{} songs", self.liked.len()) }, right: String::new(), go: 3 });
        }
        for (kind, i, name, whose, _) in self.all.iter().filter(|a| match only { 0 => true, 1 => a.0 == "playlist", 2 => a.0 == "artist", _ => a.0 == "album" }) {
            g.push(Go::To(Place::Thing(kind, i.clone())));
            let t = match *kind { "playlist" => "Playlist", "album" => "Album", _ => "Artist" };
            b.push(Block::Row { sign: "", pic: format!("sp:{kind}/{i}"), name: name.clone(), line: if whose.is_empty() { t.into() } else { format!("{t} - {whose}") }, right: String::new(), go: g.len() - 1 });
        }
        (b, g)
    }
}
fn write(p: &Place, v: &Value) -> Made {
    let (mut b, mut g) = (vec![], vec![]);
    match p {
        Place::Home => {
            let h = (crate::days::now().1 / 60) as u8;
            b.push(Block::More(match h { 5..12 => "Good morning", 12..18 => "Good afternoon", _ => "Good evening" }.into(), usize::MAX));
            // what one comes back to: the songs one likes, and the first lists
            g.push(Go::To(Place::Liked));
            let mut first = vec![("=heart".to_string(), "Liked Songs".to_string(), "liked".to_string(), 0)];
            first.extend(cards(&v["lists"], "playlist", &mut g, 7).into_iter().map(|c| (c.0.clone(), c.1, c.0.replace("sp:", "spotify:").replace('/', ":"), c.3)));
            b.push(Block::Tiles(first));
            shelf(&mut b, &mut g, "Recently played", &v["last"], "album", None);
            let all = v["lists"].as_array().cloned().unwrap_or_default();
            let (by, own): (Vec<Value>, Vec<Value>) = all.into_iter().partition(|l| l["owner"][0] == "Spotify");
            shelf(&mut b, &mut g, "Made for you", &by.into(), "playlist", None);
            shelf(&mut b, &mut g, "Your playlists", &own.into(), "playlist", Some(Place::Lists));
            if v["top"].as_array().is_some_and(|a| !a.is_empty()) {
                b.push(Block::More("Your top songs".into(), usize::MAX));
                songs(&v["top"], "", &mut b, &mut g, 6);
            }
            shelf(&mut b, &mut g, "Your albums", &v["albums"], "album", Some(Place::Albums));
        }
        Place::Liked => {
            let n = v.as_array().map_or(0, |a| a.len());
            b.push(Block::Banner { pic: "=heart".into(), kind: "Playlist".into(), name: "Liked Songs".into(), line: how_much(v, n), round: false });
            g.extend([Go::Liked(false), Go::Liked(true)]);
            b.push(Block::Deck { list: "liked".into(), go: 0, keys: vec![Key("mix".into(), 1, false)] });
            b.push(Block::Columns);
            songs(v, "", &mut b, &mut g, 2000);
        }
        Place::Lists | Place::Albums | Place::People => {
            let (t, kind) = match p { Place::Lists => ("Playlists", "playlist"), Place::Albums => ("Albums", "album"), _ => ("Artists", "artist") };
            b.push(Block::More(t.into(), usize::MAX));
            covers(v, kind, &mut b, &mut g, 400);
        }
        Place::Next => {
            let now = inside(v, "currently_playing").unwrap_or(&Value::Null);
            let al = id(&now["album"]);
            if !al.is_empty() {
                g.push(Go::To(Place::Thing("album", al.clone())));
                b.push(Block::Pic { at: format!("sp:album/{al}"), alt: st(now, "name"), go: Some(0) });
                b.push(Block::Text(vec![span(st(now, "name"), 1)], 0));
                b.push(Block::Text(vec![span(kit::bare(&names(&now["artists"])), 4)], 0));
            }
            b.push(Block::More("Next in queue".into(), usize::MAX));
            songs(inside(v, "queue").unwrap_or(v), "", &mut b, &mut g, 60);
        }
        Place::Speakers => {
            b.push(Block::More("Connect to a device".into(), usize::MAX));
            for d in v.as_array().map_or(&[][..], |v| v) {
                g.push(Go::Speaker(d["id"].as_str().unwrap_or("").into()));
                let on = d["is_active"] == true;
                let name = st(d, "name");
                let line = if name == NAME { "here, on this desktop".into() } else { d["type"].as_str().or(d["_type"].as_str()).unwrap_or("").to_string() };
                b.push(Block::Row { sign: if on { "volume" } else { "speaker" }, pic: String::new(), name, line, right: if on { "on".into() } else { String::new() }, go: g.len() - 1 });
            }
        }
        Place::Words(_) => {
            b.push(Block::Gap(6));
            for l in v.as_str().unwrap_or("").lines() {
                b.push(Block::Text(vec![span(if l.is_empty() { " ".into() } else { kit::bare(l) }, 1)], 0));
                b.push(Block::Gap(5));
            }
        }
        Place::Radio(t, i) => {
            let all = &v["songs"];
            let pic = if *t == "track" { format!("sp:album/{}", st(v, "cover")) } else { format!("sp:{t}/{i}") };
            b.push(Block::Banner { pic, kind: "Radio".into(), name: format!("{} Radio", st(v, "name")), line: format!("Spotify - {}", how_much(all, all.as_array().map_or(0, |a| a.len()))), round: false });
            b.push(Block::Deck { list: "radio".into(), go: 0, keys: vec![] });
            b.push(Block::Columns);
            songs(all, "", &mut b, &mut g, 60);
        }
        Place::Thing(t, i) => {
            let me = inside(v, t).unwrap_or(v);
            let all = inside(v, if *t == "artist" { "top_tracks" } else { "tracks" }).unwrap_or(&Value::Null);
            let n = all.as_array().map_or(0, |a| a.len());
            let by = match *t {
                "album" => format!("{} - {} - ", names(&me["artists"]), st(me, "release_date").chars().take(4).collect::<String>()),
                "playlist" => me["owner"][0].as_str().map_or(String::new(), |o| format!("{o} - ")),
                _ => String::new(),
            };
            let line = if *t == "artist" { "What people play most".into() } else { kit::bare(&by) + &how_much(all, n) };
            let kind = match *t { "album" => if n < 4 { "Single" } else { "Album" }, "playlist" => "Playlist", _ => "Artist" };
            b.push(Block::Banner { pic: format!("sp:{t}/{i}"), kind: kind.into(), name: st(me, "name"), line, round: *t == "artist" });
            g.extend([Go::Play(t, i.clone(), false), Go::Play(t, i.clone(), true), Go::Radio(t, i.clone()), Go::Menu(t, i.clone())]);
            b.push(Block::Deck { list: format!("spotify:{t}:{i}"), go: 0, keys: vec![Key("mix".into(), 1, false), Key("Radio".into(), 2, false), Key("dots".into(), 3, false)] });
            b.push(if *t == "artist" { Block::More("Popular".into(), usize::MAX) } else { Block::Columns });
            songs(all, &if *t == "artist" { String::new() } else { format!("spotify:{t}:{i}") }, &mut b, &mut g, if *t == "artist" { 10 } else { 2000 });
            if *t == "artist" {
                let albums = inside(v, "albums").unwrap_or(&Value::Null);
                if albums.as_array().is_some_and(|a| !a.is_empty()) {
                    b.push(Block::More("Discography".into(), usize::MAX));
                    covers(albums, "album", &mut b, &mut g, 60);
                }
                shelf(&mut b, &mut g, "Fans also like", inside(v, "related_artists").unwrap_or(&Value::Null), "artist", None);
            }
        }
        Place::Browse => {
            b.push(Block::More("Browse all".into(), usize::MAX));
            let c: Vec<_> = inside(v, "items").and_then(|v| v.as_array()).map_or(&[][..], |v| v).iter().map(|c| {
                g.push(Go::To(Place::Find(st(c, "name"))));
                (String::new(), st(c, "name"), String::new(), g.len() - 1)
            }).collect();
            if !c.is_empty() {
                b.push(Block::Tiles(c));
            }
        }
        Place::Find(_) => {
            if v["tracks"].as_array().is_some_and(|a| !a.is_empty()) {
                b.push(Block::More("Songs".into(), usize::MAX));
                songs(&v["tracks"], "", &mut b, &mut g, 6);
            }
            for (k, t, n) in [("artists", "artist", "Artists"), ("albums", "album", "Albums"), ("playlists", "playlist", "Playlists")] {
                shelf(&mut b, &mut g, n, &v[k], t, None);
            }
        }
    }
    if g.is_empty() && b.len() < 3 {
        b.push(Block::Gap(12));
        b.push(Block::Text(vec![span("There is nothing here yet", 4)], 0));
    }
    (b, g)
}

type Came = (Place, Result<Made, String>, bool);
struct Sheet {
    at: Place,
    page: Option<Page>,
    go: Vec<Go>,
    trouble: Option<String>,
    fresh: bool,
}
/// What a program says while one signs in: the page it wants opened, or nothing (an empty one) when its turn is over.
fn asked(l: &str, second: bool) -> Option<String> {
    if !second && l.starts_with("Authenticating the librespot") {
        return Some(String::new());
    }
    l.split_once("Browse to: ").map(|p| p.1.trim().to_string()).filter(|u| u.starts_with("https://accounts.spotify.com/") && (second || u.contains("ncspot_login")))
}
/// What plays, and what answers.
fn helpers() -> bool {
    on_path("spotify_player").is_some() && on_path("librespot").is_some()
}
pub struct Spotify {
    spot: Spots,
    wake: Wake,
    way: Vec<Sheet>,
    now: usize,
    text: String,
    /// what was clicked with the other button
    aim: Option<Go>,
    pics: Pics,
    tx: mpsc::Sender<Came>,
    rx: mpsc::Receiver<Came>,
    /// signing in: the program that waits for it, and the pages it wants opened
    /// (and whether it is the second of the two)
    door: Option<(Child, Arc<Mutex<Vec<String>>>, bool)>,
    web: Option<Later<String>>,
    say: Option<Say>,
    born: Instant,
    asked: Instant,
    bar: Cell<(i32, i32)>,
    loud: Cell<(i32, i32)>,
    /// how wide the window is, and over which part of it the hand was: 1 the library, 2 what lies at the right
    wide: Cell<i32>,
    part: Cell<u8>,
    lib: Lib,
    /// the same as it came, and how often it was asked for in vain
    raw: Value,
    vain: u8,
    /// in full, and as a strip with covers alone
    shelf: [(Page, Vec<Go>); 2],
    only: usize,
    slim: bool,
    coming: Option<Later<Result<Value, String>>>,
    /// then it is looked at again
    again: Option<Instant>,
    /// what lies at the right: what comes next, or where it plays
    beside: Option<Sheet>,
    /// letters were written then
    wrote: Instant,
    words: String,
    there: bool,
    /// its two programs are on their way
    bring: Option<Later<Result<(), String>>>,
    trouble: String,
}
impl Spotify {
    pub fn new(spot: Spots, wake: Wake) -> Spotify {
        let (tx, rx) = mpsc::channel();
        let n = Instant::now();
        spot.borrow_mut().open();
        let mut s = Spotify { spot, pics: Pics::new(wake.clone()), wake, way: vec![], now: 0, text: String::new(), aim: None, tx, rx, door: None, web: None, say: None, born: n, asked: n, bar: Cell::new((0, 1)), loud: Cell::new((0, 1)), wide: Cell::new(300), part: Cell::new(0), lib: Lib::default(), raw: json!({}), vain: 0, shelf: std::array::from_fn(|_| (Page::new(vec![]), vec![])), only: 0, slim: false, coming: None, again: None, beside: None, wrote: n, words: String::new(), there: helpers(), bring: None, trouble: String::new() };
        s.get();
        s.go(Place::Home);
        if let Some(v) = std::fs::read(Self::lib_file()).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
            s.lib = Lib::read(&v);
            s.raw = v;
        }
        s.fill();
        // it changes seldom, and while it is asked for, nothing else is
        let age = std::fs::metadata(Self::lib_file()).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if s.raw["liked"].is_null() || age.is_none_or(|a| a.as_secs() > 1200) {
            s.look_up();
        }
        s
    }
    fn lib_file() -> std::path::PathBuf {
        cache().join("spotify").join("library")
    }
    fn look_up(&mut self) {
        if self.there && signed_in() && self.coming.is_none() {
            self.coming = Some(Later::start(&self.wake, || Lib::ask(0)));
        }
    }
    /// Writes the library down anew.
    fn fill(&mut self) {
        for (k, s) in self.shelf.iter_mut().enumerate() {
            let (b, g) = self.lib.write(if k == 1 { 0 } else { self.only }, k == 1);
            s.0.renew(b);
            s.0.base = LIB;
            s.1 = g;
        }
    }
    fn like(&mut self, i: &str) {
        let all = Rc::make_mut(&mut self.lib.liked);
        let o = if all.remove(i) {
            Order::Ask("DELETE", format!("me/tracks?ids={i}"), "No longer among your Liked Songs")
        } else {
            all.insert(i.into());
            Order::Ask("PUT", format!("me/tracks?ids={i}"), "Added to Liked Songs")
        };
        self.raw["liked"] = all.iter().cloned().collect::<Vec<_>>().into();
        keep(&Self::lib_file(), self.raw.to_string().as_bytes());
        self.spot.borrow().tell(o);
        self.fill();
    }
    /// What lies at the right, or, where there is no room for it, a page like the others.
    fn aside(&mut self, at: Place) {
        if self.wide.get() < 440 {
            return if self.way[self.now].at == at { self.now = self.now.saturating_sub(1) } else { self.go(at) };
        }
        if self.beside.take().is_some_and(|b| b.at == at) {
            return;
        }
        self.beside = Some(Sheet { at: at.clone(), page: None, go: vec![], trouble: None, fresh: false });
        self.ask(at, true);
    }
    /// What is missing comes by itself.
    fn get(&mut self) {
        if !self.there && self.bring.is_none() {
            self.trouble.clear();
            self.bring = Some(Later::start(&self.wake, || crate::kit::bring(&["spotify-player", "librespot"])));
        }
    }
    fn go(&mut self, at: Place) {
        if !matches!(at, Place::Find(_)) {
            self.text.clear();
        }
        self.way.truncate(self.now + 1);
        if self.way.len() > 30 {
            self.way.remove(0);
        }
        self.way.push(Sheet { at: at.clone(), page: None, go: vec![], trouble: None, fresh: false });
        self.now = self.way.len() - 1;
        self.ask(at, true);
    }
    fn ask(&mut self, at: Place, old: bool) {
        if !self.there || !signed_in() {
            return;
        }
        self.asked = Instant::now();
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let file = cache().join("spotify").join(name_of(&key(&at)));
            let lasting = !matches!(at, Place::Next | Place::Speakers | Place::Words(_));
            if old && lasting {
                if let Some(v) = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(|v| !v.is_string() && !v.is_null()) {
                    let _ = tx.send((at.clone(), Ok(write(&at, &v)), false));
                    wake();
                }
            }
            let v = fetch(&at);
            if let (Ok(v), true) = (&v, lasting) {
                keep(&file, v.to_string().as_bytes());
            }
            let _ = tx.send((at.clone(), v.map(|v| write(&at, &v)).map_err(|e| plainly(&e)), true));
            wake();
        });
    }
    /// Spotify's own page opens in a window here; what is typed there is seen by nobody else.
    fn sign_in(&mut self) -> Reply {
        if let Some((mut c, ..)) = self.door.take() {
            let _ = c.kill();
        }
        settle();
        self.knock(false)
    }
    /// Spotify wants to be asked twice, each time by another program and with another way back: first for what there is
    /// to see, then for what is heard. (`spotify_player` does both, but before 0.26 with one way back for the two, and
    /// Spotify refuses one of them; the second it would not keep.)
    fn knock(&mut self, second: bool) -> Reply {
        let mut c = if second {
            let _ = std::fs::remove_file(kept().join("credentials.json"));
            let mut c = Command::new("librespot");
            c.args(["--name", "PaperDesk sign in", "--backend", "pipe", "--device", "/dev/null", "--disable-audio-cache", "--disable-discovery", "--enable-oauth", "--system-cache"]).arg(kept());
            c
        } else {
            let mut c = Command::new("spotify_player");
            c.arg("-c").arg(home()).arg("-C").arg(kept()).args(["-o", "login_redirect_uri=http://127.0.0.1:8989/ncspot_login", "authenticate"]);
            c
        };
        let Ok(mut c) = c.env("BROWSER", "true").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return Some(Say::Tell("Spotify's helpers are missing".into())) };
        let pages: Arc<Mutex<Vec<String>>> = Default::default();
        if let Some(o) = c.stdout.take() {
            let (to, wake) = (pages.clone(), self.wake.clone());
            std::thread::spawn(move || {
                for l in BufReader::new(o).lines().map_while(Result::ok) {
                    if let (Some(u), Ok(mut t)) = (asked(&l, second), to.lock()) {
                        t.push(u);
                        drop(t);
                        wake();
                    }
                }
                wake();
            });
        }
        self.door = Some((c, pages, second));
        None
    }
    /// Something out of the menu of the other button.
    fn choose(&mut self, k: usize) -> Reply {
        let a = self.aim.take()?;
        if let Go::Into(song) = &a {
            let (_, to, name, ..) = self.own().nth(k.checked_sub(50)?)?.clone();
            self.spot.borrow().say(&["playlist", "edit", "--track-id", song, "add", &to]);
            self.again = Some(Instant::now() + Duration::from_secs(3));
            return Some(Say::Tell(format!("Added to {name}")));
        }
        let (t, i) = match &a {
            Go::Song(_, i, ..) => ("track", i.clone()),
            Go::To(Place::Thing(t, i)) | Go::Menu(t, i) => (*t, i.clone()),
            Go::To(Place::Liked) => {
                self.spot.borrow().say(&if k == 39 { vec!["playback", "start", "liked", "--random"] } else { vec!["playback", "start", "liked"] });
                return None;
            }
            _ => return None,
        };
        match (k, a) {
            (35, Go::Song(_, _, al, _)) => self.go(Place::Thing("album", al)),
            (36, Go::Song(_, _, _, by)) => self.go(Place::Thing("artist", by)),
            (38, Go::To(at)) => self.go(at),
            (30, Go::Song(list, i, ..)) => self.spot.borrow().tell(Order::From(list, i)),
            (30 | 39, _) => self.spot.borrow().tell(Order::All(format!("spotify:{t}:{i}"), k == 39)),
            (37, _) => return Some(Say::Copy(format!("https://open.spotify.com/{t}/{i}"))),
            (32, _) => self.go(Place::Radio(t, i)),
            (31, _) => self.spot.borrow().tell(Order::Ask("POST", format!("me/player/queue?uri=spotify:track:{i}"), "Added to the queue")),
            (34, _) => {
                self.aim = Some(Go::Into(i));
                return Some(Say::Menu);
            }
            (33, _) => self.like(&i),
            _ => {}
        }
        None
    }
    /// The lists one can put songs into.
    fn own(&self) -> impl Iterator<Item = &(&'static str, String, String, String, bool)> {
        self.lib.all.iter().filter(|l| l.4).take(14)
    }
    /// What lies under this number, on whichever of the pages.
    fn meant(&self, k: usize) -> Option<(Go, usize)> {
        let (all, k) = match k {
            k if k >= SIDE => (&self.beside.as_ref()?.go, k - SIDE),
            k if k >= LIB => (&self.shelf[self.thin() as usize].1, k - LIB),
            k => (&self.way[self.now].go, k.checked_sub(GOES)?),
        };
        Some((all.get(k % PLAY)?.clone(), k / PLAY * PLAY))
    }
    /// Is there only room for the covers of the library?
    fn thin(&self) -> bool {
        self.slim || self.wide.get() < 480
    }
    fn follow(&mut self, k: usize) -> Reply {
        let (g, part) = self.meant(k)?;
        let (song, list, _) = self.spot.borrow().heard();
        // the button of what is heard already stops it, and lets it go on
        let toggles = match (&g, part) {
            (Go::Song(_, i, ..), 0) => *i == song,
            (Go::Play(t, i, false), _) | (Go::To(Place::Thing(t, i)), PLAY) => list == format!("spotify:{t}:{i}"),
            _ => false,
        };
        if toggles {
            self.spot.borrow_mut().order("toggle");
            return None;
        }
        let p = self.spot.borrow();
        match (g, part) {
            (Go::Song(_, i, ..), LIKE) => {
                drop(p);
                self.like(&i);
            }
            (Go::Song(_, _, _, by), MAKER) if !by.is_empty() => {
                drop(p);
                self.go(Place::Thing("artist", by));
            }
            (Go::Song(_, _, al, _), ALBUM) if !al.is_empty() => {
                drop(p);
                self.go(Place::Thing("album", al));
            }
            (Go::Song(list, i, ..), _) => p.tell(Order::From(list, i)),
            (Go::To(Place::Thing(t, i)), PLAY) => p.tell(Order::All(format!("spotify:{t}:{i}"), false)),
            (Go::Play(t, i, mix), _) => p.tell(Order::All(format!("spotify:{t}:{i}"), mix)),
            (Go::Radio(t, i), _) => {
                drop(p);
                self.go(Place::Radio(t, i));
            }
            (Go::Liked(mix), _) => p.say(&if mix { vec!["playback", "start", "liked", "--random"] } else { vec!["playback", "start", "liked"] }),
            (Go::To(Place::Liked), PLAY) => p.say(&["playback", "start", "liked"]),
            (Go::Speaker(i), _) => {
                p.say(&["connect", "--id", &i]);
                drop(p);
                self.ask(Place::Speakers, false);
            }
            (Go::To(to), _) => {
                drop(p);
                self.go(to);
            }
            (Go::Only(n), _) => {
                drop(p);
                self.only = if self.only == n { 0 } else { n };
                self.fill();
            }
            (Go::Menu(t, i), _) => {
                drop(p);
                self.aim = Some(Go::Menu(t, i));
                return Some(Say::Menu);
            }
            (Go::Into(_), _) => {}
        }
        None
    }
}
/// The first numbers of what is clicked in the library, and at the right.
const LIB: usize = 2_000_000;
const SIDE: usize = 3_000_000;

impl App for Spotify {
    fn least(&self) -> (i32, i32) {
        (300, 160)
    }
    fn tick(&mut self) -> bool {
        let mut new = self.pics.news();
        self.spot.borrow().shared.wanted.store(self.spot.borrow().begun.elapsed().as_secs() + 8, SeqCst);
        while let Ok((at, r, last)) = self.rx.try_recv() {
            for s in self.way.iter_mut().chain(&mut self.beside).filter(|s| s.at == at) {
                match &r {
                    Ok((b, g)) => {
                        match &mut s.page {
                            Some(p) => p.renew(b.clone()),
                            None => s.page = Some(Page::new(b.clone())),
                        }
                        (s.go, s.trouble) = (g.clone(), None);
                    }
                    Err(e) => s.trouble = Some(e.clone()),
                }
                s.fresh = last;
            }
            if let Some(p) = self.beside.as_mut().and_then(|b| b.page.as_mut()) {
                p.base = SIDE;
            }
            new = true;
        }
        if let Some(r) = self.bring.as_ref().and_then(|b| b.take()) {
            self.bring = None;
            self.there = helpers();
            (self.trouble, self.born) = (r.err().unwrap_or_default(), Instant::now());
            if self.there {
                self.spot.borrow_mut().open();
                cue(Cue::Came);
                self.ask(Place::Home, true);
            } else {
                cue(Cue::Wrong);
            }
            new = true;
        }
        if let Some((c, pages, second)) = &mut self.door {
            let said = pages.lock().ok().and_then(|mut p| (!p.is_empty()).then(|| p.remove(0)));
            let ended = matches!(c.try_wait(), Ok(Some(_)) | Err(_));
            let second = *second;
            let through = if second { signed_in() } else { said.as_deref() == Some("") };
            if through || ended && said.is_none() {
                let _ = c.kill();
                let _ = c.wait();
                self.door = None;
                if !through {
                    self.say = Some(Say::Tell("Signing in did not work out".into()));
                } else if second {
                    // the loudspeaker starts again as somebody's
                    self.spot.borrow_mut().speaker = None;
                    self.spot.borrow_mut().open();
                    self.say = Some(Say::Tell("Signed in to Spotify".into()));
                    self.way.clear();
                    self.now = 0;
                    self.go(Place::Home);
                } else {
                    self.say = self.knock(true);
                }
                new = true;
            } else if let Some(u) = said.filter(|_| !cfg!(target_os = "macos")) {
                // on a Mac both programs open it in the browser one uses there
                self.say = Some(Say::Web(u));
            }
        }
        if let Some(r) = self.coming.as_ref().and_then(|c| c.take()) {
            self.coming = None;
            match r {
                Ok(Value::Object(v)) => {
                    if v.contains_key("lists") {
                        self.coming = Some(Later::start(&self.wake, || Lib::ask(1)));
                    }
                    for (k, v) in v {
                        self.raw[k] = v;
                    }
                    keep(&Self::lib_file(), self.raw.to_string().as_bytes());
                    (self.lib, self.vain) = (Lib::read(&self.raw), 0);
                    self.fill();
                    new = true;
                }
                // somebody else was asking: a little later
                _ if self.vain < 5 => (self.vain, self.again) = (self.vain + 1, Some(Instant::now() + Duration::from_secs(2))),
                _ => {}
            }
        }
        if self.again.is_some_and(|t| t < Instant::now()) {
            self.again = None;
            self.look_up();
            if self.vain == 0 {
                self.ask(self.way[self.now].at.clone(), false);
            }
        }
        // what is written is searched for as soon as the hand rests
        let t = self.text.trim().to_string();
        if t.len() > 1 && self.wrote.elapsed().as_millis() > 450 {
            match &mut self.way[self.now].at {
                Place::Find(o) if *o == t => {}
                Place::Find(o) => {
                    *o = t.clone();
                    self.ask(Place::Find(t), true);
                }
                _ => self.go(Place::Find(t)),
            }
        }
        // the words belong to one song
        let id = self.spot.borrow().now.as_ref().map(|n| n.id.clone()).unwrap_or_default();
        let other = id != self.words && !id.is_empty();
        if other {
            self.words = id.clone();
            if self.beside.as_ref().is_some_and(|b| b.at == Place::Next) {
                self.ask(Place::Next, false);
            }
        }
        if matches!(&self.way[self.now].at, Place::Words(w) if other && *w != id) {
            self.way[self.now].at = Place::Words(id.clone());
            self.ask(Place::Words(id), false);
        }
        new || self.spot.borrow().now.as_ref().is_some_and(|n| n.plays)
    }
    fn news(&mut self) -> Reply {
        self.say.take()
    }
    fn since(&self) -> Option<Instant> {
        let p = self.way[self.now].page.as_ref().map(|p| p.since());
        let p = p.into_iter().chain(self.shelf.iter().map(|s| s.0.since())).chain(self.beside.as_ref().and_then(|b| b.page.as_ref()).map(|p| p.since())).max();
        Some(self.born.max(p.unwrap_or(self.born)).max(self.pics.since().unwrap_or(self.born)).max(self.spot.borrow().since))
    }
    fn loops(&self) -> bool {
        self.dances() || !signed_in()
    }
    fn dances(&self) -> bool {
        self.spot.borrow().now.as_ref().is_some_and(|n| n.plays) || !self.way[self.now].fresh && signed_in() && self.asked.elapsed().as_secs() < 20
    }
    fn draw(&self, p: &mut Pen, n: u64, (x, y, w, h): R, front: bool) {
        let (plain, quiet) = (p.c.plain(), p.quiet());
        if !self.there || !signed_in() {
            return self.gate(p, n, (x, y, w, h));
        }
        let sheet = &self.way[self.now];
        let spot = self.spot.borrow();
        self.wide.set(w);
        let (foot, top) = if plain { (24, 16) } else { (46, TOOLS) };
        let high = h - top - foot;
        let side = if plain || w < 240 { 0 } else if self.thin() { 32 } else { 166 };
        let right = if self.beside.is_some() && w >= 440 { 150 } else { 0 };
        let body = (x + side, y + top, w - side - right, high);
        p.touch(body, n, 9);
        let (heard, liked) = (spot.heard(), self.lib.liked.clone());
        let show = |p: &mut Pen, s: &Sheet, r: R, base: usize| match &s.page {
            Some(page) => {
                (*page.heard.borrow_mut(), *page.liked.borrow_mut()) = (heard.clone(), liked.clone());
                page.draw(p, n, r, &self.pics, front && base == GOES);
            }
            None => match &s.trouble {
                Some(t) => {
                    let t = short(p, t, r.2 - 16);
                    p.c.middle(r.0, r.1 + r.3 / 2, r.2, &t, quiet);
                }
                None => waves(p, r, self.asked),
            },
        };
        show(p, sheet, body, GOES);
        let (px, py) = p.hand();
        let on = |r: R| px >= r.0 && px < r.0 + r.2 && py >= r.1 && py < r.1 + r.3;
        let mut part = 0;
        if side > 0 {
            // the library
            let (g, line) = (p.ground(), p.line());
            let r = (x, y + top, side, high);
            p.c.rect(r.0, r.1, r.2, r.3, g);
            p.touch(r, n, 9);
            let (page, head) = (&self.shelf[self.thin() as usize].0, 18);
            *page.heard.borrow_mut() = heard.clone();
            page.draw(p, n, (x, r.1 + head, side - 1, high - head), &self.pics, false);
            p.c.rect(x, r.1, side, head, g);
            p.touch((x, r.1, side, head), n, 9);
            if self.thin() {
                tool(p, n, 19, x + 7, r.1, "library", false);
            } else {
                let over = p.over(n, 19);
                crate::draw::mark(p, "library", x + 9, r.1 + 5, if over { TOP } else { quiet });
                p.c.text(x + 23, r.1 + 6, "Your Library", TOP);
                p.touch((x + 4, r.1, 96, head), n, 19);
                tool(p, n, 21, x + side - 23, r.1, "more", false);
            }
            p.c.rect(x + side - 1, r.1, 1, high, line);
            part = on(r) as u8;
        }
        if let (Some(s), 1..) = (&self.beside, right) {
            let (g, line) = (p.ground(), p.line());
            let r = (x + w - right, y + top, right, high);
            p.c.rect(r.0, r.1, r.2, r.3, g);
            p.touch(r, n, 9);
            show(p, s, (r.0 + 1, r.1 + 2, right - 1, high - 2), SIDE);
            p.c.rect(r.0, r.1, 1, high, line);
            if on(r) {
                part = 2;
            }
        }
        self.part.set(part);
        // above: back, forward, home and the search in the middle
        tools(p, (x, y, w));
        tool(p, n, 1, x + 4, y, "back", false);
        tool(p, n, 2, x + 22, y, "next", false);
        let long = if w > 400 { 210 } else { w - 42 - 26 };
        let ex = if w > 400 { x + (w - long) / 2 } else { x + 62 };
        tool(p, n, 20, ex - 20, y, "home", sheet.at == Place::Home);
        entry(p, (ex, y + 1, long), &self.text, if w > 330 { "What do you want to play?" } else { "Search" }, front);
        p.touch((ex, y, long, TOOLS), n, 15);
        if !plain && !front && self.text.is_empty() {
            crate::draw::mark(p, "look", ex + long - 13, y + 5, quiet);
        }
        // what plays
        let fy = y + h - foot;
        let (g, line) = (p.ground(), p.line());
        p.c.rect(x, fy, w, foot + 1, g);
        p.touch((x, fy, w, foot), n, 9);
        if !plain {
            p.c.rect(x, fy, w, 1, line);
        }
        let all = (x, y, w, h);
        let Some(now) = &spot.now else {
            if !hint(p, n, 10, x, fy + foot / 2 - 8, w) {
                p.c.middle(x, fy + foot / 2 - 3, w, if spot.shared.device.try_lock().is_ok_and(|d| d.is_none()) && crate::tuner::firefox().is_some() { "The player is getting ready" } else { "Choose something to play" }, quiet);
            }
            return;
        };
        if plain {
            let t = short(p, &format!("{} - {}", now.title, now.by), w - 8);
            p.c.text(x + 4, fy, &kit::bare(&t), TOP);
            self.bar.set(hands(p, n, 4, (x + 4, fy + 8, w - 10), now.plays, spot.place(), now.long));
            return;
        }
        let come = p.part(spot.since, 460., 0.);
        let off = ((1. - out(come)) * 24.) as i32;
        let wide = w >= 430;
        // at the left: its cover, its name, whose it is, and whether one likes it
        crate::page::cover(p, &self.pics, &now.cover, (x + 8, fy + 7, 33, 33), all);
        p.touch((x + 6, fy + 5, 37, 37), n, 16);
        let tx = x + 49;
        let (cx, room) = if wide { (x + w / 2, w / 2 - 126 - 49 - 20) } else { (x + w - 53, w - 49 - 108 - 14) };
        let (a, b) = (short(p, &kit::bare(&now.title), room), short(p, &kit::bare(&now.by), room));
        let ty = fy + if wide { 13 } else { 7 };
        p.c.text(tx + off, ty, &a, TOP);
        p.c.text(tx + off, ty + 11, &b, quiet);
        let hx = if wide { tx + p.c.wide(&a).max(p.c.wide(&b)) + 6 } else { cx - 72 };
        let like = self.lib.liked.contains(&now.id);
        tool(p, n, 11, hx, ty - if wide { 0 } else { 2 }, if like { "heart" } else { "hollow" }, false);
        // in the middle: mixed, the one before, the round button, the next, again
        let by = fy + 2;
        tool(p, n, 12, cx - 52, by, "mix", now.mix);
        tool(p, n, 4, cx - 32, by, "first", false);
        crate::page::disc(p, n, 5, (cx, by + 9, 9), now.plays, all);
        tool(p, n, 6, cx + 15, by, "last", false);
        tool(p, n, 13, cx + 35, by, "again", now.again > 0);
        if now.again == 2 {
            p.c.text(cx + 47, by + 9, "1", TOP);
        }
        // how far it is
        let (a, b) = if wide { (cx - 88, cx + 88) } else { (tx + 27, x + w - 92) };
        let ly = fy + if wide { 32 } else { 33 };
        p.c.right(a - 5, ly - 2, &said(spot.place()), quiet);
        p.c.text(b + 6, ly - 2, &said(now.long), quiet);
        let bar = |p: &mut Pen, k: usize, (a, b): (i32, i32), at: f64| {
            let (soft, ink, over) = (p.soft(), p.ink(), p.over(n, k));
            let to = a + ((b - a) as f64 * at.clamp(0., 1.)) as i32;
            p.c.rect(a, ly, b - a, 3, soft);
            p.c.rect(a, ly + 1, b - a, 1, quiet);
            p.c.rect(a, ly, to - a, 3, if over { TOP } else { ink });
            if over {
                p.c.field(to - 3, ly - 2, 7, 7, TOP, TOP, p.round);
            }
            p.touch((a - 3, ly - 5, b - a + 6, 13), n, k);
        };
        bar(p, 7, (a, b), spot.place() / now.long.max(1.));
        self.bar.set((a, b - a));
        // at the right: the words, what comes next, where it plays, how loud
        // and below that whether it is heard here
        let there = now.plays && !now.on.is_empty() && now.on != NAME;
        let (rx, ry) = if wide { (x + w - 122, fy + if there || hint_wanted(now) { 5 } else { 15 }) } else { (x + w - 58, fy + 24) };
        let next = |at: &Place| self.beside.as_ref().is_some_and(|b| b.at == *at) || sheet.at == *at;
        tool(p, n, 3, rx, ry, "mic", matches!(sheet.at, Place::Words(_)));
        tool(p, n, 17, rx + 18, ry, "queue", next(&Place::Next));
        tool(p, n, 18, rx + 36, ry, "speaker", next(&Place::Speakers));
        if wide {
            let ly2 = ry + 7;
            tool(p, n, 22, rx + 54, ry, "volume", false);
            let (a, b, at) = (rx + 74, x + w - 9, spot.loud as f64 / 100.);
            let (soft, ink, over) = (p.soft(), p.ink(), p.over(n, 14));
            let to = a + ((b - a) as f64 * at) as i32;
            p.c.rect(a, ly2, b - a, 3, soft);
            p.c.rect(a, ly2 + 1, b - a, 1, quiet);
            p.c.rect(a, ly2, to - a, 3, if over { TOP } else { ink });
            if over {
                p.c.field(to - 3, ly2 - 2, 7, 7, TOP, TOP, p.round);
            }
            p.touch((a - 3, ry, b - a + 8, TOOLS), n, 14);
            self.loud.set((a, b - a));
        }
        if there {
            // it is heard somewhere else: where, and a way to have it here
            let t = short(p, &if wide { format!("On {}", now.on) } else { format!("On {} - play it here", now.on) }, if wide { 104 } else { body.2 - 30 });
            let tw = p.c.wide(&t) + 12;
            let (bx, by) = if wide { (x + w - 9 - tw, fy + 27) } else { (x + w - tw - 10, fy - 20) };
            let (over, ink) = (p.over(n, 23), p.line());
            p.c.field(bx, by, tw, 15, ink, if over { TOP } else { SEL }, p.round);
            p.c.text(bx + 6, by + 4, &t, GROUND);
            p.touch((bx, by, tw, 15), n, 23);
        }
        if hint_wanted(now) {
            if wide {
                hint(p, n, 10, x + w - 132, fy + 26, 132);
            } else {
                hint(p, n, 10, body.0, fy - 20, body.2);
            }
        }
    }
    fn key(&mut self, c: Code, m: u8) -> Reply {
        let page = self.way[self.now].page.as_ref();
        let empty = self.text.is_empty();
        match c {
            Code::Enter => {
                let t = self.text.trim().to_string();
                if !t.is_empty() && self.way[self.now].at != Place::Find(t.clone()) {
                    self.go(Place::Find(t));
                } else if let Some(k) = page.and_then(|p| p.chosen()) {
                    return self.follow(GOES + k);
                }
            }
            Code::Char(' ') if empty => self.spot.borrow_mut().order("toggle"),
            Code::Left | Code::Right if m & SHIFT != 0 => self.spot.borrow_mut().order(if c == Code::Left { "previous" } else { "next" }),
            Code::Left | Code::Right if m & ALT == 0 && empty && page.is_some_and(|p| p.side(if c == Code::Left { -1 } else { 1 })) => {}
            Code::Left | Code::Right if m & ALT != 0 || empty => return self.click(if c == Code::Left { 1 } else { 2 }, (0, 0), false),
            Code::Esc if empty && self.beside.is_some() => self.beside = None,
            Code::Esc => self.text.clear(),
            Code::Char('u') if m & CTRL != 0 => self.text.clear(),
            Code::Back if self.text.pop().is_none() => return self.click(1, (0, 0), false),
            Code::Char(l) if m & !SHIFT == 0 => {
                self.text.push(l);
                self.wrote = Instant::now();
            }
            Code::Down => _ = page.map(|p| p.step(1)),
            Code::Up => _ = page.map(|p| p.step(-1)),
            Code::PageDown => _ = page.map(|p| p.leap(1)),
            Code::PageUp => _ = page.map(|p| p.leap(-1)),
            _ => {}
        }
        None
    }
    fn click(&mut self, k: usize, at: (i32, i32), _: bool) -> Reply {
        match k {
            3 if matches!(self.way[self.now].at, Place::Words(_)) => self.now = self.now.saturating_sub(1),
            14 | 7 => return self.drag(k, at, true),
            15 if self.text.is_empty() && self.way[self.now].at != Place::Browse => self.go(Place::Browse),
            16 | 17 => self.aside(Place::Next),
            18 => self.aside(Place::Speakers),
            19 if self.wide.get() >= 480 => self.slim ^= true,
            19 => self.go(Place::Lists),
            21 => {
                let name = format!("My Playlist #{}", self.own().count() + 1);
                self.spot.borrow().say(&["playlist", "new", &name]);
                self.again = Some(Instant::now() + Duration::from_secs(3));
                return Some(Say::Tell(format!("{name} is made")));
            }
            23 => {
                let s = self.spot.borrow();
                s.tell(Order::Here);
                return Some(Say::Tell("It comes here".into()));
            }
            22 => {
                let v = if self.spot.borrow().loud > 0 { 0 } else { 70 };
                self.spot.borrow_mut().volume(v, true);
            }
            1 => self.now = self.now.saturating_sub(1),
            2 => self.now = (self.now + 1).min(self.way.len() - 1),
            3 => {
                let id = self.spot.borrow().now.as_ref().map(|n| n.id.clone()).unwrap_or_default();
                self.words = id.clone();
                self.go(Place::Words(id));
            }
            4 => self.spot.borrow_mut().order("previous"),
            5 => self.spot.borrow_mut().order("toggle"),
            6 => self.spot.borrow_mut().order("next"),
            30..=39 | 50..=69 => return self.choose(k),
            8 if !self.there => self.get(),
            8 => return self.sign_in(),
            10 => return Some(Say::Set("sound.afar", "on".into())),
            11 => {
                let i = self.spot.borrow().now.as_ref().map(|n| n.id.clone()).unwrap_or_default();
                if !i.is_empty() {
                    self.like(&i);
                }
            }
            12 | 13 => {
                let mut s = self.spot.borrow_mut();
                let Some(n) = &mut s.now else { return None };
                let at = if k == 12 {
                    n.mix ^= true;
                    format!("me/player/shuffle?state={}", n.mix)
                } else {
                    n.again = (n.again + 1) % 3;
                    format!("me/player/repeat?state={}", ["off", "context", "track"][n.again as usize])
                };
                s.tell(Order::Ask("PUT", at, ""));
            }
            20 => self.go(Place::Home),
            k if k >= GOES => return self.follow(k),
            _ => {}
        }
        None
    }
    fn drag(&mut self, k: usize, at: (i32, i32), done: bool) -> Reply {
        let along = |(x, w): (i32, i32)| ((at.0 - x) as f64 / w.max(1) as f64).clamp(0., 1.);
        let mut s = self.spot.borrow_mut();
        match k {
            7 if done => {
                let long = s.now.as_ref().map_or(0., |n| n.long);
                s.seek(along(self.bar.get()) * long);
            }
            14 => s.volume((along(self.loud.get()) * 100.) as u32, done),
            _ => {}
        }
        None
    }
    fn other(&mut self, k: usize, _: (i32, i32)) -> Reply {
        self.aim = match k {
            k if k >= GOES => self.meant(k).map(|m| m.0),
            // the song that plays
            4..=7 | 11..=13 | 16 => self.spot.borrow().now.as_ref().filter(|n| !n.id.is_empty()).map(|n| Go::Song(n.id.clone(), n.id.clone(), String::new(), String::new())),
            _ => None,
        };
        (!self.menu().is_empty()).then_some(Say::Menu)
    }
    fn menu(&self) -> Vec<(String, String, usize)> {
        let all: &[(&str, &str, usize)] = match &self.aim {
            Some(Go::Into(_)) => return self.own().enumerate().map(|(k, l)| (l.2.clone(), "a list of yours".into(), 50 + k)).collect(),
            Some(Go::Song(_, i, al, by)) => {
                let this = self.spot.borrow().now.as_ref().is_some_and(|n| n.id == *i);
                &[
                    (if this { "From the beginning" } else { "Play" }, "", 30), ("Add to queue", "after this song", 31), if self.own().next().is_some() { ("Add to playlist", ">", 34) } else { ("", "", 0) },
                    (if self.lib.liked.contains(i) { "Remove from Liked Songs" } else { "Save to Liked Songs" }, "", 33), ("Go to song radio", "", 32),
                    if by.is_empty() { ("", "", 0) } else { ("Go to artist", "", 36) }, if al.is_empty() { ("", "", 0) } else { ("Go to album", "", 35) }, ("Copy song link", "", 37),
                ]
            }
            Some(Go::To(Place::Liked)) => &[("Play", "", 30), ("Shuffle", "", 39)],
            Some(g @ (Go::To(Place::Thing(t, _)) | Go::Menu(t, _))) => &[if matches!(g, Go::Menu(..)) { ("", "", 0) } else { ("Open", "", 38) }, ("Play", "", 30), ("Shuffle", "", 39), ("Go to radio", "", 32), (match *t { "album" => "Copy album link", "artist" => "Copy artist link", _ => "Copy playlist link" }, "", 37)],
            _ => &[],
        };
        all.iter().filter(|a| !a.0.is_empty()).map(|a| (a.0.into(), a.1.into(), a.2)).collect()
    }
    fn glides(&self) -> bool {
        true
    }
    fn wheel(&mut self, down: bool) {
        let p = match self.part.get() {
            1 => Some(&self.shelf[self.thin() as usize].0),
            2 => self.beside.as_ref().and_then(|b| b.page.as_ref()),
            _ => self.way[self.now].page.as_ref(),
        };
        if let Some(p) = p {
            p.roll.by(if down { 48 } else { -48 });
        }
    }
    fn paste(&mut self, t: &str) {
        self.text.extend(t.chars().filter(|c| !c.is_control()));
    }
}
fn hint_wanted(n: &Now) -> bool {
    n.plays && n.on == NAME && crate::music::unheard()
}
impl Drop for Spotify {
    fn drop(&mut self) {
        if let Some((mut c, ..)) = self.door.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
/// Three waves, as on the sign, that run while something comes.
fn waves(p: &mut Pen, (x, y, w, h): R, since: Instant) {
    let quiet = p.quiet();
    if p.c.plain() {
        return p.c.middle(x, y + h / 2, w, "One moment", quiet);
    }
    let t = (since.elapsed().as_secs_f32() * 14.).floor() / 14.;
    let (cx, cy, ink) = (x + w / 2, y + h / 2, p.ink());
    for k in 0..3 {
        let half = 34 - k * 7;
        for i in (-half..=half).step_by(3) {
            let u = i as f32 / half as f32;
            let lift = (1. - u * u) * 9. + (t * 7. - i as f32 * 0.16 - k as f32 * 0.9).sin() * 2.5;
            p.c.rect(cx + i, cy - 14 + k * 14 - lift as i32, 2, 3, if (t * 5.) as i32 % 3 == k { TOP } else { ink });
        }
    }
    p.c.middle(x, cy + 30, w, "One moment", quiet);
}
impl Spotify {
    fn gate(&self, p: &mut Pen, n: u64, (x, y, w, h): R) {
        let (plain, quiet) = (p.c.plain(), p.quiet());
        let my = y + h / 2 - if plain { 24 } else { 58 };
        if !plain {
            waves_sign(p, x + w / 2, my + 22, p.plays(n).unwrap_or(0));
        }
        let waits = self.door.is_some();
        let t: [&str; 3] = if self.bring.is_some() {
            ["Spotify is getting ready", "Two small programs are being fetched.", "This happens only once."]
        } else if !self.there {
            ["Spotify could not get ready", &self.trouble, "Two small programs could not be fetched"]
        } else if waits {
            ["Say yes on Spotify's own page", if cfg!(target_os = "macos") { "It opens in your Mac's browser. There are" } else { "It opens in the web window. There are" }, "two of them, one after the other"]
        } else {
            ["Spotify", "You sign in on Spotify's own page, once.", "A Premium account is needed for music."]
        };
        for (i, t) in t.iter().enumerate() {
            let t = short(p, t, w - 12);
            p.c.middle(x, my + if plain { 0 } else { 54 } + i as i32 * if plain { 8 } else { 12 }, w, &t, if i == 0 { TOP } else { quiet });
        }
        if self.bring.is_none() {
            let t = if waits || !self.there { "Once more" } else { "Sign in" };
            let tw = p.c.wide(t) + 9;
            tool(p, n, 8, x + (w - tw) / 2, my + if plain { 32 } else { 98 }, t, true);
        }
    }
}
fn waves_sign(p: &mut Pen, cx: i32, cy: i32, n: i32) {
    let r = 23;
    for j in -r..=r {
        for i in -r..=r {
            let d = (i as f32).hypot(j as f32);
            if d <= r as f32 {
                p.c.dot(cx + i, cy + j, if d > r as f32 - 1.5 { TOP } else { SEL });
            }
        }
    }
    for k in 0..3 {
        let half = 15 - k * 3;
        for i in -half..=half {
            let u = i as f32 / half as f32;
            let wob = ((n as f32 * 0.7 - i as f32 * 0.3).sin() * 1.3).round() as i32;
            let y = cy - 8 + k * 9 - ((1. - u * u) * 5.) as i32 + wob;
            p.c.rect(cx + i, y, 1, 3, GROUND);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_doors() {
        let (a, b) = ("Browse to: https://accounts.spotify.com/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A8989%2Fncspot_login", "Browse to: https://accounts.spotify.com/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A5588%2Flogin");
        assert!(crate::spotify::asked(a, false).is_some_and(|u| u.ends_with("ncspot_login")));
        assert_eq!(crate::spotify::asked("Authenticating the librespot streaming client...", false).as_deref(), Some(""));
        // the page of the second, asked by the first, would be refused
        assert!(crate::spotify::asked(b, false).is_none() && crate::spotify::asked(b, true).is_some());
    }
    #[test]
    fn what_it_says() {
        let v = json!({ "device": { "name": "PaperDesk" }, "repeat_state": "off", "shuffle_state": true, "progress_ms": 61000, "is_playing": true, "item": { "id": "spotify:track:abc", "name": "Song", "duration_ms": 200000, "artists": [{ "name": "A" }, { "name": "B" }], "album": { "images": [{ "url": "big", "width": 640 }, { "url": "mid", "width": 300 }] } } });
        let n = now_of(&v).unwrap();
        assert_eq!((n.id.as_str(), n.by.as_str(), n.at, n.long, n.cover.as_str(), n.mix, n.again), ("abc", "A, B", 61., 200., "mid", true, 0));
        assert!(now_of(&Value::Null).is_none());
    }
    #[test]
    fn pages() {
        let t = json!({ "id": "t1", "name": "Song", "artists": [{ "name": "A" }], "album": { "id": "al" }, "duration": { "secs": 65, "nanos": 0 } });
        let v = json!({ "Album": { "album": { "id": "al", "name": "Al", "artists": [], "release_date": "2020-01-01" }, "tracks": [t] } });
        let (b, g) = write(&Place::Thing("album", "al".into()), &v);
        assert!(matches!(&b[0], Block::Banner { name, .. } if name == "Al"));
        assert!(g.contains(&Go::Song("spotify:album:al".into(), "t1".into(), "al".into(), String::new())));
        assert!(b.iter().any(|b| matches!(b, Block::Song { right, .. } if right == "1:05")));
        for p in [Place::Home, Place::Liked, Place::Lists, Place::Next, Place::Words(String::new()), Place::Thing("artist", "x".into()), Place::Find("x".into()), Place::Browse, Place::Speakers] {
            for v in [Value::Null, json!([{}]), json!({ "tracks": [{}] }), json!("a\n\nb")] {
                write(&p, &v);
            }
        }
    }
}
