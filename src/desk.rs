//! The desktop's state and what everything does: windows, spaces, menus, search. What it looks like is in draw.rs.
//!
//! A window has its place in characters, and while it is pushed about also in the terminal's pixels (`off`): its frame
//! follows the hand exactly, the letters inside go along in steps of a character. Let go, it slides onto the grid.

use crate::{
    apps::{self, App, Book, Calendar, Diary, Notes, Reminders, Say},
    canvas::Canvas,
    config::Store,
    files::{self, Files},
    keys::{self, Code, In, COMMANDS},
    machine::{Every, Machine},
    motion::{self, Come, Ghost, Go, Way},
    screen::{Geo, Screen},
    server::Msg,
    settings::{self, Kind},
    shell::{Shell, Wish},
    sky::{Above, Weather},
    theme::{self, Palette},
    viewer::{self, Film, Picture},
    web::{self, Browser, Ev, Page},
};
use std::{path::PathBuf, sync::mpsc::SyncSender, sync::Arc, time::Instant};

pub enum Inside {
    Shell(Box<Shell>),
    Settings {
        tab: usize,
        row: usize,
        catching: bool,
    },
    Machine,
    Web(Box<Page>),
    Files(Box<Files>),
    App(Box<dyn App>),
}
type Place = (i32, i32, i32, i32);
pub struct Win {
    pub id: u64,
    pub name: String,
    pub icon: String,
    pub inside: Inside,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub off: (i32, i32),
    pub slot: u64, // its turn among the tiles
    pub space: usize,
    pub hidden: bool,
    pub before: Option<(i32, i32, i32, i32)>, // its place before it was made large
    /// Where it was before the screen got too small for it, and where it had to go.
    pub squeezed: Option<(Place, Place)>,
    /// since when it is seen as it is
    pub since: Instant,
}
impl Win {
    pub fn place(&self) -> (i32, i32, i32, i32) {
        (self.x, self.y, self.w, self.h)
    }
    fn least(&self, g: &Geo) -> (i32, i32) {
        match &self.inside {
            Inside::App(a) => g.cells(a.least().0, a.least().1),
            Inside::Shell(_) => (24, 7),
            Inside::Settings { .. } => g.cells(306, 130),
            Inside::Machine => g.cells(150, 100),
            Inside::Web(_) => g.cells(150, 100),
            Inside::Files(_) => g.cells(160, 110),
        }
    }
}

/// What a place on the screen does. The last one drawn at a point counts.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Nothing,
    Inside(u64),
    Title(u64),
    Edge(u64, bool, bool, bool), // left, right, bottom
    Close(u64),
    Hide(u64),
    Full(u64),
    Bar(usize),
    Item(usize),
    Dock(usize),
    Space(usize),
    Tab(u64, usize),
    Row(u64, usize),
    Step(u64, usize, i32),
    Found(usize),
    /// 0 back, 1 forward, 2 again, 3 the address
    Web(u64, u8),
    /// 0 back, 1 forward, 2 icons, 3 list
    Folder(u64, u8),
    /// a place at the side of a folder
    Place(u64, usize),
    /// a folder this one lies in
    Crumb(u64, usize),
    Control(usize),
    /// a place in one of the small programs, which knows itself what it is
    App(u64, usize),
    /// what lies on the desktop
    Widget(usize),
    Center,
    /// the dock beside its icons
    Tray,
}
pub struct Hit {
    pub r: (i32, i32, i32, i32), // in the canvas's pixels
    pub act: Act,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Command(&'static str),
    App(String),
    Window(u64),
    Set(&'static str, String),
    Page(usize, usize),
    Run(String),
    New(String),
    HideAll(String),
    CloseAll(String),
    /// an app's place in the dock, one on or one back
    Shift(String, i32),
    /// out of the dock
    Off(String),
    /// with what is chosen in the folder in front
    File(&'static str),
}
pub struct Item {
    pub name: String,
    pub line: String,
    pub icon: String,
    pub what: Do,
}

pub enum Mode {
    Plain,
    Menu { open: usize, at: usize },
    Search { text: String, at: usize },
    Dock { at: usize },
    Arrange,
    Control { at: usize },
    /// what can be done with an icon of the dock
    Icon { n: usize, at: usize },
    /// what can be done in a folder: with what is chosen there, or with the folder; where it was clicked
    File { row: bool, at: usize, place: (i32, i32) },
}
impl Mode {
    /// what opens over everything else; 0: nothing
    fn panel(&self) -> u8 {
        match self {
            Mode::Menu { .. } => 1,
            Mode::Search { .. } => 2,
            Mode::Control { .. } => 3,
            Mode::Icon { .. } => 4,
            Mode::File { .. } => 5,
            _ => 0,
        }
    }
}

enum Held {
    Move {
        id: u64,
        from: (i32, i32),
        at: (i32, i32),
    }, // in pixels: where the hand began, where the window was
    Size {
        id: u64,
        from: (i32, i32),
        was: (i32, i32, i32, i32),
        left: bool,
        right: bool,
        bottom: bool,
    },
    Shell(u64),
    /// an icon of the dock: let go it opens, held longer it says what else it can do
    Icon(usize, Instant),
    /// things out of a folder: from which window, where they were taken, whether they are on their way
    File(u64, (i32, i32), bool),
    Other,
}

const SHARP: u128 = 200;
/// One step of the small films, in ms.
const STEP: u128 = 90;
/// So long, at most, is a thing on its way to its place inside a window.
const SCENE: f32 = 900.;

pub struct Desk {
    pub store: Store,
    pub geo: Geo,
    pub fine: bool,
    cell: (i32, i32),
    pub wins: Vec<Win>, // the last one is in front
    pub space: usize,
    pub mode: Mode,
    pub hits: Vec<Hit>,
    pub over: Option<Act>,
    pub pointer: (i32, i32),
    held: Option<Held>,
    pub comes: Vec<Come>,
    pub ghosts: Vec<Ghost>,
    /// icons that hop, places where it sparkles, fields of the control center that change, what was just pressed
    pub hops: Vec<(String, Instant)>,
    pub sparks: Vec<((i32, i32), Instant)>,
    pub flips: Vec<(usize, Instant)>,
    pub press: Option<(Act, Instant)>,
    /// the space that goes, and since when
    pub slide: Option<(usize, Instant)>,
    /// how far the dock has grown under the pointer
    pub swell: f32,
    swelled: Instant,
    hand: Instant, // when the pointer was last heard of
    /// what is open over everything, since when, and where it was drawn
    panel: u8,
    pub panel_since: Instant,
    pub panel_at: Option<motion::R>,
    pub note_at: Option<motion::R>,
    pub begun: Instant,
    /// only letters inside shells are new
    pub written: bool,
    blink: Every,
    pub machine: Machine,
    pub book: Book,
    pub sky: Above,
    /// what was copied in a folder, and whether it goes away there
    pub clip: Option<(Vec<PathBuf>, bool)>,
    /// the wallpaper with the widgets on it, and what a click on them does
    pub under: Option<(Canvas, Vec<(motion::R, Act)>)>,
    pub widgets_since: Instant,
    /// a reminder rings
    pub ring: Option<Instant>,
    over_since: Instant,
    step: Every,
    looped: bool,
    browser: Option<Browser>,
    soft: Option<Instant>, // since when pages change so fast that half as fine will do
    painted: Instant,
    wheeled: Instant,
    pub focus: Option<u64>, // the window that has the whole screen
    pub near: bool,         // the pointer is where a hidden dock comes out
    pub host: String,
    pub note: Option<(String, Instant)>,
    pub pal: Palette,
    pub colors: theme::Shell,
    pub canvas: Canvas,
    pub paper: Option<Canvas>, // the wallpaper, drawn once
    pub dirty: bool,
    pub leave: bool,
    pub quit: bool,
    /// goes out before the next picture: the clipboard
    pub say: Vec<u8>,
    tx: SyncSender<Msg>,
    ids: u64,
    clock: (String, String),
    look_at: Every,
    slid: Instant,
    click: (Instant, u64),
    tap: (Instant, (i32, i32), u32), // clicks in pages: when, where, how many
}

impl Desk {
    pub fn new(dir: PathBuf, tx: SyncSender<Msg>) -> Desk {
        let store = Store::open(dir);
        let geo = Geo::new(80, 24, (8, 16), false);
        let pal = theme::palette(false, theme::hue(""));
        let mut d = Desk {
            colors: theme::shell("look", false, &pal),
            pal,
            store,
            geo,
            fine: false,
            cell: (8, 16),
            wins: vec![],
            space: 0,
            mode: Mode::Plain,
            hits: vec![],
            over: None,
            pointer: (-1, -1),
            held: None,
            comes: vec![],
            ghosts: vec![],
            hops: vec![],
            sparks: vec![],
            flips: vec![],
            press: None,
            slide: None,
            swell: 0.,
            swelled: Instant::now(),
            hand: Instant::now(),
            panel: 0,
            panel_since: Instant::now(),
            panel_at: None,
            note_at: None,
            begun: Instant::now(),
            written: false,
            blink: Every::new(70),
            machine: Machine::default(),
            book: Book::new(std::cell::RefCell::new(Diary::open(apps::home().join("diary.json")))),
            sky: Above::default(),
            clip: None,
            under: None,
            widgets_since: Instant::now(),
            ring: None,
            over_since: Instant::now(),
            step: Every::new(STEP),
            looped: false,
            browser: None,
            soft: None,
            painted: Instant::now(),
            wheeled: Instant::now(),
            focus: None,
            near: false,
            host: host(),
            note: None,
            canvas: Canvas::default(),
            paper: None,
            dirty: true,
            leave: false,
            quit: false,
            say: vec![],
            tx,
            ids: 0,
            clock: Default::default(),
            look_at: Every::new(2000),
            slid: Instant::now(),
            click: (Instant::now(), 0),
            tap: (Instant::now(), (0, 0), 1),
        };
        d.configured();
        let t = d.book.borrow_mut().trouble.take();
        t.into_iter().for_each(|t| d.tell(t));
        d
    }

    // the machine around it ----------------------------------------------------------------------------------------
    pub fn resize(&mut self, geo: Geo, fine: bool, cell: (i32, i32)) {
        let first = self.wins.is_empty();
        (self.geo, self.fine, self.cell) = (geo, fine, cell);
        self.canvas = geo.canvas();
        (self.paper, self.under) = (None, None);
        self.widgets_since = Instant::now();
        self.dirty = true;
        self.held = None;
        for i in 0..self.wins.len() {
            if self.wins[i].before.is_some() {
                let full = self.area();
                self.put(i, full);
            } else {
                // nothing is left under the dock or outside
                let now = self.wins[i].place();
                let was = match self.wins[i].squeezed {
                    Some((was, got)) if got == now => was, // nobody has moved it since
                    _ => now,
                };
                let ((ax, ay, aw, ah), (x, y, w, h)) = (self.area(), was);
                let (w, h) = (w.min(aw), h.min(ah));
                self.put(i, (x.min(ax + aw - w).max(ax), y.min(ay + ah - h).max(ay), w, h));
                let got = self.wins[i].place();
                self.wins[i].squeezed = (got != was).then_some((was, got));
            }
        }
        if first {
            self.run_app("b-shell");
        }
        self.settle();
        self.calm();
    }
    pub fn let_go(&mut self) {
        self.held = None;
        self.mode = Mode::Plain;
        self.calm();
    }
    /// Whatever moves is at its end.
    fn calm(&mut self) {
        self.comes.clear();
        self.ghosts.clear();
        self.hops.clear();
        (self.panel, self.panel_at, self.note_at, self.slide, self.swell) = (0, None, None, None, 0.);
    }
    /// Nothing moves where there are only characters, or if one does not want it.
    pub fn lively(&self) -> bool {
        self.geo.pixels && self.store.config.windows.zoom
    }
    fn px(&self, (x, y, w, h): Place) -> motion::R {
        let g = &self.geo;
        (x * g.cw / g.p, y * g.ch / g.p, w * g.cw / g.p, h * g.ch / g.p)
    }
    fn come(&mut self, id: u64, way: Way, from: motion::R) {
        if self.lively() && !self.comes.iter().any(|c| c.id == id) {
            self.comes.push(Come { id, way, from, begun: Instant::now() });
        }
    }
    /// What of the last picture is there goes away.
    fn fade(&mut self, r: Option<motion::R>, dx: i32, dy: i32) {
        let Some(r) = r.filter(|_| self.lively()) else { return };
        let r = motion::whole(r, &self.geo, &self.canvas);
        let none = ratatui_core::buffer::Buffer::empty(ratatui_core::layout::Rect::ZERO);
        let sheet = motion::sheet(&self.canvas, &none, &self.pal, &self.geo, r);
        self.ghosts.push(Ghost { sheet, r, go: Go::Fade(dx, dy), begun: Instant::now() });
    }
    /// Another space comes in from the side it lies at.
    fn to_space(&mut self, n: usize) {
        if n != self.space && self.lively() {
            self.slide = Some((self.space, Instant::now()));
        }
        self.space = n;
    }

    /// After a setting has changed.
    fn configured(&mut self) {
        let c = &self.store.config;
        self.pal = theme::palette(c.paper(), c.pair());
        self.colors = theme::shell(&c.shell.colors, c.paper(), &self.pal);
        self.pal[theme::TERM as usize] = self.colors.bg;
        (self.paper, self.under) = (None, None);
        self.dirty = true;
        let s = c.shell.clone();
        for w in &mut self.wins {
            if let Inside::Shell(t) = &mut w.inside {
                t.setup(&s);
            }
        }
        if let Some(t) = self.store.trouble.clone() {
            self.tell(t);
        }
        self.settle();
        self.look_up();
    }
    /// The weather, if somebody wants to see it.
    fn look_up(&mut self) {
        let c = &self.store.config.widgets;
        let seen = c.show && c.weather || self.wins.iter().any(|w| w.icon == "partly");
        if seen || c.place.is_empty() {
            let tx = self.tx.clone();
            if self.sky.borrow_mut().look(&c.place, &c.unit, move |r| _ = tx.send(Msg::Sky(r))) {
                (self.under, self.dirty) = (None, true);
            }
        }
    }
    pub fn heard_sky(&mut self, r: Result<crate::sky::Report, String>) {
        self.sky.borrow_mut().heard(r);
        (self.under, self.dirty) = (None, true);
    }
    /// With tiles, every window finds its place again.
    fn settle(&mut self) {
        if self.store.config.windows.layout == "tiles"
            && !matches!(self.held, Some(Held::Move { .. }))
        {
            self.side_by_side();
        }
        self.fit_focus();
    }
    fn fit_focus(&mut self) {
        let (c, r) = (self.geo.cols, self.geo.rows);
        for w in &mut self.wins {
            if let Inside::Shell(t) = &mut w.inside {
                if self.focus == Some(w.id) {
                    let (c, r) = crate::draw::fits(t, &self.geo, (c, r));
                    t.resize(c, r)
                } else {
                    let (c, r) = crate::draw::fits(t, &self.geo, (w.w - 2, w.h - 3));
                    t.resize(c, r)
                }
            }
        }
        self.dirty = true;
    }
    /// The window that is alone on the screen, if one is.
    pub fn alone(&self) -> Option<usize> {
        self.front()
            .filter(|i| Some(self.wins[*i].id) == self.focus)
    }
    pub fn dock_seen(&self) -> bool {
        match self.store.config.dock.show.as_str() {
            "always" => true,
            "edge" => self.near || matches!(self.mode, Mode::Dock { .. } | Mode::Icon { .. }),
            _ => matches!(self.mode, Mode::Dock { .. } | Mode::Icon { .. }),
        }
    }
    pub fn tell(&mut self, t: impl Into<String>) {
        self.note = Some((t.into(), Instant::now()));
        self.ring = None;
        self.dirty = true;
    }
    /// A reminder: it rings, shakes, and its icon hops.
    fn alarm(&mut self, t: String) {
        self.tell(t);
        self.ring = Some(Instant::now());
        self.say.push(7);
        if self.lively() {
            self.hops.push(("reminders".into(), Instant::now()));
        }
    }
    /// Which step of a film it is, for what the pointer is on, as long as somebody is there.
    pub fn film(&self, a: &Act) -> Option<i32> {
        let free = matches!(self.held, None | Some(Held::File(..))) && matches!(self.mode, Mode::Plain | Mode::Search { .. });
        let on = self.over.as_ref() == Some(a) && self.lively() && free && self.hand.elapsed().as_secs() < 4;
        on.then(|| (self.over_since.elapsed().as_millis() / STEP) as i32)
    }
    /// The same for a window that moves by itself: only the one in front, and not for ever.
    pub fn plays(&self, id: u64) -> Option<i32> {
        let w = self.front().map(|i| &self.wins[i]).filter(|w| w.id == id)?;
        let on = match &w.inside {
            Inside::App(a) => a.loops(),
            Inside::Machine => true,
            Inside::Files(f) => f.all.is_empty() && !f.busy && f.trouble.is_none(),
            _ => false,
        };
        let near = self.hand.elapsed().as_secs() < 6 || w.since.elapsed().as_secs() < 6;
        (on && near && self.lively() && matches!(self.mode, Mode::Plain)).then(|| (self.begun.elapsed().as_millis() / STEP) as i32)
    }
    fn looping(&self) -> bool {
        let over = self.over.as_ref().is_some_and(|a| match a {
            Act::Row(id, _) => self.index(*id).is_some_and(|i| matches!(self.wins[i].inside, Inside::Files(_))),
            Act::Dock(_) | Act::Widget(_) | Act::Found(_) | Act::Bar(0) => true,
            _ => false,
        } && self.film(a).is_some());
        over || self.ring.is_some() && self.note.is_some() && self.lively() || self.front().is_some_and(|i| self.plays(self.wins[i].id).is_some())
    }
    /// Something in a window, or on the desktop, is still on its way to its place.
    fn scenes(&self) -> bool {
        let young = |t: Instant| motion::part(t, SCENE) < 1.;
        self.lively()
            && (young(self.widgets_since)
                || self.here().iter().any(|i| match &self.wins[*i].inside {
                    Inside::App(a) => a.since().is_some_and(young),
                    Inside::Files(f) => young(f.since),
                    Inside::Machine | Inside::Settings { .. } => young(self.wins[*i].since),
                    _ => false,
                }))
    }
    /// Pictures that were being read, and films.
    pub fn woken(&mut self) {
        for w in &mut self.wins {
            if let Inside::App(a) = &mut w.inside {
                if a.tick() {
                    self.dirty |= !w.hidden && w.space == self.space;
                    if a.plays() {
                        self.soft = Some(Instant::now());
                    }
                }
            }
        }
    }
    fn said(&mut self, i: usize, r: apps::Reply) {
        (self.under, self.dirty) = (None, true);
        if let Inside::App(a) = &self.wins[i].inside {
            // pictures are called what they are
            if let Some(n) = a.name().filter(|_| self.wins[i].icon == "picture") {
                self.wins[i].name = n;
            }
        }
        match r {
            Some(Say::Tell(t)) if !t.is_empty() => self.tell(t),
            Some(Say::Set(k, v)) => self.set(k, v.into()),
            _ => {}
        }
    }

    pub fn tick(&mut self) {
        if self.look_at.due() {
            let old = self.machine.clone();
            self.machine.read();
            let c = &self.store.config.bar;
            let seen = self
                .wins
                .iter()
                .any(|w| matches!(w.inside, Inside::Machine) && !w.hidden && w.space == self.space);
            if seen {
                self.machine.ask();
            }
            self.dirty |= seen
                || self.store.config.widgets.show && self.store.config.widgets.machine
                || c.temperature && old.heat != self.machine.heat
                || c.load
                    && old.load.map(|v| (v * 100.) as i32)
                        != self.machine.load.map(|v| (v * 100.) as i32);
            for w in &mut self.wins {
                if let Inside::Files(f) = &mut w.inside {
                    f.refresh();
                }
            }
            if self.store.refresh() {
                self.configured();
            }
            self.under = None;
            let due = self.book.borrow_mut().due();
            due.into_iter().for_each(|t| self.alarm(t));
            self.look_up();
        }
        for w in &mut self.wins {
            if let Inside::App(a) = &mut w.inside {
                self.dirty |= a.tick();
            }
        }
        let now = crate::machine::clock(&self.store.config.bar.clock);
        if now != self.clock {
            self.clock = now;
            self.dirty = true;
        }
        if self
            .note
            .as_ref()
            .is_some_and(|n| n.1.elapsed().as_secs() >= if self.ring.is_some() { 9 } else { 4 })
        {
            let at = self.note_at.take();
            self.fade(at, 14, 0);
            (self.note, self.ring) = (None, None);
            self.dirty = true;
        }
    }
    pub fn clock(&self) -> &(String, String) {
        &self.clock
    }

    pub fn heard(&mut self, id: u64, b: Option<Vec<u8>>) {
        let Some(i) = self.wins.iter().position(|w| w.id == id) else {
            return;
        };
        let Some(b) = b else { return self.close(id) };
        let seen = !self.wins[i].hidden && self.wins[i].space == self.space;
        let Inside::Shell(t) = &mut self.wins[i].inside else {
            return;
        };
        let wishes = t.heard(&b, &self.colors);
        if self.geo.pixels && t.size == 100 {
            self.written |= seen;
        } else {
            self.dirty |= seen;
        }
        for w in wishes {
            match w {
                Wish::Title(t) => {
                    let t: String = t.chars().filter(|c| !c.is_control()).take(60).collect();
                    let t = if t.is_empty() { "Shell".into() } else { t };
                    self.dirty |= seen && t != self.wins[i].name;
                    self.wins[i].name = t;
                }
                Wish::Clipboard(t) => self.copy(&t),
                Wish::Bell => self.say.push(7),
            }
        }
    }
    fn copy(&mut self, t: &str) {
        self.say
            .extend(format!("\x1b]52;c;{}\x1b\\", keys::base64(t.as_bytes())).bytes());
    }
    fn pages(wins: &mut [Win]) -> Vec<(u64, &mut Page)> {
        wins.iter_mut()
            .filter_map(|w| match &mut w.inside {
                Inside::Web(p) => Some((w.id, &mut **p)),
                _ => None,
            })
            .collect()
    }
    pub fn heard_web(&mut self, e: Ev) {
        if matches!(e, Ev::Gone) {
            if self.browser.take().is_some() {
                let all: Vec<u64> = Self::pages(&mut self.wins).iter().map(|p| p.0).collect();
                if !all.is_empty() {
                    self.tell("The browser has ended");
                }
                all.into_iter().for_each(|w| self.close(w));
            }
            return;
        }
        let Some(b) = &mut self.browser else { return };
        if matches!(e, Ev::Frame { .. }) {
            if self.painted.elapsed().as_millis() < 160 {
                self.soft = Some(Instant::now());
            }
            self.painted = Instant::now();
        }
        for w in b.heard(e, Self::pages(&mut self.wins)) {
            match w {
                web::Wish::Draw => self.dirty = true,
                web::Wish::Name(id, t) => {
                    if let Some(i) = self.index(id) {
                        self.wins[i].name = if t.is_empty() { "Web".into() } else { t };
                    }
                }
                web::Wish::Copy(t) => {
                    if !t.is_empty() {
                        self.copy(&t);
                        self.tell("Copied");
                    }
                }
                web::Wish::Tell(t) => self.tell(t),
            }
        }
    }
    /// The web in a window; where that cannot be, the web as text in a shell.
    fn open_web(&mut self, a: &str, icon: &str, to: &str) {
        let c = self.store.config.web.clone();
        let Some(program) = web::program(&c).filter(|_| self.geo.pixels) else {
            if self.geo.pixels {
                self.tell("No Chromium or Firefox found: the web as text");
            }
            return self.open_shell(a, icon, &format!("w3m '{}'", to.replace('\'', "%27")));
        };
        if self.browser.is_none() {
            let tx = self.tx.clone();
            let dark = (c.look != "own").then(|| !self.store.config.paper());
            match Browser::start(&program, &c, dark, move |e| tx.send(Msg::Web(e)).is_ok()) {
                Ok(b) => self.browser = Some(b),
                Err(e) => return self.tell(e),
            }
        }
        let (_, _, w, h) = self.area();
        let (to, size) = (to.to_string(), (w * 3 / 4, h * 9 / 10));
        self.add(a, icon, size, |d, id, _| {
            if let Some(b) = &mut d.browser {
                b.open(id);
            }
            Ok(Inside::Web(Box::new(Page::new(to))))
        });
    }
    fn open_files(&mut self, name: &str, icon: &str, dir: PathBuf) {
        self.add(name, icon, self.geo.cells(400, 236), |_, _, _| Ok(Inside::Files(Box::new(Files::new(dir)))));
    }
    /// Enter, or two clicks, on something in a folder.
    fn open_entry(&mut self, i: usize) {
        let Inside::Files(f) = &mut self.wins[i].inside else { return };
        let (Some(p), Some(e)) = (f.path(), f.all.get(f.at)) else { return };
        if f.dir == files::trash() {
            let t = f.back().unwrap_or_else(|e| e);
            return self.tell(t);
        }
        if e.dir {
            f.go(p);
            self.wins[i].name = f.name();
            return;
        }
        let (icon, path) = (e.icon, p.to_string_lossy().to_string());
        let tx = self.tx.clone();
        let wake: viewer::Wake = Arc::new(move || _ = tx.send(Msg::Wake));
        let (_, _, aw, ah) = self.area();
        let size = (aw * 7 / 10, ah * 17 / 20);
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        if !self.geo.pixels && matches!(icon, "picture" | "film") {
            return self.tell("This terminal cannot show pictures");
        }
        if viewer::is_picture(&p) {
            return self.add(&name, "picture", size, |_, _, _| Ok(Inside::App(Box::new(Picture::new(&p, wake)))));
        }
        if viewer::is_film(&p) {
            let Some(with) = viewer::player() else { return self.tell("For films, ffmpeg has to be there") };
            return self.add(&name, "film", size, |_, _, _| Ok(Inside::App(Box::new(Film::new(&p, with, wake)))));
        }
        let shown = matches!(icon, "web" | "picture") && self.geo.pixels && web::program(&self.store.config.web).is_some();
        if shown {
            let url: String = path
                .bytes()
                .map(|b| if b.is_ascii_alphanumeric() || b"/._-~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
                .collect();
            return self.open_web("Web", "web", &format!("file://{url}"));
        }
        if matches!(icon, "picture" | "music") {
            return self.tell("There is nothing here that opens it");
        }
        self.edit(&p);
    }
    /// What can be done with what is chosen in the folder in front, or in the folder itself.
    pub fn file_menu(&self, row: bool) -> Vec<Item> {
        let Some(Inside::Files(f)) = self.front().map(|i| &self.wins[i].inside) else { return vec![] };
        let mut v = vec![];
        let mut add = |name: &str, line: &str, what: &'static str| v.push(Item { name: name.into(), line: line.into(), icon: String::new(), what: Do::File(what) });
        let many = f.picked.len() > 1;
        let paste = self.clip.as_ref().map(|c| match (c.0.len(), c.0[0].file_name()) {
            (1, Some(n)) => n.to_string_lossy().chars().take(18).collect::<String>(),
            (n, _) => format!("{n} things"),
        });
        if f.dir == files::trash() {
            if row {
                add("Put back", "Enter", "open");
                add("Copy", "Ctrl+C", "copy");
            } else {
                add("Show hidden", ".", "hidden");
            }
            return v;
        }
        let Some(e) = f.all.get(f.at).filter(|_| row) else {
            add("New folder", "Ctrl+N", "new");
            if let Some(p) = paste {
                add(&format!("Paste {p}"), "Ctrl+V", "paste");
            }
            add("Choose all", "Ctrl+A", "all");
            add(if f.hidden { "Hide hidden" } else { "Show hidden" }, ".", "hidden");
            add(if self.store.config.folders.view == "list" { "As icons" } else { "As a list" }, "Tab", "view");
            return v;
        };
        if !many {
            add("Open", "Enter", "open");
            if !e.dir {
                add("Open in the editor", "", "edit");
            }
        }
        add(&if many { format!("Copy {} things", f.picked.len()) } else { "Copy".into() }, "Ctrl+C", "copy");
        add("Cut, to move it", "Ctrl+X", "cut");
        if let Some(p) = paste {
            add(&format!("Paste {p}"), "Ctrl+V", "paste");
        }
        add("Copy beside it", "Ctrl+D", "twice");
        if !many {
            add("Rename", "F2", "rename");
        }
        add("Copy the path", "", "path");
        add("To the trash", "Delete", "throw");
        v
    }
    fn file_do(&mut self, what: &str) {
        let Some(i) = self.front() else { return };
        self.dirty = true;
        let Inside::Files(f) = &mut self.wins[i].inside else { return };
        let (meant, dir) = (f.meant(), f.dir.clone());
        match what {
            "open" => self.open_entry(i),
            "edit" => {
                if let Some(p) = meant.first() {
                    self.edit(&p.clone());
                }
            }
            "copy" | "cut" if !meant.is_empty() => {
                let n = meant.len();
                let t = if n == 1 { meant[0].file_name().unwrap_or_default().to_string_lossy().to_string() } else { format!("{n} things") };
                self.clip = Some((meant, what == "cut"));
                self.tell(format!("{t}: go to a folder, then paste"));
            }
            "paste" => match self.clip.clone() {
                Some((all, cut)) => {
                    if cut {
                        self.clip = None;
                    }
                    self.bring(all, dir, cut);
                }
                None => self.tell("Nothing was copied yet"),
            },
            "twice" => self.bring(meant, dir, false),
            "rename" => f.typing = f.all.get(f.at).map(|e| e.name.clone()),
            "new" => {
                if let Err(e) = f.new_folder() {
                    self.tell(e);
                }
            }
            "all" => f.picked = f.all.iter().map(|e| e.name.clone()).collect(),
            "path" => {
                let t: Vec<String> = meant.iter().map(|p| p.to_string_lossy().to_string()).collect();
                self.copy(&t.join("\n"));
                self.tell("Copied");
            }
            "throw" => {
                let t = f.throw();
                self.thrown(t);
            }
            "hidden" => {
                f.hidden = !f.hidden;
                f.read();
            }
            "view" => {
                let list = self.store.config.folders.view == "list";
                self.set("folders.view", if list { "icons" } else { "list" }.into());
            }
            _ => {}
        }
    }
    fn thrown(&mut self, t: Result<String, String>) {
        if t.is_ok() && self.lively() {
            self.hops.push(("trash".into(), Instant::now()));
        }
        self.tell(t.unwrap_or_else(|e| e));
    }
    /// Copying may take its time: that is done beside.
    fn bring(&mut self, all: Vec<PathBuf>, to: PathBuf, moves: bool) {
        if all.is_empty() {
            return;
        }
        if to == files::trash() {
            let t = all.iter().try_fold(String::new(), |_, p| files::bin_it(p));
            self.thrown(t.map(|_| "In the trash".into()));
            return self.done(Ok(Default::default()), to);
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = files::bring(&all, &to, moves);
            let _ = tx.send(Msg::Done(r, to));
        });
    }
    pub fn done(&mut self, r: Result<(String, String), String>, at: PathBuf) {
        self.dirty = true;
        let name = r.as_ref().ok().map(|r| r.1.clone()).filter(|n| !n.is_empty());
        for w in &mut self.wins {
            if let Inside::Files(f) = &mut w.inside {
                f.read();
                if f.dir == at && name.is_some() {
                    f.picked.clear();
                    f.choose(name.clone());
                }
            }
        }
        match r {
            Ok((t, _)) if !t.is_empty() => self.tell(t),
            Err(t) => self.tell(t),
            _ => {}
        }
    }
    /// What is being carried: a picture of it, and how many.
    pub fn carried(&self) -> Option<(&'static str, usize)> {
        let Some(Held::File(id, _, true)) = self.held else { return None };
        let Inside::Files(f) = &self.wins[self.index(id)?].inside else { return None };
        Some((f.all.get(f.at)?.icon, f.picked.len().max(1)))
    }
    /// The folder that lies there.
    fn target(&self, a: &Act) -> Option<PathBuf> {
        let of = |id: u64| match &self.wins[self.index(id)?].inside {
            Inside::Files(f) => Some(f),
            _ => None,
        };
        match a {
            Act::Row(id, k) => {
                let f = of(*id)?;
                let e = f.all.get(*k).filter(|e| e.dir);
                Some(e.map_or(f.dir.clone(), |e| f.dir.join(&e.name)))
            }
            Act::Inside(id) => Some(of(*id)?.dir.clone()),
            Act::Place(id, n) => Some(of(*id)?.places.get(*n)?.to.clone()),
            Act::Crumb(id, n) => Some(of(*id)?.crumbs().get(*n)?.1.clone()),
            Act::Dock(n) => {
                let a = self.store.config.apps.get(self.dock_apps().get(*n)?)?;
                match a.command.as_str() {
                    "@trash" => Some(files::trash()),
                    "@files" => Some(files::home()),
                    _ => None,
                }
            }
            _ => None,
        }
    }
    fn let_fall(&mut self, id: u64, p: (i32, i32), copy: bool) {
        self.dirty = true;
        let Some(to) = self.at(p).and_then(|a| self.target(&a)) else { return };
        let Some(Inside::Files(f)) = self.index(id).map(|i| &self.wins[i].inside) else { return };
        let all = f.meant();
        // onto itself, or where it was: nothing
        if all.contains(&to) || (!copy && to == f.dir) {
            return;
        }
        if self.lively() {
            self.sparks.push((p, Instant::now()));
        }
        self.bring(all, to, !copy);
    }
    fn edit(&mut self, p: &std::path::Path) {
        let editor = self.store.config.apps.get("c-editor").map_or("${EDITOR:-vi}".into(), |a| a.command.clone());
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        let quoted = p.to_string_lossy().replace('\'', "'\\''");
        self.open_shell(&name, "editor", &format!("{editor} '{quoted}'"));
    }
    fn files_key(&mut self, i: usize, code: Code, mods: u8) {
        let Inside::Files(f) = &mut self.wins[i].inside else { return };
        self.dirty = true;
        if let Some(t) = &mut f.typing {
            match code {
                Code::Esc => f.typing = None,
                Code::Enter | Code::Tab => {
                    if let Err(e) = f.rename() {
                        self.tell(e);
                    }
                }
                Code::Back => _ = t.pop(),
                Code::Char('u') if mods & keys::CTRL != 0 => t.clear(),
                Code::Char(c) if mods & !keys::SHIFT == 0 => t.push(c),
                _ => {}
            }
            return;
        }
        if let Code::Char(c) = code {
            let does = match c.to_ascii_lowercase() {
                'c' => "copy",
                'x' => "cut",
                'v' => "paste",
                'd' => "twice",
                'n' => "new",
                'a' => "all",
                _ => "",
            };
            if !does.is_empty() && (mods == keys::CTRL || mods == keys::CMD) {
                return self.file_do(does);
            }
            if c == ' ' && mods == 0 {
                let p = (self.canvas.w / 2 - 60, self.canvas.h / 3);
                self.mode = Mode::File { row: !f.all.is_empty(), at: 0, place: p };
                return;
            }
        }
        let (last, across) = (f.all.len().saturating_sub(1), f.across.get());
        match code {
            Code::Left | Code::Right if mods == keys::ALT => f.turn(code == Code::Left),
            Code::Char('[' | ']') if mods == keys::CTRL || mods == keys::CMD => f.turn(code == Code::Char('[')),
            Code::Tab => {
                let list = self.store.config.folders.view == "list";
                self.set("folders.view", if list { "icons" } else { "list" }.into());
            }
            Code::Left => f.at = f.at.saturating_sub(1),
            Code::Right => f.at = (f.at + 1).min(last),
            Code::Up if mods == 0 => f.at = f.at.checked_sub(across).unwrap_or(f.at),
            Code::Down if mods == 0 => f.at = if f.at + across <= last { f.at + across } else { f.at },
            Code::Home | Code::PageUp => f.at = 0,
            Code::End | Code::PageDown => f.at = last,
            Code::Back | Code::Up => f.up(),
            Code::Enter | Code::Down => self.open_entry(i),
            Code::Esc => f.picked.clear(),
            Code::F(2) => return self.file_do("rename"),
            Code::Delete => return self.file_do("throw"),
            Code::Char('.') => return self.file_do("hidden"),
            Code::Char(c) if mods & !keys::SHIFT == 0 && !f.all.is_empty() => {
                f.seek(c);
            }
            _ => {}
        }
        if let Inside::Files(f) = &self.wins[i].inside {
            self.wins[i].name = f.name();
        }
    }
    fn web_key(&mut self, i: usize, code: Code, mods: u8) {
        let search = self.store.config.web.search.clone();
        let (Inside::Web(p), Some(b)) = (&mut self.wins[i].inside, &mut self.browser) else { return };
        self.dirty = true;
        let Some(t) = &mut p.typing else { return b.key(p, code, mods) };
        match code {
            Code::Esc => p.typing = None,
            Code::Enter => {
                let to = web::address(t, &search);
                if t.trim().is_empty() {
                    p.typing = None;
                } else {
                    b.go(p, &to);
                }
            }
            Code::Back => _ = t.pop(),
            Code::Char('u') if mods & keys::CTRL != 0 => t.clear(),
            Code::Char(c) if mods & !keys::SHIFT == 0 => t.push(c),
            _ => {}
        }
    }
    pub fn holding(&self) -> bool {
        self.wins
            .iter()
            .any(|w| matches!(&w.inside, Inside::Shell(t) if t.holding()))
    }
    pub fn overdue(&mut self) {
        if let Some(Held::Icon(n, t)) = self.held {
            if t.elapsed().as_millis() > 450 {
                self.held = Some(Held::Other);
                self.mode = Mode::Icon { n, at: 0 };
                self.dirty = true;
            }
        }
        for w in &mut self.wins {
            if let Inside::Files(f) = &mut w.inside {
                self.dirty |= f.poll();
            }
        }
        if self.step.due() {
            let on = self.looping();
            self.dirty |= on || self.looped; // once more at the end, as it was
            self.looped = on;
        }
        if self.blink.due() {
            self.dirty |= self.loading() || (self.swell > 0. && self.swell_to() == 0.);
            if let Some(b) = &mut self.browser {
                Self::pages(&mut self.wins).into_iter().for_each(|(_, p)| b.nudge(p));
            }
        }
        for w in &mut self.wins {
            if let Inside::Shell(t) = &mut w.inside {
                self.dirty |= t.overdue();
            }
        }
    }

    // places --------------------------------------------------------------------------------------------------------
    /// The dock's own place in characters: x, y, w, h.
    pub fn dock_size(&self) -> i32 {
        let g = &self.geo;
        if self.store.config.dock.place == "bottom" {
            (46 * g.p + g.ch - 1) / g.ch
        } else {
            (46 * g.p + g.cw - 1) / g.cw
        }
    }
    /// Where windows may be: under the bar, beside the dock.
    pub fn area(&self) -> (i32, i32, i32, i32) {
        let (g, d) = (&self.geo, &self.store.config.dock);
        let n = if d.show == "always" && g.rows > 26 {
            self.dock_size()
        } else {
            0
        };
        match d.place.as_str() {
            "left" => (n, 2, g.cols - n, g.rows - 2),
            "right" => (0, 2, g.cols - n, g.rows - 2),
            _ => (0, 2, g.cols, g.rows - 2 - n),
        }
    }

    /// Puts a window somewhere, as large as it must be and never out of reach.
    fn put(&mut self, i: usize, (x, y, w, h): (i32, i32, i32, i32)) {
        let (cols, rows) = (self.geo.cols, self.geo.rows);
        let (g, w0) = (self.geo, &self.wins[i]);
        let (from, was, id) = (self.px(w0.place()), w0.place(), w0.id);
        let from = (from.0 + w0.off.0 / g.p, from.1 + w0.off.1 / g.p, from.2, from.3);
        let win = &mut self.wins[i];
        let (lw, lh) = win.least(&self.geo);
        let (lw, lh) = if self.store.config.windows.layout == "tiles" {
            (10, 5)
        } else {
            (lw, lh)
        };
        win.w = w.max(lw).min(cols);
        win.h = h.max(lh).min(rows - 2);
        win.x = x.clamp(6 - win.w, cols - 6);
        win.y = y.clamp(2, rows - 2);
        win.off = (0, 0);
        if let Inside::Shell(t) = &mut win.inside {
            let (c, r) = crate::draw::fits(t, &self.geo, (win.w - 2, win.h - 3));
            t.resize(c, r);
        }
        self.dirty = true;
        let seen = !self.wins[i].hidden && self.wins[i].space == self.space;
        if seen && self.wins[i].place() != was && self.held.is_none() && !matches!(self.mode, Mode::Arrange) {
            self.come(id, Way::Place, from);
        }
    }

    pub fn here(&self) -> Vec<usize> {
        (0..self.wins.len())
            .filter(|i| !self.wins[*i].hidden && self.wins[*i].space == self.space)
            .collect()
    }
    pub fn front(&self) -> Option<usize> {
        self.here().last().copied()
    }
    fn index(&self, id: u64) -> Option<usize> {
        self.wins.iter().position(|w| w.id == id)
    }
    pub fn raise(&mut self, id: u64) {
        if let Some(i) = self.index(id) {
            let mut w = self.wins.remove(i);
            if w.hidden {
                w.hidden = false;
                self.ghosts.retain(|g| matches!(g.go, Go::Fade(..)));
                self.come(w.id, Way::Show, self.icon_at(&w.icon));
            }
            self.to_space(w.space);
            if self.focus.is_some_and(|f| f != w.id) {
                self.focus = None;
            }
            self.wins.push(w);
            self.fit_focus();
        }
    }

    /// A window that is not there any more is still seen going.
    fn ghost(&mut self, i: usize, go: Go) {
        let w = &self.wins[i];
        if !self.lively() || w.hidden || w.space != self.space || self.focus == Some(w.id) {
            return;
        }
        let id = w.id;
        let (sheet, r) = crate::draw::snap(self, i);
        self.comes.retain(|c| c.id != id);
        self.ghosts.push(Ghost { sheet, r, go, begun: Instant::now() });
    }
    /// Where an icon stands in the dock, or would.
    fn icon_at(&self, icon: &str) -> motion::R {
        let apps = self.dock_apps();
        let n = apps.iter().position(|a| self.store.config.apps[a].icon == icon);
        if let Some(h) = self.hits.iter().find(|h| n.is_some_and(|n| h.act == Act::Dock(n))) {
            let k = (h.r.2.min(h.r.3) - 34).max(0) / 2;
            return (h.r.0 + k, h.r.1 + k, 34, 34);
        }
        let (w, h) = (self.canvas.w, self.canvas.h);
        let at = |all: i32| all / 2 + n.unwrap_or(0) as i32 * 42 - apps.len() as i32 * 21;
        match self.store.config.dock.place.as_str() {
            "left" => (0, at(h), 34, 34),
            "right" => (w - 34, at(h), 34, 34),
            _ => (at(w), h - 36, 34, 34),
        }
    }
    /// What an icon of the dock offers.
    pub fn icon_menu(&self, n: usize) -> Vec<Item> {
        let Some(id) = self.dock_apps().get(n).cloned() else { return vec![] };
        let a = &self.store.config.apps[&id];
        let mut v = vec![];
        let mut add = |name: String, line: &str, what: Do| v.push(Item { name, line: line.into(), icon: String::new(), what });
        let wins: Vec<&Win> = self.wins.iter().filter(|w| w.icon == a.icon).collect();
        for w in wins.iter().rev().take(6) {
            let state = if w.hidden { "hidden".into() } else if w.space != self.space { format!("space {}", w.space + 1) } else { String::new() };
            add(w.name.chars().take(26).collect(), &state, Do::Window(w.id));
        }
        let one = matches!(a.command.as_str(), "@settings" | "@machine" | "@notes" | "@calendar" | "@reminders" | "@weather"); // of these there is never a second
        if !one || wins.is_empty() {
            add(if wins.is_empty() { format!("Open {}", a.name) } else { "New window".into() }, "", Do::New(id.clone()));
        }
        if !wins.is_empty() {
            add(if wins.len() > 1 { "Hide all" } else { "Hide" }.into(), "", Do::HideAll(a.icon.clone()));
            add(if wins.len() > 1 { "Close all" } else { "Close" }.into(), "", Do::CloseAll(a.icon.clone()));
        }
        let side = self.store.config.dock.place != "bottom";
        add(if side { "Move up" } else { "Move left" }.into(), "", Do::Shift(id.clone(), -1));
        add(if side { "Move down" } else { "Move right" }.into(), "", Do::Shift(id.clone(), 1));
        add("Take out of the dock".into(), "", Do::Off(id.clone()));
        if id == "d-web" {
            add("Web settings".into(), "", Do::Page(5, 0));
        } else if a.icon == "shell" {
            add("Shell settings".into(), "", Do::Page(4, 0));
        }
        add("Dock settings".into(), "", Do::Page(1, 0));
        v
    }
    /// A hidden or covered window of this kind comes back, else there is a new one.
    fn dock_click(&mut self, n: usize) {
        let Some(id) = self.dock_apps().get(n).cloned() else { return };
        self.dirty = true;
        let icon = self.store.config.apps[&id].icon.clone();
        let front = self.front().map(|i| self.wins[i].id);
        let old = self.wins.iter().rev().find(|w| w.icon == icon && Some(w.id) != front).map(|w| w.id);
        match old {
            Some(w) => self.raise(w),
            _ => self.run_app(&id),
        }
    }
    /// As many as there is room for; the last one always.
    pub fn dock_apps(&self) -> Vec<String> {
        let (mut v, side) = (self.dock_all(), self.store.config.dock.place != "bottom");
        let room = if side { self.canvas.h - 2 * self.geo.ch / self.geo.p } else { self.canvas.w };
        let fit = ((room - 14) / 42).max(0) as usize;
        if fit > 1 && v.len() > fit {
            v.drain(fit - 1..v.len() - 1);
        }
        v
    }
    fn dock_all(&self) -> Vec<String> {
        let c = &self.store.config;
        let mut v: Vec<String> = c.apps.iter().filter(|(_, a)| a.dock).map(|(k, _)| k.clone()).collect();
        v.sort_by_key(|k| c.dock.order.iter().position(|o| o == k).unwrap_or(99)); // the rest as it was
        v
    }

    // windows -------------------------------------------------------------------------------------------------------
    fn add(
        &mut self,
        name: &str,
        icon: &str,
        size: (i32, i32),
        make: impl FnOnce(&mut Desk, u64, (i32, i32)) -> Result<Inside, String>,
    ) {
        let (ax, ay, aw, ah) = self.area();
        let how = self.store.config.windows.opens.clone();
        let (w, h) = (size.0.min(aw - 2), size.1.min(ah - 1));
        let n = self.here().len() as i32;
        let steps = ((ah - h - 1) / 2).max(1);
        let (x, y) = (ax + 2 + (n * 4) % (aw - w).max(1), ay + 1 + (n % steps) * 2);
        self.ids += 1;
        let id = self.ids;
        match make(self, id, (w - 2, h - 3)) {
            Err(e) => self.tell(e),
            Ok(inside) => {
                let (name, icon) = (name.to_string(), icon.to_string());
                self.come(id, Way::Open, self.icon_at(&icon));
                if self.lively() {
                    self.hops.push((icon.clone(), Instant::now()));
                }
                let shell = matches!(inside, Inside::Shell(_));
                self.wins.push(Win {
                    id,
                    name,
                    icon,
                    inside,
                    x,
                    y,
                    w,
                    h,
                    off: (0, 0),
                    slot: id,
                    space: self.space,
                    hidden: false,
                    before: None,
                    squeezed: None,
                    since: Instant::now(),
                });
                let i = self.wins.len() - 1;
                self.put(i, (x, y, w, h));
                self.focus = None;
                self.settle();
                if shell && how == "side" {
                    self.side_by_side();
                } else if shell && how == "full" {
                    self.full(id);
                }
            }
        }
    }

    pub fn run_app(&mut self, id: &str) {
        let Some(a) = self.store.config.apps.get(id).cloned() else {
            return self.open_shell("Shell", "shell", "");
        };
        match a.command.as_str() {
            "@settings" => self.open_settings(0, 0),
            "@files" => self.open_files(&a.name, &a.icon, files::home()),
            "@trash" => self.open_files(&a.name, &a.icon, files::trash()),
            "@web" => {
                let to = self.store.config.web.start.clone();
                self.open_web(&a.name, &a.icon, &to);
            }
            // of these there is one
            "@machine" | "@notes" | "@calendar" | "@reminders" | "@weather" => {
                if let Some(id) = self.wins.iter().find(|w| w.icon == a.icon).map(|w| w.id) {
                    return self.raise(id);
                }
                let (size, inside): (_, Inside) = match a.command.as_str() {
                    "@machine" => ((270, 226), Inside::Machine),
                    "@notes" => ((380, 230), Inside::App(Box::new(Notes::new(apps::home().join("notes"))))),
                    "@calendar" => ((440, 244), Inside::App(Box::new(Calendar::new(self.book.clone())))),
                    "@reminders" => ((230, 230), Inside::App(Box::new(Reminders::new(self.book.clone())))),
                    _ => ((320, 270), Inside::App(Box::new(Weather::new(self.sky.clone())))),
                };
                let size = self.geo.cells(size.0, size.1);
                self.add(&a.name, &a.icon, size, |_, _, _| Ok(inside));
                self.look_up();
            }
            c => self.open_shell(&a.name, &a.icon, c),
        }
    }
    pub fn open_shell(&mut self, name: &str, icon: &str, command: &str) {
        let size = (
            (self.geo.cols * 6 / 10).max(60),
            (self.geo.rows * 6 / 10).max(16),
        );
        let command = command.to_string();
        self.add(name, icon, size, move |d, id, inner| {
            let tx = d.tx.clone();
            Shell::start(&command, &d.store.config.shell, inner, move |b| {
                tx.send(Msg::Shell(id, b)).is_ok()
            })
            .map(|s| Inside::Shell(Box::new(s)))
        });
    }
    pub fn open_settings(&mut self, to: usize, at: usize) {
        if let Some(i) = self
            .wins
            .iter()
            .position(|w| matches!(w.inside, Inside::Settings { .. }))
        {
            self.wins[i].inside = Inside::Settings {
                tab: to,
                row: at,
                catching: false,
            };
            self.wins[i].space = self.space;
            return self.raise(self.wins[i].id);
        }
        self.add(
            "Settings",
            "settings",
            self.geo.cells(370, 214),
            |_, _, _| {
                Ok(Inside::Settings {
                    tab: to,
                    row: at,
                    catching: false,
                })
            },
        );
    }

    fn close(&mut self, id: u64) {
        if let Some(i) = self.index(id) {
            self.ghost(i, Go::Close);
            let w = self.wins.remove(i);
            if let (Inside::Web(p), Some(b)) = (&w.inside, &mut self.browser) {
                b.close(p);
                if Self::pages(&mut self.wins).is_empty() {
                    self.browser = None;
                }
            }
            self.held = None;
            if self.focus == Some(id) {
                self.focus = None;
            }
            self.settle();
        }
    }
    fn hide(&mut self, id: u64) {
        if let Some(i) = self.index(id) {
            let to = self.icon_at(&self.wins[i].icon);
            self.ghost(i, Go::Hide(to, self.store.config.dock.place == "bottom"));
            self.wins[i].hidden = true;
            self.focus = None;
            self.settle();
        }
    }
    fn full(&mut self, id: u64) {
        let Some(i) = self.index(id) else { return };
        let was = self.wins[i].place();
        match self.wins[i].before.take() {
            Some(p) => self.put(i, p),
            None => {
                let a = self.area();
                self.put(i, a);
                self.wins[i].before = Some(was);
            }
        }
    }
    fn half(&mut self, id: u64, right: bool) {
        let Some(i) = self.index(id) else { return };
        let (x, y, w, h) = self.area();
        let half = w / 2;
        self.wins[i].before = None;
        self.put(
            i,
            if right {
                (x + half, y, w - half, h)
            } else {
                (x, y, half, h)
            },
        );
    }
    fn side_by_side(&mut self) {
        let all = self.here();
        let n = all.len() as i32;
        if n == 0 {
            return;
        }
        let (x, y, w, h) = self.area();
        let mut all = all;
        all.sort_by_key(|i| self.wins[*i].slot); // each keeps its place, whichever is in front
        let across = (1..=n).find(|c| c * c >= n).unwrap_or(1);
        let down = (n + across - 1) / across;
        for (k, i) in all.into_iter().enumerate() {
            let (cx, cy) = (k as i32 % across, k as i32 / across);
            let in_row = if cy == down - 1 {
                n - cy * across
            } else {
                across
            };
            let (x0, x1) = (w * cx / in_row, w * (cx + 1) / in_row);
            let (y0, y1) = (h * cy / down, h * (cy + 1) / down);
            self.wins[i].before = None;
            self.put(i, (x + x0, y + y0, x1 - x0, y1 - y0));
        }
    }

    // commands ------------------------------------------------------------------------------------------------------
    /// The text of a shell, or a page, larger, smaller, or as it was.
    fn size(&mut self, i: usize, how: &str) {
        let next = |now: i64| match how {
            "larger" => crate::letters::step(now, true),
            "smaller" => crate::letters::step(now, false),
            _ => 100,
        };
        match &mut self.wins[i].inside {
            Inside::Shell(_) if !self.geo.pixels => self.tell("Only where pictures can be shown"),
            Inside::Shell(t) => {
                t.size = next(t.size);
                let (size, w) = (t.size, &self.wins[i]);
                let (alone, place) = (self.focus == Some(w.id), (w.w - 2, w.h - 3));
                let place = if alone { (self.geo.cols, self.geo.rows) } else { place };
                if let Inside::Shell(t) = &mut self.wins[i].inside {
                    let (c, r) = crate::draw::fits(t, &self.geo, place);
                    t.resize(c, r);
                }
                self.tell(format!("Text {size}%"));
            }
            Inside::Web(_) => {
                let size = next(self.store.config.web.zoom).clamp(50, 300);
                self.set("web.zoom", size.into());
                self.tell(format!("Pages {size}%"));
            }
            _ => self.tell("In a shell or on a page"),
        }
    }
    pub fn command(&mut self, id: &str) {
        self.dirty = true;
        if let ("larger" | "smaller" | "plain", Some(i)) = (id, self.front()) {
            return self.size(i, id);
        }
        let front = self.front().map(|i| self.wins[i].id);
        match (id, front) {
            ("search", _) => {
                self.mode = Mode::Search {
                    text: String::new(),
                    at: 0,
                }
            }
            ("menu", _) => self.mode = Mode::Menu { open: 0, at: 0 },
            ("control", _) => self.mode = Mode::Control { at: 0 },
            ("dock", _) => self.mode = Mode::Dock { at: 0 },
            ("new", _) => self.run_app("b-shell"),
            ("next" | "previous", Some(_)) => {
                let all = self.here();
                if id == "next" {
                    self.raise(self.wins[all[0]].id);
                } else {
                    // the one in front goes behind all others
                    let w = self.wins.pop();
                    self.wins.splice(all[0]..all[0], w);
                }
            }
            ("close", Some(w)) => self.close(w),
            ("hide", Some(w)) => self.hide(w),
            ("full", Some(w)) => self.full(w),
            ("left", Some(w)) => self.half(w, false),
            ("right", Some(w)) => self.half(w, true),
            ("side", _) => self.side_by_side(),
            ("focus", Some(w)) => {
                self.focus = if self.focus.is_some() { None } else { Some(w) };
                self.note = None;
                self.fit_focus();
                if self.focus.is_some() {
                    self.tell(format!("{} brings everything back", self.combo("focus")));
                }
            }
            ("tiles", _) => {
                let to = if self.store.config.windows.layout == "tiles" {
                    "free"
                } else {
                    "tiles"
                };
                self.set("windows.layout", to.into());
            }
            ("arrange", Some(_)) => {
                self.mode = Mode::Arrange;
                self.tell("Arrows move, Shift + arrows size, Enter ends");
            }
            ("settings", _) => self.open_settings(0, 0),
            ("keys", _) => self.open_settings(6, 0),
            ("look", _) => {
                let to = if self.store.config.paper() {
                    "night"
                } else {
                    "paper"
                };
                self.set("style", to.into());
            }
            ("color", _) => {
                let path = format!(
                    "{}.color",
                    if self.store.config.paper() {
                        "paper"
                    } else {
                        "night"
                    }
                );
                let all = self.store.config.colors();
                let i = all
                    .iter()
                    .position(|h| h.0 == self.store.config.look().color)
                    .unwrap_or(0);
                self.set(&path, all[(i + 1) % all.len()].0.clone().into());
            }
            ("leave", _) => self.leave = true,
            ("quit", _) => self.quit = true,
            (s, w) => {
                let n = s.chars().last().and_then(|c| c.to_digit(10)).unwrap_or(0) as usize;
                if (1..=4).contains(&n) {
                    if s.starts_with("space") {
                        self.to_space(n - 1);
                        self.settle();
                    } else if let Some(i) = w
                        .and_then(|w| self.index(w))
                        .filter(|_| s.starts_with("send"))
                    {
                        self.wins[i].space = n - 1;
                        self.tell(format!("Now in space {n}"));
                    }
                }
            }
        }
    }
    fn set(&mut self, path: &str, v: toml::Value) {
        self.store.set(path, v);
        self.configured();
    }
    fn act(&mut self, d: Do) {
        self.mode = Mode::Plain;
        self.dirty = true;
        match d {
            Do::Command(c) => self.command(c),
            Do::App(a) => self.run_app(&a),
            Do::Window(w) => self.raise(w),
            Do::Set(k, v) => {
                let l = if self.store.config.paper() {
                    "paper"
                } else {
                    "night"
                };
                match k {
                    "color" => self.set(&format!("{l}.color"), v.into()),
                    "lines" => self.set(&format!("{l}.lines"), (v == "true").into()),
                    "glass" => self.set(&format!("{l}.glass"), v.into()),
                    "windows.zoom" => self.set(k, (v == "true").into()),
                    "widgets.show" => {
                        self.widgets_since = Instant::now();
                        self.set(k, (v == "true").into());
                    }
                    "wallpaper" => {
                        let all = &crate::canvas::WALLPAPERS;
                        let i = all
                            .iter()
                            .position(|w| w.0 == self.store.config.look().wallpaper)
                            .unwrap_or(0);
                        self.set(
                            &format!("{l}.wallpaper"),
                            all[(i + 1) % (all.len() - 1)].0.into(),
                        );
                    }
                    _ => self.set(k, v.into()),
                }
            }
            Do::Page(t, r) => self.open_settings(t, r),
            Do::New(a) => self.run_app(&a),
            Do::HideAll(icon) | Do::CloseAll(icon) if self.wins.iter().all(|w| w.icon != icon) => {}
            Do::HideAll(icon) => {
                let all: Vec<u64> = self.here().into_iter().filter(|i| self.wins[*i].icon == icon).map(|i| self.wins[i].id).collect();
                all.into_iter().for_each(|w| self.hide(w));
            }
            Do::CloseAll(icon) => {
                let all: Vec<u64> = self.wins.iter().filter(|w| w.icon == icon).map(|w| w.id).collect();
                all.into_iter().for_each(|w| self.close(w));
            }
            Do::Shift(app, by) => {
                let mut all = self.dock_all();
                if let Some(i) = all.iter().position(|a| *a == app) {
                    let to = (i as i32 + by).clamp(0, all.len() as i32 - 1) as usize;
                    all.swap(i, to);
                    self.set("dock.order", all.into());
                    self.mode = Mode::Icon { n: to, at: 0 };
                }
            }
            Do::File(what) => self.file_do(what),
            Do::Off(app) => {
                self.set(&format!("apps.{app}.dock"), false.into());
                self.tell("It is still in the search, and in the settings of the dock");
            }
            Do::Run(c) => self.open_shell(
                &c.clone(),
                "shell",
                &format!("{c}; printf '\\n[done: Enter closes]'; read _"),
            ),
        }
    }

    /// The menus: name, and its rows. The keys beside them are looked up.
    pub fn menus(&self) -> Vec<(&'static str, Vec<Item>)> {
        let cmd = |ids: &[&'static str]| -> Vec<Item> {
            ids.iter()
                .map(|id| {
                    let name = COMMANDS
                        .iter()
                        .find(|c| c.id == *id)
                        .map_or("", |c| c.name)
                        .to_string();
                    Item {
                        name,
                        line: self.combo(id),
                        icon: String::new(),
                        what: Do::Command(id),
                    }
                })
                .collect()
        };
        let mut look: Vec<Item> = vec![];
        for (id, name) in [("night", "Night"), ("paper", "Paper")] {
            let on = self.store.config.style == id;
            look.push(Item {
                name: name.into(),
                line: if on { "on" } else { "" }.into(),
                icon: "".into(),
                what: Do::Set("style", id.into()),
            });
        }
        for (id, name) in self.store.config.colors() {
            let on = self.store.config.look().color == id;
            look.push(Item {
                name: small(&name),
                line: if on { "on" } else { "" }.into(),
                icon: "".into(),
                what: Do::Set("color", id),
            });
        }
        vec![
            (
                "Desk",
                cmd(&[
                    "search", "control", "settings", "keys", "dock", "leave", "quit",
                ]),
            ),
            (
                "Window",
                cmd(&[
                    "new", "next", "full", "focus", "left", "right", "side", "tiles", "arrange",
                    "larger", "smaller", "plain", "hide", "close",
                ]),
            ),
            ("Look", look),
            (
                "Space",
                cmd(&[
                    "space1", "space2", "space3", "space4", "send1", "send2", "send3", "send4",
                ]),
            ),
        ]
    }
    /// The control center's fields; `icon` says "on".
    pub fn controls(&self) -> Vec<Item> {
        let c = &self.store.config;
        let l = c.look();
        let name = |all: Vec<(String, String)>, id: &str| {
            all.into_iter()
                .find(|a| a.0 == id)
                .map_or(String::new(), |a| small(&a.1))
        };
        let walls = crate::canvas::WALLPAPERS
            .iter()
            .map(|w| (w.0.into(), w.1.into()))
            .collect();
        let f = |n: &str, line: String, on: bool, what: Do| Item {
            name: n.into(),
            line,
            icon: if on { "on" } else { "" }.into(),
            what,
        };
        let tiles = c.windows.layout == "tiles";
        vec![
            f(
                "Look",
                if c.paper() { "Paper" } else { "Night" }.into(),
                c.paper(),
                Do::Command("look"),
            ),
            f(
                "Color",
                name(c.colors(), &l.color),
                false,
                Do::Command("color"),
            ),
            f(
                "Wallpaper",
                name(walls, &l.wallpaper),
                false,
                Do::Set("wallpaper", "next".into()),
            ),
            f(
                "Dock",
                name(
                    vec![
                        ("always".into(), "Always".into()),
                        ("edge".into(), "At the edge".into()),
                        ("never".into(), "Hidden".into()),
                    ],
                    &c.dock.show,
                ),
                c.dock.show == "always",
                Do::Set(
                    "dock.show",
                    if c.dock.show == "always" {
                        "edge"
                    } else {
                        "always"
                    }
                    .into(),
                ),
            ),
            f(
                "Tiles",
                if tiles { "On" } else { "Off" }.into(),
                tiles,
                Do::Command("tiles"),
            ),
            f("Focus", "One window".into(), false, Do::Command("focus")),
            f(
                "Screen lines",
                if l.lines { "On" } else { "Off" }.into(),
                l.lines,
                Do::Set("lines", (!l.lines).to_string()),
            ),
            f(
                "Glass",
                match l.glass.as_str() { "off" => "Off", "all" => "Everything", _ => "Bar and menus" }.into(),
                l.glass != "off",
                Do::Set("glass", match l.glass.as_str() { "off" => "panels", "panels" => "all", _ => "off" }.into()),
            ),
            f(
                "Animations",
                if c.windows.zoom { "On" } else { "Off" }.into(),
                c.windows.zoom,
                Do::Set("windows.zoom", (!c.windows.zoom).to_string()),
            ),
            f(
                "Widgets",
                if c.widgets.show { "On" } else { "Off" }.into(),
                c.widgets.show,
                Do::Set("widgets.show", (!c.widgets.show).to_string()),
            ),
            f(
                "Clock",
                match c.bar.clock.as_str() { "12" => "12 hours", "off" => "None", _ => "24 hours" }.into(),
                false,
                Do::Set("bar.clock", if c.bar.clock == "24" { "12" } else { "24" }.into()),
            ),
            f(
                "Settings",
                "All of them".into(),
                false,
                Do::Command("settings"),
            ),
        ]
    }
    pub fn combo(&self, id: &str) -> String {
        let k = &self.store.config.keys;
        k.shortcuts
            .get(id)
            .and_then(|s| keys::parse_combo(s, &k.main))
            .map(|(c, m)| keys::write_combo(c, m))
            .unwrap_or_default()
    }

    /// What the search finds: windows, apps, commands, settings, and the words themselves as a command.
    pub fn found(&self, text: &str) -> Vec<Item> {
        let t = text.trim().to_lowercase();
        let mut all: Vec<(i32, Item)> = vec![];
        let mut add = |rank: i32, name: &str, line: String, icon: &str, what: Do| {
            let n = name.to_lowercase();
            let how = if n.starts_with(&t) {
                0
            } else if n.split(' ').any(|w| w.starts_with(&t)) {
                1
            } else if t.len() > 1 && (n.contains(&t) || line.to_lowercase().contains(&t)) {
                2
            } else {
                return;
            };
            all.push((
                how * 10 + rank,
                Item {
                    name: name.into(),
                    line,
                    icon: icon.into(),
                    what,
                },
            ));
        };
        for (id, a) in &self.store.config.apps {
            add(0, &a.name, "app".into(), &a.icon, Do::App(id.clone()));
        }
        for w in self.wins.iter().rev() {
            add(
                1,
                &w.name,
                format!("window in space {}", w.space + 1),
                &w.icon,
                Do::Window(w.id),
            );
        }
        for c in &COMMANDS {
            let k = self.combo(c.id);
            add(
                2,
                c.name,
                if k.is_empty() { "command".into() } else { k },
                "keys",
                Do::Command(c.id),
            );
        }
        for (i, tab) in settings::TABS.iter().enumerate().filter(|(i, _)| *i != 6) {
            for (j, r) in settings::rows(i, &self.store).iter().enumerate() {
                add(
                    3,
                    &r.name,
                    format!("settings, {}", tab.to_lowercase()),
                    "settings",
                    Do::Page(i, j),
                );
            }
        }
        all.sort_by_key(|a| a.0);
        // each name once; of shells, every window
        let mut seen: Vec<String> = vec![];
        all.retain(|(_, i)| {
            if matches!(&i.what, Do::Window(_)) && i.icon == "shell" {
                return true;
            }
            let new = !seen.contains(&i.name);
            seen.push(i.name.clone());
            new
        });
        let mut out: Vec<Item> = all
            .into_iter()
            .map(|a| a.1)
            .take(if t.is_empty() { 4 } else { 5 })
            .collect();
        if !t.is_empty() {
            out.push(Item {
                name: format!("Run {}", text.trim()),
                line: "in a new window".into(),
                icon: "shell".into(),
                what: Do::Run(text.trim().into()),
            });
        }
        out
    }

    // input ---------------------------------------------------------------------------------------------------------
    pub fn input(&mut self, i: In) {
        match i {
            In::Key(c, m) => self.key(c, m),
            In::Paste(b) => {
                if let Mode::Search { text, at } = &mut self.mode {
                    text.extend(
                        String::from_utf8_lossy(&b)
                            .chars()
                            .filter(|c| !c.is_control()),
                    );
                    *at = 0;
                    self.dirty = true;
                } else if let Some(i) = self.front().filter(|i| matches!(self.wins[*i].inside, Inside::App(_) | Inside::Files(_))) {
                    let t = String::from_utf8_lossy(&b);
                    match &mut self.wins[i].inside {
                        Inside::App(a) => a.paste(&t),
                        Inside::Files(f) => f.typing.iter_mut().for_each(|n| n.extend(t.chars().filter(|c| !c.is_control()))),
                        _ => {}
                    }
                    self.said(i, None);
                } else if let Some(i) = self.front().filter(|i| matches!(self.wins[*i].inside, Inside::Web(_))) {
                    let t = String::from_utf8_lossy(&b);
                    if let (Inside::Web(p), Some(br)) = (&mut self.wins[i].inside, &mut self.browser) {
                        match &mut p.typing {
                            Some(a) => a.extend(t.chars().filter(|c| !c.is_control())),
                            None => br.insert(p, &t),
                        }
                        self.dirty = true;
                    }
                } else if let Some(Inside::Shell(t)) =
                    self.front().map(|i| &mut self.wins[i].inside)
                {
                    t.paste(&b);
                }
            }
            In::Mouse(b, x, y, down) => {
                let (g, c) = (self.geo, self.cell);
                let p = if self.fine {
                    ((x - 1).max(0) * g.cw / c.0, (y - 1).max(0) * g.ch / c.1)
                } else {
                    ((x - 1) * g.cw + g.cw / 2, (y - 1) * g.ch + g.ch / 2)
                };
                self.mouse(b, p, down);
            }
            _ => {}
        }
    }

    fn key(&mut self, code: Code, mods: u8) {
        // new keys for a command: whatever comes now
        if let Some(i) = self.front() {
            if let Inside::Settings { tab, row, catching } = &mut self.wins[i].inside {
                if std::mem::take(catching) {
                    let (tab, row) = (*tab, *row);
                    return self.caught(tab, row, code, mods);
                }
            }
        }
        let k = &self.store.config.keys;
        let hit = COMMANDS.iter().find(|c| {
            k.shortcuts
                .get(c.id)
                .and_then(|s| keys::parse_combo(s, &k.main))
                .is_some_and(|want| keys::same(code, mods, want))
        });
        if let Some(c) = hit {
            let again = matches!(
                (&self.mode, c.id),
                (Mode::Search { .. }, "search")
                    | (Mode::Menu { .. }, "menu")
                    | (Mode::Dock { .. }, "dock")
                    | (Mode::Control { .. }, "control")
            );
            self.mode = Mode::Plain;
            self.dirty = true;
            if !again {
                self.command(c.id);
            }
            return;
        }
        let up_down = |at: usize, n: usize| match code {
            Code::Up => (at + n - 1) % n.max(1),
            Code::Down => (at + 1) % n.max(1),
            _ => at,
        };
        match &mut self.mode {
            Mode::Plain => {
                let Some(i) = self.front() else { return };
                match &mut self.wins[i].inside {
                    Inside::Shell(t) => {
                        t.key(code, mods);
                        self.written = true;
                        self.dirty |= !self.geo.pixels || t.size != 100;
                    }
                    Inside::Settings { .. } => self.settings_key(i, code, mods),
                    Inside::Machine => {}
                    Inside::Web(_) => self.web_key(i, code, mods),
                    Inside::Files(_) => self.files_key(i, code, mods),
                    Inside::App(a) => {
                        let r = a.key(code, mods);
                        self.said(i, r);
                    }
                }
            }
            Mode::Menu { open, at } => {
                let (mut o, mut a) = (*open, *at);
                let menus = self.menus();
                match code {
                    Code::Esc => {
                        self.mode = Mode::Plain;
                        self.dirty = true;
                        return;
                    }
                    Code::Left => (o, a) = ((o + menus.len() - 1) % menus.len(), 0),
                    Code::Right | Code::Tab => (o, a) = ((o + 1) % menus.len(), 0),
                    Code::Enter => {
                        let what = menus[o].1[a].what.clone();
                        return self.act(what);
                    }
                    // a letter goes to the next row that begins with it
                    Code::Char(c) => {
                        let n = menus[o].1.len();
                        let first = |i: usize| {
                            menus[o].1[i]
                                .name
                                .to_lowercase()
                                .starts_with(c.to_ascii_lowercase())
                        };
                        a = (1..=n)
                            .map(|k| (a + k) % n)
                            .find(|i| first(*i))
                            .unwrap_or(a);
                    }
                    _ => a = up_down(a, menus[o].1.len()),
                }
                self.mode = Mode::Menu { open: o, at: a };
                self.dirty = true;
            }
            Mode::Search { text, at } => {
                self.dirty = true;
                match code {
                    Code::Esc => self.mode = Mode::Plain,
                    Code::Back => {
                        text.pop();
                        *at = 0;
                    }
                    Code::Char('u') if mods & keys::CTRL != 0 => (text.clear(), *at = 0).0,
                    Code::Char(c) if mods & !keys::SHIFT == 0 => {
                        text.push(c);
                        *at = 0;
                    }
                    Code::Enter => {
                        let (t, a) = (text.clone(), *at);
                        let mut all = self.found(&t);
                        if a < all.len() {
                            self.act(all.swap_remove(a).what);
                        }
                    }
                    _ => {
                        let (t, a) = (text.clone(), *at);
                        let n = self.found(&t).len();
                        self.mode = Mode::Search {
                            text: t,
                            at: up_down(a, n),
                        };
                    }
                }
            }
            Mode::File { row, at, place } => {
                let (row, a, place) = (*row, *at, *place);
                let mut all = self.file_menu(row);
                self.dirty = true;
                self.mode = match code {
                    Code::Enter if a < all.len() => return self.act(all.swap_remove(a).what),
                    Code::Up | Code::Down => Mode::File { row, at: up_down(a, all.len()), place },
                    _ => Mode::Plain,
                };
            }
            Mode::Icon { n, at } => {
                let (n, a) = (*n, *at);
                let mut all = self.icon_menu(n);
                self.dirty = true;
                self.mode = match code {
                    Code::Enter if a < all.len() => return self.act(all.swap_remove(a).what),
                    Code::Up | Code::Down => Mode::Icon { n, at: up_down(a, all.len()) },
                    Code::Left | Code::Right => {
                        let k = self.dock_apps().len().max(1);
                        Mode::Icon { n: (n + if code == Code::Left { k - 1 } else { 1 }) % k, at: 0 }
                    }
                    Code::Esc => Mode::Dock { at: n },
                    _ => Mode::Plain,
                };
            }
            Mode::Dock { at } => {
                let a = *at;
                let apps = self.dock_apps();
                let n = apps.len().max(1);
                self.dirty = true;
                let more = match self.store.config.dock.place.as_str() {
                    "left" => Code::Right,
                    "right" => Code::Left,
                    _ => Code::Up,
                };
                match code {
                    c if c == more || c == Code::Char('m') => self.mode = Mode::Icon { n: a, at: 0 },
                    Code::Left | Code::Up => {
                        self.mode = Mode::Dock {
                            at: (a + n - 1) % n,
                        }
                    }
                    Code::Right | Code::Down | Code::Tab => {
                        self.mode = Mode::Dock { at: (a + 1) % n }
                    }
                    Code::Enter if a < apps.len() => self.act(Do::App(apps[a].clone())),
                    _ => self.mode = Mode::Plain,
                }
            }
            Mode::Control { at } => {
                let a = *at;
                let n = self.controls().len();
                let to = match code {
                    Code::Up => (a + n - 2) % n,
                    Code::Down => (a + 2) % n,
                    Code::Left => (a + n - 1) % n,
                    Code::Right | Code::Tab => (a + 1) % n,
                    Code::Enter | Code::Char(' ') => return self.control(a),
                    _ => {
                        self.mode = Mode::Plain;
                        self.dirty = true;
                        return;
                    }
                };
                self.mode = Mode::Control { at: to };
                self.dirty = true;
            }
            Mode::Arrange => {
                let (dx, dy) = match code {
                    Code::Left => (-2, 0),
                    Code::Right => (2, 0),
                    Code::Up => (0, -1),
                    Code::Down => (0, 1),
                    _ => {
                        self.mode = Mode::Plain;
                        self.note = None;
                        self.dirty = true;
                        return;
                    }
                };
                if let Some(i) = self.front() {
                    let (x, y, w, h) = self.wins[i].place();
                    self.wins[i].before = None;
                    self.put(
                        i,
                        if mods & keys::SHIFT != 0 {
                            (x, y, w + dx, h + dy)
                        } else {
                            (x + dx, y + dy, w, h)
                        },
                    );
                }
            }
        }
    }

    /// A field of the control center; it stays open, so that one can go on.
    fn control(&mut self, i: usize) {
        let mut all = self.controls();
        if i < all.len() {
            let what = all.swap_remove(i).what;
            if self.lively() {
                self.flips.push((i, Instant::now()));
            }
            let goes = matches!(what, Do::Command("focus" | "settings"));
            self.act(what);
            if !goes {
                self.mode = Mode::Control { at: i };
            }
        }
    }

    fn caught(&mut self, tab: usize, row: usize, code: Code, mods: u8) {
        self.dirty = true;
        let rows = settings::rows(tab, &self.store);
        let Some(r) = rows.get(row) else { return };
        if code == Code::Esc && mods == 0 {
            return;
        }
        if code == Code::Back && mods == 0 {
            return self.set(&r.path.clone(), "".into());
        }
        let plain = mods & !keys::SHIFT == 0 && !matches!(code, Code::F(_));
        if plain {
            return self.tell("With Ctrl, Alt or Cmd, or an F key: else you could not type it");
        }
        let new = keys::write_combo(code, mods);
        let k = &self.store.config.keys;
        let other = COMMANDS.iter().find(|c| {
            r.path != format!("keys.shortcuts.{}", c.id)
                && k.shortcuts
                    .get(c.id)
                    .and_then(|s| keys::parse_combo(s, &k.main))
                    == Some((code, mods))
        });
        if let Some(c) = other {
            return self.tell(format!("{new} is already: {}", c.name));
        }
        self.set(&r.path.clone(), new.into());
    }

    fn settings_key(&mut self, i: usize, code: Code, mods: u8) {
        let Inside::Settings { tab, row, .. } = self.wins[i].inside else {
            return;
        };
        let (mut t, mut r) = (tab, row);
        let rows = settings::rows(t, &self.store);
        let n = rows.len();
        self.dirty = true;
        let typing = matches!(rows.get(r).map(|r| &r.kind), Some(Kind::Text));
        match code {
            Code::Up => r = (r + n - 1) % n,
            Code::Down => r = (r + 1) % n,
            Code::PageUp | Code::Home => r = 0,
            Code::PageDown | Code::End => r = n - 1,
            Code::Tab => {
                let k = settings::TABS.len();
                (t, r) = ((t + if mods & keys::SHIFT != 0 { k - 1 } else { 1 }) % k, 0);
            }
            Code::Left | Code::Right => {
                settings::step(
                    &rows[r],
                    &mut self.store,
                    if code == Code::Left { -1 } else { 1 },
                );
                self.configured();
            }
            Code::Enter => return self.press(i, r),
            Code::Char(_) | Code::Back if typing && mods & !keys::SHIFT == 0 => {
                let mut s = self
                    .store
                    .get(&rows[r].path)
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                match code {
                    Code::Char(c) if s.chars().count() < 60 => s.push(c),
                    Code::Back => _ = s.pop(),
                    _ => {}
                }
                self.set(&rows[r].path, s.into());
            }
            _ => {}
        }
        self.wins[i].inside = Inside::Settings {
            tab: t,
            row: r,
            catching: false,
        };
    }

    /// Enter, or a click, on a row of the settings.
    fn press(&mut self, i: usize, r: usize) {
        let Inside::Settings { tab, .. } = self.wins[i].inside else {
            return;
        };
        let rows = settings::rows(tab, &self.store);
        let Some(x) = rows.get(r) else { return };
        let mut catching = false;
        match &x.kind {
            Kind::Choice(_) => {
                settings::step(x, &mut self.store, 1);
                self.configured();
            }
            Kind::Combo => catching = true,
            Kind::Do("reset") => {
                self.store.reset();
                self.configured();
                self.tell("Everything is as Nix, or the program, has it");
            }
            Kind::Do(_) => {
                let t = match self.store.write_nix() {
                    Ok(p) => format!("Written: {}", p.display()),
                    Err(e) => format!("Cannot be written: {e}"),
                };
                self.tell(t);
            }
            Kind::Text => {}
        }
        self.wins[i].inside = Inside::Settings {
            tab,
            row: r,
            catching,
        };
        self.dirty = true;
    }

    fn at(&self, p: (i32, i32)) -> Option<Act> {
        let (x, y) = (p.0 / self.geo.p, p.1 / self.geo.p);
        self.hits
            .iter()
            .rev()
            .find(|h| x >= h.r.0 && y >= h.r.1 && x < h.r.0 + h.r.2 && y < h.r.1 + h.r.3)
            .map(|h| h.act.clone())
    }
    /// The character inside a window that is under the pointer.
    fn cell_in(&self, id: u64, p: (i32, i32)) -> (i32, i32) {
        let Some(i) = self.index(id) else {
            return (0, 0);
        };
        let (x, y) = if self.focus == Some(id) {
            (0, 0)
        } else {
            crate::draw::inner(&self.wins[i], &self.geo)
        };
        if let Inside::Shell(t) = &self.wins[i].inside {
            if crate::draw::sized(t, &self.geo) {
                let (w, h) = crate::letters::cell((self.geo.cw, self.geo.ch), t.size);
                return ((p.0 - x * self.geo.cw).div_euclid(w), (p.1 - y * self.geo.ch).div_euclid(h));
            }
        }
        (
            p.0.div_euclid(self.geo.cw) - x,
            p.1.div_euclid(self.geo.ch) - y,
        )
    }
    fn to_shell(&mut self, id: u64, b: u32, p: (i32, i32), down: bool) {
        let (x, y) = self.cell_in(id, p);
        let wheel = self.store.config.shell.wheel;
        let Some(i) = self.index(id) else { return };
        if let (Inside::Web(page), Some(br)) = (&mut self.wins[i].inside, &mut self.browser) {
            let k = b & (64 | 32) == 0;
            if k && down {
                page.typing = None;
                let near = (p.0 - self.tap.1 .0).abs() + (p.1 - self.tap.1 .1).abs() < self.geo.cw;
                let again = near && self.tap.0.elapsed().as_millis() < 400;
                self.tap = (Instant::now(), p, if again { self.tap.2 % 3 + 1 } else { 1 });
                self.dirty = true;
            }
            if b & 64 != 0 {
                // before the pictures come late: they would be taken for slow ones, sent sharp, and come later still
                if self.wheeled.elapsed().as_millis() < 300 {
                    self.soft = Some(Instant::now());
                }
                self.wheeled = Instant::now();
            }
            let w = &self.wins[i];
            let (x, y, ..) = crate::draw::page(w, &self.geo, self.focus == Some(id));
            let at = (p.0 - x * self.geo.p, p.1 - y * self.geo.p);
            if let Inside::Web(page) = &mut self.wins[i].inside {
                br.mouse(page, b, at, down, self.tap.2);
            }
            return;
        }
        if let Inside::Shell(t) = &mut self.wins[i].inside {
            let got = t.mouse(b, x, y, down, wheel);
            self.written |= b & 64 != 0 || t.selecting() || got.is_some();
            self.dirty |= self.written && (!self.geo.pixels || t.size != 100);
            if let Some(t) = got.filter(|_| self.store.config.shell.copy) {
                self.copy(&t);
                self.tell("Copied");
            }
        }
    }

    fn mouse(&mut self, b: u32, p: (i32, i32), down: bool) {
        self.pointer = p;
        self.hand = Instant::now();
        if self.store.config.dock.show == "edge" {
            let (g, n) = (&self.geo, if self.near { self.dock_size() } else { 1 });
            let near = match self.store.config.dock.place.as_str() {
                "left" => p.0 < n * g.cw,
                "right" => p.0 >= (g.cols - n) * g.cw,
                _ => p.1 >= (g.rows - n) * g.ch,
            } && !matches!(
                self.held,
                Some(Held::Move { .. } | Held::Size { .. } | Held::Shell(_))
            );
            self.dirty |= near != self.near;
            self.near = near;
        }
        let act = self.at(p);
        let (moves, wheel) = (b & 32 != 0, b & 64 != 0);
        if wheel {
            // with Ctrl the text gets larger and smaller
            let shell = |id: &u64| self.index(*id).filter(|i| matches!(self.wins[*i].inside, Inside::Shell(_)));
            if let (Some(Act::Inside(id)), true) = (&act, b & 16 != 0 && b & 2 == 0) {
                if let Some(i) = shell(id) {
                    return self.size(i, if b & 1 == 0 { "larger" } else { "smaller" });
                }
            }
            match act {
                Some(Act::App(id, _)) => {
                    if let Some(Inside::App(a)) = self.index(id).map(|i| &mut self.wins[i].inside) {
                        a.wheel(b & 1 == 1);
                        self.hand = Instant::now();
                        self.said(self.index(id).unwrap_or(0), None);
                    }
                }
                Some(Act::Inside(id)) if self.index(id).is_some_and(|i| matches!(self.wins[i].inside, Inside::Files(_))) => {
                    let i = self.index(id).unwrap_or(0);
                    self.files_key(i, if b & 1 == 0 { Code::Up } else { Code::Down }, 0);
                }
                Some(Act::Inside(id)) => self.to_shell(id, b, p, down),
                Some(Act::Tab(id, _) | Act::Row(id, _) | Act::Step(id, ..)) => {
                    if let Some(i) = self.index(id) {
                        let k = if b & 1 == 0 { Code::Up } else { Code::Down };
                        if matches!(self.wins[i].inside, Inside::Files(_)) {
                            return self.files_key(i, k, 0);
                        }
                        self.settings_key(i, if b & 1 == 0 { Code::Up } else { Code::Down }, 0);
                    }
                }
                Some(Act::Found(_)) => self.key(if b & 1 == 0 { Code::Up } else { Code::Down }, 0),
                _ => {}
            }
            return;
        }
        if moves {
            self.moved(b, p, act);
            return;
        }
        if down {
            self.dirty = true;
            self.pressed(b, p, act);
        } else {
            self.released(b, p);
        }
    }

    fn moved(&mut self, b: u32, p: (i32, i32), act: Option<Act>) {
        let g = self.geo;
        match &self.held {
            Some(Held::Move { id, from, at }) => {
                let (id, from, at) = (*id, *from, *at);
                let Some(i) = self.index(id) else { return };
                if self.wins[i].before.is_some() {
                    // a large window becomes its old size under the hand
                    if (p.0 - from.0).abs() + (p.1 - from.1).abs() < g.ch {
                        return;
                    }
                    let (_, _, w, h) = self.wins[i].before.take().unwrap();
                    let share = (from.0 - at.0) * w / self.wins[i].w.max(1);
                    let (x, y) = ((p.0 - share) / g.cw, p.1 / g.ch);
                    self.put(i, (x, y, w, h));
                    let w = &self.wins[i];
                    self.held = Some(Held::Move {
                        id,
                        from: p,
                        at: (w.x * g.cw, w.y * g.ch),
                    });
                    return;
                }
                let w = &mut self.wins[i];
                let x = (at.0 + p.0 - from.0).clamp((6 - w.w) * g.cw, (g.cols - 6) * g.cw);
                let y = (at.1 + p.1 - from.1).clamp(2 * g.ch, (g.rows - 2) * g.ch);
                w.x = (x + g.cw / 2).div_euclid(g.cw);
                w.y = (y + g.ch / 2).div_euclid(g.ch);
                let smooth =
                    self.store.config.windows.movement == "smooth" && self.fine && g.pixels;
                w.off = if smooth {
                    (x - w.x * g.cw, y - w.y * g.ch)
                } else {
                    (0, 0)
                };
                self.dirty = true;
            }
            Some(Held::Size {
                id,
                from,
                was,
                left,
                right,
                bottom,
            }) => {
                let (id, was, left, right, bottom) = (*id, *was, *left, *right, *bottom);
                let half = |v: i32, unit: i32| (v + v.signum() * unit / 2) / unit;
                let (dx, dy) = (half(p.0 - from.0, g.cw), half(p.1 - from.1, g.ch));
                let Some(i) = self.index(id) else { return };
                let (x, y, mut w, mut h) = was;
                if right {
                    w += dx;
                }
                if left {
                    w -= dx;
                }
                if bottom {
                    h += dy;
                }
                self.wins[i].before = None;
                w = w.max(self.wins[i].least(&g).0);
                self.put(i, (if left { x + was.2 - w } else { x }, y, w, h));
            }
            Some(Held::Shell(id)) => self.to_shell(*id, b, p, true),
            Some(Held::Other) => {}
            Some(Held::File(id, from, on)) => {
                let (id, from) = (*id, *from);
                let far = *on || (p.0 - from.0).abs() + (p.1 - from.1).abs() > g.cw;
                self.held = Some(Held::File(id, from, far));
                if act != self.over {
                    (self.over, self.over_since) = (act, Instant::now());
                }
                self.dirty |= far;
            }
            Some(Held::Icon(..)) => {
                self.dirty |= self.swell > 0.;
                self.over = act;
            }
            None => {
                if let (Mode::Icon { n, at }, Some(Act::Item(i))) = (&self.mode, &act) {
                    if i != at {
                        self.mode = Mode::Icon { n: *n, at: *i };
                        self.dirty = true;
                    }
                }
                if let (Mode::File { row, at, place }, Some(Act::Item(i))) = (&self.mode, &act) {
                    if i != at {
                        self.mode = Mode::File { row: *row, at: *i, place: *place };
                        self.dirty = true;
                    }
                }
                // the dock follows the pointer
                self.dirty |= self.store.config.dock.grow > 0 && self.lively() && matches!(act, Some(Act::Dock(_) | Act::Tray));
                if let (Mode::Menu { open, at }, Some(a)) = (&self.mode, &act) {
                    let new = match a {
                        Act::Item(i) => (*open, *i),
                        Act::Bar(o) if o != open => (*o, 0),
                        _ => (*open, *at),
                    };
                    if new != (*open, *at) {
                        self.mode = Mode::Menu {
                            open: new.0,
                            at: new.1,
                        };
                        self.dirty = true;
                    }
                }
                if let (Mode::Search { text, at }, Some(Act::Found(i))) = (&self.mode, &act) {
                    if i != at {
                        self.mode = Mode::Search {
                            text: text.clone(),
                            at: *i,
                        };
                        self.dirty = true;
                    }
                }
                if let Some(Act::Inside(id)) = act {
                    if self.store.config.windows.focus == "pointer"
                        && matches!(self.mode, Mode::Plain)
                        && self.front().is_some_and(|i| self.wins[i].id != id)
                    {
                        self.raise(id);
                    }
                    if self.front().is_some_and(|i| self.wins[i].id == id) {
                        self.to_shell(id, b, p, true);
                    }
                }
                if act != self.over {
                    let names = |a: &Option<Act>| !matches!(a, None | Some(Act::Nothing | Act::Inside(_) | Act::Title(_) | Act::Edge(..)));
                    self.dirty |= names(&act) || names(&self.over);
                    (self.over, self.over_since) = (act, Instant::now());
                }
            }
        }
    }

    fn pressed(&mut self, b: u32, p: (i32, i32), act: Option<Act>) {
        let g = self.geo;
        self.held = Some(Held::Other);
        if let Some(a) = act.clone().filter(|_| self.lively()) {
            self.press = Some((a, Instant::now()));
        }
        // a click beside a menu or the search only closes it
        match (&self.mode, &act) {
            (Mode::Menu { .. }, Some(Act::Item(_) | Act::Bar(_)))
            | (Mode::Search { .. }, Some(Act::Found(_) | Act::Nothing)) => {}
            (Mode::Control { .. }, Some(Act::Control(_) | Act::Nothing)) => {}
            (Mode::Icon { .. } | Mode::File { .. }, Some(Act::Item(_) | Act::Nothing)) => {}
            (Mode::Menu { .. } | Mode::Search { .. } | Mode::Control { .. } | Mode::Icon { .. } | Mode::File { .. }, _) => {
                self.mode = Mode::Plain;
                return;
            }
            _ => self.mode = Mode::Plain,
        }
        let win = match &act {
            Some(
                Act::Inside(w)
                | Act::Title(w)
                | Act::Edge(w, ..)
                | Act::Tab(w, _)
                | Act::Row(w, _)
                | Act::Web(w, _)
                | Act::Folder(w, _)
                | Act::Place(w, _)
                | Act::Crumb(w, _)
                | Act::App(w, _)
                | Act::Step(w, ..),
            ) => Some(*w),
            _ => None,
        };
        if let Some(w) = win {
            if self.front().is_none_or(|i| self.wins[i].id != w) {
                self.raise(w);
            }
        }
        let i = win.and_then(|w| self.index(w));
        // a name that is being written is done with a click anywhere else
        for k in 0..self.wins.len() {
            if let Inside::Files(f) = &mut self.wins[k].inside {
                if let Err(e) = f.rename() {
                    self.tell(e);
                }
            }
        }
        // in a folder the other button asks what can be done, and a hand with Ctrl takes several
        if let (Some(i), Some(Act::Row(..) | Act::Inside(_))) = (i, &act) {
            if let Inside::Files(f) = &mut self.wins[i].inside {
                let row = if let Some(Act::Row(_, r)) = act { Some(r) } else { None };
                if b & 3 == 2 {
                    match row.and_then(|r| f.all.get(r).map(|e| (r, e.name.clone()))) {
                        Some((r, n)) => {
                            if !f.picked.contains(&n) {
                                f.picked.clear();
                            }
                            f.at = r;
                        }
                        None => f.picked.clear(),
                    }
                    self.mode = Mode::File { row: row.is_some(), at: 0, place: (p.0 / g.p, p.1 / g.p) };
                    return;
                }
                match row {
                    Some(r) if b & 24 != 0 => return f.pick(r),
                    Some(r) if f.all.get(r).is_some_and(|e| !f.picked.contains(&e.name)) => f.picked.clear(),
                    None => return f.picked.clear(),
                    _ => {}
                }
            }
        }
        match act {
            None => {
                if b & 3 == 2 {
                    self.mode = Mode::Menu { open: 0, at: 0 };
                } else if self.lively() {
                    self.sparks.push((p, Instant::now()));
                }
            }
            Some(Act::Nothing | Act::Tray) => {}
            Some(Act::Widget(n)) => {
                let all = &self.store.config.apps;
                let id = all.iter().find(|a| a.1.command == crate::widgets::APPS[n]).map(|a| a.0.clone());
                match id {
                    Some(id) => self.run_app(&id),
                    None => self.tell("Its app is not in the settings any more"),
                }
            }
            Some(Act::App(_, n)) => {
                let twice = self.tap.2 == 100 + n as u32 && self.tap.0.elapsed().as_millis() < 450;
                self.tap = (Instant::now(), p, if twice { 1 } else { 100 + n as u32 });
                if let Some(i) = i.filter(|_| b & 3 == 0) {
                    if let Inside::App(a) = &mut self.wins[i].inside {
                        let r = a.click(n, (p.0 / g.p, p.1 / g.p), twice);
                        self.said(i, r);
                    }
                }
            }
            Some(Act::Inside(id)) => {
                self.held = Some(Held::Shell(id));
                self.to_shell(id, b, p, true);
            }
            Some(Act::Title(id)) => {
                let twice = self.click.1 == id && self.click.0.elapsed().as_millis() < 400;
                self.click = (Instant::now(), if twice { 0 } else { id });
                if twice {
                    self.full(id);
                } else if let Some(i) = i {
                    let w = &self.wins[i];
                    self.held = Some(Held::Move {
                        id,
                        from: p,
                        at: (w.x * g.cw + w.off.0, w.y * g.ch + w.off.1),
                    });
                }
            }
            Some(Act::Edge(id, left, right, bottom)) => {
                if let Some(i) = i {
                    self.held = Some(Held::Size {
                        id,
                        from: p,
                        was: self.wins[i].place(),
                        left,
                        right,
                        bottom,
                    });
                }
            }
            Some(Act::Close(id)) => self.close(id),
            Some(Act::Hide(id)) => self.hide(id),
            Some(Act::Full(id)) => {
                self.raise(id);
                self.full(id);
            }
            Some(Act::Bar(n)) => {
                self.mode = match self.mode {
                    Mode::Menu { open, .. } if open == n => Mode::Plain,
                    _ => Mode::Menu { open: n, at: 0 },
                }
            }
            Some(Act::Item(n)) => {
                if let Mode::Menu { open, .. } = self.mode {
                    let what = self.menus()[open].1[n].what.clone();
                    self.act(what);
                } else if let Mode::Icon { n: icon, .. } = self.mode {
                    let mut all = self.icon_menu(icon);
                    if n < all.len() {
                        self.act(all.swap_remove(n).what);
                    }
                } else if let Mode::File { row, .. } = self.mode {
                    let mut all = self.file_menu(row);
                    if n < all.len() {
                        self.act(all.swap_remove(n).what);
                    }
                }
            }
            Some(Act::Found(n)) => {
                if let Mode::Search { text, .. } = &self.mode {
                    let mut all = self.found(&text.clone());
                    if n < all.len() {
                        self.act(all.swap_remove(n).what);
                    }
                }
            }
            Some(Act::Dock(n)) if b & 3 == 2 => self.mode = Mode::Icon { n, at: 0 },
            Some(Act::Dock(n)) => self.held = Some(Held::Icon(n, Instant::now())),
            Some(Act::Folder(_, what @ 2..)) => self.set("folders.view", if what == 3 { "list" } else { "icons" }.into()),
            Some(Act::Folder(..) | Act::Place(..) | Act::Crumb(..)) => {
                if let Some(Inside::Files(f)) = i.map(|i| &mut self.wins[i].inside) {
                    let to = match act {
                        Some(Act::Place(_, n)) => f.places.get(n).map(|p| p.to.clone()),
                        Some(Act::Crumb(_, n)) => f.crumbs().get(n).map(|p| p.1.clone()),
                        a => {
                            f.turn(a == Some(Act::Folder(win.unwrap_or(0), 0)));
                            None
                        }
                    };
                    if let Some(to) = to {
                        f.go(to);
                    }
                    let (n, i) = (f.name(), i.unwrap_or(0));
                    self.wins[i].name = n;
                }
            }
            Some(Act::Web(_, what)) => {
                if let (Some(i), Some(b)) = (i, &mut self.browser) {
                    if let Inside::Web(p) = &mut self.wins[i].inside {
                        match what {
                            0 => b.back(p, -1),
                            1 => b.back(p, 1),
                            2 if p.busy => b.stop(p),
                            2 => b.reload(p),
                            _ => p.typing = Some(String::new()),
                        }
                    }
                }
            }
            Some(Act::Center) => self.mode = Mode::Control { at: 0 },
            Some(Act::Control(n)) => self.control(n),
            Some(Act::Space(n)) => {
                self.to_space(n);
                self.settle();
            }
            Some(Act::Tab(_, t)) => {
                if let Some(i) = i {
                    self.wins[i].since = Instant::now();
                    self.wins[i].inside = Inside::Settings {
                        tab: t,
                        row: 0,
                        catching: false,
                    };
                }
            }
            Some(Act::Row(_, r)) => {
                if let Some(i) = i {
                    if let Inside::Files(f) = &mut self.wins[i].inside {
                        let twice = f.at == r && self.tap.2 == 7 && self.tap.0.elapsed().as_millis() < 450;
                        f.at = r;
                        self.tap = (Instant::now(), p, 7);
                        if twice {
                            self.open_entry(i);
                        } else {
                            self.held = Some(Held::File(win.unwrap_or(0), p, false));
                        }
                        return;
                    }
                    let Inside::Settings { tab, row, .. } = self.wins[i].inside else {
                        return;
                    };
                    self.wins[i].inside = Inside::Settings {
                        tab,
                        row: r,
                        catching: false,
                    };
                    let does = settings::rows(tab, &self.store)
                        .get(r)
                        .is_some_and(|r| matches!(r.kind, Kind::Do(_) | Kind::Combo));
                    if does && row == r {
                        self.press(i, r);
                    }
                }
            }
            Some(Act::Step(_, r, by)) => {
                if let Some(i) = i {
                    let Inside::Settings { tab, .. } = self.wins[i].inside else {
                        return;
                    };
                    self.wins[i].inside = Inside::Settings {
                        tab,
                        row: r,
                        catching: false,
                    };
                    let rows = settings::rows(tab, &self.store);
                    if let Some(r) = rows.get(r) {
                        settings::step(r, &mut self.store, by);
                        self.configured();
                    }
                }
            }
        }
    }

    fn released(&mut self, b: u32, p: (i32, i32)) {
        let g = self.geo;
        match self.held.take() {
            Some(Held::Move { id, from, .. }) => {
                self.slid = Instant::now();
                self.dirty = true;
                let far = (p.0 - from.0).abs() > g.cw * 2;
                if self.store.config.windows.layout == "tiles" {
                    return self.swap(id, p);
                }
                if self.store.config.windows.snap && far {
                    let (left, right) = (p.0 < g.cw, p.0 >= (g.cols - 1) * g.cw);
                    let (_, y, _, h) = self.area();
                    let row = p.1 / g.ch;
                    if left || right {
                        self.half(id, right);
                        // near a corner: a quarter
                        let (up, low) = (row < y + h / 5, row >= y + h * 4 / 5);
                        if let Some(i) = self.index(id).filter(|_| up || low) {
                            let (x, _, w, _) = self.wins[i].place();
                            self.put(
                                i,
                                if up {
                                    (x, y, w, h / 2)
                                } else {
                                    (x, y + h / 2, w, h - h / 2)
                                },
                            );
                        }
                    } else if row < 2 {
                        self.full(id);
                    }
                }
            }
            Some(Held::Shell(id)) => self.to_shell(id, b, p, false),
            Some(Held::File(id, _, true)) => self.let_fall(id, p, b & 24 != 0),
            Some(Held::Icon(n, _)) if self.at(p) == Some(Act::Dock(n)) => self.dock_click(n),
            _ => {}
        }
    }

    /// With tiles: the window let go changes places with the one under it.
    fn swap(&mut self, id: u64, p: (i32, i32)) {
        let (x, y) = (p.0 / self.geo.cw, p.1 / self.geo.ch);
        let other = self.here().into_iter().rev().find(|i| {
            let w = &self.wins[*i];
            w.id != id && x >= w.x && y >= w.y && x < w.x + w.w && y < w.y + w.h
        });
        if let (Some(a), Some(b)) = (self.index(id), other) {
            let (pa, pb) = (self.wins[a].slot, self.wins[b].slot);
            (self.wins[a].slot, self.wins[b].slot) = (pb, pa);
        }
        self.settle();
    }

    /// Something is on its way by itself.
    pub fn moving(&self) -> bool {
        let young = |t: Instant, ms: f32| motion::part(t, ms) < 1.;
        !self.comes.is_empty()
            || self.scenes()
            || !self.ghosts.is_empty()
            || !self.hops.is_empty()
            || !self.sparks.is_empty()
            || !self.flips.is_empty()
            || self.press.is_some()
            || self.slide.is_some()
            || self.lively() && self.mode.panel() != 0 && young(self.panel_since, 420.)
            || self.lively() && self.note.as_ref().is_some_and(|n| young(n.1, motion::PANEL))
            || (self.swell - self.swell_to()).abs() > 0.
            || self.soft.is_some_and(|t| t.elapsed().as_millis() >= SHARP)
            || (self.wins.iter().any(|w| w.off != (0, 0))
                && !matches!(self.held, Some(Held::Move { .. })))
    }

    /// Pages wait to be drawn finely again.
    pub fn soon(&self) -> bool {
        self.soft.is_some()
            || self.loading()
            || self.looped
            || self.looping()
            || self.wins.iter().any(|w| matches!(&w.inside, Inside::Files(f) if f.waits()))
            || matches!(self.held, Some(Held::Icon(..)))
    }
    fn loading(&self) -> bool {
        self.here().iter().any(|i| matches!(&self.wins[*i].inside, Inside::Web(p) if p.busy))
    }
    fn swell_to(&self) -> f32 {
        let on = matches!(self.over, Some(Act::Dock(_) | Act::Tray))
            && self.hand.elapsed().as_secs() < 4 // after a tap no pointer goes away again
            && self.store.config.dock.grow > 0
            && self.lively()
            && matches!(self.held, None | Some(Held::Icon(..)))
            && self.dock_seen();
        on as u8 as f32
    }
    fn fit_pages(&mut self) {
        if matches!(self.held, Some(Held::Size { .. })) {
            return;
        }
        let (g, zoom, focus) = (self.geo, self.store.config.web.zoom, self.focus);
        let Some(b) = &mut self.browser else { return };
        for w in &mut self.wins {
            let (_, _, pw, ph) = crate::draw::page(w, &g, focus == Some(w.id));
            if let Inside::Web(p) = &mut w.inside {
                // a multiple of 16 as well: the browser packs its pictures in squares of that size, and they come out the same
                let tile = crate::screen::TH * g.ch;
                p.step = if tile % 16 == 8 { 2 * tile } else { tile };
                b.fit(p, (pw * g.p, ph * g.p), g.ch as f32 / 16. * zoom.clamp(25, 400) as f32 / 100.);
            }
        }
    }

    pub fn frame(&mut self, s: &mut Screen) -> Vec<u8> {
        if !matches!(self.held, Some(Held::Move { .. })) {
            // the rest of the way onto the grid, quick at first
            let keep = (-(self.slid.elapsed().as_secs_f32()) / 0.03).exp();
            self.slid = Instant::now();
            for w in &mut self.wins {
                let f = |v: i32| {
                    if (v as f32 * keep).abs() < 1. {
                        0
                    } else {
                        (v as f32 * keep) as i32
                    }
                };
                w.off = (f(w.off.0), f(w.off.1));
            }
        }
        // only what a shell writes: the pictures stay as they are
        let still = self.geo.pixels && self.written && !self.dirty && !self.moving() && self.paper.is_some();
        self.written = false;
        self.comes.retain(|c| motion::part(c.begun, c.ms()) < 1.);
        self.ghosts.retain(|g| motion::part(g.begun, g.ms()) < 1.);
        self.hops.retain(|h| motion::part(h.1, motion::HOP) < 1.);
        self.sparks.retain(|h| motion::part(h.1, motion::SPARK) < 1.);
        self.flips.retain(|h| motion::part(h.1, motion::FLIP) < 1.);
        self.press = self.press.take().filter(|p| motion::part(p.1, motion::PRESS) < 1.);
        self.slide = self.slide.filter(|p| motion::part(p.1, motion::SLIDE) < 1.);
        let to = self.swell_to();
        self.swell += (to - self.swell) * (1. - (-self.swelled.elapsed().as_secs_f32().min(0.05) / 0.045).exp());
        self.swelled = Instant::now();
        if (self.swell - to).abs() < 0.02 {
            self.swell = to;
        }
        let panel = self.mode.panel();
        if panel != self.panel {
            let (at, dy) = (self.panel_at.take(), if matches!(self.panel, 4 | 5) { 6 } else { -6 });
            if self.panel != 0 {
                self.fade(at, 0, dy);
            }
            self.panel = panel;
            self.panel_since = Instant::now();
        }
        self.dirty = false;
        let (paper, own) = (self.store.config.paper(), self.store.config.web.look == "own");
        if let Some(b) = &mut self.browser {
            b.dress(web::Look { paper, pal: self.pal, own }, Self::pages(&mut self.wins));
        }
        self.fit_pages();
        let pushed = matches!(self.held, Some(Held::Move { .. })) && self.browser.is_some();
        if pushed {
            self.soft = Some(Instant::now());
        } else if self.soft.is_some_and(|t| t.elapsed().as_millis() >= SHARP) {
            self.soft = None;
        }
        self.canvas.still = still;
        let out = crate::draw::all(self, s, self.soft.is_some());
        self.canvas.still = false;
        let here = self.here();
        if let Some(b) = &mut self.browser {
            for i in here {
                if let Inside::Web(p) = &mut self.wins[i].inside {
                    b.next(p);
                }
            }
        }
        out
    }
}

fn host() -> String {
    let mut b = [0u8; 128];
    unsafe { libc::gethostname(b.as_mut_ptr().cast(), 127) };
    let name = String::from_utf8_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)])
        .trim_end_matches(".local")
        .to_string();
    match std::env::var("USER") {
        Ok(u) => format!("{u} on {name}"),
        _ => name,
    }
}

/// "ICE BLUE" as "Ice blue"
pub fn small(t: &str) -> String {
    let mut c = t.chars();
    c.next()
        .map(|f| f.to_uppercase().to_string() + &c.as_str().to_lowercase())
        .unwrap_or_default()
}
