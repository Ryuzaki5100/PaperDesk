//! The shop: what the desktop can have beside its own, each to be got and put away again with one click, and any
//! website as a program. What is put away is gone from dock and search; what it has kept stays for the next time.

use crate::{
    apps::{tell, App, Reply, Say},
    config,
    desk::{Act, Desk},
    draw::{entry, short, tool, tools, Pen, TOOLS},
    keys::{Code, CMD, CTRL, SHIFT},
    kit::{self, Roll},
    motion::{out, over, R},
    sound::{cue, Cue},
    theme::*,
};
use std::{cell::{Cell, RefCell}, collections::HashMap, time::Instant};

pub struct Ware {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    pub command: &'static str,
    pub line: &'static str,
    /// a program it cannot be without
    pub needs: &'static str,
}
const fn w(id: &'static str, name: &'static str, icon: &'static str, command: &'static str, line: &'static str, needs: &'static str) -> Ware {
    Ware { id, name, icon, command, line, needs }
}
/// Made for this desktop first, then websites that wear its clothes.
pub const WARES: [Ware; 25] = [
    w("d9b-claude", "Claude", "claude", "@claude", "Ask, write, build", "claude"),
    w("d9c-opencode", "OpenCode", "opencode", "@opencode", "Builds things", "opencode"),
    w("d7-github", "GitHub", "github", "@github", "Code and people", "gh"),
    w("d8-spotify", "Spotify", "spotify", "@spotify", "All the songs", ""),
    w("d9-whatsapp", "WhatsApp", "chat", "@whatsapp", "Your chats", ""),
    w("d6-music", "Music", "music", "@music", "Your own songs", "ffmpeg"),
    w("d6b-books", "Books", "books", "@books", "Reads and turns pages", ""),
    w("d2-notes", "Notes", "notes", "@notes", "What comes to mind", ""),
    w("d3-calendar", "Calendar", "calendar", "@calendar", "Days and dates", ""),
    w("d4-reminders", "Reminders", "reminders", "@reminders", "Rings in time", ""),
    w("d5-weather", "Weather", "partly", "@weather", "Sun, rain and wind", ""),
    w("x-youtube", "YouTube", "letter-Y", "https://www.youtube.com", "Films of everybody", ""),
    w("x-ytmusic", "YouTube Music", "letter-M", "https://music.youtube.com", "Songs and concerts", ""),
    w("x-gmail", "Gmail", "letter-G", "https://mail.google.com", "Your letters", ""),
    w("x-telegram", "Telegram", "letter-T", "https://web.telegram.org/k/", "Chats and channels", ""),
    w("x-discord", "Discord", "letter-D", "https://discord.com/app", "Talk in rooms", ""),
    w("x-slack", "Slack", "letter-S", "https://app.slack.com/client", "Talk at work", ""),
    w("x-reddit", "Reddit", "letter-R", "https://www.reddit.com", "Talk about all", ""),
    w("x-notion", "Notion", "letter-N", "https://www.notion.so", "Pages and lists", ""),
    w("x-chatgpt", "ChatGPT", "letter-C", "https://chatgpt.com", "Ask another one", ""),
    w("x-wikipedia", "Wikipedia", "letter-W", "https://en.wikipedia.org", "What people know", ""),
    w("x-x", "X", "letter-X", "https://x.com", "Short words, quickly", ""),
    w("x-linkedin", "LinkedIn", "letter-L", "https://www.linkedin.com", "Work and people", ""),
    w("x-netflix", "Netflix", "letter-F", "https://www.netflix.com", "Films in the evening", ""),
    w("x-maps", "Maps", "letter-A", "https://www.openstreetmap.org", "Where things are", ""),
];
const KINDS: [&str; 4] = ["All", "For this desktop", "Websites", "Here now"];

/// How a program that is missing comes onto the machine: in a shell, where one sees it.
pub fn fetch(program: &str) -> Say {
    let (attr, free) = match program { "claude" => ("claude-code", false), p => (p, true) };
    let nix = if free { format!("nix profile install nixpkgs#{attr}") } else { format!("NIXPKGS_ALLOW_UNFREE=1 nix profile install --impure nixpkgs#{attr}") };
    Say::Shell(format!("Getting {program}"), if kit::on_path("nix").is_some() { format!("echo 'This puts {program} on the machine.'; env {nix} && echo Done.") } else { format!("echo 'Please install {program} first: this machine has no nix.'") })
}
pub fn has(c: &config::Config, id: &str) -> bool {
    c.apps.get(id).is_some_and(|a| a.on)
}
fn app(name: &str, icon: &str, command: &str) -> toml::Value {
    toml::Value::try_from(config::App { name: name.into(), icon: icon.into(), command: command.into(), dock: true, on: true }).unwrap()
}
impl Desk {
    pub fn shop_get(&mut self, id: &str, name: &str, icon: &str, command: &str) {
        if self.store.config.apps.contains_key(id) {
            self.set(&format!("apps.{id}.on"), true.into());
            self.set(&format!("apps.{id}.dock"), true.into());
        } else {
            self.store.put("apps", id, Some(app(name, icon, command)));
            self.refreshed();
        }
        self.hop(icon);
        cue(Cue::Came);
        self.tell(format!("{name} is here"));
    }
    pub fn shop_drop(&mut self, id: &str) {
        let Some(a) = self.store.config.apps.get(id).cloned() else { return };
        self.close_all_of(&a);
        if config::Config::default().apps.contains_key(id) {
            self.set(&format!("apps.{id}.on"), false.into());
        } else {
            self.store.put("apps", id, None);
            self.refreshed();
        }
        cue(Cue::Paper);
        self.tell(format!("{} is put away", a.name));
    }
}

pub struct Shop {
    kind: usize,
    at: usize,
    typed: String,
    roll: Roll,
    opened: Instant,
    /// since when one is coming, or going
    moves: RefCell<HashMap<String, (bool, Instant)>>,
    across: Cell<usize>,
    /// what is on the desktop now, as of the last look
    here: RefCell<Vec<(String, config::App)>>,
}
struct Card {
    id: String,
    name: String,
    icon: String,
    command: String,
    line: String,
    needs: &'static str,
}
const COMING: f32 = 900.;
fn letter(name: &str) -> String {
    format!("letter-{}", name.chars().find(|c| c.is_ascii_alphanumeric()).unwrap_or('W').to_ascii_uppercase())
}
/// An address somebody has typed becomes a program.
fn site(t: &str) -> Option<Card> {
    let t = t.trim();
    if t.contains(' ') || !t.contains('.') || t.len() < 4 || t.ends_with('.') {
        return None;
    }
    let url = if t.contains("://") { t.to_string() } else { format!("https://{t}") };
    if !url.starts_with("http") {
        return None;
    }
    let host = url.split("//").nth(1)?.split(['/', ':', '?']).next()?.trim_start_matches("www.").to_lowercase();
    let word = host.split('.').rev().nth(1)?;
    let name: String = word.chars().take(1).flat_map(|c| c.to_uppercase()).chain(word.chars().skip(1)).collect();
    let id: String = format!("x-{}", host.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>());
    Some(Card { id, icon: letter(&name), name, command: url, line: host, needs: "" })
}

impl Shop {
    pub fn new() -> Shop {
        Shop { kind: 0, at: 0, typed: String::new(), roll: Roll::default(), opened: Instant::now(), moves: Default::default(), across: Cell::new(2), here: Default::default() }
    }
    fn here(&self, id: &str) -> bool {
        self.here.borrow().iter().any(|a| a.0 == id && a.1.on)
    }
    fn cards(&self) -> Vec<Card> {
        let t = self.typed.to_lowercase();
        let mut v: Vec<Card> = WARES.iter().enumerate()
            .filter(|(_, a)| match self.kind { 1 => a.command.starts_with('@'), 2 => !a.command.starts_with('@'), 3 => self.here(a.id), _ => true })
            .map(|(_, a)| Card { id: a.id.into(), name: a.name.into(), icon: a.icon.into(), command: a.command.into(), line: a.line.into(), needs: a.needs })
            .collect();
        // those one has made oneself
        for (id, a) in self.here.borrow().iter().filter(|a| a.0.starts_with("x-") && a.1.on && WARES.iter().all(|w| w.id != a.0)) {
            if self.kind != 1 {
                v.push(Card { id: id.clone(), name: a.name.clone(), icon: a.icon.clone(), command: a.command.clone(), line: crate::web::short(&a.command, 24), needs: "" });
            }
        }
        v.retain(|c| t.is_empty() || c.name.to_lowercase().contains(&t) || c.line.to_lowercase().contains(&t));
        if let Some(s) = site(&self.typed).filter(|s| v.iter().all(|c| c.id != s.id && c.command != s.command)) {
            v.insert(0, s);
        }
        v
    }
    /// Get it, or open it.
    fn take(&mut self, n: usize) -> Reply {
        let c = self.cards().into_iter().nth(n)?;
        self.at = n;
        if self.here(&c.id) {
            return Some(Say::Do(Box::new(move |d| d.run_app(&c.id))));
        }
        if self.moves.borrow().get(&c.id).is_some_and(|m| m.0) {
            return None;
        }
        cue(Cue::Press);
        self.moves.borrow_mut().insert(c.id, (true, Instant::now()));
        None
    }
    fn drop(&mut self, n: usize) -> Reply {
        let c = self.cards().into_iter().nth(n).filter(|c| self.here(&c.id))?;
        self.at = n;
        self.moves.borrow_mut().insert(c.id.clone(), (false, Instant::now()));
        Some(Say::Do(Box::new(move |d| d.shop_drop(&c.id))))
    }
}
const GET: usize = 100;
const AWAY: usize = 200;
const CARD: usize = 300;

impl App for Shop {
    fn least(&self) -> (i32, i32) {
        (210, 120)
    }
    fn since(&self) -> Option<Instant> {
        let m = self.moves.borrow().values().map(|m| m.1).max();
        Some(self.opened.max(self.roll.since()).max(m.unwrap_or(self.opened)))
    }
    fn news(&mut self) -> Reply {
        // what has come all the way
        let id = self.moves.borrow().iter().find(|(_, m)| m.0 && m.1.elapsed().as_millis() as f32 >= COMING).map(|m| m.0.clone());
        if let Some(id) = id {
            self.moves.borrow_mut().remove(&id);
            let c = self.cards().into_iter().find(|c| c.id == id).or_else(|| WARES.iter().find(|w| w.id == id).map(|a| Card { id: a.id.into(), name: a.name.into(), icon: a.icon.into(), command: a.command.into(), line: String::new(), needs: a.needs }))?;
            return Some(Say::Do(Box::new(move |d| d.shop_get(&c.id, &c.name, &c.icon, &c.command))));
        }
        self.moves.borrow_mut().retain(|_, m| m.0 || m.1.elapsed().as_millis() < 600);
        None
    }
    fn dances(&self) -> bool {
        self.moves.borrow().values().any(|m| m.0)
    }
    fn draw(&self, p: &mut Pen, id: u64, (x, y, w, h): R, front: bool) {
        *self.here.borrow_mut() = p.d.store.config.apps.iter().map(|(k, a)| (k.clone(), a.clone())).collect();
        let (plain, quiet, soft, line, ink) = (p.c.plain(), p.quiet(), p.soft(), p.line(), p.ink());
        tools(p, (x, y, w));
        let mut tx = x + 5;
        for (k, t) in KINDS.iter().enumerate() {
            let tw = p.c.wide(t) + 9;
            if tx + tw > x + w - 4 {
                break;
            }
            tool(p, id, k, tx, y, t, k == self.kind);
            tx += tw + 4;
        }
        let y0 = y + TOOLS;
        entry(p, (x + 6, y0 + 5, w - 12), &self.typed, "Look for something, or write any website's address", front);
        let (top, room) = (y0 + 25, h - TOOLS - 25);
        let cards = self.cards();
        let (ch, n) = (if plain { 32 } else { 46 }, ((w - 8) / 172).max(1) as usize);
        self.across.set(n);
        let cw = (w - 8) / n as i32;
        let rows = cards.len().div_ceil(n) as i32;
        let down = self.roll.fit(rows * ch + 6, room);
        if front && !cards.is_empty() {
            let at = self.at.min(cards.len() - 1);
            let (cx, cy) = (x + 4 + (at % n) as i32 * cw, top + (at / n) as i32 * ch - down);
            let (gx, gy) = (p.glide((id, "card x"), cx as f32, 130.), p.glide((id, "card y"), cy as f32, 130.));
            crate::page::band(p, (gx as i32 + 1, gy as i32, cw - 3, ch - 3), (x, top, w, room), ink);
            crate::page::band(p, (gx as i32 + 2, gy as i32 + 1, cw - 5, ch - 5), (x, top, w, room), GROUND);
        }
        for (k, c) in cards.iter().enumerate() {
            let (cx, cy) = (x + 4 + (k % n) as i32 * cw, top + (k / n) as i32 * ch - down);
            if cy + ch < top || cy > top + room {
                continue;
            }
            let come = out(p.part(self.opened, 240., k.min(12) as f32 * 30.));
            if come <= 0. {
                continue;
            }
            let cy = cy + ((1. - come) * 14.) as i32;
            let clip = (x, top, w, room);
            let whole = cy >= top - 1 && cy + ch - 4 <= top + room;
            p.touch((cx, cy.max(top), cw, (cy + ch).min(top + room) - cy.max(top)), id, CARD + k);
            let over_it = [CARD, GET, AWAY].iter().any(|b| p.over(id, b + k));
            if over_it {
                crate::page::band(p, (cx + 2, cy + 1, cw - 5, ch - 5), clip, soft);
            }
            let (here, moving) = (self.here(&c.id), self.moves.borrow().get(&c.id).copied());
            if !whole {
                continue;
            }
            let mut tx = cx + 8;
            if !plain {
                // it comes down from above, and settles
                let t = moving.filter(|m| m.0).map(|m| m.1.elapsed().as_secs_f32() * 1000. / COMING);
                let (mut size, mut dy) = (32, 0);
                if let Some(t) = t {
                    dy = -((t * 9.).sin().abs() * 5. * (1. - t)) as i32;
                }
                if let Some(m) = moving.filter(|m| !m.0) {
                    let t = (m.1.elapsed().as_secs_f32() / 0.35).min(1.);
                    size = (32. * (1. - t * 0.5 * (1. - over(t)).abs().min(1.))) as i32;
                }
                let step = if over_it || t.is_some() { Some((p.d.begun.elapsed().as_millis() / 90) as i32) } else { None };
                p.icon_film(cx + 6 + (32 - size) / 2, cy + 4 + dy + (32 - size) / 2, size, &c.icon, step);
                tx = cx + 46;
            }
            let missing = !c.needs.is_empty() && kit::have(c.needs).is_none();
            let (word, n) = if here { ("Open", GET) } else { ("Get", GET) };
            let bw = 36;
            let bx = cx + cw - bw - 9;
            let t = short(p, &c.name, bx - tx - 4);
            p.c.text(tx, cy + if plain { 0 } else { 9 }, &t, TOP);
            let under = if missing && here { format!("needs {}", c.needs) } else { c.line.clone() };
            let t = short(p, &under, bx - tx - 4);
            p.c.text(tx, cy + if plain { 8 } else { 21 }, &t, quiet);
            if plain {
                p.c.text(bx, cy, word, ink);
                p.touch((bx, cy, bw, 8), id, n + k);
            } else if let Some(m) = moving.filter(|m| m.0) {
                // it fills as it comes
                let t = (m.1.elapsed().as_secs_f32() * 1000. / COMING).min(1.);
                p.c.field(bx, cy + 12, bw, 13, GROUND, line, p.round);
                for s in 0..(t * 8.) as i32 {
                    p.c.rect(bx + 3 + s * 4, cy + 15, 3, 7, if p.paper { TOP } else { SEL });
                }
            } else {
                let (o, d) = (p.over(id, n + k), (p.push(id, n + k) * 2.) as i32);
                let (fill, ink) = if here { (if o { soft } else { p.ground() }, if o { TOP } else { ink }) } else { (SEL, GROUND) };
                p.c.field(bx, cy + 12 + d, bw, 13 - d, fill, if o { TOP } else if here { line } else { SEL }, p.round);
                p.c.middle(bx, cy + 15 + d, bw, word, ink);
                p.touch((bx, cy + 9, bw, 19), id, n + k);
                if here && over_it {
                    let o = p.over(id, AWAY + k);
                    p.c.right(bx + bw - 1, cy + 29, "Remove", if o { TOP } else { quiet });
                    p.touch((bx - 4, cy + 27, bw + 8, 14), id, AWAY + k);
                }
            }
        }
        if cards.is_empty() {
            p.c.middle(x, top + room / 2, w, "Nothing like that. A website? Write its address", quiet);
        }
        let _ = Act::Nothing;
    }
    fn key(&mut self, c: Code, m: u8) -> Reply {
        let (n, all) = (self.across.get(), self.cards().len());
        let to = |v: usize| v.min(all.saturating_sub(1));
        match c {
            Code::Left => self.at = self.at.saturating_sub(1),
            Code::Right => self.at = to(self.at + 1),
            Code::Up => self.at = self.at.saturating_sub(n),
            Code::Down => self.at = to(self.at + n),
            Code::Tab => (self.kind, self.at) = ((self.kind + if m & SHIFT != 0 { 3 } else { 1 }) % 4, 0),
            Code::Enter => return self.take(self.at),
            Code::Delete => return self.drop(self.at),
            Code::Esc => self.typed.clear(),
            Code::Back => (_, self.at) = (self.typed.pop(), 0),
            Code::Char('u') if m & CTRL != 0 => self.typed.clear(),
            Code::Char(l) if m & (CTRL | CMD) == 0 => {
                self.typed.push(l);
                self.at = 0;
            }
            _ => {}
        }
        self.roll.show((self.at / n.max(1)) as i32 * 46, 46, 140);
        None
    }
    fn paste(&mut self, t: &str) {
        self.typed.push_str(t.trim());
        self.at = 0;
    }
    fn glides(&self) -> bool {
        true
    }
    fn wheel(&mut self, down: bool) {
        self.roll.by(if down { 46 } else { -46 });
    }
    fn click(&mut self, n: usize, _: (i32, i32), twice: bool) -> Reply {
        match n {
            _ if n < 4 => {
                cue(Cue::Slide);
                (self.kind, self.at, self.opened) = (n, 0, Instant::now());
                self.roll.jump(0);
            }
            _ if (GET..AWAY).contains(&n) => {
                let c = self.cards().into_iter().nth(n - GET)?;
                if !c.needs.is_empty() && kit::have(c.needs).is_none() && self.here(&c.id) {
                    return Some(fetch(c.needs));
                }
                return self.take(n - GET);
            }
            _ if (AWAY..CARD).contains(&n) => return self.drop(n - AWAY),
            _ if n >= CARD => {
                self.at = n - CARD;
                if twice {
                    return self.take(self.at);
                }
            }
            _ => {}
        }
        None
    }
    fn other(&mut self, n: usize, _: (i32, i32)) -> Reply {
        let c = self.cards().into_iter().nth(n % 100)?;
        tell(format!("{}: {}", c.name, if self.here(&c.id) { "Delete removes it" } else { c.command.as_str() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn any_website() {
        let s = site("www.nytimes.com/games").unwrap();
        assert_eq!((s.id.as_str(), s.name.as_str(), s.command.as_str(), s.icon.as_str()), ("x-nytimes-com", "Nytimes", "https://www.nytimes.com/games", "letter-N"));
        for t in ["", "music", "a b.c", "file://x.y", "x."] {
            assert!(site(t).is_none(), "{t}");
        }
    }
    #[test]
    fn each_once() {
        for (i, a) in WARES.iter().enumerate() {
            assert!(WARES[..i].iter().all(|b| b.id != a.id && b.command != a.command));
        }
    }
}
