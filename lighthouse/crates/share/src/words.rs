//! How sizes, names and problems are said.

pub fn bytes(n: u64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    let (mut v, mut i) = (n as f64 / 1024.0, 0);
    while v >= 1023.5 && i < 3 {
        v /= 1024.0;
        i += 1;
    }
    let u = ["KB", "MB", "GB", "TB"][i];
    if v < 9.95 {
        format!("{v:.1} {u}")
    } else {
        format!("{v:.0} {u}")
    }
}
pub fn files(n: u64) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}
/// `Trip.zip and 2 more`.
pub fn names(v: &[String]) -> String {
    match v {
        [] => "Files".into(),
        [a] => plain(a),
        [a, b] => format!("{} and {}", plain(a), plain(b)),
        [a, r @ ..] => format!("{} and {} more", plain(a), r.len()),
    }
}
/// A name from another device, without what could mislead: line ends, invisible letters, changes of direction.
pub fn plain(s: &str) -> String {
    let bad = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let s: String = s.chars().filter(|c| !bad(*c)).take(200).collect();
    if s.trim().is_empty() { "Unnamed".into() } else { s.trim().into() }
}
/// 482913 → `482 913`.
pub fn code(s: &str) -> String {
    if s.len() == 6 && s.is_ascii() { format!("{} {}", &s[..3], &s[3..]) } else { s.into() }
}
/// Reasons as rf-nearby gives them; the words it promises not to change are looked for.
pub fn problem(e: Option<&str>) -> String {
    let e = e.unwrap_or_default();
    let known = [
        ("only takes files from its trusted devices", "It only takes files from paired devices. Pair first."),
        ("declined", "Declined on the other device."),
        ("busy with other offers", "A question of yours is still open there."),
        ("arrived damaged", "A file arrived damaged. Send it again; the rest is kept."),
        ("did not answer", "The other device does not answer."),
        ("no answer", "Nobody answered on the other device."),
        ("timed out", "The connection was lost."),
        ("connection lost", "The connection was lost."),
        ("closed by peer", "The other device ended it."),
        ("not enough space", "The disk is full."),
        ("No space left", "The disk is full."),
    ];
    match known.iter().find(|k| e.contains(k.0)) {
        Some(k) => k.1.into(),
        None if e.is_empty() => "It broke off halfway.".into(),
        None => {
            let mut c = e.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

/// How fast something goes, evened out a little.
#[derive(Default)]
pub struct Rate {
    from: Option<(std::time::Instant, u64)>,
    pub bps: f64,
}
impl Rate {
    pub fn at(&mut self, now: std::time::Instant, done: u64) {
        let Some((t, d)) = self.from else {
            self.from = Some((now, done));
            return;
        };
        let s = now.duration_since(t).as_secs_f64();
        if s >= 0.5 {
            let v = done.saturating_sub(d) as f64 / s;
            self.bps = if self.bps == 0.0 { v } else { self.bps * 0.6 + v * 0.4 };
            self.from = Some((now, done));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sizes() {
        assert_eq!([0, 1023, 1024, 10_000, 1_048_575, 5_242_880, 12 << 30].map(bytes), ["0 B", "1023 B", "1.0 KB", "9.8 KB", "1.0 MB", "5.0 MB", "12 GB"]);
    }
    #[test]
    fn lists_of_names() {
        let v = |s: &[&str]| names(&s.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!([v(&["a"]), v(&["a", "b"]), v(&["a", "b", "c"])], ["a", "a and b", "a and 2 more"]);
        assert_eq!(plain("x\u{202e}gpj.exe\n"), "xgpj.exe");
        assert_eq!(code("012345"), "012 345");
    }
    #[test]
    fn reasons_are_plain() {
        assert_eq!(problem(Some("the device declined")), "Declined on the other device.");
        assert_eq!(problem(Some("the disk said no")), "The disk said no");
    }
    #[test]
    fn speed_is_evened_out() {
        let (t, s) = (std::time::Instant::now(), std::time::Duration::from_secs(1));
        let mut r = Rate::default();
        r.at(t, 0);
        r.at(t + s, 100);
        assert_eq!(r.bps, 100.0);
        r.at(t + s * 2, 100);
        assert_eq!(r.bps, 60.0);
    }
}
