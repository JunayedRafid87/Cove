//! Moving wallpapers: videos, GIFs, pictures and small drawn scenes behind the desktop icons.
//! A still of what plays is Windows' own wallpaper meanwhile, so that whatever takes its colours from there fits.
#![cfg(windows)]
mod desk;
mod fit;
mod gif;
mod gpu;
mod host;
mod media;
mod original;
mod page;
mod render;
mod rules;
mod scene;
mod thumbs;

use desk::{Desk, Job, Told};
use fit::Kind;
use host::{Ask, Heard, Host, Options};
use lh_kit::{icons, store, Bitmap, Cx, Module, Ui, Waker};
use lh_os::image::Pixels;
use render::{Tune, What};
use rules::Why;
use scene::Scene;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ID: &str = "walls";
/// In front of the name of a scene, where otherwise a path is.
const SCENE: &str = "scene:";
const RATES: [u32; 3] = [15, 30, 60];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    on: bool,
    /// `scene:<id>` or a path.
    current: String,
    fps: u32,
    spare_battery: bool,
    /// 0 to 1.
    volume: f32,
    /// Show all of a picture, with black beside it.
    whole: bool,
    /// Pictures move slowly.
    drift: bool,
    main_screen_only: bool,
    files: Vec<String>,
}
impl Default for Saved {
    fn default() -> Self {
        Saved { on: false, current: String::new(), fps: 30, spare_battery: true, volume: 0.0, whole: false, drift: true, main_screen_only: false, files: vec![] }
    }
}

/// What threads have to say.
#[derive(Default)]
struct Inbox {
    heard: Vec<(u32, Heard)>,
    told: Vec<Told>,
    picked: Vec<String>,
    thumbs: Vec<(String, Result<Pixels, String>)>,
}
type Post = Arc<Mutex<Inbox>>;
fn put(p: &Post, w: Waker, f: impl FnOnce(&mut Inbox)) {
    f(&mut p.lock().unwrap_or_else(|e| e.into_inner()));
    w.wake();
}

enum Thumb {
    Coming,
    Here(Rc<Bitmap>),
    Missing,
}

#[derive(Default)]
pub struct Walls {
    saved: Saved,
    paused: bool,
    host: Option<Host>,
    /// Counts the hosts, so that late words of an old one are not taken for the new one's.
    nth: u32,
    desk: Option<Desk>,
    post: Post,
    scenes: Vec<Scene>,
    why: Option<Why>,
    homeless: bool,
    problem: Option<String>,
    thumbs: HashMap<String, Thumb>,
    accent: Option<[f32; 3]>,
    /// What the host was last told to show, with the choices that matter for it.
    showing: Option<String>,
    screen: (u32, u32),
    screens: usize,
    demo: bool,
}

fn name_of(key: &str) -> String {
    lh_os::util::file_stem(key)
}
fn main_size() -> (u32, u32) {
    let m = lh_os::util::monitors();
    m.iter().find(|m| m.primary).or(m.first()).map_or((1920, 1080), |m| (m.w as u32, m.h as u32))
}

impl Walls {
    fn scene(&self) -> Option<&Scene> {
        let id = self.saved.current.strip_prefix(SCENE)?;
        self.scenes.iter().find(|s| s.id == id)
    }
    fn name(&self) -> String {
        match self.saved.current.strip_prefix(SCENE) {
            Some(id) => self.scene().map_or(id.into(), |s| s.about.name.clone()),
            None => name_of(&self.saved.current),
        }
    }
    fn kind(&self) -> Option<Kind> {
        fit::kind(&self.saved.current).filter(|_| !self.saved.current.starts_with(SCENE))
    }
    /// Something that can be paused is on.
    fn moves(&self) -> bool {
        self.saved.on && !self.saved.current.is_empty() && self.problem.is_none() && (self.kind() != Some(Kind::Picture) || self.saved.drift)
    }
    fn options(&self) -> Options {
        Options { tune: Tune { fps: self.saved.fps, volume: self.saved.volume, whole: self.saved.whole }, spare_battery: self.saved.spare_battery, one: self.saved.main_screen_only }
    }
    /// Names a still: the same thing shown the same way has the same one.
    fn still_key(&self) -> String {
        format!("{}|{}|{:?}", self.saved.current, self.saved.whole, self.accent.filter(|_| self.uses_accent()))
    }
    fn uses_accent(&self) -> bool {
        self.scene().is_some_and(|s| s.code.contains("Accent"))
    }
    fn save(&self, cx: &Cx) {
        if !cx.still() {
            store::save(ID, &self.saved);
        }
    }
    fn desk(&mut self, cx: &Cx) -> &Desk {
        let (p, w) = (self.post.clone(), cx.waker(ID));
        self.desk.get_or_insert_with(|| Desk::start(move |t| put(&p, w, |i| i.told.push(t))))
    }
    fn load_scenes(&mut self) {
        self.scenes = scene::builtin();
        if self.demo {
            return;
        }
        let mut more: Vec<Scene> = std::fs::read_dir(store::dir().join("scenes"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("scene")) && p.metadata().is_ok_and(|m| m.len() <= scene::BIGGEST as u64))
            .filter_map(|p| scene::parse(&format!("my-{}", p.file_stem()?.to_string_lossy()), &std::fs::read_to_string(&p).ok()?).map_err(|e| eprintln!("{}: {e}", p.display())).ok())
            .collect();
        more.sort_by(|a, b| a.about.name.cmp(&b.about.name));
        self.scenes.extend(more);
    }
    fn stop_host(&mut self, wait: Option<Duration>) {
        self.showing = None;
        self.why = None;
        self.homeless = false;
        if let Some(h) = self.host.take() {
            h.stop(wait);
        }
    }

    /// Make what is shown fit the settings.
    fn apply(&mut self, cx: &Cx) {
        if cx.still() || self.demo {
            return;
        }
        (self.screen, self.screens) = (main_size(), lh_os::util::monitors().len());
        let s = self.saved.clone();
        if !s.on || s.current.is_empty() {
            self.stop_host(None);
            if self.desk.is_some() || desk::unfinished() {
                self.desk(cx).ask(Job::Back(None));
            }
            return;
        }
        if s.current.starts_with(SCENE) {
            if self.scene().is_none() {
                return self.fail(cx, "This scene is no longer there.".into());
            }
        } else if !std::path::Path::new(&s.current).is_file() {
            return self.fail(cx, "The file is no longer there.".into());
        }
        if self.kind() == Some(Kind::Picture) && !s.drift {
            // Windows does this best by itself.
            self.stop_host(None);
            let (key, size) = (self.still_key(), self.screen);
            self.desk(cx).ask(Job::Picture(s.current, size, s.whole, key, s.main_screen_only));
            return;
        }
        if self.uses_accent() && self.accent.is_none() {
            // Goes on when the answer is here.
            return self.desk(cx).ask(Job::Accent);
        }
        let options = self.options();
        if self.host.is_none() {
            self.nth += 1;
            let (p, w, n) = (self.post.clone(), cx.waker(ID), self.nth);
            self.host = Some(Host::start(options, self.paused, move |h| put(&p, w, |i| i.heard.push((n, h)))));
        } else if let Some(h) = &self.host {
            h.ask(Ask::Options(options));
        }
        let what = match self.kind() {
            _ if s.current.starts_with(SCENE) => What::Scene(Box::new(self.scene().unwrap().clone()), self.accent.unwrap_or([0.91, 0.58, 0.35])),
            Some(Kind::Video) => What::Video(s.current.clone()),
            Some(Kind::Gif) => What::Gif(s.current.clone()),
            _ => What::Drift(s.current.clone()),
        };
        let key = format!("{}|{}", self.still_key(), s.main_screen_only);
        if self.showing.as_ref() != Some(&key) {
            self.showing = Some(key);
            if let Some(h) = &self.host {
                h.ask(Ask::Show(what));
            }
        }
    }
    /// It does not work: say so, and give Windows its wallpaper back.
    fn fail(&mut self, cx: &Cx, why: String) {
        cx.notify(ID, &format!("{} was stopped", self.name()), &why);
        self.stop_host(None);
        self.problem = Some(why);
        if self.saved.current.starts_with(SCENE) {
            // Not again at the next start.
            self.saved.on = false;
            self.save(cx);
        }
        self.desk(cx).ask(Job::Back(None));
    }
    fn choose(&mut self, cx: &Cx, key: &str) {
        self.problem = None;
        self.paused = false;
        self.saved.current = key.into();
        self.saved.on = true;
        self.changed(cx);
        if let Some(h) = &self.host {
            h.ask(Ask::Pause(false));
        }
    }
    fn changed(&mut self, cx: &Cx) {
        self.save(cx);
        self.apply(cx);
    }
    fn switch(&mut self, cx: &Cx, on: bool) {
        self.problem = None;
        if on && self.saved.current.is_empty() {
            self.saved.current = format!("{SCENE}lighthouse");
        }
        self.saved.on = on;
        self.changed(cx);
    }
    fn pause(&mut self, cx: &Cx, on: bool) {
        self.paused = on;
        if let Some(h) = &self.host {
            h.ask(Ask::Pause(on));
        }
        cx.repaint_all();
    }
    fn add(&mut self, cx: &Cx, files: Vec<String>) {
        let n = files.len();
        let good: Vec<String> = files.into_iter().filter(|f| fit::kind(f).is_some()).collect();
        self.problem = (good.len() < n).then(|| "Only videos, GIFs and pictures can be added.".into());
        for f in good {
            if !self.saved.files.contains(&f) {
                self.saved.files.push(f);
            }
        }
        self.save(cx);
        self.ask_thumbs(cx);
    }
    fn remove(&mut self, cx: &Cx, file: &str) {
        self.saved.files.retain(|f| f != file);
        self.thumbs.remove(file);
        if self.saved.current == file {
            self.saved.current.clear();
            self.saved.on = false;
            self.problem = None;
        }
        self.changed(cx);
    }
    /// Get the small pictures that are still missing.
    fn ask_thumbs(&mut self, cx: &Cx) {
        for s in self.scenes.iter().filter(|s| s.builtin) {
            self.thumbs.entry(format!("{SCENE}{}", s.id)).or_insert_with(|| thumbs::own(&s.id).map_or(Thumb::Missing, |p| Thumb::Here(Bitmap::new(p.w, p.h, p.bgra))));
        }
        if self.demo || cx.still() {
            return;
        }
        let scenes: Vec<Scene> = self.scenes.iter().filter(|s| !self.thumbs.contains_key(&format!("{SCENE}{}", s.id))).cloned().collect();
        let files: Vec<String> = self.saved.files.iter().filter(|f| !self.thumbs.contains_key(*f)).cloned().collect();
        if scenes.is_empty() && files.is_empty() {
            return;
        }
        for k in files.iter().cloned().chain(scenes.iter().map(|s| format!("{SCENE}{}", s.id))) {
            self.thumbs.insert(k, Thumb::Coming);
        }
        let (p, w) = (self.post.clone(), cx.waker(ID));
        lh_os::util::thread("walls-thumbs", move || {
            for f in files {
                let t = thumbs::of_file(&f).ok_or_else(String::new);
                put(&p, w, |i| i.thumbs.push((f, t)));
            }
            for s in scenes {
                let t = thumbs::of_scene(&s);
                put(&p, w, |i| i.thumbs.push((format!("{SCENE}{}", s.id), t)));
            }
        });
    }
    fn pick(&self, cx: &Cx) {
        let all: Vec<String> = fit::VIDEOS.iter().chain(&fit::PICTURES).chain(&["gif"]).map(|e| format!("*.{e}")).collect();
        let (p, w) = (self.post.clone(), cx.waker(ID));
        cx.pick(false, true, &[("Videos, GIFs and pictures", &all.join(";"))], move |f| put(&p, w, |i| i.picked = f));
    }
}

impl Module for Walls {
    fn id(&self) -> &'static str {
        ID
    }
    fn title(&self) -> &'static str {
        "Wallpapers"
    }
    fn icon(&self) -> char {
        icons::PICTURE
    }
    fn start(&mut self, cx: &Cx) {
        self.saved = store::load(ID);
        self.load_scenes();
        // Also puts the original back if the last run could not.
        self.apply(cx);
    }
    fn page(&mut self, ui: &mut Ui) {
        page::draw(self, ui);
    }
    fn shown(&mut self, cx: &Cx, on: bool) {
        if on {
            self.load_scenes();
            self.ask_thumbs(cx);
        } else {
            self.thumbs.clear();
        }
    }
    fn wake(&mut self, cx: &Cx) {
        let i = std::mem::take(&mut *self.post.lock().unwrap_or_else(|e| e.into_inner()));
        for (n, h) in i.heard {
            if n != self.nth || self.host.is_none() {
                continue;
            }
            match h {
                Heard::Still(p) => {
                    let key = self.still_key();
                    let one = self.saved.main_screen_only;
                    if self.kind() == Some(Kind::Video) && matches!(self.thumbs.get(&self.saved.current), Some(Thumb::Missing)) {
                        let s = p.shrink(480, 480 * p.h / p.w.max(1));
                        self.thumbs.insert(self.saved.current.clone(), Thumb::Here(Bitmap::new(s.w, s.h, s.bgra)));
                    }
                    self.desk(cx).ask(Job::Still(p, key, one));
                }
                Heard::Failed(s) => self.fail(cx, s),
                Heard::Paused(w) => self.why = w,
                Heard::Homeless(h) => self.homeless = h,
            }
        }
        for t in i.told {
            match t {
                Told::Replaced if self.saved.on => {
                    self.saved.on = false;
                    self.changed(cx);
                    self.problem = Some("Turned off, as you chose another wallpaper in Windows.".into());
                }
                Told::Replaced => {}
                // While something plays, that Windows did not take the still is no reason to complain.
                Told::Failed(s) if self.host.is_none() => self.problem = Some(s),
                Told::Failed(s) => eprintln!("still: {s}"),
                Told::Accent(c) => {
                    if self.accent != Some(c) {
                        self.accent = Some(c);
                        if self.saved.on && self.uses_accent() {
                            self.apply(cx);
                        }
                    }
                }
            }
        }
        if !i.picked.is_empty() {
            self.add(cx, i.picked);
        }
        for (k, t) in i.thumbs {
            self.thumbs.insert(k, t.map_or(Thumb::Missing, |p| Thumb::Here(Bitmap::new(p.w, p.h, p.bgra))));
        }
        cx.repaint_all();
    }
    fn command(&mut self, cx: &Cx, args: &[String]) {
        match args[0].as_str() {
            "on" => self.switch(cx, true),
            "off" => self.switch(cx, false),
            "pause" => self.pause(cx, true),
            "resume" => self.pause(cx, false),
            "use" if args.len() > 1 => {
                let a = &args[1];
                if self.scenes.iter().any(|s| s.id == *a) {
                    self.choose(cx, &format!("{SCENE}{a}"));
                } else if fit::kind(a).is_some() {
                    self.add(cx, vec![a.clone()]);
                    self.choose(cx, a);
                }
            }
            _ => cx.show_main(Some(ID)),
        }
        cx.repaint_all();
    }
    fn notice(&mut self, cx: &Cx) {
        cx.show_main(Some(ID));
    }
    fn menu_items(&self) -> Vec<String> {
        if self.moves() {
            vec![if self.paused { "Resume wallpaper" } else { "Pause wallpaper" }.into()]
        } else {
            vec![]
        }
    }
    fn menu(&mut self, cx: &Cx, _: usize) {
        self.pause(cx, !self.paused);
    }
    fn desktop_changed(&mut self, cx: &Cx) {
        if !self.saved.on || cx.still() || self.demo {
            return;
        }
        if (self.screen, self.screens) != (main_size(), lh_os::util::monitors().len()) {
            // The still has to fit the new screens.
            self.showing = None;
            self.apply(cx);
        }
        let accent = self.uses_accent();
        let d = self.desk(cx);
        d.ask(Job::Look);
        if accent {
            d.ask(Job::Accent);
        }
    }
    fn demo(&mut self) {
        self.demo = true;
        self.load_scenes();
        self.saved = Saved { on: true, current: format!("{SCENE}lighthouse"), files: [r"C:\Videos\Evening train.mp4", r"C:\Pictures\Harbour.jpg", r"C:\Pictures\Campfire.gif"].map(String::from).to_vec(), ..Default::default() };
        for (f, a, b, sun) in [(0, 0x2b3a67, 0xf2a65a, (0.62, 0.55)), (1, 0x5aa9c9, 0xf4d9a8, (0.3, 0.35)), (2, 0x1b1530, 0xc4502e, (0.5, 0.72))] {
            let p = thumbs::gradient(a, b, sun);
            self.thumbs.insert(self.saved.files[f].clone(), Thumb::Here(Bitmap::new(p.w, p.h, p.bgra)));
        }
        for s in &self.scenes {
            if let Some(p) = thumbs::own(&s.id) {
                self.thumbs.insert(format!("{SCENE}{}", s.id), Thumb::Here(Bitmap::new(p.w, p.h, p.bgra)));
            }
        }
    }
    fn stop(&mut self, cx: &Cx) {
        if cx.still() || self.demo {
            return;
        }
        self.stop_host(Some(Duration::from_secs(4)));
        if self.desk.is_some() || desk::unfinished() {
            self.desk(cx).back_now();
        }
    }
}
