//! What is in a folder, as icons. Nothing is ever deleted from here: things go to the trash, and come back from it.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub icon: &'static str,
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

impl Files {
    pub fn new(dir: PathBuf) -> Files {
        let mut f = Files { dir, all: vec![], at: 0, first: 0, hidden: false, trouble: None, seen: None };
        f.read();
        f
    }
    pub fn read(&mut self) {
        use std::os::unix::fs::PermissionsExt;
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
                    let runs = m.is_some_and(|m| m.permissions().mode() & 0o111 != 0);
                    self.all.push(Entry { icon: kind(&name, dir, runs), name, dir });
                }
            }
        }
        self.all.sort_by_key(|e| (!e.dir, e.name.to_lowercase()));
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
        (self.at, self.first) = (0, 0);
        self.all.clear();
        self.dir = to;
        self.read();
    }
    pub fn up(&mut self) {
        if let Some(p) = self.dir.parent().map(Path::to_path_buf) {
            let from = self.dir.file_name().map(|n| n.to_string_lossy().to_string());
            self.go(p);
            self.at = self.all.iter().position(|e| Some(&e.name) == from.as_ref()).unwrap_or(0);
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
