//! Android's Quick Share in the same Wi-Fi: phones see this PC in their share menu, and it can send to them. The protocol is not
//! published; it is followed as rquickshare and NearDrop worked it out, so a change by Google can break it.
#[macro_use]
extern crate log;

mod ble;
mod inbound;
mod outbound;
mod wire;

macro_rules! messages {
    ($m:ident, $f:literal) => {
        #[allow(clippy::all, dead_code)]
        mod $m {
            include!(concat!(env!("OUT_DIR"), "/", $f, ".rs"));
        }
    };
}
messages!(sharing_nearby, "sharing.nearby");
messages!(securemessage, "securemessage");
messages!(securegcm, "securegcm");
messages!(location_nearby_connections, "location.nearby.connections");

use inbound::InboundRequest;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use outbound::{OutboundPayload, OutboundRequest};
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Notify};
use wire::*;

const SERVICE: &str = "_FC9F5ED42C8A._tcp.local.";
/// Connections at once; each may ask one question.
const MOST: usize = 6;
/// For everything but the user's answer.
const QUIET: Duration = Duration::from_secs(45);
const ANSWER: Duration = Duration::from_secs(178);

#[derive(Clone, Debug, PartialEq)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub phone: bool,
}
/// A device asks to send something.
#[derive(Clone, Debug)]
pub struct Offer {
    pub transfer: u64,
    pub from: String,
    pub names: Vec<String>,
    pub total: u64,
    /// Four digits, the same on both devices.
    pub code: String,
    /// Not files but words: a text, a link or a Wi-Fi password.
    pub text: bool,
}
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub ok: bool,
    pub cancelled: bool,
    pub error: Option<String>,
    pub paths: Vec<PathBuf>,
    pub text: Option<String>,
}
/// Called from this crate's threads.
pub trait Listener: Send + Sync + 'static {
    fn peers(&self, _: Vec<Peer>) {}
    fn offer(&self, _: Offer) {}
    /// The other device asks its user now, and shows this code.
    fn asked(&self, _: u64, _code: String) {}
    fn progress(&self, _: u64, _done: u64, _total: u64) {}
    fn finished(&self, _: u64, _: Outcome) {}
}

struct Inner {
    name: String,
    me: [u8; 4],
    tell: Arc<dyn Listener>,
    next: AtomicU64,
    open: AtomicUsize,
    live: Mutex<HashMap<u64, mpsc::UnboundedSender<ChannelAction>>>,
    peers: Mutex<HashMap<String, (Peer, Vec<SocketAddr>)>>,
}
pub struct Quick {
    i: Arc<Inner>,
    rt: Mutex<Option<tokio::runtime::Runtime>>,
    mdns: Option<(ServiceDaemon, String)>,
    /// A phone nearby looks for devices.
    near: Arc<Notify>,
    seeking: Mutex<Option<ble::Call>>,
    _watch: Option<ble::Watch>,
    port: u16,
}

fn hold<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Quick {
    /// `found`: be found, and find others. Off only in tests.
    pub fn start(name: &str, found: bool, tell: Arc<dyn Listener>) -> anyhow::Result<Quick> {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("quick-share").enable_all().build()?;
        let mut me = [0; 4];
        me.copy_from_slice(&gen_random(4).iter().map(|b| b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"[*b as usize % 32]).collect::<Vec<_>>());
        let i = Arc::new(Inner { name: name.into(), me, tell, next: 1.into(), open: 0.into(), live: Default::default(), peers: Default::default() });
        let door = rt.block_on(TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)))?;
        let port = door.local_addr()?.port();
        rt.spawn(i.clone().listen(door));
        let near = Arc::new(Notify::new());
        let (mut mdns, mut watch) = (None, None);
        if found {
            let d = ServiceDaemon::new()?;
            let id = String::from_utf8_lossy(&me).into_owned();
            let who = RemoteDeviceInfo { name: name.into(), device_type: DeviceType::Laptop };
            let info = ServiceInfo::new(SERVICE, &mdns_name(me), &format!("quick-{id}.local."), "", port, &[("n", who.to_mdns())][..])?.enable_addr_auto();
            let mine = info.get_fullname().to_string();
            d.register(info.clone())?;
            rt.spawn(i.clone().look(d.browse(SERVICE)?, mine.clone()));
            // Android only hears of devices that speak up after it began to look.
            let (again, n) = (d.clone(), near.clone());
            rt.spawn(async move {
                loop {
                    n.notified().await;
                    for wait in [0, 2, 4] {
                        tokio::time::sleep(Duration::from_secs(wait)).await;
                        let _ = again.register(info.clone());
                    }
                    tokio::time::sleep(Duration::from_secs(15)).await;
                }
            });
            let n = near.clone();
            watch = ble::Watch::start(move || n.notify_one());
            mdns = Some((d, mine));
        }
        Ok(Quick { i, rt: Mutex::new(Some(rt)), mdns, near, seeking: Default::default(), _watch: watch, port })
    }
    pub fn port(&self) -> u16 {
        self.port
    }
    pub fn peers(&self) -> Vec<Peer> {
        self.i.list()
    }
    /// Call phones nearby over Bluetooth, so that they show themselves. They may tell their user about it, so only when it is wanted.
    pub fn seek(&self, on: bool) {
        let mut s = hold(&self.seeking);
        if on != s.is_some() {
            *s = on.then(ble::Call::start);
        }
        if on {
            self.near.notify_one();
        }
    }
    pub fn accept(&self, transfer: u64, to: PathBuf) {
        self.i.act(transfer, ChannelAction::AcceptTransfer(to));
    }
    pub fn reject(&self, transfer: u64) {
        self.i.act(transfer, ChannelAction::RejectTransfer);
    }
    pub fn cancel(&self, transfer: u64) {
        self.i.act(transfer, ChannelAction::CancelTransfer);
    }
    /// Files, not folders. None when the device is gone.
    pub fn send(&self, peer: &str, files: Vec<String>) -> Option<u64> {
        let (p, at) = hold(&self.i.peers).get(peer).cloned()?;
        self.send_to(p.name, at, files)
    }
    #[doc(hidden)]
    pub fn send_to(&self, name: String, at: Vec<SocketAddr>, files: Vec<String>) -> Option<u64> {
        let (no, rx) = self.i.enter();
        hold(&self.rt).as_ref()?.spawn(self.i.clone().give(no, rx, name, at, files));
        Some(no)
    }
    /// Close everything. Waits a moment, so that others hear that this PC is gone.
    pub fn stop(&self) {
        *hold(&self.seeking) = None;
        if let Some((d, mine)) = &self.mdns {
            if let Ok(r) = d.unregister(mine) {
                let _ = r.recv_timeout(Duration::from_millis(500));
            }
            let _ = d.shutdown();
        }
        if let Some(rt) = hold(&self.rt).take() {
            rt.shutdown_timeout(Duration::from_millis(500));
        }
    }
}
impl Drop for Quick {
    fn drop(&mut self) {
        self.stop();
    }
}

/// How a connection ended, before it is told.
struct End {
    state: State,
    error: Option<String>,
}
impl Inner {
    fn list(&self) -> Vec<Peer> {
        let mut v: Vec<Peer> = hold(&self.peers).values().map(|p| p.0.clone()).collect();
        v.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        v
    }
    fn enter(&self) -> (u64, mpsc::UnboundedReceiver<ChannelAction>) {
        let no = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::unbounded_channel();
        hold(&self.live).insert(no, tx);
        (no, rx)
    }
    fn act(&self, no: u64, a: ChannelAction) {
        if let Some(t) = hold(&self.live).get(&no) {
            let _ = t.send(a);
        }
    }
    fn end(&self, no: u64, e: End, paths: Vec<PathBuf>, text: Option<String>) {
        hold(&self.live).remove(&no);
        let error = match e.state {
            State::Rejected => Some("the device declined".into()),
            _ => e.error,
        };
        self.tell.finished(no, Outcome { ok: e.state == State::Finished, cancelled: e.state == State::Cancelled, error, paths, text });
    }

    async fn look(self: Arc<Self>, r: mdns_sd::Receiver<ServiceEvent>, mine: String) {
        while let Ok(e) = r.recv_async().await {
            match e {
                ServiceEvent::ServiceResolved(s) if !s.get_fullname().eq_ignore_ascii_case(&mine) => {
                    let Some(who) = s.get_property("n").and_then(|n| RemoteDeviceInfo::from_mdns(n.val_str())) else { continue };
                    let at: Vec<SocketAddr> = s.get_addresses_v4().into_iter().map(|a| (*a, s.get_port()).into()).collect();
                    if at.is_empty() {
                        continue;
                    }
                    let id = s.get_fullname().to_string();
                    let p = Peer { id: id.clone(), name: who.name, phone: who.device_type != DeviceType::Laptop };
                    hold(&self.peers).insert(id, (p, at));
                }
                ServiceEvent::ServiceRemoved(_, id) => {
                    if hold(&self.peers).remove(&id).is_none() {
                        continue;
                    }
                }
                _ => continue,
            }
            self.tell.peers(self.list());
        }
    }

    async fn listen(self: Arc<Self>, door: TcpListener) {
        loop {
            let Ok((s, from)) = door.accept().await else {
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            };
            if self.open.fetch_add(1, Ordering::Relaxed) >= MOST {
                self.open.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let me = self.clone();
            tokio::spawn(async move {
                let _place = Place(me.clone());
                me.take(s, from).await;
            });
        }
    }
    /// What a phone sends.
    async fn take(self: Arc<Self>, s: TcpStream, from: SocketAddr) {
        let (no, rx) = self.enter();
        let (tx, news) = mpsc::unbounded_channel();
        let mut r = InboundRequest::new(s, from.to_string(), tx, rx);
        let teller = tokio::spawn(self.clone().tell(no, news, Default::default()));
        let mut asked: Option<Instant> = None;
        let error = loop {
            let asking = r.state.state == State::WaitingForUserConsent;
            let left = if asking { ANSWER.saturating_sub(asked.get_or_insert_with(Instant::now).elapsed()) } else { QUIET };
            match tokio::time::timeout(left, r.handle()).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) if matches!(e.downcast_ref(), Some(AppError::NotAnError)) => break None,
                Ok(Err(e)) => break Some(e.to_string()),
                Err(_) => break Some("nobody answered".into()),
            }
        };
        let st = std::mem::take(&mut r.state);
        info!("quick share: from {from}: {:?} {error:?}", st.state);
        let s = r.into_socket();
        let _ = teller.await;
        // A file that did not arrive whole is of no use.
        for f in st.transferred_files.into_values().filter(|f| f.file.is_some()) {
            drop(f.file);
            let _ = std::fs::remove_file(&f.file_url);
        }
        let state = if error.is_some() { State::Initial } else { st.state };
        self.end(no, End { state, error }, st.saved, st.transfer_metadata.and_then(|m| m.text_payload));
        linger(s, Duration::from_secs(2)).await;
    }
    /// Send to a phone.
    async fn give(self: Arc<Self>, no: u64, rx: mpsc::UnboundedReceiver<ChannelAction>, name: String, at: Vec<SocketAddr>, files: Vec<String>) {
        let mut s = None;
        for a in at {
            if let Ok(Ok(c)) = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(a)).await {
                s = Some(c);
                break;
            }
        }
        let Some(s) = s else { return self.end(no, End { state: State::Initial, error: Some("the device did not answer".into()) }, vec![], None) };
        let (tx, news) = mpsc::unbounded_channel();
        let mut r = OutboundRequest::new(self.me, self.name.clone(), s, no.to_string(), tx, rx, OutboundPayload::Files(files), RemoteDeviceInfo { name, device_type: DeviceType::Unknown });
        let going = Arc::new(AtomicBool::new(false));
        let teller = tokio::spawn(self.clone().tell(no, news, going.clone()));
        let (mut told, mut asked) = (false, Instant::now());
        let error = async {
            r.send_connection_request().await?;
            r.send_ukey2_client_init().await?;
            loop {
                let asking = r.state.state == State::SentIntroduction;
                if asking && !told {
                    (told, asked) = (true, Instant::now());
                    self.tell.asked(no, r.state.pin_code.clone().unwrap_or_default());
                }
                if !asking {
                    tokio::time::timeout(QUIET, r.handle()).await.map_err(|_| anyhow::anyhow!("timed out"))??;
                    continue;
                }
                // The sending itself goes on inside of this step, for as long as it takes. A phone that is gone ends it.
                let late = async {
                    tokio::time::sleep(ANSWER.saturating_sub(asked.elapsed())).await;
                    if going.load(Ordering::Relaxed) {
                        std::future::pending::<()>().await;
                    }
                };
                tokio::select! {
                    r = r.handle() => r?,
                    _ = late => anyhow::bail!("no answer"),
                }
            }
            #[allow(unreachable_code)]
            Ok::<(), anyhow::Error>(())
        }
        .await
        .err()
        .filter(|e| !matches!(e.downcast_ref(), Some(AppError::NotAnError)))
        .map(|e| e.to_string());
        let st = std::mem::take(&mut r.state);
        info!("quick share: to a device: {:?} {error:?}", st.state);
        let s = r.into_socket();
        let _ = teller.await;
        // Closing with something unread would throw away what is still on its way there.
        linger(s, Duration::from_secs(20)).await;
        let state = if error.is_some() { State::Initial } else { st.state };
        self.end(no, End { state, error }, vec![], None);
    }
    async fn tell(self: Arc<Self>, no: u64, mut news: mpsc::UnboundedReceiver<ChannelMessage>, going: Arc<AtomicBool>) {
        let mut last: Option<Instant> = None;
        while let Some(m) = news.recv().await {
            if m.state == State::SendingFiles {
                going.store(true, Ordering::Relaxed);
            }
            let Some(d) = m.meta else { continue };
            match m.state {
                State::WaitingForUserConsent => {
                    let text = d.files.is_none();
                    self.tell.offer(Offer {
                        transfer: no,
                        from: d.source.map(|s| s.name).unwrap_or_default(),
                        names: d.files.or(d.text_description.map(|t| vec![t])).unwrap_or_default(),
                        total: d.total_bytes,
                        code: d.pin_code.unwrap_or_default(),
                        text,
                    });
                }
                State::ReceivingFiles | State::SendingFiles if d.ack_bytes == d.total_bytes || last.is_none_or(|t| t.elapsed() > Duration::from_millis(100)) => {
                    last = Some(Instant::now());
                    self.tell.progress(no, d.ack_bytes, d.total_bytes);
                }
                _ => {}
            }
        }
    }
}
struct Place(Arc<Inner>);
impl Drop for Place {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::Relaxed);
    }
}
/// Say that nothing more comes, and wait until the other side has everything.
async fn linger(mut s: TcpStream, most: Duration) {
    let _ = s.shutdown().await;
    let mut b = vec![0; 4096];
    let _ = tokio::time::timeout(most, async { while matches!(s.read(&mut b).await, Ok(n) if n > 0) {} }).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver, Sender};

    #[derive(Debug)]
    enum Said {
        Offer(Offer),
        Asked(String),
        Progress(u64, u64),
        End(Outcome),
    }
    struct Ear(Mutex<Sender<Said>>);
    impl Ear {
        fn say(&self, s: Said) {
            let _ = hold(&self.0).send(s);
        }
    }
    impl Listener for Ear {
        fn offer(&self, o: Offer) {
            self.say(Said::Offer(o));
        }
        fn asked(&self, _: u64, c: String) {
            self.say(Said::Asked(c));
        }
        fn progress(&self, _: u64, d: u64, t: u64) {
            self.say(Said::Progress(d, t));
        }
        fn finished(&self, _: u64, o: Outcome) {
            self.say(Said::End(o));
        }
    }
    fn one(name: &str) -> (Quick, Receiver<Said>) {
        let (tx, rx) = channel();
        (Quick::start(name, false, Arc::new(Ear(Mutex::new(tx)))).unwrap(), rx)
    }
    fn next(r: &Receiver<Said>) -> Said {
        loop {
            match r.recv_timeout(Duration::from_secs(20)).expect("something is said") {
                Said::Progress(d, t) => assert!(d <= t),
                s => return s,
            }
        }
    }
    fn offer(r: &Receiver<Said>) -> Offer {
        match next(r) {
            Said::Offer(o) => o,
            s => panic!("{s:?}"),
        }
    }
    fn end(r: &Receiver<Said>) -> Outcome {
        match next(r) {
            Said::End(o) => o,
            s => panic!("{s:?}"),
        }
    }
    fn code(r: &Receiver<Said>) -> String {
        match next(r) {
            Said::Asked(c) => c,
            s => panic!("{s:?}"),
        }
    }
    fn at(q: &Quick) -> Vec<SocketAddr> {
        vec![(Ipv4Addr::LOCALHOST, q.port()).into()]
    }

    #[test]
    fn files_go_over_whole() {
        let ((a, ra), (b, rb)) = (one("PC"), one("Phone"));
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let big: Vec<u8> = (0..3_000_001u32).map(|i| (i * 7 / 3) as u8).collect();
        let files = [("big.bin", big), ("empty.txt", vec![]), ("small é.txt", b"hello".to_vec())];
        let names: Vec<String> = files.iter().map(|f| {
            std::fs::write(from.path().join(f.0), &f.1).unwrap();
            from.path().join(f.0).to_string_lossy().into_owned()
        }).collect();
        std::fs::write(to.path().join("big.bin"), "mine").unwrap();
        a.send_to("Phone".into(), at(&b), names).unwrap();
        let o = offer(&rb);
        assert_eq!((o.from.as_str(), o.names.len(), o.total, o.text), ("PC", 3, 3_000_006, false));
        assert_eq!(code(&ra), o.code);
        assert_eq!(o.code.len(), 4);
        b.accept(o.transfer, to.path().into());
        let e = end(&rb);
        assert!(e.ok && e.paths.len() == 3, "{e:?}");
        assert!(end(&ra).ok);
        assert_eq!(std::fs::read(to.path().join("big.bin")).unwrap(), b"mine");
        assert_eq!(std::fs::read(to.path().join("big (2).bin")).unwrap(), files[0].1);
        assert_eq!(std::fs::read(to.path().join("empty.txt")).unwrap(), b"");
        assert_eq!(std::fs::read(to.path().join("small é.txt")).unwrap(), b"hello");
    }
    #[test]
    fn a_no_is_a_no() {
        let ((a, ra), (b, rb)) = (one("PC"), one("Phone"));
        let from = tempfile::tempdir().unwrap();
        let f = from.path().join("x");
        std::fs::write(&f, "x").unwrap();
        a.send_to("Phone".into(), at(&b), vec![f.to_string_lossy().into_owned()]).unwrap();
        b.reject(offer(&rb).transfer);
        code(&ra);
        let e = end(&ra);
        assert!(!e.ok && e.error.unwrap().contains("declined"));
        assert!(!end(&rb).ok);
    }
    #[test]
    fn cancelling_leaves_nothing_behind() {
        let ((a, ra), (b, rb)) = (one("PC"), one("Phone"));
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let f = from.path().join("huge");
        std::fs::File::create(&f).unwrap().set_len(3 << 30).unwrap();
        let no = a.send_to("Phone".into(), at(&b), vec![f.to_string_lossy().into_owned()]).unwrap();
        b.accept(offer(&rb).transfer, to.path().into());
        while !matches!(rb.recv_timeout(Duration::from_secs(20)).unwrap(), Said::Progress(d, _) if d > 0) {}
        a.cancel(no);
        code(&ra);
        assert!(end(&ra).cancelled);
        assert!(!end(&rb).ok);
        assert_eq!(std::fs::read_dir(to.path()).unwrap().count(), 0);
    }
    #[test]
    fn a_device_that_is_not_there_is_said() {
        let (a, ra) = one("PC");
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        a.send_to("Phone".into(), vec![gone], vec![]).unwrap();
        assert!(end(&ra).error.unwrap().contains("did not answer"));
    }
    #[test]
    fn noise_does_no_harm() {
        use std::io::Write;
        let (b, _rb) = one("Phone");
        for n in [vec![0xff; 64], vec![0, 0, 0, 3, 1, 2, 3], vec![0, 0]] {
            std::net::TcpStream::connect(at(&b)[0]).unwrap().write_all(&n).unwrap();
        }
        let (a, _ra) = one("PC");
        let from = tempfile::tempdir().unwrap();
        let f = from.path().join("x");
        std::fs::write(&f, "x").unwrap();
        a.send_to("Phone".into(), at(&b), vec![f.to_string_lossy().into_owned()]).unwrap();
        while !matches!(next(&_rb), Said::Offer(_)) {}
    }
}
