//! A web page for a phone on the same network: it takes the files put up for it and sends files to this PC.
//!
//! [`Server`] listens on one address of this PC until it is dropped or nobody has used it for a while. Everything is
//! under a random path. Not encrypted: a browser would not trust a certificate made here.
#![forbid(unsafe_code)]
pub mod http;
pub mod name;

use http::{attachment, head, range, read_head, same, Bad, Range, Request};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const CONNECTIONS: usize = 24;
const HEAD_TIME: Duration = Duration::from_secs(10);
/// No byte for this long ends a transfer.
const STALL: Duration = Duration::from_secs(30);
/// How long the question on the PC waits.
const ASK: Duration = Duration::from_secs(180);
/// How long an accepted offer waits for the next file.
const NEXT: Duration = Duration::from_secs(60);
const OFFER_BYTES: u64 = 256 * 1024;
const MOST_FILES: usize = 500;
/// The most files of folders that are put up at once.
const MOST_UP: usize = 1000;
const CHUNK: usize = 128 * 1024;
const PAGE: &str = include_str!("page.html");

pub struct Config {
    /// The address of this PC in its network. Nothing else is listened on.
    pub ip: IpAddr,
    /// 0 lets the system choose.
    pub port: u16,
    pub pc: String,
    /// Stop after this long without use.
    pub idle: Duration,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub id: u64,
    /// `iPhone`, `Android phone`…: what the browser says it is.
    pub from: String,
    /// Names, already clean, and sizes.
    pub files: Vec<(String, u64)>,
}
impl Offer {
    pub fn total(&self) -> u64 {
        self.files.iter().fold(0, |a, f| a.saturating_add(f.1))
    }
}
/// What happened. Told from the threads of the server.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The page was opened.
    Opened(String),
    /// Answer with [`Server::answer`].
    Ask(Offer),
    /// The question does not need an answer any more.
    Withdrawn(u64),
    Progress { id: u64, done: u64, total: u64 },
    /// The end of an accepted offer, with what arrived.
    Finished { id: u64, paths: Vec<PathBuf>, error: Option<String> },
    /// The phone has this file now.
    Taken(String),
    /// Nobody used it, so it stopped by itself.
    Idle,
}

/// A file put up for the phone.
#[derive(Clone, Debug)]
pub struct Up {
    pub id: u64,
    /// With its folders, if it came with one.
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Waiting,
    Coming,
    Here,
}
enum Answer {
    Asked,
    Yes(PathBuf),
    /// Declined, cancelled or complete.
    Over(&'static str),
}
struct Deal {
    offer: Offer,
    answer: Answer,
    slots: Vec<Slot>,
    touched: Instant,
    done: u64,
    told: Instant,
    paths: Vec<PathBuf>,
}
struct State {
    stop: bool,
    used: Instant,
    next: u64,
    files: Vec<Up>,
    deals: Vec<Deal>,
    open: Vec<(u64, TcpStream)>,
}
struct Shared {
    addr: SocketAddr,
    token: String,
    pc: String,
    idle: Duration,
    state: Mutex<State>,
    bell: Condvar,
    tell: Box<dyn Fn(Event) + Send + Sync>,
}
impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Letters and digits from `n` random bytes.
fn random(n: usize) -> io::Result<String> {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut b = vec![0u8; n * 4 / 3];
    getrandom::fill(&mut b).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(b.iter().map(|b| SET[(b & 63) as usize] as char).collect())
}

pub struct Server(Arc<Shared>);

impl Server {
    pub fn start(cfg: Config, tell: impl Fn(Event) + Send + Sync + 'static) -> io::Result<Server> {
        let l = TcpListener::bind((cfg.ip, cfg.port))?;
        let now = Instant::now();
        let sh = Arc::new(Shared {
            addr: l.local_addr()?,
            // 24 letters of 6 bits: 144 random bits.
            token: random(18)?,
            pc: cfg.pc,
            idle: cfg.idle,
            state: Mutex::new(State { stop: false, used: now, next: 1, files: vec![], deals: vec![], open: vec![] }),
            bell: Condvar::new(),
            tell: Box::new(tell),
        });
        let s = sh.clone();
        small("phone-listen", move || listen(&s, l))?;
        let s = sh.clone();
        if let Err(e) = small("phone-watch", move || watch(&s)) {
            stop(&sh);
            return Err(e);
        }
        Ok(Server(sh))
    }
    pub fn url(&self) -> String {
        format!("http://{}/{}", self.0.addr, self.0.token)
    }
    /// Put files up; see [`expand`].
    pub fn add(&self, files: Vec<(String, PathBuf, u64)>) {
        let mut s = self.0.lock();
        s.used = Instant::now();
        for (name, path, size) in files {
            if s.files.len() < MOST_UP && !s.files.iter().any(|f| f.path == path) {
                let id = s.next;
                s.next += 1;
                s.files.push(Up { id, name, path, size });
            }
        }
    }
    pub fn files(&self) -> Vec<Up> {
        self.0.lock().files.clone()
    }
    /// Take a file back; None takes all.
    pub fn remove(&self, id: Option<u64>) {
        self.0.lock().files.retain(|f| id.is_some_and(|i| i != f.id));
    }
    /// Take the offered files into this folder, or do not.
    pub fn answer(&self, id: u64, into: Option<PathBuf>) {
        let mut s = self.0.lock();
        s.used = Instant::now();
        if let Some(d) = s.deals.iter_mut().find(|d| d.offer.id == id && matches!(d.answer, Answer::Asked)) {
            d.touched = Instant::now();
            d.answer = into.map_or(Answer::Over("no"), Answer::Yes);
        }
        self.0.bell.notify_all();
    }
    /// End an accepted offer. What has arrived whole stays.
    pub fn cancel(&self, id: u64) {
        finish(&self.0, id, "cancelled", None);
    }
    pub fn stop(&self) {
        stop(&self.0);
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        stop(&self.0);
    }
}

fn small(name: &str, f: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new().name(name.into()).stack_size(256 * 1024).spawn(f).map(|_| ())
}
fn stop(sh: &Shared) {
    let open = {
        let mut s = sh.lock();
        if std::mem::replace(&mut s.stop, true) {
            return;
        }
        s.files.clear();
        std::mem::take(&mut s.open)
    };
    for (_, c) in open {
        let _ = c.shutdown(Shutdown::Both);
    }
    sh.bell.notify_all();
    // The listener waits for a connection; this is one.
    let _ = TcpStream::connect_timeout(&sh.addr, Duration::from_millis(500));
}
fn listen(sh: &Arc<Shared>, l: TcpListener) {
    let private = |a: IpAddr| match a {
        IpAddr::V4(a) => a.is_private() || a.is_loopback() || a.is_link_local(),
        IpAddr::V6(a) => a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local(),
    };
    let home = private(sh.addr.ip());
    for (n, c) in l.incoming().enumerate() {
        if sh.lock().stop {
            return;
        }
        let Ok(c) = c else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        // A home network has only home addresses; anything else was let in by a router.
        let known = c.peer_addr().is_ok_and(|p| !home || private(p.ip()));
        let Ok(copy) = c.try_clone() else { continue };
        {
            let mut s = sh.lock();
            if !known || s.open.len() >= CONNECTIONS {
                continue;
            }
            s.open.push((n as u64, copy));
        }
        let me = sh.clone();
        let made = small("phone", move || {
            serve(&me, c);
            me.lock().open.retain(|o| o.0 != n as u64);
        });
        if made.is_err() {
            sh.lock().open.retain(|o| o.0 != n as u64);
        }
    }
}
/// Ends what nobody waits for any more, and in the end the server.
fn watch(sh: &Arc<Shared>) {
    let mut s = sh.lock();
    loop {
        if s.stop {
            return;
        }
        let now = Instant::now();
        let mut over = vec![];
        let mut wait = sh.idle.saturating_sub(now - s.used);
        for d in &s.deals {
            let left = match d.answer {
                Answer::Asked => ASK.saturating_sub(now - d.touched),
                Answer::Yes(_) if d.slots.contains(&Slot::Coming) => continue,
                Answer::Yes(_) => NEXT.saturating_sub(now - d.touched),
                Answer::Over(_) => continue,
            };
            if left.is_zero() {
                over.push(d.offer.id);
            }
            wait = wait.min(left);
        }
        if !over.is_empty() {
            drop(s);
            for id in over {
                finish(sh, id, "late", Some("The phone stopped sending."));
            }
            s = sh.lock();
            continue;
        }
        if now - s.used >= sh.idle {
            drop(s);
            stop(sh);
            (sh.tell)(Event::Idle);
            return;
        }
        s = sh.bell.wait_timeout(s, wait + Duration::from_millis(20)).unwrap_or_else(|e| e.into_inner()).0;
    }
}
/// End an offer that is not over yet, and say so.
fn finish(sh: &Shared, id: u64, how: &'static str, error: Option<&str>) {
    let ev = {
        let mut s = sh.lock();
        let Some(d) = s.deals.iter_mut().find(|d| d.offer.id == id) else { return };
        let ev = match d.answer {
            Answer::Over(_) => return,
            Answer::Asked => Event::Withdrawn(id),
            Answer::Yes(_) => Event::Finished { id, paths: std::mem::take(&mut d.paths), error: error.map(Into::into) },
        };
        d.answer = Answer::Over(how);
        ev
    };
    (sh.tell)(ev);
}

/// The files under these paths, with the names the phone sees. Reads folders; links are left out.
pub fn expand(paths: &[PathBuf]) -> Vec<(String, PathBuf, u64)> {
    fn add(name: String, p: &Path, deep: usize, out: &mut Vec<(String, PathBuf, u64)>) {
        let Ok(m) = std::fs::symlink_metadata(p) else { return };
        if out.len() >= MOST_UP || deep > 32 {
            return;
        }
        if m.is_file() {
            out.push((name, p.into(), m.len()));
        } else if m.is_dir() {
            let mut v: Vec<_> = std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect();
            v.sort();
            for q in v {
                add(format!("{name}/{}", last(&q)), &q, deep + 1, out);
            }
        }
    }
    let mut out = vec![];
    for p in paths {
        add(last(p), p, 0, &mut out);
    }
    out
}
fn last(p: &Path) -> String {
    p.file_name().map_or_else(|| "Files".into(), |n| n.to_string_lossy().into_owned())
}

/// Black squares of a QR code, row by row, and how many there are in a row.
pub fn qr(text: &str) -> Option<(usize, Vec<bool>)> {
    let q = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok()?;
    let n = q.size();
    Some((n as usize, (0..n * n).map(|i| q.get_module(i % n, i / n)).collect()))
}

// ---- one connection ---------------------------------------------------------------------------

fn serve(sh: &Shared, mut c: TcpStream) {
    let _ = c.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = c.set_write_timeout(Some(STALL));
    let _ = c.set_nodelay(true);
    let r = read_head(&mut c, HEAD_TIME).and_then(|(r, rest)| {
        let _ = c.set_read_timeout(Some(STALL));
        route(sh, &r, rest, &mut c)
    });
    if let Err(Bad(code)) = r {
        let _ = say(&mut c, code, http::reason(code));
    }
    // Take a little of what is still coming, or the answer would be thrown away with it.
    let _ = c.shutdown(Shutdown::Write);
    let _ = c.set_read_timeout(Some(Duration::from_millis(300)));
    let mut b = [0u8; 8192];
    for _ in 0..64 {
        if !matches!(c.read(&mut b), Ok(n) if n > 0) {
            break;
        }
    }
}
fn say(c: &mut TcpStream, code: u16, text: &str) -> io::Result<()> {
    head(c, code, "text/plain; charset=utf-8", text.len() as u64, &[])?;
    c.write_all(text.as_bytes())
}
fn json(c: &mut TcpStream, v: &impl Serialize) -> Result<(), Bad> {
    let s = serde_json::to_vec(v).map_err(|_| Bad(500))?;
    let _ = head(c, 200, "application/json", s.len() as u64, &[]).and_then(|_| c.write_all(&s));
    Ok(())
}

fn route(sh: &Shared, r: &Request, rest: Vec<u8>, c: &mut TcpStream) -> Result<(), Bad> {
    let mut parts = r.path[1..].splitn(2, '/');
    if !same(parts.next().unwrap_or_default().as_bytes(), sh.token.as_bytes()) {
        return Err(Bad(404));
    }
    // The name of another place that leads here is how a web page elsewhere would try to talk to us.
    let host = sh.addr.to_string();
    if r.header("host") != Some(&host) {
        return Err(Bad(403));
    }
    let reads = matches!(r.method.as_str(), "GET" | "HEAD");
    if !reads {
        // Pages elsewhere cannot send this header without asking first, and nobody here says yes.
        let ours = r.header("x-lighthouse").is_some_and(|t| same(t.as_bytes(), sh.token.as_bytes()));
        let from_here = r.header("origin").is_none_or(|o| o.strip_prefix("http://") == Some(&host));
        if !ours || !from_here {
            return Err(Bad(403));
        }
    }
    let path = parts.next().unwrap_or_default().trim_end_matches('/');
    let path: Vec<&str> = path.split('/').collect();
    let num = |s: &str| s.parse::<u64>().map_err(|_| Bad(404));
    match (r.method.as_str(), path.as_slice()) {
        (_, [""]) if reads => page(sh, r, c),
        ("GET", ["list"]) => {
            #[derive(Serialize)]
            struct F {
                id: u64,
                name: String,
                size: u64,
            }
            #[derive(Serialize)]
            struct L<'a> {
                pc: &'a str,
                files: Vec<F>,
            }
            let files = sh.lock().files.iter().map(|f| F { id: f.id, name: f.name.clone(), size: f.size }).collect();
            json(c, &L { pc: &sh.pc, files })
        }
        (_, ["file", id]) if reads => download(sh, r, num(id)?, c),
        ("POST", ["offer"]) => offer(sh, r, rest, c),
        ("GET", ["offer", id]) => {
            let id = num(id)?;
            let s = sh.lock();
            let d = s.deals.iter().find(|d| d.offer.id == id).ok_or(Bad(404))?;
            let a = match d.answer {
                Answer::Asked => "asked",
                Answer::Yes(_) => "yes",
                Answer::Over(s) => s,
            };
            drop(s);
            json(c, &serde_json::json!({ "answer": a }))
        }
        ("POST", ["offer", id, "cancel"]) => {
            finish(sh, num(id)?, "cancelled", Some("Cancelled on the phone."));
            json(c, &serde_json::json!({}))
        }
        ("PUT", ["offer", id, n]) => upload(sh, r, rest, num(id)?, num(n)? as usize, c),
        (_, [""] | ["list"] | ["file", _] | ["offer", ..]) => Err(Bad(405)),
        _ => Err(Bad(404)),
    }
}

fn device(r: &Request) -> String {
    let a = r.header("user-agent").unwrap_or_default();
    let known = [("iPhone", "iPhone"), ("iPad", "iPad"), ("Android", "Android phone"), ("Windows", "PC"), ("Macintosh", "Mac"), ("Linux", "Linux PC")];
    known.iter().find(|k| a.contains(k.0)).map_or("Phone", |k| k.1).into()
}

fn page(sh: &Shared, r: &Request, c: &mut TcpStream) -> Result<(), Bad> {
    let nonce = random(12).map_err(|_| Bad(500))?;
    let s = PAGE.replace("{nonce}", &nonce);
    let csp = format!(
        "default-src 'none'; script-src 'nonce-{nonce}'; style-src 'nonce-{nonce}'; img-src data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    );
    sh.lock().used = Instant::now();
    if r.method == "GET" {
        (sh.tell)(Event::Opened(device(r)));
    }
    let _ = head(c, 200, "text/html; charset=utf-8", s.len() as u64, &[("Content-Security-Policy", &csp)]).and_then(|_| if r.method == "GET" { c.write_all(s.as_bytes()) } else { Ok(()) });
    Ok(())
}

fn download(sh: &Shared, r: &Request, id: u64, c: &mut TcpStream) -> Result<(), Bad> {
    let f = sh.lock().files.iter().find(|f| f.id == id).cloned().ok_or(Bad(404))?;
    let mut file = File::open(&f.path).map_err(|_| Bad(404))?;
    let m = file.metadata().map_err(|_| Bad(404))?;
    let size = m.len();
    let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
    let tag = format!("\"{size:x}-{time:x}\"");
    let part = if r.header("if-range").is_none_or(|t| t == tag) { range(r.header("range"), size) } else { Range::All };
    let name = attachment(f.name.rsplit('/').next().unwrap_or(&f.name));
    let (code, from, to, span) = match part {
        Range::Impossible => {
            let _ = head(c, 416, "text/plain", 0, &[("Content-Range", &format!("bytes */{size}"))]);
            return Ok(());
        }
        Range::All => (200, 0, size, String::new()),
        Range::Part(a, b) => (206, a, b + 1, format!("bytes {a}-{b}/{size}")),
    };
    let mut more = vec![("Content-Disposition", name.as_str()), ("Accept-Ranges", "bytes"), ("ETag", &tag)];
    if code == 206 {
        more.push(("Content-Range", &span));
    }
    sh.lock().used = Instant::now();
    let mut send = || -> io::Result<()> {
        // Never as a page or a script, whatever it is.
        head(c, code, "application/octet-stream", to - from, &more)?;
        if r.method == "HEAD" {
            return Ok(());
        }
        file.seek(SeekFrom::Start(from))?;
        let mut left = to - from;
        let mut b = vec![0u8; CHUNK];
        while left > 0 {
            let n = file.read(&mut b[..CHUNK.min(left as usize)])?;
            if n == 0 {
                // The file became shorter. The browser sees that something is missing.
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            c.write_all(&b[..n])?;
            left -= n as u64;
            let mut s = sh.lock();
            s.used = Instant::now();
            if s.stop {
                return Err(io::ErrorKind::Interrupted.into());
            }
        }
        if to == size {
            (sh.tell)(Event::Taken(f.name.clone()));
        }
        Ok(())
    };
    let _ = send();
    Ok(())
}

fn offer(sh: &Shared, r: &Request, mut body: Vec<u8>, c: &mut TcpStream) -> Result<(), Bad> {
    #[derive(Deserialize)]
    struct F {
        name: String,
        size: u64,
    }
    let len = r.length.ok_or(Bad(411))?;
    if len > OFFER_BYTES {
        return Err(Bad(413));
    }
    let len = len as usize;
    let until = Instant::now() + HEAD_TIME;
    let mut b = [0u8; 4096];
    while body.len() < len {
        match c.read(&mut b) {
            Ok(n) if n > 0 && Instant::now() < until => body.extend_from_slice(&b[..n]),
            _ => return Err(Bad(408)),
        }
    }
    let files: Vec<F> = serde_json::from_slice(&body[..len]).map_err(|_| Bad(400))?;
    if files.is_empty() || files.len() > MOST_FILES {
        return Err(Bad(413));
    }
    let files: Vec<_> = files.iter().map(|f| (name::clean(&f.name), f.size)).collect();
    let now = Instant::now();
    let o = {
        let mut s = sh.lock();
        // One question at a time.
        if s.deals.iter().any(|d| matches!(d.answer, Answer::Asked)) {
            return Err(Bad(429));
        }
        s.used = now;
        // The page still asks how the last ones ended.
        while s.deals.len() >= 16 {
            let Some(i) = s.deals.iter().position(|d| matches!(d.answer, Answer::Over(_))) else { return Err(Bad(429)) };
            s.deals.remove(i);
        }
        let id = s.next;
        s.next += 1;
        let o = Offer { id, from: device(r), files };
        s.deals.push(Deal { slots: vec![Slot::Waiting; o.files.len()], offer: o.clone(), answer: Answer::Asked, touched: now, done: 0, told: now, paths: vec![] });
        o
    };
    sh.bell.notify_all();
    let id = o.id;
    (sh.tell)(Event::Ask(o));
    json(c, &serde_json::json!({ "id": id }))
}

fn upload(sh: &Shared, r: &Request, first: Vec<u8>, id: u64, n: usize, c: &mut TcpStream) -> Result<(), Bad> {
    let (dir, name, size, total) = {
        let mut s = sh.lock();
        let d = s.deals.iter_mut().find(|d| d.offer.id == id).ok_or(Bad(404))?;
        let Answer::Yes(dir) = &d.answer else { return Err(Bad(409)) };
        let (name, size) = d.offer.files.get(n).cloned().ok_or(Bad(404))?;
        // Not a byte more than the user said yes to.
        if r.length != Some(size) || first.len() as u64 > size {
            return Err(Bad(if r.length.is_none() { 411 } else { 400 }));
        }
        if d.slots[n] != Slot::Waiting {
            return Err(Bad(409));
        }
        d.slots[n] = Slot::Coming;
        d.touched = Instant::now();
        (dir.clone(), name, size, d.offer.total())
    };
    let mut got = 0u64;
    let result = receive(sh, c, first, id, size, total, &dir, &name, &mut got);
    let mut s = sh.lock();
    s.used = Instant::now();
    let Some(d) = s.deals.iter_mut().find(|d| d.offer.id == id) else { return Err(Bad(404)) };
    d.touched = Instant::now();
    match result {
        Ok(p) => {
            d.slots[n] = Slot::Here;
            d.paths.push(p);
            let all = d.slots.iter().all(|s| *s == Slot::Here);
            drop(s);
            if all {
                finish(sh, id, "done", None);
            }
            sh.bell.notify_all();
            json(c, &serde_json::json!({}))
        }
        Err(e) => {
            // It may be sent again.
            d.slots[n] = Slot::Waiting;
            d.done -= got.min(d.done);
            drop(s);
            sh.bell.notify_all();
            Err(e)
        }
    }
}
#[allow(clippy::too_many_arguments)]
fn receive(sh: &Shared, c: &mut TcpStream, first: Vec<u8>, id: u64, size: u64, total: u64, dir: &Path, name: &str, got: &mut u64) -> Result<PathBuf, Bad> {
    let disk = |_| Bad(507);
    std::fs::create_dir_all(dir).map_err(disk)?;
    let (part, mut f) = name::partial(dir, &random(9).map_err(disk)?).map_err(disk)?;
    let mut run = || -> Result<PathBuf, Bad> {
        let mut take = |b: &[u8]| -> Result<(), Bad> {
            f.write_all(b).map_err(disk)?;
            *got += b.len() as u64;
            let now = Instant::now();
            let mut s = sh.lock();
            s.used = now;
            let d = s.deals.iter_mut().find(|d| d.offer.id == id).ok_or(Bad(409))?;
            if !matches!(d.answer, Answer::Yes(_)) {
                return Err(Bad(409));
            }
            d.done += b.len() as u64;
            if now - d.told > Duration::from_millis(100) {
                d.told = now;
                let done = d.done;
                drop(s);
                (sh.tell)(Event::Progress { id, done, total });
            }
            Ok(())
        };
        take(&first)?;
        let mut left = size - first.len() as u64;
        let mut b = vec![0u8; CHUNK];
        while left > 0 {
            match c.read(&mut b[..CHUNK.min(left as usize)]) {
                Ok(0) => return Err(Bad(400)),
                Ok(n) => {
                    take(&b[..n])?;
                    left -= n as u64;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return Err(Bad(408)),
            }
        }
        let to = name::reserve(dir, name).map_err(disk)?;
        Ok(to)
    };
    let r = run();
    drop(f);
    let r = r.and_then(|to| {
        std::fs::rename(&part, &to).map_err(|e| {
            let _ = std::fs::remove_file(&to);
            disk(e)
        })?;
        Ok(to)
    });
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r
}

#[cfg(test)]
mod tests;
