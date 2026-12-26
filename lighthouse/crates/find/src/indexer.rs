//! Keeps the index: read from disk, made anew in the quiet, and kept fresh by what Windows says has changed.
use crate::index::{boring, outermost, Found, Index};
use lh_kit::{store, Waker};
use std::collections::{HashMap, HashSet};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::*;
use windows::Win32::UI::Shell::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub count: usize,
    pub busy: bool,
}
#[derive(Default)]
pub struct Shared {
    pub index: RwLock<Index>,
    pub status: Mutex<Status>,
    /// What to look through; None for nothing at all.
    wanted: Mutex<Option<Vec<String>>>,
}
/// The way to the thread. It lives as long as the program.
pub struct Indexer {
    pub shared: Arc<Shared>,
    port: isize,
}
const WANTED: usize = usize::MAX;

impl Indexer {
    pub fn start(folders: Option<Vec<String>>, waker: Waker) -> Indexer {
        let shared = Arc::new(Shared { wanted: Mutex::new(folders), ..Default::default() });
        let port = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) }.unwrap_or_default().0 as isize;
        let s = shared.clone();
        lh_os::util::thread("find-index", move || Work { shared: s, port, waker, watches: HashMap::new(), next: 0 }.run());
        Indexer { shared, port }
    }
    pub fn want(&self, folders: Option<Vec<String>>) {
        *self.shared.wanted.lock().unwrap() = folders;
        unsafe {
            let _ = PostQueuedCompletionStatus(HANDLE(self.port as _), 0, WANTED, None);
        }
    }
}

pub fn file() -> PathBuf {
    store::dir().join("find-files.bin")
}
pub fn today() -> u16 {
    (lh_os::util::now() / 86400) as u16
}
fn known(id: &GUID) -> Option<String> {
    unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok().map(lh_os::util::take) }
}
/// The user's own folders, wherever they were moved to.
fn own() -> Vec<String> {
    [&FOLDERID_Profile, &FOLDERID_Desktop, &FOLDERID_Documents, &FOLDERID_Downloads, &FOLDERID_Pictures, &FOLDERID_Music, &FOLDERID_Videos].into_iter().filter_map(known).collect()
}
/// What is in a folder, without what is hidden, belongs to the system or would lead elsewhere.
fn list(dir: &Path) -> Vec<Found> {
    let Ok(d) = std::fs::read_dir(dir) else { return vec![] };
    let mut out = vec![];
    for e in d.flatten() {
        // Both come with the listing and cost nothing more.
        let (Ok(m), Ok(t)) = (e.metadata(), e.file_type()) else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        if m.file_attributes() & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0 || t.is_symlink() || name.starts_with('.') || t.is_dir() && (boring(&name) || is_windows(&dir.join(&name))) {
            continue;
        }
        // From tenths of microseconds since 1601 to days since 1970.
        let day = (m.last_write_time() / 864_000_000_000).saturating_sub(134_774) as u16;
        out.push(Found { name, folder: t.is_dir(), day });
    }
    out
}
fn is_windows(p: &Path) -> bool {
    std::env::var_os("SystemRoot").is_some_and(|w| p.as_os_str().eq_ignore_ascii_case(&w))
}

/// One folder that Windows watches for us. It must stay where it is until Windows is done with it.
struct Watch {
    dir: HANDLE,
    path: PathBuf,
    deep: bool,
    o: OVERLAPPED,
    buf: Box<[u32; 4096]>,
}
impl Watch {
    fn open(path: &Path, deep: bool, port: isize, key: usize) -> Option<Box<Watch>> {
        unsafe {
            let how = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED;
            let dir = CreateFileW(&HSTRING::from(path.as_os_str()), FILE_LIST_DIRECTORY.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, how, None).ok()?;
            let mut w = Box::new(Watch { dir, path: path.into(), deep, o: Default::default(), buf: Box::new([0; 4096]) });
            if CreateIoCompletionPort(dir, Some(HANDLE(port as _)), key, 0).is_err() || !w.listen() {
                let _ = CloseHandle(dir);
                return None;
            }
            Some(w)
        }
    }
    fn listen(&mut self) -> bool {
        self.o = Default::default();
        unsafe { ReadDirectoryChangesW(self.dir, self.buf.as_mut_ptr() as _, size_of_val(&*self.buf) as u32, self.deep, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME, None, Some(&mut self.o), None) }.is_ok()
    }
    /// The folders in which something came or went.
    fn read(&self, bytes: usize, out: &mut HashSet<PathBuf>) {
        let b = unsafe { std::slice::from_raw_parts(self.buf.as_ptr() as *const u8, bytes.min(size_of_val(&*self.buf))) };
        let u = |i: usize| b.get(i..i + 4).map_or(0, |x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize);
        let mut at = 0;
        loop {
            let name = b.get(at + 12..at + 12 + u(at + 8)).unwrap_or_default();
            let name = String::from_utf16_lossy(&name.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>());
            let p = Path::new(&name);
            let up = p.parent().unwrap_or(Path::new(""));
            if !name.is_empty() && !up.iter().any(|c| boring(&c.to_string_lossy())) {
                out.insert(if up.as_os_str().is_empty() { self.path.clone() } else { self.path.join(up) });
            }
            match u(at) {
                0 => break,
                n => at += n,
            }
        }
    }
}

struct Work {
    shared: Arc<Shared>,
    port: isize,
    waker: Waker,
    /// Closed ones have no valid handle and only wait for Windows to let go.
    watches: HashMap<usize, (Box<Watch>, bool)>,
    next: usize,
}
impl Work {
    fn status(&self, busy: bool) {
        let s = Status { count: self.shared.index.read().unwrap().len(), busy };
        if std::mem::replace(&mut *self.shared.status.lock().unwrap(), s.clone()) != s {
            self.waker.wake();
        }
    }
    fn run(mut self) {
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
        let mut roots = self.roots();
        if !roots.is_empty() {
            if let Some(i) = std::fs::read(file()).ok().and_then(|b| Index::load(&b)).filter(|i| i.roots() == roots) {
                *self.shared.index.write().unwrap() = i;
            }
        }
        // What was saved will do for now; Windows has enough to start.
        let known = !self.shared.index.read().unwrap().is_empty();
        self.status(!known && !roots.is_empty());
        self.watch(&roots);
        const SETTLE: Duration = Duration::from_secs(2);
        const AGAIN: Duration = Duration::from_secs(12 * 3600);
        let mut whole = Some(Instant::now() + if known { Duration::from_secs(20) } else { Duration::ZERO });
        let mut dirty: HashSet<PathBuf> = HashSet::new();
        let mut since = Instant::now();
        loop {
            let now = Instant::now();
            if whole.is_some_and(|t| t <= now) {
                dirty.clear();
                // First the watching, so that nothing is missed in between; new folders are watched from here on.
                self.watch(&roots);
                self.rebuild(&roots);
                whole = Some(Instant::now() + AGAIN);
                continue;
            }
            let wait = if dirty.is_empty() { whole.map_or(AGAIN, |t| t - now) } else { SETTLE };
            let (mut n, mut key, mut o) = (0u32, 0usize, std::ptr::null_mut());
            let r = unsafe { GetQueuedCompletionStatus(HANDLE(self.port as _), &mut n, &mut key, &mut o, wait.as_millis() as u32 + 1) };
            if key == WANTED {
                let new = self.roots();
                if new != roots {
                    roots = new;
                    whole = Some(Instant::now());
                    dirty.clear();
                }
                continue;
            }
            if !o.is_null() {
                let Some((w, open)) = self.watches.get_mut(&key) else { continue };
                if !*open || r.is_err() {
                    if *open {
                        // The folder is gone, or its drive.
                        unsafe {
                            let _ = CloseHandle(w.dir);
                        }
                    }
                    self.watches.remove(&key);
                    continue;
                }
                if dirty.is_empty() {
                    since = Instant::now();
                }
                if n == 0 {
                    // More happened than fits.
                    whole = whole.min(Some(Instant::now() + Duration::from_secs(30)));
                } else {
                    w.read(n as usize, &mut dirty);
                }
                let path = w.path.clone();
                if !w.listen() {
                    unsafe {
                        let _ = CloseHandle(w.dir);
                    }
                    self.watches.remove(&key);
                    whole = whole.min(Some(Instant::now() + Duration::from_secs(60)));
                    dirty.insert(path);
                }
                if since.elapsed() < SETTLE * 5 {
                    continue;
                }
            }
            if !dirty.is_empty() && !self.refresh(std::mem::take(&mut dirty)) {
                whole = whole.min(Some(Instant::now() + Duration::from_secs(5)));
            }
        }
    }
    fn roots(&self) -> Vec<String> {
        let w = self.shared.wanted.lock().unwrap().clone();
        w.map_or(vec![], |more| outermost(own().into_iter().chain(more).collect()))
    }
    fn rebuild(&mut self, roots: &[String]) {
        if roots.is_empty() {
            *self.shared.index.write().unwrap() = Index::default();
            let _ = std::fs::remove_file(file());
            return self.status(false);
        }
        let first = self.shared.index.read().unwrap().is_empty();
        self.status(first);
        unsafe {
            // Reads only when nobody else wants to.
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
        let mut x = Index::default();
        for r in roots {
            if let Some(i) = x.add_root(r) {
                x.walk(i, r.into(), &mut |p| list(p));
            }
        }
        x.shrink();
        store::write(&file(), &x.save());
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END);
        }
        *self.shared.index.write().unwrap() = x;
        lh_os::util::give_back();
        self.status(false);
    }
    /// Read these folders again. False if there are so many that all of it had better be read.
    fn refresh(&self, dirs: HashSet<PathBuf>) -> bool {
        let mut todo: Vec<PathBuf> = dirs.into_iter().collect();
        todo.sort();
        todo.reverse();
        let mut done = 0;
        while let Some(d) = todo.pop() {
            done += 1;
            if done > 400 {
                return false;
            }
            // Its parent knows if it is gone.
            if d.is_dir() {
                let found = list(&d);
                todo.extend(self.shared.index.write().unwrap().update(&d.to_string_lossy(), found));
            }
        }
        self.status(false);
        !self.shared.index.read().unwrap().stale()
    }
    fn watch(&mut self, roots: &[String]) {
        for (w, open) in self.watches.values_mut().filter(|w| w.1) {
            *open = false;
            unsafe {
                let _ = CancelIoEx(w.dir, None);
                let _ = CloseHandle(w.dir);
            }
        }
        let noisy = std::env::var("USERPROFILE").unwrap_or_default().to_lowercase();
        for r in roots {
            self.watch_one(Path::new(r), &noisy, 0);
        }
    }
    /// A folder with everything below it. Programs write to AppData all the time, so what is around
    /// that is watched piece by piece.
    fn watch_one(&mut self, p: &Path, noisy: &str, depth: u32) {
        let low = p.to_string_lossy().to_lowercase();
        let around = depth < 4 && !noisy.is_empty() && format!("{noisy}\\").starts_with(&format!("{}\\", low.trim_end_matches('\\')));
        if self.watches.len() < 200 {
            self.next += 1;
            if let Some(w) = Watch::open(p, !around, self.port, self.next) {
                self.watches.insert(self.next, (w, true));
            }
        }
        if around {
            for f in list(p).into_iter().filter(|f| f.folder) {
                self.watch_one(&p.join(f.name), noisy, depth + 1);
            }
        }
    }
}
