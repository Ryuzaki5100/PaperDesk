//! What arrives from the terminal: keys, the mouse, pasted text; and what of it are shortcuts. Every command has an id,
//! so that its keys can be set in the settings or with Nix. Nothing in the desktop needs a mouse.

use base64::Engine;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Code {
    Char(char),
    Enter,
    Esc,
    Tab,
    Back,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    F(u8),
}
pub const SHIFT: u8 = 1;
pub const ALT: u8 = 2;
pub const CTRL: u8 = 4;
pub const CMD: u8 = 8;

#[derive(Clone, Debug, PartialEq)]
pub enum In {
    Key(Code, u8),
    /// buttons as the terminal says them, place in its own units, down or up
    Mouse(u32, i32, i32, bool),
    Paste(Vec<u8>),
    /// the last picture has arrived
    Ack,
    /// a character is so many pixels
    Cell(i32, i32),
}

pub struct Command {
    pub id: &'static str,
    pub name: &'static str,
    pub keys: &'static str,
}
const fn c(id: &'static str, name: &'static str, keys: &'static str) -> Command {
    Command { id, name, keys }
}
pub const COMMANDS: [Command; 43] = [
    c("search", "Search", "ctrl+space"),
    c("menu", "Open the menu", "f10"),
    c("dock", "Go to the dock", "main+o"),
    c("new", "New shell", "main+enter"),
    c("next", "Next window", "main+tab"),
    c("previous", "Window before", "main+shift+tab"),
    c("close", "Close window", "main+w"),
    c("hide", "Hide window", "main+m"),
    c("full", "Full screen", "main+shift+up"),
    c("focus", "Focus: only this", "main+z"),
    c("side", "All side by side", "main+shift+down"),
    c("left", "Left half", "main+shift+left"),
    c("right", "Right half", "main+shift+right"),
    c("tiles", "Tiles on or off", "main+x"),
    c("stage", "Stage on or off", "main+shift+z"),
    c("tiling", "How tiles behave", "main+shift+x"),
    c("below", "New shell below", "main+shift+enter"),
    c("beside", "New shell beside", ""),
    c("turn", "Turn a split", ""),
    c("even", "All tiles alike", ""),
    c("float", "Float above the tiles", "main+shift+g"),
    c("larger", "Larger text", "main+="),
    c("smaller", "Smaller text", "main+-"),
    c("plain", "Text as it was", "main+0"),
    c("arrange", "Move with arrows", "main+g"),
    c("space1", "Space 1", "main+1"),
    c("space2", "Space 2", "main+2"),
    c("space3", "Space 3", "main+3"),
    c("space4", "Space 4", "main+4"),
    c("send1", "Send to space 1", "main+shift+1"),
    c("send2", "Send to space 2", "main+shift+2"),
    c("send3", "Send to space 3", "main+shift+3"),
    c("send4", "Send to space 4", "main+shift+4"),
    c("control", "Control center", "main+i"),
    c("hear", "Hear the sound where I sit", ""),
    c("widgets", "Add a widget", "main+e"),
    c("play", "Play or pause music", "main+p"),
    c("settings", "Settings", "main+,"),
    c("keys", "All keys", "main+k"),
    c("look", "Night or paper", "main+y"),
    c("color", "Next color", "main+u"),
    c("leave", "Leave, keep running", "main+q"),
    c("quit", "Close everything", ""),
];

pub fn parse_combo(s: &str, main: &str) -> Option<(Code, u8)> {
    let s = s.trim().to_lowercase().replace("main", main);
    if s.is_empty() {
        return None;
    }
    let (mut mods, mut rest) = (0, s.as_str());
    while let Some((a, b)) = rest.split_once('+') {
        if b.is_empty() {
            break; // the key is + itself
        }
        mods |= match a {
            "shift" => SHIFT,
            "alt" | "option" => ALT,
            "ctrl" => CTRL,
            "cmd" | "super" => CMD,
            _ => return None,
        };
        rest = b;
    }
    let code = match rest {
        "enter" => Code::Enter,
        "esc" => Code::Esc,
        "tab" => Code::Tab,
        "backspace" => Code::Back,
        "space" => Code::Char(' '),
        "up" => Code::Up,
        "down" => Code::Down,
        "left" => Code::Left,
        "right" => Code::Right,
        "home" => Code::Home,
        "end" => Code::End,
        "pageup" => Code::PageUp,
        "pagedown" => Code::PageDown,
        "insert" => Code::Insert,
        "delete" => Code::Delete,
        k if k.chars().count() == 1 => Code::Char(k.chars().next()?),
        k => Code::F(
            k.strip_prefix('f')?
                .parse()
                .ok()
                .filter(|n| (1..=12).contains(n))?,
        ),
    };
    Some((code, mods))
}

pub fn write_combo(code: Code, mods: u8) -> String {
    let mut s = String::new();
    for (b, n) in [
        (CMD, "cmd+"),
        (CTRL, "ctrl+"),
        (ALT, "alt+"),
        (SHIFT, "shift+"),
    ] {
        if mods & b != 0 {
            s += n;
        }
    }
    s + &match code {
        Code::Char(' ') => "space".into(),
        Code::Char(c) => c.to_lowercase().to_string(),
        Code::F(n) => format!("f{n}"),
        Code::Back => "backspace".into(),
        c => format!("{c:?}").to_lowercase(),
    }
}

/// Shift and a figure may arrive as the sign above it; "main+shift+1" should still be found.
pub fn same(code: Code, mods: u8, want: (Code, u8)) -> bool {
    if let (Code::Char(a), Code::Char(b)) = (code, want.0) {
        if a.is_alphabetic() && a.to_lowercase().eq(b.to_lowercase()) {
            let up = if a.is_uppercase() { SHIFT } else { 0 };
            return mods | up == want.1;
        }
        if want.1 & SHIFT != 0 && b.is_ascii_digit() {
            let above = b")!@#$%^&*("[b as usize - 48] as char;
            return a == above && mods | SHIFT == want.1 || a == b && mods == want.1;
        }
    }
    // + lies over =, and some say so
    if (code, want.0) == (Code::Char('+'), Code::Char('=')) {
        return mods | SHIFT == want.1 | SHIFT;
    }
    code == want.0 && mods == want.1
}

/// Reads what the terminal sends; keeps the end of a piece that is not whole yet.
#[derive(Default)]
pub struct Reader {
    rest: Vec<u8>,
    paste: Option<Vec<u8>>,
}

impl Reader {
    /// An Esc that nothing follows is the key itself.
    pub fn waiting(&self) -> bool {
        self.rest == b"\x1b"
    }
    pub fn give_up(&mut self) -> Option<In> {
        if self.waiting() {
            self.rest.clear();
            return Some(In::Key(Code::Esc, 0));
        }
        None
    }

    pub fn read(&mut self, data: &[u8]) -> Vec<In> {
        self.rest.extend_from_slice(data);
        let b = std::mem::take(&mut self.rest);
        let (mut i, mut out) = (0, vec![]);
        while i < b.len() {
            if let Some(p) = &mut self.paste {
                let end = b"\x1b[201~";
                if let Some(n) = b[i..].windows(end.len()).position(|w| w == end) {
                    p.extend_from_slice(&b[i..i + n]);
                    i += n + end.len();
                    out.push(In::Paste(self.paste.take().unwrap()));
                } else {
                    let keep = b.len().saturating_sub(end.len() - 1).max(i);
                    p.extend_from_slice(&b[i..keep]);
                    self.rest = b[keep..].to_vec();
                    return out;
                }
                continue;
            }
            match piece(&b[i..]) {
                Piece::Whole(n, found) => {
                    i += n;
                    match found {
                        Found::In(x) => out.push(x),
                        Found::Paste => self.paste = Some(vec![]),
                        Found::Nothing => {}
                    }
                }
                Piece::Part => {
                    if b.len() - i < 8192 {
                        self.rest = b[i..].to_vec();
                    }
                    break;
                }
            }
        }
        out
    }
}

enum Found {
    In(In),
    Paste,
    Nothing,
}
enum Piece {
    Whole(usize, Found),
    Part,
}

fn plain(b: &[u8], alt: u8) -> Piece {
    use Piece::*;
    let key = |c, m| Found::In(In::Key(c, m | alt));
    match b[0] {
        13 | 10 => Whole(1, key(Code::Enter, 0)),
        9 => Whole(1, key(Code::Tab, 0)),
        127 | 8 => Whole(1, key(Code::Back, 0)),
        27 => Whole(1, key(Code::Esc, 0)),
        0 => Whole(1, key(Code::Char(' '), CTRL)),
        c @ 1..=26 => Whole(1, key(Code::Char((c + 96) as char), CTRL)),
        c @ 28..=31 => Whole(1, key(Code::Char((c + 64) as char), CTRL)),
        first => {
            let n = match first {
                0..=0x7f => 1,
                0xc0..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf7 => 4,
                _ => return Whole(1, Found::Nothing),
            };
            if b.len() < n {
                return Part;
            }
            match std::str::from_utf8(&b[..n])
                .ok()
                .and_then(|s| s.chars().next())
            {
                Some(c) => Whole(n, key(Code::Char(c), 0)),
                None => Whole(1, Found::Nothing),
            }
        }
    }
}

fn piece(b: &[u8]) -> Piece {
    use Piece::*;
    if b[0] != 27 {
        return plain(b, 0);
    }
    match b.get(1) {
        None => Part,
        Some(b'[') => {
            let Some(n) = b[2..].iter().position(|c| (0x40..=0x7e).contains(c)) else {
                return Part;
            };
            Whole(n + 3, csi(&b[2..n + 2], b[n + 2]))
        }
        Some(b'O') => match b.get(2) {
            None => Part,
            Some(c) => Whole(3, csi(b"", *c)),
        },
        Some(b'_') | Some(b'P') | Some(b']') => match b.windows(2).position(|w| w == b"\x1b\\") {
            Some(n) => Whole(n + 2, Found::Nothing),
            None => Part,
        },
        Some(27) => Whole(1, Found::In(In::Key(Code::Esc, 0))),
        Some(_) => match plain(&b[1..], ALT) {
            Whole(n, f) => Whole(n + 1, f),
            Part => Part,
        },
    }
}

fn csi(p: &[u8], end: u8) -> Found {
    let s = std::str::from_utf8(p).unwrap_or("");
    if let (Some(m), b'M' | b'm') = (s.strip_prefix('<'), end) {
        let v: Vec<i32> = m.split(';').filter_map(|x| x.parse().ok()).collect();
        return match v[..] {
            [b, x, y] => Found::In(In::Mouse(b as u32, x, y, end == b'M')),
            _ => Found::Nothing,
        };
    }
    let v: Vec<u32> = s
        .split(';')
        .map(|x| x.split(':').next().unwrap_or("").parse().unwrap_or(0))
        .collect();
    let mods = (v.get(1).copied().unwrap_or(1).max(1) - 1) as u8 & 15;
    let key = |c| Found::In(In::Key(c, mods));
    let first = v.first().copied().unwrap_or(0);
    match end {
        b'n' if s == "0" => Found::In(In::Ack),
        b't' if first == 6 && v.len() == 3 => Found::In(In::Cell(v[2] as i32, v[1] as i32)),
        b'A' => key(Code::Up),
        b'B' => key(Code::Down),
        b'C' => key(Code::Right),
        b'D' => key(Code::Left),
        b'H' => key(Code::Home),
        b'F' => key(Code::End),
        b'P' | b'Q' | b'S' => key(Code::F(end - b'O')),
        b'Z' => Found::In(In::Key(Code::Tab, SHIFT)),
        b'u' if !s.starts_with('?') => match first {
            13 | 57414 => key(Code::Enter),
            27 => key(Code::Esc),
            9 => key(Code::Tab),
            127 => key(Code::Back),
            c if c < 57344 => char::from_u32(c)
                .filter(|c| !c.is_control())
                .map_or(Found::Nothing, |c| key(Code::Char(c))),
            _ => Found::Nothing,
        },
        b'~' => match first {
            200 => Found::Paste,
            1 | 7 => key(Code::Home),
            4 | 8 => key(Code::End),
            2 => key(Code::Insert),
            3 => key(Code::Delete),
            5 => key(Code::PageUp),
            6 => key(Code::PageDown),
            n @ 11..=15 => key(Code::F(n as u8 - 10)),
            n @ 17..=21 => key(Code::F(n as u8 - 11)),
            n @ 23..=24 => key(Code::F(n as u8 - 12)),
            _ => Found::Nothing,
        },
        _ => Found::Nothing,
    }
}

/// A key as programs in a shell expect it.
pub fn for_shell(code: Code, mods: u8, app_cursor: bool) -> Vec<u8> {
    let mut out = vec![];
    let m = mods + 1;
    let letter = |c: char| {
        if m > 1 {
            format!("\x1b[1;{m}{c}")
        } else if app_cursor && !matches!(c, 'P'..='S') || matches!(c, 'P'..='S') {
            format!("\x1bO{c}")
        } else {
            format!("\x1b[{c}")
        }
    };
    let number = |n: u8| {
        if m > 1 {
            format!("\x1b[{n};{m}~")
        } else {
            format!("\x1b[{n}~")
        }
    };
    let s = match code {
        Code::Up => letter('A'),
        Code::Down => letter('B'),
        Code::Right => letter('C'),
        Code::Left => letter('D'),
        Code::Home => letter('H'),
        Code::End => letter('F'),
        Code::F(n @ 1..=4) => letter((b'O' + n) as char),
        Code::F(n) => number([15, 17, 18, 19, 20, 21, 23, 24][(n as usize - 5).min(7)]),
        Code::Insert => number(2),
        Code::Delete => number(3),
        Code::PageUp => number(5),
        Code::PageDown => number(6),
        Code::Tab if mods & SHIFT != 0 => "\x1b[Z".into(),
        _ => {
            if mods & ALT != 0 {
                out.push(27);
            }
            match code {
                Code::Enter => out.push(13),
                Code::Esc => out.push(27),
                Code::Tab => out.push(9),
                Code::Back => out.push(if mods & CTRL != 0 { 8 } else { 127 }),
                Code::Char(c)
                    if mods & CTRL != 0
                        && (c.is_ascii_alphabetic() || " @[\\]^_/?".contains(c)) =>
                {
                    out.push(match c {
                        ' ' => 0,
                        '/' => 31,
                        '?' => 127,
                        c => c.to_ascii_uppercase() as u8 & 31,
                    })
                }
                Code::Char(c) => out.extend(c.to_string().as_bytes()),
                _ => {}
            }
            return out;
        }
    };
    out.extend(s.as_bytes());
    out
}

pub fn base64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pieces_come_in_any_cut() {
        let all = b"a\x1b[<0;12;34M\x1b[1;4D\x1b[107;9u\x1b\r\x1b[200~x\x1by\x1b[201~\xc3\xa4\0\x1b[0n\x1b[6;32;16t";
        let whole = Reader::default().read(all);
        assert_eq!(
            whole,
            vec![
                In::Key(Code::Char('a'), 0),
                In::Mouse(0, 12, 34, true),
                In::Key(Code::Left, SHIFT | ALT),
                In::Key(Code::Char('k'), CMD),
                In::Key(Code::Enter, ALT),
                In::Paste(b"x\x1by".to_vec()),
                In::Key(Code::Char('ä'), 0),
                In::Key(Code::Char(' '), CTRL),
                In::Ack,
                In::Cell(16, 32),
            ]
        );
        for n in 1..all.len() {
            let mut r = Reader::default();
            let mut got = r.read(&all[..n]);
            got.extend(r.read(&all[n..]));
            assert_eq!(got, whole, "cut at {n}");
        }
    }
    #[test]
    fn every_command_has_keys_of_its_own() {
        for main in ["alt", "cmd", "ctrl+alt", "ctrl+shift"] {
            let all: Vec<_> = COMMANDS
                .iter()
                .filter(|c| !c.keys.is_empty())
                .map(|c| parse_combo(c.keys, main).expect(c.id))
                .collect();
            for (i, a) in all.iter().enumerate() {
                assert!(
                    !all[..i].contains(a) || main == "ctrl+shift",
                    "{main} {a:?}"
                );
                assert_eq!(parse_combo(&write_combo(a.0, a.1), main), Some(*a));
            }
        }
        assert!(same(
            Code::Char('!'),
            ALT,
            parse_combo("alt+shift+1", "").unwrap()
        ));
        assert!(same(
            Code::Char('W'),
            ALT,
            parse_combo("alt+shift+w", "").unwrap()
        ));
    }
    #[test]
    fn shells_get_what_they_know() {
        assert_eq!(for_shell(Code::Char('c'), CTRL, false), [3]);
        assert_eq!(for_shell(Code::Up, 0, true), b"\x1bOA");
        assert_eq!(for_shell(Code::Up, 0, false), b"\x1b[A");
        assert_eq!(for_shell(Code::Right, CTRL, true), b"\x1b[1;5C");
        assert_eq!(for_shell(Code::Char('b'), ALT, false), b"\x1bb");
        assert_eq!(for_shell(Code::F(5), 0, false), b"\x1b[15~");
    }
}
