//! What can be found, what the user usually wants, and the order it is shown in.
use crate::index::Hit;
use crate::pages::PAGES;
use crate::units;
use serde::{Deserialize, Serialize};
use smooth_core::search::{as_url, encode, score, shortcut};

/// How many lines are shown at most.
pub const MOST: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Act {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
    EmptyBin,
}
impl Act {
    /// Something is lost by it, so it wants to be told twice.
    pub fn grave(self) -> bool {
        !matches!(self, Act::Lock | Act::Sleep)
    }
}
const ACTS: [(Act, &str, &[&str]); 6] = [
    (Act::Lock, "Lock", &["lock screen", "lock computer"]),
    (Act::Sleep, "Sleep", &["suspend", "standby"]),
    (Act::SignOut, "Sign out", &["log out", "log off", "logout"]),
    (Act::Restart, "Restart", &["reboot"]),
    (Act::ShutDown, "Shut down", &["shutdown", "turn off", "power off"]),
    (Act::EmptyBin, "Empty the Recycle Bin", &["recycle bin", "empty trash", "empty bin"]),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum What {
    /// By its id, and the program behind it if there is one.
    App(String, String),
    File(String),
    Folder(String),
    Page(String),
    Do(Act),
    Copy(String),
    Web(String),
}
/// Lines of the same kind stay together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Answer,
    Program,
    File,
    Setting,
    Web,
}
impl What {
    pub fn kind(&self) -> Kind {
        match self {
            What::App(..) => Kind::Program,
            What::File(_) | What::Folder(_) => Kind::File,
            What::Page(_) | What::Do(_) => Kind::Setting,
            What::Copy(_) => Kind::Answer,
            What::Web(_) => Kind::Web,
        }
    }
    /// The same thing, however it was found.
    pub fn same(&self, o: &What) -> bool {
        match (self, o) {
            (What::App(a, _), What::App(b, _)) => a == b,
            _ => self == o,
        }
    }
    /// The path on the disk, if it has one.
    pub fn path(&self) -> Option<&str> {
        match self {
            What::File(p) | What::Folder(p) => Some(p),
            What::App(_, p) if !p.is_empty() => Some(p),
            _ => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub title: String,
    /// The quiet words at the right.
    pub about: String,
    pub what: What,
    #[serde(skip)]
    pub score: i32,
}

pub struct App {
    pub id: String,
    pub name: String,
    pub target: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sources {
    pub programs: bool,
    pub files: bool,
    pub settings: bool,
    pub web: bool,
}
impl Default for Sources {
    fn default() -> Self {
        Sources { programs: true, files: true, settings: true, web: true }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Opened {
    /// How often, fading over the weeks.
    count: f32,
    at: i64,
    item: Item,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Pick {
    typed: String,
    what: What,
}
/// What the user opened from here.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Learned {
    opened: Vec<Opened>,
    picks: Vec<Pick>,
}
impl Learned {
    fn faded(o: &Opened, now: i64) -> f32 {
        const HALF: f32 = 14.0 * 86400.0;
        o.count * 0.5f32.powf((now - o.at).max(0) as f32 / HALF)
    }
    pub fn is_empty(&self) -> bool {
        self.opened.is_empty()
    }
    pub fn note(&mut self, typed: &str, item: &Item, now: i64) {
        if matches!(item.what, What::Copy(_) | What::Web(_)) || matches!(item.what, What::Do(a) if a.grave()) {
            return;
        }
        let count = match self.opened.iter().position(|o| o.item.what.same(&item.what)) {
            Some(i) => Self::faded(&self.opened.remove(i), now),
            None => 0.0,
        };
        self.opened.insert(0, Opened { count: count + 1.0, at: now, item: item.clone() });
        if self.opened.len() > 200 {
            // The one that matters least.
            let least = (0..self.opened.len()).min_by(|a, b| Self::faded(&self.opened[*a], now).total_cmp(&Self::faded(&self.opened[*b], now)));
            least.inspect(|i| drop(self.opened.remove(*i)));
        }
        let typed = typed.trim().to_lowercase();
        if !typed.is_empty() {
            self.picks.retain(|p| p.typed != typed);
            self.picks.insert(0, Pick { typed, what: item.what.clone() });
            self.picks.truncate(200);
        }
    }
    pub fn forget(&mut self, what: &What) {
        self.opened.retain(|o| !o.item.what.same(what));
        self.picks.retain(|p| !p.what.same(what));
    }
    /// How much more a thing counts because it was opened before.
    fn boost(&self, typed: &str, what: &What, now: i64) -> i32 {
        let often = self.opened.iter().find(|o| o.item.what.same(what)).map_or(0.0, |o| (1.0 + Self::faded(o, now)).ln() * 90.0);
        // Chosen for these very letters, or for some that began with them.
        let meant = self.picks.iter().find(|p| p.typed.starts_with(typed)).is_some_and(|p| p.what.same(what));
        (often as i32).min(260) + if meant { 260 } else { 0 }
    }
    /// The last things, for an empty field.
    pub fn recent(&self, on: Sources, max: usize) -> Vec<Item> {
        let shown = |k: Kind| match k {
            Kind::Program => on.programs,
            Kind::File => on.files,
            _ => on.settings,
        };
        self.opened.iter().map(|o| o.item.clone()).filter(|i| shown(i.what.kind())).take(max).collect()
    }
}

/// The folder a path is in, as people say it: `Documents › Work`.
pub fn place(path: &str) -> String {
    let p = path.trim_end_matches('\\');
    let Some((dir, _)) = p.rsplit_once('\\') else { return "Drive".into() };
    let parts: Vec<&str> = dir.split('\\').filter(|s| !s.is_empty()).collect();
    let from = if parts.len() > 2 && parts[1].eq_ignore_ascii_case("users") { 3 } else { 0 };
    match &parts[from.min(parts.len())..] {
        [] => "Your folder".into(),
        [a] => a.to_string(),
        [.., a, b] => format!("{a} › {b}"),
    }
}
pub fn file_item(h: &Hit) -> Item {
    Item { title: h.name.clone(), about: place(&h.path), what: if h.folder { What::Folder(h.path.clone()) } else { What::File(h.path.clone()) }, score: h.score - 60 }
}

fn stem(p: &str) -> &str {
    let n = p.rsplit('\\').next().unwrap_or(p);
    n.rsplit_once('.').map_or(n, |x| x.0)
}
/// Everything that is known without looking at the disk.
pub fn known(typed: &str, apps: &[App], on: Sources) -> Vec<Item> {
    let q = typed.trim();
    let words = q.split_whitespace().count().max(1) as i32;
    let mut out = vec![];
    if q.is_empty() {
        return out;
    }
    if let Some(a) = units::answer(q) {
        out.push(Item { title: a.answer.clone(), about: a.asked, what: What::Copy(units::plain(&a.answer)), score: 5000 });
    }
    // The middle of a word is too little to go by when only a letter or two were typed.
    let least = |inside_too: bool| words * if inside_too && q.chars().count() > 2 { 100 } else { 480 };
    if on.programs {
        for a in apps {
            let by_name = score(q, &a.name);
            let by_file = score(q, stem(&a.target)).filter(|s| *s >= 700 * words).map(|s| s - 150);
            if let Some(s) = by_name.max(by_file).filter(|s| *s >= least(true)) {
                out.push(Item { title: a.name.clone(), about: "Program".into(), what: What::App(a.id.clone(), a.target.clone()), score: s + 40 });
            }
        }
    }
    let best = |title: &str, more: &[&str]| score(q, title).max(more.iter().filter(|_| q.chars().count() > 2).filter_map(|m| score(q, m)).max().map(|s| s - 90)).filter(|s| *s >= least(false));
    if on.settings {
        for (title, link, more) in PAGES {
            // Many of the older ones are in the Start menu as well.
            if let Some(s) = best(title, more).filter(|_| !apps.iter().any(|a| on.programs && a.name.eq_ignore_ascii_case(title))) {
                out.push(Item { title: title.to_string(), about: "Setting".into(), what: What::Page(link.to_string()), score: s - 80 });
            }
        }
        for (act, title, more) in ACTS {
            if let Some(s) = best(title, more) {
                out.push(Item { title: title.into(), about: "Windows".into(), what: What::Do(act), score: s - 60 });
            }
        }
    }
    if let Some(url) = as_url(q) {
        out.push(Item { title: format!("Open {q}"), about: "Website".into(), what: What::Web(url), score: 2000 });
    } else if let Some((name, url)) = shortcut(q).filter(|_| on.web) {
        out.push(Item { title: format!("Search {name} for “{}”", q.split_once(' ').map_or("", |x| x.1.trim())), about: String::new(), what: What::Web(url), score: 1900 });
    }
    out
}

/// Order what was found: the best first, then the rest by kind, the web last.
pub fn arrange(typed: &str, mut items: Vec<Item>, learned: &Learned, on: Sources, engine: &str, now: i64) -> Vec<Item> {
    let q = typed.trim().to_lowercase();
    for i in &mut items {
        i.score += learned.boost(&q, &i.what, now);
    }
    // Stable, so that programs come before files that fit as well.
    items.sort_by_key(|i| std::cmp::Reverse(i.score));
    let words = q.split_whitespace().count().max(1) as i32;
    // Letters found somewhere in the middle only matter while there is nothing better.
    if items.iter().filter(|i| i.score >= 560 * words && i.what.kind() != Kind::Answer).count() >= 3 {
        items.retain(|i| i.score >= 400 * words);
    }
    let room = MOST - on.web as usize;
    let (mut files, mut pages) = (0, 0);
    let mixed = items.iter().any(|i| i.what.kind() == Kind::Program);
    items.retain(|i| match i.what.kind() {
        Kind::File => {
            files += 1;
            files <= if mixed { 4 } else { 6 }
        }
        Kind::Setting => {
            pages += 1;
            pages <= 3
        }
        _ => true,
    });
    items.truncate(room);
    let mut order: Vec<Kind> = vec![];
    for i in items.iter().skip(1) {
        if !order.contains(&i.what.kind()) {
            order.push(i.what.kind());
        }
    }
    if items.len() > 2 {
        // The kind of the best one goes on right below it.
        let first = items[0].what.kind();
        order.sort_by_key(|k| *k != first);
        items[1..].sort_by_key(|i| order.iter().position(|k| *k == i.what.kind()));
    }
    if on.web && !q.is_empty() {
        items.push(Item { title: format!("Search the web for “{}”", typed.trim()), about: String::new(), what: What::Web(format!("{engine}{}", encode(typed.trim()))), score: 0 });
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app(n: &str, t: &str) -> App {
        App { id: n.into(), name: n.into(), target: t.into() }
    }
    fn apps() -> Vec<App> {
        vec![app("Discord", ""), app("Visual Studio Code", r"C:\x\Code.exe"), app("Word", r"C:\x\WINWORD.EXE"), app("Paint", ""), app("Device Manager", "")]
    }
    fn hit(p: &str, score: i32) -> Hit {
        Hit { path: p.into(), name: p.rsplit('\\').next().unwrap().into(), folder: false, score }
    }
    fn go(q: &str, files: &[Hit], l: &Learned) -> Vec<String> {
        let on = Sources::default();
        let mut v = known(q, &apps(), on);
        v.extend(files.iter().map(file_item));
        arrange(q, v, l, on, "https://s/?q=", 1000).into_iter().map(|i| i.title).collect()
    }
    #[test]
    fn best_first_web_last() {
        let l = Learned::default();
        let v = go("dis", &[hit(r"C:\Users\Me\Documents\dis.txt", 1010), hit(r"C:\Users\Me\discs.txt", 812)], &l);
        assert_eq!(v[..2], ["dis.txt", "discs.txt"]);
        assert!(v.contains(&"Discord".into()) && v.contains(&"Display".into()));
        assert_eq!(v.last().unwrap(), "Search the web for “dis”");
        assert!(v.len() <= MOST);
        assert_eq!(go("winword", &[], &l)[0], "Word");
        assert_eq!(go("2+2", &[], &l)[0], "4");
        assert_eq!(go("dark mode", &[], &l)[0], "Colours");
        assert_eq!(go("reboot", &[], &l)[0], "Restart");
        assert_eq!(go("device man", &[], &l).iter().filter(|t| *t == "Device Manager").count(), 1);
        assert_eq!(go("github.com", &[], &l)[0], "Open github.com");
        assert_eq!(go("a&b", &[], &l), ["Search the web for “a&b”"]);
    }
    #[test]
    fn learns_and_forgets() {
        let mut l = Learned::default();
        assert_ne!(go("d", &[], &l)[0], "Device Manager");
        let dm = Item { title: "Device Manager".into(), about: "Program".into(), what: What::App("Device Manager".into(), String::new()), score: 0 };
        l.note("dev", &dm, 900);
        assert_eq!(go("d", &[], &l)[0], "Device Manager");
        assert_eq!(l.recent(Sources::default(), 5).len(), 1);
        assert!(l.recent(Sources { programs: false, ..Default::default() }, 5).is_empty());
        // It goes into a file and comes back.
        let t = toml::to_string_pretty(&l).unwrap();
        assert_eq!(toml::from_str::<Learned>(&t).unwrap().recent(Sources::default(), 5)[0].title, "Device Manager");
        // Nothing dangerous is ever one key away.
        l.note("", &Item { title: "Shut down".into(), about: String::new(), what: What::Do(Act::ShutDown), score: 0 }, 950);
        assert_eq!(l.recent(Sources::default(), 5).len(), 1);
        l.forget(&dm.what);
        assert!(l.is_empty());
    }
    #[test]
    fn places() {
        assert_eq!(place(r"C:\Users\Me\Documents\Work\a.txt"), "Documents › Work");
        assert_eq!(place(r"C:\Users\Me\a.txt"), "Your folder");
        assert_eq!(place(r"C:\Users\Me\Desktop\a.txt"), "Desktop");
        assert_eq!(place(r"D:\Films\a.mkv"), "D: › Films");
        assert_eq!(place(r"D:\"), "Drive");
    }
}
