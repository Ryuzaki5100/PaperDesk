//! How the machine is: read from the kernel's own files; what a system does not tell is left out.

use std::{fs, time::Instant};

#[derive(Default, Clone, PartialEq)]
pub struct Machine {
    pub load: Option<f32>,
    pub memory: Option<(f32, f32)>, // GB used, GB there
    pub disk: Option<f32>,
    pub heat: Option<i32>,
    pub up: Option<u64>, // seconds
    ticks: (u64, u64),
}

impl Machine {
    pub fn read(&mut self) {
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
                let (a, i) = (
                    all.saturating_sub(self.ticks.0),
                    idle.saturating_sub(self.ticks.1),
                );
                if self.ticks.0 > 0 && a > 0 {
                    self.load = Some(1. - i as f32 / a as f32);
                }
                self.ticks = (all, idle);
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
        let mut v: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c"/".as_ptr(), &mut v) } == 0 && v.f_blocks > 0 {
            self.disk = Some(1. - v.f_bavail as f32 / v.f_blocks as f32);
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
