//! Windows' own wallpaper: a still of ours takes its place, and later the original comes back.
//! Everything happens on one thread, one after the other, as Explorer can take its time.
use crate::fit;
use crate::original::{Desktop, Kept, Screen};
use lh_kit::store;
use lh_os::image::{self, Pixels};
use lh_os::util::take;
use smooth_shapes::color::{accent, vivid};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::COLORREF;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

pub enum Job {
    /// Show this; `key` names it, so that the same still is not set twice. Only on the main screen?
    Still(Pixels, String, bool),
    /// A picture that does not move needs nothing but Windows itself: file, size of the screen, all of it?, key, main screen only?
    Picture(String, (u32, u32), bool, String, bool),
    /// Put the original back.
    Back(Option<Sender<()>>),
    /// Something changed about the desktop: was it the user?
    Look,
    /// The accent colour of the original, for scenes that use it.
    Accent,
}
pub enum Told {
    /// The user chose another wallpaper in Windows.
    Replaced,
    Failed(String),
    Accent([f32; 3]),
}

pub fn folder() -> PathBuf {
    store::dir().join("walls")
}
const NOTE: &str = "walls-original";

pub struct Desk(Sender<Job>);
impl Desk {
    pub fn start(tell: impl Fn(Told) + Send + 'static) -> Desk {
        let (tx, rx) = channel();
        lh_os::util::thread("walls-desk", move || {
            while let Ok(j) = rx.recv() {
                work(j, &tell);
            }
        });
        Desk(tx)
    }
    pub fn ask(&self, j: Job) {
        let _ = self.0.send(j);
    }
    /// Put the original back and wait for it, but not forever.
    pub fn back_now(&self) {
        let (tx, rx) = channel();
        self.ask(Job::Back(Some(tx)));
        let _ = rx.recv_timeout(Duration::from_secs(5));
    }
}

fn open() -> Result<IDesktopWallpaper> {
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}
fn names(a: &IShellItemArray) -> Vec<String> {
    unsafe { (0..a.GetCount().unwrap_or(0).min(500)).filter_map(|i| Some(take(a.GetItemAt(i).ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?))).collect() }
}
fn read(d: &IDesktopWallpaper) -> Result<Desktop> {
    unsafe {
        let mut o = Desktop { position: d.GetPosition().map_or(4, |p| p.0), colour: d.GetBackgroundColor().map_or(0, |c| c.0), ..Default::default() };
        o.picture = d.GetWallpaper(PCWSTR::null()).map(take).unwrap_or_default();
        for i in 0..d.GetMonitorDevicePathCount()? {
            let Ok(m) = d.GetMonitorDevicePathAt(i) else { continue };
            let picture = d.GetWallpaper(PCWSTR(m.0)).map(take).unwrap_or_default();
            let id = take(m);
            if !id.is_empty() {
                o.screens.push(Screen { id, picture });
            }
        }
        // The common name is empty when screens differ; with one screen that is the same thing.
        if o.picture.is_empty() && !o.screens.is_empty() && o.screens.iter().all(|s| s.picture == o.screens[0].picture) {
            o.picture = o.screens[0].picture.clone();
        }
        if d.GetStatus().is_ok_and(|s| s.0 & DSS_SLIDESHOW.0 != 0) {
            o.slides = d.GetSlideshow().map(|a| names(&a)).unwrap_or_default();
        }
        Ok(o)
    }
}
fn put_back(d: &IDesktopWallpaper, o: &Desktop) -> Result<()> {
    unsafe {
        let _ = d.SetPosition(DESKTOP_WALLPAPER_POSITION(o.position));
        let _ = d.SetBackgroundColor(COLORREF(o.colour));
        if !o.slides.is_empty() {
            let ids: Vec<*mut Common::ITEMIDLIST> = o.slides.iter().map(|p| ILCreateFromPathW(&HSTRING::from(p.as_str()))).filter(|p| !p.is_null()).collect();
            let list: Vec<*const Common::ITEMIDLIST> = ids.iter().map(|p| *p as *const _).collect();
            let done = SHCreateShellItemArrayFromIDLists(&list).and_then(|a| d.SetSlideshow(&a));
            ids.iter().for_each(|p| ILFree(Some(*p)));
            if done.is_ok() {
                return Ok(());
            }
        }
        if !o.picture.is_empty() || o.screens.iter().all(|s| s.picture.is_empty()) {
            // An empty name stands for the plain colour.
            return d.SetWallpaper(PCWSTR::null(), &HSTRING::from(o.picture.as_str()));
        }
        let mut last = Ok(());
        for s in &o.screens {
            if let Err(e) = d.SetWallpaper(&HSTRING::from(s.id.as_str()), &HSTRING::from(s.picture.as_str())) {
                last = Err(e);
            }
        }
        last
    }
}
/// The device path of the main screen: the one at the corner of the desktop.
fn main_screen(d: &IDesktopWallpaper) -> Option<String> {
    unsafe {
        (0..d.GetMonitorDevicePathCount().ok()?).filter_map(|i| d.GetMonitorDevicePathAt(i).ok()).map(take).find(|id| d.GetMonitorRECT(&HSTRING::from(id.as_str())).is_ok_and(|r| r.left == 0 && r.top == 0 && r.right > 0))
    }
}

/// Set a still. The note about the original is written first, and nothing is changed if that fails.
fn set(p: &Pixels, key: &str, one: bool) -> std::result::Result<(), String> {
    let dir = folder();
    let here = dir.to_string_lossy().into_owned();
    let name = format!("still-{}.png", &lh_os::util::sha256(format!("{key} {}x{}", p.w, p.h).as_bytes())[..16]);
    let file = dir.join(&name);
    let _ = std::fs::create_dir_all(&dir);
    let d = open().map_err(|e| e.message())?;
    let now = read(&d).map_err(|e| e.message())?;
    let mut k: Kept = store::load(NOTE);
    if k.before(&now, &here) {
        k.still.clear();
        store::save(NOTE, &k);
        if store::load::<Kept>(NOTE) != k {
            return Err("The wallpaper of Windows was left alone: the note about it could not be saved.".into());
        }
    }
    let path = file.to_string_lossy().into_owned();
    let same = |s: &str| s.eq_ignore_ascii_case(&path);
    let shows = |n: &Desktop| if one { n.screens.iter().any(|s| same(&s.picture)) || same(&n.picture) } else { same(&n.picture) };
    if !(file.is_file() && shows(&now)) {
        image::save_png(&file, p).map_err(|e| format!("The still could not be saved: {}", e.message()))?;
        unsafe {
            let _ = d.SetPosition(DWPOS_FILL);
            let screen = one.then(|| main_screen(&d)).flatten().map(HSTRING::from);
            if one && !k.original.as_ref().is_some_and(|o| o.screens.len() < 2) {
                // Other screens go back to what they had, should they have shown a still before.
                if let Some(o) = &k.original {
                    for s in o.screens.iter().filter(|s| screen.as_ref().is_some_and(|m| *m != s.id.as_str())) {
                        let _ = d.SetWallpaper(&HSTRING::from(s.id.as_str()), &HSTRING::from(s.picture.as_str()));
                    }
                }
            }
            d.SetWallpaper(screen.as_ref().map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr())), &HSTRING::from(path.as_str())).map_err(|e| e.message())?;
        }
    }
    // Only what Windows then says it shows counts as ours being there.
    k.still = if read(&d).is_ok_and(|n| shows(&n)) { path } else { String::new() };
    store::save(NOTE, &k);
    // Older stills are of no more use.
    for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let n = f.file_name().to_string_lossy().into_owned();
        if n.starts_with("still-") && n != name {
            let _ = std::fs::remove_file(f.path());
        }
    }
    Ok(())
}
fn back() -> Result<()> {
    let mut k: Kept = store::load(NOTE);
    if k.original.is_none() {
        return Ok(());
    }
    let d = open()?;
    let now = read(&d)?;
    if let Some(o) = k.back(&now, &folder().to_string_lossy()) {
        put_back(&d, o)?;
    }
    k = Kept::default();
    store::save(NOTE, &k);
    Ok(())
}
/// The original is remembered although nothing of ours should be there: the last run ended badly.
pub fn unfinished() -> bool {
    store::load::<Kept>(NOTE).original.is_some()
}

fn whole(path: &str, size: (u32, u32), all: bool) -> Result<Pixels> {
    let i = image::load(path, size.0.max(size.1) * 2)?;
    if !all {
        return Ok(lh_os::wallpaper::pixels(&lh_os::wallpaper::Picture::File(path.into()), size.0, size.1));
    }
    let at = fit::contain((i.w, i.h), size);
    let (w, h) = ((at.2 - at.0).max(1) as u32, (at.3 - at.1).max(1) as u32);
    let small = if w <= i.w && h <= i.h { i.shrink(w, h) } else { lh_os::wallpaper::pixels(&lh_os::wallpaper::Picture::File(path.into()), w, h) };
    let mut out = Pixels { w: size.0, h: size.1, bgra: [0, 0, 0, 255].repeat((size.0 * size.1) as usize) };
    for y in 0..small.h.min(size.1) as usize {
        let to = ((y + at.1.max(0) as usize) * size.0 as usize + at.0.max(0) as usize) * 4;
        let n = small.w.min(size.0) as usize * 4;
        if let Some(row) = out.bgra.get_mut(to..to + n) {
            row.copy_from_slice(&small.bgra[y * small.w as usize * 4..][..n]);
        }
    }
    Ok(out)
}

/// Not from what is shown now: that is made of the colour itself, and would drift.
fn original_accent() -> [f32; 3] {
    let style: lh_kit::app::Style = store::load("style");
    let chosen = lh_kit::Color::parse(&style.accent);
    let c = chosen.map(vivid).unwrap_or_else(|| {
        let k: Kept = store::load(NOTE);
        let o = k.original.or_else(|| read(&open().ok()?).ok()).unwrap_or_default();
        let p = if o.picture.is_empty() { o.screens.first().map(|s| s.picture.clone()).unwrap_or_default() } else { o.picture };
        let found = Some(p).filter(|p| Path::new(p).is_file()).and_then(|p| image::load(&p, 96).ok()).and_then(|i| accent(&i.rgba()));
        found.unwrap_or_else(|| vivid(lh_kit::rgb(0xe8955a)))
    });
    [c.r, c.g, c.b]
}

fn work(j: Job, tell: &impl Fn(Told)) {
    match j {
        Job::Still(p, key, one) => {
            if let Err(e) = set(&p, &key, one) {
                tell(Told::Failed(e));
            }
        }
        Job::Picture(path, size, all, key, one) => {
            let r = whole(&path, size, all).map_err(|_| "The picture cannot be read.".to_string()).and_then(|p| set(&p, &key, one));
            if let Err(e) = r {
                tell(Told::Failed(e));
            }
        }
        Job::Back(done) => {
            let _ = back();
            if let Some(d) = done {
                let _ = d.send(());
            }
        }
        Job::Look => {
            let k: Kept = store::load(NOTE);
            if !k.still.is_empty() && open().and_then(|d| read(&d)).is_ok_and(|n| k.replaced(&n, &folder().to_string_lossy())) {
                tell(Told::Replaced);
            }
        }
        Job::Accent => tell(Told::Accent(original_accent())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_whole_picture_gets_black_beside_it() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let f = std::env::temp_dir().join("lh-walls-tall.png");
        image::save_png(&f, &Pixels { w: 10, h: 40, bgra: vec![255; 1600] }).unwrap();
        for size in [(40, 20), (160, 80)] {
            let p = whole(&f.to_string_lossy(), size, true).unwrap();
            assert_eq!((p.w, p.h), size);
            let mid = (size.1 / 2 * size.0) as usize * 4;
            assert_eq!(p.bgra[mid], 0);
            assert_eq!(p.bgra[mid + size.0 as usize / 2 * 4], 255);
        }
    }
}
