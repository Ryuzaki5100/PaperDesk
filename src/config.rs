//! What can be set. Three layers, the later one wins:
//!   1. what the program brings along (`Config::default`)
//!   2. ~/.config/paperdesk/nix.toml       written by Nix (nix/home.nix), read only
//!   3. ~/.config/paperdesk/settings.toml  written by the desktop: only what was changed on this machine
//! `settings.nix` beside it is the third layer as Nix, to be copied into one's own configuration.

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::PathBuf, time::SystemTime};
use toml::Value;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Look {
    /// one of theme.rs, one of `themes`, or "own"
    pub color: String,
    pub own: String,
    pub wallpaper: String,
    /// for the wallpaper "picture": a PNG or JPEG
    pub picture: String,
    pub word: String,
    pub corners: String,
    pub title: String,
    pub letters: String,
    pub buttons: String,
    pub shadow: bool,
    pub lines: bool,
    /// what the ground shines through: off, panels (bar, dock, menus), or all, the shells as well
    pub glass: String,
    /// how much is seen through the glass, in percent: 50 is a good middle
    pub clear: i64,
    /// color: in the theme's colours; theme: in its one hue; lines: simple ones, as on the first desktops
    pub icons: String,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    pub icon: String,
    /// what a shell runs; "" is the shell itself, "@settings" and "@machine" are the desktop's own
    pub command: String,
    pub dock: bool,
    /// it is there; what was put away in the store is not
    #[serde(default = "yes")]
    pub on: bool,
}
fn yes() -> bool {
    true
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Dock {
    /// always, edge (when the pointer comes near) or never
    pub show: String,
    pub place: String,
    pub labels: bool,
    pub frame: bool,
    /// how much an icon grows under the pointer, in percent
    pub grow: i64,
    /// the apps' ids; those not named come after them
    pub order: Vec<String>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Bar {
    pub clock: String,
    pub date: bool,
    pub temperature: bool,
    pub load: bool,
    pub spaces: bool,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Windows {
    /// free, or tiles: every window finds its own place
    pub layout: String,
    pub movement: String,
    pub snap: bool,
    pub zoom: bool,
    /// icons show under the hand what they do
    pub icons: bool,
    pub focus: String,
    pub opens: String,
    /// one thing in the middle, all others small at the side
    pub stage: bool,
    /// left or right
    pub stage_at: String,
    /// how many wait there at most
    pub stage_most: i64,
}
/// What windows do that lie side by side.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Tiles {
    /// split: as one splits them; or by themselves as a grid, columns, rows, large (one, and the others beside it), spiral
    pub way: String,
    /// where a new one goes: auto (along the longer side), left, right, above, below
    pub next: String,
    /// of which one: focused, last, screen (all of them)
    pub beside: String,
    /// percent of the place for the new one
    pub share: i64,
    /// the new one gets the keys
    pub front: bool,
    /// neighbor: the next one grows; even: all share; keep: it stays free for the next window
    pub close: String,
    /// letting one go on another: edges (splits there, swaps in the middle), swap
    pub drop: String,
    /// between them and around them, in lines
    pub gap: i64,
    pub edge: i64,
    /// how wide one alone is, in percent
    pub alone: i64,
    /// then the next space is taken; 0: as many as one likes
    pub most: i64,
    /// icons of the windows that always float above
    pub float: Vec<String>,
    /// name = "h60(files,v50(shell,web))": h side by side, v one above the other, the percent of the first
    pub layouts: BTreeMap<String, String>,
}
impl Tiles {
    /// What is left inside the gap around.
    pub fn around(&self, (x, y, w, h): (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
        let e = self.edge.clamp(0, 8) as i32;
        (x + 2 * e, y + e, (w - 4 * e).max(20), (h - 2 * e).max(6))
    }
    /// The place of a single one.
    pub fn lonely(&self, (x, y, w, h): (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
        let n = w * self.alone.clamp(20, 100) as i32 / 100;
        (x + (w - n) / 2, y, n, h)
    }
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Shell {
    pub colors: String,
    pub cursor: String,
    pub history: i64,
    /// nvim in them takes the desktop's colours
    pub nvim: bool,
    /// of the letters in new shells, in percent of the terminal's own
    pub size: i64,
    pub copy: bool,
    pub wheel: i64,
    pub program: String,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Keys {
    /// how far everything scrolls for a turn of the wheel or a move of two fingers, in percent
    pub scroll: i64,
    /// what "main" stands for in the shortcuts
    pub main: String,
    /// a command (see keys.rs) and its keys, "" for none
    pub shortcuts: BTreeMap<String, String>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Web {
    /// the first page
    pub start: String,
    pub search: String,
    /// percent
    pub zoom: i64,
    /// desk: pages in the desktop's design; theme: only in its colours; own: as they are
    pub look: String,
    /// what follows one about and what is for sale
    pub ads: bool,
    /// pages may be heard
    pub sound: bool,
    /// nothing: the Firefox that is found, else a Chromium or Chrome
    pub program: String,
    /// the tabs stand beside the page (side), come when the hand does (hover), or are only reached by keys (none)
    pub tabs: String,
    /// left or right
    pub tabs_at: String,
    /// in our pixels
    pub tabs_wide: i64,
    /// a new one comes after the one in front, else at the end
    pub beside: bool,
    /// those of last time are there again; the pinned ones always are
    pub restore: bool,
    /// minutes until one nobody looks at goes to sleep; 0: never
    pub sleep: i64,
    /// what closing a pinned one does: sleep or close
    pub pinned: String,
    /// where pages go that want a window of their own: tab or here
    pub popups: String,
    /// pages one was on are offered under the address
    pub remember: bool,
    /// for Firefox: names from addons.mozilla.org, or files, with spaces between them
    pub extensions: String,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Folders {
    /// icons or list
    pub view: String,
}
/// What lies on the desktop itself.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Widgets {
    pub show: bool,
    /// these four only count until `items` has something in it: then that is what lies there
    pub weather: bool,
    pub calendar: bool,
    pub reminders: bool,
    pub machine: bool,
    pub items: Vec<Widget>,
    /// the weather of this town; nothing: nobody is asked
    pub place: String,
    /// c or f
    pub unit: String,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Widget {
    /// one of widgets.rs: weather, calendar, reminders, machine, clock, note, music, picture, github, pet
    pub kind: String,
    /// its place, in thousandths of the room there is; less than 0: in line at the right
    pub x: i64,
    pub y: i64,
    /// s, m or l
    pub size: String,
    /// glass, solid or none
    pub back: String,
    /// what a note says, which picture, which animal
    pub text: String,
}
impl Default for Widget {
    fn default() -> Self {
        Widget { kind: "clock".into(), x: -1, y: -1, size: "m".into(), back: "glass".into(), text: String::new() }
    }
}
impl Widgets {
    pub fn all(&self) -> Vec<Widget> {
        if !self.items.is_empty() {
            return self.items.clone();
        }
        let old = [("weather", self.weather), ("calendar", self.calendar), ("reminders", self.reminders), ("machine", self.machine)];
        old.into_iter().filter(|o| o.1).map(|o| Widget { kind: o.0.into(), ..Default::default() }).collect()
    }
}
/// The control center.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Center {
    /// compact: its fields are icons; expanded: they have words
    pub size: String,
    /// which ones, in this order; nothing: all there are
    pub tiles: Vec<Tile>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Tile {
    pub id: String,
    /// s: an icon, m: with words; nothing: as the control center is
    pub size: String,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Sound {
    /// of 100
    pub volume: i64,
    /// small sounds for clicks and whatever moves
    pub cues: bool,
    /// and how loud they are, of 100
    pub cue_volume: i64,
    /// the page with the sound, for whoever sits elsewhere, is there as soon as they come
    pub afar: bool,
    /// where the music lies
    pub folder: String,
}
/// A colour of one's own with a name: `core` is a lit dot, `glow` the light round it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Theme {
    pub name: String,
    pub core: String,
    pub glow: String,
    /// or a whole theme: sixteen colours as base16 has them, and one more that leads
    pub base: String,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Config {
    pub style: String,
    pub night: Look,
    pub paper: Look,
    pub dock: Dock,
    pub bar: Bar,
    pub windows: Windows,
    pub tiles: Tiles,
    pub shell: Shell,
    pub keys: Keys,
    pub web: Web,
    pub folders: Folders,
    pub widgets: Widgets,
    pub sound: Sound,
    pub center: Center,
    pub apps: BTreeMap<String, App>,
    pub themes: BTreeMap<String, Theme>,
}

impl Default for Config {
    fn default() -> Self {
        let app = |n: &str, i: &str, c: &str| App {
            name: n.into(),
            icon: i.into(),
            command: c.into(),
            dock: true,
            on: true,
        };
        Config {
            style: "night".into(),
            night: Look {
                color: "periwinkle".into(),
                own: "#ff7a3c".into(),
                wallpaper: "mountains".into(),
                picture: "".into(),
                word: "HELLO".into(),
                corners: "round".into(),
                title: "middle".into(),
                letters: "small".into(),
                buttons: "left".into(),
                shadow: true,
                lines: false,
                glass: "panels".into(),
                clear: 50,
                icons: "theme".into(),
            },
            paper: Look {
                color: "white".into(),
                own: "#ff7a3c".into(),
                wallpaper: "weave".into(),
                picture: "".into(),
                word: "hello".into(),
                corners: "square".into(),
                title: "middle".into(),
                letters: "small".into(),
                buttons: "left".into(),
                shadow: true,
                lines: false,
                glass: "panels".into(),
                clear: 50,
                icons: "theme".into(),
            },
            dock: Dock {
                show: "always".into(),
                place: "bottom".into(),
                labels: true,
                frame: true,
                grow: 60,
                order: vec![],
            },
            bar: Bar {
                clock: "24".into(),
                date: true,
                temperature: true,
                load: false,
                spaces: true,
            },
            windows: Windows {
                layout: "free".into(),
                movement: "smooth".into(),
                snap: true,
                zoom: true,
                icons: true,
                focus: "click".into(),
                opens: "center".into(),
                stage: false,
                stage_at: "left".into(),
                stage_most: 6,
            },
            tiles: Tiles {
                way: "split".into(),
                next: "auto".into(),
                beside: "focused".into(),
                share: 50,
                front: true,
                close: "neighbor".into(),
                drop: "edges".into(),
                gap: 0,
                edge: 0,
                alone: 100,
                most: 0,
                float: ["colors", "tiling"].map(String::from).to_vec(),
                layouts: BTreeMap::new(),
            },
            shell: Shell {
                colors: "look".into(),
                cursor: "block".into(),
                history: 5000,
                size: 100,
                nvim: true,
                copy: true,
                wheel: 3,
                program: "".into(),
            },
            keys: Keys {
                scroll: 100,
                main: "alt".into(),
                shortcuts: crate::keys::COMMANDS
                    .iter()
                    .map(|c| (c.id.to_string(), c.keys.to_string()))
                    .collect(),
            },
            web: Web {
                start: "https://duckduckgo.com".into(),
                search: "https://duckduckgo.com/?q=".into(),
                zoom: 100,
                look: "desk".into(),
                ads: false,
                sound: true,
                program: "".into(),
                extensions: "".into(),
                tabs: "side".into(),
                tabs_at: "left".into(),
                tabs_wide: 96,
                beside: true,
                restore: true,
                sleep: 20,
                pinned: "sleep".into(),
                popups: "tab".into(),
                remember: true,
            },
            folders: Folders { view: "icons".into() },
            widgets: Widgets {
                show: true,
                weather: true,
                calendar: true,
                reminders: true,
                machine: false,
                items: vec![],
                place: "".into(),
                unit: "c".into(),
            },
            center: Center { size: "compact".into(), tiles: vec![] },
            sound: Sound { volume: 80, cues: true, cue_volume: 50, afar: false, folder: "~/Music".into() },
            themes: BTreeMap::new(),
            // sorted by their id, which is the order in the dock
            apps: [
                ("a-files", app("Files", "files", "@files")),
                ("b-shell", app("Shell", "shell", "")),
                ("c-editor", app("Editor", "editor", "desk edit")),
                ("d-web", app("Web", "web", "@web")),
                ("d2-notes", app("Notes", "notes", "@notes")),
                ("d3-calendar", app("Calendar", "calendar", "@calendar")),
                ("d4-reminders", app("Reminders", "reminders", "@reminders")),
                ("d5-weather", App { dock: false, ..app("Weather", "partly", "@weather") }),
                ("d5b-colors", App { dock: false, ..app("Colors", "colors", "@colors") }),
                ("d5c-tiling", App { dock: false, ..app("Tiling", "tiling", "@tiling") }),
                ("d6-music", app("Music", "music", "@music")),
                ("d6b-books", app("Books", "books", "@books")),
                ("d7-github", app("GitHub", "github", "@github")),
                ("d8-spotify", app("Spotify", "spotify", "@spotify")),
                ("d9-whatsapp", app("WhatsApp", "chat", "@whatsapp")),
                ("d9b-claude", App { on: false, ..app("Claude", "claude", "@claude") }),
                ("d9c-opencode", App { on: false, ..app("OpenCode", "opencode", "@opencode") }),
                ("e-machine", app("Machine", "machine", "@machine")),
                ("e2-store", app("Store", "store", "@store")),
                ("f-settings", app("Settings", "settings", "@settings")),
                ("g-trash", app("Trash", "trash", "@trash")),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
        }
    }
}

impl Config {
    pub fn paper(&self) -> bool {
        self.style == "paper"
    }
    /// Every colour there is: id and name.
    pub fn colors(&self) -> Vec<(String, String)> {
        let mut v: Vec<_> = crate::theme::HUES
            .iter()
            .map(|h| (h.id.to_string(), h.name.to_string()))
            .collect();
        v.extend(self.themes.iter().map(|(k, t)| (k.clone(), t.name.clone())));
        v.push(("own".into(), "My own".into()));
        v
    }
    /// What the chosen colour is called, also if it is a whole theme.
    pub fn color_name(&self, id: &str) -> String {
        let whole = || crate::theme::schemes().iter().find(|s| s.0 == id).map(|s| s.1.to_string());
        self.colors().into_iter().find(|c| c.0 == id).map(|c| c.1).or_else(whole).unwrap_or(id.into())
    }
    pub fn scheme_of(&self, id: &str) -> Option<crate::theme::Scheme> {
        match self.themes.get(id) {
            Some(t) => crate::theme::Scheme::read(&t.base),
            None => crate::theme::schemes().iter().find(|s| s.0 == id).map(|s| s.2),
        }
    }
    /// The desktop's colours, and those of its shells.
    pub fn palette(&self) -> (crate::theme::Palette, crate::theme::Shell) {
        use crate::theme::*;
        let (mut p, s) = match self.scheme_of(&self.look().color) {
            Some(s) => {
                let p = worn(&s);
                (p, if matches!(self.shell.colors.as_str(), "look" | "desk") { inside(&s) } else { shell(&self.shell.colors, self.paper(), &p) })
            }
            None => {
                let p = palette(self.paper(), self.pair());
                (p, shell(&self.shell.colors, self.paper(), &p))
            }
        };
        p[TERM as usize] = s.bg;
        (p, s)
    }
    pub fn pair(&self) -> crate::theme::Pair {
        use crate::theme::{hex, hue, own};
        let l = self.look();
        if l.color == "own" {
            return hex(&l.own).map(own).unwrap_or_else(|| hue(""));
        }
        match self.themes.get(&l.color) {
            Some(t) => match (hex(&t.core), hex(&t.glow)) {
                (Some(a), Some(b)) => (a, b),
                (_, Some(b)) => own(b),
                (Some(a), _) => own(a),
                _ => hue(""),
            },
            None => hue(&l.color),
        }
    }
    pub fn look(&self) -> &Look {
        if self.paper() {
            &self.paper
        } else {
            &self.night
        }
    }
}

pub struct Store {
    pub dir: PathBuf,
    base: Value,
    pub now: Value,
    pub config: Config,
    seen: [Option<SystemTime>; 2],
    /// what went wrong with a file, to be shown
    pub trouble: Option<String>,
}

fn merge(under: &mut Value, over: Value) {
    match (under, over) {
        (Value::Table(a), Value::Table(b)) => {
            for (k, v) in b {
                match a.get_mut(&k) {
                    Some(old) => merge(old, v),
                    None => {
                        a.insert(k, v);
                    }
                }
            }
        }
        (a, b) => *a = b,
    }
}

/// What is in `now` and not the same in `base`.
fn difference(base: &Value, now: &Value) -> Option<Value> {
    match (base, now) {
        (Value::Table(a), Value::Table(b)) => {
            let t: toml::Table = b
                .iter()
                .filter_map(|(k, v)| match a.get(k) {
                    Some(old) => difference(old, v).map(|d| (k.clone(), d)),
                    None => Some((k.clone(), v.clone())),
                })
                .collect();
            (!t.is_empty()).then_some(Value::Table(t))
        }
        (a, b) => (a != b).then(|| b.clone()),
    }
}

impl Store {
    pub fn open(dir: PathBuf) -> Store {
        let base = Value::try_from(Config::default()).unwrap();
        let mut s = Store {
            dir,
            now: base.clone(),
            base,
            config: Config::default(),
            seen: [None; 2],
            trouble: None,
        };
        s.read();
        s
    }

    fn files(&self) -> [PathBuf; 2] {
        [self.dir.join("nix.toml"), self.dir.join("settings.toml")]
    }
    fn times(&self) -> [Option<SystemTime>; 2] {
        self.files()
            .map(|f| fs::metadata(f).and_then(|m| m.modified()).ok())
    }

    fn read(&mut self) {
        self.trouble = None;
        self.seen = self.times();
        let mut layers = vec![Value::try_from(Config::default()).unwrap()];
        for f in self.files() {
            let mut v = layers.last().unwrap().clone();
            if let Ok(text) = fs::read_to_string(&f) {
                let name = f.file_name().unwrap().to_string_lossy().to_string();
                match text.parse::<toml::Table>() {
                    Ok(t) => {
                        let mut tried = v.clone();
                        merge(&mut tried, Value::Table(t));
                        match tried.clone().try_into::<Config>() {
                            Ok(_) => v = tried,
                            Err(e) => self.trouble = Some(format!("{name}: {}", e.message())),
                        }
                    }
                    Err(e) => self.trouble = Some(format!("{name}: {}", e.message())),
                }
            }
            layers.push(v);
        }
        self.now = layers.pop().unwrap();
        self.base = layers.pop().unwrap();
        self.config = self.now.clone().try_into().unwrap_or_default();
    }

    /// Reads the files again if somebody else (Nix, an editor) has written them.
    pub fn refresh(&mut self) -> bool {
        if self.times() == self.seen {
            return false;
        }
        self.read();
        true
    }

    pub fn get(&self, path: &str) -> Option<&Value> {
        path.split('.').try_fold(&self.now, |v, k| v.get(k))
    }
    pub fn changed(&self, path: &str) -> bool {
        self.get(path) != path.split('.').try_fold(&self.base, |v, k| v.get(k))
    }

    pub fn set(&mut self, path: &str, value: Value) {
        let mut now = self.now.clone();
        let Some(v) = path.split('.').try_fold(&mut now, |v, k| v.get_mut(k)) else {
            return;
        };
        *v = value;
        if let Ok(c) = now.clone().try_into::<Config>() {
            self.now = now;
            self.config = c;
            self.save();
        }
    }

    /// The same for something that is not there yet; or takes it away.
    pub fn put(&mut self, table: &str, key: &str, value: Option<Value>) {
        let mut at = Some(&mut self.now);
        for k in table.split('.') {
            at = at.and_then(|v| v.get_mut(k));
        }
        if let Some(Value::Table(t)) = at {
            match value {
                Some(v) => _ = t.insert(key.into(), v),
                None => _ = t.remove(key),
            }
            if let Ok(c) = self.now.clone().try_into::<Config>() {
                self.config = c;
                self.save();
            }
        }
    }

    pub fn reset(&mut self) {
        self.now = self.base.clone();
        self.config = self.now.clone().try_into().unwrap_or_default();
        self.save();
    }

    fn mine(&self) -> toml::Table {
        match difference(&self.base, &self.now) {
            Some(Value::Table(t)) => t,
            _ => toml::Table::new(),
        }
    }

    fn save(&mut self) {
        // a file that could not be read is somebody's work: keep it
        let to = self.dir.join("settings.toml");
        if self
            .trouble
            .as_ref()
            .is_some_and(|t| t.starts_with("settings.toml"))
        {
            let _ = fs::rename(&to, self.dir.join("settings.toml.broken"));
        }
        let text = format!(
            "# Written by the desktop: only what was changed here. Everything else comes from Nix or the program.\n{}",
            toml::to_string(&self.mine()).unwrap_or_default()
        );
        let new = self.dir.join(".settings.toml.new");
        let done = fs::create_dir_all(&self.dir)
            .and_then(|_| fs::write(&new, text))
            .and_then(|_| fs::rename(&new, &to));
        self.trouble = done
            .err()
            .map(|e| format!("settings.toml cannot be written: {e}"));
        self.seen = self.times();
    }

    pub fn write_nix(&self) -> std::io::Result<PathBuf> {
        let to = self.dir.join("settings.nix");
        fs::create_dir_all(&self.dir)?;
        let body = nix(&Value::Table(self.mine()), 0);
        fs::write(
            &to,
            format!("# programs.paperdesk.settings = import ./settings.nix;\n{body}\n"),
        )?;
        Ok(to)
    }
}

fn nix(v: &Value, deep: usize) -> String {
    let pad = "  ".repeat(deep + 1);
    let quote = |s: &str| {
        let s = s
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace("${", "\\${")
            .replace('\n', "\\n");
        format!("\"{s}\"")
    };
    match v {
        Value::Table(t) => {
            let inner: String = t
                .iter()
                .map(|(k, v)| {
                    let plain = k.chars().enumerate().all(|(i, c)| {
                        c.is_ascii_alphabetic()
                            || c == '_'
                            || (i > 0 && (c.is_ascii_digit() || c == '-'))
                    });
                    let k = if plain && !k.is_empty() {
                        k.clone()
                    } else {
                        quote(k)
                    };
                    format!("{pad}{k} = {};\n", nix(v, deep + 1))
                })
                .collect();
            format!("{{\n{inner}{}}}", "  ".repeat(deep))
        }
        Value::Array(a) => format!(
            "[ {} ]",
            a.iter().map(|v| nix(v, deep)).collect::<Vec<_>>().join(" ")
        ),
        Value::String(s) => quote(s),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("paperdesk-{}-{n}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d
    }
    #[test]
    fn only_what_was_changed_is_written() {
        let d = dir("changed");
        fs::write(
            d.join("nix.toml"),
            "style = \"paper\"\n[paper]\ncolor = \"amber\"\n",
        )
        .unwrap();
        let mut s = Store::open(d.clone());
        assert_eq!(
            (s.config.style.as_str(), s.config.paper.color.as_str()),
            ("paper", "amber")
        );
        s.set("night.color", "green".into());
        s.set("paper.color", "red".into());
        s.set("paper.color", "amber".into()); // back to what Nix says
        let text = fs::read_to_string(d.join("settings.toml")).unwrap();
        assert!(
            text.contains("green") && !text.contains("amber") && !text.contains("style"),
            "{text}"
        );
        let again = Store::open(d.clone());
        assert_eq!(again.config, s.config);
        let n = fs::read_to_string(s.write_nix().unwrap()).unwrap();
        assert!(n.contains("night = {\n    color = \"green\";\n  };"), "{n}");
    }
    #[test]
    fn a_broken_file_is_kept_and_told() {
        let d = dir("broken");
        fs::write(d.join("settings.toml"), "style = [").unwrap();
        let mut s = Store::open(d.clone());
        assert!(s.trouble.is_some());
        s.set("style", "paper".into());
        assert_eq!(
            fs::read_to_string(d.join("settings.toml.broken")).unwrap(),
            "style = ["
        );
        assert_eq!(Store::open(d).config.style, "paper");
    }
    #[test]
    fn a_wrong_value_is_not_taken() {
        let d = dir("wrong");
        let mut s = Store::open(d);
        s.set("shell.history", "many".into());
        assert_eq!(s.config.shell.history, 5000);
    }
}
