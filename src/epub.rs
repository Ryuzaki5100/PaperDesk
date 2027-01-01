//! Books as files: an EPUB is a zip with pages of a website in it. This reads what it is called, its parts, its contents
//! and its pictures, and makes paragraphs out of the pages. Nothing in it is ever run or fetched from the net.

use crate::kit;
use flate2::read::DeflateDecoder;
use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
};

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
/// Nothing in a book is larger once it is unpacked.
const MOST: u64 = 48 << 20;

struct Zip {
    f: File,
    all: HashMap<String, (u16, u64, u64, u64)>,
}
impl Zip {
    fn open(p: &Path) -> Option<Zip> {
        let f = File::open(p).ok()?;
        let len = f.metadata().ok()?.len();
        let back = len.min(66_000);
        let mut end = vec![0; back as usize];
        f.read_exact_at(&mut end, len - back).ok()?;
        let at = end.windows(4).rposition(|w| w == b"PK\x05\x06")?;
        let e = end.get(at..at + 22)?;
        let (size, from) = (n32(e, 12), n32(e, 16));
        if size > len || size > 32 << 20 {
            return None;
        }
        let mut dir = vec![0; size as usize];
        f.read_exact_at(&mut dir, from).ok()?;
        let (mut all, mut d) = (HashMap::new(), &dir[..]);
        while d.len() >= 46 && d.starts_with(b"PK\x01\x02") {
            let (n, more) = (n16(d, 28) as usize, n16(d, 30) as usize + n16(d, 32) as usize);
            let Some(name) = d.get(46..46 + n) else { break };
            all.insert(String::from_utf8_lossy(name).to_string(), (n16(d, 10), n32(d, 20), n32(d, 24), n32(d, 42)));
            d = d.get(46 + n + more..).unwrap_or(&[]);
        }
        Some(Zip { f, all })
    }
    fn get(&self, name: &str) -> Option<Vec<u8>> {
        // some write their own names in another case than they are
        let e = self.all.get(name).or_else(|| self.all.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|e| e.1))?;
        let (way, packed, size, at) = *e;
        if size > MOST || packed > MOST {
            return None;
        }
        let mut head = [0; 30];
        self.f.read_exact_at(&mut head, at).ok()?;
        let from = at + 30 + n16(&head, 26) as u64 + n16(&head, 28) as u64;
        if from + packed > self.f.metadata().ok()?.len() {
            return None;
        }
        let mut b = vec![0; packed as usize];
        self.f.read_exact_at(&mut b, from).ok()?;
        match way {
            0 => Some(b),
            8 => {
                let mut v = vec![];
                DeflateDecoder::new(&b[..]).take(MOST).read_to_end(&mut v).ok()?;
                Some(v)
            }
            _ => None,
        }
    }
    fn text(&self, name: &str) -> Option<String> {
        let b = self.get(name)?;
        let wide = |f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
        Some(match b.as_slice() {
            [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
            [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
            b => String::from_utf8_lossy(b).trim_start_matches('\u{feff}').to_string(),
        })
    }
}
fn n16(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn n32(b: &[u8], i: usize) -> u64 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as u64
}

// marks ---------------------------------------------------------------------------------------------------------------
enum Tok<'a> {
    Open(String, &'a str, bool),
    Close(String),
    Text(&'a str),
}
/// The marks and the words between them; whatever is broken is passed over.
struct Toks<'a>(&'a str);
impl<'a> Iterator for Toks<'a> {
    type Item = Tok<'a>;
    fn next(&mut self) -> Option<Tok<'a>> {
        loop {
            let s = self.0;
            if s.is_empty() {
                return None;
            }
            let Some(r) = s.strip_prefix('<') else {
                let n = s.find('<').unwrap_or(s.len());
                self.0 = &s[n..];
                return Some(Tok::Text(&s[..n]));
            };
            let past = |end: &str| r.find(end).map_or("", |n| &r[n + end.len()..]);
            if r.starts_with("!--") {
                self.0 = past("-->");
                continue;
            }
            if let Some(t) = r.strip_prefix("![CDATA[") {
                let n = t.find("]]>").unwrap_or(t.len());
                self.0 = t.get(n + 3..).unwrap_or("");
                return Some(Tok::Text(&t[..n]));
            }
            if r.starts_with(['!', '?']) {
                self.0 = past(">");
                continue;
            }
            if !r.starts_with(|c: char| c.is_alphabetic() || c == '/') {
                // a "<" that is only meant as one
                let n = r.find('<').unwrap_or(r.len());
                self.0 = &r[n..];
                return Some(Tok::Text(&s[..n + 1]));
            }
            // a ">" in quotes does not end it
            let mut quote = None;
            let end = r.char_indices().find(|(_, c)| {
                match (quote, *c) {
                    (Some(q), c) if c == q => quote = None,
                    (None, '"' | '\'') => quote = Some(*c),
                    (None, '>') => return true,
                    _ => {}
                }
                false
            });
            let end = end.map_or(r.len(), |e| e.0);
            self.0 = r.get(end + 1..).unwrap_or("");
            let t = &r[..end];
            let (close, t) = t.strip_prefix('/').map_or((false, t), |t| (true, t));
            let n = t.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(t.len());
            let name = t[..n].rsplit(':').next().unwrap_or("").to_lowercase();
            return Some(if close { Tok::Close(name) } else { Tok::Open(name, &t[n..], t.ends_with('/')) });
        }
    }
}
/// What is written in a mark under this name, whatever stands before its colon.
fn attr(t: &str, name: &str) -> Option<String> {
    let mut t = t;
    loop {
        t = t.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        let eq = t.find('=')?;
        let key = t[..eq].trim();
        let r = t[eq + 1..].trim_start();
        let q = r.chars().next().filter(|c| matches!(c, '"' | '\''));
        let (v, rest) = match q {
            Some(q) => {
                let n = r[1..].find(q)?;
                (&r[1..1 + n], &r[n + 2..])
            }
            None => {
                let n = r.find(char::is_whitespace).unwrap_or(r.len());
                (&r[..n], &r[n..])
            }
        };
        let key = key.rsplit(char::is_whitespace).next().unwrap_or(key);
        if key.eq_ignore_ascii_case(name) || key.rsplit(':').next().is_some_and(|k| k.eq_ignore_ascii_case(name)) {
            return Some(plain(v));
        }
        t = rest;
    }
}
const LATIN: &str = "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest \
Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash Ugrave Uacute Ucirc Uuml Yacute THORN szlig \
agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave uacute ucirc uuml yacute thorn yuml";
/// Without the signs that stand for others.
fn plain(t: &str) -> String {
    let (mut out, mut t) = (String::with_capacity(t.len()), t);
    while let Some(i) = t.find('&') {
        out += &t[..i];
        t = &t[i + 1..];
        let n = t.bytes().take(12).position(|b| b == b';');
        let c = n.and_then(|n| match &t[..n] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            "hellip" => Some('…'),
            "lsquo" => Some('‘'),
            "rsquo" => Some('’'),
            "ldquo" => Some('“'),
            "rdquo" => Some('”'),
            "bull" => Some('•'),
            "ensp" | "emsp" | "thinsp" => Some(' '),
            e => match e.strip_prefix('#') {
                Some(d) => d.strip_prefix(['x', 'X']).map_or_else(|| d.parse().ok(), |h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32),
                None => LATIN.split_whitespace().position(|l| l == e).and_then(|i| char::from_u32(160 + i as u32)),
            },
        });
        match (c, n) {
            (Some(c), Some(n)) => {
                out.push(c);
                t = &t[n + 1..];
            }
            _ => out.push('&'),
        }
    }
    out + t
}
/// Where this leads, seen from that file: the file, and the place in it.
fn lead(from: &str, to: &str) -> (String, String) {
    let (to, place) = to.split_once('#').unwrap_or((to, ""));
    let mut b = vec![];
    let mut it = to.as_bytes().iter().copied();
    while let Some(c) = it.next() {
        let two = it.clone().take(2).map(|c| (c as char).to_digit(16)).collect::<Option<Vec<_>>>().filter(|d| d.len() == 2).map(|d| (d[0] * 16 + d[1]) as u8);
        b.push(match (c, two) {
            (b'%', Some(v)) => {
                it.nth(1);
                v
            }
            _ => c,
        });
    }
    let to = String::from_utf8_lossy(&b).to_string();
    if to.is_empty() {
        return (from.into(), place.into());
    }
    let mut way: Vec<&str> = if to.starts_with('/') { vec![] } else { from.split('/').collect() };
    way.pop();
    for s in to.split('/') {
        match s {
            "" | "." => {}
            ".." => _ = way.pop(),
            s => way.push(s),
        }
    }
    (way.join("/"), place.into())
}

// a part --------------------------------------------------------------------------------------------------------------
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Text,
    Head(u8),
    Quote,
    /// how deep, and what stands before it
    Item(u8, String),
    Code,
    /// its file, and how large it is
    Pic(PathBuf, i32, i32),
    Rule,
}
#[derive(Clone, Debug)]
pub struct Run {
    pub text: String,
    pub style: u8,
    /// a place in the book, as `file#place`, or an address
    pub link: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Block {
    pub kind: Kind,
    pub runs: Vec<Run>,
    pub middle: bool,
    /// its first letter, counted from the beginning of the part
    pub from: usize,
}
impl Block {
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}
#[derive(Default)]
pub struct Part {
    pub blocks: Vec<Block>,
    pub ids: HashMap<String, usize>,
    pub long: usize,
}
struct Maker<'a> {
    part: Part,
    file: &'a str,
    runs: Vec<Run>,
    kind: Kind,
    middle: bool,
    wait: Vec<String>,
    space: bool,
}
impl Maker<'_> {
    fn end(&mut self) {
        while let Some(r) = self.runs.last_mut() {
            let n = r.text.trim_end_matches([' ', '\n']).len();
            r.text.truncate(n);
            if n > 0 {
                break;
            }
            self.runs.pop();
        }
        self.space = true;
        let runs = std::mem::take(&mut self.runs);
        if !runs.is_empty() {
            self.put(self.kind.clone(), runs);
            // only the first line of a point has its sign
            if let Kind::Item(d, _) = self.kind {
                self.kind = Kind::Item(d, String::new());
            }
        }
    }
    fn put(&mut self, kind: Kind, runs: Vec<Run>) {
        let from = self.part.long;
        self.wait.drain(..).for_each(|i| _ = self.part.ids.insert(i, from));
        self.part.long += runs.iter().map(|r| r.text.chars().count()).sum::<usize>() + 1;
        self.part.blocks.push(Block { kind, runs, middle: self.middle, from });
    }
    fn say(&mut self, t: &str, style: u8, link: &Option<String>) {
        let code = self.kind == Kind::Code;
        let mut s = String::with_capacity(t.len());
        for c in t.chars() {
            match c {
                '\u{ad}' | '\u{200b}' | '\u{feff}' | '\r' => {}
                '…' => {
                    s += "...";
                    self.space = false;
                }
                c if c.is_whitespace() && !code => {
                    if !self.space {
                        s.push(' ');
                    }
                    self.space = true;
                }
                '\t' => s += "    ",
                c => {
                    s.push(c);
                    self.space = false;
                }
            }
        }
        if s.is_empty() {
            return;
        }
        let here: usize = self.part.long + self.runs.iter().map(|r| r.text.chars().count()).sum::<usize>();
        self.wait.drain(..).for_each(|i| _ = self.part.ids.insert(i, here));
        match self.runs.last_mut().filter(|r| r.style == style && r.link == *link) {
            Some(r) => r.text += &s,
            None => self.runs.push(Run { text: s, style, link: link.clone() }),
        }
    }
}
/// Paragraphs out of a page. `pic` says where a picture lies and how large it is.
fn part(t: &str, file: &str, mut pic: impl FnMut(&str) -> Option<(PathBuf, i32, i32)>) -> Part {
    let mut m = Maker { part: Part::default(), file, runs: vec![], kind: Kind::Text, middle: false, wait: vec![], space: true };
    let (mut skip, mut bold, mut italic, mut quote) = (None::<String>, 0i32, 0i32, 0i32);
    let mut link: Option<String> = None;
    let mut lists: Vec<Option<u32>> = vec![];
    let mut centers: Vec<(String, usize)> = vec![];
    let body = t.find("<body").unwrap_or(0);
    let rest = |quote: i32| if quote > 0 { Kind::Quote } else { Kind::Text };
    for k in Toks(&t[body..]) {
        if let Some(s) = &skip {
            if matches!(&k, Tok::Close(n) if n == s) {
                skip = None;
            }
            continue;
        }
        match k {
            Tok::Text(t) => {
                let t = plain(t);
                m.say(&t, if bold > 0 { BOLD } else { 0 } | if italic > 0 { ITALIC } else { 0 }, &link);
            }
            Tok::Open(n, a, alone) => {
                let block = matches!(n.as_str(), "p" | "div" | "section" | "article" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "blockquote" | "ul" | "ol" | "dl" | "dt" | "dd" | "tr" | "table" | "figure" | "figcaption" | "header" | "footer" | "aside" | "nav" | "pre" | "hr" | "body" | "img" | "image");
                if block {
                    m.end();
                }
                if let Some(i) = attr(a, "id").or_else(|| if n == "a" { attr(a, "name") } else { None }) {
                    m.wait.push(i);
                }
                if block && !alone && !matches!(n.as_str(), "img" | "image" | "hr") {
                    let c = attr(a, "class").unwrap_or_default().to_lowercase() + &attr(a, "style").unwrap_or_default().replace(' ', "");
                    if c.contains("center") || c.contains("centre") {
                        centers.push((n.clone(), 1));
                        m.middle = true;
                    } else if let Some(l) = centers.last_mut().filter(|l| l.0 == n) {
                        l.1 += 1;
                    }
                }
                match n.as_str() {
                    "script" | "style" | "head" | "title" | "template" | "audio" | "video" if !alone => skip = Some(n),
                    "b" | "strong" | "th" if !alone => bold += 1,
                    "i" | "em" | "cite" | "dfn" | "var" if !alone => italic += 1,
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => m.kind = Kind::Head(n.as_bytes()[1] - b'0'),
                    "blockquote" if !alone => {
                        quote += 1;
                        m.kind = Kind::Quote;
                    }
                    "pre" if !alone => m.kind = Kind::Code,
                    "ul" => lists.push(None),
                    "ol" => lists.push(Some(attr(a, "start").and_then(|s| s.parse().ok()).unwrap_or(1))),
                    "li" => {
                        let sign = match lists.last_mut() {
                            Some(Some(n)) => {
                                *n += 1;
                                format!("{}.", *n - 1)
                            }
                            _ => "•".into(),
                        };
                        m.kind = Kind::Item(lists.len().clamp(1, 5) as u8, sign);
                    }
                    "br" => {
                        if let Some(r) = m.runs.last_mut() {
                            r.text = r.text.trim_end_matches(' ').into();
                            r.text.push('\n');
                            m.space = true;
                        }
                    }
                    "td" if !m.runs.is_empty() => m.say("   ", 0, &None),
                    "hr" => m.put(Kind::Rule, vec![]),
                    "img" | "image" => {
                        if let Some((f, w, h)) = attr(a, "src").or_else(|| attr(a, "href")).and_then(|s| pic(&lead(m.file, &s).0)) {
                            m.put(Kind::Pic(f, w, h), vec![]);
                        }
                    }
                    "a" => {
                        link = attr(a, "href").map(|h| {
                            if h.contains("://") || h.starts_with("mailto:") {
                                return h;
                            }
                            let (f, p) = lead(m.file, &h);
                            format!("{f}#{p}")
                        })
                    }
                    _ => {}
                }
            }
            Tok::Close(n) => {
                match n.as_str() {
                    "b" | "strong" | "th" => bold = (bold - 1).max(0),
                    "i" | "em" | "cite" | "dfn" | "var" => italic = (italic - 1).max(0),
                    "a" => link = None,
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "pre" | "li" => {
                        m.end();
                        m.kind = if n != "li" && !lists.is_empty() { Kind::Item(lists.len().min(5) as u8, String::new()) } else { rest(quote) };
                    }
                    "blockquote" => {
                        m.end();
                        quote = (quote - 1).max(0);
                        m.kind = rest(quote);
                    }
                    "ul" | "ol" => {
                        m.end();
                        lists.pop();
                        m.kind = rest(quote);
                    }
                    "p" | "div" | "section" | "article" | "dt" | "dd" | "tr" | "table" | "figure" | "figcaption" | "header" | "footer" | "aside" | "nav" | "body" => m.end(),
                    _ => {}
                }
                if let Some(l) = centers.last_mut().filter(|l| l.0 == n) {
                    l.1 -= 1;
                    if l.1 == 0 {
                        centers.pop();
                        m.middle = !centers.is_empty();
                    }
                }
            }
        }
    }
    m.end();
    let long = m.part.long;
    m.wait.drain(..).for_each(|i| _ = m.part.ids.insert(i, long.saturating_sub(1)));
    m.part
}

// the whole -----------------------------------------------------------------------------------------------------------
pub struct Point {
    pub deep: u8,
    pub name: String,
    pub part: usize,
    pub place: String,
}
pub struct Book {
    zip: Zip,
    pub at: PathBuf,
    pub title: String,
    pub by: String,
    /// the files in the order they are read, and how long each is, roughly
    pub parts: Vec<(String, u64)>,
    pub points: Vec<Point>,
    cover: Option<String>,
}
impl Book {
    pub fn open(at: &Path) -> Result<Book, String> {
        let zip = Zip::open(at).ok_or("This file is not a book, or it is broken")?;
        if let Some(t) = zip.text("META-INF/encryption.xml") {
            // letters of their own may be mixed up, which does not matter here; pages must not be
            let ways = Toks(&t).filter_map(|k| match k { Tok::Open(n, a, _) if n == "encryptionmethod" => attr(a, "Algorithm"), _ => None });
            if ways.into_iter().any(|w| !w.contains("obfuscation") && !w.contains("RC")) {
                return Err("This book is locked by the shop it is from".into());
            }
        }
        let broken = "This book has no beginning";
        let opf = zip
            .text("META-INF/container.xml")
            .and_then(|t| Toks(&t).find_map(|k| match k { Tok::Open(n, a, _) if n == "rootfile" => attr(a, "full-path"), _ => None }))
            .or_else(|| zip.all.keys().find(|k| k.ends_with(".opf")).cloned())
            .ok_or(broken)?;
        let t = zip.text(&opf).ok_or(broken)?;
        let (mut title, mut by, mut cover_id, mut now) = (String::new(), vec![], None, String::new());
        let mut items: HashMap<String, (String, String, String)> = HashMap::new();
        let (mut order, mut ncx) = (vec![], None);
        for k in Toks(&t) {
            match k {
                Tok::Open(n, a, alone) => {
                    match n.as_str() {
                        "item" => {
                            if let (Some(i), Some(h)) = (attr(a, "id"), attr(a, "href")) {
                                items.insert(i, (lead(&opf, &h).0, attr(a, "media-type").unwrap_or_default(), attr(a, "properties").unwrap_or_default()));
                            }
                        }
                        "itemref" if attr(a, "linear").as_deref() != Some("no") => order.extend(attr(a, "idref")),
                        "spine" => ncx = attr(a, "toc"),
                        "meta" if attr(a, "name").as_deref() == Some("cover") => cover_id = attr(a, "content"),
                        _ => {}
                    }
                    now = if alone { String::new() } else { n };
                }
                Tok::Close(_) => now.clear(),
                Tok::Text(t) if now == "title" && title.is_empty() => title = plain(t).split_whitespace().collect::<Vec<_>>().join(" "),
                Tok::Text(t) if now == "creator" => by.push(plain(t).split_whitespace().collect::<Vec<_>>().join(" ")),
                _ => {}
            }
        }
        let parts: Vec<(String, u64)> = order.iter().filter_map(|i| items.get(i)).filter(|i| i.1.contains("html") || i.1.contains("xml")).map(|i| (i.0.clone(), zip.all.get(&i.0).map_or(1, |e| e.2.max(1)))).collect();
        if parts.is_empty() {
            return Err(broken.into());
        }
        let cover = items
            .values()
            .find(|i| i.2.contains("cover-image"))
            .or_else(|| cover_id.as_ref().and_then(|c| items.get(c)))
            .filter(|i| i.1.starts_with("image"))
            .or_else(|| items.values().find(|i| i.1.starts_with("image") && i.0.to_lowercase().contains("cover")))
            .map(|i| i.0.clone());
        let mut b = Book { zip, at: at.into(), title, by: by.join(", "), parts, points: vec![], cover };
        if b.title.is_empty() {
            b.title = at.file_stem().unwrap_or_default().to_string_lossy().to_string();
        }
        let nav = items.values().find(|i| i.2.split_whitespace().any(|p| p == "nav")).map(|i| i.0.clone());
        b.points = nav.and_then(|n| Some(b.nav(&n, &b.zip.text(&n)?))).unwrap_or_default();
        if b.points.is_empty() {
            let n = ncx.and_then(|n| items.get(&n)).or_else(|| items.values().find(|i| i.1.contains("ncx"))).map(|i| i.0.clone());
            b.points = n.and_then(|n| Some(b.ncx(&n, &b.zip.text(&n)?))).unwrap_or_default();
        }
        if b.points.is_empty() {
            b.points = (0..b.parts.len()).map(|i| Point { deep: 0, name: format!("Part {}", i + 1), part: i, place: String::new() }).collect();
        }
        Ok(b)
    }
    fn point(&self, deep: i32, name: &str, from: &str, to: &str) -> Option<Point> {
        let (f, place) = lead(from, to);
        let name = plain(name).split_whitespace().collect::<Vec<_>>().join(" ");
        Some(Point { deep: deep.clamp(0, 4) as u8, name, part: self.part_of(&f)?, place }).filter(|p| !p.name.is_empty())
    }
    fn nav(&self, file: &str, t: &str) -> Vec<Point> {
        let (mut on, mut deep, mut to, mut name, mut v) = (false, -1, None, String::new(), vec![]);
        for k in Toks(t) {
            match k {
                Tok::Open(n, a, _) if n == "nav" => on = attr(a, "type").is_none_or(|t| t == "toc") && v.is_empty(),
                Tok::Close(n) if n == "nav" => on = false,
                _ if !on => {}
                Tok::Open(n, ..) if n == "ol" => deep += 1,
                Tok::Close(n) if n == "ol" => deep -= 1,
                Tok::Open(n, a, _) if n == "a" => (to, name) = (attr(a, "href"), String::new()),
                Tok::Text(t) if to.is_some() => name += t,
                Tok::Close(n) if n == "a" => v.extend(to.take().and_then(|to| self.point(deep, &name, file, &to))),
                _ => {}
            }
        }
        v
    }
    fn ncx(&self, file: &str, t: &str) -> Vec<Point> {
        let (mut deep, mut text, mut name, mut v) = (-1, false, String::new(), vec![]);
        for k in Toks(t) {
            match k {
                Tok::Open(n, a, _) => match n.as_str() {
                    "navpoint" => deep += 1,
                    "text" if deep >= 0 => (text, name) = (true, String::new()),
                    "content" if deep >= 0 => v.extend(attr(a, "src").and_then(|s| self.point(deep, &name, file, &s))),
                    _ => {}
                },
                Tok::Close(n) if n == "navpoint" => deep -= 1,
                Tok::Close(n) if n == "text" => text = false,
                Tok::Text(t) if text => name += t,
                _ => {}
            }
        }
        v
    }
    pub fn part_of(&self, file: &str) -> Option<usize> {
        self.parts.iter().position(|p| p.0 == file)
    }
    /// A picture as a file of its own, and its size.
    fn pic(&self, name: &str) -> Option<(PathBuf, i32, i32)> {
        let to = kit::cache().join("books").join(kit::name_of(&format!("{} {name}", self.at.display())));
        if !to.is_file() {
            kit::keep(&to, &self.zip.get(name)?);
        }
        let (w, h) = image::ImageReader::open(&to).ok()?.with_guessed_format().ok()?.into_dimensions().ok()?;
        (w > 0 && h > 0 && w < 20_000 && h < 20_000).then_some((to, w as i32, h as i32))
    }
    pub fn cover(&self) -> Option<PathBuf> {
        self.cover.as_ref().and_then(|c| self.pic(c)).map(|c| c.0)
    }
    pub fn read(&self, i: usize) -> Part {
        let Some((name, _)) = self.parts.get(i) else { return Part::default() };
        self.zip.text(name).map_or_else(Part::default, |t| part(&t, name, |p| self.pic(p)))
    }
    /// How far one is in all of it, of 1.
    pub fn far(&self, i: usize, of: f32) -> f32 {
        let all: u64 = self.parts.iter().map(|p| p.1).sum();
        let before: u64 = self.parts.iter().take(i).map(|p| p.1).sum();
        ((before as f32 + self.parts.get(i).map_or(0., |p| p.1 as f32) * of.clamp(0., 1.)) / all.max(1) as f32).clamp(0., 1.)
    }
    /// The part that lies there, and how far in it.
    pub fn at(&self, far: f32) -> (usize, f32) {
        let all: u64 = self.parts.iter().map(|p| p.1).sum();
        let mut left = far.clamp(0., 1.) * all as f32;
        for (i, p) in self.parts.iter().enumerate() {
            if left < p.1 as f32 {
                return (i, left / p.1 as f32);
            }
            left -= p.1 as f32;
        }
        (self.parts.len() - 1, 1.)
    }
}

/// A book that can be got, or a list with more of them.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Offer {
    pub title: String,
    pub by: String,
    pub get: String,
    pub list: String,
    pub cover: String,
}
pub const GUTENBERG: &str = "https://www.gutenberg.org/ebooks/search.opds/";
/// An address in a page that lies there.
fn join(base: &str, to: &str) -> String {
    if to.starts_with("http://") || to.starts_with("https://") {
        return to.into();
    }
    let n = base.find("://").map_or(0, |i| i + 3);
    let host = &base[..base[n..].find('/').map_or(base.len(), |i| n + i)];
    if let Some(r) = to.strip_prefix("//") {
        return format!("{}{r}", &base[..n]);
    }
    if to.starts_with('/') {
        return format!("{host}{to}");
    }
    let path = base.split(['?', '#']).next().unwrap_or("");
    let dir = path.get(..path.rfind('/').unwrap_or(0)).filter(|d| d.len() >= host.len()).unwrap_or(host);
    format!("{dir}/{to}")
}
/// What a catalogue (OPDS) offers, as libraries and shops with free books have them.
pub fn offers(t: &str, base: &str) -> Vec<Offer> {
    let (mut v, mut now, mut id, mut on, mut one) = (vec![], String::new(), String::new(), false, Offer::default());
    let clean = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    for k in Toks(t) {
        match k {
            Tok::Open(n, a, _) => {
                if n == "entry" {
                    (on, one) = (true, Offer::default());
                    id.clear();
                }
                if n == "link" && on {
                    let (rel, kind, to) = (attr(a, "rel").unwrap_or_default(), attr(a, "type").unwrap_or_default(), attr(a, "href").unwrap_or_default());
                    let to = if to.is_empty() || to.starts_with("data:") { String::new() } else { join(base, &to) };
                    if rel.contains("image") {
                        if one.cover.is_empty() || !rel.contains("thumbnail") {
                            one.cover = to;
                        }
                    } else if rel.contains("acquisition") && kind.contains("epub") && !rel.ends_with("/buy") && !rel.ends_with("/borrow") {
                        if one.get.is_empty() {
                            one.get = to;
                        }
                    } else if kind.contains("atom+xml") && !kind.contains("entry") && one.list.is_empty() {
                        one.list = to;
                    }
                }
                now = n;
            }
            Tok::Text(t) if on => match now.as_str() {
                "id" => id += t.trim(),
                "title" => one.title += &plain(t),
                "name" => one.by += &plain(t),
                "content" if base.starts_with(GUTENBERG) => one.by += &plain(t),
                _ => {}
            },
            Tok::Text(_) => {}
            Tok::Close(n) => {
                now.clear();
                if n == "entry" && on {
                    on = false;
                    let mut o = Offer { title: clean(&one.title), by: clean(&one.by), ..one.clone() };
                    if base.starts_with(GUTENBERG) {
                        // its list names a book by a number, and everything else follows from that
                        let Some(n) = id.rsplit("/ebooks/").next().and_then(|t| t.strip_suffix(".opds")).and_then(|t| t.parse::<u32>().ok()) else { continue };
                        o.get = format!("https://www.gutenberg.org/ebooks/{n}.epub3.images");
                        o.cover = format!("https://www.gutenberg.org/cache/epub/{n}/pg{n}.cover.medium.jpg");
                    }
                    if !o.get.is_empty() {
                        o.list.clear();
                    }
                    if !o.title.is_empty() && !(o.get.is_empty() && o.list.is_empty()) && v.len() < 500 {
                        v.push(o);
                    }
                }
            }
        }
    }
    v
}

#[cfg(test)]
pub mod tests {
    use super::*;
    /// A small book, made by hand: every file as it is, without packing.
    pub fn made(files: &[(&str, &str)]) -> Vec<u8> {
        let (mut b, mut dir) = (vec![], vec![]);
        for (name, t) in files {
            let (at, n, l) = (b.len() as u32, t.len() as u32, name.len() as u16);
            b.extend(b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0");
            b.extend([n.to_le_bytes(), n.to_le_bytes()].concat());
            b.extend(l.to_le_bytes());
            b.extend([0, 0]);
            b.extend(name.bytes().chain(t.bytes()));
            dir.extend(b"PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\0\0\0\0");
            dir.extend([n.to_le_bytes(), n.to_le_bytes()].concat());
            dir.extend(l.to_le_bytes());
            dir.extend([0; 12]);
            dir.extend(at.to_le_bytes());
            dir.extend(name.bytes());
        }
        let (at, n, k) = (b.len() as u32, dir.len() as u32, files.len() as u16);
        b.extend(dir);
        b.extend(b"PK\x05\x06\0\0\0\0");
        b.extend([k.to_le_bytes(), k.to_le_bytes()].concat());
        b.extend([n.to_le_bytes(), at.to_le_bytes()].concat());
        b.extend([0, 0]);
        b
    }
    #[test]
    fn a_book_is_read() {
        let opf = r#"<package><metadata><dc:title>Tea &amp; Rain</dc:title><dc:creator>A. Cat</dc:creator></metadata><manifest><item id="a" href="t/a%20b.xhtml" media-type="application/xhtml+xml"/><item id="c" href="t/c.xhtml" media-type="application/xhtml+xml"/><item id="n" href="nav.xhtml" properties="nav" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/><itemref idref="c"/></spine></package>"#;
        let nav = r#"<nav epub:type="toc"><ol><li><a href="t/a%20b.xhtml">One</a><ol><li><a href="t/c.xhtml#x">Two <i>b</i></a></li></ol></li></ol></nav>"#;
        let b = made(&[("META-INF/container.xml", r#"<rootfile full-path="o/b.opf"/>"#), ("o/b.opf", opf), ("o/nav.xhtml", nav), ("o/t/a b.xhtml", "<body><h1>Hi</h1><p>One</p>"), ("o/t/c.xhtml", "<body><p>Before</p><p id='x'>There</p>")]);
        let at = std::env::temp_dir().join(format!("paperdesk-{}.epub", std::process::id()));
        std::fs::write(&at, &b).unwrap();
        let k = Book::open(&at).unwrap();
        assert_eq!((k.title.as_str(), k.by.as_str(), k.parts.len()), ("Tea & Rain", "A. Cat", 2));
        assert_eq!(k.points.iter().map(|p| (p.deep, p.name.as_str(), p.part, p.place.as_str())).collect::<Vec<_>>(), [(0, "One", 0, ""), (1, "Two b", 1, "x")]);
        let p = k.read(1);
        assert_eq!((p.ids["x"], p.blocks[1].from, p.blocks[1].text().as_str()), (7, 7, "There"));
        let (i, of) = k.at(k.far(1, 0.5));
        assert!(i == 1 && (of - 0.5).abs() < 0.01);
        // cut anywhere, it says so and nothing worse
        for n in (0..b.len()).step_by(7) {
            std::fs::write(&at, &b[..n]).unwrap();
            let _ = Book::open(&at).map(|k| k.read(0));
        }
        let _ = std::fs::remove_file(&at);
    }
    #[test]
    fn a_list_of_offers() {
        let t = "<feed><title>all</title><entry><id>https://g.org/ebooks/authors/search.opds/?q</id><title>Authors</title></entry><entry><id>https://g.org/ebooks/11.opds</id><title>Alice\n in</title><content type='text'>Lewis</content></entry>";
        let v = offers(t, GUTENBERG);
        assert_eq!((v.len(), v[0].title.as_str(), v[0].by.as_str(), v[0].get.as_str()), (1, "Alice in", "Lewis", "https://www.gutenberg.org/ebooks/11.epub3.images"));
        let t = r#"<entry><title>New</title><link type="application/atom+xml;profile=opds-catalog" href="new"/></entry><entry><title>B</title><author><name>C</name></author><link rel="http://opds-spec.org/acquisition/open-access" type="application/epub+zip" href="/b.epub"/><link rel="http://opds-spec.org/image" href="//x.y/c.jpg"/></entry><entry><title>Not free</title><link rel="http://opds-spec.org/acquisition/buy" type="application/epub+zip" href="/b.epub"/></entry>"#;
        let v = offers(t, "https://a.b/opds/all?x=1");
        assert_eq!(v.iter().map(|o| (o.get.as_str(), o.list.as_str(), o.cover.as_str())).collect::<Vec<_>>(), [("", "https://a.b/opds/new", ""), ("https://a.b/b.epub", "", "https://x.y/c.jpg")]);
        assert!(offers("<entry><id></entry>", "").is_empty());
    }
    #[test]
    fn paragraphs() {
        let p = part("<body><p>It  was\n <b>dark</b>&mdash;and <i>cold</i>.<br/>So.</p><ol><li>a</li><li><p>b</p></li></ol><blockquote><p>q &#x41;</p></blockquote><p class='center'>m</p><hr/><p>1 < 2 <a href='../x.html#k'>go</a><pre>a\n  b</pre>", "t/a.html", |_| None);
        let t: Vec<String> = p.blocks.iter().map(|b| b.text()).collect();
        assert_eq!(t, ["It was dark—and cold.\nSo.", "a", "b", "q A", "m", "", "1 < 2 go", "a\n  b"]);
        assert_eq!(p.blocks[0].runs[1].style, BOLD);
        assert!(p.blocks[2].kind == Kind::Item(1, "2.".into()) && p.blocks[3].kind == Kind::Quote && p.blocks[4].middle && !p.blocks[6].middle);
        assert_eq!(p.blocks[6].runs[1].link.as_deref(), Some("x.html#k"));
        for t in ["<", "<a", "<p x='", "&", "&#xZZ;", "</", "<p>é&eacute;", "<![CDATA[", "<!--", "&ééééééé"] {
            part(t, "", |_| None);
        }
    }
}
