//! What the page, the widgets and their options share.
use crate::data::{Config, Data, Item, Load, Needs, Report};
use crate::draw::{self, Pictures, KINDS};
use crate::engine::{self, Layer, Shape, Style};
use crate::layout::{self, Px};
use crate::os::{self, Screen};
use crate::Desk;
use lh_kit::{store, Bitmap, Cx, Kind, Place, Spec, WinId};
use lh_os::image::Pixels;
use lh_os::util::{self, thread};
use smooth_core::date::Date;
use smooth_core::feeds::{self, Town};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type Shared = Rc<RefCell<State>>;
pub const LOAD: u8 = 1;
pub const WEATHER: u8 = 2;
pub const SAVE: u8 = 3;
/// Weather is asked for this often, and this soon after it did not work; seconds.
const FRESH: i64 = 30 * 60;
const RETRY: i64 = 5 * 60;

/// What threads bring back.
enum News {
    Load(Load),
    Weather(Option<String>, Town),
    Towns(String, Option<Vec<Town>>),
    Picture(String, Option<Pixels>),
    Wall(Pixels),
}
pub struct Entry {
    pub key: String,
    pub style: Result<Rc<Style>, String>,
    pub clock: bool,
    pub own: bool,
}
struct Open {
    win: WinId,
    glass: bool,
    size: (f32, f32),
}
#[derive(Default)]
pub struct State {
    pub cfg: Config,
    pub data: Data,
    pub styles: Vec<Entry>,
    pub pics: Pictures,
    pub wall: Option<Rc<Bitmap>>,
    /// The main window, while the page shows.
    pub page: Option<WinId>,
    pub shown: bool,
    /// What went wrong with files that were dropped.
    pub trouble: String,
    /// The last search for a place, and what came of it; None: no connection.
    pub asked: String,
    pub towns: Option<Vec<Town>>,
    pub searching: bool,
    pub options: Option<WinId>,
    open: HashMap<u32, Open>,
    news: Arc<Mutex<Vec<News>>>,
    sampler: Option<Sender<()>>,
    ask_weather: i64,
    fetching: bool,
    folder_seen: String,
    pub still: bool,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Kept {
    at: i64,
    town: Town,
    json: String,
}

pub fn folder() -> PathBuf {
    store::dir().join("widgets")
}
/// Everything that may be in the folder, as one line, to notice changes.
fn listing() -> String {
    let mut v: Vec<String> = std::fs::read_dir(folder()).into_iter().flatten().flatten().filter_map(|f| f.metadata().ok().map(|m| format!("{:?}{:?}{}", f.file_name(), m.modified().ok(), m.len()))).collect();
    v.sort();
    v.concat()
}
fn read(p: &Path) -> Result<Rc<Style>, String> {
    let m = std::fs::metadata(p).map_err(|_| "It cannot be opened.")?;
    if m.len() > engine::MOST {
        return Err("It is too large to be a widget.".into());
    }
    engine::parse(&String::from_utf8_lossy(&std::fs::read(p).map_err(|_| "It cannot be opened.")?)).map(Rc::new)
}
/// Stands in for a widget whose file is gone or broken.
fn stand_in() -> Rc<Style> {
    let text = |t: &str, y: f32, size: f32, color: &str| Layer { kind: "text".into(), text: t.into(), x: 132.0, y, size, color: color.into(), ..Default::default() };
    Rc::new(Style { name: "?".into(), width: 264.0, height: 92.0, glass: true, layer: vec![text("This widget cannot be shown", 36.0, 14.0, "text"), text("Its file is missing or has a mistake", 58.0, 12.5, "dim")] })
}

impl State {
    pub fn start(&mut self, cx: &Cx) {
        self.cfg = store::load::<Config>("widgets").sane();
        self.scan();
        self.data.town = self.cfg.town.clone();
        if let Some(k) = std::fs::read(store::dir().join("weather.json")).ok().and_then(|b| serde_json::from_slice::<Kept>(&b).ok()) {
            if Some(&k.town) == self.cfg.town.as_ref() {
                self.data.report = feeds::weather(&k.json).map(|weather| Report { weather, at: k.at });
                self.ask_weather = k.at + FRESH;
            }
        }
        self.sync(cx);
    }
    /// The clock and the regional settings, as they are now.
    pub fn refresh(&mut self, cx: &Cx) {
        let l = cx.look();
        (self.data.h24, self.data.week) = (l.h24, l.week);
        if !self.still {
            (self.data.now, self.data.utc) = (util::local_now(), util::now());
            self.data.fahrenheit = self.cfg.fahrenheit.unwrap_or_else(os::fahrenheit);
        }
    }

    // ---- files ----------------------------------------------------------------------------

    pub fn scan(&mut self) {
        self.styles = engine::BUILT_IN.iter().map(|(k, t, clock)| Entry { key: k.to_string(), style: engine::parse(t).map(Rc::new), clock: *clock, own: false }).collect();
        if self.still {
            return;
        }
        self.folder_seen = listing();
        let mut own: Vec<_> = std::fs::read_dir(folder()).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("toml"))).collect();
        own.sort();
        for p in own.into_iter().take(100) {
            let Some(key) = p.file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
            // The names of the built-in kinds are taken.
            let key = if KINDS.iter().any(|k| k.0 == key) { format!("{key} (file)") } else { key };
            let e = Entry { style: read(&p), clock: self.styles.iter().any(|s| s.key == key && s.clock), key, own: true };
            self.styles.retain(|s| s.key != e.key);
            self.styles.push(e);
        }
        self.pics.clear();
    }
    /// The folder has changed since it was read.
    pub fn look_again(&mut self, cx: &Cx) {
        if !self.still && listing() != self.folder_seen {
            self.scan();
            self.sync(cx);
            cx.repaint_all();
        }
    }
    /// Copy dropped files into the folder.
    pub fn take_in(&mut self, cx: &Cx, files: &[String]) {
        self.trouble.clear();
        if self.still {
            return;
        }
        let ext = |f: &str| Path::new(f).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let any = files.iter().any(|f| ext(f) == "toml");
        let _ = std::fs::create_dir_all(folder());
        for f in files {
            let Some(name) = Path::new(f).file_name() else { continue };
            let shown = name.to_string_lossy();
            let to = folder().join(name);
            match ext(f).as_str() {
                "toml" => {
                    if let Err(e) = read(Path::new(f)) {
                        self.trouble = format!("{shown} was not added. {e}");
                        continue;
                    }
                }
                "png" | "jpg" | "jpeg" | "bmp" | "webp" | "gif" if any => {}
                _ => {
                    self.trouble = format!("{shown} is not a widget.");
                    continue;
                }
            }
            if Path::new(f) != to && std::fs::copy(f, &to).is_err() {
                self.trouble = format!("{shown} could not be copied.");
            }
        }
        self.scan();
        self.sync(cx);
        cx.repaint_all();
    }
    pub fn style(&self, key: &str) -> Option<Rc<Style>> {
        self.styles.iter().find(|s| s.key == key).and_then(|s| s.style.as_ref().ok().cloned())
    }
    /// The file that draws an item; None for the built-in kinds.
    pub fn style_of(&self, i: &Item) -> Option<Rc<Style>> {
        if KINDS.iter().any(|k| k.0 == i.kind) {
            return if i.kind == "clock" && !i.style.is_empty() { self.style(&i.style) } else { None };
        }
        Some(self.style(&i.kind).unwrap_or_else(stand_in))
    }
    /// Load the pictures a style shows, unless that is done.
    pub fn pictures(&mut self, cx: &Cx, s: &Style) {
        for (_, shape) in s.shapes(&self.data) {
            let Shape::Image { file, .. } = shape else { continue };
            if self.still || self.pics.contains_key(&file) || self.pics.len() > 60 {
                continue;
            }
            self.pics.insert(file.clone(), None);
            let (path, news, wake) = (folder().join(&file), self.news.clone(), cx.waker("widgets"));
            thread("widget picture", move || {
                let small = std::fs::metadata(&path).is_ok_and(|m| m.len() < 20 << 20);
                let p = small.then(|| lh_os::image::load(&path.to_string_lossy(), 1024).ok()).flatten();
                news.lock().unwrap().push(News::Picture(file, p));
                wake.wake();
            });
        }
    }

    // ---- items ----------------------------------------------------------------------------

    pub fn item(&self, id: u32) -> Option<&Item> {
        self.cfg.item.iter().find(|i| i.id == id)
    }
    pub fn item_mut(&mut self, id: u32) -> Option<&mut Item> {
        self.cfg.item.iter_mut().find(|i| i.id == id)
    }
    /// A new widget as it is to begin with.
    pub fn fresh(&self, kind: &str) -> Item {
        let mut i = Item { kind: kind.into(), ..Default::default() };
        if let Some(s) = self.style_of(&i) {
            i.glass = s.glass;
        }
        if kind == "countdown" {
            let y = Date::of(self.data.now).y + 1;
            (i.label, i.date) = (format!("New Year {y}"), Date::new(y, 1, 1).key());
        }
        i
    }
    fn screen_of<'a>(&self, i: &Item, all: &'a [Screen]) -> &'a Screen {
        all.iter().find(|s| s.name == i.screen).unwrap_or(&all[0])
    }
    fn rect_of(&self, i: &Item, all: &[Screen]) -> Px {
        let s = self.screen_of(i, all);
        let ((w, h), _) = draw::size(i, self.style_of(i).as_deref());
        let (w, h) = ((w * s.scale).round() as i32, (h * s.scale).round() as i32);
        let (x, y) = layout::place(&s.work, w, h, (i.x, i.y));
        Px::new(x, y, w, h)
    }
    fn others(&self, id: u32, screen: &str, all: &[Screen]) -> Vec<Px> {
        self.cfg.item.iter().filter(|o| o.id != id && self.screen_of(o, all).name == screen).map(|o| self.rect_of(o, all)).collect()
    }
    pub fn add(&mut self, cx: &Cx, kind: &str) -> Option<u32> {
        if self.still || self.cfg.item.len() >= 60 {
            return None;
        }
        let all = os::screens();
        let mut i = self.fresh(kind);
        i.id = self.cfg.free_id();
        i.screen = all[0].name.clone();
        let r = self.rect_of(&i, &all);
        let (x, y) = layout::free_spot(&all[0].work, r.w, r.h, &self.others(i.id, &i.screen, &all), all[0].scale);
        (i.x, i.y) = layout::fraction(&all[0].work, &Px { x, y, ..r });
        let id = i.id;
        self.cfg.item.push(i);
        self.cfg.hidden = false;
        self.changed(cx);
        Some(id)
    }
    pub fn remove(&mut self, cx: &Cx, id: u32) {
        self.cfg.item.retain(|i| i.id != id);
        self.changed(cx);
    }
    /// The user let go of a widget here.
    pub fn moved(&mut self, cx: &Cx, id: u32, x: i32, y: i32) {
        let all = os::screens();
        let Some(i) = self.item(id) else { return };
        let ((w, h), _) = draw::size(i, self.style_of(i).as_deref());
        let on = |s: &&Screen| s.work.holds(x + (w * s.scale) as i32 / 2, y + (h * s.scale) as i32 / 2);
        let s = all.iter().find(on).unwrap_or(self.screen_of(i, &all));
        let r = Px::new(x, y, (w * s.scale).round() as i32, (h * s.scale).round() as i32);
        let (x, y) = layout::snap(&s.work, &r, &self.others(id, &s.name, &all), s.scale);
        let f = layout::fraction(&s.work, &Px { x, y, ..r });
        let name = s.name.clone();
        if let Some(i) = self.item_mut(id) {
            (i.x, i.y, i.screen) = (f.0, f.1, name);
        }
        if let Some(o) = self.open.get(&id) {
            cx.place(o.win, Some((x, y)), None);
        }
        self.save();
    }
    /// Another size or style: keep the corner where it was.
    pub fn alter(&mut self, cx: &Cx, id: u32, f: impl FnOnce(&mut Item)) {
        let all = os::screens();
        let Some(i) = self.item(id).cloned() else { return };
        let old = self.rect_of(&i, &all);
        let work = self.screen_of(&i, &all).work;
        if let Some(i) = self.item_mut(id) {
            f(i);
        }
        let new = self.item(id).map(|i| self.rect_of(i, &all)).unwrap_or(old);
        if (new.w, new.h) != (old.w, old.h) {
            // What sits at the right or lower edge grows away from it.
            let keep = |at: i32, len: i32, to: i32, from: i32, size: i32| if at + len / 2 > from + size * 2 / 3 { at + len - to } else { at };
            let r = Px { x: keep(old.x, old.w, new.w, work.x, work.w), y: keep(old.y, old.h, new.h, work.y, work.h), ..new };
            let f = layout::fraction(&work, &r);
            if let Some(i) = self.item_mut(id) {
                (i.x, i.y) = f;
            }
        }
        self.changed(cx);
    }
    pub fn save(&self) {
        if !self.still {
            store::save("widgets", &self.cfg);
        }
    }
    pub fn changed(&mut self, cx: &Cx) {
        self.save();
        self.sync(cx);
        cx.repaint_all();
    }

    // ---- windows --------------------------------------------------------------------------

    /// Bring the windows in line with the settings.
    pub fn sync(&mut self, cx: &Cx) {
        if self.still {
            return;
        }
        // Explorer takes the windows with it when it ends.
        let dead: Vec<u32> = self.open.iter().filter(|(_, o)| cx.handle(o.win).is_some_and(|h| !os::alive(h))).map(|o| *o.0).collect();
        for id in dead {
            if let Some(o) = self.open.remove(&id) {
                cx.close(o.win);
            }
        }
        let all = os::screens();
        let items = if self.cfg.hidden { vec![] } else { self.cfg.item.clone() };
        let gone: Vec<u32> = self.open.iter().filter(|(id, o)| !items.iter().any(|i| i.id == **id && i.glass == o.glass)).map(|o| *o.0).collect();
        for id in gone {
            if let Some(o) = self.open.remove(&id) {
                cx.close(o.win);
            }
        }
        for i in &items {
            let r = self.rect_of(i, &all);
            let (size, _) = draw::size(i, self.style_of(i).as_deref());
            match self.open.get_mut(&i.id) {
                Some(o) => {
                    cx.place(o.win, Some((r.x, r.y)), (o.size != size).then_some(size));
                    o.size = size;
                }
                None => {
                    let mut spec = Spec::new(Kind::Desktop, "Lighthouse widget", size.0, size.1).at(Place::At(r.x, r.y));
                    if !i.glass {
                        spec = spec.clear();
                    }
                    let Some(me) = crate::shared() else { return };
                    let win = cx.open(spec, Box::new(Desk { id: i.id, st: me, front: false, line: None }));
                    self.open.insert(i.id, Open { win, glass: i.glass, size });
                }
            }
        }
        self.tune(cx);
    }
    /// The window of an item was closed, though not by us.
    pub fn lost(&mut self, cx: &Cx, id: u32, win: Option<WinId>) {
        if self.open.get(&id).is_some_and(|o| win.is_none_or(|w| w == o.win) && cx.handle(o.win).is_none()) {
            self.open.remove(&id);
        }
    }
    /// What anyone who is looking wants to know.
    fn needs(&self) -> Needs {
        let mut n = Needs::default();
        for i in self.cfg.item.iter().filter(|i| self.open.contains_key(&i.id)) {
            n |= draw::needs(i, self.style_of(i).as_deref());
        }
        if self.shown {
            n.load = true;
            n.weather |= self.cfg.town.is_some();
        }
        n
    }
    /// Run only the timers that somebody needs.
    pub fn tune(&mut self, cx: &Cx) {
        if self.still {
            return;
        }
        let n = self.needs();
        cx.timer("widgets", LOAD, n.load.then_some(Duration::from_secs(2)));
        let weather = n.weather && self.cfg.town.is_some();
        cx.timer("widgets", WEATHER, weather.then_some(Duration::from_secs(60)));
        if n.load && self.data.load.is_none() {
            self.sample(cx);
        }
        if !n.load {
            // Old numbers would be wrong when they are wanted again.
            self.data.load = None;
            self.data.cpu.clear();
            self.sampler = None;
        }
        if weather {
            self.fetch(cx);
        }
    }
    pub fn sample(&mut self, cx: &Cx) {
        let (news, wake) = (self.news.clone(), cx.waker("widgets"));
        let to = self.sampler.get_or_insert_with(|| {
            let (tx, rx) = channel::<()>();
            thread("widget load", move || {
                let mut s = lh_os::stats::Sampler::default();
                // The processor is measured between two looks.
                os::load(&mut s);
                std::thread::sleep(Duration::from_millis(250));
                while rx.recv().is_ok() {
                    news.lock().unwrap().push(News::Load(os::load(&mut s)));
                    wake.wake();
                }
            });
            tx
        });
        let _ = to.send(());
    }
    pub fn fetch(&mut self, cx: &Cx) {
        let Some(town) = self.cfg.town.clone().filter(|_| !self.fetching && !self.still && util::now() >= self.ask_weather) else { return };
        self.fetching = true;
        let (news, wake) = (self.news.clone(), cx.waker("widgets"));
        thread("weather", move || {
            let url = format!(
                "https://api.open-meteo.com/v1/forecast?latitude={:.3}&longitude={:.3}&current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code,is_day&hourly=temperature_2m,weather_code,precipitation_probability,is_day&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=6",
                town.lat, town.lon
            );
            news.lock().unwrap().push(News::Weather(lh_os::web::get(&url).ok(), town));
            wake.wake();
        });
    }
    pub fn set_town(&mut self, cx: &Cx, t: Town) {
        self.cfg.town = Some(t.clone());
        self.data.town = Some(t);
        self.data.report = None;
        self.ask_weather = 0;
        self.changed(cx);
    }
    pub fn search(&mut self, cx: &Cx, q: &str) {
        if self.still || self.asked == q {
            return;
        }
        (self.asked, self.searching) = (q.into(), true);
        let (news, wake, q) = (self.news.clone(), cx.waker("widgets"), q.to_string());
        thread("places", move || {
            let url = format!("https://geocoding-api.open-meteo.com/v1/search?count=6&language=en&name={}", smooth_core::search::encode(&q));
            let r = lh_os::web::get(&url).ok().map(|j| feeds::towns(&j));
            news.lock().unwrap().push(News::Towns(q, r));
            wake.wake();
        });
    }
    /// The wallpaper, for the previews to lie on.
    pub fn fetch_wall(&mut self, cx: &Cx) {
        if self.still {
            return;
        }
        let (news, wake) = (self.news.clone(), cx.waker("widgets"));
        thread("widget wallpaper", move || {
            let m = util::monitors();
            let Some(m) = m.first() else { return };
            let mut p = lh_os::wallpaper::pixels(&lh_os::wallpaper::current(m.x + 1, m.y + 1), 480, 300);
            p.blur(3);
            news.lock().unwrap().push(News::Wall(p));
            wake.wake();
        });
    }
    /// A thread has news.
    pub fn hear(&mut self, cx: &Cx) {
        let all = std::mem::take(&mut *self.news.lock().unwrap());
        for n in all {
            match n {
                News::Load(l) => self.heard_load(cx, l),
                News::Weather(json, town) => {
                    self.fetching = false;
                    if Some(&town) != self.cfg.town.as_ref() {
                        // Another place was chosen meanwhile.
                        self.fetch(cx);
                        continue;
                    }
                    let now = util::now();
                    let w = json.as_deref().and_then(feeds::weather);
                    self.ask_weather = now + if w.is_some() { FRESH } else { RETRY };
                    if let (Some(weather), Some(json)) = (w, json) {
                        self.data.report = Some(Report { weather, at: now });
                        if let Ok(b) = serde_json::to_vec(&Kept { at: now, town, json }) {
                            store::write(&store::dir().join("weather.json"), &b);
                        }
                    }
                    self.repaint(cx, |n| n.weather);
                }
                News::Towns(q, r) => {
                    if q == self.asked {
                        self.searching = false;
                        self.towns = r;
                        if self.towns.is_none() {
                            self.asked.clear();
                        }
                        self.options.inspect(|w| cx.repaint(*w));
                    }
                }
                News::Picture(name, p) => {
                    self.pics.insert(name, p.map(|p| Bitmap::new(p.w, p.h, p.bgra)));
                    cx.repaint_all();
                }
                News::Wall(p) => {
                    self.wall = Some(Bitmap::new(p.w, p.h, p.bgra));
                    self.page.inspect(|w| cx.repaint(*w));
                }
            }
        }
    }
    fn heard_load(&mut self, cx: &Cx, l: Load) {
        let round = |l: &Load| [l.cpu, l.memory, l.disk, l.battery.unwrap_or(-1.0)].map(|v| (v * 100.0).round() as i32);
        let same = self.data.load.is_some_and(|o| round(&o) == round(&l) && o.charging == l.charging);
        self.data.load = Some(l);
        if self.data.cpu.is_empty() {
            self.data.cpu = vec![l.cpu; 2];
        }
        self.data.cpu.push(l.cpu);
        let n = self.data.cpu.len();
        self.data.cpu.drain(..n.saturating_sub(60));
        // A quiet processor draws a flat line, which need not be drawn again.
        let flat = self.data.cpu.iter().all(|c| (c - l.cpu).abs() < 0.005);
        if !(same && flat) {
            self.repaint(cx, |n| n.load);
        }
    }
    fn repaint(&self, cx: &Cx, who: impl Fn(&Needs) -> bool) {
        for i in &self.cfg.item {
            if let Some(o) = self.open.get(&i.id).filter(|_| who(&draw::needs(i, self.style_of(i).as_deref()))) {
                cx.repaint(o.win);
            }
        }
        self.page.filter(|_| self.shown).inspect(|w| cx.repaint(*w));
    }
}
