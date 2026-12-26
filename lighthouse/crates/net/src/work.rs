//! The thread that measures, and what it shares with the page.
use crate::logic::{self, share, ByPid, Conn, Hint, History, ALL, SYSTEM};
use crate::sys::{self, Adapters, Info, Proc, Processes, Tables};
use crate::{fire, helper};
use lh_kit::{store, Waker};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Seconds of the live chart.
pub const SPAN: usize = 180;
const LOOKED_AT: Duration = Duration::from_secs(1);
const ALONE: Duration = Duration::from_secs(10);
const SAVE: Duration = Duration::from_secs(300);
/// Nothing is news before Lighthouse has seen what is usual here.
pub const LEARN: i64 = 24 * 3600;

pub type Ring = VecDeque<(f32, f32)>;
fn push(r: &mut Ring, v: (f32, f32), times: usize) {
    for _ in 0..times.min(SPAN + 2) {
        r.push_back(v);
    }
    while r.len() > SPAN + 2 {
        r.pop_front();
    }
}
#[derive(Clone, Debug, Default)]
pub struct Live {
    /// Bytes per second, down and up, and the same without the jumps, for the order of the list.
    pub now: (f32, f32),
    pub calm: f32,
    pub conns: u32,
    /// Has connections of the kind that Windows gives no address for.
    pub vague: bool,
    pub ring: Ring,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Remote {
    pub to: IpAddr,
    pub port: u16,
    pub count: u32,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Exact {
    #[default]
    Off,
    /// The user is being asked, or the helper starts.
    Asking,
    On,
}
#[derive(Default)]
pub struct Shared {
    pub total: Live,
    /// When the last value was added to the rings.
    pub at: Option<Instant>,
    pub apps: HashMap<String, Live>,
    pub hist: History,
    pub hour: i64,
    pub info: HashMap<String, Info>,
    /// Connections of the program whose details are open.
    pub remotes: Vec<Remote>,
    /// Names of addresses; None while or when there is none.
    pub hosts: HashMap<IpAddr, Option<String>>,
    looking: bool,
    pub exact: Exact,
    counts: ByPid,
    pub blocked: Vec<String>,
    /// False when the firewall is off here, so that blocking does nothing.
    pub firewall: bool,
    /// The program whose rule is being changed.
    pub busy: Option<String>,
    /// One sentence for the user, about what did not work.
    pub trouble: String,
    /// Programs to tell the user about: path and name.
    pub tell: Vec<(String, String)>,
    /// Not on disk yet.
    dirty: bool,
}
pub type Common = Arc<Mutex<Shared>>;
pub fn lock(c: &Common) -> MutexGuard<'_, Shared> {
    c.lock().unwrap_or_else(|e| e.into_inner())
}

pub enum Msg {
    Shown(bool),
    /// The program whose details are open.
    Open(Option<String>),
}

fn file() -> PathBuf {
    store::dir().join("net-history.json")
}
pub fn load() -> History {
    let mut h: History = smooth_core::store::load(&file());
    if h.since == 0 {
        h.since = lh_os::util::now();
    }
    h
}
pub fn save(c: &Common) {
    let s = {
        let mut c = lock(c);
        if !std::mem::take(&mut c.dirty) {
            return;
        }
        serde_json::to_vec(&c.hist)
    };
    if let Ok(s) = s {
        store::write(&file(), &s);
    }
}
impl Shared {
    /// The history was changed by hand.
    pub fn touch(&mut self) {
        self.dirty = true;
    }
}

struct Worker {
    common: Common,
    adapters: Adapters,
    tables: Tables,
    processes: Processes,
    tcp: Vec<Conn>,
    udp: BTreeSet<u32>,
    before: HashMap<u32, Proc>,
    procs: HashMap<u32, Proc>,
    /// Who had connections last time: the last bytes of a connection that is closed by now count too.
    talked: HashSet<u32>,
    keys: HashMap<u32, (i64, String)>,
    open: Option<String>,
    last: Instant,
    /// Seconds not yet drawn into the rings.
    rest: f32,
    primed: bool,
    pruned: i64,
}

pub fn run(common: Common, rx: Receiver<Msg>, waker: Waker) {
    let mut w = Worker {
        common,
        adapters: Default::default(),
        tables: Default::default(),
        processes: Default::default(),
        tcp: vec![],
        udp: Default::default(),
        before: Default::default(),
        procs: Default::default(),
        talked: Default::default(),
        keys: Default::default(),
        open: None,
        last: Instant::now(),
        rest: 0.0,
        primed: false,
        pruned: 0,
    };
    let mut shown = false;
    let mut saved = Instant::now();
    let mut next = Instant::now();
    loop {
        match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(Msg::Shown(on)) => {
                shown = on;
                next = Instant::now();
                if !on {
                    lh_os::util::give_back();
                    next += ALONE;
                }
                continue;
            }
            Ok(Msg::Open(k)) => {
                w.open = k;
                w.connections();
                w.names(waker);
                waker.wake();
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        next = Instant::now() + if shown { LOOKED_AT } else { ALONE };
        let news = w.sample();
        if shown || news {
            waker.wake();
        }
        if shown {
            w.connections();
            w.names(waker);
            if w.describe() {
                waker.wake();
            }
        }
        if saved.elapsed() > SAVE {
            saved = Instant::now();
            save(&w.common);
        }
    }
}

impl Worker {
    fn key(&mut self, pid: u32) -> String {
        let created = self.procs.get(&pid).map(|p| p.created);
        match self.keys.get(&pid) {
            Some((c, k)) if created.is_none_or(|n| n == *c) => k.clone(),
            _ => {
                let k = sys::key_of(pid);
                self.keys.insert(pid, (created.unwrap_or(0), k.clone()));
                k
            }
        }
    }
    /// Measure once. True when there is something to tell the user.
    fn sample(&mut self) -> bool {
        let took = self.last.elapsed().as_secs_f32();
        self.last = Instant::now();
        let total = self.adapters.delta();
        self.tables.read(&mut self.tcp, &mut self.udp);
        std::mem::swap(&mut self.before, &mut self.procs);
        self.processes.read(&mut self.procs);
        if !std::mem::replace(&mut self.primed, true) {
            return false;
        }

        // Who may have used the network, by program.
        let mut hints = BTreeMap::<String, (Hint, bool)>::new();
        let mut far = HashSet::new();
        let mut conns = HashMap::<u32, u32>::new();
        for c in &self.tcp {
            *conns.entry(c.pid).or_default() += 1;
            if !logic::is_near(c.to) {
                far.insert(c.pid);
            }
        }
        let now: HashSet<u32> = conns.keys().copied().chain(self.udp.iter().copied()).collect();
        let all: Vec<u32> = now.union(&self.talked).copied().collect();
        let mut met = BTreeSet::new();
        for pid in all {
            let key = self.key(pid);
            if far.contains(&pid) {
                met.insert(key.clone());
            }
            let moved = self.procs.get(&pid).map_or(0, |p| {
                let old = self.before.get(&pid).filter(|o| o.created == p.created).copied().unwrap_or_default();
                // Some programs read their sockets like files; most who move files use files, though.
                p.other.saturating_sub(old.other) + p.files.saturating_sub(old.files) / 16
            });
            let e = hints.entry(key).or_default();
            e.0.moved = e.0.moved.saturating_add(moved);
            e.0.conns += conns.get(&pid).copied().unwrap_or(0);
            e.1 |= self.udp.contains(&pid);
        }
        self.talked = now;

        let counted = {
            let mut c = lock(&self.common);
            (c.exact == Exact::On).then(|| std::mem::take(&mut c.counts))
        };
        let mut used = BTreeMap::<String, (u64, u64)>::new();
        match counted {
            Some(m) => {
                for (pid, (d, u)) in m {
                    let k = self.key(pid);
                    if !met.contains(&k) {
                        met.insert(k.clone());
                    }
                    let e = used.entry(k).or_default();
                    *e = (e.0 + d, e.1 + u);
                }
            }
            None if total == (0, 0) => {}
            None if hints.is_empty() => {
                used.insert(SYSTEM.into(), total);
            }
            None => {
                let h: Vec<Hint> = hints.values().map(|h| h.0).collect();
                used = hints.keys().cloned().zip(share(total, &h)).collect();
            }
        }
        if self.keys.len() > 2000 {
            let procs = &self.procs;
            self.keys.retain(|p, _| procs.contains_key(p));
        }

        // Tell the others.
        let (hour, utc) = (lh_os::util::local_now().div_euclid(3600), lh_os::util::now());
        let rate = |v: (u64, u64)| (v.0 as f32 / took.max(0.2), v.1 as f32 / took.max(0.2));
        self.rest += took;
        let steps = self.rest.round().max(0.0);
        self.rest -= steps;
        let steps = steps as usize;
        let mut c = lock(&self.common);
        let c = &mut *c;
        c.hour = hour;
        if self.pruned != hour {
            self.pruned = hour;
            c.hist.prune(hour);
        }
        c.at = Some(self.last);
        c.total.now = rate(total);
        c.total.conns = self.tcp.len() as u32;
        push(&mut c.total.ring, c.total.now, steps);
        c.hist.add(hour, ALL, total.0, total.1);
        c.dirty |= total != (0, 0);
        for k in hints.keys().chain(used.keys()) {
            if !c.apps.contains_key(k) {
                // Its line starts where those of the others do.
                let ring = std::iter::repeat_n((0.0, 0.0), c.total.ring.len().saturating_sub(steps)).collect();
                c.apps.insert(k.clone(), Live { ring, ..Default::default() });
            }
        }
        for (k, a) in &mut c.apps {
            a.now = rate(used.get(k).copied().unwrap_or_default());
            a.calm += (a.now.0 + a.now.1 - a.calm) * (took / 6.0).min(1.0);
            (a.conns, a.vague) = hints.get(k).map_or((0, false), |h| (h.0.conns, h.1));
            push(&mut a.ring, a.now, steps);
        }
        c.apps.retain(|_, a| a.conns > 0 || a.ring.iter().any(|v| v.0 + v.1 > 0.0));
        for (k, (d, u)) in &used {
            c.hist.add(hour, k, *d, *u);
        }
        let quiet = utc - c.hist.since < LEARN;
        let mut tell = vec![];
        for k in met.iter().filter(|k| !k.starts_with('*')) {
            if c.hist.meet(k, utc, quiet) {
                c.dirty = true;
                tell.push(k.clone());
            }
        }
        let news = !tell.is_empty();
        for k in tell {
            let n = sys::name(&k).0;
            c.tell.push((k, n));
        }
        news
    }
    /// What the open program is connected to.
    fn connections(&mut self) {
        let Some(open) = self.open.clone() else {
            lock(&self.common).remotes.clear();
            return;
        };
        let mut out: Vec<Remote> = vec![];
        for c in std::mem::take(&mut self.tcp) {
            if self.key(c.pid) == open {
                match out.iter_mut().find(|r| r.to == c.to && r.port == c.port) {
                    Some(r) => r.count += 1,
                    None => out.push(Remote { to: c.to, port: c.port, count: 1 }),
                }
            }
            self.tcp.push(c);
        }
        out.sort_by_key(|r| (logic::is_near(r.to), r.to, r.port));
        lock(&self.common).remotes = out;
    }
    /// Find names for addresses that have none yet, on a thread: it can take a while.
    fn names(&self, waker: Waker) {
        let mut c = lock(&self.common);
        if c.looking {
            return;
        }
        let ask: Vec<IpAddr> = c.remotes.iter().map(|r| r.to).filter(|a| !logic::is_near(*a) && !c.hosts.contains_key(a)).collect::<BTreeSet<_>>().into_iter().take(40).collect();
        if ask.is_empty() {
            return;
        }
        if c.hosts.len() > 2000 {
            c.hosts.clear();
        }
        c.looking = true;
        for a in &ask {
            c.hosts.insert(*a, None);
        }
        drop(c);
        let common = self.common.clone();
        lh_os::util::thread("names", move || {
            let mut found = HashMap::new();
            sys::remembered(&ask, &mut found);
            let left: Vec<IpAddr> = ask.iter().copied().filter(|a| !found.contains_key(a)).collect();
            lock(&common).hosts.extend(found.into_iter().map(|(a, n)| (a, Some(n))));
            waker.wake();
            for a in left {
                if let Some(n) = sys::look_up(a) {
                    lock(&common).hosts.insert(a, Some(n));
                    waker.wake();
                }
            }
            lock(&common).looking = false;
        });
    }
    /// Names and icons of programs that are new in the list. True when there were any.
    fn describe(&self) -> bool {
        let want: Vec<String> = {
            let c = lock(&self.common);
            let all = c.apps.keys().chain(c.hist.names()).chain(&c.blocked).chain(c.hist.fresh.iter().map(|f| &f.1));
            all.filter(|k| *k != ALL && !c.info.contains_key(*k)).cloned().collect::<BTreeSet<_>>().into_iter().take(40).collect()
        };
        for k in &want {
            let i = sys::info(k);
            lock(&self.common).info.insert(k.clone(), i);
        }
        !want.is_empty()
    }
}

/// Count exactly until `stop` is set, on a thread of its own. The page calls this while it holds
/// `common`, so nothing may be locked here before the thread runs; the same goes for `set_blocked`.
pub fn count(common: Common, stop: Arc<AtomicBool>, waker: Waker) {
    lh_os::util::thread("counting", move || {
        let r = helper::receive(&stop, |m| {
            let mut c = lock(&common);
            match m {
                None => {
                    c.exact = Exact::On;
                    c.counts.clear();
                }
                Some(m) => {
                    for (p, (d, u)) in m {
                        let e = c.counts.entry(p).or_default();
                        *e = (e.0.saturating_add(d), e.1.saturating_add(u));
                    }
                    return;
                }
            }
            drop(c);
            waker.wake();
        });
        let mut c = lock(&common);
        c.exact = Exact::Off;
        c.trouble = r.err().unwrap_or("").into();
        drop(c);
        waker.wake();
        stop.store(true, Ordering::Relaxed);
    });
}

fn read_rules(common: &Common) -> bool {
    match fire::blocked() {
        Ok((b, on)) => {
            let mut c = lock(common);
            (c.blocked, c.firewall) = (b, on);
            true
        }
        Err(_) => false,
    }
}
pub fn rules(common: Common, waker: Waker) {
    lh_os::util::thread("rules", move || {
        if read_rules(&common) {
            waker.wake();
        }
    });
}
/// Block or unblock: Windows asks the user, a copy with rights does it, and we look whether it is so.
pub fn set_blocked(common: Common, path: String, on: bool, waker: Waker) {
    lh_os::util::thread("block", move || {
        let exe = std::env::current_exe().unwrap_or_default();
        let word = if on { "block" } else { "unblock" };
        let mut trouble = "";
        // The user can say no; that needs no words.
        if logic::is_program(&path) && lh_os::util::run(&exe.to_string_lossy(), &format!("--net-helper {word} \"{path}\""), true) {
            trouble = if on { "Windows did not accept the block. Another security program may be in charge." } else { "Windows did not remove the block." };
            for _ in 0..12 {
                std::thread::sleep(Duration::from_millis(400));
                if read_rules(&common) && lock(&common).blocked.iter().any(|b| b.eq_ignore_ascii_case(&path)) == on {
                    trouble = "";
                    break;
                }
            }
        }
        let mut c = lock(&common);
        c.busy = None;
        c.trouble = trouble.into();
        drop(c);
        waker.wake();
    });
}
