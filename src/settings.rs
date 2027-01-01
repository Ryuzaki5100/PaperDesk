//! The pages of the settings: what stands in each row, and what its values are.

use crate::{canvas::WALLPAPERS, config::Store, keys::COMMANDS};
use toml::Value;

pub const TABS: [&str; 8] = ["Look", "Dock", "Bar", "Windows", "Shell", "Web", "Keys", "Files"];

pub enum Kind {
    /// one of these: what is written into the file, what is shown
    Choice(Vec<(Value, String)>),
    /// letters typed in
    Text,
    /// keys to be pressed
    Combo,
    Do(&'static str),
}
pub struct Row {
    pub path: String,
    pub name: String,
    pub line: String,
    pub kind: Kind,
}

fn pick(path: &str, name: &str, line: &str, v: &[(&str, &str)]) -> Row {
    let name_of = |b: &str| {
        if b.len() > 3 && b != "CAPITALS" && b.to_uppercase() == b {
            crate::desk::small(b)
        } else {
            b.to_string()
        }
    };
    let v = v
        .iter()
        .map(|(a, b)| (Value::from(*a), name_of(b)))
        .collect();
    Row {
        path: path.into(),
        name: name.into(),
        line: line.into(),
        kind: Kind::Choice(v),
    }
}
fn pick_number(path: &str, name: &str, line: &str, v: &[(i64, &str)]) -> Row {
    let v = v.iter().map(|(a, b)| (Value::from(*a), b.to_string())).collect();
    Row {
        path: path.into(),
        name: name.into(),
        line: line.into(),
        kind: Kind::Choice(v),
    }
}
fn yes(path: &str, name: &str, line: &str) -> Row {
    let v = vec![(true.into(), "Yes".into()), (false.into(), "No".into())];
    Row {
        path: path.into(),
        name: name.into(),
        line: line.into(),
        kind: Kind::Choice(v),
    }
}
fn number(path: &str, name: &str, line: &str, v: &[i64]) -> Row {
    let v = v.iter().map(|n| (Value::from(*n), n.to_string())).collect();
    Row {
        path: path.into(),
        name: name.into(),
        line: line.into(),
        kind: Kind::Choice(v),
    }
}

pub fn rows(tab: usize, s: &Store) -> Vec<Row> {
    let c = &s.config;
    let l = if c.paper() { "paper" } else { "night" };
    let at = |k: &str| format!("{l}.{k}");
    match tab {
        0 => {
            let all = c.colors();
            let hues: Vec<_> = all.iter().map(|h| (h.0.as_str(), h.1.as_str())).collect();
            let mut v = vec![
                pick(
                    "style",
                    "Look",
                    "keeps its own settings",
                    &[("night", "Night"), ("paper", "Paper")],
                ),
                pick(&at("color"), "Color", "one hue for everything", &hues),
            ];
            let typed = |k: &str, name: &str, line: &str| Row {
                path: at(k),
                name: name.into(),
                line: line.into(),
                kind: Kind::Text,
            };
            if c.look().color == "own" {
                v.push(typed("own", "My color", "as #ff7a3c: just type"));
            }
            v.push(pick(
                &at("wallpaper"),
                "Wallpaper",
                "behind the windows",
                &WALLPAPERS,
            ));
            if c.look().wallpaper == "picture" {
                v.push(typed("picture", "Picture", "~/a.png: just type"));
            }
            if c.look().wallpaper == "globe" {
                v.push(typed("word", "Word", "in the globe: just type"));
            }
            v.extend([
                pick(
                    &at("corners"),
                    "Corners",
                    "of windows, menus, dock",
                    &[("round", "Round"), ("square", "Square")],
                ),
                pick(
                    &at("letters"),
                    "Letters",
                    "in bars and titles",
                    &[("small", "Small"), ("capitals", "CAPITALS")],
                ),
                pick(
                    &at("title"),
                    "Title",
                    "its place in the bar",
                    &[("middle", "Middle"), ("left", "Left")],
                ),
                pick(
                    &at("buttons"),
                    "Buttons",
                    "close, hide, full",
                    &[("left", "Left"), ("right", "Right")],
                ),
                pick(
                    &at("glass"),
                    "Glass",
                    "what lies below shines through",
                    &[("off", "Off"), ("panels", "Bar and menus"), ("all", "Everything")],
                ),
                yes(&at("shadow"), "Shadows", "under windows"),
                yes(&at("lines"), "Screen lines", "dark lines, as on a tube"),
            ]);
            v
        }
        1 => {
            let mut v = vec![
                pick(
                    "dock.show",
                    "Dock",
                    "at the edge: when pointed at",
                    &[
                        ("always", "Always"),
                        ("edge", "At the edge"),
                        ("never", "Hidden"),
                    ],
                ),
                pick(
                    "dock.place",
                    "Place",
                    "the edge it stands at",
                    &[("bottom", "Bottom"), ("left", "Left"), ("right", "Right")],
                ),
                yes("dock.frame", "Frame", "a field behind the icons"),
                pick_number(
                    "dock.grow",
                    "Grow",
                    "icons under the pointer",
                    &[(0, "Not at all"), (30, "A little"), (60, "Much"), (100, "Very much")],
                ),
                yes("dock.labels", "Names", "over the icon pointed at"),
            ];
            v.extend(
                c.apps
                    .iter()
                    .map(|(id, a)| yes(&format!("apps.{id}.dock"), &a.name, "stands in the dock")),
            );
            v
        }
        2 => vec![
            pick(
                "bar.clock",
                "Clock",
                "how it counts",
                &[("24", "24 hours"), ("12", "12 hours"), ("off", "None")],
            ),
            yes("bar.date", "Date", "beside the clock"),
            yes("bar.temperature", "Temperature", "of this machine"),
            yes("bar.load", "Load", "how busy it is"),
            yes("bar.spaces", "Spaces", "four dots, one for each"),
            yes("widgets.show", "Widgets", "on the desktop, at the right"),
            yes("widgets.weather", "Weather", "as a widget"),
            Row {
                path: "widgets.place".into(),
                name: "Town".into(),
                line: "for the weather: just type".into(),
                kind: Kind::Text,
            },
            pick("widgets.unit", "Degrees", "of the weather", &[("c", "Celsius"), ("f", "Fahrenheit")]),
            yes("widgets.calendar", "Calendar", "as a widget"),
            yes("widgets.reminders", "Reminders", "as a widget"),
            yes("widgets.machine", "Machine", "as a widget"),
        ],
        3 => vec![
            pick(
                "windows.layout",
                "Layout",
                "tiles: never one on another",
                &[("free", "Free"), ("tiles", "Tiles")],
            ),
            pick(
                "windows.movement",
                "Movement",
                "by pixels, or by letters",
                &[("smooth", "Smooth"), ("steps", "Steps")],
            ),
            yes("windows.snap", "Snap", "to edges, corners, the top"),
            yes("windows.zoom", "Animations", "windows, menus, dock, clicks"),
            pick(
                "windows.focus",
                "Focus",
                "which window is in front",
                &[("click", "Click"), ("pointer", "Pointer")],
            ),
            pick(
                "windows.opens",
                "New windows",
                "where they go",
                &[
                    ("steps", "In steps"),
                    ("side", "Side by side"),
                    ("full", "Full screen"),
                ],
            ),
        ],
        4 => vec![
            pick(
                "shell.colors",
                "Colors",
                "inside shells",
                &[
                    ("look", "As the look"),
                    ("dark", "Dark"),
                    ("light", "Light"),
                    ("desk", "Desk color"),
                ],
            ),
            pick(
                "shell.cursor",
                "Cursor",
                "until a program says",
                &[("block", "Block"), ("line", "Line"), ("low", "Low line")],
            ),
            number("shell.size", "Text size", "of new shells, in percent", &crate::letters::SIZES),
            number(
                "shell.history",
                "History",
                "lines to scroll back",
                &[1000, 5000, 20000, 100000],
            ),
            number(
                "shell.wheel",
                "Scrolling",
                "lines for each step",
                &[1, 2, 3, 5, 8],
            ),
            yes("shell.copy", "Copy", "as soon as text is marked"),
            Row {
                path: "shell.program".into(),
                name: "Program".into(),
                line: "nothing: your own shell".into(),
                kind: Kind::Text,
            },
        ],
        5 => {
            let typed = |k: &str, name: &str, line: &str| Row {
                path: k.into(),
                name: name.into(),
                line: line.into(),
                kind: Kind::Text,
            };
            vec![
                typed("web.start", "First page", "just type"),
                pick(
                    "web.search",
                    "Search",
                    "for words in the address",
                    &[
                        ("https://duckduckgo.com/?q=", "DuckDuckGo"),
                        ("https://www.google.com/search?q=", "Google"),
                        ("https://www.bing.com/search?q=", "Bing"),
                        ("https://en.wikipedia.org/w/index.php?search=", "Wikipedia"),
                    ],
                ),
                pick(
                    "web.look",
                    "Colors",
                    "of pages; photos keep theirs",
                    &[("theme", "As the look"), ("own", "Their own")],
                ),
                yes("web.ads", "Ads", "No: pages come sooner"),
                number("web.zoom", "Size", "of pages, in percent", &[50, 67, 80, 100, 125, 150, 200]),
                typed("web.extensions", "Extensions", "Firefox: as ublock-origin"),
                typed("web.program", "Program", "nothing: what is found"),
            ]
        }
        6 => {
            let mut v = vec![pick(
                "keys.main",
                "Main key",
                "what \"main\" below means",
                &[
                    ("alt", "Alt"),
                    ("cmd", "Cmd"),
                    ("ctrl+alt", "Ctrl+Alt"),
                    ("ctrl+shift", "Ctrl+Shift"),
                ],
            )];
            v.extend(COMMANDS.iter().map(|k| Row {
                path: format!("keys.shortcuts.{}", k.id),
                name: k.name.into(),
                line: "Enter, then the new keys".into(),
                kind: Kind::Combo,
            }));
            v
        }
        _ => vec![
            Row {
                path: "".into(),
                name: "Write as Nix".into(),
                line: "settings.nix, to copy".into(),
                kind: Kind::Do("nix"),
            },
            Row {
                path: "".into(),
                name: "Undo all of it".into(),
                line: "back to what Nix says".into(),
                kind: Kind::Do("reset"),
            },
        ],
    }
}

/// What a row shows as its value.
pub fn value(r: &Row, s: &Store) -> String {
    match &r.kind {
        Kind::Choice(v) => {
            let now = s.get(&r.path);
            v.iter()
                .find(|(a, _)| Some(a) == now)
                .map(|(_, b)| b.clone())
                .unwrap_or_else(|| match now {
                    Some(Value::String(s)) => s.clone(),
                    Some(v) => v.to_string(),
                    None => "?".into(),
                })
        }
        Kind::Text | Kind::Combo => match s.get(&r.path).and_then(|v| v.as_str()) {
            Some("") | None => "none".into(),
            Some(t) => t.into(),
        },
        Kind::Do(_) => "Enter".into(),
    }
}

pub fn step(r: &Row, s: &mut Store, by: i32) {
    if let Kind::Choice(v) = &r.kind {
        let n = v.len() as i32;
        let i = v
            .iter()
            .position(|(a, _)| Some(a) == s.get(&r.path))
            .map_or(0, |i| (i as i32 + by).rem_euclid(n));
        s.set(&r.path, v[i as usize].0.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_row_is_a_real_setting() {
        let d = std::env::temp_dir().join(format!("paperdesk-rows-{}", std::process::id()));
        let mut s = Store::open(d);
        for paper in ["night", "paper"] {
            s.set("style", paper.into());
            s.set(&format!("{paper}.wallpaper"), "globe".into());
            for t in 0..TABS.len() {
                for r in rows(t, &s) {
                    if let Kind::Choice(v) = &r.kind {
                        assert!(
                            v.iter().any(|(a, _)| Some(a) == s.get(&r.path)),
                            "{} has {:?}",
                            r.path,
                            s.get(&r.path)
                        );
                        for _ in 0..v.len() {
                            step(&r, &mut s, 1);
                        }
                    } else if !r.path.is_empty() {
                        assert!(s.get(&r.path).is_some(), "{}", r.path);
                    }
                }
            }
        }
    }
}
