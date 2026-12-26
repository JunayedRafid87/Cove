//! What must not hold up typing: looking through the files, reading icons, opening things.
use crate::index::Hit;
use crate::indexer::{today, Shared};
use crate::rank::{Act, What};
use lh_kit::Waker;
use lh_os::image::Pixels;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(Default)]
struct Desk {
    asked: Mutex<Option<String>>,
    bell: Condvar,
    /// Goes up with every question, so that an old one can be dropped half way.
    turn: AtomicU64,
    found: Mutex<Option<(String, Vec<Hit>)>>,
}
/// Looks through the files; only the newest question counts.
pub struct Searcher(Arc<Desk>);
impl Searcher {
    pub fn start(files: Arc<Shared>, waker: Waker) -> Searcher {
        let d = Arc::new(Desk::default());
        let k = d.clone();
        lh_os::util::thread("find-files", move || loop {
            let (q, turn) = {
                let mut a = k.asked.lock().unwrap();
                while a.is_none() {
                    a = k.bell.wait(a).unwrap();
                }
                (a.take().unwrap(), k.turn.load(Ordering::Relaxed))
            };
            let old = || k.turn.load(Ordering::Relaxed) != turn;
            let mut hits = files.index.read().unwrap().search(&q, 8, today(), &old);
            // A path that was typed or pasted.
            let p = q.trim().trim_matches('"');
            if p.len() > 2 && p.as_bytes()[1] == b':' && !old() {
                if let Ok(m) = std::fs::metadata(p) {
                    let p = p.replace('/', "\\");
                    let name = p.trim_end_matches('\\').rsplit('\\').next().unwrap_or(&p).to_string();
                    hits.retain(|h| h.path != p);
                    hits.insert(0, Hit { path: p, name, folder: m.is_dir(), score: 1500 });
                }
            }
            if !old() {
                *k.found.lock().unwrap() = Some((q, hits));
                waker.wake();
            }
        });
        Searcher(d)
    }
    pub fn ask(&self, q: &str) {
        let mut a = self.0.asked.lock().unwrap();
        self.0.turn.fetch_add(1, Ordering::Relaxed);
        *a = Some(q.into());
        self.0.bell.notify_one();
    }
    pub fn take(&self) -> Option<(String, Vec<Hit>)> {
        self.0.found.lock().unwrap().take()
    }
}

/// Reads icons one after the other.
pub struct Icons {
    ask: Sender<(String, String, i32)>,
    got: Receiver<(String, Option<Pixels>)>,
}
impl Icons {
    pub fn start(waker: Waker) -> Icons {
        let (ask, asked) = channel::<(String, String, i32)>();
        let (give, got) = channel();
        lh_os::util::thread("find-icons", move || {
            for (key, id, px) in asked {
                let _ = give.send((key, lh_os::apps::icon(&id, px)));
                waker.wake();
            }
        });
        Icons { ask, got }
    }
    /// `key` is what it is kept under, `id` what the shell knows it by.
    pub fn ask(&self, key: String, id: String, px: i32) {
        let _ = self.ask.send((key, id, px));
    }
    pub fn take(&self) -> Vec<(String, Option<Pixels>)> {
        self.got.try_iter().collect()
    }
}

/// How something is to be opened.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    Open,
    Admin,
    /// Show it in its folder.
    Reveal,
}

fn shell(verb: &str, target: &str, args: &str, dir: &str) -> Result<()> {
    let (verb, target, args, dir) = (HSTRING::from(verb), HSTRING::from(target), HSTRING::from(args), HSTRING::from(dir));
    unsafe {
        ShellExecuteExW(&mut SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // The thread ends right after this, so everything has to be done by then.
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(target.as_ptr()),
            lpParameters: PCWSTR(args.as_ptr()),
            lpDirectory: PCWSTR(dir.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        })
    }
}
fn folder_of(p: &str) -> &str {
    p.rsplit_once('\\').map_or("", |x| x.0)
}
fn open(w: &What, how: How) -> Result<()> {
    if let (How::Reveal, Some(p)) = (how, w.path()) {
        return shell("open", "explorer.exe", &format!("/select,\"{p}\""), "");
    }
    match w {
        What::App(id, target) => {
            let direct = id.contains("://") || id.contains(":\\");
            let known = if direct { id.clone() } else { format!("shell:AppsFolder\\{id}") };
            if how == How::Admin {
                // The program itself where there is one: its shortcut may not know how.
                return if target.to_lowercase().ends_with(".exe") { shell("runas", target, "", folder_of(target)) } else { shell("runas", &known, "", "") };
            }
            shell("open", &known, "", "")
        }
        What::File(p) => shell("open", p, "", folder_of(p)).or_else(|e| {
            // Nothing opens such files yet: let Windows ask.
            if e.code() == ERROR_NO_ASSOCIATION.to_hresult() {
                shell("openas", p, "", folder_of(p))
            } else {
                Err(e)
            }
        }),
        What::Folder(p) => shell("open", p, "", ""),
        What::Page(p) => {
            // Only the tools have arguments; links have no spaces.
            let (file, args) = p.split_once(' ').unwrap_or((p, ""));
            let file = if file.ends_with(".cpl") { ("control.exe", file) } else { (file, args) };
            shell(if how == How::Admin { "runas" } else { "open" }, file.0, file.1, "")
        }
        What::Web(url) => shell("open", url, "", ""),
        What::Do(a) => {
            use lh_os::util::session;
            match a {
                Act::Lock => session::lock(),
                Act::Sleep => session::sleep(),
                Act::SignOut => session::sign_out(),
                Act::Restart => session::restart(),
                Act::ShutDown => session::shut_down(),
                Act::EmptyBin => unsafe {
                    // Says so as well when there was nothing in it.
                    let _ = SHEmptyRecycleBinW(None, None, SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI);
                },
            }
            Ok(())
        }
        What::Copy(_) => Ok(()),
    }
}
/// Open it on a thread of its own; `done` hears whether it went well.
pub fn start(w: What, how: How, done: impl FnOnce(bool) + Send + 'static) {
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let r = open(&w, how);
        // Thought better of it when Windows asked: nothing to tell.
        done(r.is_ok() || r.is_err_and(|e| e.code() == ERROR_CANCELLED.to_hresult()));
    });
}
