//! One shortcut for programs, files, settings and quick maths.
#![cfg(windows)]
mod index;
mod indexer;
mod pages;
mod popup;
mod rank;
mod units;
mod worker;

use index::Hit;
use indexer::{Indexer, Status};
use lh_kit::app::combo_of;
use lh_kit::{icons, keys, rect, store, Bitmap, Cx, Kind, Module, Place, Rect, Spec, Ui, View, Waker, WinId};
use rank::{Act, App, Item, Learned, Sources, What};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use worker::{How, Icons, Searcher};

const ID: &str = "find";
const FIRST: &str = "Alt+Space";
/// Offered in turn when the wanted keys belong to somebody else.
const OTHERS: [&str; 5] = [FIRST, "Ctrl+Space", "Alt+S", "Ctrl+Alt+Space", "Ctrl+Shift+Space"];
const KEY: u8 = 0;
const PROBE: u8 = 1;
/// How many of the last things an empty field shows.
const RECENT: usize = 5;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    shortcut: String,
    /// Searched besides the user's own folders.
    folders: Vec<String>,
    /// Where the web is searched; the words are put behind it.
    engine: String,
    search: Sources,
}
impl Default for Config {
    fn default() -> Self {
        Config { shortcut: FIRST.into(), folders: vec![], engine: "https://www.google.com/search?q=".into(), search: Sources::default() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Look {
    #[default]
    Closed,
    Open,
    /// Something is being opened; the window goes when that is done.
    Going,
}
enum News {
    Apps(Vec<App>),
    Folders(Vec<String>),
    /// What was started, and whether it went well.
    Gone(bool),
}
struct Hands {
    searcher: Searcher,
    icons: Icons,
    indexer: Indexer,
    waker: Waker,
    post: Sender<News>,
    news: Receiver<News>,
}

/// Shared by the page and the popup.
#[derive(Default)]
pub struct State {
    cfg: Config,
    learned: Learned,
    apps: Vec<App>,
    apps_read: Option<Instant>,
    text: String,
    items: Vec<Item>,
    chosen: usize,
    /// The user chose a line; it should stay chosen when more is found.
    moved: bool,
    /// Enter was pressed once on something that asks for a second time.
    sure: bool,
    note: Option<String>,
    hits: Vec<Hit>,
    icons: HashMap<String, Option<Rc<Bitmap>>>,
    icon_px: i32,
    win: Option<WinId>,
    look: Look,
    hands: Option<Hands>,
}

impl State {
    /// The field changed: show at once what is known, and ask for files.
    fn typed(&mut self, cx: &Cx) {
        (self.chosen, self.moved, self.sure, self.note) = (0, false, false, None);
        if self.text.trim().is_empty() {
            self.hits.clear();
        }
        self.arrange();
        if let (Some(h), true, false) = (&self.hands, self.cfg.search.files, cx.still()) {
            h.searcher.ask(&self.text);
        }
    }
    fn arrange(&mut self) {
        let was = self.items.get(self.chosen).filter(|_| self.moved).map(|i| i.what.clone());
        let on = self.cfg.search;
        self.items = if self.text.trim().is_empty() {
            self.learned.recent(on, RECENT)
        } else {
            let mut v = rank::known(&self.text, &self.apps, on);
            if on.files {
                // Files of the last question that still fit stay until the new ones are here, so that nothing flickers.
                let q = self.text.trim();
                v.extend(self.hits.iter().filter(|h| q.split_whitespace().all(|w| smooth_core::search::score(w, &h.path).is_some())).map(rank::file_item));
            }
            rank::arrange(&self.text, v, &self.learned, on, &self.cfg.engine, lh_os::util::now())
        };
        self.chosen = was.and_then(|w| self.items.iter().position(|i| i.what.same(&w))).unwrap_or(0);
    }
    fn icon(&mut self, w: &What, px: i32) -> Option<Rc<Bitmap>> {
        let h = self.hands.as_ref()?;
        let (key, id) = match w {
            What::App(id, _) => (id.clone(), id.clone()),
            What::Folder(p) => ("\\".to_string(), p.clone()),
            What::File(p) => {
                let ext = p.rsplit('\\').next().and_then(|n| n.rsplit_once('.')).map_or(String::new(), |x| x.1.to_lowercase());
                // Most files look like all others of their kind.
                let own = ["exe", "lnk", "url", "ico", "scr", "msi"].contains(&ext.as_str());
                (if own { p.clone() } else { format!(".{ext}") }, p.clone())
            }
            _ => return None,
        };
        if self.icon_px != px || self.icons.len() > 300 {
            self.icons.clear();
            self.icon_px = px;
        }
        if let Some(i) = self.icons.get(&key) {
            return i.clone();
        }
        self.icons.insert(key.clone(), None);
        h.icons.ask(key, id, px);
        None
    }
    fn open_chosen(&mut self, cx: &Cx, how: How) {
        let Some(i) = self.items.get(self.chosen).cloned() else { return };
        if cx.still() || self.look == Look::Going {
            return;
        }
        if matches!(i.what, What::Do(a) if a.grave()) && !std::mem::replace(&mut self.sure, true) {
            return;
        }
        self.learned.note(&self.text, &i, lh_os::util::now());
        self.keep();
        if let What::Copy(t) = &i.what {
            lh_kit::app::copy_text(t);
            self.win.inspect(|w| cx.close(*w));
            return;
        }
        let Some(h) = &self.hands else { return };
        let (post, waker) = (h.post.clone(), h.waker);
        self.look = Look::Going;
        // What opens may come to the front although we are there now.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows::Win32::UI::WindowsAndMessaging::ASFW_ANY);
        }
        worker::start(i.what, how, move |ok| {
            let _ = post.send(News::Gone(ok));
            waker.wake();
        });
    }
    /// Save what was opened, away from the window.
    fn keep(&self) {
        let l = self.learned.clone();
        std::thread::spawn(move || {
            static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let _one = ONE.lock();
            store::save("find-opened", &l);
        });
    }
    /// Programs come and go: look again when the last look is a while ago.
    fn read_apps(&mut self) {
        let Some(h) = &self.hands else { return };
        if self.apps_read.is_some_and(|t| t.elapsed() < Duration::from_secs(300)) {
            return;
        }
        self.apps_read = Some(Instant::now());
        let (post, waker) = (h.post.clone(), h.waker);
        lh_os::util::thread("find-apps", move || {
            let apps = lh_os::apps::installed().into_iter().chain(lh_os::apps::steam()).map(|a| App { id: a.id, name: a.name, target: a.target }).collect();
            let _ = post.send(News::Apps(apps));
            waker.wake();
        });
    }
    fn wanted(&self) -> Option<Vec<String>> {
        self.cfg.search.files.then(|| self.cfg.folders.clone())
    }
}

#[derive(Default)]
pub struct Find {
    s: Rc<RefCell<State>>,
    /// Why the shortcut does not work, and what might instead.
    taken: Option<(String, Option<&'static str>)>,
    recording: bool,
    status: Status,
    forgot: bool,
}

impl Find {
    fn toggle(&mut self, cx: &Cx) {
        let mut s = self.s.borrow_mut();
        if let Some(w) = s.win {
            return cx.close(w);
        }
        s.text.clear();
        s.hits.clear();
        s.typed(cx);
        s.read_apps();
        s.look = Look::Open;
        let h = popup::height(&s);
        let spec = Spec::new(Kind::Popup, "Launcher", popup::WIDTH, h).at(Place::Upper(0.2)).dismiss();
        s.win = Some(cx.open(spec, Box::new(popup::Popup::new(self.s.clone()))));
    }
    /// Ask Windows for the keys. If they are taken, look for some that are free.
    fn take_keys(&mut self, cx: &Cx, combo: &str) -> bool {
        if cx.hotkey(ID, KEY, combo) {
            self.taken = None;
            return true;
        }
        let free = OTHERS.into_iter().find(|o| *o != combo && cx.hotkey(ID, PROBE, o));
        cx.hotkey(ID, PROBE, "");
        self.taken = Some((combo.into(), free));
        false
    }
    fn save(&self) {
        store::save(ID, &self.s.borrow().cfg);
    }
    fn stop_recording(&mut self, cx: &Cx) {
        if std::mem::take(&mut self.recording) {
            let c = self.s.borrow().cfg.shortcut.clone();
            self.take_keys(cx, &c);
        }
    }
    fn use_keys(&mut self, cx: &Cx, combo: &str) {
        self.recording = false;
        if cx.still() {
            return;
        }
        if self.take_keys(cx, combo) {
            self.s.borrow_mut().cfg.shortcut = combo.into();
            self.save();
        } else {
            // The old ones go on working; the message stays.
            let old = self.s.borrow().cfg.shortcut.clone();
            if old != combo {
                cx.hotkey(ID, KEY, &old);
            }
        }
    }
    fn shortcut_card(&mut self, ui: &mut Ui, r: Rect) {
        let cx = ui.cx.clone();
        ui.card(r);
        let mut i = r.inset(16.0, 0.0);
        let combo = self.s.borrow().cfg.shortcut.clone();
        if self.recording {
            if ui.key(keys::VK_ESCAPE) {
                self.stop_recording(&cx);
            } else if let Some(c) = ui.input.keys.iter().find_map(combo_of) {
                ui.input.keys.clear();
                self.use_keys(&cx, &c);
                ui.redraw();
            }
        }
        let shown = if self.recording { "Press the new keys".to_string() } else { combo.clone() };
        let w = ui.button_width(&shown);
        let b = i.cut_right(w).center(w, 32.0);
        i.cut_right(8.0);
        if ui.button("keys", b, &shown) {
            if self.recording {
                self.stop_recording(&cx);
            } else {
                self.recording = true;
                self.taken = None;
                ui.blur();
                if !cx.still() {
                    // Or pressing the same keys again would open the launcher.
                    cx.hotkey(ID, KEY, "");
                }
            }
        }
        let about = match (self.taken.clone(), self.recording) {
            (_, true) => "Alt, Ctrl or Win with a letter, number or Space. Esc to cancel.".to_string(),
            (Some((c, free)), _) => {
                if let Some(f) = free {
                    let t = format!("Use {f}");
                    let w = ui.button_width(&t);
                    let b = i.cut_right(w).center(w, 32.0);
                    i.cut_right(8.0);
                    if ui.primary("other", b, &t) {
                        self.use_keys(&cx, f);
                        ui.redraw();
                    }
                }
                format!("{c} is used by another program.")
            }
            _ => "Opens the launcher, wherever you are.".to_string(),
        };
        ui.titled(i, "Shortcut", &about);
    }
}

fn line(ui: &mut Ui, a: &mut Rect, title: &str) {
    a.cut_top(20.0);
    ui.heading(a.cut_top(24.0), title);
    a.cut_top(8.0);
}

impl Module for Find {
    fn id(&self) -> &'static str {
        ID
    }
    fn title(&self) -> &'static str {
        "Launcher"
    }
    fn icon(&self) -> char {
        icons::SEARCH
    }
    fn start(&mut self, cx: &Cx) {
        let waker = cx.waker(ID);
        let (post, news) = channel();
        {
            let mut s = self.s.borrow_mut();
            s.cfg = store::load(ID);
            s.learned = store::load("find-opened");
            let indexer = Indexer::start(s.wanted(), waker);
            let searcher = Searcher::start(indexer.shared.clone(), waker);
            s.hands = Some(Hands { searcher, icons: Icons::start(waker), indexer, waker, post, news });
            s.read_apps();
        }
        let combo = self.s.borrow().cfg.shortcut.clone();
        if !self.take_keys(cx, &combo) {
            cx.notify(ID, &format!("{combo} is used by another program"), "Click here to choose other keys for the launcher.");
        }
    }
    fn notice(&mut self, cx: &Cx) {
        cx.show_main(Some(ID));
    }
    fn hotkey(&mut self, cx: &Cx, key: u8) {
        if key == KEY {
            self.toggle(cx);
        }
    }
    fn command(&mut self, cx: &Cx, _: &[String]) {
        self.toggle(cx);
    }
    fn menu_items(&self) -> Vec<String> {
        vec!["Search".into()]
    }
    fn menu(&mut self, cx: &Cx, _: usize) {
        self.toggle(cx);
    }
    fn shown(&mut self, cx: &Cx, on: bool) {
        if !on {
            self.stop_recording(cx);
            self.forgot = false;
        }
    }
    fn wake(&mut self, cx: &Cx) {
        let mut changed = false;
        let mut page = false;
        {
            let mut guard = self.s.borrow_mut();
            let s = &mut *guard;
            let Some(h) = &s.hands else { return };
            let status = h.indexer.shared.status.lock().unwrap().clone();
            page |= std::mem::replace(&mut self.status, status.clone()) != status;
            for (key, p) in h.icons.take() {
                s.icons.insert(key, p.map(|p| Bitmap::new(p.w, p.h, p.bgra)));
                changed = true;
            }
            let news: Vec<News> = h.news.try_iter().collect();
            let found = h.searcher.take().filter(|f| f.0 == s.text);
            let mut again = false;
            for n in news {
                match n {
                    News::Apps(a) => {
                        again |= s.apps.len() != a.len() || s.apps.iter().zip(&a).any(|(x, y)| x.id != y.id);
                        s.apps = a;
                    }
                    News::Folders(list) => {
                        for f in list {
                            if !s.cfg.folders.contains(&f) {
                                s.cfg.folders.push(f);
                            }
                        }
                        store::save(ID, &s.cfg);
                        s.hands.iter().for_each(|h| h.indexer.want(s.wanted()));
                        page = true;
                    }
                    News::Gone(true) => {
                        s.win.inspect(|w| cx.close(*w));
                    }
                    News::Gone(false) => {
                        s.look = Look::Open;
                        s.note = Some("Windows could not open this.".into());
                        if let Some(i) = s.items.get(s.chosen) {
                            let w = i.what.clone();
                            s.learned.forget(&w);
                            s.keep();
                        }
                        changed = true;
                    }
                }
            }
            if let Some((_, hits)) = found {
                s.hits = hits;
                again = true;
            }
            if again && s.win.is_some() && s.look != Look::Going {
                s.arrange();
                changed = true;
            }
            if changed {
                s.win.inspect(|w| cx.repaint(*w));
            }
        }
        if page {
            cx.repaint_all();
        }
    }
    fn page(&mut self, ui: &mut Ui) {
        let cx = ui.cx.clone();
        let mut view = ui.area();
        view.w = view.w.min(652.0);
        let extra = self.s.borrow().cfg.folders.len() as f32 * 48.0;
        ui.scroll("page", view, 616.0 + extra, |ui, a| {
            let mut a = rect(a.x, a.y, a.w - 12.0, a.h);
            self.shortcut_card(ui, a.cut_top(64.0));

            line(ui, &mut a, "What to look through");
            let mut on = self.s.borrow().cfg.search;
            let was = on;
            let c = a.cut_top(4.0 * 50.0);
            ui.card(c);
            let mut i = c.inset(16.0, 0.0);
            for (k, (name, b)) in [("Programs", &mut on.programs), ("Files and folders", &mut on.files), ("Windows settings", &mut on.settings), ("The web, as the last line", &mut on.web)].into_iter().enumerate() {
                let r = i.cut_top(50.0);
                if k > 0 {
                    ui.separator(r.x, r.y, r.w);
                }
                ui.toggle(name, r, b);
                ui.label(r, name);
            }
            if on != was {
                let mut s = self.s.borrow_mut();
                s.cfg.search = on;
                if !cx.still() {
                    store::save(ID, &s.cfg);
                    if on.files != was.files {
                        s.hands.iter().for_each(|h| h.indexer.want(s.wanted()));
                    }
                }
            }

            line(ui, &mut a, "Folders");
            let folders = self.s.borrow().cfg.folders.clone();
            let c = a.cut_top(56.0 + extra);
            ui.card(c);
            let mut i = c.inset(16.0, 0.0);
            let mut r = i.cut_top(56.0);
            let w = ui.button_width("Add a folder") + 22.0;
            if ui.button_with("add", r.cut_right(w).center(w, 32.0), icons::ADD, "Add a folder") && !cx.still() {
                let s = self.s.borrow();
                if let Some(h) = &s.hands {
                    let (post, waker) = (h.post.clone(), h.waker);
                    cx.pick(true, true, &[], move |l| {
                        let _ = post.send(News::Folders(l));
                        waker.wake();
                    });
                }
            }
            ui.titled(r, "Your own folders", "Desktop, Documents, Downloads, Pictures and the rest");
            for f in folders {
                let mut r = i.cut_top(48.0);
                ui.separator(r.x, r.y, r.w);
                let x = r.cut_right(32.0).center(32.0, 32.0);
                if ui.icon_button(("remove", &f), x, icons::CLOSE, "Do not look here") && !cx.still() {
                    let mut s = self.s.borrow_mut();
                    s.cfg.folders.retain(|o| *o != f);
                    store::save(ID, &s.cfg);
                    s.hands.iter().for_each(|h| h.indexer.want(s.wanted()));
                    ui.redraw();
                }
                ui.label(r, &f);
            }
            a.cut_top(8.0);
            let st = &self.status;
            let t = match (on.files, st.busy) {
                (false, _) => "Files are not looked through.".to_string(),
                (_, true) => "Reading the names of your files…".into(),
                _ => format!("Knows the names of {} files and folders. Nothing leaves this computer.", units::pretty(st.count as f64)),
            };
            ui.dim(a.cut_top(20.0), &t);

            a.cut_top(20.0);
            let r = a.cut_top(60.0);
            ui.card(r);
            let mut i = r.inset(16.0, 0.0);
            let none = self.s.borrow().learned.is_empty();
            if !none {
                let w = ui.button_width("Forget");
                if ui.button("forget", i.cut_right(w).center(w, 32.0), "Forget") && !cx.still() {
                    let mut s = self.s.borrow_mut();
                    s.learned = Learned::default();
                    s.keep();
                    self.forgot = true;
                    ui.redraw();
                }
            }
            let about = if none && self.forgot {
                "Forgotten."
            } else if none {
                "Nothing yet. What you open often will come first."
            } else {
                "Brings what you open often to the top. Kept only on this computer."
            };
            ui.titled(i, "What you opened", about);
        });
    }
    fn demo(&mut self) {
        *self.s.borrow_mut() = made_up("");
        self.status = Status { count: 48_213, busy: false };
    }
    fn shots(&mut self) -> Vec<(String, (f32, f32), Box<dyn View>)> {
        let shot = |name: &str, s: State| {
            let h = popup::height(&s);
            (name.to_string(), (popup::WIDTH, h), Box::new(popup::Popup::new(Rc::new(RefCell::new(s)))) as Box<dyn View>)
        };
        let mut bin = made_up("restart");
        bin.sure = true;
        vec![shot("popup", made_up("pa")), shot("maths", made_up("12.5 km in miles")), shot("empty", made_up("")), shot("web", made_up("weather tomorrow")), shot("sure", bin)]
    }
}

/// Believable data for pictures.
fn made_up(text: &str) -> State {
    let mut s = State { text: text.into(), ..Default::default() };
    s.cfg.folders = vec![r"D:\Films".into()];
    s.apps = ["Paint", "Photos", "Spotify", "Discord", "Visual Studio Code", "Microsoft Edge", "Notepad", "Steam", "Party Animals"].iter().map(|n| App { id: n.to_string(), name: n.to_string(), target: String::new() }).collect();
    let file = |p: &str, folder| Hit { path: format!(r"C:\Users\Sam\{p}"), name: p.rsplit('\\').next().unwrap_or(p).into(), folder, score: 830 };
    let files = [file(r"Documents\Travel\Packing list.docx", false), file(r"Documents\Home\Passport scan.pdf", false), file(r"Pictures\Paris 2025", true)];
    let now = lh_os::util::now();
    for (i, h) in files.iter().enumerate().skip(1) {
        s.learned.note("", &rank::file_item(h), now - 9000 - i as i64);
    }
    s.learned.note("", &Item { title: "Display".into(), about: "Setting".into(), what: What::Page("ms-settings:display".into()), score: 0 }, now - 600);
    s.learned.note("", &Item { title: "Lock".into(), about: "Windows".into(), what: What::Do(Act::Lock), score: 0 }, now - 500);
    for n in ["Spotify", "Visual Studio Code"] {
        s.learned.note("", &Item { title: n.into(), about: "Program".into(), what: What::App(n.into(), String::new()), score: 0 }, now - 60);
    }
    if !text.is_empty() {
        s.hits = files.into_iter().filter(|h| smooth_core::search::score(text, &h.name).is_some()).collect();
    }
    s.arrange();
    s
}
