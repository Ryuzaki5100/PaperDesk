//! Days and times: counted in days since 1 January 1970 and in minutes of a day, in the machine's own time zone.

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEK: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// Year, month from 1, day from 1.
pub fn civil(day: i64) -> (i64, i64, i64) {
    let z = day + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, doy - (153 * mp + 2) / 5 + 1)
}
pub fn day(y: i64, m: i64, d: i64) -> i64 {
    let y = y - (m <= 2) as i64;
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    y.div_euclid(400) * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
pub fn length(y: i64, m: i64) -> i64 {
    if m == 12 { 31 } else { day(y, m + 1, 1) - day(y, m, 1) }
}
/// 0 is Monday.
pub fn weekday(d: i64) -> i64 {
    (d + 3).rem_euclid(7)
}
/// The day and the minute it is.
pub fn now() -> (i64, i32) {
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        libc::localtime_r(&now, &mut t);
    }
    (day(t.tm_year as i64 + 1900, t.tm_mon as i64 + 1, t.tm_mday as i64), t.tm_hour * 60 + t.tm_min)
}
/// The same day so many months on, or the last one of that month.
pub fn months_on(d: i64, by: i64) -> i64 {
    let (y, m, dd) = civil(d);
    let n = y * 12 + m - 1 + by;
    let (y, m) = (n.div_euclid(12), n.rem_euclid(12) + 1);
    day(y, m, dd.min(length(y, m)))
}

pub fn iso(d: i64) -> String {
    let (y, m, d) = civil(d);
    format!("{y:04}-{m:02}-{d:02}")
}
pub fn from_iso(t: &str) -> Option<i64> {
    let mut p = t.get(..10)?.split('-').map(|n| n.parse::<i64>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    ((1..=12).contains(&m) && (1..=length(y, m)).contains(&d)).then(|| day(y, m, d))
}
pub fn month(m: i64) -> &'static str {
    MONTHS[(m - 1).clamp(0, 11) as usize]
}
pub fn week(d: i64) -> &'static str {
    WEEK[weekday(d) as usize]
}
pub fn clock(min: i32, how: &str) -> String {
    let (h, m) = (min / 60, min % 60);
    if how == "12" { format!("{}:{m:02} {}", (h + 11) % 12 + 1, if h < 12 { "AM" } else { "PM" }) } else { format!("{h:02}:{m:02}") }
}
/// As one says it today.
pub fn said(d: i64, today: i64) -> String {
    match d - today {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        2..=6 => week(d).into(),
        _ => {
            let (y, m, dd) = civil(d);
            let year = if y == civil(today).0 { String::new() } else { format!(" {y}") };
            format!("{} {dd} {}{year}", &week(d)[..3], &month(m)[..3])
        }
    }
}

/// 14:30, 9:05, 3pm, 3:15pm
fn time(w: &str) -> Option<i32> {
    let w = w.to_lowercase();
    let (t, late) = match (w.strip_suffix("pm"), w.strip_suffix("am")) {
        (Some(t), _) => (t, Some(true)),
        (_, Some(t)) => (t, Some(false)),
        _ => (w.as_str(), None),
    };
    let (h, m) = match t.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h.parse::<i32>().ok()?, m.parse::<i32>().ok()?),
        None if late.is_some() => (t.parse().ok()?, 0),
        _ => return None,
    };
    let h = match late {
        Some(_) if !(1..=12).contains(&h) => return None,
        Some(l) => h % 12 + if l { 12 } else { 0 },
        None => h,
    };
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}
fn named(w: &str, all: &[&str]) -> Option<i64> {
    let w = w.to_lowercase();
    (w.len() >= 3).then(|| all.iter().position(|n| n.to_lowercase() == w || n[..3].to_lowercase() == w).map(|i| i as i64))?
}
/// What a few words at the edge of a line say about when.
fn when(w: &[&str], now: (i64, i32)) -> Option<(Option<i64>, Option<i32>)> {
    match w {
        [a] => match a.to_lowercase().as_str() {
            "today" => Some((Some(now.0), None)),
            "tonight" => Some((Some(now.0), Some(20 * 60))),
            "tomorrow" => Some((Some(now.0 + 1), None)),
            _ => time(a).map(|t| (None, Some(t))).or_else(|| named(a, &WEEK).map(|n| (Some(now.0 + 1 + (n - weekday(now.0 + 1)).rem_euclid(7)), None))),
        },
        [a, b] if a.eq_ignore_ascii_case("at") => time(b).map(|t| (None, Some(t))),
        [a, b] if a.eq_ignore_ascii_case("on") => named(b, &WEEK).and_then(|_| when(&[b], now)),
        [a, b] => {
            let (d, m) = match (a.parse::<i64>(), b.parse::<i64>()) {
                (Ok(d), Err(_)) => (d, named(b, &MONTHS)? + 1),
                (Err(_), Ok(d)) => (d, named(a, &MONTHS)? + 1),
                _ => return None,
            };
            let y = civil(now.0).0;
            let y = if day(y, m, d) < now.0 { y + 1 } else { y };
            (1..=length(y, m)).contains(&d).then(|| (Some(day(y, m, d)), None))
        }
        [a, n, u] if a.eq_ignore_ascii_case("in") => {
            let n: i64 = n.parse().ok().filter(|n| (0..100_000).contains(n))?;
            let min = match u.to_lowercase().trim_end_matches('s') {
                "min" | "minute" => n,
                "h" | "hour" => n * 60,
                "day" => return Some((Some(now.0 + n), None)),
                "week" => return Some((Some(now.0 + 7 * n), None)),
                _ => return None,
            };
            let all = now.1 as i64 + min;
            Some((Some(now.0 + all / 1440), Some((all % 1440) as i32)))
        }
        _ => None,
    }
}
/// Words, and when: "Dentist tomorrow 9:00", "14:30 Lunch", "Tea in 5 min". Only what stands at one of the ends counts.
pub fn read(t: &str, now: (i64, i32)) -> (String, Option<i64>, Option<i32>) {
    let mut w: Vec<&str> = t.split_whitespace().collect();
    let (mut d, mut m) = (None, None);
    'more: while w.len() > 1 {
        for n in [3, 2, 1] {
            if w.len() <= n {
                continue;
            }
            for (from, rest) in [(w.len() - n, 0..w.len() - n), (0, n..w.len())] {
                if let Some((a, b)) = when(&w[from..from + n], now) {
                    if (a.is_some() && d.is_some()) || (b.is_some() && m.is_some()) {
                        continue;
                    }
                    (d, m) = (d.or(a), m.or(b));
                    w = w[rest].to_vec();
                    continue 'more;
                }
            }
        }
        break;
    }
    (w.join(" "), d, m)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_calendar() {
        for d in (-200_000..200_000).step_by(37) {
            let (y, m, dd) = civil(d);
            assert_eq!(day(y, m, dd), d);
        }
        let d = day(2027, 1, 1);
        assert_eq!((week(d), iso(d).as_str(), from_iso("2027-01-01")), ("Friday", "2027-01-01", Some(d)));
        assert_eq!((length(2028, 2), length(2027, 2), length(2027, 12)), (29, 28, 31));
        assert_eq!(civil(months_on(day(2027, 1, 31), 1)), (2027, 2, 28));
        assert_eq!(civil(months_on(day(2027, 1, 31), -2)), (2026, 11, 30));
        assert_eq!((from_iso("2027-02-30"), from_iso("x")), (None, None));
    }
    #[test]
    fn words() {
        let now = (day(2027, 1, 1), 23 * 60 + 58);
        let r = |t: &str| read(t, now);
        assert_eq!(r("Dentist tomorrow 9:00"), ("Dentist".into(), Some(now.0 + 1), Some(540)));
        assert_eq!(r("14:30 Lunch with Mia"), ("Lunch with Mia".into(), None, Some(870)));
        assert_eq!(r("Tea in 5 min"), ("Tea".into(), Some(now.0 + 1), Some(3)));
        assert_eq!(r("call home on monday at 3pm"), ("call home".into(), Some(now.0 + 3), Some(900)));
        assert_eq!(r("Taxes 15 april"), ("Taxes".into(), Some(day(2027, 4, 15)), None));
        assert_eq!(r("friday"), ("friday".into(), None, None));
        assert_eq!(r("friday film"), ("film".into(), Some(now.0 + 7), None));
        assert_eq!(r("buy 3 eggs"), ("buy 3 eggs".into(), None, None));
        assert_eq!((clock(0, "12"), clock(785, "24")), ("12:00 AM".into(), "13:05".into()));
    }
}
