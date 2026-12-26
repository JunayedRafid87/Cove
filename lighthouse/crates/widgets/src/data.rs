//! What widgets can show, and how it is written. Nothing here asks Windows.
use serde::{Deserialize, Serialize};
use smooth_core::clock::words;
use smooth_core::date::{Date, DAY};
use smooth_core::feeds::{Sky, Town, Weather};
use smooth_core::i18n::{month, weekday};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    /// 0 to 1, like the others.
    pub cpu: f32,
    pub memory: f32,
    pub memory_used: u64,
    pub memory_total: u64,
    pub disk: f32,
    pub disk_free: u64,
    pub battery: Option<f32>,
    pub charging: bool,
}
/// The last answer about the weather, and when it came (UTC).
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub weather: Weather,
    pub at: i64,
}
#[derive(Clone, Debug, Default)]
pub struct Data {
    /// Seconds since 1970 on the user's own clock.
    pub now: i64,
    pub utc: i64,
    pub h24: bool,
    pub week: usize,
    pub load: Option<Load>,
    /// The processor over the last two minutes, 0 to 1, oldest first.
    pub cpu: Vec<f32>,
    pub town: Option<Town>,
    pub report: Option<Report>,
    pub fahrenheit: bool,
}

/// Which news a widget has to hear.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Needs {
    pub seconds: bool,
    pub minutes: bool,
    pub load: bool,
    pub weather: bool,
}

pub const NONE: &str = "–";

impl Data {
    pub fn date(&self) -> Date {
        Date::of(self.now)
    }
    pub fn hms(&self) -> (u32, u32, u32) {
        let s = self.now.rem_euclid(DAY) as u32;
        (s / 3600, s / 60 % 60, s % 60)
    }
    pub fn hour(&self, h: u32) -> u32 {
        if self.h24 {
            h
        } else {
            (h + 11) % 12 + 1
        }
    }
    pub fn half(&self) -> &'static str {
        match (self.h24, self.hms().0 < 12) {
            (true, _) => "",
            (_, true) => "AM",
            _ => "PM",
        }
    }
    /// `9:41`
    pub fn time(&self) -> String {
        let (h, m, _) = self.hms();
        format!("{}:{m:02}", self.hour(h))
    }
    pub fn weather(&self) -> Option<&Weather> {
        self.report.as_ref().map(|r| &r.weather)
    }
    pub fn degrees(&self, c: f32) -> String {
        let t = (if self.fahrenheit { c * 1.8 + 32.0 } else { c }).round() as i32;
        format!("{t}°")
    }
    /// How old the weather is, once that is worth saying.
    pub fn age(&self) -> Option<String> {
        let m = (self.utc - self.report.as_ref()?.at) / 60;
        match m {
            ..=75 => None,
            76..=2879 => Some(format!("{} h ago", (m + 30) / 60)),
            _ => Some(format!("{} days ago", m / 1440)),
        }
    }
    /// A value between 0 and 1, for rings, bars and hands.
    pub fn level(&self, of: &str) -> Option<f32> {
        let (h, m, s) = self.hms();
        let d = self.date();
        let part = self.now.rem_euclid(DAY) as f32 / DAY as f32;
        let load = |f: fn(&Load) -> f32| self.load.as_ref().map(f);
        match of {
            "hour" => Some((h % 12) as f32 / 12.0 + m as f32 / 720.0),
            "minute" => Some(m as f32 / 60.0),
            "second" => Some(s as f32 / 60.0),
            "day" => Some((h * 60 + m) as f32 / 1440.0),
            "week" => Some((((d.weekday() + 7 - self.week) % 7) as f32 + part) / 7.0),
            "month" => Some((d.d as f32 - 1.0 + part) / d.month_len() as f32),
            "year" => {
                let first = Date::new(d.y, 1, 1).days();
                Some((d.days() - first) as f32 / (Date::new(d.y + 1, 1, 1).days() - first) as f32)
            }
            "cpu" => load(|l| l.cpu),
            "memory" => load(|l| l.memory),
            "disk" => load(|l| l.disk),
            "battery" => self.load.as_ref()?.battery,
            "rain" => self.weather()?.hours.first().map(|h| h.3 / 100.0),
            "humidity" => self.weather().map(|w| w.humidity / 100.0),
            _ => None,
        }
    }
    /// The text for one `{name}`; None if there is no such name.
    pub fn value(&self, name: &str) -> Option<String> {
        let (h, m, s) = self.hms();
        let d = self.date();
        let percent = |of: &str| self.level(of).map_or(NONE.into(), |v| format!("{}", (v * 100.0).round()));
        let sky = |f: &dyn Fn(&Weather) -> String| self.weather().map_or(NONE.into(), f);
        let gb = |f: fn(&Load) -> u64| self.load.as_ref().map_or(NONE.into(), |l| bytes(f(l)));
        let short = |s: &str| s.chars().take(3).collect::<String>();
        Some(match name {
            "h" => self.hour(h).to_string(),
            "hh" => format!("{:02}", self.hour(h)),
            "mm" => format!("{m:02}"),
            "ss" => format!("{s:02}"),
            "ampm" => self.half().into(),
            "words" => words(h, m),
            "greeting" => greeting(h).into(),
            "weekday" => weekday(d.weekday()).into(),
            "WEEKDAY" => weekday(d.weekday()).to_uppercase(),
            "wd" => short(weekday(d.weekday())),
            "WD" => short(weekday(d.weekday())).to_uppercase(),
            "month" => month(d.m).into(),
            "MONTH" => month(d.m).to_uppercase(),
            "mon" => short(month(d.m)),
            "MON" => short(month(d.m)).to_uppercase(),
            "day" => d.d.to_string(),
            "dd" => format!("{:02}", d.d),
            "year" => d.y.to_string(),
            "yearday" => (d.days() - Date::new(d.y, 1, 1).days() + 1).to_string(),
            "yearleft" => (Date::new(d.y + 1, 1, 1).days() - d.days()).to_string(),
            "yearpart" => percent("year"),
            "cpu" | "memory" | "disk" | "battery" | "rain" | "humidity" => percent(name),
            "memory_used" => gb(|l| l.memory_used),
            "memory_total" => gb(|l| l.memory_total),
            "disk_free" => gb(|l| l.disk_free),
            "town" => self.town.as_ref().map_or(NONE.into(), |t| t.name.clone()),
            "temp" => sky(&|w| self.degrees(w.temp)),
            "feels" => sky(&|w| self.degrees(w.feels)),
            "high" => sky(&|w| w.days.first().map_or(NONE.into(), |d| self.degrees(d.2))),
            "low" => sky(&|w| w.days.first().map_or(NONE.into(), |d| self.degrees(d.1))),
            "weather" => sky(&|w| sky_name(w.sky, w.day).into()),
            "wind" => sky(&|w| self.wind(w.wind)),
            _ => return None,
        })
    }
    pub fn wind(&self, kmh: f32) -> String {
        if self.fahrenheit {
            format!("{} mph", (kmh * 0.6214).round())
        } else {
            format!("{} km/h", kmh.round())
        }
    }
    /// Put values into a text. Names nobody knows stay, so that whoever wrote them sees it.
    pub fn fill(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(i) = rest.find('{') {
            out += &rest[..i];
            rest = &rest[i..];
            match rest.find('}').and_then(|j| Some((j, self.value(&rest[1..j])?))) {
                Some((j, v)) => {
                    out += &v;
                    rest = &rest[j + 1..];
                }
                None => {
                    out.push('{');
                    rest = &rest[1..];
                }
            }
        }
        out + rest
    }
}

/// What a value called `name` depends on.
pub fn needs_of(name: &str) -> Needs {
    let mut n = Needs::default();
    match name {
        "second" | "ss" => n.seconds = true,
        "cpu" | "memory" | "disk" | "battery" | "memory_used" | "memory_total" | "disk_free" => n.load = true,
        "temp" | "feels" | "high" | "low" | "weather" | "wind" | "rain" | "humidity" | "town" => n.weather = true,
        _ => n.minutes = true,
    }
    n
}
impl std::ops::BitOrAssign for Needs {
    fn bitor_assign(&mut self, o: Needs) {
        self.seconds |= o.seconds;
        self.minutes |= o.minutes;
        self.load |= o.load;
        self.weather |= o.weather;
    }
}

fn greeting(h: u32) -> &'static str {
    match h {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        18..=22 => "Good evening",
        _ => "Good night",
    }
}
pub fn sky_name(s: Sky, day: bool) -> &'static str {
    match s {
        Sky::Clear if day => "Sunny",
        Sky::Clear => "Clear",
        Sky::Partly => "Partly cloudy",
        Sky::Cloudy => "Cloudy",
        Sky::Fog => "Fog",
        Sky::Rain => "Rain",
        Sky::Snow => "Snow",
        Sky::Storm => "Storm",
    }
}
/// `7.4 GB`, `312 GB`, `1.2 TB`
pub fn bytes(b: u64) -> String {
    let g = b as f64 / (1u64 << 30) as f64;
    match g {
        0.0..10.0 => format!("{g:.1} GB"),
        ..1000.0 => format!("{g:.0} GB"),
        _ => format!("{:.1} TB", g / 1024.0),
    }
}

/// Days from today to a date, in words: the number, and what stands below it.
pub fn until(today: Date, to: Date) -> (String, &'static str) {
    let n = to.days() - today.days();
    match n {
        0 => ("Today".into(), ""),
        1 => ("1".into(), "day to go"),
        -1 => ("1".into(), "day ago"),
        2.. => (n.to_string(), "days to go"),
        _ => ((-n).to_string(), "days ago"),
    }
}

/// The days a month shows, in rows of seven; the first row holds the first of the month.
pub fn month_grid(d: Date, week: usize) -> Vec<Date> {
    let first = Date::new(d.y, d.m, 1).week_start(week);
    let end = Date::new(d.y, d.m, d.month_len());
    let rows = (end.days() - first.days()) / 7 + 1;
    (0..rows * 7).map(|i| first.add(i)).collect()
}

/// A line of a checklist.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Todo {
    pub text: String,
    pub done: bool,
}
/// For previews and pictures.
pub fn example() -> Vec<Todo> {
    [("Buy milk and bread", true), ("Call Anna back", false), ("Pay the electricity bill", false)].map(|(t, done)| Todo { text: t.into(), done }).to_vec()
}
/// One widget on the desktop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: u32,
    /// `clock`, `weather`…, or the name of a widget file.
    pub kind: String,
    /// 0 to 2.
    pub size: u8,
    /// The screen it is on, and where, as parts of the free room there.
    pub screen: String,
    pub x: f32,
    pub y: f32,
    pub glass: bool,
    pub locked: bool,
    /// The name of a countdown.
    pub label: String,
    pub date: String,
    /// A clock file instead of the digits.
    pub style: String,
    pub seconds: bool,
    pub show_date: bool,
    /// What a note says.
    pub text: String,
    /// The lines of a checklist. Last, as tables have to be in the file.
    pub todo: Vec<Todo>,
}
impl Default for Item {
    fn default() -> Self {
        Item { id: 0, kind: String::new(), size: 1, screen: String::new(), x: 1.0, y: 0.0, glass: true, locked: false, label: String::new(), date: String::new(), style: String::new(), seconds: false, show_date: true, text: String::new(), todo: vec![] }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub hidden: bool,
    /// None: as Windows has it.
    pub fahrenheit: Option<bool>,
    pub town: Option<Town>,
    pub item: Vec<Item>,
}
impl Config {
    /// What was read may have been written by hand.
    pub fn sane(mut self) -> Config {
        self.item.truncate(60);
        let mut seen = std::collections::HashSet::new();
        for i in &mut self.item {
            i.size = i.size.min(2);
            while i.id == 0 || !seen.insert(i.id) {
                i.id += 1;
            }
        }
        self
    }
    pub fn free_id(&self) -> u32 {
        self.item.iter().map(|i| i.id).max().unwrap_or(0) + 1
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    pub fn data() -> Data {
        Data { now: Date::new(2026, 12, 26).at(13 * 60 + 5) + 7, week: 0, ..Default::default() }
    }
    #[test]
    fn texts_are_filled() {
        let mut d = data();
        assert_eq!(d.fill("{h}:{mm} {ampm}, {weekday} {day} {MON}"), "1:05 PM, Saturday 26 DEC");
        assert_eq!(d.fill("{nonsense} {{h} {temp} {cpu}% {"), "{nonsense} {1 –  –% {".replace("  ", " "));
        assert_eq!(d.fill("{yearday} {yearleft}"), "360 6");
        d.load = Some(Load { cpu: 0.337, disk_free: 312 << 30, ..Default::default() });
        d.h24 = true;
        assert_eq!(d.fill("{hh}{ampm} {cpu} {disk_free} {battery}"), "13 34 312 GB –");
        assert!((d.level("hour").unwrap() - 1.0833 / 12.0).abs() < 1e-3);
    }
    #[test]
    fn counting_days() {
        let t = Date::new(2026, 12, 26);
        assert_eq!(until(t, Date::new(2027, 1, 1)), ("6".into(), "days to go"));
        assert_eq!(until(t, t).0, "Today");
        assert_eq!(until(t, Date::new(2026, 12, 25)), ("1".into(), "day ago"));
    }
    #[test]
    fn months() {
        let g = month_grid(Date::new(2026, 12, 26), 0);
        assert_eq!((g.len(), g[0], g[34]), (35, Date::new(2026, 11, 30), Date::new(2027, 1, 3)));
        assert_eq!(month_grid(Date::new(2026, 2, 3), 6).len(), 28);
    }
    #[test]
    fn age_and_units() {
        let w = Weather { temp: 20.0, feels: 0.0, wind: 10.0, humidity: 0.0, sky: Sky::Clear, day: true, hours: vec![], days: vec![] };
        let mut d = Data { utc: 100_000, report: Some(Report { weather: w, at: 99_000 }), ..data() };
        assert_eq!((d.age(), d.fill("{temp} {high}")), (None, "20° –".into()));
        d.utc += 5 * 3600;
        d.fahrenheit = true;
        assert_eq!((d.age(), d.degrees(20.0)), (Some("5 h ago".into()), "68°".into()));
    }
    #[test]
    fn checklists_are_kept() {
        let todo = vec![Todo { text: "milk \"2 l\"".into(), done: true }, Todo { text: "চা".into(), done: false }];
        let c = Config { item: vec![Item { id: 1, kind: "todo".into(), todo, ..Default::default() }, Item { id: 2, kind: "clock".into(), ..Default::default() }], ..Default::default() };
        let back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert_eq!(back.item, c.item);
    }
    #[test]
    fn files_written_by_hand() {
        let c: Config = toml::from_str("[[item]]\nkind='clock'\nsize=9\n[[item]]\nkind='notes'").unwrap();
        let c = c.sane();
        assert_eq!((c.item[0].id, c.item[0].size, c.item[1].id, c.free_id()), (1, 2, 2, 3));
    }
}
