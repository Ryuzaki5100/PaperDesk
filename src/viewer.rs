//! Pictures and films in a window. Pictures are read here; films by ffmpeg, which hands over one picture after the other.
//! There is no sound: a terminal has no way to carry it.

use crate::sound::Voice;
use crate::{
    apps::{tell, App, Reply},
    canvas::Photo,
    draw::{tool, tools, Pen, TOOLS},
    keys::Code,
    motion::{both, out, R},
    theme::*,
};
use image::{imageops, RgbImage};
use std::{
    cell::{Cell, RefCell},
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
        Arc, Mutex,
    },
    time::Instant,
};

pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub fn is_picture(p: &Path) -> bool {
    ends(p, &["png", "jpg", "jpeg", "gif", "webp", "bmp"])
}
pub fn is_film(p: &Path) -> bool {
    ends(p, &["mp4", "m4v", "mov", "mkv", "webm", "avi", "mpg", "mpeg"])
}
fn ends(p: &Path, with: &[&str]) -> bool {
    p.extension().is_some_and(|e| with.contains(&e.to_string_lossy().to_lowercase().as_str()))
}
/// Those beside it in its folder, and which of them it is.
fn beside(p: &Path, like: fn(&Path) -> bool) -> (Vec<PathBuf>, usize) {
    let mut all: Vec<PathBuf> = p.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| like(p)).collect();
    all.sort_by_key(|p| crate::files::order(&p.file_name().unwrap_or_default().to_string_lossy()));
    match all.iter().position(|o| o == p) {
        Some(i) => (all, i),
        None => (vec![p.into()], 0),
    }
}
fn name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().to_string()
}

// pictures ------------------------------------------------------------------------------------------------------------
type Got = Arc<Mutex<Option<(usize, Result<RgbImage, String>)>>>;
/// What a drawn picture depends on.
type Key = (i32, i32, u32, i32, i32, u64);
pub struct Picture {
    all: Vec<PathBuf>,
    at: usize,
    got: Got,
    wake: Wake,
    image: Option<Result<RgbImage, String>>,
    /// 0: as large as fits
    zoom: f32,
    fits: Cell<f32>,
    off: (f32, f32),
    turns: u64,
    came: Instant,
    drawn: RefCell<Option<(Key, Photo)>>,
}
impl Picture {
    pub fn new(p: &Path, wake: Wake) -> Picture {
        let (all, at) = beside(p, is_picture);
        let mut v = Picture {
            all, at, got: Default::default(), wake, image: None, zoom: 0., fits: Cell::new(1.), off: (0., 0.), turns: 0, came: Instant::now(), drawn: RefCell::new(None),
        };
        v.load();
        v
    }
    fn load(&mut self) {
        (self.image, self.zoom, self.off) = (None, 0., (0., 0.));
        *self.drawn.borrow_mut() = None;
        self.turns += 1;
        let (p, at, got, wake) = (self.all[self.at].clone(), self.at, self.got.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let r = read(&p);
            if let Ok(mut g) = got.lock() {
                *g = Some((at, r));
            }
            wake();
        });
    }
    fn go(&mut self, by: i32) {
        if self.all.len() > 1 {
            self.at = (self.at as i32 + by).rem_euclid(self.all.len() as i32) as usize;
            self.load();
        }
    }
    fn larger(&mut self, k: f32) {
        let now = if self.zoom == 0. { self.fits.get() } else { self.zoom };
        let to = (now * k).clamp(0.02, 16.);
        self.off = (self.off.0 * to / now, self.off.1 * to / now);
        self.zoom = if (to / self.fits.get() - 1.).abs() < 0.05 { 0. } else { to };
    }
    fn turn(&mut self) {
        if let Some(Ok(i)) = &mut self.image {
            *i = imageops::rotate90(i);
            self.turns += 1;
            self.off = (0., 0.);
        }
    }
}
fn photo_at(f: &Photo, x: i32, y: i32) -> [u8; 3] {
    let i = ((y.clamp(0, f.h - 1) * f.w + x.clamp(0, f.w - 1)) * 3) as usize;
    [f.rgb[i], f.rgb[i + 1], f.rgb[i + 2]]
}
fn read(p: &Path) -> Result<RgbImage, String> {
    let r = image::ImageReader::open(p).and_then(|r| r.with_guessed_format()).map_err(|e| e.to_string())?;
    let mut d = r.into_decoder().map_err(|_| "This kind of picture cannot be shown")?;
    use image::ImageDecoder;
    let way = d.orientation().ok();
    let mut i = image::DynamicImage::from_decoder(d).map_err(|e| e.to_string())?;
    if let Some(w) = way {
        i.apply_orientation(w);
    }
    // more than any screen shows would only cost time
    if i.width().max(i.height()) > 5000 {
        i = i.thumbnail(5000, 5000);
    }
    // what shines through is shown on grey
    let a = i.to_rgba8();
    Ok(RgbImage::from_fn(a.width(), a.height(), |x, y| {
        let p = a.get_pixel(x, y).0;
        let on = if (x / 12 + y / 12) % 2 == 0 { 150 } else { 105 };
        image::Rgb([0, 1, 2].map(|k| ((p[k] as u32 * p[3] as u32 + on * (255 - p[3] as u32)) / 255) as u8))
    }))
}
impl App for Picture {
    fn name(&self) -> Option<String> {
        Some(name(&self.all[self.at]))
    }
    fn tick(&mut self) -> bool {
        let got = self.got.lock().ok().and_then(|mut g| g.take());
        match got {
            Some((at, r)) if at == self.at => {
                (self.image, self.came) = (Some(r), Instant::now());
                true
            }
            _ => false,
        }
    }
    fn since(&self) -> Option<Instant> {
        Some(self.came)
    }
    fn draw(&self, p: &mut Pen, id: u64, (x, y, w, h): R, _: bool) {
        let (plain, quiet) = (p.c.plain(), p.quiet());
        tools(p, (x, y, w));
        tool(p, id, 0, x + 6, y, "back", false);
        tool(p, id, 1, x + 24, y, "next", false);
        p.c.text(x + 46, y + if plain { 1 } else { 5 }, &format!("{} of {}", self.at + 1, self.all.len()), quiet);
        for (k, s) in ["less", "more", "fit", "turn"].iter().enumerate() {
            tool(p, id, 2 + k, x + w - 82 + 20 * k as i32, y, s, k == 2 && self.zoom == 0.);
        }
        let (y, h) = (y + TOOLS, h - TOOLS);
        p.c.rect(x, y, w, h, GROUND);
        p.touch((x, y, w, h), id, 9);
        let i = match &self.image {
            Some(Ok(i)) => i,
            Some(Err(e)) => return p.c.middle(x, y + h / 2, w, e, quiet),
            None => return p.c.middle(x, y + h / 2, w, "One moment", quiet),
        };
        let g = p.g.p;
        let (iw, ih) = (i.width() as f32, i.height() as f32);
        let (rw, rh) = ((w * g) as f32, (h * g) as f32);
        self.fits.set((rw / iw).min(rh / ih).min(4.));
        let z = if self.zoom == 0. { self.fits.get() } else { self.zoom };
        // what of it is seen, in the picture's own pixels
        let (sw, sh) = ((rw / z).min(iw), (rh / z).min(ih));
        let sx = ((iw - sw) / 2. + self.off.0 / z).clamp(0., iw - sw);
        let sy = ((ih - sh) / 2. + self.off.1 / z).clamp(0., ih - sh);
        let (dw, dh) = (((sw * z) as i32 / g).clamp(1, w), ((sh * z) as i32 / g).clamp(1, h));
        let key = (dw, dh, z.to_bits(), sx as i32, sy as i32, self.turns);
        let mut drawn = self.drawn.borrow_mut();
        if drawn.as_ref().is_none_or(|d| d.0 != key) {
            let part = imageops::crop_imm(i, sx as u32, sy as u32, (sw as u32).max(1), (sh as u32).max(1)).to_image();
            let (pw, ph) = ((dw * g) as u32, (dh * g) as u32);
            let how = if z >= 2. { imageops::FilterType::Nearest } else { imageops::FilterType::Triangle };
            let out = imageops::resize(&part, pw, ph, how);
            *drawn = Some((key, Photo { w: pw as i32, h: ph as i32, rgb: Arc::new(out.into_raw()), ..Default::default() }));
        }
        let photo = &drawn.as_ref().unwrap().1;
        // it develops: from a few large squares to all of it
        let come = p.part(self.came, 420., 0.);
        if come < 1. {
            let k = [32, 20, 12, 7, 4][(come * 5.) as usize % 5] * g;
            let (sw, sh) = ((photo.w / k).max(1), (photo.h / k).max(1));
            let mut rgb = Vec::with_capacity((sw * sh * 3) as usize);
            for j in 0..sh {
                for i in 0..sw {
                    rgb.extend(photo_at(photo, (i * 2 + 1) * photo.w / (2 * sw), (j * 2 + 1) * photo.h / (2 * sh)));
                }
            }
            let less = Photo { w: sw, h: sh, rgb: Arc::new(rgb), ..Default::default() };
            return p.c.photo((x + (w - dw) / 2, y + (h - dh) / 2, dw, dh), &less, (dw * g, dh * g));
        }
        p.c.photo((x + (w - dw) / 2, y + (h - dh) / 2, dw, dh), photo, (dw * g, dh * g));
    }
    fn key(&mut self, c: Code, _: u8) -> Reply {
        let step = 160.;
        match c {
            Code::Left if self.zoom == 0. => self.go(-1),
            Code::Right | Code::Char(' ') if self.zoom == 0. => self.go(1),
            Code::PageUp | Code::Back => self.go(-1),
            Code::PageDown => self.go(1),
            Code::Left => self.off.0 -= step,
            Code::Right => self.off.0 += step,
            Code::Up => self.off.1 -= step,
            Code::Down => self.off.1 += step,
            Code::Char('+' | '=') => self.larger(1.25),
            Code::Char('-') => self.larger(0.8),
            Code::Char('0') => (self.zoom, self.off) = (0., (0., 0.)),
            Code::Char('1') => (self.zoom, self.off) = (1., (0., 0.)),
            Code::Char('r') => self.turn(),
            _ => {}
        }
        None
    }
    fn click(&mut self, n: usize, _: (i32, i32), twice: bool) -> Reply {
        match n {
            0 => self.go(-1),
            1 => self.go(1),
            2 => self.larger(0.8),
            3 => self.larger(1.25),
            4 => (self.zoom, self.off) = (0., (0., 0.)),
            5 => self.turn(),
            9 if twice => (self.zoom, self.off) = (if self.zoom == 0. { 1. } else { 0. }, (0., 0.)),
            _ => {}
        }
        None
    }
    fn wheel(&mut self, down: bool) {
        self.larger(if down { 0.87 } else { 1.15 });
    }
}

// films ---------------------------------------------------------------------------------------------------------------
const SIZE: (i32, i32) = (960, 540);
const RATE: u64 = 15;

pub fn player() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join("ffmpeg")).find(|p| p.is_file())
}
pub struct Film {
    path: PathBuf,
    program: PathBuf,
    wake: Wake,
    child: Option<Child>,
    voice: Option<Voice>,
    /// the newest picture; the one that reads puts it there, the one that draws takes it
    slot: Arc<Mutex<Option<Vec<u8>>>>,
    count: Arc<AtomicU64>,
    over: Arc<AtomicBool>,
    ended: bool,
    from: f64,
    long: Arc<Mutex<Option<f64>>>,
    photo: Option<Photo>,
    /// the curtain opens; it was stopped, or goes on
    opened: Option<Instant>,
    touched: Instant,
    bar: Cell<(i32, i32)>,
}
impl Film {
    pub fn new(p: &Path, program: PathBuf, wake: Wake) -> Film {
        let long = Arc::new(Mutex::new(None));
        let (l, q, prog) = (long.clone(), p.to_path_buf(), program.clone());
        std::thread::spawn(move || {
            // it complains that there is nothing to write, and says how long the film is
            let o = Command::new(prog).args(["-nostdin", "-hide_banner", "-i"]).arg(q).stdin(Stdio::null()).output();
            if let (Ok(o), Ok(mut l)) = (o, l.lock()) {
                *l = length(&String::from_utf8_lossy(&o.stderr));
            }
        });
        let mut f = Film {
            path: p.into(), program, wake, child: None, voice: None, slot: Default::default(), count: Default::default(), over: Default::default(), ended: false, from: 0., long, photo: None, opened: None, touched: Instant::now(), bar: Cell::new((0, 1)),
        };
        f.play(0.);
        f
    }
    fn at(&self) -> f64 {
        self.from + self.count.load(SeqCst) as f64 / RATE as f64
    }
    fn stop(&mut self) {
        self.from = self.at();
        // whoever still reads the one before may say that it is over: that is not meant for what comes after
        (self.count, self.over) = Default::default();
        self.voice = None;
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    fn play(&mut self, from: f64) {
        self.stop();
        self.from = from.max(0.);
        (self.slot, self.over) = (Default::default(), Default::default());
        let (w, h) = SIZE;
        let fit = format!("fps={RATE},scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2");
        let child = Command::new(&self.program)
            .args(["-nostdin", "-v", "quiet", "-ss", &format!("{:.2}", self.from), "-i"])
            .arg(&self.path)
            .args(["-an", "-sn", "-vf", &fit, "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = child else {
            return self.over.store(true, SeqCst);
        };
        let Some(mut out) = child.stdout.take() else { return };
        self.child = Some(child);
        self.voice = Voice::file(&self.path, self.from, || {});
        let heard = self.voice.as_ref().map(|v| v.s.clone());
        let (slot, count, over, wake) = (self.slot.clone(), self.count.clone(), self.over.clone(), self.wake.clone());
        std::thread::spawn(move || {
            // the film goes by what is heard where one sits: sound takes longer to get there than a picture, now more and
            // now less. Where nothing is heard, or nothing more, it goes by the clock
            let begun = Instant::now();
            let (mut base, mut since, mut before) = (0f64, begun, 0f64);
            let mut now = || {
                let t = heard.as_ref().map_or(0., |s| s.at() - crate::sound::lag() as f64 / 1000.);
                let by_clock = base + since.elapsed().as_secs_f64();
                if t > before {
                    before = t;
                    (base, since) = (t, Instant::now());
                    t
                } else if heard.is_none() || before > 0. && since.elapsed().as_millis() > 400 || before == 0. && (begun.elapsed().as_secs() > 10 || heard.as_ref().is_some_and(|s| s.ended())) {
                    by_clock
                } else {
                    by_clock.min(t.max(0.) + 0.06)
                }
            };
            let mut n = 0u64;
            loop {
                let mut b = vec![0; (w * h * 3) as usize];
                if out.read_exact(&mut b).is_err() {
                    break;
                }
                let mine = n as f64 / RATE as f64;
                n += 1;
                loop {
                    let wait = mine - now();
                    if wait <= 0.004 || Arc::strong_count(&count) == 1 {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_secs_f64(wait.min(0.05)));
                }
                count.fetch_add(1, SeqCst);
                if now() - mine > 0.12 && n % 12 != 0 {
                    continue; // too late to be seen: the next one
                }
                // one that nobody has fetched yet is passed over
                let waits = slot.lock().is_ok_and(|mut s| s.replace(b).is_some());
                if !waits {
                    wake();
                }
            }
            over.store(true, SeqCst);
            wake();
        });
    }
    fn skip(&mut self, by: f64) {
        let most = self.long.lock().ok().and_then(|l| *l).map_or(f64::MAX, |l| (l - 1.).max(0.));
        self.play((self.at() + by).clamp(0., most));
    }
    fn pause(&mut self) {
        self.touched = Instant::now();
        if self.over.load(SeqCst) {
            self.play(0.);
        } else if self.child.is_some() {
            self.stop();
        } else {
            self.play(self.from);
        }
    }
}
/// "Duration: 00:01:02.50, start: ..."
fn length(t: &str) -> Option<f64> {
    let t = t.split_once("Duration: ")?.1.split(',').next()?;
    t.split(':').try_fold(0., |a, n| Some(a * 60. + n.trim().parse::<f64>().ok()?))
}
fn said(t: f64) -> String {
    let t = t as i64;
    if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) }
}
impl Drop for Film {
    fn drop(&mut self) {
        self.stop();
    }
}
impl App for Film {
    fn name(&self) -> Option<String> {
        Some(name(&self.path))
    }
    fn since(&self) -> Option<Instant> {
        Some(self.opened.map_or(self.touched, |o| o.max(self.touched)))
    }
    fn plays(&self) -> bool {
        self.child.is_some() && !self.over.load(SeqCst)
    }
    fn media(&self) -> Option<crate::desk::Media> {
        let title = self.path.file_stem()?.to_string_lossy().to_string();
        let long = self.long.lock().ok().and_then(|l| *l).unwrap_or(0.);
        Some(crate::desk::Media { title, by: "Film".into(), plays: self.plays(), at: self.at(), long, cover: None, app: "film" })
    }
    fn steer(&mut self, what: &str, to: f64) {
        match what {
            "toggle" => self.pause(),
            "play" if !self.plays() => self.pause(),
            "pause" if self.plays() => self.pause(),
            "next" => self.skip(10.),
            "previous" => self.skip(-10.),
            "seek" => self.play(to),
            _ => {}
        }
    }
    fn tick(&mut self) -> bool {
        let new = self.slot.lock().ok().and_then(|mut s| s.take());
        let any = new.is_some();
        if let Some(rgb) = new {
            self.opened.get_or_insert_with(Instant::now);
            self.photo = Some(Photo { w: SIZE.0, h: SIZE.1, rgb: Arc::new(rgb), quick: true, ..Default::default() });
        }
        let over = self.over.load(SeqCst);
        any || over != std::mem::replace(&mut self.ended, over)
    }
    fn draw(&self, p: &mut Pen, id: u64, (x, y, w, h): R, _: bool) {
        let (plain, quiet, soft) = (p.c.plain(), p.quiet(), p.soft());
        let foot = 20;
        p.c.rect(x, y, w, h - foot, GROUND);
        p.touch((x, y, w, h - foot), id, 1);
        match &self.photo {
            Some(f) => {
                let (dw, dh) = (w.min((h - foot) * SIZE.0 / SIZE.1), (h - foot).min(w * SIZE.1 / SIZE.0));
                p.c.photo((x + (w - dw) / 2, y + (h - foot - dh) / 2, dw, dh), f, (dw * p.g.p, dh * p.g.p));
            }
            None => {
                let t = if self.over.load(SeqCst) { "This film cannot be shown" } else { "One moment" };
                p.c.middle(x, y + h / 2 - 10, w, t, quiet);
            }
        }
        // a curtain, until the first picture is there
        let open = self.opened.map_or(0., |t| both(p.part(t, 620., 0.)));
        if open < 1. && !plain {
            let half = ((w / 2) as f32 * (1. - open)) as i32;
            for (k, x0) in [(0, x), (1, x + w - half)] {
                for i in 0..half {
                    let fold = (if k == 0 { half - i } else { i } + 2) % 12;
                    p.c.rect(x0 + i, y, 1, h - foot, if fold < 2 { GROUND } else if fold < 5 { soft } else { p.line() });
                }
            }
            p.c.rect(x, y, w, 7, soft);
        }
        // stopped, or going on: the sign grows over the picture and is gone
        let t = p.part(self.touched, 420., 0.);
        if t < 1. && self.opened.is_some() && !plain {
            let r = (12. + 14. * out(t)) as i32;
            let (cx, cy) = (x + w / 2, y + (h - foot) / 2);
            p.c.field(cx - r, cy - r, 2 * r, 2 * r, GROUND, TOP, true);
            if self.plays() {
                (0..r).for_each(|i| p.c.rect(cx - r / 3 + i, cy - r / 2 + i / 2, 1, (r - i).max(1), TOP));
            } else {
                p.c.rect(cx - r / 2, cy - r / 2, r / 3, r, TOP);
                p.c.rect(cx + r / 6, cy - r / 2, r / 3, r, TOP);
            }
        }
        let y = y + h - foot;
        p.c.rect(x, y, w, foot, p.ground());
        p.c.rect(x, y, w, 1, p.line());
        p.touch((x, y, w, foot), id, 9);
        tool(p, id, 0, x + 7, y + 1, if self.plays() { "pause" } else { "play" }, false);
        let ty = y + if plain { 4 } else { 7 };
        let (at, long) = (self.at(), self.long.lock().ok().and_then(|l| *l));
        p.c.text(x + 28, ty, &said(at), TOP);
        let end = long.map_or(String::new(), said);
        p.c.right(x + w - 10, ty, &end, quiet);
        let (a, b) = (x + 64, x + w - 48);
        self.bar.set((a, b - a));
        p.c.rect(a, y + 9, b - a, 3, soft);
        if let Some(l) = long.filter(|l| *l > 0.) {
            let k = ((at / l).min(1.) * (b - a) as f64) as i32;
            p.c.rect(a, y + 9, k, 3, p.ink());
            p.c.field(a + k - 3, y + 7, 7, 7, TOP, TOP, p.round);
        }
        p.touch((a - 4, y + 2, b - a + 8, foot - 2), id, 2);
    }
    fn key(&mut self, c: Code, _: u8) -> Reply {
        match c {
            Code::Char(' ' | 'k') | Code::Enter => self.pause(),
            Code::Left => self.skip(-10.),
            Code::Right => self.skip(10.),
            Code::Home | Code::Char('0') => self.play(0.),
            _ => return tell("Space: pause. Left and right: 10 seconds"),
        }
        None
    }
    fn click(&mut self, n: usize, at: (i32, i32), _: bool) -> Reply {
        match n {
            0 | 1 => self.pause(),
            2 => {
                let (x, w) = self.bar.get();
                let l = self.long.lock().ok().and_then(|l| *l)?;
                self.play(((at.0 - x) as f64 / w.max(1) as f64).clamp(0., 0.995) * l);
            }
            _ => {}
        }
        None
    }
    fn least(&self) -> (i32, i32) {
        (200, 130)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn how_long() {
        assert_eq!(length("x\n  Duration: 01:02:03.50, start: 0.0"), Some(3723.5));
        assert_eq!(length("  Duration: N/A, bitrate"), None);
        assert_eq!((said(65.2), said(3723.)), ("1:05".into(), "1:02:03".into()));
        assert!(is_film(Path::new("a/B.MP4")) && is_picture(Path::new("x.JPeG")) && !is_picture(Path::new("png")));
    }
    #[test]
    fn a_picture() {
        let dir = std::env::temp_dir().join(format!("paperdesk-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for n in [2, 10] {
            RgbImage::from_pixel(n, 4, image::Rgb([9, 8, 7])).save(dir.join(format!("{n}.png"))).unwrap();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let mut p = Picture::new(&dir.join("10.png"), Arc::new(move || _ = tx.send(())));
        rx.recv().unwrap();
        assert!(p.tick() && p.at == 1);
        assert_eq!(p.image.as_ref().unwrap().as_ref().unwrap().dimensions(), (10, 4));
        p.turn();
        assert_eq!(p.image.as_ref().unwrap().as_ref().unwrap().dimensions(), (4, 10));
        p.go(1);
        rx.recv().unwrap();
        assert!(p.tick() && p.name().unwrap() == "2.png");
        for n in [2, 10] {
            std::fs::remove_file(dir.join(format!("{n}.png"))).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn a_stopped_film_goes_on_where_it_was() {
        let Some(with) = player() else { return };
        let at = std::env::temp_dir().join(format!("paperdesk-film-{}.mp4", std::process::id()));
        let made = Command::new(&with).args(["-nostdin", "-v", "quiet", "-f", "lavfi", "-i", "testsrc=duration=20:size=160x90:rate=24", "-pix_fmt", "yuv420p", "-y"]).arg(&at).status();
        if !made.is_ok_and(|s| s.success()) {
            return;
        }
        let mut f = Film::new(&at, with, Arc::new(|| {}));
        let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        for _ in 0..60 {
            wait(50);
            if f.at() > 0.5 {
                break;
            }
        }
        f.pause();
        let was = f.at();
        wait(400);
        assert!(was > 0.5 && !f.plays() && (f.at() - was).abs() < 0.01);
        f.pause();
        assert!(f.plays() && f.at() >= was, "{} after {was}", f.at());
        let _ = std::fs::remove_file(at);
    }
}
