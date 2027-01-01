//! What is in a folder, as icons. Nothing is ever deleted from here: things go to the trash, and come back from it.

use std::{
    cell::Cell,
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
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
    before: Vec<PathBuf>,
    after: Vec<PathBuf>,
    pub places: Vec<Place>,
    /// so many stand side by side; told by the one that draws them
    pub across: Cell<usize>,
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
pub fn trash() -> PathBuf {
    if cfg!(target_os = "macos") { bin() } else { bin().join("files") }
}

fn kind(name: &str, dir: bool, runs: bool) -> &'static str {
    let end = name.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase());
    match end.as_str() {
        _ if dir => "files",
        "html" | "htm" | "url" | "pdf" => "web",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" => "picture",
        "mp3" | "ogg" | "flac" | "wav" | "m4a" => "music",
        "md" | "txt" | "org" | "log" => "notes",
        _ if runs => "shell",
        _ => "editor",
    }
}

/// So that 2 comes before 10.
fn order(name: &str) -> String {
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
        "notes" => "Text",
        "shell" => "Program",
        _ => "File",
    }
}

impl Files {
    pub fn new(dir: PathBuf) -> Files {
        let mut f = Files {
            dir, all: vec![], at: 0, first: 0, hidden: false, trouble: None, seen: None, before: vec![], after: vec![], places: places(), across: Cell::new(1),
        };
        f.read();
        f
    }
    pub fn read(&mut self) {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let now = self.all.get(self.at).map(|e| e.name.clone());
        self.seen = fs::metadata(&self.dir).and_then(|m| m.modified()).ok();
        self.all.clear();
        self.trouble = None;
        match fs::read_dir(&self.dir) {
            Err(e) => self.trouble = Some(if e.kind() == io::ErrorKind::NotFound { "Nothing here".into() } else { e.to_string() }),
            Ok(r) => {
                for e in r.flatten().take(5000) {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') && !self.hidden {
                        continue;
                    }
                    let m = fs::metadata(e.path()).ok();
                    let dir = m.as_ref().is_some_and(|m| m.is_dir());
                    let runs = m.as_ref().is_some_and(|m| m.permissions().mode() & 0o111 != 0);
                    let (size, when) = m.map_or((0, 0), |m| (m.len(), m.mtime()));
                    self.all.push(Entry { icon: kind(&name, dir, runs), name, dir, size, when });
                }
            }
        }
        self.all.sort_by_cached_key(|e| (!e.dir, order(&e.name)));
        self.at = now.and_then(|n| self.all.iter().position(|e| e.name == n)).unwrap_or(self.at.min(self.all.len().saturating_sub(1)));
    }
    /// Reads again if something has changed.
    pub fn refresh(&mut self) -> bool {
        let now = fs::metadata(&self.dir).and_then(|m| m.modified()).ok();
        let new = now != self.seen;
        if new {
            self.read();
        }
        new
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
    fn choose(&mut self, name: Option<String>) {
        self.at = self.all.iter().position(|e| Some(&e.name) == name.as_ref()).unwrap_or(0);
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
        (self.at, self.first) = (0, 0);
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
        let p = self.path().ok_or("Nothing is chosen")?;
        if self.dir.starts_with(bin()) {
            return Err("It is in the trash already".into());
        }
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        let to = trash();
        let say = |e: io::Error| match e.kind() {
            io::ErrorKind::CrossesDevices => "It is on another disk, and stays".to_string(),
            _ => e.to_string(),
        };
        fs::create_dir_all(&to).map_err(say)?;
        let new = (1..).map(|i| if i == 1 { name.clone() } else { format!("{name} {i}") });
        let new = new.into_iter().find(|n| fs::symlink_metadata(to.join(n)).is_err()).unwrap_or_default();
        fs::rename(&p, to.join(&new)).map_err(say)?;
        if !cfg!(target_os = "macos") {
            // where it was, as every desktop on Linux writes it down
            let info = bin().join("info");
            let _ = fs::create_dir_all(&info);
            let path: String = p
                .to_string_lossy()
                .bytes()
                .map(|b| if b.is_ascii_alphanumeric() || b"/._-~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
                .collect();
            let _ = fs::write(info.join(format!("{new}.trashinfo")), format!("[Trash Info]\nPath={path}\nDeletionDate={}\n", crate::machine::stamp()));
        }
        self.read();
        Ok(format!("{name} is in the trash"))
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
        for d in ["a/b", "a", "0", ""] {
            fs::remove_dir(top.join(d)).unwrap();
        }
        assert!(order("letter 2") < order("Letter 10") && order("a") < order("b1"));
        assert_eq!([size(5), size(1200), size(45_000_000)], ["5 B", "1.2 KB", "45 MB"]);
    }
}
