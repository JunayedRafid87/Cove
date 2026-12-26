use super::*;
use std::sync::mpsc::{channel, Receiver};

struct T {
    s: Server,
    rx: Receiver<Event>,
    dir: PathBuf,
}
impl T {
    fn new(idle: Duration) -> T {
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let s = Server::start(Config { ip: [127, 0, 0, 1].into(), port: 0, pc: "Desk \"1\"".into(), idle }, move |e| drop(tx.lock().unwrap().send(e))).unwrap();
        let dir = std::env::temp_dir().join(format!("lh-phone-{}", random(9).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        T { s, rx, dir }
    }
    fn host(&self) -> String {
        self.s.0.addr.to_string()
    }
    fn token(&self) -> String {
        self.s.0.token.clone()
    }
    fn raw(&self, s: &[u8]) -> (u16, String, Vec<u8>) {
        let mut c = TcpStream::connect(self.s.0.addr).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let _ = c.write_all(s);
        let mut b = vec![];
        let _ = c.read_to_end(&mut b);
        let i = b.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(b.len());
        let h = String::from_utf8_lossy(&b[..i]).into_owned();
        (h.get(9..12).and_then(|s| s.parse().ok()).unwrap_or(0), h, b.get(i + 4..).unwrap_or_default().to_vec())
    }
    fn ask(&self, method: &str, path: &str, headers: &str, body: &[u8]) -> (u16, String, Vec<u8>) {
        let len = if method == "GET" || method == "HEAD" { String::new() } else { format!("Content-Length: {}\r\n", body.len()) };
        let mut r = format!("{method} /{}/{path} HTTP/1.1\r\nHost: {}\r\n{len}{headers}\r\n", self.token(), self.host()).into_bytes();
        r.extend_from_slice(body);
        self.raw(&r)
    }
    fn ours(&self) -> String {
        format!("X-Lighthouse: {}\r\nUser-Agent: Mozilla/5.0 (iPhone; x)\r\n", self.token())
    }
    fn event(&self) -> Event {
        loop {
            match self.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::Progress { .. } => {}
                e => return e,
            }
        }
    }
    fn offer(&self, body: &str) -> Offer {
        let r = self.ask("POST", "offer", &self.ours(), body.as_bytes());
        assert_eq!(r.0, 200, "{}", r.1);
        match self.event() {
            Event::Ask(o) => o,
            e => panic!("{e:?}"),
        }
    }
    fn answer(&self, id: u64) -> String {
        String::from_utf8(self.ask("GET", &format!("offer/{id}"), "", b"").2).unwrap()
    }
}
impl Drop for T {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
const LONG: Duration = Duration::from_secs(600);

#[test]
fn only_the_right_address_answers() {
    let t = T::new(LONG);
    let (h, k) = (t.host(), t.token());
    assert!(k.len() == 24 && t.s.url() == format!("http://{h}/{k}"));
    let get = |p: &str, host: &str| t.raw(format!("GET {p} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes());
    let r = get(&format!("/{k}"), &h);
    assert_eq!(r.0, 200);
    for s in ["nosniff", "default-src 'none'", "no-referrer", "no-store"] {
        assert!(r.1.contains(s), "{s}");
    }
    assert!(String::from_utf8_lossy(&r.2).contains("</html>") && !String::from_utf8_lossy(&r.2).contains("{nonce}"));
    let mut wrong = k.clone();
    wrong.replace_range(23.., if k.ends_with('A') { "B" } else { "A" });
    for p in ["/".to_string(), "/favicon.ico".into(), format!("/{wrong}"), format!("/{}", &k[..23]), format!("/{k}x"), format!("/{k}/x"), format!("/{k}/file/7"), format!("/{k}/file/../list")] {
        assert_eq!(get(&p, &h).0, 404, "{p}");
    }
    assert_eq!(get(&format!("/{k}"), "evil.example").0, 403);
    assert_eq!(t.raw(format!("GET /{k} HTTP/1.1\r\n\r\n").as_bytes()).0, 403);
    assert_eq!(t.ask("DELETE", "list", &t.ours(), b"").0, 405);
}
#[test]
fn other_pages_cannot_send() {
    let t = T::new(LONG);
    let b = br#"[{"name":"a","size":1}]"#;
    assert_eq!(t.ask("POST", "offer", "", b).0, 403);
    assert_eq!(t.ask("POST", "offer", "X-Lighthouse: 1\r\n", b).0, 403);
    assert_eq!(t.ask("POST", "offer", &format!("{}Origin: http://evil.example\r\n", t.ours()), b).0, 403);
    assert_eq!(t.ask("POST", "offer", &format!("{}Origin: http://{}\r\n", t.ours(), t.host()), b).0, 200);
    // One question at a time.
    assert_eq!(t.ask("POST", "offer", &t.ours(), b).0, 429);
}
#[test]
fn files_are_downloaded_whole_and_in_parts() {
    let t = T::new(LONG);
    std::fs::create_dir_all(t.dir.join("Trip/sub")).unwrap();
    let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 / 3) as u8).collect();
    std::fs::write(t.dir.join("Trip/sub/ü 1.bin"), &data).unwrap();
    std::fs::write(t.dir.join("empty.txt"), b"").unwrap();
    t.s.add(expand(&[t.dir.join("Trip"), t.dir.join("empty.txt"), t.dir.join("missing")]));
    let list = String::from_utf8(t.ask("GET", "list", "", b"").2).unwrap();
    assert_eq!(list, r#"{"pc":"Desk \"1\"","files":[{"id":1,"name":"Trip/sub/ü 1.bin","size":300000},{"id":2,"name":"empty.txt","size":0}]}"#);
    let r = t.ask("GET", "file/1", "", b"");
    assert!(r.0 == 200 && r.2 == data);
    assert!(r.1.contains("filename*=UTF-8''%C3%BC%201.bin") && r.1.contains("application/octet-stream"), "{}", r.1);
    assert_eq!(t.event(), Event::Taken("Trip/sub/ü 1.bin".into()));
    let r = t.ask("GET", "file/1", "Range: bytes=100-199\r\n", b"");
    assert!(r.0 == 206 && r.2 == data[100..200] && r.1.contains("Content-Range: bytes 100-199/300000"));
    let r = t.ask("GET", "file/1", "Range: bytes=299990-\r\nIf-Range: \"old\"\r\n", b"");
    assert!(r.0 == 200 && r.2.len() == data.len());
    let r = t.ask("GET", "file/1", "Range: bytes=300000-\r\n", b"");
    assert!(r.0 == 416 && r.1.contains("bytes */300000"));
    let r = t.ask("HEAD", "file/1", "", b"");
    assert!(r.0 == 200 && r.2.is_empty() && r.1.contains("Content-Length: 300000"));
    assert_eq!(t.ask("GET", "file/2", "", b"").0, 200);
    t.s.remove(Some(1));
    assert_eq!(t.ask("GET", "file/1", "", b"").0, 404);
}
#[test]
fn an_upload_waits_for_a_yes() {
    let t = T::new(LONG);
    std::fs::write(t.dir.join("a.txt"), "mine").unwrap();
    let o = t.offer(r#"[{"name":"..\\..\\a.txt","size":5},{"name":"b:c.txt","size":300000}]"#);
    assert_eq!((o.from.as_str(), o.total()), ("iPhone", 300_005));
    assert_eq!(o.files, [("a.txt".to_string(), 5), ("b_c.txt".to_string(), 300_000)]);
    let put = |n: &str, b: &[u8]| t.ask("PUT", &format!("offer/{}/{n}", o.id), &t.ours(), b).0;
    assert_eq!(put("0", b"hello"), 409);
    assert!(t.answer(o.id).contains("asked"));
    t.s.answer(o.id, Some(t.dir.clone()));
    assert!(t.answer(o.id).contains("yes"));
    // Not what was agreed on.
    assert_eq!(put("0", b"hello, and more"), 400);
    assert_eq!(put("2", b"x"), 404);
    assert_eq!(put("0", b"hello"), 200);
    assert_eq!(put("0", b"hello"), 409);
    let big = vec![7u8; 300_000];
    // Broken off, then sent again.
    {
        let mut c = TcpStream::connect(t.s.0.addr).unwrap();
        c.write_all(format!("PUT /{}/offer/{}/1 HTTP/1.1\r\nHost: {}\r\nContent-Length: 300000\r\n{}\r\nabc", t.token(), o.id, t.host(), t.ours()).as_bytes()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(put("1", &big), 200);
    let paths = vec![t.dir.join("a (2).txt"), t.dir.join("b_c.txt")];
    assert_eq!(t.event(), Event::Finished { id: o.id, paths: paths.clone(), error: None });
    assert_eq!(std::fs::read(t.dir.join("a.txt")).unwrap(), b"mine");
    assert_eq!(std::fs::read(&paths[0]).unwrap(), b"hello");
    assert_eq!(std::fs::read(&paths[1]).unwrap(), big);
    assert_eq!(std::fs::read_dir(&t.dir).unwrap().count(), 3, "something is left over");
    assert!(t.answer(o.id).contains("done"));
}
#[test]
fn a_no_and_a_cancel_write_nothing() {
    let t = T::new(LONG);
    let o = t.offer(r#"[{"name":"a","size":5}]"#);
    t.s.answer(o.id, None);
    assert!(t.answer(o.id).contains("\"no\""));
    assert_eq!(t.ask("PUT", &format!("offer/{}/0", o.id), &t.ours(), b"hello").0, 409);
    let o = t.offer(r#"[{"name":"a","size":5}]"#);
    t.s.answer(o.id, Some(t.dir.clone()));
    t.s.cancel(o.id);
    assert_eq!(t.event(), Event::Finished { id: o.id, paths: vec![], error: None });
    assert_eq!(t.ask("PUT", &format!("offer/{}/0", o.id), &t.ours(), b"hello").0, 409);
    let o = t.offer(r#"[{"name":"a","size":5}]"#);
    assert_eq!(t.ask("POST", &format!("offer/{}/cancel", o.id), &t.ours(), b"").0, 200);
    assert_eq!(t.event(), Event::Withdrawn(o.id));
    assert_eq!(std::fs::read_dir(&t.dir).unwrap().count(), 0);
}
#[test]
fn limits() {
    let t = T::new(LONG);
    assert_eq!(t.raw(format!("GET /{} HTTP/1.1\r\nHost: {}\r\nA: {}\r\n\r\n", t.token(), t.host(), "a".repeat(20_000)).as_bytes()).0, 431);
    assert_eq!(t.raw(format!("POST /{}/offer HTTP/1.1\r\nHost: {}\r\n{}Content-Length: 99999999\r\n\r\n", t.token(), t.host(), t.ours()).as_bytes()).0, 413);
    let many = format!("[{}]", vec![r#"{"name":"a","size":1}"#; MOST_FILES + 1].join(","));
    assert_eq!(t.ask("POST", "offer", &t.ours(), many.as_bytes()).0, 413);
    assert_eq!(t.ask("POST", "offer", &t.ours(), b"[{]").0, 400);
    // Those who only hold the line do not take more than their number of places.
    let held: Vec<_> = (0..CONNECTIONS + 5).map(|_| TcpStream::connect(t.s.0.addr).unwrap()).collect();
    std::thread::sleep(Duration::from_millis(200));
    assert!(t.s.0.lock().open.len() <= CONNECTIONS);
    drop(held);
}
#[test]
fn it_stops_by_itself_and_when_dropped() {
    let t = T::new(Duration::from_millis(300));
    let addr = t.s.0.addr;
    assert_eq!(t.event(), Event::Idle);
    std::thread::sleep(Duration::from_millis(100));
    assert!(TcpStream::connect(addr).is_err());
    let t = T::new(LONG);
    let addr = t.s.0.addr;
    drop(t);
    std::thread::sleep(Duration::from_millis(100));
    assert!(TcpStream::connect(addr).is_err());
}
#[test]
fn a_code_is_made() {
    let (n, v) = qr("http://192.168.178.20:49152/abcdefghijklmnopqrstuvwx").unwrap();
    assert!(n >= 25 && v.len() == n * n && v[0] && !v[7]);
}
