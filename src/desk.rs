//! The desktop's state and what everything does: windows, spaces, menus, search. What it looks like is in draw.rs.
//!
//! A window has its place in characters, and while it is pushed about also in the terminal's pixels (`off`): its frame
//! follows the hand exactly, the letters inside go along in steps of a character. Let go, it slides onto the grid.

use crate::tiles::{Node, Side};
use crate::{
    tabs::Rack,
    apps::{self, App, Book, Calendar, Diary, Notes, Reminders, Say},
    kit::Pics,
    music::{self, Deck, Decks, Music},
    sound::{self, cue, Cue},
    canvas::Canvas,
    config::{Store, Tile, Widget},
    files::{self, Files},
    keys::{self, Code, In, COMMANDS},
    machine::{Every, Machine},
    motion::{self, Come, Ghost, Go, Way},
    screen::{Geo, Screen},
    server::Msg,
    settings::{self, Kind},
    shell::{Shell, Wish},
    sky::{Above, Weather},
    theme::{self, Palette, GROUND, TEXT, TOP},
    viewer::{self, Film, Picture},
    web::{self, Browser, Ev, Page},
};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, sync::mpsc::SyncSender, sync::Arc, time::Instant};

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
    /// it floats above the tiles
    pub loose: bool,
    pub space: usize,
    /// the tabs of a web window
    pub rack: Option<Box<Rack>>,
    /// with which others it stands on the stage
    pub wing: u64,
    pub hidden: bool,
    pub before: Option<(i32, i32, i32, i32)>, // its place before it was made large
    /// Where it was before the screen got too small for it, and where it had to go.
    pub squeezed: Option<(Place, Place)>,
    /// since when it is seen as it is
    pub since: Instant,
    /// percent: larger or smaller than all else; and where that lies, in the terminal's pixels
    pub at: std::cell::Cell<(i32, i32)>,
    pub lens: i32,
}
impl Win {
    /// How large what is in there is drawn, in percent. Shells and pages see to that themselves.
    pub fn size(&self) -> i32 {
        if matches!(self.inside, Inside::Shell(_) | Inside::Web(_)) { 100 } else { self.lens }
    }
    /// A place in the terminal's pixels, from the corner of the screen, in this window's own.
    fn mine(&self, g: &Geo, p: (i32, i32)) -> (i32, i32) {
        let (z, r) = (if g.pixels { self.size() } else { 100 }, self.at.get());
        if z == 100 {
            return (p.0 / g.p, p.1 / g.p);
        }
        let k = g.p as f32 * z as f32 / 100.;
        (((p.0 - r.0) as f32 / k) as i32, ((p.1 - r.1) as f32 / k) as i32)
    }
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
    /// a tab, or something else in their bar, see `tabs.rs`
    Leaf(u64, usize),
    /// one that waits beside the stage
    Wing(u64),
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
    /// one that could lie there
    Kind(usize),
    /// 0 back, 1 play or pause, 2 on, 3 its app, 4 how loud, 5 how far, 6 how loud the small sounds are
    Media(u8),
    /// the card of a reminder: 0 itself, 1 done, 2 later
    Ring(u8),
    /// a slider in the settings: where it lies, and how wide it is
    Pull(u64, usize, i32, i32),
    Speaker,
    Center,
    /// the dock beside its icons
    Tray,
}
#[derive(Clone)]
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
    /// an app leaves the desktop, until it is got again in the store
    Away(String),
    /// with the page in front
    Web(&'static str),
    /// with one of the widgets
    Widget(usize, &'static str),
    /// lays all of them in line again
    Line,
    /// with a field of the control center
    Tile(usize, &'static str),
    /// with what was clicked in a small program
    Other(u64, usize),
}
pub struct Item {
    pub name: String,
    pub line: String,
    pub icon: String,
    pub what: Do,
}

/// A field of the control center: an icon, or wide and with words; its item's `icon` says "on".
pub struct Control {
    pub id: &'static str,
    pub wide: bool,
    pub it: Item,
}

pub enum Mode {
    Plain,
    Menu { open: usize, at: usize },
    Search { text: String, at: usize },
    Dock { at: usize },
    Arrange,
    Control { at: usize },
    /// what can be done with one of its fields, or beside them
    Tile { n: Option<usize>, at: usize, place: (i32, i32) },
    /// what can be done with an icon of the dock
    Icon { n: usize, at: usize },
    /// what can be done in a folder: with what is chosen there, or with the folder; where it was clicked
    File { row: bool, at: usize, place: (i32, i32) },
    /// the same for the desktop (none), or a widget
    Desk { n: Option<usize>, at: usize, place: (i32, i32) },
    /// the widgets there are
    Gallery { at: usize },
    /// words for a widget
    Ask { n: usize, text: String },
}
impl Mode {
    /// what opens over everything else; 0: nothing
    fn panel(&self) -> u8 {
        match self {
            Mode::Menu { .. } => 1,
            Mode::Search { .. } => 2,
            Mode::Control { .. } | Mode::Tile { .. } => 3,
            Mode::Icon { .. } => 4,
            Mode::File { .. } => 5,
            Mode::Desk { .. } => 6,
            Mode::Gallery { .. } => 7,
            Mode::Ask { .. } => 8,
            _ => 0,
        }
    }
}

/// What plays at this moment, whoever plays it.
pub struct Media {
    pub title: String,
    pub by: String,
    pub plays: bool,
    pub at: f64,
    pub long: f64,
    /// a file, or an address
    pub cover: Option<String>,
    /// the command of its app
    pub app: &'static str,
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
    /// one that waits beside the stage
    Wing { group: u64, from: (i32, i32), on: bool },
    /// a tab of a web window
    Leaf { id: u64, n: usize, from: (i32, i32), on: bool },
    /// an icon of the dock, or an app out of the search: let go it opens, carried it finds another place, or none
    Icon {
        app: String,
        from: (i32, i32),
        on: bool,
        to: Option<usize>,
        fresh: bool,
    },
    /// a widget, or one that is to become one: where the hand has it, in our pixels
    Widget {
        n: Option<usize>,
        w: Widget,
        grab: (i32, i32),
        from: (i32, i32),
        on: bool,
    },
    /// a field of the control center; by its right edge it becomes wide or small
    Tile {
        n: usize,
        from: (i32, i32),
        grab: (i32, i32),
        at: (i32, i32),
        on: bool,
        edge: bool,
    },
    /// how loud, how far: as long as it is held
    Pull(u64, usize, i32, i32),
    Media(u8),
    /// things out of a folder: from which window, where they were taken, whether they are on their way
    File(u64, (i32, i32), bool),
    Other,
    /// something in a small program
    App(u64, usize),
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
    unheard: u8,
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
    pub ring_at: Option<(i32, i32, i32, i32)>,
    pub ring: Option<(String, Instant)>,
    rings: u8,
    pub deck: Decks,
    pub spot: crate::spotify::Spots,
    /// pictures on the desktop itself
    pub pics: Pics,
    /// where the icons of the dock stand, beside its middle
    pub spots: Vec<(String, f32)>,
    spotted: Instant,
    /// what was done on GitHub, day by day, and how much that is in a year
    pub garden: Option<(Vec<u8>, i64)>,
    /// where the slider for the sound lies
    pub slider: std::cell::Cell<motion::R>,
    pub cue_slider: std::cell::Cell<motion::R>,
    pub clear_slider: std::cell::Cell<motion::R>,
    pub seeker: std::cell::Cell<motion::R>,
    over_since: Instant,
    step: Every,
    looped: bool,
    browser: Option<Browser>,
    sought: Instant,
    /// the window in which one signs in
    signing: Option<u64>,
    /// when that was last done by itself
    asked_who: Option<Instant>,
    web_turn: Arc<std::sync::atomic::AtomicU64>,
    soft: Option<Instant>, // since when pages change so fast that half as fine will do
    painted: Instant,
    wheeled: Instant,
    /// what is left of a turn of the wheel that was no whole step, in hundredths; and which way
    rest: (i64, u32),
    pub focus: Option<u64>, // the window that has the whole screen
    pub near: bool,         // the pointer is where a hidden dock comes out
    pub host: String,
    pub note: Option<(String, Instant)>,
    pub pal: Palette,
    pub colors: theme::Shell,
    goal: (Palette, theme::Shell),
    pub wings: crate::wings::Wings,
    /// pages one was on, the newest last
    pub visited: Vec<(String, String)>,
    leaf_tap: ((u64, usize), Instant),
    /// what glides to another place, or has become another thing: from, to, since when, and for how long
    /// how much larger or smaller the windows of an app are to come, by its icon
    lenses: std::collections::HashMap<String, i32>,
    pub panes: crate::kept::Panes,
    /// the pages that lie free: their windows, and the number of their picture
    pub films: Vec<(u64, usize)>,
    /// one of them has a new picture; and nothing else is new
    pub paged: bool,
    pub filmed: bool,
    /// only the dock or the bar is new, or how fine it all comes
    pub rim: bool,
    /// everything up to the windows as it was drawn last, for when only what lies above them changes
    pub stage: Option<crate::draw::Stage>,
    pub low: bool,
    pub glides: RefCell<HashMap<u64, (f32, f32, Instant, f32)>>,
    /// how the tiles of each space hang together
    trees: [Option<Node>; 4],
    /// where the next one goes, this time
    once: Option<Side>,
    /// the colours before, and since when they turn into the new ones
    turning: Option<(Palette, theme::Shell, Instant)>,
    turned: Instant,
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
        let t = tx.clone();
        let wake: viewer::Wake = Arc::new(move || _ = t.send(Msg::Wake));
        let t = tx.clone();
        sound::obey(move |w| _ = t.send(Msg::Hand(w.into())));
        let mut d = Desk {
            deck: std::rc::Rc::new(std::cell::RefCell::new(Deck::new(wake.clone()))),
            spot: crate::spotify::Player::shared(wake.clone()),
            pics: Pics::new(wake),
            spots: vec![],
            spotted: Instant::now(),
            garden: crate::github::garden(),
            slider: Default::default(),
            cue_slider: Default::default(),
            clear_slider: Default::default(),
            seeker: Default::default(),
            colors: theme::shell("look", false, &pal),
            goal: (pal, theme::shell("look", false, &pal)),
            visited: std::fs::read(files::home_data().join("visited.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(),
            leaf_tap: ((0, 0), Instant::now()),
            wings: Default::default(),
            lenses: Default::default(),
            panes: Default::default(),
            films: vec![],
            paged: false,
            filmed: false,
            rim: false,
            stage: None,
            low: false,
            glides: Default::default(),
            trees: Default::default(),
            once: None,
            turning: None,
            turned: Instant::now(),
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
            unheard: 0,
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
            ring_at: None,
            rings: 0,
            over_since: Instant::now(),
            step: Every::new(STEP),
            looped: false,
            browser: None,
            soft: None,
            signing: None,
            asked_who: None,
            sought: Instant::now(),
            web_turn: Default::default(),
            painted: Instant::now(),
            wheeled: Instant::now(),
            rest: (0, 0),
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
        // nobody is here to see them
        if let Some(b) = &mut self.browser {
            for w in &mut self.wins {
                if let Inside::Web(p) = &mut w.inside {
                    b.doze(p);
                }
            }
        }
    }
    /// Whatever moves is at its end.
    fn calm(&mut self) {
        self.comes.clear();
        self.ghosts.clear();
        self.hops.clear();
        self.spots.clear();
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
        if n != self.space {
            cue(Cue::Slide);
        }
        if n != self.space && self.lively() {
            self.slide = Some((self.space, Instant::now()));
        }
        self.space = n;
    }

    /// From the old colours to the new ones, in a few steps.
    fn turn_colors(&mut self) {
        (self.pal, self.colors) = self.goal.clone();
        let Some((p, s, since)) = &self.turning else { return };
        let t = motion::out(motion::part(*since, 260.));
        if t >= 1. {
            self.turning = None;
        } else {
            let to = |a: theme::Rgb, b: theme::Rgb| theme::mix(a, b, t);
            self.pal = std::array::from_fn(|i| to(p[i], self.goal.0[i]));
            (self.colors.fg, self.colors.bg) = (to(s.fg, self.goal.1.fg), to(s.bg, self.goal.1.bg));
            self.colors.ansi = std::array::from_fn(|i| to(s.ansi[i], self.goal.1.ansi[i]));
        }
        (self.under, self.dirty) = (None, true);
    }
    /// A colour or a whole theme: a light one belongs to the light look.
    pub fn wear(&mut self, id: &str) {
        if let Some(s) = self.store.config.scheme_of(id) {
            let to = if s.paper() { "paper" } else { "night" };
            if self.store.config.style != to {
                self.store.set("style", to.into());
            }
        }
        let l = if self.store.config.paper() { "paper" } else { "night" };
        self.set(&format!("{l}.color"), id.into());
    }
    /// A theme of one's own is kept, and worn; without one it is taken away.
    pub fn keep_theme(&mut self, id: &str, t: Option<crate::config::Theme>) {
        let gone = t.is_none();
        let v = t.and_then(|t| toml::Value::try_from(t).ok());
        if gone {
            for l in ["night", "paper"] {
                if self.store.get(&format!("{l}.color")).and_then(|v| v.as_str()) == Some(id) {
                    let c = crate::config::Config::default();
                    self.store.set(&format!("{l}.color"), if l == "night" { c.night.color } else { c.paper.color }.into());
                }
            }
        }
        self.store.put("themes", id, v);
        if gone {
            self.configured();
        } else {
            self.wear(id);
        }
    }
    /// After a setting has changed.
    fn configured(&mut self) {
        let c = &self.store.config;
        let goal = c.palette();
        if self.lively() && self.geo.pixels && goal.0 != self.goal.0 && self.turned.elapsed().as_millis() > 200 {
            self.turning = Some((self.pal, self.colors.clone(), Instant::now()));
        } else if goal.0 != self.goal.0 {
            self.turning = None;
        }
        if goal.0 != self.goal.0 {
            self.turned = Instant::now();
        }
        self.goal = goal;
        self.turn_colors();
        (self.paper, self.under) = (None, None);
        self.dirty = true;
        let s = self.store.config.shell.clone();
        for w in &mut self.wins {
            if let Inside::Shell(t) = &mut w.inside {
                t.setup(&s);
            }
        }
        if let Some(t) = self.store.trouble.clone() {
            self.tell(t);
        }
        let s = &self.store.config.sound;
        sound::volume(s.volume);
        sound::cues(if s.cues { s.cue_volume.clamp(0, 100) as u32 } else { 0 });
        let c = &self.store.config;
        crate::shell::colors(&self.goal.1, &self.goal.0, c.paper(), c.scheme_of(&c.look().color));
        self.settle();
        self.look_up();
    }
    pub fn wake(&self) -> viewer::Wake {
        let tx = self.tx.clone();
        Arc::new(move || _ = tx.send(Msg::Wake))
    }
    /// Where the one sits who looks at this.
    pub fn guest(&mut self, way: &str) {
        sound::guest(way);
        if self.store.config.sound.afar && sound::afar() {
            std::thread::spawn(|| _ = sound::open());
        }
    }
    /// The page with the sound: its address is copied, to be opened where one sits.
    fn sound_afar(&mut self) {
        match sound::open() {
            Ok(at) => {
                if !self.store.config.sound.afar {
                    self.set("sound.afar", true.into());
                }
                self.copy(&at);
                self.tell(if sound::afar() { "Link copied: open Safari where you sit, paste it there" } else { "Link copied: for a browser on this machine" });
            }
            Err(e) => self.tell(e),
        }
    }
    // music ---------------------------------------------------------------------------------------------------------
    pub fn media(&self) -> Option<Media> {
        let d = self.deck.borrow();
        let of_deck = d.song().map(|s| Media {
            title: s.title.clone(), by: if s.by.is_empty() { s.album.clone() } else { s.by.clone() }, plays: d.plays, at: d.place(), long: s.long, cover: d.cover.as_ref().map(|c| c.to_string_lossy().to_string()), app: "@music",
        });
        let other = self.spot.borrow().media();
        // what plays goes before what stands still, a film before a song
        let films = self.wins.iter().rev().filter_map(|w| if let Inside::App(a) = &w.inside { a.media() } else { None });
        let mut all: Vec<Media> = films.chain(of_deck).chain(other).collect();
        let n = all.iter().position(|m| m.plays).unwrap_or(0);
        (n < all.len()).then(|| all.swap_remove(n))
    }
    /// The film that `media` speaks of.
    fn screening(&mut self, plays: bool) -> Option<&mut Box<dyn crate::apps::App>> {
        self.wins.iter_mut().rev().find_map(|w| match &mut w.inside {
            Inside::App(a) if a.media().is_some_and(|m| m.plays == plays) => Some(a),
            _ => None,
        })
    }
    pub fn media_do(&mut self, what: &str) {
        (self.under, self.dirty) = (None, true);
        match self.media() {
            Some(m) if m.app == "film" => {
                if let Some(f) = self.screening(m.plays) {
                    f.steer(what, 0.);
                }
            }
            Some(m) if m.app == "@spotify" => self.spot.borrow_mut().order(what),
            Some(m) => {
                let mut d = self.deck.borrow_mut();
                match what {
                    "next" => d.go(1),
                    "previous" => d.go(-1),
                    "play" if !m.plays => d.toggle(),
                    "pause" if m.plays => d.toggle(),
                    "toggle" => d.toggle(),
                    _ => {}
                }
            }
            None if what != "pause" => self.run_command("@music"),
            _ => {}
        }
    }
    pub fn drags(&self, id: u64, n: usize) -> bool {
        matches!(self.held, Some(Held::App(i, m)) if i == id && m == n)
    }
    fn app_drag(&mut self, id: u64, n: usize, p: (i32, i32), done: bool) {
        let Some(i) = self.index(id) else { return };
        let at = self.wins[i].mine(&self.geo, p);
        if let Inside::App(a) = &mut self.wins[i].inside {
            let r = a.drag(n, at, done);
            self.said(i, r);
        }
    }
    /// Whether this slider is in the hand.
    pub fn holds(&self, a: &Act) -> bool {
        matches!((&self.held, a), (Some(Held::Media(h)), Act::Media(w)) if h == w)
    }
    /// A slider in the settings goes to where the hand is.
    fn slide_to(&mut self, id: u64, r: usize, x: i32, w: i32, p: (i32, i32)) {
        let Some(Inside::Settings { tab, .. }) = self.index(id).map(|i| &self.wins[i].inside) else { return };
        let at = self.index(id).map_or(0, |i| self.wins[i].mine(&self.geo, p).0);
        let rows = settings::rows(*tab, &self.store);
        let Some(row) = rows.get(r) else { return };
        let settings::Kind::Choice(c) = &row.kind else { return };
        let t = ((at as f32 - x as f32) / w.max(1) as f32).clamp(0., 1.);
        let v = c[(t * (c.len() - 1) as f32).round() as usize].0.clone();
        if self.store.get(&row.path) != Some(&v) {
            self.store.set(&row.path, v);
            self.configured();
            cue(Cue::Tick);
            self.dirty = true;
        }
    }
    fn media_to(&mut self, what: u8, p: (i32, i32)) {
        let r = match what { 4 => self.slider.get(), 6 => self.cue_slider.get(), 7 => self.clear_slider.get(), _ => self.seeker.get() };
        let v = ((p.0 / self.geo.p - r.0) as f64 / r.2.max(1) as f64).clamp(0., 1.);
        (self.under, self.dirty) = (None, true);
        if what == 7 {
            let v = (v * 20.).round() as i64 * 5;
            if v != self.store.config.look().clear {
                let l = if self.store.config.paper() { "paper" } else { "night" };
                self.store.set(&format!("{l}.clear"), v.into());
                cue(Cue::Tick);
            }
        } else if what == 6 {
            // all the way down is off
            let v = (v * 20.).round() as i64 * 5;
            let was = if self.store.config.sound.cues { self.store.config.sound.cue_volume } else { 0 };
            if v != was {
                self.store.set("sound.cues", (v > 0).into());
                if v > 0 {
                    self.store.set("sound.cue_volume", v.into());
                }
                sound::cues(v as u32);
                cue(Cue::On);
            }
        } else if what == 4 {
            let v = (v * 20.).round() as i64 * 5;
            if v != self.store.config.sound.volume {
                self.store.set("sound.volume", v.into());
                sound::volume(v);
                cue(Cue::Tick);
            }
        } else if let Some(m) = self.media() {
            if m.app == "film" {
                // not at every step of the hand: each one starts the film anew
                if self.sought.elapsed().as_millis() > 180 {
                    self.sought = Instant::now();
                    if let Some(f) = self.screening(m.plays) {
                        f.steer("seek", (v * m.long).min(m.long - 1.).max(0.));
                    }
                }
            } else if m.app == "@spotify" {
                self.spot.borrow_mut().seek(v * m.long);
            } else {
                self.deck.borrow_mut().seek(v * m.long);
            }
        }
    }
    /// What the page on the other side shows.
    fn show_sound(&self) {
        if !self.store.config.sound.afar && sound::ears().0 == 0 {
            return;
        }
        let m = self.media();
        let colors = [GROUND, TEXT, TOP].map(|l| self.pal[l as usize]);
        sound::show(m.map_or(sound::Shown { colors, ..Default::default() }, |m| sound::Shown {
            title: m.title, by: m.by, plays: m.plays, cover: m.cover.and_then(|c| if c.starts_with("http") { crate::kit::fetched(&c) } else { Some(c.into()) }), colors,
        }));
    }
    /// The app with this command, as if one had clicked on it.
    fn run_command(&mut self, command: &str) {
        let id = self.store.config.apps.iter().find(|a| a.1.command == command && a.1.on).map(|a| a.0.clone());
        match id {
            Some(id) => self.run_app(&id),
            None => self.tell("Its app is not in the settings any more"),
        }
    }
    /// The weather, if somebody wants to see it.
    fn look_up(&mut self) {
        let c = &self.store.config.widgets;
        let seen = c.show && c.all().iter().any(|w| w.kind == "weather") || self.wins.iter().any(|w| w.icon == "partly");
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
        if self.tiled() && !matches!(self.held, Some(Held::Move { .. })) {
            self.tile();
        }
        self.wings_settle();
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
            "edge" => self.near || self.aside(),
            _ => self.aside(),
        }
    }
    fn aside(&self) -> bool {
        matches!(self.mode, Mode::Dock { .. } | Mode::Icon { .. }) || matches!(self.held, Some(Held::Icon { on: true, .. }))
    }
    pub fn tell(&mut self, t: impl Into<String>) {
        self.note = Some((t.into(), Instant::now()));
        cue(Cue::Note);
        self.dirty = true;
    }
    fn quiet(&mut self) {
        let at = self.ring_at.take();
        self.fade(at, 0, -14);
        (self.ring, self.dirty) = (None, true);
    }
    /// A reminder: it rings, shakes, and its icon hops.
    fn alarm(&mut self, t: String) {
        (self.ring, self.rings, self.dirty) = (Some((t, Instant::now())), 1, true);
        cue(Cue::Bell);
        self.say.push(7);
        if self.lively() {
            self.hops.push(("reminders".into(), Instant::now()));
        }
    }
    /// Which step of a film it is, for what the pointer is on, as long as somebody is there.
    pub fn film(&self, a: &Act) -> Option<i32> {
        let free = matches!(self.held, None | Some(Held::File(..))) && matches!(self.mode, Mode::Plain | Mode::Search { .. } | Mode::Gallery { .. });
        let on = self.over.as_ref() == Some(a) && self.store.config.windows.icons && self.lively() && free && self.hand.elapsed().as_secs() < 4;
        on.then(|| (self.over_since.elapsed().as_millis() / STEP) as i32)
    }
    /// The same for a window that moves by itself: only the one in front, and not for ever.
    pub fn plays(&self, id: u64) -> Option<i32> {
        let w = self.front().map(|i| &self.wins[i]).filter(|w| w.id == id)?;
        let on = match &w.inside {
            Inside::App(a) if a.dances() => return (self.lively() && matches!(self.mode, Mode::Plain)).then(|| (self.begun.elapsed().as_millis() / STEP) as i32),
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
            Act::Dock(_) | Act::Widget(_) | Act::Kind(_) | Act::Found(_) | Act::Bar(0) => true,
            _ => false,
        } && self.film(a).is_some());
        let turns = matches!(self.mode, Mode::Control { .. }) && self.lively() && self.media().is_some_and(|m| m.plays);
        over || turns || matches!(self.mode, Mode::Gallery { .. }) || self.ring.is_some() && self.lively() || self.front().is_some_and(|i| self.plays(self.wins[i].id).is_some())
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
        self.beat();
        self.tick_apps();
    }
    fn tick_apps(&mut self) {
        let mut said = vec![];
        for (i, w) in self.wins.iter_mut().enumerate() {
            if let Inside::App(a) = &mut w.inside {
                if a.tick() {
                    self.dirty |= !w.hidden && w.space == self.space;
                    if a.plays() {
                        self.soft = Some(Instant::now());
                    }
                    if let Some(n) = a.name() {
                        w.name = n;
                    }
                }
                if let Some(r) = a.news() {
                    said.push((i, r));
                }
            }
        }
        for (i, r) in said {
            self.said(i, Some(r));
        }
    }
    /// What plays on without a window, and what else came from beside.
    fn beat(&mut self) {
        let mut new = self.pics.news();
        new |= self.deck.borrow_mut().tick();
        new |= self.spot.borrow_mut().tick();
        if let Some(g) = crate::github::grown() {
            self.garden = Some(g);
            new = true;
        }
        let t = self.spot.borrow_mut().trouble.take();
        let done = self.spot.borrow_mut().done.take().map(String::from);
        if let Some(t) = t.or(done) {
            self.tell(t);
        }
        if new {
            (self.under, self.dirty) = (None, true);
            self.show_sound();
        }
    }
    fn said(&mut self, i: usize, r: apps::Reply) {
        (self.under, self.dirty) = (None, true);
        if let Inside::App(a) = &self.wins[i].inside {
            // pictures are called what they are
            if let Some(n) = a.name().filter(|_| self.wins[i].icon == "picture" || self.wins[i].icon == "books") {
                self.wins[i].name = n;
            }
        }
        match r {
            Some(Say::Tell(t)) if !t.is_empty() => self.tell(t),
            Some(Say::Set("sound.afar", _)) => self.sound_afar(),
            Some(Say::Set(k, v)) => self.set(k, v.into()),
            Some(Say::Web(to)) => self.visit(&to),
            Some(Say::Shell(name, c)) => self.open_shell(&name, "shell", &c),
            Some(Say::Do(f)) => f(self),
            Some(Say::Copy(t)) => {
                self.copy(&t);
                self.tell("Copied");
            }
            Some(Say::Menu) => {
                let (p, g) = (self.tap.1, self.geo);
                self.mode = Mode::File { row: true, at: 0, place: (p.0 / g.p, p.1 / g.p) };
            }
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
                || self.store.config.widgets.show && self.store.config.widgets.all().iter().any(|w| w.kind == "machine")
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
            self.show_sound();
            // something sounds, and there is nobody to hear it: say once how one would
            self.unheard = if sound::afar() && sound::loud() && sound::ears() == (0, false) { self.unheard.saturating_add(1) } else if self.unheard < 3 { 0 } else { self.unheard };
            if self.unheard == 3 {
                let k = self.combo("control");
                self.tell(format!("To hear this where you sit: {k}, Hear it here"));
            }
            let due = self.book.borrow_mut().due();
            due.into_iter().for_each(|t| self.alarm(t));
            self.look_up();
        }
        self.tick_apps();
        self.beat();
        self.dirty |= matches!(self.mode, Mode::Control { .. }) && self.media().is_some_and(|m| m.plays);
        let now = crate::machine::clock(&self.store.config.bar.clock);
        if now != self.clock {
            self.clock = now;
            self.dirty = true;
        }
        if self
            .note
            .as_ref()
            .is_some_and(|n| n.1.elapsed().as_secs() >= 4)
        {
            let at = self.note_at.take();
            self.fade(at, 14, 0);
            self.note = None;
            self.dirty = true;
        }
        // it rings four times, and lets itself be seen for two minutes
        if let Some(s) = self.ring.as_ref().map(|r| r.1.elapsed().as_secs()) {
            if self.rings < 4 && s >= self.rings as u64 * 6 {
                self.rings += 1;
                cue(Cue::Bell);
            }
            if s >= 120 {
                self.quiet();
            }
        }
    }
    pub fn clock(&self) -> &(String, String) {
        &self.clock
    }

    pub fn heard(&mut self, id: u64, b: Option<Vec<u8>>) {
        let Some(i) = self.wins.iter().position(|w| w.id == id) else {
            return;
        };
        let Some(b) = b else {
            if let Inside::Shell(t) = &mut self.wins[i].inside {
                if t.failed(&self.colors) {
                    self.dirty = true;
                    return cue(Cue::Wrong);
                }
            }
            return self.close(id);
        };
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
        let mut v = vec![];
        for w in wins {
            if let Inside::Web(p) = &mut w.inside {
                v.push((w.id, &mut **p));
                v.extend(w.rack.iter_mut().flat_map(|k| k.awake()).map(|p| (w.id, p)));
            }
        }
        v
    }
    pub fn heard_web(&mut self, e: Ev) {
        if let Ev::Json(v) = &e {
            match v["method"].as_str() {
                Some("Desk.again") => return self.web_again(),
                Some("Desk.done") => {
                    if let Some(id) = self.signing {
                        self.close(id);
                    }
                    return;
                }
                _ => {}
            }
        }
        if matches!(e, Ev::Gone) {
            if self.browser.take().is_some() {
                self.listen(false);
                let all: Vec<u64> = Self::pages(&mut self.wins).iter().map(|p| p.1.key).collect();
                if !all.is_empty() {
                    self.tell("The browser has ended");
                }
                all.into_iter().for_each(|w| self.close(w));
            }
            return;
        }
        let Some(b) = &mut self.browser else { return };
        let film = matches!(e, Ev::Frame { .. });
        if film {
            if self.painted.elapsed().as_millis() < 160 {
                self.soft = Some(Instant::now());
            }
            self.painted = Instant::now();
        }
        for w in b.heard(e, Self::pages(&mut self.wins)) {
            match w {
                web::Wish::Draw if film => self.paged = true,
                web::Wish::Draw => self.dirty = true,
                web::Wish::Name(id, t) => {
                    if let Some(i) = self.index(id) {
                        let (chat, was) = (self.wins[i].icon == "chat", self.badge("chat").unwrap_or(0));
                        self.wins[i].name = if t.is_empty() { if chat { "WhatsApp" } else if matches!(&self.wins[i].inside, Inside::Web(p) if p.app) { "Program" } else { "Web" }.into() } else { t };
                        if chat && self.badge("chat").unwrap_or(0) > was {
                            self.tell("A new message on WhatsApp");
                            cue(Cue::Bell);
                            if self.lively() {
                                self.hops.push(("chat".into(), Instant::now()));
                            }
                        }
                        self.learn(i);
                    }
                }
                web::Wish::Copy(t) => {
                    if !t.is_empty() {
                        self.copy(&t);
                        self.tell("Copied");
                    }
                }
                web::Wish::Tell(t) => self.tell(t),
                web::Wish::Open(w, url) => match self.index(w) {
                    Some(i) if self.wins[i].rack.is_some() && self.store.config.web.popups == "tab" => self.tab_new(i, &url, true),
                    Some(i) if !matches!(&self.wins[i].inside, Inside::Web(p) if p.app) => {
                        if let (Inside::Web(p), Some(b)) = (&mut self.wins[i].inside, &mut self.browser) {
                            b.go(p, &url);
                        }
                    }
                    _ => self.visit(&url),
                },
                web::Wish::Did(_, t) => match t.as_str() {
                    "press" => cue(Cue::Press),
                    "on" => cue(Cue::On),
                    "off" => cue(Cue::Off),
                    "show" => cue(Cue::Pop),
                    "key" => cue(Cue::Tick),
                    "send" | "sent" => cue(Cue::Sent),
                    "came" => cue(Cue::Came),
                    "copy" => cue(Cue::Copy),
                    _ => {}
                },
            }
        }
        self.who_asks();
    }
    /// Google asks who one is, and would refuse the answer here: the window for that opens by itself. Not again for a
    /// while, so that whoever closes it without an answer is left alone.
    fn who_asks(&mut self) {
        if self.signing.is_some() || self.asked_who.is_some_and(|t| t.elapsed().as_secs() < 90) || !self.geo.pixels {
            return;
        }
        let mut to = None;
        for (_, p) in Self::pages(&mut self.wins) {
            if let Some((ask, back)) = (!p.plain && !p.back).then(|| web::asks_who(&p.url)).flatten() {
                p.url = back;
                to = Some(ask);
            }
        }
        if let Some(u) = to {
            self.asked_who = Some(Instant::now());
            self.sign_in(&u);
        }
    }
    /// What the browser plays is fetched from where it plays to.
    fn listen(&self, on: bool) {
        std::thread::spawn(move || sound::hear(sound::BROWSER, on));
    }
    /// What a browser says is heard only as long as it is the one in use: the last words of an old one close nothing.
    fn web_ear(&mut self) -> impl Fn(Ev) -> bool + Send + Sync + 'static {
        use std::sync::atomic::Ordering::SeqCst;
        let (tx, turn) = (self.tx.clone(), self.web_turn.clone());
        let mine = turn.fetch_add(1, SeqCst) + 1;
        move |e| turn.load(SeqCst) == mine && tx.send(Msg::Web(e)).is_ok()
    }
    fn start_web(&mut self) -> bool {
        let c = self.store.config.web.clone();
        let Some(program) = web::program(&c) else { return false };
        let ear = self.web_ear();
        let dark = (c.look != "own").then(|| !self.store.config.paper());
        let (g, zoom) = (self.geo, c.zoom.clamp(25, 400) as f32 / 100.);
        match Browser::start(&program, &c, dark, (g.cols * g.cw, g.rows * g.ch), g.ch as f32 / 16. * zoom, ear) {
            Ok(b) => {
                self.browser = Some(b);
                self.listen(c.sound);
                true
            }
            Err(e) => {
                self.tell(e);
                false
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
        let _ = program;
        if let Some(id) = self.signing {
            self.raise(id);
            return self.tell("Close the sign-in window first");
        }
        if self.browser.is_none() && !self.start_web() {
            return;
        }
        let (_, _, w, h) = self.area();
        let (to, size, app) = (to.to_string(), (w * 3 / 4, h * 9 / 10), icon != "web");
        let (n, first) = (self.wins.len(), to.clone());
        self.add(a, icon, size, |d, _, _| {
            let mut p = Page::new(to);
            p.app = app;
            if let Some(b) = &mut d.browser {
                b.open(p.key);
            }
            Ok(Inside::Web(Box::new(p)))
        });
        if self.wins.len() > n && !app {
            let mut k = Rack::new(&first);
            k.fit(&self.store.config.web);
            if let Some(w) = self.wins.last_mut() {
                w.rack = Some(Box::new(k));
            }
        }
    }
    /// A page from somewhere else: in a tab where there is a web window, else in a new one.
    fn visit(&mut self, url: &str) {
        match self.wins.iter().position(|w| w.rack.is_some() && w.space == self.space) {
            Some(i) => {
                let id = self.wins[i].id;
                self.tab_new(i, url, true);
                self.raise(id);
            }
            None => self.open_web("Web", "web", url),
        }
    }
    /// The browser, with the tabs of last time.
    fn open_browser(&mut self, a: &str, icon: &str) {
        let c = self.store.config.web.clone();
        if !self.geo.pixels || self.wins.iter().any(|w| w.rack.as_ref().is_some_and(|k| k.keeps)) {
            return self.open_web(a, icon, &c.start);
        }
        let mut k = Rack::kept(&c.start, c.restore);
        let (n, to) = (self.wins.len(), k.all[k.at].url.clone());
        self.open_web(a, icon, &to);
        if self.wins.len() > n {
            k.fit(&c);
            if let Some(w) = self.wins.last_mut().filter(|w| w.rack.is_some()) {
                w.rack = Some(Box::new(k));
            }
        }
    }
    /// What its page is called and where it is goes to its tab, and to those one was on.
    fn learn(&mut self, i: usize) {
        let w = &mut self.wins[i];
        let (Inside::Web(p), Some(k)) = (&w.inside, &mut w.rack) else { return };
        if !k.learn(p) {
            return;
        }
        k.save();
        if self.store.config.web.remember && p.url.starts_with("http") && !p.title.is_empty() && p.title != "Web" {
            let (url, title) = (p.url.clone(), p.title.clone());
            self.visited.retain(|v| v.0 != url);
            self.visited.push((url, title));
            let over = self.visited.len().saturating_sub(400);
            self.visited.drain(..over);
            crate::kit::keep(&files::home_data().join("visited.json"), serde_json::json!(self.visited).to_string().as_bytes());
        }
    }
    /// Another tab comes to the front, and wakes up if it slept.
    fn tab_to(&mut self, i: usize, n: usize) {
        self.learn(i);
        let w = &mut self.wins[i];
        let (Inside::Web(p), Some(k), Some(b)) = (&mut w.inside, &mut w.rack, &mut self.browser) else { return };
        k.peek &= self.store.config.web.tabs == "hover";
        if n >= k.all.len() || n == k.at {
            return;
        }
        cue(Cue::Slide);
        let t = &mut k.all[n];
        let mut new = t.page.take().unwrap_or_else(|| {
            let mut p = Page::new(t.url.clone());
            if !t.title.is_empty() {
                p.title = t.title.clone();
            }
            b.open(p.key);
            Box::new(p)
        });
        new.back = false;
        if t.kind < 2 {
            k.space = t.space;
        }
        let mut old = std::mem::replace(p, new);
        old.typing = None;
        b.rest(&mut old);
        let was = &mut k.all[k.at];
        (was.page, was.used) = (Some(old), Instant::now());
        (k.at, k.pick) = (n, None);
        let name = k.all[n].called();
        k.save();
        self.wins[i].name = name;
        self.dirty = true;
    }
    fn tab_new(&mut self, i: usize, url: &str, front: bool) {
        let beside = self.store.config.web.beside;
        let Some(k) = &mut self.wins[i].rack else { return };
        let n = k.insert(crate::tabs::Tab::new(url, "", 0, k.space), beside);
        if front {
            self.tab_to(i, n);
        } else {
            cue(Cue::Pop);
            self.dirty = true;
        }
    }
    fn tab_close(&mut self, i: usize, n: usize) {
        let sleeps = self.store.config.web.pinned == "sleep";
        let Some(k) = &mut self.wins[i].rack else { return };
        if n >= k.all.len() {
            return;
        }
        let only = k.all[n].kind > 0 && sleeps;
        // the next to come: the neighbour, if it may be seen here
        let next = Some(k.beside(1)).filter(|m| *m != n && *m > n).or(Some(k.beside(-1)).filter(|m| *m != n)).or((0..k.all.len()).find(|m| *m != n));
        if n == k.at {
            let id = self.wins[i].id;
            let Some(next) = next else { return self.close(id) };
            self.tab_to(i, next);
        }
        cue(Cue::Paper);
        let Some(k) = &mut self.wins[i].rack else { return };
        if let (Some(p), Some(b)) = (k.all[n].page.take(), &mut self.browser) {
            b.close(&p);
        }
        if !only {
            let t = k.remove(n);
            if !t.url.is_empty() {
                k.gone.push((t.url, t.title));
            }
        }
        k.save();
        self.dirty = true;
    }
    /// Another space: its last tab, or a new one in it.
    fn tab_space(&mut self, i: usize, n: usize) {
        let start = self.store.config.web.start.clone();
        let Some(k) = &mut self.wins[i].rack else { return };
        if n >= k.spaces.len() {
            return;
        }
        k.space = n;
        cue(Cue::Slide);
        self.dirty = true;
        if k.all[k.at].kind == 2 || k.all[k.at].space == n {
            return;
        }
        let to = (0..k.all.len()).filter(|t| k.all[*t].space == n && k.all[*t].kind < 2).max_by_key(|t| k.all[*t].used);
        match to {
            Some(t) => self.tab_to(i, t),
            None => self.tab_new(i, &start, true),
        }
    }
    pub fn leafs(&self, id: u64, n: usize) -> bool {
        matches!(self.held, Some(Held::Leaf { id: i, n: m, on: true, .. }) if i == id && m == n)
    }
    /// A press on something in the bar with the tabs.
    fn leaf(&mut self, i: usize, n: usize, b: u32, p: (i32, i32)) {
        use crate::tabs::*;
        let g = self.geo;
        let id = self.wins[i].id;
        let twice = self.leaf_tap.0 == (id, n) && self.leaf_tap.1.elapsed().as_millis() < 400;
        self.leaf_tap = ((id, n), Instant::now());
        let Some(k) = &mut self.wins[i].rack else { return };
        k.naming = None;
        if b & 3 == 2 && (n < NEW || (SPACE..MORE - 1).contains(&n)) {
            k.aim = Some(n);
            self.mode = Mode::File { row: true, at: 0, place: (p.0 / g.p, p.1 / g.p) };
            return;
        }
        match n {
            _ if n < NEW && b & 3 == 1 => self.tab_close(i, n),
            _ if n < NEW && twice => k.naming = Some((n, k.all.get(n).map(|t| t.called()).unwrap_or_default())),
            _ if n < NEW => {
                self.held = Some(Held::Leaf { id, n, from: p, on: false });
                self.tab_to(i, n);
            }
            NEW => self.tab_new(i, "", true),
            MORE => {
                let name = ["Work", "Learn", "Play", "Read", "Shop", "Music", "Travel", "Other"].iter().find(|n| !k.spaces.iter().any(|s| s == *n)).unwrap_or(&"More");
                k.spaces.push(name.to_string());
                let n = k.spaces.len() - 1;
                self.tab_space(i, n);
                if let Some(k) = &mut self.wins[i].rack {
                    k.naming = Some((SPACE + n, String::new()));
                }
            }
            SIDE => self.tab_bar(),
            _ if n >= HIT => self.tab_hit(i, n - HIT),
            _ if (SPACE..MORE - 1).contains(&n) => self.tab_space(i, n - SPACE),
            _ if (CLOSE..SPACE).contains(&n) => self.tab_close(i, n - CLOSE),
            _ => {}
        }
        self.dirty = true;
    }
    /// The bar: beside the page, or only when the hand comes.
    fn tab_bar(&mut self) {
        let to = if self.store.config.web.tabs == "side" { "hover" } else { "side" };
        cue(if to == "side" { Cue::On } else { Cue::Off });
        self.set("web.tabs", to.into());
        self.tell(if to == "side" { "Tabs stand beside the page" } else { "Tabs come when the hand is at the edge" });
    }
    /// What was offered under the address is taken.
    fn tab_hit(&mut self, i: usize, n: usize) {
        let w = &mut self.wins[i];
        let (Inside::Web(p), Some(k), Some(b)) = (&mut w.inside, &mut w.rack, &mut self.browser) else { return };
        let Some(h) = k.hits(p.typing.as_deref().unwrap_or(""), &self.visited).into_iter().nth(n) else { return };
        k.pick = None;
        p.typing = None;
        match h.tab {
            Some(t) => {
                let (from, empty) = (k.at, p.url.is_empty());
                self.tab_to(i, t);
                if empty {
                    self.tab_close(i, from);
                }
            }
            None => b.go(p, &h.url),
        }
        self.dirty = true;
    }
    /// Carried over another one, a tab takes its place.
    fn leaf_drag(&mut self, p: (i32, i32)) {
        let g = self.geo;
        let Some(Held::Leaf { id, n, from, on }) = &mut self.held else { return };
        *on |= (p.0 - from.0).abs() + (p.1 - from.1).abs() > g.ch / 2;
        if !*on {
            return;
        }
        let (id, n) = (*id, *n);
        let at = (p.0 / g.p, p.1 / g.p);
        let to = self.hits.iter().rev().find_map(|h| match h.act {
            Act::Leaf(i, m) if i == id && m < crate::tabs::NEW && at.0 >= h.r.0 && at.0 < h.r.0 + h.r.2 && at.1 >= h.r.1 && at.1 < h.r.1 + h.r.3 => Some(m),
            _ => None,
        });
        self.dirty = true;
        let (Some(to), Some(i)) = (to.filter(|t| *t != n), self.index(id)) else { return };
        // not again until what moved there is there
        if self.leaf_tap.1.elapsed().as_millis() < 170 {
            return;
        }
        self.leaf_tap.1 = Instant::now();
        if let Some(k) = &mut self.wins[i].rack {
            k.carry(n, to);
            cue(Cue::Tick);
        }
        if let Some(Held::Leaf { n, .. }) = &mut self.held {
            *n = to;
        }
    }
    fn tab_menu(k: &Rack, n: usize) -> Vec<Item> {
        let mut v = vec![];
        let mut add = |name: &str, line: &str, what: &'static str| v.push(Item { name: name.into(), line: line.into(), icon: String::new(), what: Do::Web(what) });
        if n >= crate::tabs::SPACE {
            add("Rename", "", "tab-name");
            if k.spaces.len() > 1 {
                add("Remove this space", "its tabs go to the first", "tab-space-away");
            }
            return v;
        }
        let Some(t) = k.all.get(n) else { return v };
        add("Close", "Ctrl+W", "tab-close");
        add(if t.kind == 1 { "No longer pinned" } else { "Pin" }, "Ctrl+D", "tab-pin");
        add(if t.kind == 2 { "No longer on top" } else { "Always there, on top" }, "", "tab-top");
        add("Rename", "click twice", "tab-name");
        add("Beside this, in a window", "", "tab-split");
        add("One more of it", "", "tab-twice");
        if t.page.is_some() {
            add("Let it sleep", "", "tab-sleep");
        }
        if k.spaces.len() > 1 && t.kind < 2 {
            add("To the next space", "", "tab-space");
        }
        add("Copy its address", "", "tab-copy");
        add("Close the others here", "", "tab-others");
        if !k.gone.is_empty() {
            add("Bring the last one back", "Ctrl+Shift+T", "tab-back");
        }
        v
    }
    /// What is done with a tab: the one whose menu is open, or the one in front.
    fn tab_do(&mut self, i: usize, what: &str) {
        let Some(k) = &mut self.wins[i].rack else { return };
        let n = k.aim.take().unwrap_or(k.at);
        self.dirty = true;
        if n >= crate::tabs::SPACE {
            let s = n - crate::tabs::SPACE;
            if what == "tab-name" {
                k.naming = Some((n, k.spaces.get(s).cloned().unwrap_or_default()));
                return self.tab_space(i, s);
            }
            if k.spaces.len() > 1 && s < k.spaces.len() {
                k.spaces.remove(s);
                for t in &mut k.all {
                    t.space = if t.space == s { 0 } else { t.space - (t.space > s) as usize };
                }
                k.space = k.all[k.at].space;
                cue(Cue::Paper);
                k.save();
            }
            return;
        }
        if n >= k.all.len() {
            return;
        }
        let (url, kind) = (k.all[n].url.clone(), k.all[n].kind);
        match what {
            "tab-close" => self.tab_close(i, n),
            "tab-pin" | "tab-top" => {
                let to = if what == "tab-pin" { 1 } else { 2 };
                k.all[n].kind = if kind == to { 0 } else { to };
                k.all[n].space = k.space;
                cue(if kind == to { Cue::Off } else { Cue::On });
                k.save();
            }
            "tab-name" => k.naming = Some((n, k.all[n].called())),
            "tab-twice" => self.tab_new(i, &url, true),
            "tab-sleep" => {
                if let (Some(p), Some(b)) = (k.all[n].page.take(), &mut self.browser) {
                    b.close(&p);
                }
                cue(Cue::Off);
            }
            "tab-space" => {
                let to = (k.all[n].space + 1) % k.spaces.len();
                k.all[n].space = to;
                cue(Cue::Slide);
                if n == k.at {
                    k.space = to;
                }
                k.save();
            }
            "tab-copy" => {
                self.copy(&url);
                cue(Cue::Copy);
                self.tell("Copied");
            }
            "tab-others" => {
                let keep = k.all[n].url.clone();
                if n != k.at {
                    self.tab_to(i, n);
                }
                let Some(k) = &self.wins[i].rack else { return };
                let (at, s) = (k.at, k.all[k.at].space);
                let all: Vec<usize> = (0..k.all.len()).filter(|m| *m != at && k.all[*m].kind == 0 && k.all[*m].space == s).collect();
                for m in all.into_iter().rev() {
                    self.tab_close(i, m);
                }
                let _ = keep;
            }
            "tab-back" => {
                if let Some((url, _)) = k.gone.pop() {
                    self.tab_new(i, &url, true);
                }
            }
            "tab-split" => {
                if k.all.len() > 1 {
                    self.tab_close(i, n);
                }
                self.open_web("Web", "web", &url);
                if !self.tiled() {
                    self.side_by_side();
                }
            }
            _ => {}
        }
    }
    /// Keys for the tabs; true if it was one.
    fn tab_key(&mut self, i: usize, code: Code, mods: u8) -> bool {
        let w = &mut self.wins[i];
        let (Inside::Web(p), Some(k)) = (&mut w.inside, &mut w.rack) else { return false };
        self.dirty = true;
        if let Some((n, t)) = &mut k.naming {
            match code {
                Code::Esc => k.naming = None,
                Code::Enter | Code::Tab => {
                    let (n, t) = (*n, t.trim().to_string());
                    k.naming = None;
                    if !t.is_empty() {
                        if n >= crate::tabs::SPACE {
                            if let Some(s) = k.spaces.get_mut(n - crate::tabs::SPACE) {
                                *s = t;
                            }
                        } else if let Some(x) = k.all.get_mut(n) {
                            (x.title, x.named) = (t, true);
                        }
                        cue(Cue::On);
                        k.save();
                    }
                }
                Code::Back => _ = t.pop(),
                Code::Char('u') if mods & keys::CTRL != 0 => t.clear(),
                Code::Char(c) if mods & !keys::SHIFT == 0 && t.chars().count() < 40 => t.push(c),
                _ => {}
            }
            return true;
        }
        if let Some(t) = &p.typing {
            let most = k.hits(t, &self.visited).len();
            match code {
                Code::Down | Code::Up if most > 0 => {
                    let down = code == Code::Down;
                    k.pick = match k.pick {
                        None => Some(if down { 0 } else { most - 1 }),
                        Some(n) if down => (n + 1 < most).then_some(n + 1),
                        Some(n) => n.checked_sub(1),
                    };
                    cue(Cue::Tick);
                    return true;
                }
                Code::Enter => {
                    if let Some(n) = k.pick {
                        self.tab_hit(i, n);
                        return true;
                    }
                }
                Code::Esc if p.url.is_empty() && k.all.len() > 1 => {
                    let n = k.at;
                    self.tab_close(i, n);
                    return true;
                }
                _ => k.pick = None,
            }
        }
        if mods & (keys::CTRL | keys::CMD) == 0 {
            return false;
        }
        let shift = mods & keys::SHIFT != 0;
        k.aim = None;
        match code {
            Code::Char('t' | 'T') if shift => self.tab_do(i, "tab-back"),
            Code::Char('T') => self.tab_do(i, "tab-back"),
            Code::Char('t') => self.tab_new(i, "", true),
            Code::Char('w') => self.tab_do(i, "tab-close"),
            Code::Char('d') => self.tab_do(i, "tab-pin"),
            Code::Char('b') => self.tab_bar(),
            Code::Char('e') => {
                let n = (k.space + 1) % k.spaces.len();
                self.tab_space(i, n);
            }
            Code::Tab | Code::PageDown | Code::PageUp => {
                let back = code == Code::PageUp || code == Code::Tab && shift;
                let to = k.beside(if back { -1 } else { 1 });
                if code != Code::Tab && shift {
                    let at = k.at;
                    k.carry(at, to);
                    cue(Cue::Tick);
                    k.save();
                } else {
                    self.tab_to(i, to);
                }
            }
            Code::Char(c @ '1'..='9') => {
                let v = k.shown();
                let n = c as usize - '1' as usize;
                if let Some(t) = if c == '9' { v.last() } else { v.get(n) }.copied() {
                    self.tab_to(i, t);
                }
            }
            _ => return false,
        }
        true
    }
    /// The bar looks out while the hand is at the edge, and what nobody looked at for long goes to sleep.
    fn tab_hand(&mut self, p: (i32, i32)) {
        let c = &self.store.config.web;
        if c.tabs != "hover" {
            return;
        }
        let (g, wide) = (self.geo, c.tabs_wide.clamp(60, 200) as i32);
        let at = (p.0 / g.p, p.1 / g.p);
        let Some(i) = self.front() else { return };
        let w = &self.wins[i];
        let r = crate::draw::pane(w, &g, self.focus == Some(w.id));
        let Some(k) = &mut self.wins[i].rack else { return };
        let inside = at.1 >= r.1 && at.1 < r.1 + r.3;
        let far = if k.right { r.0 + r.2 - at.0 } else { at.0 - r.0 };
        let on = inside && far >= -3 && far < if k.peek { wide + 8 } else { 5 };
        if on != k.peek {
            k.peek = on;
            self.dirty = true;
        }
    }
    fn tabs_sleep(&mut self) {
        let m = self.store.config.web.sleep.max(0) as u64;
        let Some(b) = self.browser.as_mut().filter(|_| m > 0) else { return };
        for t in self.wins.iter_mut().filter_map(|w| w.rack.as_mut()).flat_map(|k| k.all.iter_mut()) {
            if t.used.elapsed().as_secs() > m * 60 && t.page.as_ref().is_some_and(|p| !p.sings) {
                if let Some(p) = t.page.take() {
                    b.close(&p);
                    self.dirty = true;
                }
            }
        }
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
        if music::is_music(&p) {
            // it, and after it what else lies there
            let all: Vec<_> = f.all.iter().map(|e| f.dir.join(&e.name)).filter(|p| music::is_music(p)).collect();
            let at = all.iter().position(|q| *q == p).unwrap_or(0);
            let songs = all.iter().map(|p| music::Song::plain(p)).collect();
            let r = self.deck.borrow_mut().play(songs, at);
            self.run_command("@music");
            if let Some(Say::Tell(t)) = r {
                self.tell(t);
            }
            return;
        }
        if crate::books::is_book(&p) {
            return self.read_book(&p);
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
            return self.visit(&format!("file://{url}"));
        }
        if matches!(icon, "picture" | "music") {
            return self.tell("There is nothing here that opens it");
        }
        self.edit(&p);
    }
    /// A book from anywhere: the shelf comes, and it is opened on it.
    fn read_book(&mut self, p: &std::path::Path) {
        self.run_command("@books");
        if let Some(Inside::App(a)) = self.wins.iter_mut().find(|w| w.icon == "books").map(|w| &mut w.inside) {
            a.take(p);
        }
        self.dirty = true;
    }
    /// An ordinary Firefox with the same profile, which nobody steers, for signing in where a steered one is refused.
    /// The pages wait meanwhile and come back when its window is closed.
    fn sign_in(&mut self, url: &str) {
        let c = self.store.config.web.clone();
        let Some(program) = web::program(&c).filter(|p| crate::fox::is(p)) else { return self.tell("This needs Firefox") };
        if self.signing.is_some() {
            return;
        }
        let url = if url.is_empty() || url.starts_with("about:") { "https://accounts.google.com".into() } else { url.to_string() };
        // those that are open are as if they had just been asked for
        for k in self.wins.iter_mut().filter_map(|w| w.rack.as_mut()) {
            k.all.iter_mut().for_each(|t| t.page = None);
        }
        for (_, p) in Self::pages(&mut self.wins) {
            let (app, to) = (p.app, if p.url.is_empty() { p.first.clone() } else { p.url.clone() });
            *p = Page::new(to);
            p.app = app;
        }
        self.browser = None;
        let ear = self.web_ear();
        let g = self.geo;
        let scale = g.ch as f32 / 16. * c.zoom.clamp(25, 400) as f32 / 100.;
        self.browser = Some(Browser::plain(&program, &url, (g.cols * g.cw, g.rows * g.ch), scale, ear));
        self.listen(c.sound);
        let (_, _, w, h) = self.area();
        self.add("Sign in", "web", (w * 9 / 10, h * 19 / 20), |d, _, _| {
            let mut p = Page::new(url);
            if let Some(b) = &mut d.browser {
                b.open(p.key);
            }
            p.plain = true;
            Ok(Inside::Web(Box::new(p)))
        });
        self.signing = self.wins.last().map(|w| w.id);
        self.tell(if cfg!(target_os = "macos") { "Sign in in the Firefox window, then close this one" } else { "Sign in, then close this window" });
    }
    /// It is done: the pages come back, and know who one is.
    fn signed(&mut self) {
        self.signing = None;
        self.asked_who = self.asked_who.map(|_| Instant::now());
        self.browser = None;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            // two never share a profile
            web::ended();
            let _ = tx.send(Msg::Web(Ev::Json(serde_json::json!({"method": "Desk.again"}))));
        });
    }
    fn web_again(&mut self) {
        if self.signing.is_some() || self.browser.is_some() {
            return;
        }
        let ids: Vec<u64> = Self::pages(&mut self.wins).iter().map(|p| p.0).collect();
        if ids.is_empty() || !self.start_web() {
            return;
        }
        for id in ids {
            if let Some(b) = &mut self.browser {
                b.open(id);
            }
        }
        self.dirty = true;
    }
    /// The newest window becomes a small one in the middle, over all others.
    fn peek(&mut self) {
        let (x, y, w, h) = self.area();
        let Some(i) = self.wins.len().checked_sub(1) else { return };
        self.wins[i].loose = true;
        self.wins[i].rack = None;
        self.put(i, (x + w / 8, y + h / 10, w * 3 / 4, h * 4 / 5));
    }
    /// What can be done on a page.
    fn web_menu(p: &Page) -> Vec<Item> {
        let mut v = vec![];
        let mut add = |name: &str, line: &str, what: &'static str| v.push(Item { name: name.into(), line: line.into(), icon: String::new(), what: Do::Web(what) });
        if !p.aim.is_empty() {
            add("Copy link", &web::short(&p.aim, 22), "link");
            if !p.app && !p.plain {
                add("Open in a new tab", "", "tab");
                add("Look at it here", "a small window over this", "peek");
            }
            add("Open in a new window", "", "window");
        }
        add("Copy what is chosen", "Ctrl+C", "chosen");
        if !p.app {
            add("Copy this page's address", "Ctrl+Shift+C", "address");
            add("Back", "Alt+Left", "back");
            add("Forward", "Alt+Right", "next");
        }
        add("Load again", "Ctrl+R", "again");
        if !p.plain {
            add("Sign in here", "if it is refused", "sign");
        }
        v
    }
    fn web_do(&mut self, what: &str) {
        let Some(i) = self.front() else { return };
        if what.starts_with("tab-") {
            return self.tab_do(i, what);
        }
        let (Inside::Web(p), Some(b)) = (&mut self.wins[i].inside, &mut self.browser) else { return };
        let (aim, url) = (p.aim.clone(), p.url.clone());
        match what {
            "chosen" => b.copy(p),
            "back" => b.back(p, -1),
            "next" => b.back(p, 1),
            "again" => b.reload(p),
            "window" => self.open_web("Web", "web", &aim),
            "tab" => self.tab_new(i, &aim, false),
            "peek" => {
                self.open_web("Web", "web", &aim);
                self.peek();
            }

            "sign" => self.sign_in(&url),
            _ => {
                let t = if what == "link" { aim } else { url };
                self.copy(t.strip_prefix("mailto:").unwrap_or(&t));
                cue(Cue::Copy);
                self.tell("Copied");
            }
        }
    }
    /// What can be done with what is chosen in the folder in front, or in the folder itself.
    pub fn file_menu(&self, row: bool) -> Vec<Item> {
        if let Some((k, n)) = self.front().and_then(|i| self.wins[i].rack.as_ref()).and_then(|k| Some((k, k.aim?))) {
            return Self::tab_menu(k, n);
        }
        if let Some(Inside::Web(p)) = self.front().map(|i| &self.wins[i].inside) {
            return Self::web_menu(p);
        }
        if let Some((w, Inside::App(a))) = self.front().map(|i| (self.wins[i].id, &self.wins[i].inside)) {
            return a.menu().into_iter().map(|(name, line, n)| Item { name, line, icon: String::new(), what: Do::Other(w, n) }).collect();
        }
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
            add("Open in terminal", "Ctrl+T", "here");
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
            add("Open in terminal", if e.dir { "" } else { "Ctrl+T" }, if e.dir { "shell" } else { "here" });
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
            // the folder that is chosen, or the one that is seen
            "shell" | "here" => {
                let to = meant.first().filter(|_| what == "shell").cloned().unwrap_or(dir);
                let name = to.file_name().map_or("Shell".into(), |n| n.to_string_lossy().to_string());
                self.open_shell_in(&name, "shell", "", Some(to));
            }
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
        cue(if t.is_ok() { Cue::Paper } else { Cue::Wrong });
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
    /// How much waits behind an icon.
    pub fn badge(&self, icon: &str) -> Option<usize> {
        let n = match icon {
            "chat" => self.wins.iter().find(|w| w.icon == "chat").and_then(|w| w.name.strip_prefix('(')?.split(')').next()?.parse().ok()),
            "github" => crate::github::waiting(),
            _ => None,
        };
        n.filter(|n| *n > 0)
    }
    /// What is being carried: a picture of it, and how many.
    pub fn carried(&self) -> Option<(String, usize)> {
        if let Some(Held::Icon { app, on: true, .. }) = &self.held {
            return Some((self.store.config.apps.get(app)?.icon.clone(), 1));
        }
        let Some(Held::File(id, _, true)) = self.held else { return None };
        let Inside::Files(f) = &self.wins[self.index(id)?].inside else { return None };
        Some((f.all.get(f.at)?.icon.into(), f.picked.len().max(1)))
    }
    /// The app in the hand, which leaves its place in the dock open.
    pub fn taken(&self) -> Option<&str> {
        if let Some(Held::Icon { app, on: true, .. }) = &self.held { Some(app) } else { None }
    }
    /// The widget in the hand: its number, if it has one, what it is, and where.
    pub fn lifted(&self) -> Option<(Option<usize>, &Widget, (i32, i32))> {
        let Some(Held::Widget { n, w, grab, on: true, .. }) = &self.held else { return None };
        Some((*n, w, (self.pointer.0 / self.geo.p - grab.0, self.pointer.1 / self.geo.p - grab.1)))
    }
    /// Which place in the dock the hand is over, if it is over the dock.
    fn dock_spot(&self, p: (i32, i32), n: usize) -> Option<usize> {
        let (x, y) = (p.0 / self.geo.p, p.1 / self.geo.p);
        let (w, h) = self.geo.size();
        let near = match self.store.config.dock.place.as_str() {
            "left" => x < 60,
            "right" => x > w - 60,
            _ => y > h - 60,
        };
        let along = if self.store.config.dock.place == "bottom" { x } else { y };
        let step = self.dock_step(n + 1) as f32;
        let from = self.dock_middle() - (n + 1) as f32 * step / 2.;
        near.then(|| (((along as f32 - from) / step).floor().max(0.) as usize).min(n))
    }
    /// So many fields of the control center lie beside each other.
    pub fn across(&self) -> usize {
        let (w, h) = self.geo.size();
        if h < 400 && w > 340 { 3 } else { 2 }
    }
    pub fn dock_middle(&self) -> f32 {
        if self.store.config.dock.place == "bottom" {
            return self.geo.size().0 as f32 / 2.;
        }
        let bar = 2 * self.geo.ch / self.geo.p;
        (bar + (self.geo.size().1 - bar) / 2) as f32
    }
    /// So much room has each icon: less, when there are many.
    pub fn dock_step(&self, n: usize) -> i32 {
        let side = self.store.config.dock.place != "bottom";
        let (w, h) = self.geo.size();
        let room = if side { h - 2 * self.geo.ch / self.geo.p } else { w };
        let fits = (room - 20) / n.max(1) as i32;
        // made of characters, everything stands on their edges
        if self.geo.pixels || fits >= 42 { fits.clamp(25, 42) } else { (fits / 4 * 4).clamp(20, 40) }
    }
    /// Where the icons want to stand: from the middle of the dock.
    fn dock_spots(&self) -> Vec<(String, f32)> {
        let apps = self.dock_apps();
        let n = apps.len();
        let step = self.dock_step(n) as f32;
        let gap = if apps.last().is_some_and(|a| self.store.config.apps.get(a).is_some_and(|a| a.command == "@trash")) { 8. } else { 0. };
        let first = -(n as f32 * step + gap) / 2.;
        apps.into_iter().enumerate().map(|(i, a)| (a, first + i as f32 * step + if i + 1 == n { gap } else { 0. })).collect()
    }
    /// They move aside for the one that is carried over them.
    fn spread(&mut self) {
        let to = self.dock_spots();
        let keep = if self.lively() && !self.spots.is_empty() { (-self.spotted.elapsed().as_secs_f32().min(0.05) / 0.05).exp() } else { 0. };
        self.spotted = Instant::now();
        let old = std::mem::take(&mut self.spots);
        self.spots = to
            .into_iter()
            .map(|(a, x)| {
                let was = old.iter().find(|o| o.0 == a).map_or(x, |o| o.1);
                let now = x + (was - x) * keep;
                (a, if (now - x).abs() < 0.5 { x } else { now })
            })
            .collect();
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
        let editor = self.store.config.apps.get("c-editor").map_or("desk edit".into(), |a| a.command.clone());
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        let quoted = p.to_string_lossy().replace('\'', "'\\''");
        self.open_shell(&name, "editor", &format!("{editor} '{quoted}'"));
    }
    fn files_key(&mut self, i: usize, code: Code, mods: u8) {
        if matches!(code, Code::Up | Code::Down | Code::Left | Code::Right | Code::Home | Code::End) {
            cue(Cue::Tick);
        }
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
                't' => "here",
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
        if self.tab_key(i, code, mods) {
            return;
        }
        let search = self.store.config.web.search.clone();
        let (Inside::Web(p), Some(b)) = (&mut self.wins[i].inside, &mut self.browser) else { return };
        self.dirty = true;
        if matches!(code, Code::Char('c' | 'C')) && mods & (keys::CTRL | keys::CMD) != 0 && mods & keys::SHIFT != 0 {
            return self.web_do("address");
        }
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
        for w in &mut self.wins {
            if let Inside::Files(f) = &mut w.inside {
                self.dirty |= f.poll();
            }
        }
        if self.step.due() {
            let on = self.looping();
            // once more at the end, as it was
            if matches!(self.over, Some(Act::Dock(_))) && self.only_dock() {
                self.rim |= on || self.looped;
            } else {
                self.dirty |= on || self.looped;
            }
            self.looped = on;
        }
        if self.blink.due() {
            self.dirty |= self.loading();
            self.rim |= self.swell > 0. && self.swell_to() == 0.;
            if let Some(b) = &mut self.browser {
                for (_, p) in Self::pages(&mut self.wins).into_iter().filter(|p| !p.1.back) {
                    b.nudge(p);
                    self.dirty |= p.settle();
                }
            }
            self.tabs_sleep();
            self.wings_tick();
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
        let (x, y, w, h) = match d.place.as_str() {
            "left" => (n, 2, g.cols - n, g.rows - 2),
            "right" => (0, 2, g.cols - n, g.rows - 2),
            _ => (0, 2, g.cols, g.rows - 2 - n),
        };
        let on = self.wings.on[self.space.min(3)];
        if self.staged() && self.wins.iter().any(|v| !v.hidden && v.space == self.space && v.wing != on) {
            let room = (crate::wings::WIDE * g.p + g.cw - 1) / g.cw;
            return (if self.store.config.windows.stage_at == "right" { x } else { x + room }, y, w - room, h);
        }
        (x, y, w, h)
    }

    /// Puts a window somewhere, as large as it must be and never out of reach.
    fn put(&mut self, i: usize, (x, y, w, h): (i32, i32, i32, i32)) {
        let (cols, rows) = (self.geo.cols, self.geo.rows);
        let (g, w0) = (self.geo, &self.wins[i]);
        let (from, was, id) = (self.px(w0.place()), w0.place(), w0.id);
        let from = (from.0 + w0.off.0 / g.p, from.1 + w0.off.1 / g.p, from.2, from.3);
        let win = &mut self.wins[i];
        let (lw, lh) = win.least(&self.geo);
        let (lw, lh) = if self.store.config.windows.layout == "tiles" && !win.loose {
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

    /// The apps are others now.
    pub fn refreshed(&mut self) {
        self.configured();
    }
    /// An icon jumps for joy.
    pub fn hop(&mut self, icon: &str) {
        if self.lively() {
            self.hops.push((icon.into(), Instant::now()));
        }
    }
    pub fn close_all_of(&mut self, a: &crate::config::App) {
        let all: Vec<u64> = self.wins.iter().filter(|w| w.icon == a.icon).map(|w| w.id).collect();
        for id in all {
            self.close(id);
        }
    }
    pub fn staged(&self) -> bool {
        self.store.config.windows.stage && !self.tiled() && self.geo.pixels
    }
    /// Those that wait beside the stage, in groups, the last used one first; the last of each is on top.
    pub fn waiting(&self) -> Vec<(u64, Vec<usize>)> {
        let mut v: Vec<(u64, Vec<usize>)> = vec![];
        if !self.staged() {
            return v;
        }
        for (i, w) in self.wins.iter().enumerate().rev().filter(|(_, w)| !w.hidden && w.space == self.space && w.wing != self.wings.on[self.space.min(3)]) {
            match v.iter_mut().find(|g| g.0 == w.wing) {
                Some(g) => g.1.insert(0, i),
                None => v.push((w.wing, vec![i])),
            }
        }
        v.truncate(self.store.config.windows.stage_most.clamp(1, 12) as usize);
        v
    }
    /// Where the hand has one that is carried, in our pixels.
    pub fn wing_held(&self, group: u64) -> Option<(i32, i32)> {
        match self.held {
            Some(Held::Wing { group: g, on: true, .. }) if g == group => Some((self.pointer.0 / self.geo.p, self.pointer.1 / self.geo.p)),
            _ => None,
        }
    }
    /// A small picture of a window for the side.
    fn wing_look(&mut self, i: usize) {
        let s = crate::wings::shrink(&crate::draw::snap(self, i).0, self.geo.p);
        let id = self.wins[i].id;
        let new = self.wings.seen.get(&id).is_none_or(|o| o.0.dots != s.dots);
        self.wings.seen.insert(id, (s, Instant::now()));
        self.dirty |= new;
    }
    /// Another group comes into the middle, the one that is there goes to the side.
    fn enter(&mut self, group: u64) {
        let n = self.space.min(3);
        if self.wings.on[n] == group {
            return;
        }
        let all = self.waiting();
        let from = all.iter().position(|g| g.0 == group).map(|k| crate::wings::place(self, k, all.len()));
        let leave = self.here();
        for i in &leave {
            self.wing_look(*i);
        }
        let was = std::mem::replace(&mut self.wings.on[n], group);
        let all = self.waiting();
        if let Some(k) = all.iter().position(|g| g.0 == was) {
            let to = crate::wings::place(self, k, all.len());
            for i in leave {
                self.ghost(i, Go::Hide(to, false));
            }
        }
        let (ax, ay, aw, ah) = self.area();
        for i in self.here() {
            let (id, (x, y, w, h)) = (self.wins[i].id, self.wins[i].place());
            if let Some(r) = from {
                self.come(id, Way::Place, r);
            }
            if x < ax || x + w > ax + aw {
                let w = w.min(aw - 2);
                self.put(i, (ax + (aw - w) / 2, y.min(ay + (ah - h).max(0)), w, h));
            }
        }
        (self.focus, self.dirty) = (None, true);
    }
    /// The stage is never empty while something waits, and of what waits there is a picture.
    fn wings_settle(&mut self) {
        if !self.staged() {
            return;
        }
        if self.here().is_empty() {
            if let Some(g) = self.waiting().first().map(|g| g.0) {
                self.enter(g);
            }
        }
        let new: Vec<usize> = self.waiting().into_iter().flat_map(|g| g.1).filter(|i| !self.wings.seen.contains_key(&self.wins[*i].id)).collect();
        for i in new {
            self.wing_look(i);
        }
        let ids: Vec<u64> = self.wins.iter().map(|w| w.id).collect();
        self.wings.seen.retain(|i, _| ids.contains(i));
    }
    /// What waits goes on, and its picture with it: one after the other, now and then.
    fn wings_tick(&mut self) {
        let old = self.waiting().into_iter().flat_map(|g| g.1).filter(|i| matches!(self.wins[*i].inside, Inside::Shell(_) | Inside::App(_) | Inside::Machine));
        let old = old.max_by_key(|i| self.wings.seen.get(&self.wins[*i].id).map_or(99, |s| s.1.elapsed().as_secs()));
        if let Some(i) = old.filter(|i| self.wings.seen.get(&self.wins[*i].id).is_none_or(|s| s.1.elapsed().as_secs() >= 3)) {
            self.wing_look(i);
        }
    }
    fn at_side(&self, p: (i32, i32)) -> bool {
        let (x, w) = (p.0 / self.geo.p, self.canvas.w);
        if self.store.config.windows.stage_at == "right" { x > w - crate::wings::WIDE } else { x < crate::wings::WIDE }
    }
    pub fn here(&self) -> Vec<usize> {
        (0..self.wins.len())
            .filter(|i| !self.wins[*i].hidden && self.wins[*i].space == self.space && (!self.staged() || self.wins[*i].wing == self.wings.on[self.space.min(3)]))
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
                cue(Cue::Show);
                w.hidden = false;
                self.ghosts.retain(|g| matches!(g.go, Go::Fade(..)));
                self.come(w.id, Way::Show, self.icon_at(&w.icon));
            }
            self.to_space(w.space);
            let wing = w.wing;
            if self.focus.is_some_and(|f| f != w.id) {
                self.focus = None;
            }
            self.wins.push(w);
            if self.staged() {
                self.enter(wing);
            }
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
        let one = alone(&a.command);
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
        if id.starts_with("x-") || crate::store::WARES.iter().any(|w| w.id == id) {
            add("Remove from this desktop".into(), "", Do::Away(id.clone()));
        }
        if id == "d-web" {
            add("Web settings".into(), "", Do::Page(5, 0));
        } else if a.command == "@music" {
            add("Sound settings".into(), "", Do::Page(8, 0));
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
        if let Some(Held::Icon { app, on: true, to, .. }) = &self.held {
            v.retain(|a| a != app);
            if let Some(k) = to {
                v.insert((*k).min(v.len()), app.clone());
            }
        }
        let room = if side { self.canvas.h - 2 * self.geo.ch / self.geo.p } else { self.canvas.w };
        let fit = ((room - 20) / if self.canvas.plain() { 42 } else { 25 }).max(0) as usize;
        if fit > 1 && v.len() > fit {
            v.drain(fit - 1..v.len() - 1);
        }
        v
    }
    fn dock_all(&self) -> Vec<String> {
        let c = &self.store.config;
        let mut v: Vec<String> = c.apps.iter().filter(|(_, a)| a.dock && a.on).map(|(k, _)| k.clone()).collect();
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
        let floats = self.store.config.tiles.float.iter().any(|f| f == icon);
        let before = self.front().map(|i| self.wins[i].id);
        if self.tiled() && !floats {
            self.make_room();
        }
        let (ax, ay, aw, ah) = self.area();
        let how = self.store.config.windows.opens.clone();
        let (w, h) = (size.0.min(aw - 2), size.1.min(ah - 1));
        let n = self.here().len() as i32;
        let steps = ((ah - h - 1) / 2).max(1);
        let (mut x, mut y) = (ax + 2 + (n * 4) % (aw - w).max(1), ay + 1 + (n % steps) * 2);
        if how == "center" || floats {
            (x, y) = (ax + (aw - w) / 2, ay + (ah - h) / 2);
            // never quite over another one
            let taken = |x: i32, y: i32| !self.staged() && self.here().iter().any(|i| (self.wins[*i].x, self.wins[*i].y) == (x, y));
            while taken(x, y) && x + w + 2 < ax + aw && y + h + 1 < ay + ah {
                (x, y) = (x + 2, y + 1);
            }
        }
        self.ids += 1;
        let id = self.ids;
        match make(self, id, (w - 2, h - 3)) {
            Err(e) => self.tell(e),
            Ok(inside) => {
                cue(Cue::Open);
                let (name, icon) = (name.to_string(), icon.to_string());
                let icon_of = icon.clone();
                self.come(id, Way::Open, self.icon_at(&icon));
                if self.lively() {
                    self.hops.push((icon.clone(), Instant::now()));
                }
                let shell = matches!(inside, Inside::Shell(_));
                let lens = self.lenses.get(&icon_of).copied().unwrap_or(100);
                self.wins.push(Win {
                    lens,
                    at: Default::default(),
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
                    loose: self.store.config.tiles.float.contains(&icon_of),
                    space: self.space,
                    rack: None,
                    wing: id,
                    hidden: false,
                    before: None,
                    squeezed: None,
                    since: Instant::now(),
                });
                if self.staged() {
                    self.enter(id);
                }
                let i = self.wins.len() - 1;
                self.put(i, (x, y, w, h));
                self.focus = None;
                self.settle();
                if self.tiled() {
                    if let Some(b) = before.filter(|_| !floats && !self.store.config.tiles.front) {
                        self.raise(b);
                    }
                } else if shell && how == "side" {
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
                self.open_browser(&a.name, &a.icon);
            }
            "@whatsapp" => {
                if let Some(id) = self.wins.iter().find(|w| w.icon == a.icon).map(|w| w.id) {
                    return self.raise(id);
                }
                if !self.geo.pixels {
                    return self.tell("WhatsApp needs a terminal that shows pictures");
                }
                self.open_web(&a.name, &a.icon, "https://web.whatsapp.com/");
            }
            // a website that is a program here
            c if c.starts_with("https://") || c.starts_with("http://") => {
                if let Some(id) = self.wins.iter().find(|w| matches!(&w.inside, Inside::Web(p) if p.app && p.first == c)).map(|w| w.id) {
                    return self.raise(id);
                }
                if !self.geo.pixels {
                    return self.tell(format!("{} needs a terminal that shows pictures", a.name));
                }
                self.open_web(&a.name, if a.icon == "web" { "program" } else { &a.icon }, c);
            }
            // of these there is one
            c if alone(c) => {
                if let Some(id) = self.wins.iter().find(|w| w.icon == a.icon).map(|w| w.id) {
                    return self.raise(id);
                }
                let (size, inside): (_, Inside) = match a.command.as_str() {
                    "@machine" => ((270, 226), Inside::Machine),
                    "@notes" => ((380, 230), Inside::App(Box::new(Notes::new(apps::home().join("notes"))))),
                    "@calendar" => ((440, 244), Inside::App(Box::new(Calendar::new(self.book.clone())))),
                    "@reminders" => ((230, 230), Inside::App(Box::new(Reminders::new(self.book.clone())))),
                    "@music" => {
                        let c = &self.store.config.sound.folder;
                        let dir = c.strip_prefix("~/").map_or(PathBuf::from(c), |r| files::home().join(r));
                        ((420, 236), Inside::App(Box::new(Music::new(self.deck.clone(), dir, self.wake()))))
                    }
                    "@colors" => ((480, 276), Inside::App(Box::new(crate::colors::Colors::new()))),
                    "@tiling" => ((500, 318), Inside::App(Box::new(crate::tiles::Tiling::default()))),
                    "@claude" => ((470, 290), Inside::App(Box::new(crate::talk::Talk::new(crate::talk::Who::Claude, self.wake())))),
                    "@opencode" => ((470, 290), Inside::App(Box::new(crate::talk::Talk::new(crate::talk::Who::Open, self.wake())))),
                    "@books" => ((470, 290), Inside::App(Box::new(crate::books::Books::new(self.wake())))),
                    "@store" => ((440, 270), Inside::App(Box::new(crate::store::Shop::new()))),
                    "@github" => ((450, 260), Inside::App(Box::new(crate::github::GitHub::new(self.wake())))),
                    "@spotify" => ((450, 250), Inside::App(Box::new(crate::spotify::Spotify::new(self.spot.clone(), self.wake())))),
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
        self.open_shell_in(name, icon, command, None);
    }
    fn open_shell_in(&mut self, name: &str, icon: &str, command: &str, dir: Option<PathBuf>) {
        let size = (
            (self.geo.cols * 6 / 10).max(60),
            (self.geo.rows * 6 / 10).max(16),
        );
        let command = command.to_string();
        self.add(name, icon, size, move |d, id, inner| {
            let tx = d.tx.clone();
            Shell::start(&command, dir.as_deref(), &d.store.config.shell, inner, move |b| {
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
            cue(Cue::Close);
            self.ghost(i, Go::Close);
            let w = self.wins.remove(i);
            if self.signing == Some(id) {
                self.signed();
            }
            if let (Inside::Web(p), Some(b)) = (&w.inside, &mut self.browser) {
                b.close(p);
                for t in w.rack.iter().flat_map(|k| &k.all) {
                    t.page.iter().for_each(|p| b.close(p));
                }
                if let Some(k) = &w.rack {
                    k.save();
                }
                if Self::pages(&mut self.wins).is_empty() {
                    self.browser = None;
                    std::thread::spawn(|| sound::hear(sound::BROWSER, false));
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
            cue(Cue::Hide);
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
        let mut all = all;
        all.sort_by_key(|i| self.wins[*i].slot); // each keeps its place, whichever is in front
        let ids: Vec<u64> = all.iter().map(|i| self.wins[*i].id).collect();
        for (id, r) in Node::laid("grid", &ids, 0.5).map_or(vec![], |t| t.places(self.area(), 0)) {
            if let Some(i) = self.index(id) {
                self.wins[i].before = None;
                self.put(i, r);
            }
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
            _ if !self.geo.pixels => self.tell("Only where pictures can be shown"),
            _ => {
                let w = &mut self.wins[i];
                let to = match how { "larger" => w.lens + 10, "smaller" => w.lens - 10, _ => 100 }.clamp(50, 300);
                w.lens = to;
                let name = w.icon.clone();
                self.lenses.insert(name, to);
                self.tell(format!("Size {to}%"));
            }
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
            ("hear", _) => self.sound_afar(),
            ("widgets", _) => self.mode = Mode::Gallery { at: 0 },
            ("play", _) => self.media_do("toggle"),
            ("dock", _) => self.mode = Mode::Dock { at: 0 },
            ("new", _) => self.run_app("b-shell"),
            ("next" | "previous", Some(_)) if !self.waiting().is_empty() => {
                let all = self.waiting();
                let g = if id == "next" { all.last() } else { all.first() };
                if let Some(i) = g.and_then(|g| g.1.last()) {
                    self.raise(self.wins[*i].id);
                }
            }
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
            ("stage", _) => {
                let to = !self.store.config.windows.stage;
                if to && self.tiled() {
                    self.set("windows.layout", "free".into());
                }
                cue(if to { Cue::On } else { Cue::Off });
                self.set("windows.stage", to.into());
            }
            ("tiling", _) => self.run_app("d5c-tiling"),
            ("below" | "beside", _) => {
                self.once = crate::tiles::Side::of(if id == "below" { "below" } else { "right" });
                self.open_shell("Shell", "shell", "");
                self.once = None;
            }
            ("turn", Some(w)) => self.reshape(|t| t.turn(w)),
            ("even", _) => self.reshape(|t| t.even()),
            ("float", Some(w)) => self.loosen(w),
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
                        self.settle();
                        self.tell(format!("Now in space {n}"));
                    }
                }
            }
        }
    }
    pub fn set(&mut self, path: &str, v: toml::Value) {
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
            Do::Widget(n, what) => self.widget_do(n, what),
            Do::Tile(n, what) => self.tile_do(n, what),
            Do::Web(what) => self.web_do(what),
            Do::Away(id) => self.shop_drop(&id),
            Do::Line => {
                let mut all = self.store.config.widgets.all();
                all.iter_mut().for_each(|w| (w.x, w.y) = (-1, -1));
                self.lay(all);
            }
            Do::Other(w, n) => {
                if let Some(i) = self.index(w) {
                    if let Inside::App(a) = &mut self.wins[i].inside {
                        let r = a.click(n, (0, 0), false);
                        self.said(i, r);
                    }
                }
            }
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

    /// Writes down which widgets there are.
    fn lay(&mut self, all: Vec<Widget>) {
        if all.is_empty() {
            // nothing at all is not the same as never changed
            for k in ["weather", "calendar", "reminders", "machine"] {
                self.store.set(&format!("widgets.{k}"), false.into());
            }
        }
        if !self.store.config.widgets.show {
            self.store.set("widgets.show", true.into());
        }
        if let Ok(v) = toml::Value::try_from(all) {
            self.set("widgets.items", v);
        }
        (self.under, self.dirty) = (None, true);
    }
    fn widget_do(&mut self, n: usize, what: &str) {
        let mut all = self.store.config.widgets.all();
        let Some(w) = all.get_mut(n) else { return };
        match what {
            "open" => return self.run_command(crate::widgets::of(&w.kind).2),
            "words" => {
                self.mode = Mode::Ask { n, text: w.text.clone() };
                return;
            }
            "s" | "m" | "l" => w.size = what.into(),
            "glass" | "solid" | "none" => w.back = what.into(),
            "line" => (w.x, w.y) = (-1, -1),
            "cat" | "ghost" => w.text = what.into(),
            "away" => {
                if let Some(r) = crate::widgets::places(self).into_iter().find(|p| p.0 == n).map(|p| p.1).filter(|_| self.lively()) {
                    self.sparks.push((((r.0 + r.2 / 2) * self.geo.p, (r.1 + r.3 / 2) * self.geo.p), Instant::now()));
                }
                all.remove(n);
            }
            _ => {}
        }
        self.lay(all);
    }
    /// What the other button offers on the desktop, or on one of its widgets.
    pub fn desk_menu(&self, n: Option<usize>) -> Vec<Item> {
        let mut v = vec![];
        let mut add = |name: &str, line: &str, what: Do| v.push(Item { name: name.into(), line: line.into(), icon: String::new(), what });
        let all = self.store.config.widgets.all();
        let Some((n, w)) = n.and_then(|n| Some((n, all.get(n)?))) else {
            let wd = &self.store.config.widgets;
            add("Add a widget", &self.combo("widgets"), Do::Command("widgets"));
            add(if wd.show { "Hide the widgets" } else { "Show the widgets" }, "", Do::Set("widgets.show", (!wd.show).to_string()));
            if all.iter().any(|w| w.x >= 0) {
                add("Widgets in line", "", Do::Line);
            }
            add("Next wallpaper", "", Do::Set("wallpaper", "next".into()));
            add("Next color", &self.combo("color"), Do::Command("color"));
            add(if self.store.config.paper() { "Night" } else { "Paper" }, &self.combo("look"), Do::Command("look"));
            add("New shell", &self.combo("new"), Do::Command("new"));
            add("Settings", &self.combo("settings"), Do::Command("settings"));
            return v;
        };
        let k = crate::widgets::of(&w.kind);
        let on = |b: bool| if b { "on" } else { "" };
        if !k.2.is_empty() {
            add(&format!("Open {}", k.1), "", Do::Widget(n, "open"));
        }
        match k.0 {
            "note" => add("Write on it", "", Do::Widget(n, "words")),
            "picture" => add("Which picture", "", Do::Widget(n, "words")),
            "pet" => {
                add("A cat", on(w.text != "ghost"), Do::Widget(n, "cat"));
                add("A ghost", on(w.text == "ghost"), Do::Widget(n, "ghost"));
            }
            "weather" => {
                let f = self.store.config.widgets.unit == "f";
                add(if f { "In Celsius" } else { "In Fahrenheit" }, "", Do::Set("widgets.unit", if f { "c" } else { "f" }.into()));
            }
            "clock" => {
                let h = self.store.config.bar.clock == "12";
                add(if h { "24 hours" } else { "12 hours" }, "", Do::Set("bar.clock", if h { "24" } else { "12" }.into()));
            }
            "music" => add("Play or pause", &self.combo("play"), Do::Command("play")),
            _ => {}
        }
        for (s, t) in [("s", "Small"), ("m", "Medium"), ("l", "Large")] {
            add(t, on(w.size == s), Do::Widget(n, s));
        }
        for (s, t) in [("glass", "On glass"), ("solid", "On a card"), ("none", "On nothing")] {
            add(t, on(w.back == s), Do::Widget(n, s));
        }
        if w.x >= 0 {
            add("Back in line", "", Do::Widget(n, "line"));
        }
        add("Take it away", "", Do::Widget(n, "away"));
        add("Add another", "", Do::Command("widgets"));
        v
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
                    "new", "next", "full", "focus", "left", "right", "side", "stage", "tiles", "tiling", "arrange",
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
    fn all_controls(&self) -> Vec<Control> {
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
        let f = |id: &'static str, n: &str, line: String, on: bool, what: Do| Control {
            id,
            wide: id == "hear" || c.center.size == "expanded",
            it: Item { name: n.into(), line, icon: if on { "on" } else { "" }.into(), what },
        };
        let (ears, speaker) = sound::ears();
        let tiles = c.windows.layout == "tiles";
        vec![
            f("hear", "Hear it here", if ears > 0 { "Plays there" } else if speaker { "Speakers" } else { "Copy the link" }.into(), ears > 0, Do::Command("hear")),
            f(
                "look",
                "Look",
                if c.paper() { "Paper" } else { "Night" }.into(),
                c.paper(),
                Do::Command("look"),
            ),
            f(
                "color",
                "Color",
                small(&c.color_name(&l.color)),
                false,
                Do::App("d5b-colors".into()),
            ),
            f(
                "wallpaper",
                "Wallpaper",
                name(walls, &l.wallpaper),
                false,
                Do::Set("wallpaper", "next".into()),
            ),
            f(
                "dock",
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
                "tiles",
                "Tiles",
                if tiles { "On" } else { "Off" }.into(),
                tiles,
                Do::Command("tiles"),
            ),
            f("stage", "Stage", if c.windows.stage { "On" } else { "Off" }.into(), c.windows.stage, Do::Command("stage")),
            f(
                "focus",
                "Focus", "One window".into(), false, Do::Command("focus")),
            f(
                "lines",
                "Screen lines",
                if l.lines { "On" } else { "Off" }.into(),
                l.lines,
                Do::Set("lines", (!l.lines).to_string()),
            ),
            f(
                "glass",
                "Glass",
                match l.glass.as_str() { "off" => "Off", "all" => "Everything", _ => "Bar and menus" }.into(),
                l.glass != "off",
                Do::Set("glass", match l.glass.as_str() { "off" => "panels", "panels" => "all", _ => "off" }.into()),
            ),
            f(
                "motion",
                "Animations",
                if c.windows.zoom { "On" } else { "Off" }.into(),
                c.windows.zoom,
                Do::Set("windows.zoom", (!c.windows.zoom).to_string()),
            ),
            f(
                "widgets",
                "Widgets",
                if c.widgets.show { "On" } else { "Off" }.into(),
                c.widgets.show,
                Do::Set("widgets.show", (!c.widgets.show).to_string()),
            ),
            f(
                "clock",
                "Clock",
                match c.bar.clock.as_str() { "12" => "12 hours", "off" => "None", _ => "24 hours" }.into(),
                false,
                Do::Set("bar.clock", if c.bar.clock == "24" { "12" } else { "24" }.into()),
            ),
            f(
                "settings",
                "Settings",
                "All of them".into(),
                false,
                Do::Command("settings"),
            ),
        ]
    }
    /// The ones chosen, in their order.
    pub fn controls(&self) -> Vec<Control> {
        let mut all = self.all_controls();
        let mine = &self.store.config.center.tiles;
        if mine.is_empty() {
            // the stage is there for who wants it
            all.retain(|c| c.id != "stage");
            return all;
        }
        let chosen = mine.iter().filter_map(|m| {
            let mut c = all.swap_remove(all.iter().position(|c| c.id == m.id)?);
            c.wide = match m.size.as_str() { "s" => false, "m" => true, _ => c.wide };
            Some(c)
        });
        chosen.collect()
    }
    /// Where they lie: column, row, and how many columns. A small one fills a hole an earlier wide one has left.
    pub fn control_places(&self, all: &[Control]) -> Vec<(usize, usize, usize)> {
        let k = self.across() * 2;
        let mut taken: Vec<Vec<bool>> = vec![];
        let place = |c: &Control| {
            let n = 1 + c.wide as usize;
            for y in 0.. {
                if y == taken.len() {
                    taken.push(vec![false; k]);
                }
                if let Some(x) = (0..=k - n).find(|x| !taken[y][*x..x + n].contains(&true)) {
                    taken[y][x..x + n].fill(true);
                    return (x, y, n);
                }
            }
            (0, 0, n)
        };
        all.iter().map(place).collect()
    }
    /// The one beside, above or below.
    fn control_next(&self, at: usize, dx: i32, dy: i32) -> usize {
        let v = self.control_places(&self.controls());
        let Some(&(x, y, n)) = v.get(at) else { return 0 };
        let rows = v.iter().map(|p| p.1).max().unwrap_or(0) + 1;
        if dy != 0 {
            let to = (y as i32 + dy).rem_euclid(rows as i32) as usize;
            let mid = |p: &(usize, usize, usize)| (2 * p.0 + p.2) as i32;
            return (0..v.len()).filter(|i| v[*i].1 == to).min_by_key(|i| (mid(&v[*i]) - mid(&(x, y, n))).abs()).unwrap_or(at);
        }
        let mut order: Vec<usize> = (0..v.len()).collect();
        order.sort_by_key(|i| (v[*i].1, v[*i].0));
        let k = order.iter().position(|i| *i == at).unwrap_or(0) as i32;
        order[(k + dx).rem_euclid(order.len() as i32) as usize]
    }
    /// What the other button offers on one of them, or beside them.
    pub fn tile_menu(&self, n: Option<usize>) -> Vec<Item> {
        let all = self.controls();
        let mut v = vec![];
        let mut add = |name: String, what: Do| v.push(Item { name, line: String::new(), icon: String::new(), what });
        if let Some((n, c)) = n.and_then(|n| Some((n, all.get(n)?))) {
            if c.wide { add("Make it an icon".into(), Do::Tile(n, "s")) } else { add("Make it wide".into(), Do::Tile(n, "m")) }
            add("Take it away".into(), Do::Tile(n, "away"));
        }
        if all.iter().any(|c| c.wide) { add("All as icons".into(), Do::Tile(0, "compact")) }
        if all.iter().any(|c| !c.wide) { add("All with words".into(), Do::Tile(0, "expanded")) }
        for c in self.all_controls().into_iter().filter(|c| all.iter().all(|a| a.id != c.id)) {
            add(format!("{}: {}", if c.id == "stage" { "Add" } else { "Put back" }, c.it.name), Do::Tile(usize::MAX, c.id));
        }
        if !self.store.config.center.tiles.is_empty() { add("As it was at first".into(), Do::Tile(0, "first")) }
        v
    }
    fn tiles(&self) -> Vec<Tile> {
        let mine = &self.store.config.center.tiles;
        if mine.is_empty() {
            return self.all_controls().iter().filter(|c| c.id != "stage").map(|c| Tile { id: c.id.into(), ..Default::default() }).collect();
        }
        // only those there are: an entry by another version has no place on the screen
        let all = self.all_controls();
        mine.iter().filter(|m| all.iter().any(|c| c.id == m.id)).cloned().collect()
    }
    fn lay_tiles(&mut self, all: Vec<Tile>) {
        if let Ok(v) = toml::Value::try_from(all) {
            self.set("center.tiles", v);
        }
        self.dirty = true;
    }
    fn tile_do(&mut self, n: usize, what: &'static str) {
        let mut all = self.tiles();
        let mut at = n.min(all.len().saturating_sub(1));
        match what {
            "s" | "m" => {
                if let Some(t) = all.get_mut(n) {
                    t.size = what.into();
                }
                cue(if what == "m" { Cue::On } else { Cue::Off });
            }
            "away" if all.len() < 2 => self.tell("The last one stays"),
            "away" if n < all.len() => {
                all.remove(n);
                at = n.min(all.len() - 1);
                cue(Cue::Paper);
            }
            "compact" | "expanded" => {
                all.iter_mut().for_each(|t| t.size = if what == "compact" { "s" } else { "" }.into());
                self.set("center.size", what.into());
            }
            "first" => all.clear(),
            id => {
                at = all.len();
                all.push(Tile { id: id.into(), ..Default::default() });
            }
        }
        self.mode = Mode::Control { at };
        self.lay_tiles(all);
        self.flips.push((at, Instant::now()));
    }
    fn tile_move(&mut self, n: usize, to: usize) {
        let mut all = self.tiles();
        if n < all.len() && to < all.len() {
            let t = all.remove(n);
            all.insert(to, t);
            self.mode = Mode::Control { at: to };
            self.lay_tiles(all);
            cue(Cue::Drop);
        }
    }
    /// The one in the hand: which, where the hand has it in our pixels, whether it is let go outside.
    pub fn tile_held(&self) -> Option<(usize, (i32, i32), bool)> {
        match &self.held {
            Some(Held::Tile { n, grab, at, on: true, edge: false, .. }) => Some((*n, (at.0 - grab.0, at.1 - grab.1), !matches!(self.over, Some(Act::Control(_) | Act::Nothing | Act::Media(_))))),
            _ => None,
        }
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
        for (id, a) in self.store.config.apps.iter().filter(|a| a.1.on) {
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
            In::Key(c, m) => {
                sound::warm();
                self.key(c, m)
            }
            In::Paste(b) => {
                if let Mode::Ask { text, .. } = &mut self.mode {
                    text.extend(String::from_utf8_lossy(&b).chars().filter(|c| !c.is_control()));
                    self.dirty = true;
                } else if let Mode::Search { text, at } = &mut self.mode {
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
        // among tiles the arrows go from one to the next, carry one, or move the lines
        if self.tiled() && matches!(self.mode, Mode::Plain) && self.alone().is_none() {
            let side = match code {
                Code::Left => Some(Side::Left),
                Code::Right => Some(Side::Right),
                Code::Up => Some(Side::Above),
                Code::Down => Some(Side::Below),
                _ => None,
            };
            let main = keys::parse_combo("main+left", &k.main).map_or(keys::ALT, |c| c.1);
            if let (Some(s), Some(i)) = (side.filter(|_| main != 0), self.front().filter(|i| !self.wins[*i].loose)) {
                let id = self.wins[i].id;
                let to = crate::tiles::next_to(&self.tile_places(), id, s);
                if mods == main {
                    if let Some(to) = to {
                        cue(Cue::Tick);
                        self.raise(to);
                        self.dirty = true;
                    }
                    return;
                } else if mods == main | keys::SHIFT && main & keys::SHIFT == 0 {
                    if let Some(to) = to {
                        self.carry(id, to, None);
                    }
                    return;
                } else if mods == main | keys::CTRL && main & keys::CTRL == 0 {
                    return self.nudge(id, s);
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
                    Inside::Shell(t) if t.over => {
                        let id = self.wins[i].id;
                        return self.close(id);
                    }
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
                        // a soft sound for what the keys do; in a note the letters have one as well
                        let note = self.wins[i].icon == "notes";
                        match code {
                            Code::Up | Code::Down | Code::Left | Code::Right | Code::PageUp | Code::PageDown | Code::Tab if !note => cue(Cue::Tick),
                            Code::Char(_) | Code::Back if note => cue(Cue::Tick),
                            Code::Enter => cue(Cue::Press),
                            _ => {}
                        }
                        let Inside::App(a) = &mut self.wins[i].inside else { return };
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
            Mode::Desk { n, at, place } => {
                let (n, a, place) = (*n, *at, *place);
                let mut all = self.desk_menu(n);
                self.dirty = true;
                self.mode = match code {
                    Code::Enter if a < all.len() => return self.act(all.swap_remove(a).what),
                    Code::Up | Code::Down => Mode::Desk { n, at: up_down(a, all.len()), place },
                    _ => Mode::Plain,
                };
            }
            Mode::Gallery { at } => {
                let (a, n) = (*at, crate::widgets::KINDS.len());
                self.dirty = true;
                self.mode = match code {
                    Code::Enter | Code::Char(' ') => return self.new_widget(a, None),
                    Code::Left => Mode::Gallery { at: (a + n - 1) % n },
                    Code::Right | Code::Tab => Mode::Gallery { at: (a + 1) % n },
                    Code::Up | Code::Down => Mode::Gallery { at: (a + 5) % n },
                    _ => Mode::Plain,
                };
            }
            Mode::Ask { n, text } => {
                self.dirty = true;
                match code {
                    Code::Esc => self.mode = Mode::Plain,
                    Code::Enter => {
                        let (n, t) = (*n, std::mem::take(text));
                        self.mode = Mode::Plain;
                        let mut all = self.store.config.widgets.all();
                        if let Some(w) = all.get_mut(n) {
                            w.text = t.trim().into();
                        }
                        self.lay(all);
                    }
                    Code::Back => _ = text.pop(),
                    Code::Char('u') if mods & keys::CTRL != 0 => text.clear(),
                    Code::Char(c) if mods & !keys::SHIFT == 0 => text.push(c),
                    _ => {}
                }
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
            Mode::Tile { n, at, place } => {
                let (n, a, place) = (*n, *at, *place);
                let mut all = self.tile_menu(n);
                self.dirty = true;
                self.mode = match code {
                    Code::Enter if a < all.len() => return self.act(all.swap_remove(a).what),
                    Code::Up | Code::Down => Mode::Tile { n, at: up_down(a, all.len()), place },
                    _ => Mode::Control { at: n.unwrap_or(0) },
                };
            }
            Mode::Control { at } => {
                let a = (*at).min(self.controls().len().saturating_sub(1));
                let hand = mods & keys::SHIFT != 0;
                let to = match code {
                    Code::Left if hand => return self.tile_move(a, a.saturating_sub(1)),
                    Code::Right if hand => return self.tile_move(a, a + 1),
                    Code::Up => self.control_next(a, 0, -1),
                    Code::Down => self.control_next(a, 0, 1),
                    Code::Left => self.control_next(a, -1, 0),
                    Code::Right | Code::Tab => self.control_next(a, 1, 0),
                    Code::Char('+' | '=') => return self.tile_do(a, "m"),
                    Code::Char('-') => return self.tile_do(a, "s"),
                    Code::Back | Code::Delete => return self.tile_do(a, "away"),
                    Code::Char('m') => {
                        let r = self.hits.iter().find(|h| h.act == Act::Control(a)).map_or((0, 0, 0, 0), |h| h.r);
                        self.mode = Mode::Tile { n: Some(a), at: 0, place: (r.0 + 8, r.1 + r.3 - 4) };
                        self.dirty = true;
                        return;
                    }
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
                let tile = self.front().filter(|i| self.tiled() && !self.wins[*i].loose).map(|i| self.wins[i].id);
                if let Some(id) = tile {
                    let s = match code {
                        Code::Left => Side::Left,
                        Code::Right => Side::Right,
                        Code::Up => Side::Above,
                        _ => Side::Below,
                    };
                    if mods & keys::SHIFT != 0 {
                        self.nudge(id, s);
                    } else if let Some(to) = crate::tiles::next_to(&self.tile_places(), id, s) {
                        self.carry(id, to, None);
                    }
                } else if let Some(i) = self.front() {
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

    /// A new one of these, in line, or where it was let go.
    fn new_widget(&mut self, k: usize, at: Option<(i64, i64)>) {
        self.mode = Mode::Plain;
        let mut all = self.store.config.widgets.all();
        let (x, y) = at.unwrap_or((-1, -1));
        let n = all.len();
        let kind = crate::widgets::KINDS[k].0;
        all.push(Widget { kind: kind.into(), x, y, ..Default::default() });
        self.lay(all);
        if let Some(r) = crate::widgets::places(self).into_iter().find(|p| p.0 == n).map(|p| p.1) {
            if self.lively() {
                self.sparks.push((((r.0 + r.2 / 2) * self.geo.p, (r.1 + r.3 / 2) * self.geo.p), Instant::now()));
            }
        } else {
            self.tell("The line is full: take it by the hand and lay it where you like");
        }
        if kind == "note" || kind == "picture" {
            self.mode = Mode::Ask { n, text: String::new() };
        }
    }

    /// A field of the control center; it stays open, so that one can go on.
    fn control(&mut self, i: usize) {
        let mut all = self.controls();
        if i < all.len() {
            let what = all.swap_remove(i).it.what;
            if self.lively() {
                self.flips.push((i, Instant::now()));
            }
            let was = self.controls().get(i).map(|c| c.it.icon.clone());
            cue(if was.as_deref() == Some("on") { Cue::Off } else { Cue::On });
            let goes = matches!(what, Do::App(_) | Do::Command("focus" | "settings" | "widgets" | "hear"));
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
            Code::Up | Code::Down | Code::PageUp | Code::PageDown | Code::Home | Code::End => cue(Cue::Tick),
            Code::Tab => {
                cue(Cue::Slide);
                self.wins[i].since = Instant::now();
            }
            _ => {}
        }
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
                self.stepped(&rows[r].path);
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

    /// A switch says whether it is on or off, everything else that it has moved.
    fn stepped(&self, path: &str) {
        cue(match self.store.get(path).and_then(|v| v.as_bool()) {
            Some(true) => Cue::On,
            Some(false) => Cue::Off,
            None => Cue::Drop,
        });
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
                self.stepped(&x.path);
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
    /// How many whole steps this turn of the wheel makes, if it makes `each` at the usual speed.
    fn steps(&mut self, b: u32, each: i64) -> i64 {
        if self.rest.1 != b & 3 {
            self.rest = (0, b & 3);
        }
        let all = self.rest.0 + each * self.store.config.keys.scroll.clamp(1, 1000);
        self.rest.0 = all % 100;
        all / 100
    }
    fn to_shell(&mut self, id: u64, b: u32, p: (i32, i32), down: bool) {
        let (x, y) = self.cell_in(id, p);
        let Some(i) = self.index(id) else { return };
        // a shell scrolls by lines, a page and a program by steps
        let (mut wheel, mut times) = (0, 1);
        if b & 64 != 0 {
            if matches!(&self.wins[i].inside, Inside::Shell(t) if !t.rolls(b)) {
                wheel = self.steps(b, self.store.config.shell.wheel);
                times = wheel.min(1);
            } else {
                times = self.steps(b, 1);
            }
            if times == 0 {
                return;
            }
        }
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
                (0..times).for_each(|_| br.mouse(page, b, at, down, self.tap.2));
                self.dirty |= b & 64 != 0;
            }
            return;
        }
        if let Inside::Shell(t) = &mut self.wins[i].inside {
            let got = (0..times).filter_map(|_| t.mouse(b, x, y, down, wheel)).last();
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
        sound::warm();
        if b & 32 != 0 && self.held.is_none() {
            self.tab_hand(p);
        }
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
            let shell = |id: &u64| self.index(*id);
            if let (Some(Act::Inside(id) | Act::App(id, _)), true) = (&act, b & 16 != 0 && b & 2 == 0) {
                if let Some(i) = shell(id) {
                    return self.size(i, if b & 1 == 0 { "larger" } else { "smaller" });
                }
            }
            if let Some(Act::Inside(id)) = act {
                if self.index(id).is_some_and(|i| !matches!(self.wins[i].inside, Inside::Files(_))) {
                    return self.to_shell(id, b, p, down);
                }
            }
            let glides = matches!(act, Some(Act::App(id, _)) if self.index(id).is_some_and(|i| matches!(&self.wins[i].inside, Inside::App(a) if a.glides())));
            let speed = self.store.config.keys.scroll.clamp(1, 1000) as f32 / 100.;
            let n = if glides { 1 } else { self.steps(b, 1) };
            let way = if b & 1 == 0 { Code::Up } else { Code::Down };
            if n == 0 {
                return;
            }
            match act {
                Some(Act::App(id, _)) => {
                    if let Some(Inside::App(a)) = self.index(id).map(|i| &mut self.wins[i].inside) {
                        if glides {
                            crate::kit::at_speed(speed, || a.wheel(b & 1 == 1));
                        } else {
                            (0..n).for_each(|_| a.wheel(b & 1 == 1));
                        }
                        self.hand = Instant::now();
                        self.said(self.index(id).unwrap_or(0), None);
                    }
                }
                Some(Act::Inside(id)) if self.index(id).is_some_and(|i| matches!(self.wins[i].inside, Inside::Files(_))) => {
                    let i = self.index(id).unwrap_or(0);
                    (0..n).for_each(|_| self.files_key(i, way, 0));
                }
                Some(Act::Tab(id, _) | Act::Row(id, _) | Act::Step(id, ..)) => {
                    if let Some(i) = self.index(id) {
                        let files = matches!(self.wins[i].inside, Inside::Files(_));
                        for _ in 0..n {
                            if files {
                                self.files_key(i, way, 0);
                            } else {
                                self.settings_key(i, way, 0);
                            }
                        }
                    }
                }
                Some(Act::Found(_)) => (0..n).for_each(|_| self.key(way, 0)),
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
                if self.tiled() && !self.wins[i].loose {
                    if right || left {
                        self.pull(id, if right { Side::Right } else { Side::Left }, p);
                    }
                    if bottom {
                        self.pull(id, Side::Below, p);
                    }
                    return;
                }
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
            Some(Held::Icon { app, from, on, fresh, .. }) => {
                let (app, from, fresh) = (app.clone(), *from, *fresh);
                let far = *on || (p.0 - from.0).abs() + (p.1 - from.1).abs() > g.cw;
                if far && !*on {
                    cue(Cue::Lift);
                }
                let n = self.dock_all().iter().filter(|a| **a != app).count();
                let to = self.dock_spot(p, n).filter(|_| far);
                if far && fresh {
                    self.mode = Mode::Plain;
                }
                self.held = Some(Held::Icon { app, from, on: far, to, fresh });
                self.dirty |= far || self.swell > 0.;
                self.over = act;
            }
            Some(Held::Widget { n, w, grab, from, on }) => {
                let far = *on || (p.0 - from.0).abs() + (p.1 - from.1).abs() > g.cw;
                if far && !*on {
                    cue(Cue::Lift);
                    self.under = None;
                    self.mode = Mode::Plain;
                }
                self.held = Some(Held::Widget { n: *n, w: w.clone(), grab: *grab, from: *from, on: far });
                self.dirty |= far;
            }
            Some(Held::Tile { n, from, grab, on, edge, .. }) => {
                let (n, from, grab, edge) = (*n, *from, *grab, *edge);
                let far = *on || (p.0 - from.0).abs() + (p.1 - from.1).abs() > g.cw;
                if far && !*on && !edge {
                    cue(Cue::Lift);
                }
                self.held = Some(Held::Tile { n, from, grab, at: (p.0 / g.p, p.1 / g.p), on: far, edge });
                self.over = act;
                self.dirty |= far;
                if edge && far {
                    let wide = self.controls().get(n).is_some_and(|c| c.wide);
                    let by = (p.0 - from.0) / g.p;
                    if by.abs() > 12 && (by > 0) != wide {
                        self.tile_do(n, if by > 0 { "m" } else { "s" });
                        self.held = Some(Held::Tile { n, from: p, grab, at: (p.0 / g.p, p.1 / g.p), on: true, edge });
                    }
                }
            }
            Some(Held::Media(what)) => self.media_to(*what, p),
            Some(Held::Pull(id, r, x, w)) => {
                let (id, r, x, w) = (*id, *r, *x, *w);
                self.slide_to(id, r, x, w, p);
            }
            Some(Held::Leaf { .. }) => self.leaf_drag(p),
            Some(Held::Wing { from, .. }) => {
                let far = (p.0 - from.0).abs() + (p.1 - from.1).abs() > g.ch;
                if let Some(Held::Wing { on, .. }) = &mut self.held {
                    *on |= far;
                }
                self.dirty = true;
            }
            Some(Held::App(id, n)) => {
                let (id, n) = (*id, *n);
                self.app_drag(id, n, p, false);
            }
            None => {
                if let (Mode::Icon { n, at }, Some(Act::Item(i))) = (&self.mode, &act) {
                    if i != at {
                        self.mode = Mode::Icon { n: *n, at: *i };
                        self.dirty = true;
                    }
                }
                if let (Mode::Desk { n, at, place }, Some(Act::Item(i))) = (&self.mode, &act) {
                    if i != at {
                        self.mode = Mode::Desk { n: *n, at: *i, place: *place };
                        self.dirty = true;
                    }
                }
                if let (Mode::Tile { n, at, place }, Some(Act::Item(i))) = (&self.mode, &act) {
                    if i != at {
                        self.mode = Mode::Tile { n: *n, at: *i, place: *place };
                        self.dirty = true;
                    }
                }
                if let (Mode::Gallery { at }, Some(Act::Kind(i))) = (&self.mode, &act) {
                    if i != at {
                        self.mode = Mode::Gallery { at: *i };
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
                self.rim |= self.store.config.dock.grow > 0 && self.lively() && matches!(act, Some(Act::Dock(_) | Act::Tray));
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
                    let dock = |a: &Option<Act>| matches!(a, Some(Act::Dock(_) | Act::Tray));
                    self.rim |= dock(&act) || dock(&self.over);
                    self.dirty |= names(&act) && !dock(&act) || names(&self.over) && !dock(&self.over);
                    if matches!(act, Some(Act::Dock(_) | Act::Widget(_) | Act::Kind(_) | Act::Control(_) | Act::Item(_) | Act::Found(_) | Act::Close(_) | Act::Hide(_) | Act::Full(_))) {
                        cue(Cue::Tick);
                    }
                    (self.over, self.over_since) = (act, Instant::now());
                }
            }
        }
    }

    fn pressed(&mut self, b: u32, p: (i32, i32), act: Option<Act>) {
        let g = self.geo;
        self.held = Some(Held::Other);
        if !matches!(act, None | Some(Act::Inside(_) | Act::Nothing | Act::Title(_) | Act::Edge(..) | Act::Close(_) | Act::Hide(_) | Act::Control(_))) {
            cue(Cue::Press);
        }
        if let Some(a) = act.clone().filter(|_| self.lively()) {
            self.press = Some((a, Instant::now()));
        }
        // a click beside a menu or the search only closes it
        match (&self.mode, &act) {
            (Mode::Menu { .. }, Some(Act::Item(_) | Act::Bar(_)))
            | (Mode::Search { .. }, Some(Act::Found(_) | Act::Nothing)) => {}
            (Mode::Control { .. }, Some(Act::Control(_) | Act::Nothing | Act::Media(_))) if b & 3 == 2 => {
                let n = if let Some(Act::Control(n)) = act { Some(n) } else { None };
                self.mode = Mode::Tile { n, at: 0, place: (p.0 / g.p, p.1 / g.p) };
                self.dirty = true;
                return;
            }
            (Mode::Control { .. }, Some(Act::Control(_) | Act::Nothing | Act::Media(_))) | (Mode::Tile { .. }, Some(Act::Item(_))) => {}
            (Mode::Tile { n, .. }, Some(Act::Control(_) | Act::Nothing | Act::Media(_))) => {
                self.mode = Mode::Control { at: n.unwrap_or(0) };
                self.dirty = true;
                return;
            }
            (Mode::Icon { .. } | Mode::File { .. } | Mode::Desk { .. }, Some(Act::Item(_) | Act::Nothing)) => {}
            (Mode::Gallery { .. }, Some(Act::Kind(_) | Act::Nothing)) | (Mode::Ask { .. }, Some(Act::Nothing)) => {}
            (Mode::Menu { .. } | Mode::Search { .. } | Mode::Control { .. } | Mode::Tile { .. } | Mode::Icon { .. } | Mode::File { .. } | Mode::Desk { .. } | Mode::Gallery { .. } | Mode::Ask { .. }, _) => {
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
                | Act::Pull(w, ..)
                | Act::Web(w, _)
                | Act::Leaf(w, _)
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
        // on a page too, unless it is held with Shift: then the page gets it
        if let (Some(i), Some(Act::Inside(_)), true) = (i, &act, b & 3 == 2 && b & 4 == 0) {
            if let Inside::Web(w) = &mut self.wins[i].inside {
                w.aim = w.link.clone();
                if let Some(k) = &mut self.wins[i].rack {
                    k.aim = None;
                }
                self.mode = Mode::File { row: true, at: 0, place: (p.0 / g.p, p.1 / g.p) };
                return;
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
                    self.mode = Mode::Desk { n: None, at: 0, place: (p.0 / g.p, p.1 / g.p) };
                } else if self.lively() {
                    self.sparks.push((p, Instant::now()));
                }
            }
            Some(Act::Nothing | Act::Tray) => {}
            Some(Act::Widget(n)) if b & 3 == 2 => self.mode = Mode::Desk { n: Some(n), at: 0, place: (p.0 / g.p, p.1 / g.p) },
            Some(Act::Widget(n)) => {
                // let go where it is, it opens; carried, it lies somewhere else
                let all = self.store.config.widgets.all();
                let r = crate::widgets::places(self).into_iter().find(|r| r.0 == n).map(|r| r.1);
                if let (Some(w), Some(r)) = (all.get(n), r) {
                    self.held = Some(Held::Widget { n: Some(n), w: w.clone(), grab: (p.0 / g.p - r.0, p.1 / g.p - r.1), from: p, on: false });
                }
            }
            Some(Act::Kind(n)) => {
                let w = Widget { kind: crate::widgets::KINDS[n].0.into(), ..Default::default() };
                let s = crate::widgets::size(self, &w);
                self.held = Some(Held::Widget { n: None, w, grab: (s.0 / 2, s.1 / 2), from: p, on: false });
            }
            Some(Act::Ring(k)) => {
                let r = if k > 0 { self.book.borrow_mut().answer(k == 1) } else { None };
                self.quiet();
                cue(if k == 1 { Cue::Came } else { Cue::Away });
                if let Some(r) = r {
                    if let Say::Tell(t) = r { self.tell(t) }
                } else if k == 2 {
                    self.tell("It rings again in ten minutes");
                }
            }
            Some(Act::Speaker) => cue(Cue::Bell),
            Some(Act::Pull(id, r, x, w)) => {
                if let Some(Inside::Settings { row, .. }) = self.index(id).map(|i| &mut self.wins[i].inside) {
                    *row = r;
                }
                self.held = Some(Held::Pull(id, r, x, w));
                self.slide_to(id, r, x, w, p);
            }
            Some(Act::Media(what @ 4..)) => {
                self.held = Some(Held::Media(what));
                self.media_to(what, p);
            }
            Some(Act::Media(what)) => match what {
                0 => self.media_do("previous"),
                1 => self.media_do("toggle"),
                2 => self.media_do("next"),
                _ => {
                    self.mode = Mode::Plain;
                    let app = self.media().map_or("@music", |m| m.app);
                    if app == "film" {
                        let w = self.wins.iter().rev().filter_map(|w| if let Inside::App(a) = &w.inside { a.media().map(|m| (m.plays, w.id)) } else { None });
                        if let Some((_, id)) = w.reduce(|a, b| if b.0 && !a.0 { b } else { a }) {
                            return self.raise(id);
                        }
                    }
                    self.run_command(app);
                }
            },
            Some(Act::App(id, n)) => {
                let twice = self.tap.2 == 100 + n as u32 && self.tap.0.elapsed().as_millis() < 450;
                self.tap = (Instant::now(), p, if twice { 1 } else { 100 + n as u32 });
                if let Some(i) = i {
                    let at = self.wins[i].mine(&g, p);
                    if let Inside::App(a) = &mut self.wins[i].inside {
                        if b & 3 != 2 {
                            self.held = Some(Held::App(id, n));
                        }
                        let r = if b & 3 == 2 { a.other(n, at) } else { a.click(n, at, twice) };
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
                } else if let Mode::Desk { n: which, .. } = self.mode {
                    let mut all = self.desk_menu(which);
                    if n < all.len() {
                        self.act(all.swap_remove(n).what);
                    }
                } else if let Mode::Tile { n: which, .. } = self.mode {
                    let mut all = self.tile_menu(which);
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
                        match all.swap_remove(n).what {
                            // an app can be carried into the dock
                            Do::App(app) => self.held = Some(Held::Icon { app, from: p, on: false, to: None, fresh: true }),
                            what => self.act(what),
                        }
                    }
                }
            }
            Some(Act::Dock(n)) if b & 3 == 2 => self.mode = Mode::Icon { n, at: 0 },
            Some(Act::Dock(n)) => {
                if let Some(app) = self.dock_apps().get(n).cloned() {
                    self.held = Some(Held::Icon { app, from: p, on: false, to: None, fresh: false });
                }
            }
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
            Some(Act::Wing(group)) => self.held = Some(Held::Wing { group, from: p, on: false }),
            Some(Act::Leaf(_, n)) => {
                if let Some(i) = i {
                    self.leaf(i, n, b, p);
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
            Some(Act::Control(n)) => {
                // let go where it is, it does its work; carried, it finds another place
                let r = self.hits.iter().find(|h| h.act == Act::Control(n)).map_or((0, 0, 0, 0), |h| h.r);
                let at = (p.0 / g.p, p.1 / g.p);
                let edge = !self.controls().is_empty() && at.0 >= r.0 + r.2 - 7;
                self.held = Some(Held::Tile { n, from: p, grab: (at.0 - r.0, at.1 - r.1), at, on: false, edge });
            }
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
                        self.stepped(&r.path);
                        self.configured();
                    }
                }
            }
        }
    }

    fn released(&mut self, b: u32, p: (i32, i32)) {
        let g = self.geo;
        match self.held.take() {
            Some(Held::App(id, n)) => self.app_drag(id, n, p, true),
            Some(Held::Leaf { id, .. }) => {
                if let Some(k) = self.index(id).and_then(|i| self.wins[i].rack.as_ref()) {
                    k.save();
                }
                self.dirty = true;
            }
            Some(Held::Wing { group, on, .. }) => {
                let Some(top) = self.waiting().into_iter().find(|w| w.0 == group).and_then(|w| w.1.last().map(|i| self.wins[*i].id)) else { return };
                self.dirty = true;
                if on && self.at_side(p) {
                    return;
                }
                if on {
                    // it joins what is there
                    let to = self.wings.on[self.space.min(3)];
                    let at = (p.0 / g.p, p.1 / g.p);
                    let all: Vec<u64> = self.wins.iter().filter(|w| w.wing == group).map(|w| w.id).collect();
                    for id in all {
                        if let Some(i) = self.index(id) {
                            self.wins[i].wing = to;
                            self.come(id, Way::Place, (at.0 - 32, at.1 - 23, 64, 46));
                        }
                    }
                    cue(Cue::Drop);
                }
                self.raise(top);
                self.settle();
            }
            Some(Held::Move { id, from, .. }) => {
                self.slid = Instant::now();
                self.dirty = true;
                let far = (p.0 - from.0).abs() > g.cw * 2;
                if far && self.staged() && self.at_side(p) && (self.here().len() > 1 || !self.waiting().is_empty()) {
                    // off the stage, by itself
                    cue(Cue::Hide);
                    if let Some(i) = self.index(id) {
                        let first = self.waiting().first().map(|w| w.0);
                        if self.here().len() > 1 {
                            self.wing_look(i);
                            // its number is free again: windows never get one twice, and groups are called after windows
                            self.ids += 1;
                            self.wins[i].wing = self.ids;
                            let w = self.wins.remove(i);
                            self.wins.insert(0, w);
                        } else if let Some(g) = first {
                            self.enter(g);
                        }
                        if let Some(i) = self.index(id) {
                            let (x, y, w, h) = self.area();
                            let s = self.wins[i].place();
                            self.wins[i].off = (0, 0);
                            (self.wins[i].x, self.wins[i].y) = (x + (w - s.2).max(0) / 2, y + (h - s.3).max(0) / 2);
                        }
                    }
                    return self.settle();
                }
                if self.tiled() && self.index(id).is_some_and(|i| !self.wins[i].loose) {
                    if let Some((to, side, _)) = self.land(id, p).filter(|_| far) {
                        cue(Cue::Drop);
                        self.carry(id, to, side);
                    }
                    return self.settle();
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
            Some(Held::Icon { app, on: false, fresh: true, .. }) => self.act(Do::App(app)),
            Some(Held::Icon { app, on: false, .. }) => {
                let n = self.dock_apps().iter().position(|a| *a == app);
                if let Some(n) = n.filter(|n| self.at(p) == Some(Act::Dock(*n))) {
                    self.dock_click(n);
                }
            }
            Some(Held::Icon { app, to, fresh, .. }) => {
                cue(if to.is_some() { Cue::Drop } else { Cue::Paper });
                self.dirty = true;
                if self.lively() && (to.is_some() || !fresh) {
                    self.sparks.push((p, Instant::now()));
                }
                match to {
                    Some(k) => {
                        let mut all = self.dock_all();
                        all.retain(|a| *a != app);
                        all.insert(k.min(all.len()), app.clone());
                        self.store.set(&format!("apps.{app}.dock"), true.into());
                        self.set("dock.order", all.into());
                    }
                    None if !fresh => self.act(Do::Off(app)),
                    None => {}
                }
            }
            Some(Held::Tile { n, on: false, .. }) => self.control(n),
            Some(Held::Tile { edge: true, .. }) => self.dirty = true,
            Some(Held::Tile { n, .. }) => {
                self.dirty = true;
                match self.at(p) {
                    Some(Act::Control(to)) => self.tile_move(n, to),
                    Some(Act::Nothing | Act::Media(_)) => cue(Cue::Drop),
                    _ => {
                        if self.lively() {
                            self.sparks.push((p, Instant::now()));
                        }
                        self.tile_do(n, "away");
                    }
                }
            }
            Some(Held::Widget { n: Some(n), w, on: false, .. }) => {
                let app = crate::widgets::of(&w.kind).2;
                if !app.is_empty() {
                    self.run_command(app);
                } else if w.text.is_empty() && matches!(w.kind.as_str(), "note" | "picture") {
                    self.mode = Mode::Ask { n, text: String::new() };
                }
                self.dirty = true;
            }
            Some(Held::Widget { n: None, w, on: false, .. }) => {
                let k = crate::widgets::KINDS.iter().position(|k| k.0 == w.kind).unwrap_or(0);
                self.new_widget(k, None);
            }
            Some(Held::Widget { n, mut w, grab, .. }) => {
                cue(Cue::Drop);
                let s = crate::widgets::size(self, &w);
                let at = crate::widgets::place(self, (p.0 / g.p - grab.0, p.1 / g.p - grab.1), s);
                match n {
                    None => {
                        let k = crate::widgets::KINDS.iter().position(|k| k.0 == w.kind).unwrap_or(0);
                        self.new_widget(k, Some(at));
                    }
                    Some(n) => {
                        (w.x, w.y) = at;
                        let mut all = self.store.config.widgets.all();
                        if n < all.len() {
                            all[n] = w;
                        }
                        self.lay(all);
                    }
                }
            }
            _ => {}
        }
    }

    // tiles ---------------------------------------------------------------------------------------------------------
    pub fn tiled(&self) -> bool {
        self.store.config.windows.layout == "tiles"
    }
    pub fn cell(&self) -> (i32, i32) {
        (self.geo.cw, self.geo.ch)
    }
    /// From below to above: what floats lies over the tiles.
    pub fn stack(&self) -> Vec<usize> {
        let mut v = self.here();
        if self.tiled() {
            v.sort_by_key(|i| self.wins[*i].loose);
        }
        v
    }
    pub fn tree(&self) -> Option<Node> {
        self.trees[self.space.min(3)].clone()
    }
    pub fn called(&self, id: u64) -> Option<(String, String)> {
        self.index(id).map(|i| (self.wins[i].name.clone(), self.wins[i].icon.clone()))
    }
    /// The tile that had the keys last.
    pub fn last_tile(&self) -> Option<u64> {
        self.here().into_iter().rev().find(|i| !self.wins[*i].loose).map(|i| self.wins[i].id)
    }
    fn tile_places(&self) -> Vec<(u64, Place)> {
        let c = &self.store.config.tiles;
        let r = c.around(self.area());
        match &self.trees[self.space.min(3)] {
            None => vec![],
            Some(Node::One(i)) => vec![(*i, c.lonely(r))],
            Some(t) => t.places(r, c.gap as i32),
        }
    }
    /// Every tile to its place, after some have come or gone.
    fn tile(&mut self) {
        let n = self.space.min(3);
        let ids: Vec<u64> = self.here().into_iter().map(|i| &self.wins[i]).filter(|w| !w.loose).map(|w| w.id).collect();
        let c = &self.store.config.tiles;
        let new = crate::tiles::tend(self.trees[n].take(), &ids, self.once, c, c.around(self.area()), self.cell());
        self.trees[n] = new;
        let all = self.area();
        for (id, r) in self.tile_places() {
            if let Some(i) = self.index(id) {
                // one that was made large stays so as long as it is in front
                if self.wins[i].before.is_some() && self.front() == Some(i) {
                    self.put(i, all);
                    continue;
                }
                self.wins[i].before = None;
                if self.wins[i].place() != r {
                    self.put(i, r);
                }
            }
        }
    }
    /// The next space if this one is full.
    fn make_room(&mut self) {
        let most = self.store.config.tiles.most.max(0) as usize;
        let count = |d: &Desk, n: usize| d.wins.iter().filter(|w| w.space == n && !w.hidden && !w.loose).count();
        if most > 0 && count(self, self.space) >= most {
            if let Some(n) = (1..4).map(|k| (self.space + k) % 4).find(|n| count(self, *n) < most) {
                self.to_space(n);
                self.tell(format!("Space {} has room", n + 1));
            }
        }
    }
    /// Does something with the tree, and lays the windows as it says.
    pub fn reshape(&mut self, f: impl FnOnce(&mut Node)) {
        if let Some(t) = &mut self.trees[self.space.min(3)] {
            f(t);
            self.settle();
        }
    }
    /// One goes to another: in its place, or beside it.
    pub fn carry(&mut self, id: u64, to: u64, side: Option<Side>) {
        let n = self.space.min(3);
        match (side, self.trees[n].take()) {
            (Some(s), Some(t)) if to != id => {
                let mut t = t.without(id).unwrap_or(Node::One(to));
                if to == crate::tiles::FREE {
                    t.swap(to, id);
                } else {
                    t.split(to, id, s, 0.5);
                }
                self.trees[n] = Some(t);
            }
            (_, mut t) => {
                if let Some(t) = &mut t {
                    t.swap(id, to);
                }
                self.trees[n] = t;
            }
        }
        self.settle();
    }
    /// Where something let go here would lie.
    fn land(&self, id: u64, p: (i32, i32)) -> Option<(u64, Option<Side>, Place)> {
        let g = &self.geo;
        let px = |r: Place| (r.0 * g.cw, r.1 * g.ch, r.2 * g.cw, r.3 * g.ch);
        let (to, r) = self.tile_places().into_iter().find(|(_, r)| {
            let r = px(*r);
            p.0 >= r.0 && p.1 >= r.1 && p.0 < r.0 + r.2 && p.1 < r.1 + r.3
        })?;
        let side = crate::tiles::edge_at(px(r), p).filter(|_| self.store.config.tiles.drop == "edges" && to != crate::tiles::FREE);
        (to != id).then(|| (to, side, crate::tiles::half_of(r, side)))
    }
    /// The same while it is in the hand, to be shown.
    pub fn landing(&self) -> Option<motion::R> {
        let Some(Held::Move { id, from, .. }) = &self.held else { return None };
        let i = self.index(*id).filter(|i| self.tiled() && !self.wins[*i].loose)?;
        let far = (self.pointer.0 - from.0).abs() > self.geo.cw * 2 || (self.pointer.1 - from.1).abs() > self.geo.ch * 2;
        self.land(self.wins[i].id, self.pointer).filter(|_| far).map(|l| self.px(l.2))
    }
    /// The line at this side of a window goes where the hand is.
    fn pull(&mut self, id: u64, side: Side, p: (i32, i32)) {
        let c = &self.store.config.tiles;
        let (r, gap) = (c.around(self.area()), c.gap as i32);
        let Some(t) = &mut self.trees[self.space.min(3)] else { return };
        let Some(way) = t.line_at(id, side) else { return };
        let Some((_, across, r)) = t.lines(r, gap, vec![]).into_iter().find(|l| l.0 == way) else { return };
        let (cw, ch) = (self.geo.cw as f32, self.geo.ch as f32);
        let part = if across { (p.0 as f32 / cw - r.0 as f32) / r.2 as f32 } else { (p.1 as f32 / ch - r.1 as f32) / r.3 as f32 };
        t.pull(&way, part);
        self.settle();
    }
    /// The nearest line goes a little that way.
    pub fn nudge(&mut self, id: u64, side: Side) {
        let other = match side {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
            Side::Above => Side::Below,
            Side::Below => Side::Above,
        };
        let by = if matches!(side, Side::Left | Side::Above) { -0.03 } else { 0.03 };
        self.reshape(|t| {
            if let Some(way) = t.line_at(id, side).or(t.line_at(id, other)) {
                t.pull_by(&way, by);
            }
        });
    }
    /// A tile begins to float, or finds a place among the others again.
    pub fn loosen(&mut self, id: u64) {
        let Some(i) = self.index(id).filter(|_| self.tiled()) else { return };
        self.wins[i].loose = !self.wins[i].loose;
        cue(Cue::Drop);
        if self.wins[i].loose {
            let (x, y, w, h) = self.area();
            self.wins[i].before = None;
            self.settle();
            if let Some(i) = self.index(id) {
                self.put(i, (x + w / 5, y + h / 6, w * 3 / 5, h * 2 / 3));
            }
        } else {
            self.settle();
        }
    }
    /// Another arrangement, for the windows that are there and those to come.
    pub fn lay_all(&mut self, way: &str) {
        self.set("tiles.way", way.into());
        let n = self.space.min(3);
        if let Some(t) = self.trees[n].take() {
            let all: Vec<u64> = t.ids().into_iter().filter(|i| *i != crate::tiles::FREE).collect();
            self.trees[n] = if way == "split" { Some(t) } else { Node::laid(way, &all, 0.6) };
        }
        self.settle();
    }
    pub fn keep_layout(&mut self, name: &str) {
        let Some(t) = self.tree() else { return };
        let t = t.write(&|i| self.called(i).map_or("free".into(), |c| c.1));
        self.store.put("tiles.layouts", name, Some(t.into()));
        self.tell(format!("{name} is kept, with its apps"));
    }
    /// The windows as they were then; what is missing is opened.
    pub fn wear_layout(&mut self, name: &str) {
        let Some(t) = self.store.config.tiles.layouts.get(name).cloned() else { return };
        let mut words = vec![];
        if Node::read(&t, &mut |w| {
            words.push(w.to_string());
            1
        })
        .is_none()
        {
            return self.tell("This layout cannot be read");
        }
        if !self.tiled() {
            self.set("windows.layout", "tiles".into());
        }
        self.set("tiles.way", "split".into());
        let keys = self.front().map(|i| self.wins[i].id);
        let (space, most) = (self.space, self.store.config.tiles.most);
        self.store.config.tiles.most = 0;
        let mut used: Vec<u64> = vec![];
        for w in &words {
            let free = |d: &Desk, here: bool| d.wins.iter().find(|x| x.icon == *w && !used.contains(&x.id) && (x.space == space && !x.hidden) == here).map(|x| x.id);
            let id = if w == "free" {
                None
            } else if let Some(id) = free(self, true) {
                Some(id)
            } else {
                let app = self.store.config.apps.iter().find(|a| a.1.icon == *w).map(|a| (a.0.clone(), alone(&a.1.command)));
                match (app, free(self, false)) {
                    // of this there is only one, so it comes here
                    (Some((_, true)), Some(id)) => {
                        if let Some(i) = self.index(id) {
                            (self.wins[i].space, self.wins[i].hidden) = (space, false);
                        }
                        Some(id)
                    }
                    (Some((app, _)), _) => {
                        let last = self.ids;
                        self.run_app(&app);
                        (self.ids > last && self.index(self.ids).is_some()).then_some(self.ids)
                    }
                    _ => None,
                }
            };
            if let Some(i) = id.and_then(|id| self.index(id)) {
                self.wins[i].loose = false;
            }
            used.push(id.unwrap_or(crate::tiles::FREE));
        }
        self.store.config.tiles.most = most;
        let mut ids = used.into_iter();
        let mut tree = Node::read(&t, &mut |_| ids.next().unwrap_or(crate::tiles::FREE));
        if self.store.config.tiles.close != "keep" {
            tree = tree.and_then(|t| t.without(crate::tiles::FREE));
        }
        self.trees[space.min(3)] = tree;
        if let Some(k) = keys {
            self.raise(k);
        }
        self.settle();
    }

    /// Something is on its way by itself.
    pub fn moving(&self) -> bool {
        self.moving_in()
            || !self.hops.is_empty()
            || self.press.is_some()
            || self.dock_spots() != self.spots
            || (self.swell - self.swell_to()).abs() > 0.
            || self.soft.is_some_and(|t| t.elapsed().as_millis() >= SHARP)
    }
    /// The same, without what happens in the dock alone.
    fn moving_in(&self) -> bool {
        let young = |t: Instant, ms: f32| motion::part(t, ms) < 1.;
        !self.comes.is_empty()
            || self.turning.is_some()
            || self.glides.borrow().values().any(|g| young(g.2, g.3))
            || self.scenes()
            || !self.ghosts.is_empty()
            || !self.sparks.is_empty()
            || !self.flips.is_empty()
            || self.press.as_ref().is_some_and(|p| !matches!(p.0, Act::Dock(_)))
            || self.slide.is_some()
            || self.lively() && self.mode.panel() != 0 && young(self.panel_since, 420.)
            || self.lively() && self.note.as_ref().is_some_and(|n| young(n.1, motion::PANEL))
            || (self.wins.iter().any(|w| w.off != (0, 0))
                && !matches!(self.held, Some(Held::Move { .. })))
    }

    /// The new pictures of pages take the place of the old ones. Not, if something lies on one of them, or it is of
    /// another size.
    fn roll_film(&mut self, low: bool) -> bool {
        let alone = self.alone();
        let (films, c) = match &mut self.stage {
            Some(s) if low => (s.films.clone(), &mut s.c),
            None if low => return false,
            _ => (self.films.clone(), &mut self.canvas),
        };
        for w in self.wins.iter().enumerate().filter(|(i, w)| alone.map_or(!w.hidden && w.space == self.space, |a| a == *i)).map(|w| w.1) {
            let Inside::Web(p) = &w.inside else { continue };
            let Some(f) = p.view() else { return false };
            let Some(o) = films.iter().find(|f| f.0 == w.id).and_then(|k| c.photos.get_mut(k.1)) else { return false };
            if (f.w, f.h) != (o.w, o.h) {
                return false;
            }
            (o.rgb, o.quick) = (f.rgb.clone(), f.quick);
        }
        true
    }
    /// Nothing but the dock moves or is pointed at.
    fn only_dock(&self) -> bool {
        matches!(self.mode, Mode::Plain | Mode::Dock { .. }) && self.ring.is_none() && self.front().is_none_or(|i| self.plays(self.wins[i].id).is_none())
    }
    /// Pages wait to be drawn finely again.
    pub fn soon(&self) -> bool {
        self.soft.is_some()
            || self.loading()
            || self.looped
            || self.looping()
            || self.wins.iter().any(|w| matches!(&w.inside, Inside::Files(f) if f.waits()) || matches!(&w.inside, Inside::Web(p) if p.waits()))
    }
    fn loading(&self) -> bool {
        self.here().iter().any(|i| matches!(&self.wins[*i].inside, Inside::Web(p) if p.busy))
    }
    fn swell_to(&self) -> f32 {
        let on = matches!(self.over, Some(Act::Dock(_) | Act::Tray))
            && self.hand.elapsed().as_secs() < 4 // after a tap no pointer goes away again
            && self.store.config.dock.grow > 0
            && self.lively()
            && matches!(self.held, None | Some(Held::Icon { on: false, .. }))
            && self.dock_seen();
        on as u8 as f32
    }
    fn fit_pages(&mut self) {
        if matches!(self.held, Some(Held::Size { .. })) {
            return;
        }
        let (g, zoom, focus) = (self.geo, self.store.config.web.zoom, self.focus);
        let (space, sliding) = (self.space, self.slide.is_some());
        let wing = (self.staged() && !sliding).then(|| self.wings.on[space.min(3)]);
        let Some(b) = &mut self.browser else { return };
        let c = self.store.config.web.clone();
        for w in &mut self.wins {
            if let Some(k) = &mut w.rack {
                k.fit(&c);
            }
            let (_, _, pw, ph) = crate::draw::page(w, &g, focus == Some(w.id));
            let away = (w.hidden || w.space != space && !sliding || wing.is_some_and(|n| n != w.wing)) && focus != Some(w.id);
            if let Inside::Web(p) = &mut w.inside {
                if away {
                    b.doze(p);
                    continue;
                }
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
        if self.turning.is_some() {
            self.turn_colors();
        }
        // only what a shell writes: the pictures stay as they are
        let calm = self.geo.pixels && !self.dirty && !self.moving_in() && self.paper.is_some();
        let still = calm && !self.rim && (self.written || self.paged) && !self.moving() && (!self.paged || self.roll_film(false));
        self.filmed = self.paged && still;
        // the windows are as they were, and only the dock moves above them
        self.low = calm && !self.written && self.stage.is_some() && (!self.paged || self.roll_film(true)) && !still;
        if !still && !self.low || self.written || still && self.paged && !self.roll_film(true) {
            self.stage = None;
        }
        (self.written, self.paged, self.rim) = (false, false, false);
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
        self.spread();
        let panel = self.mode.panel();
        if panel != self.panel {
            cue(if panel != 0 { Cue::Panel } else { Cue::Away });
            let (at, dy) = (self.panel_at.take(), if matches!(self.panel, 4..=6) { 6 } else { -6 });
            if self.panel != 0 {
                self.fade(at, 0, dy);
            }
            self.panel = panel;
            self.panel_since = Instant::now();
        }
        self.dirty = false;
        let (paper, own, full, p) = (self.store.config.paper(), self.store.config.web.look == "own", self.store.config.web.look == "desk", self.geo.p);
        let lively = self.lively();
        if let Some(b) = &mut self.browser {
            b.dress(web::Look { paper, pal: self.goal.0, own, full, p, lively }, Self::pages(&mut self.wins));
        }
        self.fit_pages();
        let pushed = matches!(self.held, Some(Held::Move { .. })) && self.browser.is_some();
        if pushed {
            self.soft = Some(Instant::now());
        } else if self.soft.is_some_and(|t| t.elapsed().as_millis() >= SHARP) {
            self.soft = None;
        }
        self.canvas.still = still;
        let t = Instant::now();
        let out = crate::draw::all(self, s, self.soft.is_some());
        crate::pace::took("picture", t);
        (self.canvas.still, self.filmed) = (false, false);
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

/// Of these programs there is never a second window.
fn alone(command: &str) -> bool {
    matches!(command, "@settings" | "@machine" | "@notes" | "@calendar" | "@reminders" | "@weather" | "@colors" | "@tiling" | "@music" | "@books" | "@github" | "@spotify" | "@whatsapp" | "@claude" | "@opencode" | "@store")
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
