//! As much of HTTP/1.1 as one page needs. One request per connection.
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

pub const HEAD: usize = 16 * 1024;
const HEADERS: usize = 64;

#[derive(Debug, Default, PartialEq)]
pub struct Request {
    pub method: String,
    /// Without what follows a `?`.
    pub path: String,
    headers: Vec<(String, String)>,
    pub length: Option<u64>,
}
impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1.as_str())
    }
}
/// The status to answer with.
#[derive(Debug, PartialEq)]
pub struct Bad(pub u16);

/// Read up to the empty line. Also returns what came after it.
pub fn read_head(s: &mut impl Read, limit: Duration) -> Result<(Request, Vec<u8>), Bad> {
    let until = Instant::now() + limit;
    let mut buf = Vec::with_capacity(1024);
    let mut part = [0u8; 2048];
    loop {
        // Checked in total: one byte now and then must not hold a place for ever.
        if Instant::now() > until {
            return Err(Bad(408));
        }
        let n = match s.read(&mut part) {
            Ok(0) => return Err(Bad(400)),
            Ok(n) => n,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => continue,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(Bad(400)),
        };
        let from = buf.len().saturating_sub(3);
        buf.extend_from_slice(&part[..n]);
        if let Some(i) = buf[from..].windows(4).position(|w| w == b"\r\n\r\n") {
            let end = from + i;
            if end > HEAD {
                return Err(Bad(431));
            }
            let rest = buf.split_off(end + 4);
            buf.truncate(end);
            return parse(&buf).map(|r| (r, rest));
        }
        if buf.len() > HEAD {
            return Err(Bad(431));
        }
    }
}
fn parse(head: &[u8]) -> Result<Request, Bad> {
    let s = std::str::from_utf8(head).map_err(|_| Bad(400))?;
    let mut lines = s.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some(version), None) = (first.next(), first.next(), first.next(), first.next()) else { return Err(Bad(400)) };
    if !matches!(version, "HTTP/1.1" | "HTTP/1.0") || !target.starts_with('/') || !method.bytes().all(|b| b.is_ascii_uppercase()) || method.is_empty() {
        return Err(Bad(400));
    }
    let mut r = Request { method: method.into(), path: target.split(['?', '#']).next().unwrap_or_default().into(), ..Default::default() };
    for l in lines {
        let Some((k, v)) = l.split_once(':') else { return Err(Bad(400)) };
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
        if k.is_empty() || !k.bytes().all(plain) || v.bytes().any(|b| b < 32 && b != b'\t') {
            return Err(Bad(400));
        }
        if r.headers.len() == HEADERS {
            return Err(Bad(431));
        }
        // Two different answers to "who" or "how much" are how requests get smuggled.
        if ["host", "content-length", "origin"].iter().any(|h| k.eq_ignore_ascii_case(h)) && r.header(k).is_some() {
            return Err(Bad(400));
        }
        r.headers.push((k.into(), v.trim_matches([' ', '\t']).into()));
    }
    if r.header("transfer-encoding").is_some() {
        return Err(Bad(411));
    }
    if let Some(n) = r.header("content-length") {
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Bad(400));
        }
        r.length = Some(n.parse().map_err(|_| Bad(413))?);
    }
    Ok(r)
}

#[derive(Debug, PartialEq)]
pub enum Range {
    All,
    /// First and last byte, both included.
    Part(u64, u64),
    Impossible,
}
/// `Range: bytes=…` for a file of `size`. Several parts at once are answered with everything, as the standard allows.
pub fn range(h: Option<&str>, size: u64) -> Range {
    let Some(s) = h.and_then(|h| h.trim().strip_prefix("bytes=")) else { return Range::All };
    let Some((a, b)) = s.trim().split_once('-') else { return Range::All };
    let num = |s: &str| (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u64>().unwrap_or(u64::MAX));
    match (num(a), num(b)) {
        (Some(a), None) if b.is_empty() => if a < size { Range::Part(a, size - 1) } else { Range::Impossible },
        (Some(a), Some(b)) if a <= b => if a < size { Range::Part(a, b.min(size - 1)) } else { Range::Impossible },
        (None, Some(n)) if a.is_empty() => if n > 0 && size > 0 { Range::Part(size - n.min(size), size - 1) } else { Range::Impossible },
        _ => Range::All,
    }
}

/// Compare without telling by the time it takes how much was right.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    let mut d = a.len() ^ b.len();
    for i in 0..b.len() {
        d |= (std::hint::black_box(a.get(i).copied().unwrap_or(0)) ^ b[i]) as usize;
    }
    std::hint::black_box(d) == 0
}

/// `Content-Disposition` that every browser reads right: an ASCII name, and the real one.
pub fn attachment(name: &str) -> String {
    let plain: String = name.chars().map(|c| if c.is_ascii() && !c.is_ascii_control() && !"\"\\%".contains(c) { c } else { '_' }).collect();
    let mut full = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            full.push(b as char);
        } else {
            full += &format!("%{b:02X}");
        }
    }
    format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{full}")
}

pub fn reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        206 => "Partial Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Content Too Large",
        416 => "Range Not Satisfiable",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        507 => "Insufficient Storage",
        _ => "Error",
    }
}
/// The first part of an answer. What is said here is said with every one.
pub fn head(w: &mut impl Write, code: u16, kind: &str, length: u64, more: &[(&str, &str)]) -> io::Result<()> {
    let mut s = format!(
        "HTTP/1.1 {code} {}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nConnection: close\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\nCross-Origin-Resource-Policy: same-origin\r\n",
        reason(code)
    );
    for (k, v) in more {
        s += &format!("{k}: {v}\r\n");
    }
    s += "\r\n";
    w.write_all(s.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn read(s: &str) -> Result<(Request, Vec<u8>), Bad> {
        read_head(&mut s.as_bytes(), Duration::from_secs(1))
    }
    #[test]
    fn a_request_is_read() {
        let (r, rest) = read("PUT /a/b?c=d HTTP/1.1\r\nHost: x:1\r\nX-A:  b \r\ncontent-length: 5\r\n\r\nhel").unwrap();
        assert_eq!((r.method.as_str(), r.path.as_str(), r.header("HOST"), r.header("x-a"), r.length), ("PUT", "/a/b", Some("x:1"), Some("b"), Some(5)));
        assert_eq!(rest, b"hel");
    }
    #[test]
    fn nonsense_is_refused() {
        for (s, code) in [
            ("", 400),
            ("GET / HTTP/1.1\r\nHost: a", 400),
            ("GET  / HTTP/1.1\r\n\r\n", 400),
            ("GET http://x/ HTTP/1.1\r\n\r\n", 400),
            ("GET / HTTP/2\r\n\r\n", 400),
            ("get / HTTP/1.1\r\n\r\n", 400),
            ("GET / HTTP/1.1\r\nHost : a\r\n\r\n", 400),
            ("GET / HTTP/1.1\r\n folded: a\r\n\r\n", 400),
            ("GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n", 400),
            ("PUT / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n", 400),
            ("PUT / HTTP/1.1\r\nContent-Length: +1\r\n\r\n", 400),
            ("PUT / HTTP/1.1\r\nContent-Length: 99999999999999999999999\r\n\r\n", 413),
            ("PUT / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n", 411),
        ] {
            assert_eq!(read(s).unwrap_err(), Bad(code), "{s:?}");
        }
        assert_eq!(read(&format!("GET / HTTP/1.1\r\nA: {}\r\n\r\n", "a".repeat(HEAD))).unwrap_err(), Bad(431));
        assert_eq!(read(&format!("GET / HTTP/1.1\r\n{}\r\n", "A: b\r\n".repeat(HEADERS + 1))).unwrap_err(), Bad(431));
    }
    #[test]
    fn ranges() {
        use Range::*;
        for (h, size, r) in [
            ("bytes=0-", 10, Part(0, 9)),
            ("bytes=3-5", 10, Part(3, 5)),
            ("bytes=3-500", 10, Part(3, 9)),
            ("bytes=-4", 10, Part(6, 9)),
            ("bytes=-40", 10, Part(0, 9)),
            ("bytes=10-", 10, Impossible),
            ("bytes=-0", 10, Impossible),
            ("bytes=0-", 0, Impossible),
            ("bytes=5-3", 10, All),
            ("bytes=1-2,4-5", 10, All),
            ("bytes=99999999999999999999999-", 10, Impossible),
            ("items=1-2", 10, All),
        ] {
            assert_eq!(range(Some(h), size), r, "{h}");
        }
        assert_eq!(range(None, 5), All);
    }
    #[test]
    fn tokens_are_compared_whole() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abd", b"abc") && !same(b"ab", b"abc") && !same(b"abcd", b"abc") && !same(b"", b"abc"));
    }
    #[test]
    fn names_in_headers_cannot_break_out() {
        assert_eq!(attachment("a \"b\".txt"), "attachment; filename=\"a _b_.txt\"; filename*=UTF-8''a%20%22b%22.txt");
        assert!(attachment("ü\r\nX: y").ends_with("''%C3%BC%0D%0AX%3A%20y"));
    }
}
