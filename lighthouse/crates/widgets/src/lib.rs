//! Small things on the desktop.
#![cfg(windows)]
mod data;
mod draw;
mod engine;
mod layout;
mod list;
mod options;
mod os;
mod page;
mod state;

use data::{Data, Item, Load, Report};
use lh_kit::{icons, keys, rect, Bitmap, Color, Cx, Module, Rect, Ui, View};
use smooth_core::date::Date;
use smooth_core::feeds::{Sky, Town, Weather};
use state::Shared;
use std::cell::RefCell;
use std::time::Duration;

thread_local! {
    static STATE: RefCell<Option<Shared>> = const { RefCell::new(None) };
}
/// The state, for windows that are opened from within it.
fn shared() -> Option<Shared> {
    STATE.with(|s| s.borrow().clone())
}

pub struct Widgets {
    st: Shared,
}
impl Default for Widgets {
    fn default() -> Self {
        let st = Shared::default();
        STATE.with(|s| *s.borrow_mut() = Some(st.clone()));
        Widgets { st }
    }
}

impl Module for Widgets {
    fn id(&self) -> &'static str {
        "widgets"
    }
    fn title(&self) -> &'static str {
        "Widgets"
    }
    fn icon(&self) -> char {
        icons::TILES
    }
    fn start(&mut self, cx: &Cx) {
        self.st.borrow_mut().start(cx);
    }
    fn page(&mut self, ui: &mut Ui) {
        page::page(&self.st, ui);
    }
    fn shown(&mut self, cx: &Cx, on: bool) {
        let mut s = self.st.borrow_mut();
        s.shown = on;
        if on {
            s.trouble.clear();
            s.look_again(cx);
            s.fetch_wall(cx);
        } else {
            s.wall = None;
            s.page = None;
        }
        s.tune(cx);
    }
    fn wake(&mut self, cx: &Cx) {
        self.st.borrow_mut().hear(cx);
    }
    fn timer(&mut self, cx: &Cx, key: u8) {
        let mut s = self.st.borrow_mut();
        match key {
            state::LOAD => {
                if s.shown {
                    s.look_again(cx);
                }
                if !os::unseen() {
                    s.sample(cx);
                }
            }
            state::WEATHER => s.fetch(cx),
            state::SAVE => {
                cx.timer("widgets", state::SAVE, None);
                s.save();
            }
            _ => {}
        }
    }
    fn command(&mut self, cx: &Cx, args: &[String]) {
        let mut s = self.st.borrow_mut();
        match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["add", kind] if draw::KINDS.iter().any(|k| k.0 == kind) || s.style(kind).is_some() => {
                s.add(cx, kind);
            }
            ["show"] => {
                s.cfg.hidden = false;
                s.changed(cx);
            }
            ["hide"] => {
                s.cfg.hidden = true;
                s.changed(cx);
            }
            _ => {}
        }
    }
    fn menu_items(&self) -> Vec<String> {
        let s = self.st.borrow();
        if s.cfg.item.is_empty() {
            return vec![];
        }
        vec![if s.cfg.hidden { "Show widgets" } else { "Hide widgets" }.into()]
    }
    fn menu(&mut self, cx: &Cx, _: usize) {
        let mut s = self.st.borrow_mut();
        s.cfg.hidden = !s.cfg.hidden;
        s.changed(cx);
    }
    fn desktop_changed(&mut self, cx: &Cx) {
        let mut s = self.st.borrow_mut();
        s.sync(cx);
        if s.shown {
            s.fetch_wall(cx);
        }
    }
    fn stop(&mut self, _: &Cx) {
        self.st.borrow().save();
    }
    fn demo(&mut self) {
        let mut s = self.st.borrow_mut();
        s.still = true;
        s.scan();
        let day = Date::new(2026, 12, 25);
        let hours = [(9, 3.0, Sky::Partly), (10, 4.0, Sky::Partly), (11, 5.0, Sky::Clear), (12, 6.0, Sky::Clear), (13, 6.0, Sky::Cloudy), (14, 5.0, Sky::Rain), (15, 4.0, Sky::Storm), (16, 3.0, Sky::Clear), (17, 2.0, Sky::Snow)];
        let days = [(1.0, 6.0, Sky::Partly), (-1.0, 4.0, Sky::Rain), (-3.0, 1.0, Sky::Snow), (-4.0, 0.0, Sky::Fog), (0.0, 5.0, Sky::Storm)];
        let town = Town { name: "Kraków".into(), region: "Poland".into(), lat: 50.06, lon: 19.94 };
        s.cfg.town = Some(town.clone());
        s.data = Data {
            now: day.at(9 * 60 + 41) + 24,
            utc: 1_000_000,
            load: Some(Load { cpu: 0.23, memory: 0.58, memory_used: (9.3 * 1073741824.0) as u64, memory_total: 16 << 30, disk: 0.71, disk_free: 276 << 30, battery: Some(0.84), charging: true }),
            cpu: (0..60).map(|i| 0.22 + 0.12 * (i as f32 * 0.45).sin() + 0.1 * (i as f32 * 0.17).cos() + if i % 17 == 9 { 0.25 } else { 0.0 }).collect(),
            town: Some(town),
            report: Some(Report {
                at: 999_000,
                weather: Weather {
                    temp: 3.4,
                    feels: 1.0,
                    wind: 12.0,
                    humidity: 71.0,
                    sky: Sky::Partly,
                    day: true,
                    hours: hours.iter().map(|h| (h.0, h.1, h.2, 20.0, h.0 < 16)).collect(),
                    days: days.iter().enumerate().map(|(i, d)| (day.add(i as i64), d.0, d.1, d.2)).collect(),
                },
            }),
            ..Default::default()
        };
        for kind in ["clock", "weather"] {
            let mut i = s.fresh(kind);
            i.id = s.cfg.free_id();
            s.cfg.item.push(i);
        }
    }
    fn shots(&mut self) -> Vec<(String, (f32, f32), Box<dyn View>)> {
        let mut out: Vec<(String, (f32, f32), Box<dyn View>)> = vec![];
        let mut s = self.st.borrow_mut();
        let note = "Shopping\nbread, olive oil, two lemons\n\nCall the garage about the winter tyres before Friday, and ask whether they still keep the old ones.";
        let mut todo = data::example();
        todo.push(data::Todo { text: "Ask the garage whether they still keep the old winter tyres".into(), done: false });
        todo.push(data::Todo { text: "Water the plants".into(), done: true });
        let mut kinds: Vec<String> = draw::KINDS.iter().map(|k| k.0.to_string()).collect();
        kinds.extend(s.styles.iter().map(|e| e.key.clone()));
        for kind in kinds {
            let sizes = if draw::KINDS.iter().any(|k| k.0 == kind) { 0..3 } else { 1..2 };
            for n in sizes {
                let i = Item { id: s.cfg.free_id(), size: n, glass: true, text: note.into(), todo: if kind == "todo" { todo.clone() } else { vec![] }, seconds: n == 2, ..s.fresh(&kind) };
                s.cfg.item.push(i.clone());
                let (size, _) = draw::size(&i, s.style_of(&i).as_deref());
                out.push((format!("{kind}-{}", ["s", "m", "l"][n as usize]), size, Box::new(Desk { id: i.id, st: self.st.clone(), front: false, line: None })));
                if n == 1 && kind == "clock" {
                    out.push(("options-clock".into(), options::size("clock"), Box::new(options::Options::new(i.id, &s, self.st.clone()))));
                }
                if n == 1 && kind == "weather" {
                    out.push(("options-weather".into(), options::size("weather"), Box::new(options::Options::new(i.id, &s, self.st.clone()))));
                }
                if n == 1 && kind == "countdown" {
                    let mut o = options::Options::new(i.id, &s, self.st.clone());
                    o.month = Date::new(2027, 1, 1);
                    out.push(("options-countdown".into(), options::size("countdown"), Box::new(o)));
                }
            }
        }
        out.push(("desk".into(), (1280.0, 760.0), Box::new(Board { st: self.st.clone() })));
        out
    }
}

/// One widget on the desktop.
pub struct Desk {
    pub id: u32,
    pub st: Shared,
    /// Whether it had the keyboard when it was last drawn.
    pub front: bool,
    /// The line of a checklist that is being written.
    pub line: Option<usize>,
}
impl View for Desk {
    fn ui(&mut self, ui: &mut Ui) {
        let cx = ui.cx.clone();
        let a = ui.area();
        let (item, style) = {
            let mut s = self.st.borrow_mut();
            s.refresh(&cx);
            let Some(i) = s.item(self.id).cloned() else { return };
            let style = s.style_of(&i);
            if let Some(y) = &style {
                s.pictures(&cx, y);
            }
            (i, style)
        };
        if !item.glass {
            // Hardly there, but enough to be held by.
            ui.p.fill(a, 0.0, Color::BLACK.alpha(0.012));
        }
        if item.kind == "notes" {
            self.note(ui, &item);
        } else if item.kind == "todo" {
            self.todo(ui, &item);
        } else {
            let s = self.st.borrow();
            draw::widget(ui, &item, style.as_deref(), &s.data, &s.pics);
        }
        if !item.locked {
            ui.caption(a);
        }
        if item.kind == "weather" && self.st.borrow().cfg.town.is_none() && ui.click("choose", a.inset(a.w * 0.15, a.h * 0.2)).clicked {
            options::open(&self.st, &cx, self.id);
        }
        if ui.input.right {
            ui.input.right = false;
            self.menu(&cx, &item);
        }
        let n = draw::needs(&item, style.as_deref());
        if !cx.still() {
            if let Some(t) = next(n, &item.kind) {
                ui.again(t);
            }
        }
    }
    fn moved(&mut self, cx: &Cx, x: i32, y: i32) {
        self.st.borrow_mut().moved(cx, self.id, x, y);
    }
    fn closed(&mut self, cx: &Cx) {
        if let Ok(mut s) = self.st.try_borrow_mut() {
            s.lost(cx, self.id, cx.this());
        }
    }
}

/// When a widget has to be drawn again by itself.
fn next(n: data::Needs, kind: &str) -> Option<Duration> {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    // A little late rather than a little early, when the old time would still hold.
    let to = |every: u64| Duration::from_millis(every - ms % every + 15);
    if n.seconds {
        return Some(if os::unseen() { Duration::from_secs(4) } else { to(1000) });
    }
    if n.minutes {
        return Some(to(60_000));
    }
    match kind {
        // A new day, in whatever time zone; and how old the weather is.
        "calendar" | "countdown" | "weather" => Some(to(15 * 60_000)),
        _ => None,
    }
}

impl Desk {
    fn note(&mut self, ui: &mut Ui, item: &Item) {
        let old = ui.pal;
        if !item.glass {
            ui.pal = draw::clear(old);
        }
        let cx = ui.cx.clone();
        // The keyboard goes with the window.
        let front = cx.this().and_then(|w| cx.handle(w)).is_some_and(os::in_front);
        if ui.has_focus() && self.front && !front {
            ui.blur();
        }
        // It may take a moment to come after the click.
        self.front = front;
        if ui.has_focus() && ui.key(keys::VK_ESCAPE) {
            ui.blur();
        }
        draw::note_head(ui);
        let mut text = item.text.clone();
        let r: Rect = draw::note_body(ui.area());
        if ui.text_area("note", r, &mut text, "Write something", draw::NOTE).changed {
            if let Some(i) = self.st.borrow_mut().item_mut(self.id) {
                i.text = text;
            }
            // Saved once the typing pauses.
            if !cx.still() {
                cx.timer("widgets", state::SAVE, Some(Duration::from_millis(700)));
            }
        }
        ui.pal = old;
    }
    fn todo(&mut self, ui: &mut Ui, item: &Item) {
        let old = ui.pal;
        if !item.glass {
            ui.pal = draw::clear(old);
        }
        let cx = ui.cx.clone();
        let front = cx.this().and_then(|w| cx.handle(w)).is_some_and(os::in_front);
        if self.front && !front {
            self.line = None;
            ui.blur();
        }
        self.front = front;
        let mut new = item.clone();
        if list::ui(ui, &mut new, &mut self.line) {
            if let Some(i) = self.st.borrow_mut().item_mut(self.id) {
                i.todo = new.todo;
            }
            if !cx.still() {
                cx.timer("widgets", state::SAVE, Some(Duration::from_millis(700)));
            }
        }
        ui.pal = old;
    }
    /// The right-click menu. It waits, so nothing may be borrowed here.
    fn menu(&mut self, cx: &Cx, i: &Item) {
        if cx.still() {
            return;
        }
        let on = |b: bool, s: &str| if b { format!("✓{s}") } else { s.to_string() };
        let mut items: Vec<Option<String>> = ["Small", "Medium", "Large"].iter().enumerate().map(|(n, s)| Some(on(i.size as usize == n, s))).collect();
        items.push(None);
        let options = matches!(i.kind.as_str(), "clock" | "weather" | "countdown") || i.todo.iter().any(|t| t.done);
        if options {
            items.push(Some(match i.kind.as_str() {
                "clock" => "Style…",
                "weather" => "Place…",
                "todo" => "Remove what is ticked",
                _ => "Name and date…",
            }.into()));
        }
        items.extend([Some(on(i.glass, "Glass")), Some(on(i.locked, "Lock position")), None, Some("Remove".into())]);
        let list: Vec<Option<&str>> = items.iter().map(|s| s.as_deref()).collect();
        let Some(mut n) = cx.menu(&list) else { return };
        if n > 3 && !options {
            n += 1;
        }
        let id = self.id;
        match n {
            0..=2 => self.st.borrow_mut().alter(cx, id, |i| i.size = n as u8),
            4 if i.kind == "todo" => {
                self.line = None;
                self.st.borrow_mut().alter(cx, id, |i| i.todo.retain(|t| !t.done));
            }
            4 => options::open(&self.st, cx, id),
            5 => self.st.borrow_mut().alter(cx, id, |i| i.glass = !i.glass),
            6 => self.st.borrow_mut().alter(cx, id, |i| i.locked = !i.locked),
            8 => {
                // A note is gone for good, so it takes a second word.
                if (i.kind == "notes" && !i.text.trim().is_empty() || !i.todo.is_empty()) && cx.menu(&[Some("Delete it and what is in it"), Some("Keep it")]) != Some(0) {
                    return;
                }
                self.st.borrow_mut().remove(cx, id);
            }
            _ => {}
        }
    }
}

/// All of them together over a wallpaper: only for pictures.
struct Board {
    st: Shared,
}
impl View for Board {
    fn ui(&mut self, ui: &mut Ui) {
        let s = self.st.borrow();
        let a = ui.area();
        let c = |h| lh_kit::rgb(h);
        ui.p.fill_gradient(a, 0.0, &[(0.0, c(0x1d2f55)), (0.6, c(0x7a4f73)), (1.0, c(0xd58a5c))], false);
        let put = |ui: &mut Ui, x: f32, y: f32, i: Item| {
            let ((w, h), _) = draw::size(&i, s.style_of(&i).as_deref());
            page::pane(ui, rect(x, y, w, h), 1.0, &i, &s);
        };
        let with = |k: &str, size: u8| Item { size, ..s.fresh(k) };
        put(ui, 40.0, 40.0, with("horizon", 1));
        put(ui, 40.0, 240.0, with("weather", 2));
        put(ui, 40.0, 600.0, with("system", 1));
        put(ui, 388.0, 240.0, with("calendar", 1));
        put(ui, 388.0, 536.0, Item { text: "Shopping\nbread, olive oil, two lemons\n\nCall the garage about the winter tyres before Friday.".into(), ..with("notes", 0) });
        put(ui, 672.0, 240.0, with("clock", 1));
        put(ui, 672.0, 384.0, with("countdown", 0));
        put(ui, 848.0, 384.0, with("system", 0));
        put(ui, 672.0, 560.0, with("countdown", 1));
        put(ui, 1030.0, 40.0, with("orbit", 1));
        put(ui, 1030.0, 272.0, with("leaf", 1));
        put(ui, 1040.0, 480.0, with("dial", 0));
        put(ui, 560.0, 40.0, with("year", 1));
    }
}

/// Something to lay previews on while the wallpaper is not known.
fn backdrop(ui: &mut Ui, r: Rect, wall: Option<&Bitmap>) {
    match wall {
        Some(b) => ui.p.image(b, r, 9.0, 1.0),
        None => {
            let (h, ..) = ui.pal.accent.hsl();
            ui.p.fill_gradient(r, 9.0, &[(0.0, Color::from_hsl((h + 325.0) % 360.0, 0.34, 0.24)), (1.0, Color::from_hsl(h, 0.4, 0.5))], false);
        }
    }
}
