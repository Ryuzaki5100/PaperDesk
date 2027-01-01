//! Spotify. The music comes from `librespot`, a loudspeaker for Spotify that lives in the desktop's own mixer, so it is
//! heard wherever the desktop is heard; what there is and what plays is asked from `spotify_player`, which runs unseen.
//! Nobody's password is ever seen here: one signs in on Spotify's own page.

use std::{
    cell::{Cell, RefCell},
    io::{BufRead, BufReader, Read},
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
    page::{span, Block, Key, Page, GOES},
    sound::{cue, Cue, Voice},
    theme::*,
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
    let t = format!("# Written by PaperDesk.\nclient_port = {PORT}\nenable_streaming = \"Never\"\nenable_notify = false\nenable_media_control = false\nenable_cover_image_cache = false\napp_refresh_duration_in_ms = 1000\nplayback_refresh_duration_in_ms = 4000\n");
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
    let all = std::fs::read_dir(kept()).ok()?.flatten().filter(|f| f.file_name().to_string_lossy().ends_with("_token.json"));
    let f = all.max_by_key(|f| f.metadata().and_then(|m| m.modified()).ok())?;
    let v: Value = serde_json::from_slice(&std::fs::read(f.path()).ok()?).ok()?;
    Some(v["access_token"].as_str()?.to_string())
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
    again: bool,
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
        again: v["repeat_state"].as_str().is_some_and(|r| r != "off"),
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
}
struct Shared {
    now: Mutex<(Option<Now>, Instant, bool)>,
    trouble: Mutex<Option<String>>,
    /// until when somebody wants to know, in seconds since the start
    wanted: AtomicU64,
}
pub struct Player {
    pub trouble: Option<String>,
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
}
pub type Spots = Rc<RefCell<Player>>;
impl Drop for Player {
    fn drop(&mut self) {
        if let Some(mut c) = self.unseen.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
impl Player {
    pub fn shared(wake: Wake) -> Spots {
        let n = Instant::now();
        Rc::new(RefCell::new(Player {
            trouble: None, wake, to: None, shared: Arc::new(Shared { now: Mutex::new((None, n, false)), trouble: Mutex::new(None), wanted: AtomicU64::new(0) }), begun: n, now: None, seen: n, since: n, speaker: None, unseen: None, hold: None, tried: n,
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
        self.say(&["playback", w]);
    }
    pub fn seek(&mut self, to: f64) {
        let by = ((to - self.place()) * 1000.) as i64;
        if let Some(n) = &mut self.now {
            (n.at, self.seen) = (to, Instant::now());
        }
        self.say(&["playback", "seek", "--", &by.to_string()]);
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
        if self.speaker.is_none() && signed_in() {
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
        (self.now, self.seen) = (n, when);
        change
    }
}
/// Beside everything: does what was ordered, one after the other, and looks what plays.
fn watch(rx: &mpsc::Receiver<Order>, s: &Shared, wake: &Wake, begun: Instant) {
    let (mut next, mut first) = (Instant::now(), true);
    let device = |s: &Shared| {
        // without a loudspeaker nothing can play: ours, if no other one is chosen
        if s.now.lock().is_ok_and(|n| n.0.is_none()) {
            let _ = ask(&["connect", "--name", NAME]);
            std::thread::sleep(Duration::from_millis(700));
        }
    };
    loop {
        let order = match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(o) => o,
            Err(mpsc::RecvTimeoutError::Timeout) => Order::Look,
            Err(_) => return,
        };
        let r = match &order {
            Order::Look => Ok(Value::Null),
            Order::Do(a) => {
                if a.get(1).is_some_and(|a| a == "start") {
                    device(s);
                }
                ask(&a.iter().map(|s| s.as_str()).collect::<Vec<_>>())
            }
            Order::From(list, song) => {
                device(s);
                from(list, song).or_else(|_| ask(&["playback", "start", "track", "--id", song]))
            }
        };
        if let (Err(e), Ok(mut t)) = (&r, s.trouble.lock()) {
            *t = Some(plainly(e));
            wake();
        }
        if !matches!(order, Order::Look) {
            // it takes a moment until Spotify knows it itself
            (next, first) = (Instant::now() + Duration::from_millis(450), true);
            continue;
        }
        let wanted = s.wanted.load(SeqCst) > begun.elapsed().as_secs();
        let plays = s.now.lock().is_ok_and(|n| n.0.as_ref().is_some_and(|n| n.plays));
        if wanted || plays || first {
            let v = ask(&["get", "key", "playback"]);
            if let (Ok(v), Ok(mut g)) = (v, s.now.lock()) {
                *g = (now_of(&v), Instant::now(), true);
                drop(g);
                wake();
            }
        }
        next = Instant::now() + Duration::from_millis(if first { 1200 } else if plays || wanted { 4000 } else { 15_000 });
        first = false;
    }
}
fn plainly(e: &str) -> String {
    let l = e.to_lowercase();
    if l.contains("premium") {
        "Spotify lets only Premium accounts do that".into()
    } else if l.contains("no active device") || l.contains("no device") || l.contains("no playback") {
        "Nothing plays yet: choose a song".into()
    } else {
        format!("Spotify: {}", e.chars().take(70).collect::<String>())
    }
}
/// Starts a list at one of its songs. What is secret goes in by the back door, not in the list of programs.
fn from(list: &str, song: &str) -> Result<Value, String> {
    let t = token().ok_or("not signed in")?;
    let body = if list.starts_with("spotify:") { json!({ "context_uri": list, "offset": { "uri": format!("spotify:track:{song}") } }) } else { json!({ "uris": list.split(' ').skip_while(|i| *i != song).take(100).map(|i| format!("spotify:track:{i}")).collect::<Vec<_>>() }) };
    let c = format!("url = \"https://api.spotify.com/v1/me/player/play\"\nrequest = \"PUT\"\nheader = \"Authorization: Bearer {t}\"\nheader = \"Content-Type: application/json\"\ndata = {}\n", json!(body.to_string()));
    crate::kit::run("curl", &["-fsS", "--max-time", "10", "-K", "-"], Some(c.as_bytes())).map(|_| Value::Null)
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
    Find(String),
    Speakers,
}
#[derive(Clone, PartialEq, Debug)]
enum Go {
    To(Place),
    Play(&'static str, String, bool),
    Song(String, String), // out of which list
    Radio(&'static str, String),
    Liked(bool),
    Speaker(String),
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
            a.map(|a| json!({ "lists": a, "albums": b.unwrap_or_default(), "top": c.unwrap_or_default() }))
        })?,
        Place::Liked => k("user-liked-tracks")?,
        Place::Lists => k("user-playlists")?,
        Place::Albums => k("user-saved-albums")?,
        Place::People => k("user-followed-artists")?,
        Place::Next => k("queue")?,
        Place::Speakers => k("devices")?,
        Place::Words(_) => ask(&["lyrics"])?,
        Place::Thing(t, id) => ask(&["get", "item", t, "--id", id])?,
        Place::Find(t) => ask(&["search", t])?,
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
fn songs(v: &Value, list: &str, b: &mut Vec<Block>, g: &mut Vec<Go>, most: usize) {
    let all = v.as_array().map_or(&[][..], |v| v);
    let own = if list.is_empty() { all.iter().take(300).map(id).collect::<Vec<_>>().join(" ") } else { list.to_string() };
    for t in all.iter().take(most) {
        let al = id(&t["album"]);
        g.push(Go::Song(own.clone(), id(t)));
        let long = t["duration"]["secs"].as_f64().or(t["duration_ms"].as_f64().map(|m| m / 1000.)).unwrap_or(0.);
        b.push(Block::Row { sign: "music", pic: if al.is_empty() { String::new() } else { format!("sp:album/{al}") }, name: st(t, "name"), line: kit::bare(&names(&t["artists"])), right: said(long), go: g.len() - 1 });
    }
}
fn covers(v: &Value, kind: &'static str, b: &mut Vec<Block>, g: &mut Vec<Go>, most: usize) {
    let all = v.as_array().map_or(&[][..], |v| v);
    let c: Vec<_> = all
        .iter()
        .take(most)
        .map(|a| {
            g.push(Go::To(Place::Thing(kind, id(a))));
            let line = match kind {
                "album" => names(&a["artists"]),
                "playlist" => a["owner"][0].as_str().unwrap_or("").into(),
                _ => "artist".into(),
            };
            (format!("sp:{kind}/{}", id(a)), st(a, "name"), kit::bare(&line), g.len() - 1)
        })
        .collect();
    if !c.is_empty() {
        b.push(Block::Covers(c));
    }
}
fn write(p: &Place, v: &Value) -> Made {
    let (mut b, mut g) = (vec![], vec![]);
    let title = |b: &mut Vec<Block>, t: &str| b.push(Block::Title(t.into()));
    let keys = |b: &mut Vec<Block>, g: &mut Vec<Go>, k: Vec<(&str, Go)>| {
        let k = k.into_iter().map(|(t, go)| {
            g.push(go);
            Key(t.into(), g.len() - 1, false)
        });
        b.push(Block::Keys(k.collect()));
    };
    match p {
        Place::Home => {
            let h = (crate::days::now().1 / 60) as u8;
            title(&mut b, match h { 5..12 => "Good morning", 12..18 => "Good afternoon", _ => "Good evening" });
            b.push(Block::Gap(4));
            covers(&v["lists"], "playlist", &mut b, &mut g, 12);
            title(&mut b, "What you hear most");
            songs(&v["top"], "", &mut b, &mut g, 12);
            if v["albums"].as_array().is_some_and(|a| !a.is_empty()) {
                title(&mut b, "Your albums");
                b.push(Block::Gap(4));
                covers(&v["albums"], "album", &mut b, &mut g, 12);
            }
        }
        Place::Liked => {
            title(&mut b, "Songs you like");
            keys(&mut b, &mut g, vec![("Play all", Go::Liked(false)), ("Mixed", Go::Liked(true))]);
            songs(v, "", &mut b, &mut g, 2000);
        }
        Place::Lists => covers(v, "playlist", &mut b, &mut g, 400),
        Place::Albums => covers(v, "album", &mut b, &mut g, 400),
        Place::People => covers(v, "artist", &mut b, &mut g, 400),
        Place::Next => {
            title(&mut b, "What comes next");
            songs(inside(v, "queue").unwrap_or(v), "", &mut b, &mut g, 60);
        }
        Place::Speakers => {
            title(&mut b, "Where it plays");
            for d in v.as_array().map_or(&[][..], |v| v) {
                g.push(Go::Speaker(d["id"].as_str().unwrap_or("").into()));
                let on = d["is_active"] == true;
                let name = st(d, "name");
                let line = if name == NAME { "here, with everything else on this desktop".into() } else { d["type"].as_str().or(d["_type"].as_str()).unwrap_or("").to_string() };
                b.push(Block::Row { sign: if on { "play" } else { "music" }, pic: String::new(), name, line, right: if on { "on".into() } else { String::new() }, go: g.len() - 1 });
            }
        }
        Place::Words(_) => {
            b.push(Block::Gap(6));
            for l in v.as_str().unwrap_or("").lines() {
                b.push(Block::Text(vec![span(if l.is_empty() { " ".into() } else { kit::bare(l) }, 1)], 0));
                b.push(Block::Gap(3));
            }
        }
        Place::Thing(t, i) => {
            let me = inside(v, t).unwrap_or(v);
            let line = match *t {
                "album" => format!("{}  {}", names(&me["artists"]), st(me, "release_date").chars().take(4).collect::<String>()),
                "playlist" => me["owner"][0].as_str().unwrap_or("").into(),
                _ => "Artist".into(),
            };
            let all = inside(v, if *t == "artist" { "top_tracks" } else { "tracks" }).unwrap_or(&Value::Null);
            b.push(Block::Head { pic: format!("sp:{t}/{i}"), name: st(me, "name"), lines: vec![kit::bare(&line), if *t == "artist" { String::new() } else { format!("{} songs", all.as_array().map_or(0, |a| a.len())) }] });
            keys(&mut b, &mut g, vec![("Play", Go::Play(t, i.clone(), false)), ("Mixed", Go::Play(t, i.clone(), true)), ("Radio", Go::Radio(t, i.clone()))]);
            b.push(Block::Gap(4));
            songs(all, &if *t == "artist" { String::new() } else { format!("spotify:{t}:{i}") }, &mut b, &mut g, 2000);
            if *t == "artist" {
                title(&mut b, "Albums");
                b.push(Block::Gap(4));
                covers(inside(v, "albums").unwrap_or(&Value::Null), "album", &mut b, &mut g, 60);
                title(&mut b, "Sounds like them");
                b.push(Block::Gap(4));
                covers(inside(v, "related_artists").unwrap_or(&Value::Null), "artist", &mut b, &mut g, 20);
            }
        }
        Place::Find(_) => {
            songs(&v["tracks"], "", &mut b, &mut g, 8);
            for (k, t, n) in [("artists", "artist", "Artists"), ("albums", "album", "Albums"), ("playlists", "playlist", "Playlists")] {
                if v[k].as_array().is_some_and(|a| !a.is_empty()) {
                    title(&mut b, n);
                    b.push(Block::Gap(4));
                    covers(&v[k], t, &mut b, &mut g, 10);
                }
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
        let mut s = Spotify { spot, pics: Pics::new(wake.clone()), wake, way: vec![], now: 0, text: String::new(), tx, rx, door: None, web: None, say: None, born: n, asked: n, bar: Cell::new((0, 1)), words: String::new(), there: helpers(), bring: None, trouble: String::new() };
        s.get();
        s.go(Place::Home);
        s
    }
    /// What is missing comes by itself.
    fn get(&mut self) {
        if !self.there && self.bring.is_none() {
            self.trouble.clear();
            self.bring = Some(Later::start(&self.wake, || crate::kit::bring(&["spotify-player", "librespot"])));
        }
    }
    fn go(&mut self, at: Place) {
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
                if let Some(v) = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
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
    fn follow(&mut self, k: usize) -> Reply {
        let g = self.way[self.now].go.get(k)?.clone();
        let p = self.spot.borrow();
        match g {
            Go::Play(t, i, mix) => p.say(&if mix { vec!["playback", "start", "context", t, "--id", &i, "--shuffle"] } else { vec!["playback", "start", "context", t, "--id", &i] }),
            Go::Song(list, i) => p.tell(Order::From(list, i)),
            Go::Radio(t, i) => p.say(&["playback", "start", "radio", t, "--id", &i]),
            Go::Liked(mix) => p.say(&if mix { vec!["playback", "start", "liked", "--random"] } else { vec!["playback", "start", "liked"] }),
            Go::Speaker(i) => {
                p.say(&["connect", "--id", &i]);
                drop(p);
                self.ask(Place::Speakers, false);
            }
            Go::To(to) => {
                drop(p);
                self.go(to);
            }
        }
        None
    }
}
const SIDE: [(&str, fn() -> Place); 7] = [("Home", || Place::Home), ("Liked", || Place::Liked), ("Playlists", || Place::Lists), ("Albums", || Place::Albums), ("Artists", || Place::People), ("Next up", || Place::Next), ("Speakers", || Place::Speakers)];

impl App for Spotify {
    fn least(&self) -> (i32, i32) {
        (300, 160)
    }
    fn tick(&mut self) -> bool {
        let mut new = self.pics.news();
        self.spot.borrow().shared.wanted.store(self.spot.borrow().begun.elapsed().as_secs() + 8, SeqCst);
        while let Ok((at, r, last)) = self.rx.try_recv() {
            for s in self.way.iter_mut().filter(|s| s.at == at) {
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
        // the words belong to one song
        let id = self.spot.borrow().now.as_ref().map(|n| n.id.clone()).unwrap_or_default();
        if matches!(self.way[self.now].at, Place::Words(_)) && id != self.words && !id.is_empty() {
            self.words = id.clone();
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
        let foot = if plain { 24 } else { 44 };
        let top = if plain { 16 } else { TOOLS };
        let side = if w > 360 && !plain { 72 } else { 0 };
        let body = (x + side, y + top, w - side, h - top - foot);
        p.touch(body, n, 9);
        match &sheet.page {
            Some(page) => page.draw(p, n, body, &self.pics, front),
            None => match &sheet.trouble {
                Some(t) => {
                    let t = short(p, t, body.2 - 16);
                    p.c.middle(body.0, body.1 + body.3 / 2, body.2, &t, quiet);
                }
                None => waves(p, body, self.asked),
            },
        }
        if side > 0 {
            let (g, line, soft) = (p.ground(), p.line(), p.soft());
            p.c.rect(x, y + top, side, body.3, g);
            p.c.rect(x + side - 1, y + top, 1, body.3, line);
            for (i, (t, to)) in SIDE.iter().enumerate() {
                let (ry, k) = (y + top + 5 + i as i32 * 15, 20 + i);
                let on = sheet.at == to();
                let over = p.over(n, k);
                if on || over {
                    p.c.field(x + 4, ry, side - 9, 14, if on { SEL } else { soft }, if on { SEL } else { soft }, p.round);
                }
                p.c.text(x + 9 + (over && !on) as i32, ry + 3, t, if on { GROUND } else if over { TOP } else { quiet });
                p.touch((x + 2, ry, side - 4, 15), n, k);
            }
        }
        tools(p, (x, y, w));
        tool(p, n, 1, x + 4, y, "back", false);
        tool(p, n, 2, x + 22, y, "next", false);
        let mut ex = x + 42;
        if side == 0 {
            tool(p, n, 20, ex, y, "Home", sheet.at == Place::Home);
            tool(p, n, 22, ex + 36, y, "Lists", sheet.at == Place::Lists);
            ex += 80;
        }
        tool(p, n, 3, x + w - 46, y, "Words", matches!(sheet.at, Place::Words(_)));
        entry(p, (ex, y + 1, (x + w - 52 - ex).max(40)), &self.text, "Songs, artists, albums", front);
        // what plays
        let fy = y + h - foot;
        let (g, line) = (p.ground(), p.line());
        p.c.rect(x, fy, w, foot + 1, g);
        if !plain {
            p.c.rect(x, fy, w, 1, line);
        }
        let Some(now) = &spot.now else {
            if !hint(p, n, 10, x, fy + foot / 2 - 8, w) {
                p.c.middle(x, fy + foot / 2 - 3, w, "Choose something to hear", quiet);
            }
            return;
        };
        let t = p.d.begun.elapsed().as_secs_f32();
        let turn = if now.plays { (t * 12.).floor() / 12. * 2.2 } else { 0. };
        let come = p.part(spot.since, 460., 0.);
        let mut tx = x + 8;
        if !plain {
            record(p, (x + 7, fy + 6, 33), (!now.cover.is_empty()).then_some((&self.pics, now.cover.as_str())), turn, come);
            tx = x + 58;
        }
        let beat = 64;
        let room = x + w - tx - beat - 52;
        let off = ((1. - out(come)) * 24.) as i32;
        let (a, b) = (short(p, &kit::bare(&now.title), room), short(p, &kit::bare(&now.by), room));
        p.c.text(tx + off, fy + if plain { 0 } else { 6 }, &a, TOP);
        p.c.text(tx - off.min(8), fy + if plain { 8 } else { 16 }, &b, quiet);
        let rx = x + w - 48;
        tool(p, n, 11, rx - 16, fy + 3, "heart", false);
        tool(p, n, 12, rx + 3, fy + 3, "mix", now.mix);
        tool(p, n, 13, rx + 22, fy + 3, "again", now.again);
        dance(p, (rx - beat - 10, fy + 4, beat - 10, 16), now.plays && now.on == NAME);
        self.bar.set(hands(p, n, 4, (tx - 4, fy + if plain { 16 } else { 25 }, x + w - 10 - tx), now.plays, spot.place(), now.long));
        if hint_wanted(now) {
            hint(p, n, 10, x + side, fy - 20, w - side);
        }
    }
    fn key(&mut self, c: Code, m: u8) -> Reply {
        let page = self.way[self.now].page.as_ref();
        let empty = self.text.is_empty();
        match c {
            Code::Enter if !self.text.trim().is_empty() => {
                let t = std::mem::take(&mut self.text);
                self.go(Place::Find(t.trim().into()));
            }
            Code::Enter => {
                if let Some(k) = page.and_then(|p| p.chosen()) {
                    return self.follow(k);
                }
            }
            Code::Char(' ') if empty => self.spot.borrow_mut().order("toggle"),
            Code::Left | Code::Right if m & SHIFT != 0 => self.spot.borrow_mut().order(if c == Code::Left { "previous" } else { "next" }),
            Code::Left | Code::Right if m & ALT == 0 && empty && page.is_some_and(|p| p.side(if c == Code::Left { -1 } else { 1 })) => {}
            Code::Left | Code::Right if m & ALT != 0 || empty => return self.click(if c == Code::Left { 1 } else { 2 }, (0, 0), false),
            Code::Esc => self.text.clear(),
            Code::Char('u') if m & CTRL != 0 => self.text.clear(),
            Code::Back if self.text.pop().is_none() => return self.click(1, (0, 0), false),
            Code::Char(l) if m & !SHIFT == 0 => self.text.push(l),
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
            7 => {
                let (x, w) = self.bar.get();
                let long = self.spot.borrow().now.as_ref().map_or(0., |n| n.long);
                self.spot.borrow_mut().seek((at.0 - x) as f64 / w.max(1) as f64 * long);
            }
            8 if !self.there => self.get(),
            8 => return self.sign_in(),
            10 => return Some(Say::Set("sound.afar", "on".into())),
            11 => {
                self.spot.borrow().say(&["like"]);
                return Some(Say::Tell("It is among the songs you like".into()));
            }
            12 | 13 => {
                let mut s = self.spot.borrow_mut();
                if let Some(n) = &mut s.now {
                    if k == 12 { n.mix ^= true } else { n.again ^= true }
                }
                s.say(&["playback", if k == 12 { "shuffle" } else { "repeat" }]);
            }
            20..=26 => self.go(SIDE[k - 20].1()),
            k if k >= GOES => return self.follow(k - GOES),
            _ => {}
        }
        None
    }
    fn wheel(&mut self, down: bool) {
        if let Some(p) = &self.way[self.now].page {
            p.roll.by(if down { 48 } else { -48 });
        }
    }
    fn paste(&mut self, t: &str) {
        self.text.extend(t.chars().filter(|c| !c.is_control()));
    }
}
fn hint_wanted(n: &Now) -> bool {
    n.plays && n.on == NAME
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
        assert_eq!((n.id.as_str(), n.by.as_str(), n.at, n.long, n.cover.as_str(), n.mix, n.again), ("abc", "A, B", 61., 200., "mid", true, false));
        assert!(now_of(&Value::Null).is_none());
    }
    #[test]
    fn pages() {
        let t = json!({ "id": "t1", "name": "Song", "artists": [{ "name": "A" }], "album": { "id": "al" }, "duration": { "secs": 65, "nanos": 0 } });
        let v = json!({ "Album": { "album": { "id": "al", "name": "Al", "artists": [], "release_date": "2020-01-01" }, "tracks": [t] } });
        let (b, g) = write(&Place::Thing("album", "al".into()), &v);
        assert!(matches!(&b[0], Block::Head { name, .. } if name == "Al"));
        assert!(g.contains(&Go::Song("spotify:album:al".into(), "t1".into())));
        assert!(b.iter().any(|b| matches!(b, Block::Row { right, .. } if right == "1:05")));
        for p in [Place::Home, Place::Liked, Place::Lists, Place::Next, Place::Words(String::new()), Place::Thing("artist", "x".into()), Place::Find("x".into()), Place::Speakers] {
            for v in [Value::Null, json!([{}]), json!({ "tracks": [{}] }), json!("a\n\nb")] {
                write(&p, &v);
            }
        }
    }
}
