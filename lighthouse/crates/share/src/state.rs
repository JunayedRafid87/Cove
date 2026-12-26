//! What is going on, and what can be done. The page and the small windows share it.
use crate::gate::{self, Gate};
use crate::os;
use crate::popup::Popup;
use crate::words::{names, plain, problem, Rate};
use lh_qshare::{Outcome, Quick};
use lh_kit::{store, Bitmap, Cx, Kind, Place, Spec, Waker, WinId};
use rf_nearby::{Config, Nearby, NearbyListener, NetStatus, Offer, Peer, SpeedResult, TransferResult, Visibility};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const EVERYONE: Duration = Duration::from_secs(600);
/// The other side waits three minutes for an answer.
const QUESTION: Duration = Duration::from_secs(182);
const KEPT: usize = 30;
pub const POPUP: (f32, f32) = (384.0, 180.0);

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Listen for devices nearby. Nothing happens on the network without it.
    pub on: bool,
    /// Empty: the name of the PC.
    pub name: String,
    /// Empty: `Lighthouse` in Downloads.
    pub folder: String,
    /// Take files of paired devices without asking.
    pub trust: bool,
    /// Android phones may see this PC in their Quick Share, for as long as sharing is on.
    pub quick: bool,
    /// The small target on the desktop, and where it was put.
    pub target: bool,
    pub target_at: Option<(i32, i32)>,
}
impl Default for Settings {
    fn default() -> Self {
        Settings { on: false, name: String::new(), folder: String::new(), trust: false, quick: true, target: false, target_at: None }
    }
}
impl Settings {
    pub fn shown_name(&self) -> String {
        let n = self.name.trim();
        if n.is_empty() { std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".into()) } else { n.into() }
    }
    pub fn inbox(&self) -> PathBuf {
        if self.folder.is_empty() { os::downloads().join("Lighthouse") } else { self.folder.clone().into() }
    }
}

pub enum Near {
    Started(Result<Arc<Nearby>, String>),
    Peers(Vec<Peer>),
    Offer(Offer),
    Receiving(Offer),
    Progress(u64, u64, u64),
    Finished(u64, TransferResult),
    Code(String, String),
    Paired(String, bool),
    Visibility(Visibility),
    Status(NetStatus),
}
/// News of Android's Quick Share.
pub enum QuickNews {
    Started(Result<Arc<Quick>, String>),
    Peers(Vec<lh_qshare::Peer>),
    Offer(lh_qshare::Offer),
    Asked(u64, String),
    Progress(u64, u64, u64),
    Finished(u64, Outcome),
    /// The files that go to a device, without the folders they were in.
    Listed(String, Vec<String>, Vec<String>),
}
struct QuickEar(Tell, u64);
impl QuickEar {
    fn say(&self, n: QuickNews) {
        self.0.say(Ev::Quick(self.1, n));
    }
}
impl lh_qshare::Listener for QuickEar {
    fn peers(&self, p: Vec<lh_qshare::Peer>) {
        self.say(QuickNews::Peers(p));
    }
    fn offer(&self, o: lh_qshare::Offer) {
        self.say(QuickNews::Offer(o));
    }
    fn asked(&self, t: u64, code: String) {
        self.say(QuickNews::Asked(t, code));
    }
    fn progress(&self, t: u64, done: u64, total: u64) {
        self.say(QuickNews::Progress(t, done, total));
    }
    fn finished(&self, t: u64, o: Outcome) {
        self.say(QuickNews::Finished(t, o));
    }
}
pub enum PhoneNews {
    Started(Result<(lh_phone::Server, Vec<(Ipv4Addr, String)>), String>),
    Said(lh_phone::Event),
}
pub enum For {
    Later,
    Device(String),
    Phone,
    Folder,
}
/// News from threads. The number says which start of the service it is from.
pub enum Ev {
    Near(u64, Near),
    Quick(u64, QuickNews),
    Phone(u64, PhoneNews),
    Picked(For, Vec<String>),
    Up(Vec<(String, PathBuf, u64)>),
    /// How it stands with the firewall; `asked` when the user wanted it changed, and None if they then said no.
    Gate { now: Option<Gate>, asked: bool },
}
#[derive(Clone)]
pub struct Tell(pub Sender<Ev>, pub Waker);
impl Tell {
    pub fn say(&self, e: Ev) {
        let _ = self.0.send(e);
        self.1.wake();
    }
}
struct Listener(Tell, u64);
impl Listener {
    fn say(&self, n: Near) {
        self.0.say(Ev::Near(self.1, n));
    }
}
impl NearbyListener for Listener {
    fn peers_changed(&self, p: Vec<Peer>) {
        self.say(Near::Peers(p));
    }
    fn offer(&self, o: Offer) {
        self.say(Near::Offer(o));
    }
    fn receiving(&self, o: Offer) {
        self.say(Near::Receiving(o));
    }
    fn progress(&self, t: u64, done: u64, total: u64) {
        self.say(Near::Progress(t, done, total));
    }
    fn finished(&self, t: u64, r: TransferResult) {
        self.say(Near::Finished(t, r));
    }
    fn pairing_code(&self, peer: String, code: String) {
        self.say(Near::Code(peer, code));
    }
    fn paired(&self, peer: String, ok: bool) {
        self.say(Near::Paired(peer, ok));
    }
    fn visibility_changed(&self, v: Visibility) {
        self.say(Near::Visibility(v));
    }
    fn speed_measured(&self, _: String, _: SpeedResult) {}
    fn status(&self, s: NetStatus) {
        self.say(Near::Status(s));
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Link {
    /// A transfer of rf-nearby.
    Near(u64),
    Phone(u64),
    /// A transfer of Quick Share.
    Quick(u64),
}
#[derive(Clone, PartialEq, Debug)]
pub enum Stage {
    /// We are asked. The number is the one to answer with.
    Asking(u64),
    /// The other side is asked.
    Waiting,
    Going,
    Done,
    Failed(String),
    Cancelled,
}
/// Files on their way, in or out.
pub struct Move {
    pub id: u64,
    pub link: Link,
    pub who: String,
    pub what: String,
    pub files: u64,
    pub total: u64,
    pub done: u64,
    pub incoming: bool,
    pub paired: bool,
    /// Four digits that a phone shows too.
    pub code: Option<String>,
    pub stage: Stage,
    pub paths: Vec<PathBuf>,
    pub rate: Rate,
    pub since: Instant,
    pub win: Option<(WinId, u32)>,
}
impl Move {
    pub fn live(&self) -> bool {
        matches!(self.stage, Stage::Asking(_) | Stage::Waiting | Stage::Going)
    }
}
pub struct Pair {
    pub peer: String,
    pub name: String,
    pub code: String,
    pub since: Instant,
    pub said: bool,
    win: Option<(WinId, u32)>,
}
impl Pair {
    pub fn new(peer: &str, name: &str, code: &str) -> Pair {
        Pair { peer: peer.into(), name: name.into(), code: code.into(), since: Instant::now(), said: false, win: None }
    }
}
#[derive(Clone, PartialEq)]
pub enum Net {
    Off,
    Starting,
    On,
    Failed(String),
}
pub struct Phone {
    pub server: Option<lh_phone::Server>,
    pub url: String,
    pub code: Option<Rc<Bitmap>>,
    pub addresses: Vec<(Ipv4Addr, String)>,
    pub at: Option<Ipv4Addr>,
    /// The device that opened the page.
    pub seen: Option<String>,
}

pub struct State {
    pub set: Settings,
    pub tell: Option<Tell>,
    pub net: Net,
    pub nearby: Option<Arc<Nearby>>,
    near_no: u64,
    pub quick: Option<Arc<Quick>>,
    quick_no: u64,
    /// Devices with Quick Share.
    phones: Vec<Peer>,
    /// Until when phones are called.
    pub calling: Option<Instant>,
    /// When this PC stops being visible to everyone.
    pub until: Option<Instant>,
    pub peers: Vec<Peer>,
    pub trusted: Vec<Peer>,
    /// Files that wait for a device to be chosen.
    pub pending: Vec<String>,
    pub phone_on: bool,
    pub phone: Option<Phone>,
    phone_no: u64,
    /// Put up for the phone, also while the page is off.
    pub up: Vec<(String, PathBuf, u64)>,
    pub moves: Vec<Move>,
    pub pair: Option<Pair>,
    /// The device we started pairing with.
    pub pairing: Option<String>,
    /// Something to say for a while: the words, and whether it is bad.
    pub note: Option<(String, bool, Instant)>,
    /// The newest file that came without a question, for a click on the notice.
    pub last: Option<PathBuf>,
    /// The name the network was last told.
    pub name_told: String,
    /// Whether the firewall lets others in, when that was last looked at, and whether the user is being asked.
    pub gate: Gate,
    gate_at: Option<Instant>,
    looking: bool,
    pub asking: bool,
    pub options: bool,
    pub in_send_to: bool,
    pub target: Option<WinId>,
    next: u64,
}
impl Default for State {
    fn default() -> Self {
        State {
            set: Default::default(),
            tell: None,
            net: Net::Off,
            nearby: None,
            near_no: 0,
            quick: None,
            quick_no: 0,
            phones: vec![],
            calling: None,
            until: None,
            peers: vec![],
            trusted: vec![],
            pending: vec![],
            phone_on: false,
            phone: None,
            phone_no: 0,
            up: vec![],
            moves: vec![],
            pair: None,
            pairing: None,
            note: None,
            last: None,
            name_told: String::new(),
            gate: Gate::Unknown,
            gate_at: None,
            looking: false,
            asking: false,
            options: false,
            in_send_to: false,
            target: None,
            next: 1,
        }
    }
}
pub type Shared = Rc<RefCell<State>>;

impl State {
    pub fn say(&mut self, s: impl Into<String>, bad: bool) {
        self.note = Some((s.into(), bad, Instant::now()));
    }
    pub fn save(&self, cx: &Cx) {
        if !cx.still() {
            store::save("share", &self.set);
        }
    }

    // ---- the firewall ---------------------------------------------------------------------

    /// Look at the firewall now and then while it matters: it can be changed elsewhere, and so can the network.
    pub fn watch_gate(&mut self) {
        let every = Duration::from_secs(if self.gate == Gate::Open { 30 } else { 4 });
        if self.looking || self.asking || self.gate_at.is_some_and(|t| t.elapsed() < every) {
            return;
        }
        let Some(tell) = self.tell.clone() else { return };
        self.looking = true;
        lh_os::util::thread("share-gate", move || tell.say(Ev::Gate { now: Some(gate::look()), asked: false }));
    }
    pub fn open_gate(&mut self) {
        let Some(tell) = self.tell.clone().filter(|_| !self.asking) else { return };
        self.asking = true;
        lh_os::util::thread("share-allow", move || tell.say(Ev::Gate { now: gate::ask(), asked: true }));
    }
    fn gate_news(&mut self, now: Option<Gate>, asked: bool) {
        self.gate_at = Some(Instant::now());
        if asked {
            self.asking = false;
        } else {
            self.looking = false;
        }
        let Some(g) = now else { return };
        self.gate = g;
        if asked && g == Gate::Open {
            self.say("Devices in your network can reach Lighthouse now.", false);
        } else if asked {
            self.say("Windows did not accept that. Another security program may be in charge.", true);
        }
    }

    // ---- devices nearby -------------------------------------------------------------------

    /// Listen and look for others. `seen`: let everyone see this PC for a while.
    pub fn turn_on(&mut self, seen: bool) {
        let Some(tell) = self.tell.clone() else { return };
        self.quick_on();
        self.near_no += 1;
        self.net = Net::Starting;
        self.until = seen.then(|| Instant::now() + EVERYONE);
        let no = self.near_no;
        let cfg = Config {
            name: self.set.shown_name(),
            os: "windows".into(),
            state_dir: store::dir().join("share").to_string_lossy().into_owned(),
            inbox: self.set.inbox().to_string_lossy().into_owned(),
            auto_accept_trusted: self.set.trust,
            port: 0,
            discovery: true,
            everyone_minutes: (EVERYONE.as_secs() / 60) as u32,
            local_only: false,
        };
        lh_os::util::thread("share-start", move || {
            let r = Nearby::start(cfg, Arc::new(Listener(tell.clone(), no))).map_err(|e| e.to_string());
            if let (Ok(n), true) = (&r, seen) {
                n.set_visibility(Visibility::Everyone);
            }
            tell.say(Ev::Near(no, Near::Started(r)));
        });
    }
    /// Close every port and stop its threads.
    pub fn turn_off(&mut self, cx: &Cx, wait: bool) {
        self.quick_off(cx, wait);
        self.near_no += 1;
        self.net = Net::Off;
        self.until = None;
        self.peers.clear();
        self.pairing = None;
        self.end_pair(cx);
        self.drop_moves(cx, |l| matches!(l, Link::Near(_)));
        if let Some(n) = self.nearby.take() {
            if wait {
                n.stop();
            } else {
                lh_os::util::thread("share-stop", move || n.stop());
            }
        }
    }
    /// Start again if it runs: its name or its folder changed.
    pub fn renew(&mut self, cx: &Cx) {
        self.name_told = self.set.name.clone();
        if self.net != Net::Off {
            let seen = self.until.is_some();
            self.turn_off(cx, false);
            self.turn_on(seen);
        }
    }
    pub fn show_to_everyone(&mut self, on: bool) {
        self.until = on.then(|| Instant::now() + EVERYONE);
        if let Some(n) = &self.nearby {
            n.set_visibility(if on { Visibility::Everyone } else { Visibility::Trusted });
        }
    }
    /// Everything that files can be sent to: devices of ours first, then those with Quick Share that are not both.
    pub fn devices(&self) -> Vec<Peer> {
        let both = |p: &&Peer| p.os == "android" || !self.peers.iter().any(|q| q.name == p.name);
        self.peers.iter().chain(self.phones.iter().filter(both)).cloned().collect()
    }

    // ---- Android's Quick Share --------------------------------------------------------------

    pub fn quick_on(&mut self) {
        let Some(tell) = self.tell.clone().filter(|_| self.set.quick) else { return };
        self.quick_no += 1;
        let (no, name) = (self.quick_no, self.set.shown_name());
        lh_os::util::thread("share-quick", move || {
            let r = Quick::start(&name, true, Arc::new(QuickEar(tell.clone(), no))).map(Arc::new).map_err(|e| e.to_string());
            tell.say(Ev::Quick(no, QuickNews::Started(r)));
        });
    }
    pub fn quick_off(&mut self, cx: &Cx, wait: bool) {
        self.quick_no += 1;
        self.phones.clear();
        self.calling = None;
        self.drop_moves(cx, |l| matches!(l, Link::Quick(_)));
        if let Some(q) = self.quick.take() {
            if wait {
                q.stop();
            } else {
                lh_os::util::thread("share-stop", move || q.stop());
            }
        }
    }
    /// Call phones nearby for a minute, so that they show up.
    pub fn call_phones(&mut self) {
        if let Some(q) = &self.quick {
            q.seek(true);
            self.calling = Some(Instant::now() + Duration::from_secs(60));
        }
    }
    pub fn calm_phones(&mut self) {
        if self.calling.is_some_and(|t| t <= Instant::now()) {
            self.calling = None;
            if let Some(q) = &self.quick {
                q.seek(false);
            }
        }
    }
    fn quick_news(&mut self, me: &Shared, cx: &Cx, n: QuickNews) {
        match n {
            QuickNews::Started(Ok(q)) => {
                self.quick = Some(q);
                if !self.pending.is_empty() {
                    self.call_phones();
                }
            }
            QuickNews::Started(Err(e)) => self.say(format!("Quick Share could not start. {e}"), true),
            QuickNews::Peers(v) => {
                self.phones = v.into_iter().map(|p| Peer { id: format!("quick:{}", p.id), name: p.name, os: if p.phone { "android" } else { "quick" }.into(), ..Default::default() }).collect();
            }
            QuickNews::Offer(o) => {
                let what = if o.text { "A text or link".into() } else { names(&o.names) };
                let mut m = self.fresh(Link::Quick(o.transfer), &o.from, what, o.names.len().max(1) as u64, o.total);
                m.incoming = true;
                m.code = Some(o.code);
                m.stage = Stage::Asking(o.transfer);
                self.ask(me, cx, m);
            }
            QuickNews::Asked(t, code) => {
                if let Some(m) = self.by_link(Link::Quick(t)) {
                    m.code = Some(code);
                }
            }
            QuickNews::Progress(t, done, total) => {
                if let Some(m) = self.by_link(Link::Quick(t)) {
                    if m.stage == Stage::Waiting {
                        m.stage = Stage::Going;
                    }
                    (m.done, m.total) = (done, total);
                    m.rate.at(Instant::now(), done);
                }
            }
            QuickNews::Finished(t, o) => {
                // It was taken back before there was an answer.
                if let Some(id) = self.by_link(Link::Quick(t)).filter(|m| matches!(m.stage, Stage::Asking(_))).map(|m| m.id) {
                    return self.withdraw(cx, id);
                }
                if let Some(text) = &o.text {
                    lh_kit::app::copy_text(text);
                    self.say("The text is copied. Paste it where you want it.", false);
                    if let Some(m) = self.by_link(Link::Quick(t)) {
                        m.what = "Copied, ready to paste".into();
                    }
                }
                self.finished(cx, Link::Quick(t), o.ok, o.cancelled, o.error.as_deref(), o.paths);
            }
            QuickNews::Listed(peer, files, shown) => {
                if files.is_empty() {
                    return self.say("There is nothing in it that could be sent.", true);
                }
                let who = self.phones.iter().find(|p| p.id == peer).map(|p| p.name.clone()).unwrap_or_default();
                let n = files.len() as u64;
                match self.quick.as_ref().and_then(|q| q.send(peer.trim_start_matches("quick:"), files)) {
                    Some(t) => {
                        let mut m = self.fresh(Link::Quick(t), &who, names(&shown), n, 0);
                        m.stage = Stage::Waiting;
                        self.push(m);
                    }
                    None => self.say("That device is gone.", true),
                }
            }
        }
    }

    pub fn send(&mut self, peer: &str, files: Vec<String>) {
        if peer.starts_with("quick:") {
            let Some(tell) = self.tell.clone().filter(|_| !files.is_empty()) else { return };
            let (no, peer) = (self.quick_no, peer.to_string());
            lh_os::util::thread("share-list", move || {
                let v: Vec<PathBuf> = files.iter().map(Into::into).collect();
                let all = lh_phone::expand(&v).into_iter().map(|f| f.1.to_string_lossy().into_owned()).collect();
                tell.say(Ev::Quick(no, QuickNews::Listed(peer, all, files.iter().map(|f| last(f)).collect())));
            });
            return;
        }
        let Some(n) = self.nearby.clone().filter(|_| !files.is_empty()) else { return };
        let who = self.peers.iter().find(|p| p.id == peer).cloned().unwrap_or_default();
        match n.send(peer.into(), files.clone()) {
            Ok(t) => {
                let short: Vec<String> = files.iter().map(|f| last(f)).collect();
                let mut m = self.fresh(Link::Near(t), &who.name, names(&short), files.len() as u64, 0);
                m.stage = Stage::Waiting;
                m.paired = who.trusted;
                self.push(m);
            }
            Err(_) => self.say("That device is gone.", true),
        }
    }
    pub fn start_pairing(&mut self, peer: &str) {
        if let Some(n) = &self.nearby {
            match n.pair(peer.into()) {
                Ok(()) => self.pairing = Some(peer.into()),
                Err(_) => self.say("That device is gone.", true),
            }
        }
    }
    pub fn answer_pair(&mut self, yes: bool) {
        let Some(p) = self.pair.as_mut() else { return };
        p.said = true;
        if let Some(n) = &self.nearby {
            n.confirm_pairing(p.peer.clone(), yes);
        }
    }
    fn end_pair(&mut self, cx: &Cx) {
        if let Some((w, _)) = self.pair.take().and_then(|p| p.win) {
            cx.close(w);
        }
    }
    pub fn forget(&mut self, peer: &str) {
        if let Some(n) = &self.nearby {
            if n.forget(peer.into()).is_err() {
                self.note = Some(("This could not be saved.".into(), true, Instant::now()));
            }
            self.trusted = n.trusted();
        }
    }

    // ---- the phone ------------------------------------------------------------------------

    pub fn phone_on(&mut self, at: Option<Ipv4Addr>) {
        let Some(tell) = self.tell.clone() else { return };
        self.phone_no += 1;
        self.phone_on = true;
        self.phone = None;
        let (no, pc) = (self.phone_no, self.set.shown_name());
        lh_os::util::thread("share-phone", move || {
            let all = os::addresses();
            let ip = at.or(all.first().map(|a| a.0));
            let t = tell.clone();
            let r = match ip {
                None => Err("This PC is in no network.".to_string()),
                Some(ip) => lh_phone::Server::start(lh_phone::Config { ip: ip.into(), port: 0, pc, idle: Duration::from_secs(600) }, move |e| t.say(Ev::Phone(no, PhoneNews::Said(e)))).map(|s| (s, all)).map_err(|e| e.to_string()),
            };
            tell.say(Ev::Phone(no, PhoneNews::Started(r)));
        });
    }
    pub fn phone_off(&mut self, cx: &Cx) {
        self.phone_no += 1;
        self.phone_on = false;
        self.phone = None;
        self.drop_moves(cx, |l| matches!(l, Link::Phone(_)));
    }
    /// Put files up for the phone. Folders are read on a thread.
    pub fn put_up(&mut self, files: Vec<String>) {
        let Some(tell) = self.tell.clone().filter(|_| !files.is_empty()) else { return };
        lh_os::util::thread("share-list", move || {
            let v: Vec<PathBuf> = files.into_iter().map(Into::into).collect();
            tell.say(Ev::Up(lh_phone::expand(&v)));
        });
    }
    pub fn take_down(&mut self, path: Option<&PathBuf>) {
        self.up.retain(|u| path.is_some_and(|p| *p != u.1));
        if let Some(s) = self.phone.as_ref().and_then(|p| p.server.as_ref()) {
            for f in s.files() {
                if path.is_none_or(|p| *p == f.path) {
                    s.remove(Some(f.id));
                }
            }
        }
    }
    fn server(&self) -> Option<&lh_phone::Server> {
        self.phone.as_ref()?.server.as_ref()
    }

    // ---- what moves -----------------------------------------------------------------------

    pub fn fresh(&mut self, link: Link, who: &str, what: String, files: u64, total: u64) -> Move {
        self.next += 1;
        Move { id: self.next, link, who: plain(who), what, files, total, done: 0, incoming: false, paired: false, code: None, stage: Stage::Going, paths: vec![], rate: Rate::default(), since: Instant::now(), win: None }
    }
    pub fn push(&mut self, m: Move) {
        self.moves.insert(0, m);
        while self.moves.len() > KEPT {
            let Some(i) = self.moves.iter().rposition(|m| !m.live()) else { break };
            self.moves.remove(i);
        }
    }
    fn by_link(&mut self, l: Link) -> Option<&mut Move> {
        self.moves.iter_mut().find(|m| m.link == l && m.live())
    }
    pub fn get(&mut self, id: u64) -> Option<&mut Move> {
        self.moves.iter_mut().find(|m| m.id == id)
    }
    /// The lowest place in the corner that no window of ours has.
    fn slot(&self) -> u32 {
        let used: Vec<u32> = self.moves.iter().filter_map(|m| m.win).chain(self.pair.as_ref().and_then(|p| p.win)).map(|w| w.1).collect();
        (0..).find(|n| !used.contains(n)).unwrap_or(0)
    }
    fn ask(&mut self, me: &Shared, cx: &Cx, mut m: Move) {
        let slot = self.slot();
        let spec = Spec::new(Kind::Popup, "Lighthouse", POPUP.0, POPUP.1).at(Place::Corner(slot)).quiet();
        m.win = Some((cx.open(spec, Box::new(Popup::incoming(me.clone(), m.id))), slot));
        self.push(m);
        cx.timer("share", 1, Some(Duration::from_secs(4)));
    }
    /// The user's answer to a question.
    pub fn answer(&mut self, id: u64, yes: bool) {
        let to = self.set.inbox();
        let Some(m) = self.get(id) else { return };
        let Stage::Asking(no) = m.stage else { return };
        m.stage = if yes { Stage::Going } else { Stage::Cancelled };
        m.since = Instant::now();
        let link = m.link;
        match link {
            Link::Near(_) => {
                if let Some(n) = &self.nearby {
                    if yes {
                        n.accept(no, to.to_string_lossy().into_owned());
                    } else {
                        n.reject(no);
                    }
                }
            }
            Link::Phone(_) => {
                if let Some(s) = self.server() {
                    s.answer(no, yes.then_some(to));
                }
            }
            Link::Quick(_) => {
                if let Some(q) = &self.quick {
                    if yes {
                        q.accept(no, to);
                    } else {
                        q.reject(no);
                    }
                }
            }
        }
        if !yes {
            // Nothing happened, so nothing needs to be remembered.
            self.moves.retain(|m| m.id != id);
        }
    }
    pub fn cancel(&mut self, id: u64) {
        let Some(m) = self.get(id) else { return };
        match m.link {
            Link::Near(t) => {
                if let Some(n) = &self.nearby {
                    n.cancel(t);
                }
            }
            Link::Phone(t) => {
                m.stage = Stage::Cancelled;
                if let Some(s) = self.server() {
                    s.cancel(t);
                }
            }
            Link::Quick(t) => {
                if let Some(q) = &self.quick {
                    q.cancel(t);
                }
            }
        }
    }
    /// The service these belong to is gone.
    fn drop_moves(&mut self, cx: &Cx, of: impl Fn(Link) -> bool) {
        for m in self.moves.iter_mut().filter(|m| m.live() && of(m.link)) {
            if matches!(m.stage, Stage::Asking(_)) {
                m.win.take().inspect(|w| cx.close(w.0));
            }
            m.stage = Stage::Cancelled;
        }
    }
    /// Questions nobody answered go away. True while there are some.
    pub fn tidy(&mut self, cx: &Cx) -> bool {
        let old: Vec<u64> = self.moves.iter().filter(|m| matches!(m.stage, Stage::Asking(_)) && m.since.elapsed() > QUESTION).map(|m| m.id).collect();
        for id in old {
            self.withdraw(cx, id);
        }
        if self.pair.as_ref().is_some_and(|p| p.since.elapsed() > QUESTION) {
            self.end_pair(cx);
        }
        self.pair.is_some() || self.moves.iter().any(|m| matches!(m.stage, Stage::Asking(_)))
    }
    fn withdraw(&mut self, cx: &Cx, id: u64) {
        if let Some(m) = self.get(id) {
            m.win.take().inspect(|w| cx.close(w.0));
        }
        self.moves.retain(|m| m.id != id);
    }
    fn finished(&mut self, cx: &Cx, l: Link, ok: bool, cancelled: bool, error: Option<&str>, paths: Vec<PathBuf>) {
        let Some(m) = self.by_link(l) else { return };
        m.stage = if ok {
            Stage::Done
        } else if cancelled {
            Stage::Cancelled
        } else {
            Stage::Failed(problem(error))
        };
        if ok {
            m.done = m.total;
        }
        m.since = Instant::now();
        m.paths = paths;
        if !m.incoming || m.paths.is_empty() {
            return;
        }
        if !m.paired {
            let v = m.paths.clone();
            lh_os::util::thread("share-mark", move || os::mark(&v));
        }
        if m.win.is_none() {
            let (what, who, path) = (m.what.clone(), m.who.clone(), m.paths[0].clone());
            self.last = Some(path);
            cx.notify("share", &format!("From {who}"), &what);
        }
    }

    // ---- news -----------------------------------------------------------------------------

    pub fn hear(&mut self, me: &Shared, cx: &Cx, e: Ev) {
        match e {
            Ev::Near(no, n) if no == self.near_no => self.near(me, cx, n),
            // From before it was turned off.
            Ev::Near(_, Near::Started(Ok(n))) => lh_os::util::thread("share-stop", move || n.stop()),
            Ev::Near(..) => {}
            Ev::Quick(no, n) if no == self.quick_no => self.quick_news(me, cx, n),
            Ev::Quick(_, QuickNews::Started(Ok(q))) => lh_os::util::thread("share-stop", move || q.stop()),
            Ev::Quick(..) => {}
            Ev::Phone(no, n) if no == self.phone_no => self.phone_news(me, cx, n),
            Ev::Phone(..) => {}
            Ev::Gate { now, asked } => self.gate_news(now, asked),
            Ev::Up(v) => {
                if v.is_empty() {
                    return self.say("There is nothing in it that could be sent.", true);
                }
                for f in v {
                    if !self.up.iter().any(|u| u.1 == f.1) {
                        self.up.push(f);
                    }
                }
                if let Some(s) = self.server() {
                    s.add(self.up.clone());
                }
            }
            Ev::Picked(_, v) if v.is_empty() => {}
            Ev::Picked(f, v) => match f {
                For::Later => {
                    self.pending = v;
                    self.call_phones();
                }
                For::Device(p) => self.send(&p, v),
                For::Phone => self.put_up(v),
                For::Folder => {
                    self.set.folder = v[0].clone();
                    self.save(cx);
                    self.renew(cx);
                }
            },
        }
    }
    fn near(&mut self, me: &Shared, cx: &Cx, n: Near) {
        match n {
            Near::Started(Ok(n)) => {
                self.net = Net::On;
                self.trusted = n.trusted();
                self.peers = n.peers();
                self.nearby = Some(n);
            }
            Near::Started(Err(e)) => {
                self.until = None;
                self.net = Net::Failed(e);
            }
            Near::Peers(p) => {
                self.peers = p;
                if let Some(n) = &self.nearby {
                    self.trusted = n.trusted();
                }
            }
            Near::Offer(o) => {
                let mut m = self.fresh(Link::Near(o.transfer), &o.from_name, names(&o.names), o.file_count, o.total_bytes);
                m.incoming = true;
                m.paired = o.trusted;
                m.stage = Stage::Asking(o.id);
                self.ask(me, cx, m);
            }
            Near::Receiving(o) => {
                let mut m = self.fresh(Link::Near(o.transfer), &o.from_name, names(&o.names), o.file_count, o.total_bytes);
                m.incoming = true;
                m.paired = true;
                self.push(m);
            }
            Near::Progress(t, done, total) => {
                if let Some(m) = self.by_link(Link::Near(t)) {
                    if m.stage == Stage::Waiting {
                        m.stage = Stage::Going;
                    }
                    (m.done, m.total) = (done, total);
                    m.rate.at(Instant::now(), done);
                }
            }
            Near::Finished(t, r) => {
                let paths = r.paths.iter().map(PathBuf::from).collect();
                self.finished(cx, Link::Near(t), r.ok, r.cancelled, r.error.as_deref(), paths);
            }
            Near::Code(peer, code) => {
                self.end_pair(cx);
                let name = self.peers.iter().find(|p| p.id == peer).map_or("A device nearby".into(), |p| plain(&p.name));
                let slot = self.slot();
                let spec = Spec::new(Kind::Popup, "Lighthouse", POPUP.0, POPUP.1).at(Place::Corner(slot)).quiet();
                let w = cx.open(spec, Box::new(Popup::pairing(me.clone())));
                self.pair = Some(Pair { win: Some((w, slot)), ..Pair::new(&peer, &name, &code) });
                cx.timer("share", 1, Some(Duration::from_secs(4)));
            }
            Near::Paired(peer, ok) => {
                let name = self.peers.iter().find(|p| p.id == peer).map_or("The device".into(), |p| plain(&p.name));
                self.end_pair(cx);
                self.pairing = None;
                if let Some(n) = &self.nearby {
                    self.trusted = n.trusted();
                }
                self.say(if ok { format!("{name} is paired now.") } else { format!("{name} was not paired.") }, !ok);
            }
            Near::Visibility(v) => {
                if v != Visibility::Everyone {
                    self.until = None;
                }
            }
            Near::Status(NetStatus::Ready) => {}
            Near::Status(NetStatus::DiscoveryUnavailable { .. }) => self.say("Other devices cannot be looked for in this network.", true),
        }
    }
    fn phone_news(&mut self, me: &Shared, cx: &Cx, n: PhoneNews) {
        use lh_phone::Event::*;
        let e = match n {
            PhoneNews::Started(Ok((s, addresses))) => {
                s.add(self.up.clone());
                let url = s.url();
                let at = url[7..].split(':').next().and_then(|s| s.parse().ok());
                self.phone = Some(Phone { code: picture(&url), url, server: Some(s), addresses, at, seen: None });
                return;
            }
            PhoneNews::Started(Err(e)) => {
                self.phone_on = false;
                return self.say(format!("The phone page could not start. {e}"), true);
            }
            PhoneNews::Said(e) => e,
        };
        match e {
            Opened(who) => {
                if let Some(p) = &mut self.phone {
                    p.seen = Some(who);
                }
            }
            Ask(o) => {
                let v: Vec<String> = o.files.iter().map(|f| f.0.clone()).collect();
                let mut m = self.fresh(Link::Phone(o.id), &o.from, names(&v), v.len() as u64, o.total());
                m.incoming = true;
                m.stage = Stage::Asking(o.id);
                self.ask(me, cx, m);
            }
            Withdrawn(id) => {
                if let Some(id) = self.by_link(Link::Phone(id)).map(|m| m.id) {
                    self.withdraw(cx, id);
                }
            }
            Progress { id, done, total } => {
                if let Some(m) = self.by_link(Link::Phone(id)) {
                    (m.done, m.total) = (done, total);
                    m.rate.at(Instant::now(), done);
                }
            }
            Finished { id, paths, error } => {
                let ok = error.is_none();
                self.finished(cx, Link::Phone(id), ok, false, error.as_deref(), paths);
            }
            Taken(name) => self.say(format!("The phone has {} now.", plain(&name)), false),
            Idle => {
                self.phone_off(cx);
                self.say("The phone page turned itself off after ten quiet minutes.", false);
            }
        }
    }
}

pub fn last(p: &str) -> String {
    p.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(p).into()
}
/// The code as a picture: black on white in any theme, or cameras would not read it.
pub fn picture(url: &str) -> Option<Rc<Bitmap>> {
    const K: usize = 10;
    let (n, v) = lh_phone::qr(url)?;
    let w = n * K;
    let mut b = vec![255u8; w * w * 4];
    for (i, p) in b.chunks_exact_mut(4).enumerate() {
        if v[(i / w / K) * n + i % w / K] {
            p[..3].fill(0x14);
        }
    }
    Some(Bitmap::new(w as u32, w as u32, b))
}
