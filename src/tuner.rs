//! The loudspeaker for Spotify: Spotify's own player for web pages, on a page of ours that nobody sees. It needs a Firefox
//! that may play what is protected. The page is told what to do and says what it does; both only on this machine, and only
//! for who knows its address.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};

use serde_json::json;

/// What the page says: `ready` with the number it has at Spotify, `state`, `away`, `wrong`.
pub type Heard = Arc<dyn Fn(&str, &str) + Send + Sync>;
type Ears = Arc<Mutex<Vec<mpsc::Sender<String>>>>;

pub struct Tuner {
    child: Child,
    ears: Ears,
    at: std::net::SocketAddr,
    shut: Arc<std::sync::atomic::AtomicBool>,
}

/// Where Debian and the Pi keep what unlocks protected sound; elsewhere Firefox fetches it itself.
const LOCK: &str = "/opt/WidevineCdm/gmp-widevinecdm/latest";
/// The Firefox that can do it, if there is one.
pub fn firefox() -> Option<PathBuf> {
    let p = crate::web::program(&crate::config::Config::default().web).filter(|p| crate::fox::is(p))?;
    (!cfg!(all(target_os = "linux", target_arch = "aarch64")) || Path::new(LOCK).join("libwidevinecdm.so").exists()).then_some(p)
}
fn prefs() -> String {
    let mut p = vec![
        ("media.autoplay.default", json!(0)),
        ("media.autoplay.blocking_policy", json!(0)),
        ("media.eme.enabled", json!(true)),
        ("browser.shell.checkDefaultBrowser", json!(false)),
        ("browser.startup.homepage_override.mstone", json!("ignore")),
        ("browser.aboutwelcome.enabled", json!(false)),
        ("browser.sessionstore.resume_from_crash", json!(false)),
        ("datareporting.policy.dataSubmissionEnabled", json!(false)),
        ("toolkit.telemetry.reportingpolicy.firstRun", json!(false)),
        ("app.update.enabled", json!(false)),
        // it shows one page of ours and nothing else: nothing is got ready for more
        ("extensions.installDistroAddons", json!(false)),
        ("dom.ipc.processPrelaunch.enabled", json!(false)),
        ("dom.ipc.processCount", json!(1)),
        ("browser.newtab.preload", json!(false)),
        ("layout.frame_rate", json!(1)),
    ];
    if Path::new(LOCK).exists() {
        p.extend([("media.gmp-widevinecdm.visible", json!(true)), ("media.gmp-widevinecdm.enabled", json!(true)), ("media.gmp-widevinecdm.version", json!("latest")), ("media.gmp-widevinecdm.autoupdate", json!(false))]);
    }
    p.iter().map(|(k, v)| format!("user_pref({}, {v});\n", json!(k))).collect()
}
/// One that was left behind by a desktop that crashed.
fn clear(data: &Path) {
    let Some(pid) = std::fs::read_to_string(data.join("paperdesk.pid")).ok().and_then(|p| p.trim().parse::<i32>().ok()) else { return };
    let o = Command::new("ps").args(["-ww", "-o", "ppid=,command=", "-p", &pid.to_string()]).output();
    let o = o.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    if o.starts_with("1 ") && o.contains(&*data.to_string_lossy()) {
        unsafe { libc::killpg(pid, libc::SIGKILL) };
        std::thread::sleep(Duration::from_millis(150));
    }
}
impl Tuner {
    /// `token` is asked for what Spotify lets in, whenever the page needs it.
    pub fn start(firefox: &Path, data: &Path, token: impl Fn() -> Option<String> + Send + Sync + 'static, heard: Heard) -> std::io::Result<Tuner> {
        std::fs::create_dir_all(data)?;
        clear(data);
        std::fs::write(data.join("user.js"), prefs())?;
        let mut k = [0u8; 16];
        std::fs::File::open("/dev/urandom")?.read_exact(&mut k)?;
        let key: String = k.iter().map(|b| format!("{b:02x}")).collect();
        let l = TcpListener::bind(("127.0.0.1", 0))?;
        let at = l.local_addr()?;
        let (ears, shut): (Ears, Arc<std::sync::atomic::AtomicBool>) = Default::default();
        let mut c = Command::new(firefox);
        c.args(["--headless", "--no-remote", "--profile"]).arg(data).arg(format!("http://{at}/{key}/")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).envs(crate::sound::ours());
        if Path::new(LOCK).exists() {
            c.env("MOZ_GMP_PATH", LOCK);
        }
        let child = c.process_group(0).spawn()?;
        let _ = std::fs::write(data.join("paperdesk.pid"), child.id().to_string());
        let (e, s, token) = (ears.clone(), shut.clone(), Arc::new(token));
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                if s.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                let (key, e, heard, token) = (key.clone(), e.clone(), heard.clone(), token.clone());
                std::thread::spawn(move || serve(c, &key, &e, &*heard, &*token));
            }
        });
        Ok(Tuner { child, ears, at, shut })
    }
    pub fn tell(&self, w: &str) {
        if let Ok(mut e) = self.ears.lock() {
            e.retain(|e| e.send(w.into()).is_ok());
        }
    }
    pub fn ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }
}
impl Drop for Tuner {
    fn drop(&mut self) {
        self.shut.store(true, std::sync::atomic::Ordering::SeqCst);
        self.ears.lock().iter_mut().for_each(|e| e.clear());
        let _ = TcpStream::connect_timeout(&self.at, Duration::from_millis(200));
        unsafe { libc::killpg(self.child.id() as i32, libc::SIGTERM) };
        for _ in 0..40 {
            if self.ended() {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        unsafe { libc::killpg(self.child.id() as i32, libc::SIGKILL) };
        let _ = self.child.wait();
    }
}
fn plain(t: &str) -> String {
    let (b, mut v, mut i) = (t.as_bytes(), vec![], 0);
    while i < b.len() {
        match (b[i], b.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())) {
            (b'%', Some(h)) => (v.push(h), i += 3).1,
            (c, _) => (v.push(c), i += 1).1,
        }
    }
    String::from_utf8_lossy(&v).into()
}
fn serve(mut s: TcpStream, key: &str, ears: &Ears, heard: &(dyn Fn(&str, &str) + Send + Sync), token: &(dyn Fn() -> Option<String> + Send + Sync)) -> Option<()> {
    let _ = s.set_read_timeout(Some(Duration::from_secs(8)));
    let _ = s.set_nodelay(true);
    let mut r = BufReader::new(s.try_clone().ok()?.take(32_768));
    let mut first = String::new();
    r.read_line(&mut first).ok()?;
    loop {
        let mut l = String::new();
        if r.read_line(&mut l).ok()? < 3 {
            break;
        }
    }
    let mut answer = |kind: &str, b: &[u8]| write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n", b.len()).and_then(|_| s.write_all(b)).ok();
    let Some(rest) = first.split(' ').nth(1)?.strip_prefix(&format!("/{key}/")) else {
        let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    };
    let (what, ask) = rest.split_once('?').unwrap_or((rest, ""));
    match what {
        "" => answer("text/html; charset=utf-8", include_bytes!("spotify.html")),
        "token" => answer("text/plain", token().unwrap_or_default().as_bytes()),
        "said" => {
            let (k, v) = ask.split_once('=')?;
            heard(k, &plain(v));
            answer("text/plain", b"")
        }
        "orders" => {
            let (tx, rx) = mpsc::channel::<String>();
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n: here\n\n").ok()?;
            ears.lock().ok()?.push(tx);
            loop {
                let t = match rx.recv_timeout(Duration::from_secs(20)) {
                    Ok(w) => format!("data: {w}\n\n"),
                    Err(mpsc::RecvTimeoutError::Timeout) => ": still\n\n".into(),
                    Err(_) => return None,
                };
                s.write_all(t.as_bytes()).ok()?;
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn words_from_an_address() {
        assert_eq!(super::plain("%7B%22a%22%3A%C3%A9%7D x%"), "{\"a\":é} x%");
    }
}
