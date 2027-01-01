//! How the machine is: read from the kernel, on Linux from its files, on a Mac by asking it. What a system does not tell
//! is left out.

use std::{
    collections::VecDeque,
    fs,
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        Arc, Mutex,
    },
    time::Instant,
};

#[derive(Default, Clone)]
pub struct Machine {
    pub load: Option<f32>,
    pub memory: Option<(f32, f32)>, // GB used, GB there
    pub disk: Option<f32>,
    pub room: Option<(f32, f32)>, // the disk: GB used, GB there
    pub heat: Option<i32>,
    pub up: Option<u64>, // seconds
    pub cores: usize,
    /// bytes a second: in, out
    pub net: Option<(f32, f32)>,
    /// how busy it was, the newest last
    pub past: VecDeque<f32>,
    pub system: String,
    top: Arc<Mutex<Vec<(String, f32)>>>,
    asks: Arc<AtomicBool>,
    ticks: (u64, u64),
    bytes: Option<(u64, u64, Instant)>,
}

/// A Mac says it only when asked.
#[cfg(target_os = "macos")]
mod mac {
    use std::sync::OnceLock;
    extern "C" {
        fn mach_host_self() -> u32;
        fn host_statistics(host: u32, what: i32, to: *mut u32, n: *mut u32) -> i32;
        fn host_statistics64(host: u32, what: i32, to: *mut u32, n: *mut u32) -> i32;
    }
    fn host() -> u32 {
        static HOST: OnceLock<u32> = OnceLock::new();
        *HOST.get_or_init(|| unsafe { mach_host_self() })
    }
    /// All of its time so far, and how much of it idle.
    pub fn ticks() -> Option<(u64, u64)> {
        let (mut v, mut n) = ([0u32; 4], 4);
        // 3: the processor's time: programs, system, idle, programs that give way
        (unsafe { host_statistics(host(), 3, v.as_mut_ptr(), &mut n) } == 0).then(|| (v.iter().map(|x| *x as u64).sum(), v[2] as u64))
    }
    pub fn number<T: Default>(name: &std::ffi::CStr) -> Option<T> {
        let (mut v, mut n) = (T::default(), std::mem::size_of::<T>());
        let r = unsafe { libc::sysctlbyname(name.as_ptr(), (&mut v as *mut T).cast(), &mut n, std::ptr::null_mut(), 0) };
        (r == 0 && n == std::mem::size_of::<T>()).then_some(v)
    }
    /// As the Activity Monitor counts it, in GB.
    pub fn memory() -> Option<(f32, f32)> {
        let all: u64 = number(c"hw.memsize")?;
        let mut v: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
        let mut n = (std::mem::size_of_val(&v) / 4) as u32;
        if unsafe { host_statistics64(host(), 4, (&mut v as *mut libc::vm_statistics64).cast(), &mut n) } != 0 {
            return None;
        }
        let pages = (v.internal_page_count as u64).saturating_sub(v.purgeable_count as u64) + v.wire_count as u64 + v.compressor_page_count as u64;
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
        let gb = (1u64 << 30) as f32;
        Some(((pages * page) as f32 / gb, all as f32 / gb))
    }
    pub fn up() -> Option<u64> {
        let (mut t, mut n): (libc::timeval, _) = (unsafe { std::mem::zeroed() }, std::mem::size_of::<libc::timeval>());
        let r = unsafe { libc::sysctlbyname(c"kern.boottime".as_ptr(), (&mut t as *mut libc::timeval).cast(), &mut n, std::ptr::null_mut(), 0) };
        let now = unsafe { libc::time(std::ptr::null_mut()) };
        (r == 0 && t.tv_sec > 0).then(|| (now - t.tv_sec).max(0) as u64)
    }
    /// Bytes that came and went, over all but the inner way.
    pub fn bytes() -> Option<(u64, u64)> {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if unsafe { libc::getifaddrs(&mut list) } != 0 {
            return None;
        }
        let (mut at, mut sum) = (list, (0, 0));
        while let Some(i) = unsafe { at.as_ref() } {
            let link = !i.ifa_addr.is_null() && unsafe { (*i.ifa_addr).sa_family } as i32 == libc::AF_LINK;
            if link && !i.ifa_data.is_null() && unsafe { std::ffi::CStr::from_ptr(i.ifa_name) }.to_bytes().starts_with(b"en") {
                let d = unsafe { &*(i.ifa_data as *const libc::if_data) };
                sum = (sum.0 + d.ifi_ibytes as u64, sum.1 + d.ifi_obytes as u64);
            }
            at = i.ifa_next;
        }
        unsafe { libc::freeifaddrs(list) };
        Some(sum)
    }
}

fn system() -> String {
    let t = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = t.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map(|n| n.trim_matches('"').to_string());
    if cfg!(target_os = "macos") { "macOS".into() } else { name.unwrap_or("Linux".into()) }
}
/// The programs that are busiest right now, in percent of one core.
fn busiest() -> Vec<(String, f32)> {
    let mut all: Vec<(String, f32)> = vec![];
    if cfg!(target_os = "macos") {
        let o = std::process::Command::new("/bin/ps").args(["-Aceo", "pcpu=,comm=", "-r"]).stdin(std::process::Stdio::null()).output();
        let t = o.map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
        all.extend(t.lines().take(12).filter_map(|l| {
            let (a, b) = l.trim().split_once(' ')?;
            Some((b.trim().to_string(), a.replace(',', ".").parse().ok()?))
        }));
    } else {
        // what each has used, twice with a while between
        let look = || -> std::collections::HashMap<u32, (String, u64)> {
            let one = |e: fs::DirEntry| {
                let id: u32 = e.file_name().to_str()?.parse().ok()?;
                let t = fs::read_to_string(e.path().join("stat")).ok()?;
                let (a, b) = (t.find('(')?, t.rfind(')')?);
                let v: Vec<&str> = t[b + 1..].split_whitespace().collect();
                Some((id, (t[a + 1..b].to_string(), v.get(11)?.parse::<u64>().ok()? + v.get(12)?.parse::<u64>().ok()?)))
            };
            fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(one).collect()
        };
        let (a, t) = (look(), Instant::now());
        std::thread::sleep(std::time::Duration::from_millis(900));
        let (b, s) = (look(), t.elapsed().as_secs_f32());
        let tick = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f32;
        all.extend(b.into_iter().filter_map(|(id, (n, v))| Some((n, v.saturating_sub(a.get(&id)?.1) as f32 / tick / s * 100.))));
    }
    // one name once
    let mut sum: Vec<(String, f32)> = vec![];
    for (n, v) in all {
        match sum.iter_mut().find(|o| o.0 == n) {
            Some(o) => o.1 += v,
            None => sum.push((n, v)),
        }
    }
    sum.sort_by(|a, b| b.1.total_cmp(&a.1));
    sum.truncate(5);
    sum
}

impl Machine {
    pub fn top(&self) -> Vec<(String, f32)> {
        self.top.lock().map_or(vec![], |t| t.clone())
    }
    /// Asks for the busiest programs; they are there a moment later.
    pub fn ask(&self) {
        if self.asks.swap(true, SeqCst) {
            return;
        }
        let (top, asks) = (self.top.clone(), self.asks.clone());
        std::thread::spawn(move || {
            let v = busiest();
            if let Ok(mut t) = top.lock() {
                *t = v;
            }
            asks.store(false, SeqCst);
        });
    }
    fn time(&mut self, all: u64, idle: u64) {
        let (a, i) = (all.saturating_sub(self.ticks.0), idle.saturating_sub(self.ticks.1));
        if self.ticks.0 > 0 && a > 0 {
            let v = (1. - i as f32 / a as f32).clamp(0., 1.);
            self.load = Some(v);
            self.past.push_back(v);
            if self.past.len() > 90 {
                self.past.pop_front();
            }
        }
        self.ticks = (all, idle);
    }
    pub fn read(&mut self) {
        if self.cores == 0 {
            self.cores = std::thread::available_parallelism().map_or(1, |n| n.get());
            self.system = system();
        }
        let file = |p: &str| fs::read_to_string(p).ok();
        if let Some(s) = file("/proc/stat") {
            let v: Vec<u64> = s
                .lines()
                .next()
                .unwrap_or("")
                .split_whitespace()
                .skip(1)
                .filter_map(|x| x.parse().ok())
                .collect();
            if v.len() > 4 {
                let (all, idle) = (v.iter().take(8).sum::<u64>(), v[3] + v[4]);
                self.time(all, idle);
            }
        }
        if let Some(s) = file("/proc/meminfo") {
            let get = |k: &str| {
                s.lines()
                    .find_map(|l| {
                        l.strip_prefix(k)?
                            .trim()
                            .split(' ')
                            .next()?
                            .parse::<f32>()
                            .ok()
                    })
                    .map(|v| v / 1048576.)
            };
            if let (Some(all), Some(free)) = (get("MemTotal:"), get("MemAvailable:")) {
                self.memory = Some((all - free, all));
            }
        }
        self.heat = file("/sys/class/thermal/thermal_zone0/temp")
            .and_then(|s| s.trim().parse::<i32>().ok())
            .map(|t| t / 1000);
        self.up = file("/proc/uptime").and_then(|s| s.split('.').next()?.parse().ok());
        #[cfg(not(target_os = "macos"))]
        let bytes = file("/proc/net/dev").map(|s| {
            s.lines().skip(2).filter_map(|l| l.split_once(':')).filter(|l| l.0.trim() != "lo").fold((0u64, 0u64), |sum, l| {
                let v: Vec<u64> = l.1.split_whitespace().map(|n| n.parse().unwrap_or(0)).collect();
                (sum.0 + v.first().unwrap_or(&0), sum.1 + v.get(8).unwrap_or(&0))
            })
        });
        #[cfg(target_os = "macos")]
        let bytes = {
            if let Some((all, idle)) = mac::ticks() {
                self.time(all, idle);
            }
            (self.memory, self.up) = (mac::memory(), mac::up());
            mac::bytes()
        };
        if let Some((i, o)) = bytes {
            let now = Instant::now();
            if let Some((a, b, t)) = self.bytes {
                let s = (now - t).as_secs_f32().max(0.1);
                // counters begin anew every now and then
                let per = |new: u64, old: u64| new.checked_sub(old).map_or(0., |d| d as f32 / s);
                self.net = Some((per(i, a), per(o, b)));
            }
            self.bytes = Some((i, o, now));
        }
        let mut v: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c"/".as_ptr(), &mut v) } == 0 && v.f_blocks > 0 {
            self.disk = Some(1. - v.f_bavail as f32 / v.f_blocks as f32);
            let gb = |n: u64| (n as f64 * v.f_frsize as f64 / 1e9) as f32;
            self.room = Some((gb(v.f_blocks as u64) - gb(v.f_bavail as u64), gb(v.f_blocks as u64)));
        }
    }
}

/// "02:41" or "2:41 AM", and "1 Jan"
pub fn clock(how: &str) -> (String, String) {
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        libc::localtime_r(&now, &mut t);
    }
    let time = if how == "12" {
        format!(
            "{}:{:02} {}",
            (t.tm_hour + 11) % 12 + 1,
            t.tm_min,
            if t.tm_hour < 12 { "AM" } else { "PM" }
        )
    } else {
        format!("{:02}:{:02}", t.tm_hour, t.tm_min)
    };
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    (
        time,
        format!("{} {}", t.tm_mday, month[t.tm_mon.clamp(0, 11) as usize]),
    )
}

/// 2027-01-01T02:41:00
pub fn stamp() -> String {
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        libc::localtime_r(&now, &mut t);
    }
    let (y, m) = (t.tm_year + 1900, t.tm_mon + 1);
    format!("{y}-{m:02}-{:02}T{:02}:{:02}:{:02}", t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec)
}

/// A day and a time, short; of other years the year.
pub fn when(at: i64) -> String {
    let of = |at: libc::time_t| unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&at, &mut t);
        t
    };
    let (t, now) = (of(at as libc::time_t), of(unsafe { libc::time(std::ptr::null_mut()) }));
    let m = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][t.tm_mon.clamp(0, 11) as usize];
    if t.tm_year == now.tm_year { format!("{} {m} {:02}:{:02}", t.tm_mday, t.tm_hour, t.tm_min) } else { format!("{} {m} {}", t.tm_mday, t.tm_year + 1900) }
}

pub struct Every {
    last: Option<Instant>,
    ms: u128,
}
impl Every {
    pub fn new(ms: u128) -> Every {
        Every { last: None, ms }
    }
    pub fn due(&mut self) -> bool {
        let due = self.last.is_none_or(|t| t.elapsed().as_millis() >= self.ms);
        if due {
            self.last = Some(Instant::now());
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn everything_is_known() {
        let mut m = Machine::default();
        m.read();
        // a machine that is busy counts its time late
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(300));
            m.read();
            if m.load.is_some() && m.net.is_some() {
                break;
            }
        }
        let (a, b) = m.memory.unwrap();
        assert!(a > 0. && a < b && m.load.is_some() && m.disk.is_some() && m.up.is_some() && m.net.is_some() && m.cores > 0);
        // where programs are built, the others may be hidden
        let _ = busiest();
    }
}
