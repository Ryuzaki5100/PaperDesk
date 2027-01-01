//! The weather of one place, from open-meteo.com, which wants no key and no name. Only the place that was typed in is
//! sent there; without one nothing is asked.

use crate::{
    apps::{tell, App, Reply, Say},
    days,
    draw::{entry, tool, tools, Pen, TOOLS},
    keys::{Code, SHIFT},
    motion::R,
    theme::*,
};
use serde_json::Value;
use std::{
    cell::RefCell,
    process::{Command, Stdio},
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Report {
    pub name: String,
    pub temp: f32,
    pub feels: f32,
    pub code: i64,
    pub wind: f32,
    pub wet: i64,
    pub bright: bool,
    /// hour, code, temperature, is it day
    pub hours: Vec<(i64, i64, f32, bool)>,
    /// day, code, most, least, chance of rain
    pub days: Vec<(i64, i64, f32, f32, i64)>,
}
#[derive(Default)]
pub struct Sky {
    /// what was asked for
    pub place: String,
    unit: String,
    pub report: Option<Report>,
    pub trouble: Option<String>,
    asked: Option<Instant>,
    pub busy: bool,
}
pub type Above = Rc<RefCell<Sky>>;

/// What the numbers stand for: a picture, and a word.
pub fn kind(code: i64, bright: bool) -> (&'static str, &'static str) {
    match code {
        0 => (if bright { "sun" } else { "moon" }, "Clear"),
        1 | 2 => (if bright { "partly" } else { "moon" }, "Some clouds"),
        3 => ("cloud", "Cloudy"),
        45 | 48 => ("fog", "Fog"),
        51..=57 => ("rain", "Drizzle"),
        61 | 80 => ("rain", "Light rain"),
        65 | 67 | 82 => ("rain", "Heavy rain"),
        63..=66 | 81 => ("rain", "Rain"),
        71..=77 | 85 | 86 => ("snow", "Snow"),
        95.. => ("storm", "Thunderstorm"),
        _ => ("cloud", "Cloudy"),
    }
}

impl Sky {
    /// Asks anew if it is time to: another place, or half an hour later.
    pub fn look(&mut self, place: &str, unit: &str, heard: impl Fn(Result<Report, String>) + Send + 'static) -> bool {
        let new = self.place != place || self.unit != unit;
        if new {
            *self = Sky { place: place.into(), unit: unit.into(), ..Default::default() };
        }
        let wait = Duration::from_secs(if self.trouble.is_some() { 120 } else { 1800 });
        if place.is_empty() || self.asked.is_some_and(|t| t.elapsed() < wait) {
            return new;
        }
        (self.asked, self.busy) = (Some(Instant::now()), true);
        let (place, unit) = (place.to_string(), unit.to_string());
        std::thread::spawn(move || heard(ask(&place, &unit)));
        true
    }
    pub fn heard(&mut self, r: Result<Report, String>) {
        self.busy = false;
        match r {
            Ok(r) => (self.report, self.trouble) = (Some(r), None),
            Err(e) => self.trouble = Some(e),
        }
    }
}

fn get(url: &str, with: &[(&str, &str)]) -> Result<Value, String> {
    let mut c = Command::new("curl");
    c.args(["-fsS", "-G", "--max-time", "20"]);
    for (k, v) in with {
        c.args(["--data-urlencode", &format!("{k}={v}")]);
    }
    let o = c.arg(url).stdin(Stdio::null()).stderr(Stdio::null()).output().map_err(|_| "curl is missing on this machine")?;
    serde_json::from_slice(&o.stdout).map_err(|_| "No connection to the weather".into())
}
fn ask(place: &str, unit: &str) -> Result<Report, String> {
    let found = get("https://geocoding-api.open-meteo.com/v1/search", &[("name", place), ("count", "1"), ("language", "en")])?;
    let p = &found["results"][0];
    let (Some(a), Some(b)) = (p["latitude"].as_f64(), p["longitude"].as_f64()) else { return Err(format!("No place is called {place}")) };
    let v = get(
        "https://api.open-meteo.com/v1/forecast",
        &[
            ("latitude", &a.to_string()),
            ("longitude", &b.to_string()),
            ("current", "temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m,is_day"),
            ("hourly", "temperature_2m,weather_code,is_day"),
            ("daily", "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max"),
            ("timezone", "auto"),
            ("forecast_days", "7"),
            ("temperature_unit", if unit == "f" { "fahrenheit" } else { "celsius" }),
        ],
    )?;
    read(&v, p["name"].as_str().unwrap_or(place)).ok_or("The weather could not be read".into())
}
fn read(v: &Value, name: &str) -> Option<Report> {
    let c = &v["current"];
    let n = |v: &Value| v.as_f64().map(|v| v as f32);
    let now = c["time"].as_str()?;
    let (h, d) = (&v["hourly"], &v["daily"]);
    let hours = h["time"]
        .as_array()?
        .iter()
        .enumerate()
        .filter(|(_, t)| t.as_str().is_some_and(|t| t.get(..13) > now.get(..13)))
        .take(24)
        .filter_map(|(i, t)| Some((t.as_str()?.get(11..13)?.parse().ok()?, h["weather_code"][i].as_i64()?, n(&h["temperature_2m"][i])?, h["is_day"][i] == 1)))
        .collect();
    let days = d["time"]
        .as_array()?
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let rain = d["precipitation_probability_max"][i].as_i64().unwrap_or(0);
            Some((days::from_iso(t.as_str()?)?, d["weather_code"][i].as_i64()?, n(&d["temperature_2m_max"][i])?, n(&d["temperature_2m_min"][i])?, rain))
        })
        .collect();
    Some(Report {
        name: name.into(),
        temp: n(&c["temperature_2m"])?,
        feels: n(&c["apparent_temperature"]).unwrap_or(0.),
        code: c["weather_code"].as_i64()?,
        wind: n(&c["wind_speed_10m"]).unwrap_or(0.),
        wet: c["relative_humidity_2m"].as_i64().unwrap_or(0),
        bright: c["is_day"] == 1,
        hours,
        days,
    })
}
pub fn degrees(t: f32) -> String {
    format!("{}", t.round() as i32)
}
/// A temperature, with its small ring.
pub fn large(p: &mut Pen, x: i32, y: i32, t: f32, k: i32) {
    let s = degrees(t);
    p.c.text_k(x, y, &s, TOP, k);
    if !p.c.plain() {
        p.c.frame(x + s.len() as i32 * 6 * k + 1, y, 4, 4, TOP);
    }
}

pub struct Weather {
    sky: Above,
    text: Option<String>,
}
impl Weather {
    pub fn new(sky: Above) -> Weather {
        let text = sky.borrow().place.is_empty().then(String::new);
        Weather { sky, text }
    }
}
impl App for Weather {
    fn least(&self) -> (i32, i32) {
        (230, 150)
    }
    fn loops(&self) -> bool {
        self.sky.borrow().report.is_some() && self.text.is_none()
    }
    fn draw(&self, p: &mut Pen, id: u64, (x, y, w, h): R, front: bool) {
        let (plain, quiet, soft) = (p.c.plain(), p.quiet(), p.soft());
        let s = self.sky.borrow();
        let f = p.d.store.config.widgets.unit == "f";
        tools(p, (x, y, w));
        let name = s.report.as_ref().map_or(s.place.clone(), |r| r.name.clone());
        p.c.text(x + 9, y + if plain { 1 } else { 5 }, if name.is_empty() { "No place yet" } else { &name }, quiet);
        tool(p, id, 1, x + w - 92, y, if f { "in C" } else { "in F" }, false);
        tool(p, id, 0, x + w - 50, y, "Place", self.text.is_some());
        let (y, h) = (y + TOOLS, h - TOOLS);
        if let Some(t) = &self.text {
            p.c.middle(x, y + h / 2 - 22, w, "The weather of which place?", TOP);
            return entry(p, (x + w / 5, y + h / 2 - 8, w * 3 / 5), t, "A city, then Enter", front);
        }
        let Some(r) = &s.report else {
            let t = match (&s.trouble, s.busy) {
                (Some(t), _) => t.as_str(),
                (_, true) => "One moment",
                _ => "Say which place: button at the top",
            };
            return p.c.middle(x, y + h / 2 - 4, w, t, quiet);
        };
        let (pic, word) = kind(r.code, r.bright);
        // it rains, snows and shines as it does outside
        let now = p.plays(id);
        let g = crate::canvas::film(pic, now);
        if plain {
            p.c.icon(x + 8, y + 4, &g, 1, p.paper);
        } else {
            p.c.icon(x + 16, y + 8, &g, 2, p.paper);
        }
        let tx = x + if plain { 48 } else { 98 };
        large(p, tx, y + if plain { 8 } else { 14 }, r.temp, 4);
        p.c.text(tx, y + if plain { 24 } else { 52 }, word, TOP);
        p.c.text(tx, y + if plain { 32 } else { 64 }, &format!("Feels like {}", degrees(r.feels)), quiet);
        if w >= 300 {
            for (k, t) in [format!("Wind {} km/h", r.wind.round()), format!("Humidity {}%", r.wet)].iter().enumerate() {
                p.c.right(x + w - 14, y + if plain { 24 + 8 * k as i32 } else { 52 + 12 * k as i32 }, t, quiet);
            }
        }
        // the next hours
        let top = y + if plain { 48 } else { 82 };
        let how = p.d.store.config.bar.clock.clone();
        let n = (w / 40).min(r.hours.len() as i32).max(1);
        if !plain {
            p.c.rect(x + 8, top - 3, w - 16, 1, soft);
        }
        for (i, h) in r.hours.iter().step_by(2).take(n as usize).enumerate() {
            let cx = x + 6 + i as i32 * ((w - 12) / n);
            let t = if how == "12" { format!("{}{}", (h.0 + 11) % 12 + 1, if h.0 < 12 { "am" } else { "pm" }) } else { format!("{:02}", h.0) };
            p.c.middle(cx, top + 2, (w - 12) / n, &t, quiet);
            p.c.middle(cx, top + if plain { 8 } else { 48 }, (w - 12) / n, &degrees(h.2), TOP);
            if !plain {
                p.c.icon(cx + ((w - 12) / n - 32) / 2, top + 12, &crate::canvas::film(kind(h.1, h.3).0, now.map(|k| k + 3 * i as i32)), 1, p.paper);
            }
        }
        // the next days, each with its span among all
        let top = top + if plain { 24 } else { 64 };
        if !plain {
            p.c.rect(x + 8, top - 4, w - 16, 1, soft);
        }
        let (least, most) = r.days.iter().fold((f32::MAX, f32::MIN), |a, d| (a.0.min(d.3), a.1.max(d.2)));
        let (step, today) = (if plain { 8 } else { 14 }, days::now().0);
        for (i, d) in r.days.iter().enumerate() {
            let ry = top + i as i32 * step;
            if ry + step > y + h {
                break;
            }
            let day = if d.0 == today { "Today".into() } else { days::week(d.0)[..3].to_string() };
            p.c.text(x + 12, ry, &day, TOP);
            p.c.text(x + 52, ry, kind(d.1, true).1, quiet);
            if d.4 >= 20 {
                p.c.right(x + 154, ry, &format!("{}%", d.4), quiet);
            }
            let (a, b) = (x + 186, x + w - 32);
            p.c.right(a - 6, ry, &degrees(d.3), quiet);
            p.c.right(x + w - 12, ry, &degrees(d.2), TOP);
            if !plain && b > a + 20 {
                let at = |t: f32| a + ((t - least) / (most - least).max(1.) * (b - a) as f32) as i32;
                p.c.rect(a, ry + 2, b - a, 3, soft);
                p.c.rect(at(d.3), ry + 2, (at(d.2) - at(d.3)).max(3), 3, p.ink());
            }
        }
    }
    fn key(&mut self, c: Code, m: u8) -> Reply {
        match (c, &mut self.text) {
            (Code::Char(l), t) if m & !SHIFT == 0 => t.get_or_insert_default().push(l),
            (Code::Back, Some(t)) => _ = t.pop(),
            (Code::Esc, _) => self.text = None,
            (Code::Enter, Some(t)) if !t.trim().is_empty() => {
                let t = t.trim().to_string();
                self.text = None;
                return Some(Say::Set("widgets.place", t));
            }
            (Code::Enter, None) => self.text = Some(String::new()),
            _ => {}
        }
        None
    }
    fn click(&mut self, n: usize, _: (i32, i32), _: bool) -> Reply {
        match n {
            0 => self.text = if self.text.is_some() { None } else { Some(String::new()) },
            1 => {
                let f = self.sky.borrow().unit == "f";
                return Some(Say::Set("widgets.unit", if f { "c" } else { "f" }.into()));
            }
            _ => return tell(""),
        }
        None
    }
    fn paste(&mut self, t: &str) {
        self.text.get_or_insert_default().extend(t.chars().filter(|c| !c.is_control()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_report() {
        let v = serde_json::json!({
            "current": {"time": "2027-01-01T11:30", "temperature_2m": -3.6, "apparent_temperature": -8.0, "relative_humidity_2m": 80, "weather_code": 73, "wind_speed_10m": 12.4, "is_day": 1},
            "hourly": {"time": ["2027-01-01T11:00", "2027-01-01T12:00", "2027-01-01T13:00"], "temperature_2m": [-4, -3.1, -3], "weather_code": [3, 71, 0], "is_day": [1, 1, 1]},
            "daily": {"time": ["2027-01-01"], "weather_code": [73], "temperature_2m_max": [-2.1], "temperature_2m_min": [-9], "precipitation_probability_max": [null]},
        });
        let r = read(&v, "Oslo").unwrap();
        assert_eq!((degrees(r.temp).as_str(), kind(r.code, r.bright)), ("-4", ("snow", "Snow")));
        assert_eq!(r.hours.iter().map(|h| h.0).collect::<Vec<_>>(), [12, 13]);
        assert_eq!(r.days, [(days::day(2027, 1, 1), 73, -2.1, -9., 0)]);
        assert!(read(&serde_json::json!({"error": true}), "").is_none());
    }
}
