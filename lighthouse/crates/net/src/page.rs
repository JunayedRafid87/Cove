//! What the user sees.
use crate::logic::{self, port, round_up, size, speed, Range, SERVICES, SYSTEM};
use crate::work::{self, lock, Common, Exact, Live, Msg, Shared, SPAN};
use lh_kit::{icons, rect, rgb, store, Bitmap, Color, Rect, Ui, View, Waker};
use serde::{Deserialize, Serialize};
use smooth_core::date::{clock, minutes, Date};
use smooth_core::i18n::{month, weekday, weekday_short};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Tell when a program uses the internet for the first time.
    pub tell: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Place {
    #[default]
    List,
    App(String),
    New,
    Blocked,
}
/// The way to the thread that measures; not there while pictures are made.
pub struct Link {
    pub tx: Sender<Msg>,
    pub waker: Waker,
}
pub struct Page {
    pub common: Common,
    pub link: Option<Link>,
    pub options: Options,
    pub place: Place,
    range: usize,
    icons: HashMap<String, Option<Rc<Bitmap>>>,
    /// The list stays in this order for a few seconds, so that it can be read.
    order: Vec<String>,
    sorted: Option<Instant>,
    counting: Option<Arc<AtomicBool>>,
}

const RANGES: [&str; 4] = ["Live", "Today", "7 days", "30 days"];
const ROW: f32 = 46.0;
const COL: f32 = 92.0;

/// One value of a chart and what to say when the pointer is on it.
struct Shown {
    down: String,
    up: String,
    when: String,
}

impl Page {
    fn ask_to_count(&mut self) -> Option<(Arc<AtomicBool>, lh_kit::Waker)> {
        let w = self.link.as_ref()?.waker;
        let stop = Arc::new(AtomicBool::new(false));
        self.counting = Some(stop.clone());
        Some((stop, w))
    }
    /// The same as a click on "Count exactly". Windows still asks for permission.
    pub fn count(&mut self) {
        if lock(&self.common).exact != Exact::Off {
            return;
        }
        if let Some((stop, w)) = self.ask_to_count() {
            lock(&self.common).exact = Exact::Asking;
            work::count(self.common.clone(), stop, w);
        }
    }
    pub fn new(common: Common) -> Page {
        Page { common, link: None, options: Options::default(), place: Place::List, range: 0, icons: HashMap::new(), order: vec![], sorted: None, counting: None }
    }
    /// Go somewhere else on the page.
    pub fn go(&mut self, to: Place) {
        if let Some(l) = &self.link {
            let _ = l.tx.send(Msg::Open(if let Place::App(k) = &to { Some(k.clone()) } else { None }));
        }
        self.place = to;
    }
    fn range(&self) -> Range {
        [Range::Live, Range::Today, Range::Week, Range::Month][self.range]
    }
    pub fn stop_counting(&mut self) {
        if let Some(s) = self.counting.take() {
            s.store(true, Ordering::Relaxed);
        }
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let common = self.common.clone();
        let mut c = lock(&common);
        let name = match &self.place {
            Place::List => "list",
            Place::App(k) => k,
            Place::New => "new",
            Place::Blocked => "blocked",
        }
        .to_string();
        let t = ui.enter(("place", &name));
        let mut go = None;
        ui.slide(t, 0.0, 8.0, |ui| {
            ui.scoped(&name, |ui| match self.place.clone() {
                Place::List => go = self.list(ui, &mut c),
                Place::App(k) => go = self.app(ui, &mut c, &k),
                Place::New => go = self.fresh(ui, &mut c),
                Place::Blocked => go = self.blocked(ui, &mut c),
            })
        });
        drop(c);
        if let Some(p) = go {
            ui.forget(("place", &name));
            self.go(p);
            ui.redraw();
        }
    }

    // ---- parts ------------------------------------------------------------------------------

    fn name(c: &Shared, key: &str) -> String {
        match c.info.get(key) {
            Some(i) => i.name.clone(),
            None if key == SERVICES || key == SYSTEM => crate::sys::name(key).0,
            None => lh_os::util::file_stem(key),
        }
    }
    fn icon(&mut self, ui: &mut Ui, c: &mut Shared, key: &str, r: Rect) {
        if !self.icons.contains_key(key) {
            if let Some(i) = c.info.get(key) {
                let b = i.icon.as_ref().filter(|p| p.w > 0 && p.h > 0).map(|p| Bitmap::new(p.w, p.h, p.bgra.clone()));
                self.icons.insert(key.into(), b);
            }
        }
        if let Some(Some(b)) = self.icons.get(key) {
            ui.image(r, b, 0.0);
            return;
        }
        let (glyph, col) = match key {
            SERVICES => (Some(icons::SETTINGS), rgb(0x5b8def)),
            SYSTEM => (Some(icons::PC), rgb(0x5b8def)),
            _ => (None, tint(key)),
        };
        let r = r.inset(r.w * 0.04, r.h * 0.04);
        ui.p.fill(r, r.w * 0.26, col.alpha(if ui.pal.dark { 0.30 } else { 0.20 }));
        let col = if ui.pal.dark { col.mix(Color::WHITE, 0.45) } else { col.mix(Color::BLACK, 0.35) };
        match glyph {
            Some(g) => ui.icon(r, g, r.w * 0.5, col),
            None => {
                let n = Self::name(c, key).chars().next().unwrap_or('?').to_uppercase().to_string();
                ui.text_center(r, &n, r.w * 0.5, 600, col);
            }
        }
    }
    /// The colours of the two lines: down is what matters, up stays calm beside it.
    fn colours(ui: &Ui) -> (Color, Color) {
        (ui.pal.accent, ui.pal.solid.mix(ui.pal.text, 0.55).alpha(1.0))
    }
    fn ranges(&mut self, ui: &mut Ui, r: Rect) {
        if ui.segmented("range", rect(r.x, r.y, 320.0f32.min(r.w), r.h), &RANGES, &mut self.range) {
            self.sorted = None;
            ui.scroll_to_top("rows");
        }
    }
    /// The card with the chart of everything, or of one program.
    fn chart(&mut self, ui: &mut Ui, r: Rect, c: &Shared, key: &str) {
        ui.card(r);
        let mut i = r.inset(16.0, 12.0);
        let head = i.cut_top(40.0);
        i.cut_top(4.0);
        let feet = i.cut_bottom(16.0);
        let plot = i.inset(0.0, 2.0);
        ui.separator(plot.x, plot.bottom(), plot.w);
        let live = if key == logic::ALL { Some(&c.total) } else { c.apps.get(key) };
        let s = match self.range() {
            Range::Live => line(ui, plot, feet, live, c.at),
            range => bars(ui, plot, feet, range, c.hour, &c.hist.series(key, range, c.hour)),
        };
        let (down, up) = Self::colours(ui);
        let mut x = head.x;
        for (what, v, col) in [("Down", &s.down, down), ("Up", &s.up, up)] {
            ui.p.circle(x + 4.0, head.y + 8.0, 4.0, col);
            ui.dim(rect(x + 14.0, head.y, 80.0, 16.0), what);
            ui.text(rect(x, head.y + 16.0, 130.0, 26.0), v, 19.0, 600, ui.pal.text);
            x += 132.0;
        }
        ui.text_right(rect(head.right() - 260.0, head.y, 260.0, 16.0), &s.when, 12.5, 400, ui.pal.dim);
    }
    /// One quiet line below the chart: how sure the numbers are, or what went wrong.
    fn note(&mut self, ui: &mut Ui, r: Rect, c: &mut Shared) {
        if !c.trouble.is_empty() {
            ui.icon(rect(r.x, r.y, 18.0, r.h), icons::WARNING, 13.0, ui.pal.warn);
            ui.dim(rect(r.x + 26.0, r.y, r.w - 60.0, r.h), &c.trouble);
            if ui.icon_button("ok", rect(r.right() - 28.0, r.y, 28.0, r.h), icons::CLOSE, "") {
                c.trouble.clear();
            }
            return;
        }
        let (text, button) = match c.exact {
            Exact::Off => ("The total is measured. Amounts per program are estimates.", "Count exactly"),
            Exact::Asking => ("Waiting for Windows to allow exact counting…", ""),
            Exact::On => ("Every program is counted exactly while Lighthouse runs.", "Stop"),
        };
        let w = if button.is_empty() { 0.0 } else { ui.button_width(button) };
        ui.dim(rect(r.x, r.y, r.w - w - 12.0, r.h), text);
        let b = rect(r.right() - w, r.y, w, r.h);
        if !button.is_empty() && ui.button("exact", b, button) {
            if c.exact == Exact::On {
                self.stop_counting();
            } else if let Some((stop, w)) = self.ask_to_count() {
                c.exact = Exact::Asking;
                work::count(self.common.clone(), stop, w);
            }
        }
        if c.exact == Exact::Off {
            ui.tip(b, "Windows asks for permission first: only administrators may see this");
        }
    }
    /// A line with a way back, for the places behind the list.
    fn back(&mut self, ui: &mut Ui, r: Rect, title: &str) -> bool {
        let b = ui.icon_button("back", rect(r.x - 6.0, r.cy() - 16.0, 32.0, 32.0), icons::BACK, "Back");
        ui.text(rect(r.x + 36.0, r.y, r.w - 36.0, r.h), title, 16.0, 600, ui.pal.text);
        b || ui.key(lh_kit::keys::VK_ESCAPE) || ui.key(lh_kit::keys::VK_BROWSER_BACK)
    }

    // ---- places -----------------------------------------------------------------------------

    fn list(&mut self, ui: &mut Ui, c: &mut Shared) -> Option<Place> {
        let mut a = ui.area();
        let mut go = None;
        let top = a.cut_top(32.0);
        self.ranges(ui, top);
        let mut x = top.right();
        for (id, s, n, to) in [("blocked", "Blocked", c.blocked.len(), Place::Blocked), ("new", "New", c.hist.fresh.len(), Place::New)] {
            let s = if n > 0 { format!("{s} · {n}") } else { s.into() };
            let w = ui.button_width(&s);
            x -= w;
            if ui.button(id, rect(x, top.y, w, top.h), &s) {
                go = Some(to);
            }
            x -= 8.0;
        }
        a.cut_top(12.0);
        let r = a.cut_top((a.h * 0.38).clamp(170.0, 260.0));
        self.chart(ui, r, c, logic::ALL);
        a.cut_top(8.0);
        let r = a.cut_top(30.0);
        self.note(ui, r, c);
        a.cut_top(8.0);

        // What is in the list: name, two columns and a third, and what to say below the name.
        let live = self.range() == Range::Live;
        let today: HashMap<&str, (u64, u64)> = c.hist.sums(Range::Today, c.hour).into_iter().collect();
        let mut rows: HashMap<String, [String; 3]> = HashMap::new();
        let mut order: Vec<String> = vec![];
        if live {
            let mut v: Vec<(&String, &Live)> = c.apps.iter().collect();
            let used = |k: &str| today.get(k).map_or(0, |t| t.0 + t.1);
            v.sort_by(|a, b| b.1.calm.total_cmp(&a.1.calm).then_with(|| used(b.0).cmp(&used(a.0))).then_with(|| b.1.conns.cmp(&a.1.conns)).then_with(|| a.0.cmp(b.0)));
            for (k, l) in v {
                let of = |v: f32| if v < 1.0 { String::new() } else { speed(v) };
                let t = used(k);
                rows.insert(k.clone(), [of(l.now.0), of(l.now.1), if t > 0 { size(t) } else { String::new() }]);
                order.push(k.clone());
            }
        } else {
            for (k, (d, u)) in c.hist.sums(self.range(), c.hour) {
                rows.insert(k.into(), [size(d), size(u), size(d + u)]);
                order.push(k.into());
            }
        }
        let head = a.cut_top(22.0);
        let list = rect(a.x - 8.0, a.y, a.w + 16.0, a.h);
        // Nothing may slip away from under the pointer.
        let reading = ui.pointer(list).is_some();
        if self.sorted.is_none_or(|t| t.elapsed() > Duration::from_secs(4)) && !(reading && self.sorted.is_some()) || !live {
            self.order = order;
            self.sorted = Some(ui.now);
        } else {
            self.order.retain(|k| rows.contains_key(k));
            let known: std::collections::HashSet<String> = self.order.iter().cloned().collect();
            self.order.extend(order.into_iter().filter(|k| !known.contains(k)));
        }
        if self.order.is_empty() {
            let (t, s) = if live { ("Nothing is connected", "Programs appear here as soon as they use the internet.") } else { ("Nothing yet", "What programs use is added up while Lighthouse runs.") };
            ui.empty(a, icons::GLOBE, t, s);
            return go;
        }
        for (i, t) in ["Down", "Up", if live { "Today" } else { "Total" }].iter().enumerate() {
            ui.text_right(rect(head.right() - 12.0 - COL * (3 - i) as f32, head.y, COL, 18.0), t, 12.0, 400, ui.pal.faint);
        }
        ui.text(rect(head.x, head.y, 200.0, 18.0), "Program", 12.0, 400, ui.pal.faint);
        let all = self.order.clone();
        ui.scroll("rows", list, all.len() as f32 * ROW + 4.0, |ui, inner| {
            for (n, k) in all.iter().enumerate() {
                let y = ui.spring(("y", k, self.range), n as f32 * ROW, ui.look.motion.retreat());
                let r = rect(inner.x, inner.y + y, inner.w - 8.0, ROW - 2.0);
                if !ui.p.sees(r) {
                    continue;
                }
                ui.scoped(k, |ui| {
                    if ui.row("row", r, false).clicked {
                        go = Some(Place::App(k.clone()));
                    }
                    self.icon(ui, c, k, rect(r.x + 8.0, r.cy() - 13.0, 26.0, 26.0));
                    let right = r.right() + 8.0 - 20.0;
                    let cols = &rows[k];
                    let t = rect(r.x + 46.0, r.y, right - 3.0 * COL - r.x - 54.0, r.h);
                    let blocked = is_blocked(c, k);
                    let about = if blocked {
                        "Blocked".into()
                    } else {
                        c.apps.get(k).map_or(String::new(), connections)
                    };
                    ui.titled(t, &Self::name(c, k), &about);
                    for (i, s) in cols.iter().enumerate() {
                        let col = [ui.pal.text, ui.pal.dim, ui.pal.dim][i];
                        ui.text_right(rect(right - COL * (3 - i) as f32, r.y, COL, r.h), s, 13.0, 400, col);
                    }
                });
            }
        });
        go
    }

    fn app(&mut self, ui: &mut Ui, c: &mut Shared, key: &str) -> Option<Place> {
        let mut a = ui.area();
        let mut go = None;
        let program = !key.starts_with('*');
        let mut top = a.cut_top(44.0);
        if self.back(ui, rect(top.x, top.y, 36.0, top.h), "") {
            go = Some(Place::List);
        }
        if program {
            let on = is_blocked(c, key);
            let s = if on { "Unblock" } else { "Block" };
            let w = ui.button_width(s);
            let mut r = rect(top.right() - w, top.cy() - 16.0, w, 32.0);
            if c.busy.is_some() {
                ui.text_center(r, "Waiting…", 13.0, 400, ui.pal.dim);
            } else if if on { ui.button("block", r, s) } else { ui.danger("block", r, s) } {
                self.block(c, key, !on);
            }
            if !on {
                ui.tip(r, "Keep this program off the internet. Windows asks for permission first");
            }
            let s = "Open file location";
            let w = ui.button_width(s);
            r = rect(r.x - 8.0 - w, r.y, w, 32.0);
            if ui.button("where", r, s) && !ui.cx.still() {
                lh_os::util::reveal(key);
            }
            top.w = r.x - 12.0 - top.x;
        }
        self.icon(ui, c, key, rect(top.x + 34.0, top.cy() - 17.0, 34.0, 34.0));
        let name = Self::name(c, key);
        let about = if program { key.to_string() } else { crate::sys::name(key).1 };
        let t = rect(top.x + 80.0, top.y, top.w - 80.0, top.h);
        ui.text(rect(t.x, t.y, t.w, 24.0), &name, 16.0, 600, ui.pal.text);
        // The end of a path says more than its beginning.
        let short = fit_path(&about, |s| ui.p.measure(s, 12.5, 400) <= t.w);
        ui.dim(rect(t.x, t.y + 24.0, t.w, 18.0), &short);
        if short != about {
            ui.tip(rect(t.x, t.y, t.w, t.h), &about);
        }
        a.cut_top(12.0);
        let r = a.cut_top(32.0);
        self.ranges(ui, r);
        a.cut_top(12.0);
        let r = a.cut_top((a.h * 0.40).clamp(160.0, 250.0));
        self.chart(ui, r, c, key);
        a.cut_top(8.0);
        let r = a.cut_top(30.0);
        self.note(ui, r, c);
        a.cut_top(8.0);
        ui.heading(a.cut_top(26.0), "Connected to");
        let live = c.apps.get(key);
        if c.remotes.is_empty() {
            let s = match live {
                _ if is_blocked(c, key) => "Blocked. It cannot connect to anything.",
                Some(l) if l.conns > 0 => "Looking…",
                Some(l) if l.vague => "Nothing Windows can name. It may use a kind of connection that has no fixed address.",
                _ => "Nothing right now.",
            };
            ui.dim(a.cut_top(24.0), s);
            return go;
        }
        let list = rect(a.x - 8.0, a.y, a.w + 16.0, a.h);
        ui.scroll("to", list, c.remotes.len() as f32 * 42.0, |ui, inner| {
            for (n, r) in c.remotes.iter().enumerate() {
                let i = rect(inner.x + 8.0, inner.y + n as f32 * 42.0, inner.w - 24.0, 40.0);
                if !ui.p.sees(i) {
                    continue;
                }
                let near = logic::is_near(r.to);
                let ip = r.to.to_string();
                let host = c.hosts.get(&r.to).cloned().flatten();
                ui.icon(rect(i.x, i.y, 26.0, i.h), if near { icons::PC } else { icons::GLOBE }, 15.0, ui.pal.dim);
                let t = rect(i.x + 38.0, i.y, i.w - 38.0 - 200.0, i.h);
                match (&host, near) {
                    (Some(h), _) => ui.titled(t, h, &ip),
                    (None, true) => ui.titled(t, "A device in your network", &ip),
                    (None, false) => ui.titled(t, &ip, ""),
                }
                let s = if r.count > 1 { format!("{} · {} times", port(r.port), r.count) } else { port(r.port) };
                ui.text_right(rect(i.right() - 200.0, i.y, 200.0, i.h), &s, 12.5, 400, ui.pal.dim);
            }
        });
        go
    }
    fn block(&mut self, c: &mut Shared, key: &str, on: bool) {
        let Some(l) = &self.link else { return };
        c.busy = Some(key.into());
        c.trouble.clear();
        work::set_blocked(self.common.clone(), key.into(), on, l.waker);
    }

    fn fresh(&mut self, ui: &mut Ui, c: &mut Shared) -> Option<Place> {
        let mut a = ui.area();
        let mut go = None;
        let top = a.cut_top(32.0);
        if self.back(ui, top, "New programs") {
            go = Some(Place::List);
        }
        if !c.hist.fresh.is_empty() && ui.button("clear", rect(top.right() - 90.0, top.y, 90.0, 32.0), "Clear list") {
            c.hist.fresh.clear();
            c.touch();
        }
        a.cut_top(12.0);
        let r = a.cut_top(60.0);
        if ui.switch_row("tell", r, "Tell me", "A notice when a program uses the internet for the first time", &mut self.options.tell) && !ui.cx.still() {
            store::save("net", &self.options);
        }
        a.cut_top(16.0);
        if c.hist.fresh.is_empty() {
            let learning = lh_os::util::now() - c.hist.since < work::LEARN;
            ui.empty(a, icons::CHECK, "No new programs", if learning { "Lighthouse takes a day to learn what is usual here." } else { "Programs that go online for the first time appear here." });
            return go;
        }
        let list = rect(a.x - 8.0, a.y, a.w + 16.0, a.h);
        let all = c.hist.fresh.clone();
        ui.scroll("fresh", list, all.len() as f32 * ROW, |ui, inner| {
            for (n, (at, k)) in all.iter().enumerate() {
                let r = rect(inner.x, inner.y + n as f32 * ROW, inner.w - 8.0, ROW - 2.0);
                ui.scoped(k, |ui| {
                    if ui.row("row", r, false).clicked {
                        go = Some(Place::App(k.clone()));
                    }
                    self.icon(ui, c, k, rect(r.x + 8.0, r.cy() - 13.0, 26.0, 26.0));
                    let maker = c.info.get(k).map(|i| i.maker.clone()).unwrap_or_default();
                    ui.titled(rect(r.x + 46.0, r.y, r.w - 246.0, r.h), &Self::name(c, k), &maker);
                    let s = when(lh_os::util::to_local(*at), c.hour, ui.look.h24);
                    ui.text_right(rect(r.right() - 192.0, r.y, 180.0, r.h), &s, 12.5, 400, ui.pal.dim);
                });
            }
        });
        go
    }

    fn blocked(&mut self, ui: &mut Ui, c: &mut Shared) -> Option<Place> {
        let mut a = ui.area();
        let mut go = None;
        if self.back(ui, a.cut_top(32.0), "Blocked programs") {
            go = Some(Place::List);
        }
        a.cut_top(12.0);
        if c.blocked.is_empty() {
            ui.empty(a, icons::SHIELD, "Nothing is blocked", "Choose a program in the list, then Block, to keep it off the internet.");
            return go;
        }
        let r = a.cut_top(24.0);
        if !c.trouble.is_empty() {
            self.note(ui, r, c);
        } else if c.firewall {
            ui.dim(r, "The Windows Firewall keeps these off the internet, also when Lighthouse is closed.");
        } else {
            ui.icon(rect(r.x, r.y, 18.0, r.h), icons::WARNING, 13.0, ui.pal.warn);
            ui.dim(rect(r.x + 26.0, r.y, r.w - 26.0, r.h), "The Windows Firewall is off, so blocking has no effect now.");
        }
        a.cut_top(12.0);
        let list = rect(a.x - 8.0, a.y, a.w + 16.0, a.h);
        let all = c.blocked.clone();
        ui.scroll("blocked", list, all.len() as f32 * (ROW + 2.0), |ui, inner| {
            for (n, k) in all.iter().enumerate() {
                let r = rect(inner.x, inner.y + n as f32 * (ROW + 2.0), inner.w - 8.0, ROW);
                ui.scoped(k, |ui| {
                    if ui.row("row", r, false).clicked {
                        go = Some(Place::App(k.clone()));
                    }
                    self.icon(ui, c, k, rect(r.x + 8.0, r.cy() - 13.0, 26.0, 26.0));
                    let t = rect(r.x + 46.0, r.y, r.w - 166.0, r.h);
                    let path = fit_path(k, |s| ui.p.measure(s, 12.5, 400) <= t.w);
                    ui.titled(t, &Self::name(c, k), &path);
                    let b = rect(r.right() - 98.0, r.cy() - 15.0, 90.0, 30.0);
                    if c.busy.as_deref() == Some(k) {
                        ui.text_center(b, "Waiting…", 13.0, 400, ui.pal.dim);
                    } else if c.busy.is_none() && ui.button("unblock", b, "Unblock") {
                        self.block(c, k, false);
                    }
                });
            }
        });
        go
    }
}

fn is_blocked(c: &Shared, key: &str) -> bool {
    c.blocked.iter().any(|b| b.eq_ignore_ascii_case(key))
}
fn connections(l: &Live) -> String {
    match l.conns {
        0 => String::new(),
        1 => "1 connection".into(),
        n => format!("{n} connections"),
    }
}
/// A steady colour for a program without a picture.
fn tint(key: &str) -> Color {
    const SOME: [u32; 6] = [0xe8955a, 0xe0607e, 0xa97be8, 0x6d8cf0, 0x3fa9c9, 0x4fbf8b];
    rgb(SOME[key.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) as usize % SOME.len()])
}
/// `C:\…\Browser\browser.exe`: folders in the middle go first.
fn fit_path(p: &str, fits: impl Fn(&str) -> bool) -> String {
    let parts: Vec<&str> = p.split('\\').collect();
    if fits(p) || parts.len() < 4 {
        return p.into();
    }
    (2..parts.len() - 1).map(|i| format!("{}\\…\\{}", parts[0], parts[i..].join("\\"))).find(|s| fits(s)).unwrap_or_else(|| format!("…\\{}", parts[parts.len() - 1]))
}
/// `Today 14:05`, `Monday 9:30`, `3 December`.
fn when(local: i64, hour: i64, h24: bool) -> String {
    let (d, today) = (Date::of(local), Date::from_days(hour.div_euclid(24)));
    let t = clock(minutes(local), h24);
    match today.days() - d.days() {
        0 => format!("Today {t}"),
        1 => format!("Yesterday {t}"),
        2..=6 => format!("{} {t}", weekday(d.weekday())),
        _ => format!("{} {}", d.d, month(d.m)),
    }
}

/// The line of the last minutes. It moves on by one step a second and rests in between.
fn line(ui: &mut Ui, r: Rect, feet: Rect, l: Option<&Live>, at: Option<Instant>) -> Shown {
    let ring = l.map(|l| &l.ring);
    let n = ring.map_or(0, |r| r.len());
    // One more than fits, so that the line can come in from the side.
    let value = |back: usize| ring.filter(|_| back < n).map_or((0.0, 0.0), |r| r[n - 1 - back]);
    let step = r.w / (SPAN - 1) as f32;
    let top = (0..SPAN + 1).map(|i| value(i).0.max(value(i).1)).fold(0.0, f32::max);
    let top = round_up((top * 1.05).max(10.0 * 1024.0));
    let k = 2f32.powf(ui.spring("top", top.log2(), ui.look.motion.retreat()));
    guides(ui, r, &speed(top));
    const SLIDE: f32 = 0.35;
    let age = at.map_or(1.0, |t| ui.now.saturating_duration_since(t).as_secs_f32() / SLIDE);
    let moving = age < 1.0 && ui.look.motion.feedback().is_some();
    let late = if moving { (1.0 - age).powi(3) * step } else { 0.0 };
    if moving {
        // A step is a few pixels: more pictures would not look smoother.
        ui.again(Duration::from_millis(33));
    }
    let (down, up) = Page::colours(ui);
    let wide = rect(r.x - step + late, r.y, r.w + step, r.h);
    ui.p.clip(rect(r.x, r.y - 2.0, r.w, r.h + 3.0));
    for (col, fill, width, pick) in [(up, false, 1.5, true), (down, true, 2.0, false)] {
        let v: Vec<f32> = (0..=SPAN).rev().map(|i| if pick { value(i).1 } else { value(i).0 } / k).collect();
        ui.p.chart(wide, &v, width, col, fill);
    }
    ui.p.unclip();
    let far = format!("{} min ago", SPAN / 60);
    ui.text(rect(feet.x, feet.y + 2.0, 100.0, 14.0), &far, 11.0, 400, ui.pal.faint);
    ui.text_right(rect(feet.right() - 60.0, feet.y + 2.0, 60.0, 14.0), "now", 11.0, 400, ui.pal.faint);
    let mut s = Shown { down: speed(l.map_or(0.0, |l| l.now.0)), up: speed(l.map_or(0.0, |l| l.now.1)), when: "Now".into() };
    if let Some((x, _)) = ui.pointer(r) {
        let back = (((r.right() - x) / step).round() as usize).min(SPAN - 1);
        let v = value(back);
        let x = r.right() - back as f32 * step;
        ui.p.fill(rect(x - 0.5, r.y, 1.0, r.h), 0.0, ui.pal.text.alpha(0.25));
        for (v, col) in [(v.1, up), (v.0, down)] {
            let y = r.bottom() - (v / k).clamp(0.0, 1.0) * r.h;
            ui.p.circle(x, y, 4.5, ui.pal.solid);
            ui.p.circle(x, y, 3.0, col.alpha(1.0));
        }
        s = Shown { down: speed(v.0), up: speed(v.1), when: if back == 0 { "Now".into() } else { format!("{} ago", smooth_core::date::exact(back as i64)) } };
    }
    s
}
fn guides(ui: &mut Ui, r: Rect, top: &str) {
    for i in 0..2 {
        ui.p.fill(rect(r.x, r.y + r.h * i as f32 / 2.0, r.w, 1.0), 0.0, ui.pal.line.alpha(ui.pal.line.a * 0.6));
    }
    ui.text_right(rect(r.right() - 90.0, r.y - 16.0, 90.0, 14.0), top, 11.0, 400, ui.pal.faint);
}
/// Bars by the hour or by the day, up on top of down.
fn bars(ui: &mut Ui, r: Rect, feet: Rect, range: Range, hour: i64, v: &[(u64, u64)]) -> Shown {
    let top = v.iter().map(|v| v.0 + v.1).max().unwrap_or(0) as f32;
    let top = round_up((top * 1.05).max(1024.0 * 1024.0));
    guides(ui, r, &size(top as u64));
    let n = v.len().max(1);
    let cell = r.w / n as f32;
    let w = (cell * 0.72).min(46.0);
    let today = hour.div_euclid(24);
    let day = |i: usize| Date::from_days(today + 1 - n as i64 + i as i64);
    let sum = v.iter().fold((0, 0), |s, x| (s.0 + x.0, s.1 + x.1));
    let mut s = Shown { down: size(sum.0), up: size(sum.1), when: ["", "Today", "Last 7 days", "Last 30 days"][range as usize].into() };
    let at = ui.pointer(rect(r.x, r.y, r.w, r.h + feet.h)).map(|p| (((p.0 - r.x) / cell) as usize).min(n - 1));
    let (down, up) = Page::colours(ui);
    let grow = ui.enter(("bars", range as usize));
    for (i, (d, u)) in v.iter().enumerate() {
        let x = r.x + (i as f32 + 0.5) * cell;
        let h = |b: u64| (b as f32 / top).min(1.0) * r.h * grow;
        let (hd, hu) = (h(*d), h(*u));
        let on = at.is_none_or(|a| a == i);
        let dim = if on { 1.0 } else { 0.45 };
        let q = 3.0f32.min(w / 3.0);
        if hd + hu >= 0.5 {
            // A little gap keeps the two apart; the lower corners are behind the line.
            ui.p.fill(rect(x - w / 2.0, r.bottom() - hd.max(1.0), w, hd.max(1.0)), q.min(hd / 2.0), down.alpha(down.a * dim));
            if hu > 1.5 {
                ui.p.fill(rect(x - w / 2.0, r.bottom() - hd - hu, w, hu - 1.5), q.min(hu / 2.0), up.alpha(up.a * dim));
            }
        }
        let label = match range {
            Range::Week => weekday_short(day(i).weekday()).to_string(),
            Range::Month if (n - 1 - i) % 7 == 1 => format!("{} {}", day(i).d, month(day(i).m).chars().take(3).collect::<String>()),
            Range::Today if i % 6 == 0 => clock(i as i64 * 60, ui.look.h24),
            _ => continue,
        };
        ui.text_center(rect(x - 30.0, feet.y + 2.0, 60.0, 14.0), &label, 11.0, 400, if at == Some(i) { ui.pal.text } else { ui.pal.faint });
    }
    if let Some(i) = at {
        let when = match range {
            Range::Week | Range::Month => {
                let d = day(i);
                format!("{}, {} {}", weekday(d.weekday()), d.d, month(d.m))
            }
            _ => format!("{} – {}", clock(i as i64 * 60, ui.look.h24), clock((i as i64 + 1) % 24 * 60, ui.look.h24)),
        };
        s = Shown { down: size(v[i].0), up: size(v[i].1), when };
    }
    s
}

/// The page in a window of its own, for pictures.
pub struct Alone(pub Page);
impl View for Alone {
    fn ui(&mut self, ui: &mut Ui) {
        let a = ui.area().inset(20.0, 20.0);
        ui.within(a, |ui| self.0.ui(ui));
    }
}
impl Alone {
    pub fn at(common: &Common, place: Place, range: usize) -> Alone {
        let mut p = Page::new(common.clone());
        p.place = place;
        p.range = range;
        Alone(p)
    }
}
