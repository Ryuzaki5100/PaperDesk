//! What is in a folder, as icons. Nothing is ever deleted from here: things go to the trash, and come back from it.

use std::{
    cell::Cell,
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{sync_channel, Receiver, TryRecvError},
    time::{Duration, Instant, SystemTime},
};

pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub icon: &'static str,
    pub size: u64,
    /// when it was last changed, in seconds
    pub when: i64,
}
/// A place in the column at the side.
pub struct Place {
    pub name: &'static str,
    pub sign: &'static str,
    pub to: PathBuf,
}
pub struct Files {
    pub dir: PathBuf,
    pub all: Vec<Entry>,
    pub at: usize,
    /// the first row that is seen
    pub first: usize,
    pub hidden: bool,
    pub trouble: Option<String>,
    seen: Option<SystemTime>,
    /// what comes from the one that reads; a large folder, or a slow disk, holds up nothing else
    news: Option<Receiver<News>>,
    /// the one to be chosen once it is there
    want: Option<String>,
    /// since when this folder is shown, and whether its names are there
    pub since: Instant,
    pub busy: bool,
    /// those that are meant together, beside the chosen one
    pub picked: Vec<String>,
    /// a name that is being written: the new one
    pub typing: Option<String>,
    /// the letters just typed, to find a name
    sought: (String, Instant),
    before: Vec<PathBuf>,
    after: Vec<PathBuf>,
    pub places: Vec<Place>,
    /// so many stand side by side; told by the one that draws them
    pub across: Cell<usize>,
}

/// More than anybody looks through.
const MOST: usize = 20_000;
enum News {
    Places(Vec<Place>),
    /// the names, in their order
    Names(Option<SystemTime>, Result<Vec<Entry>, String>),
    /// from this one on: size, when it was changed, and whether it can be run
    More(usize, Vec<(u64, i64, bool)>),
}
/// Names first, for they come at once; then what the disk has to be asked for one by one.
fn look(dir: &Path, hidden: bool, seen: Option<SystemTime>, only_new: bool, say: impl Fn(News) -> bool) {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let now = fs::metadata(dir).and_then(|m| m.modified()).ok();
    if only_new && now == seen {
        return;
    }
    let r = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) => {
            let t = match e.kind() {
                io::ErrorKind::NotFound => "Nothing here".into(),
                io::ErrorKind::PermissionDenied => "This folder may not be read".into(),
                _ => e.to_string(),
            };
            say(News::Names(now, Err(t)));
            return;
        }
    };
    let mut all = vec![];
    for e in r.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') && !hidden {
            continue;
        }
        let dir = match e.file_type() {
            Ok(t) if t.is_symlink() => e.path().is_dir(),
            Ok(t) => t.is_dir(),
            Err(_) => false,
        };
        all.push(Entry { icon: kind(&name, dir, false), name, dir, size: 0, when: 0 });
        if all.len() == MOST {
            break;
        }
    }
    all.sort_by_cached_key(|e| (!e.dir, order(&e.name)));
    let names: Vec<PathBuf> = all.iter().map(|e| dir.join(&e.name)).collect();
    if !say(News::Names(now, Ok(all))) {
        return;
    }
    for (k, part) in names.chunks(400).enumerate() {
        let of = |p: &PathBuf| fs::metadata(p).map_or((0, 0, false), |m| (m.len(), m.mtime(), m.permissions().mode() & 0o111 != 0));
        if !say(News::More(k * 400, part.iter().map(of).collect())) {
            return;
        }
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map_or("/".into(), PathBuf::from)
}
/// The machine's own trash, so that other programs know it too.
fn bin() -> PathBuf {
    if cfg!(target_os = "macos") {
        return home().join(".Trash");
    }
    std::env::var_os("XDG_DATA_HOME").map_or(home().join(".local/share"), PathBuf::from).join("Trash")
}
/// Where the desktop keeps what is its own.
pub fn home_data() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map_or(home().join(".local/share"), PathBuf::from).join("paperdesk")
}
pub fn trash() -> PathBuf {
    if cfg!(target_os = "macos") { bin() } else { bin().join("files") }
}

fn kind(name: &str, dir: bool, runs: bool) -> &'static str {
    let end = name.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase());
    match end.as_str() {
        _ if dir => "files",
        "html" | "htm" | "url" | "pdf" => "web",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" => "picture",
        "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "mpg" | "mpeg" => "film",
        "mp3" | "ogg" | "flac" | "wav" | "m4a" => "music",
        "epub" => "book",
        "md" | "txt" | "org" | "log" => "notes",
        _ if runs => "shell",
        _ => "editor",
    }
}

/// So that 2 comes before 10.
pub fn order(name: &str) -> String {
    let (mut out, mut n) = (String::new(), String::new());
    for c in name.to_lowercase().chars().chain(['\0']) {
        if c.is_ascii_digit() {
            n.push(c);
            continue;
        }
        if !n.is_empty() {
            out += &format!("{:0>20}", n.trim_start_matches('0'));
            n.clear();
        }
        out.push(c);
    }
    out
}
/// Those that are there.
fn places() -> Vec<Place> {
    let h = home();
    let all = [
        ("Home", "home", h.clone()),
        ("Desktop", "desktop", h.join("Desktop")),
        ("Documents", "notes", h.join("Documents")),
        ("Downloads", "down", h.join("Downloads")),
        ("Pictures", "picture", h.join("Pictures")),
        ("Music", "music", h.join("Music")),
        ("Books", "book", h.join("Books")),
        ("Projects", "files", h.join("projects")),
        ("Machine", "disk", "/".into()),
    ];
    let mut all: Vec<Place> = all.into_iter().filter(|p| p.2.is_dir()).map(|(name, sign, to)| Place { name, sign, to }).collect();
    all.push(Place { name: "Trash", sign: "trash", to: trash() });
    all
}
pub fn size(n: u64) -> String {
    let (mut v, mut k) = (n as f64, 0);
    while v >= 1000. && k < 4 {
        v /= 1000.;
        k += 1;
    }
    if k == 0 || v >= 10. { format!("{v:.0} {}", ["B", "KB", "MB", "GB", "TB"][k]) } else { format!("{v:.1} {}", ["B", "KB", "MB", "GB", "TB"][k]) }
}
pub fn sort(e: &Entry) -> &'static str {
    match e.icon {
        _ if e.dir => "Folder",
        "web" => "Page",
        "picture" => "Picture",
        "music" => "Music",
        "book" => "Book",
        "film" => "Film",
        "notes" => "Text",
        "shell" => "Program",
        _ => "File",
    }
}

impl Files {
    pub fn new(dir: PathBuf) -> Files {
        let mut f = Files {
            dir, all: vec![], at: 0, first: 0, hidden: false, trouble: None, seen: None, news: None, want: None, since: Instant::now(), busy: false,
            picked: vec![], typing: None, sought: (String::new(), Instant::now()), before: vec![], after: vec![], places: vec![], across: Cell::new(1),
        };
        f.start(false);
        f
    }
    fn start(&mut self, only_new: bool) {
        let (tx, rx) = sync_channel(64);
        let (dir, hidden, seen, place) = (self.dir.clone(), self.hidden, self.seen, self.places.is_empty());
        self.news = Some(rx);
        std::thread::spawn(move || {
            look(&dir, hidden, seen, only_new, |n| tx.send(n).is_ok());
            if place {
                let _ = tx.send(News::Places(places()));
            }
        });
        if !only_new {
            self.busy = true;
            // most folders are there before anybody could see that they were not
            let end = Instant::now() + Duration::from_millis(25);
            while let Some(wait) = end.checked_duration_since(Instant::now()).filter(|_| self.news.is_some()) {
                match self.news.as_ref().map(|n| n.recv_timeout(wait)) {
                    Some(Ok(n)) => self.take(n),
                    Some(Err(std::sync::mpsc::RecvTimeoutError::Disconnected)) => self.news = None,
                    _ => break,
                }
            }
        }
    }
    fn take(&mut self, n: News) {
        match n {
            News::Places(p) => self.places = p,
            News::Names(seen, r) => {
                let now = self.want.take().or_else(|| self.all.get(self.at).map(|e| e.name.clone()));
                (self.seen, self.busy, self.trouble) = (seen, false, None);
                let old = std::mem::take(&mut self.all);
                match r {
                    Ok(mut all) => {
                        // what is known already stays, so that nothing flickers
                        if !old.is_empty() {
                            let known: std::collections::HashMap<&str, &Entry> = old.iter().map(|e| (e.name.as_str(), e)).collect();
                            for e in &mut all {
                                if let Some(o) = known.get(e.name.as_str()).filter(|o| o.dir == e.dir) {
                                    (e.size, e.when, e.icon) = (o.size, o.when, o.icon);
                                }
                            }
                        }
                        self.all = all;
                    }
                    Err(t) => self.trouble = Some(t),
                }
                self.picked.retain(|p| self.all.iter().any(|e| e.name == *p));
                self.at = now.and_then(|n| self.all.iter().position(|e| e.name == n)).unwrap_or(self.at.min(self.all.len().saturating_sub(1)));
            }
            News::More(from, v) => {
                for (e, (size, when, runs)) in self.all.iter_mut().skip(from).zip(v) {
                    (e.size, e.when, e.icon) = (size, when, kind(&e.name, e.dir, runs));
                }
            }
        }
    }
    /// What has come in the meantime. Is there something new to see?
    pub fn poll(&mut self) -> bool {
        let mut new = false;
        while let Some(r) = self.news.as_ref().map(|n| n.try_recv()) {
            match r {
                Ok(n) => {
                    self.take(n);
                    new = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => (self.news, self.busy) = (None, false),
            }
        }
        new
    }
    pub fn waits(&self) -> bool {
        self.news.is_some()
    }
    pub fn read(&mut self) {
        self.start(false);
    }
    /// Reads again if something has changed.
    pub fn refresh(&mut self) {
        if self.news.is_none() {
            self.start(true);
        }
    }
    pub fn name(&self) -> String {
        if self.dir == trash() {
            return "Trash".into();
        }
        if self.dir == home() {
            return "Home".into();
        }
        self.dir.file_name().map_or("/".into(), |n| n.to_string_lossy().into())
    }
    pub fn path(&self) -> Option<PathBuf> {
        self.all.get(self.at).map(|e| self.dir.join(&e.name))
    }
    pub fn go(&mut self, to: PathBuf) {
        if to != self.dir {
            self.before.push(std::mem::replace(&mut self.dir, to.clone()));
            self.after.clear();
        }
        self.show(to);
    }
    pub fn can(&self, back: bool) -> bool {
        !if back { &self.before } else { &self.after }.is_empty()
    }
    /// To where one was before, or from there on again.
    pub fn turn(&mut self, back: bool) {
        let Some(to) = if back { &mut self.before } else { &mut self.after }.pop() else { return };
        let from = std::mem::replace(&mut self.dir, to.clone());
        if back { &mut self.after } else { &mut self.before }.push(from.clone());
        self.show(to);
        // the folder one comes out of is the chosen one
        if let Ok(r) = from.strip_prefix(&self.dir) {
            self.choose(r.iter().next().map(|n| n.to_string_lossy().to_string()));
        }
    }
    pub fn choose(&mut self, name: Option<String>) {
        match self.all.iter().position(|e| Some(&e.name) == name.as_ref()) {
            Some(i) => self.at = i,
            None => (self.at, self.want) = (0, name.filter(|_| self.news.is_some())),
        }
    }
    /// Goes to the name that begins with what is typed; the same letter again goes to the next one.
    pub fn seek(&mut self, c: char) {
        let c = c.to_lowercase().next().unwrap_or(c);
        if self.sought.1.elapsed().as_millis() > 900 {
            self.sought.0.clear();
        }
        self.sought.1 = Instant::now();
        let again = self.sought.0.chars().all(|o| o == c);
        self.sought.0.push(c);
        let (t, from) = if again { (c.to_string(), 1) } else { (self.sought.0.clone(), 0) };
        let n = self.all.len();
        let is = |k: &usize| self.all[*k].name.to_lowercase().starts_with(&t);
        self.at = (from..from + n).map(|k| (self.at + k) % n).find(is).unwrap_or(self.at);
        self.picked.clear();
    }
    /// What is meant: all that are picked, or else the chosen one.
    pub fn meant(&self) -> Vec<PathBuf> {
        if self.picked.is_empty() {
            return self.path().into_iter().collect();
        }
        self.picked.iter().map(|n| self.dir.join(n)).collect()
    }
    pub fn pick(&mut self, i: usize) {
        let Some(n) = self.all.get(i).map(|e| e.name.clone()) else { return };
        // the one that was chosen before belongs to them
        if self.picked.is_empty() && i != self.at {
            self.picked.extend(self.all.get(self.at).map(|e| e.name.clone()));
        }
        match self.picked.iter().position(|p| *p == n) {
            Some(k) => _ = self.picked.remove(k),
            None => self.picked.push(n),
        }
        self.at = i;
    }
    /// The chosen one gets the name that was written.
    pub fn rename(&mut self) -> Result<(), String> {
        let (Some(t), Some(old)) = (self.typing.take(), self.path()) else { return Ok(()) };
        let t = t.trim().to_string();
        if t.is_empty() || Some(t.as_str()) == old.file_name().and_then(|n| n.to_str()) {
            return Ok(());
        }
        if t.contains('/') || t == "." || t == ".." {
            return Err("A name has no / in it".into());
        }
        let new = self.dir.join(&t);
        // only the size of its letters: some disks take that for the same name
        let same = new.to_string_lossy().to_lowercase() == old.to_string_lossy().to_lowercase();
        if !same && fs::symlink_metadata(&new).is_ok() {
            return Err(format!("{t} is there already"));
        }
        fs::rename(&old, &new).map_err(|e| e.to_string())?;
        self.want = Some(t);
        self.read();
        Ok(())
    }
    pub fn new_folder(&mut self) -> Result<(), String> {
        let new = free(&self.dir, "New folder");
        fs::create_dir(&new).map_err(|e| e.to_string())?;
        let name = new.file_name().unwrap_or_default().to_string_lossy().to_string();
        self.picked.clear();
        (self.want, self.typing) = (Some(name.clone()), Some(name));
        self.read();
        Ok(())
    }
    /// The folders this one lies in, from the outermost, and how each is called.
    pub fn crumbs(&self) -> Vec<(String, PathBuf)> {
        let home = home();
        let mut all: Vec<(String, PathBuf)> = vec![];
        for p in self.dir.ancestors() {
            let end = p == home || p == trash();
            let n = if p == home { "Home".into() } else if p == trash() { "Trash".into() } else { p.file_name().map_or("/".into(), |n| n.to_string_lossy().into()) };
            all.push((n, p.to_path_buf()));
            if end {
                break;
            }
        }
        all.reverse();
        all
    }
    fn show(&mut self, to: PathBuf) {
        (self.at, self.first, self.seen, self.want, self.typing) = (0, 0, None, None, None);
        self.since = Instant::now();
        self.picked.clear();
        self.all.clear();
        self.dir = to;
        self.read();
    }
    pub fn up(&mut self) {
        if let Some(p) = self.dir.parent().map(Path::to_path_buf) {
            let from = self.dir.file_name().map(|n| n.to_string_lossy().to_string());
            self.go(p);
            self.choose(from);
        }
    }

    pub fn throw(&mut self) -> Result<String, String> {
        let all = self.meant();
        if all.is_empty() {
            return Err("Nothing is chosen".into());
        }
        let r = all.iter().try_fold(String::new(), |_, p| bin_it(p));
        self.picked.clear();
        self.read();
        r.map(|name| if all.len() > 1 { format!("{} things are in the trash", all.len()) } else { format!("{name} is in the trash") })
    }
    /// From the trash to where it was.
    pub fn back(&mut self) -> Result<String, String> {
        let p = self.path().ok_or("Nothing is chosen")?;
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        let info = bin().join("info").join(format!("{name}.trashinfo"));
        let text = fs::read_to_string(&info).map_err(|_| "Where it was is not written down")?;
        let path = text.lines().find_map(|l| l.strip_prefix("Path=")).ok_or("Where it was is not written down")?;
        let (mut b, mut out) = (path.bytes(), vec![]);
        while let Some(c) = b.next() {
            if c == b'%' {
                let h: String = b.by_ref().take(2).map(char::from).collect();
                out.push(u8::from_str_radix(&h, 16).map_err(|_| "Where it was cannot be read")?);
            } else {
                out.push(c);
            }
        }
        use std::os::unix::ffi::OsStringExt;
        let to = PathBuf::from(std::ffi::OsString::from_vec(out));
        if fs::symlink_metadata(&to).is_ok() {
            return Err("Something else has its place now".into());
        }
        fs::rename(&p, &to).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(info);
        self.read();
        Ok(format!("{name} is back in {}", to.parent().unwrap_or(&to).display()))
    }
}

/// Into the trash; says what it was called.
pub fn bin_it(p: &Path) -> Result<String, String> {
    if p.starts_with(bin()) {
        return Err("It is in the trash already".into());
    }
    if p == home() || p.parent().is_none() {
        return Err("This stays where it is".into());
    }
    let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
    let to = trash();
    let say = |e: io::Error| match e.kind() {
        io::ErrorKind::CrossesDevices => "It is on another disk, and stays".to_string(),
        _ => e.to_string(),
    };
    fs::create_dir_all(&to).map_err(say)?;
    let new = free(&to, &name);
    fs::rename(p, &new).map_err(say)?;
    if !cfg!(target_os = "macos") {
        // where it was, as every desktop on Linux writes it down
        let new = new.file_name().unwrap_or_default().to_string_lossy().to_string();
        let info = bin().join("info");
        let _ = fs::create_dir_all(&info);
        let path: String = p
            .to_string_lossy()
            .bytes()
            .map(|b| if b.is_ascii_alphanumeric() || b"/._-~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
            .collect();
        let _ = fs::write(info.join(format!("{new}.trashinfo")), format!("[Trash Info]\nPath={path}\nDeletionDate={}\n", crate::machine::stamp()));
    }
    Ok(name)
}

/// A name nothing has yet: "a.txt", else "a 2.txt". Nothing is ever written over.
fn free(dir: &Path, name: &str) -> PathBuf {
    let (a, b) = match name.rsplit_once('.') {
        Some((a, b)) if !a.is_empty() => (a.to_string(), format!(".{b}")),
        _ => (name.to_string(), String::new()),
    };
    let all = (1..).map(|i| dir.join(if i == 1 { name.to_string() } else { format!("{a} {i}{b}") }));
    all.into_iter().find(|p| fs::symlink_metadata(p).is_err()).unwrap_or_default()
}
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let t = fs::symlink_metadata(from)?.file_type();
    if t.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(from)?, to)
    } else if t.is_dir() {
        fs::create_dir(to)?;
        for e in fs::read_dir(from)? {
            let e = e?;
            copy(&e.path(), &to.join(e.file_name()))?;
        }
        fs::set_permissions(to, fs::metadata(from)?.permissions())
    } else if t.is_file() {
        fs::copy(from, to).map(|_| ())
    } else {
        Ok(()) // pipes and the like stay
    }
}
/// Puts things into a folder, as copies or themselves. Says what became of it, and how the last one is called there.
pub fn bring(all: &[PathBuf], to: &Path, moves: bool) -> Result<(String, String), String> {
    let (mut last, mut n, mut stayed) = (String::new(), 0, false);
    for p in all {
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        let real = |p: &Path| p.canonicalize().unwrap_or(p.into());
        if p.is_dir() && !p.is_symlink() && real(to).starts_with(real(p)) {
            return Err(format!("{name} cannot go into itself"));
        }
        if moves && p.parent().is_some_and(|d| real(d) == real(to)) {
            continue; // it is there
        }
        let new = free(to, &name);
        let wrong = |e: io::Error| match e.kind() {
            io::ErrorKind::PermissionDenied => format!("{name}: that is not allowed here"),
            io::ErrorKind::NotFound => format!("{name} is not there any more"),
            _ => format!("{name}: {e}"),
        };
        let cross = moves && match fs::rename(p, &new) {
            Ok(()) => false,
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => true,
            Err(e) => return Err(wrong(e)),
        };
        if cross || !moves {
            copy(p, &new).map_err(wrong)?;
        }
        stayed |= cross;
        last = new.file_name().unwrap_or_default().to_string_lossy().to_string();
        n += 1;
    }
    let what = if n == 1 { last.clone() } else { format!("{n} things") };
    let said = match (n, stayed, moves) {
        (0, ..) => "It is there already".into(),
        (_, true, _) => format!("{what}: copied, as it is another disk; the old one stays"),
        (_, _, true) => format!("{what} moved"),
        _ => format!("{what} copied"),
    };
    Ok((said, last))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn there_and_back() {
        let top = std::env::temp_dir().join(format!("paperdesk-files-{}", std::process::id()));
        fs::create_dir_all(top.join("a/b")).unwrap();
        fs::create_dir_all(top.join("0")).unwrap();
        let mut f = Files::new(top.clone());
        assert!(!f.can(true) && !f.can(false));
        f.go(top.join("a"));
        f.go(top.join("a/b"));
        f.turn(true);
        assert_eq!(f.dir, top.join("a"));
        f.turn(true);
        assert_eq!((f.dir.clone(), f.at, f.can(true)), (top.clone(), 1, false));
        f.turn(false);
        assert_eq!((f.dir.clone(), f.can(false)), (top.join("a"), true));
        f.up();
        assert!(f.can(true) && !f.can(false));
        assert_eq!(f.crumbs().last().unwrap().1, top);
        // copies, and names that are taken
        fs::write(top.join("x.txt"), "1").unwrap();
        let x = vec![top.join("x.txt")];
        assert_eq!(bring(&x, &top, false).unwrap().1, "x 2.txt");
        assert_eq!(bring(&x, &top.join("a"), true).unwrap().0, "x.txt moved");
        assert!(!top.join("x.txt").exists() && bring(&[top.join("a")], &top.join("a/b"), true).is_err());
        assert_eq!(bring(&[top.join("a")], &top.join("0"), false).unwrap().0, "a copied");
        assert!(top.join("0/a/b").is_dir() && top.join("0/a/x.txt").is_file() && top.join("a/x.txt").is_file());
        f.go(top.clone());
        f.choose(Some("x 2.txt".into()));
        f.typing = Some("a".into());
        assert!(f.rename().is_err());
        f.typing = Some("y.txt".into());
        f.rename().unwrap();
        assert!(top.join("y.txt").exists());
        f.new_folder().unwrap();
        assert_eq!(f.path().unwrap(), top.join("New folder"));
        for t in ["y.txt", "a/x.txt", "0/a/x.txt"] {
            fs::remove_file(top.join(t)).unwrap();
        }
        for d in ["New folder", "0/a/b", "0/a", "a/b", "a", "0", ""] {
            fs::remove_dir(top.join(d)).unwrap();
        }
        assert!(order("letter 2") < order("Letter 10") && order("a") < order("b1"));
        assert_eq!([size(5), size(1200), size(45_000_000)], ["5 B", "1.2 KB", "45 MB"]);
    }
}
