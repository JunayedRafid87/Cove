//! What needs no Windows: sharing out traffic, history, addresses, words for numbers.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Not the path of a program, but a group that has one name for the user.
pub const SERVICES: &str = "*services";
pub const SYSTEM: &str = "*windows";
/// The key of everything together in the history.
pub const ALL: &str = "";

// ---- words ------------------------------------------------------------------------------------

/// `820 B`, `1.4 KB`, `12 MB`, `3.2 GB`.
pub fn size(b: u64) -> String {
    if b < 1024 {
        return format!("{b} B");
    }
    let (mut v, mut i) = (b as f64 / 1024.0, 0);
    // 999.5 would be written as 1000 (four digits where three fit).
    while v >= 999.5 && i < 4 {
        v /= 1024.0;
        i += 1;
    }
    let u = ["KB", "MB", "GB", "TB", "PB"][i];
    if v < 9.95 {
        format!("{v:.1} {u}")
    } else {
        format!("{v:.0} {u}")
    }
}
/// Bytes per second. What is too little to matter is said so.
pub fn speed(b: f32) -> String {
    if b < 1.0 {
        "0 KB/s".into()
    } else if b < 1024.0 {
        "<1 KB/s".into()
    } else {
        format!("{}/s", size(b as u64))
    }
}
/// The next round number, for the top of a chart: 1, 2 or 5 times a power of ten, in units of 1024.
pub fn round_up(v: f32) -> f32 {
    let mut unit = 1.0f32;
    while v / unit > 1000.0 {
        unit *= 1024.0;
    }
    for d in [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1024.0] {
        if v <= d * unit {
            return d * unit;
        }
    }
    v
}
/// What a port is mostly used for.
pub fn port(p: u16) -> String {
    match p {
        443 | 8443 => "Secure web",
        80 | 8080 => "Web",
        53 | 853 => "Looking up names",
        25 | 465 | 587 => "Sending mail",
        110 | 143 | 993 | 995 => "Mail",
        20 | 21 | 989 | 990 => "File transfer",
        22 => "Secure remote access",
        3389 => "Remote desktop",
        139 | 445 => "Shared folders",
        123 => "Time",
        631 | 9100 => "Printing",
        1883 | 8883 => "Smart devices",
        3478..=3481 | 5349 | 19302..=19309 => "Calls",
        5222 | 5223 | 5228..=5230 => "Messages",
        1935 => "Streaming",
        6881..=6889 => "File sharing",
        27015..=27050 => "Steam",
        25565 => "Minecraft",
        _ => return format!("Port {p}"),
    }
    .into()
}

// ---- addresses --------------------------------------------------------------------------------

/// An IPv4 address in the clothes of an IPv6 one is still the same.
pub fn plain(a: IpAddr) -> IpAddr {
    match a {
        IpAddr::V6(v) => v.to_ipv4_mapped().map_or(a, IpAddr::V4),
        _ => a,
    }
}
/// This computer itself, or nobody.
pub fn is_self(a: IpAddr) -> bool {
    let a = plain(a);
    a.is_loopback() || a.is_unspecified()
}
/// In the same house, not on the internet: never ask anyone for its name.
pub fn is_near(a: IpAddr) -> bool {
    match plain(a) {
        IpAddr::V4(v) => {
            let o = v.octets();
            v.is_private() || v.is_loopback() || v.is_link_local() || v.is_unspecified() || v.is_broadcast() || v.is_multicast() || (o[0] == 100 && o[1] & 0xc0 == 64)
        }
        IpAddr::V6(v) => {
            let s = v.segments()[0];
            v.is_loopback() || v.is_unspecified() || v.is_multicast() || s & 0xffc0 == 0xfe80 || s & 0xfe00 == 0xfc00
        }
    }
}

/// An open connection to another computer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conn {
    pub pid: u32,
    pub to: IpAddr,
    pub port: u16,
}
fn u32_at(b: &[u8], i: usize) -> u32 {
    b.get(i..i + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
}
fn port_at(b: &[u8], i: usize) -> u16 {
    b.get(i..i + 2).map_or(0, |b| u16::from_be_bytes(b.try_into().unwrap()))
}
fn v4_at(b: &[u8], i: usize) -> IpAddr {
    IpAddr::V4(b.get(i..i + 4).map_or(Ipv4Addr::UNSPECIFIED, |b| <[u8; 4]>::try_from(b).unwrap().into()))
}
fn v6_at(b: &[u8], i: usize) -> IpAddr {
    IpAddr::V6(b.get(i..i + 16).map_or(Ipv6Addr::UNSPECIFIED, |b| <[u8; 16]>::try_from(b).unwrap().into()))
}
fn rows(b: &[u8], size: usize) -> impl Iterator<Item = &[u8]> {
    b.get(4..).unwrap_or_default().chunks_exact(size).take(u32_at(b, 0) as usize)
}
/// Reads what `GetExtendedTcpTable` wrote (rows with the owner). Only established connections to elsewhere.
pub fn tcp(b: &[u8], v6: bool, out: &mut Vec<Conn>) {
    const ESTABLISHED: u32 = 5;
    let one = |r: &[u8]| match v6 {
        false => (u32_at(r, 0), v4_at(r, 4), v4_at(r, 12), port_at(r, 16), u32_at(r, 20)),
        true => (u32_at(r, 48), v6_at(r, 0), v6_at(r, 24), port_at(r, 44), u32_at(r, 52)),
    };
    for r in rows(b, if v6 { 56 } else { 24 }) {
        let (state, from, to, port, pid) = one(r);
        if state == ESTABLISHED && !is_self(to) && from != to {
            out.push(Conn { pid, to: plain(to), port });
        }
    }
}
/// Reads what `GetExtendedUdpTable` wrote: the programs that listen to more than this computer.
pub fn udp(b: &[u8], v6: bool, out: &mut BTreeSet<u32>) {
    for r in rows(b, if v6 { 28 } else { 12 }) {
        let (a, pid) = if v6 { (v6_at(r, 0), u32_at(r, 24)) } else { (v4_at(r, 0), u32_at(r, 8)) };
        if !plain(a).is_loopback() {
            out.insert(pid);
        }
    }
}

/// One event of Microsoft-Windows-Kernel-Network: process, bytes, received. None for events without
/// data and for what never leaves the computer.
pub fn event(id: u16, b: &[u8]) -> Option<(u32, u32, bool)> {
    let (v6, received) = match id {
        10 | 42 => (false, false),
        11 | 43 => (false, true),
        26 | 58 => (true, false),
        27 | 59 => (true, true),
        _ => return None,
    };
    if b.len() < if v6 { 40 } else { 16 } {
        return None;
    }
    let (x, y) = if v6 { (v6_at(b, 8), v6_at(b, 24)) } else { (v4_at(b, 8), v4_at(b, 12)) };
    if plain(x).is_loopback() || plain(y).is_loopback() || x == y {
        return None;
    }
    Some((u32_at(b, 0), u32_at(b, 4), received))
}

// ---- the messages of the helper -----------------------------------------------------------------

/// Bytes received and sent, by process.
pub type ByPid = std::collections::HashMap<u32, (u64, u64)>;
/// In place of a count: counting could not start, and why.
pub const FAILED: u32 = u32::MAX;
/// More processes than this is not a message of ours.
pub const MOST: u32 = 100_000;

pub fn pack(m: &ByPid) -> Vec<u8> {
    let mut b = Vec::with_capacity(4 + m.len() * 20);
    b.extend((m.len() as u32).to_le_bytes());
    for (pid, (d, u)) in m {
        b.extend(pid.to_le_bytes());
        b.extend(d.to_le_bytes());
        b.extend(u.to_le_bytes());
    }
    b
}
/// The part of a message after its count.
pub fn unpack(b: &[u8], to: &mut ByPid) {
    for r in b.as_chunks::<20>().0 {
        let n = |i: usize| u64::from_le_bytes(r[i..i + 8].try_into().unwrap());
        let e = to.entry(u32_at(r, 0)).or_default();
        e.0 = e.0.saturating_add(n(4));
        e.1 = e.1.saturating_add(n(12));
    }
}

// ---- estimate ---------------------------------------------------------------------------------

/// What is known about a program that has connections.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hint {
    /// Bytes it moved in ways that include the network, in the same time.
    pub moved: u64,
    pub conns: u32,
}
/// Shares out what the network adapter counted. The sum is exactly `total`, unless there is nobody to give it to.
pub fn share(total: (u64, u64), hints: &[Hint]) -> Vec<(u64, u64)> {
    // Nobody can have moved more over the network than went over it; whatever is above was something else.
    let most = total.0.saturating_add(total.1);
    let mut w: Vec<f64> = hints.iter().map(|h| h.moved.min(most) as f64).collect();
    let mut sum: f64 = w.iter().sum();
    if sum == 0.0 {
        // No trace at all: the connections are the best there is.
        w = hints.iter().map(|h| h.conns as f64).collect();
        sum = w.iter().sum();
    }
    if sum == 0.0 {
        return vec![(0, 0); hints.len()];
    }
    let mut out: Vec<(u64, u64)> = w.iter().map(|w| ((total.0 as f64 * w / sum) as u64, (total.1 as f64 * w / sum) as u64)).collect();
    // What rounding left over goes to the biggest.
    let big = (0..w.len()).max_by(|a, b| w[*a].total_cmp(&w[*b])).unwrap_or(0);
    let (d, u) = out.iter().fold((0u64, 0u64), |s, x| (s.0 + x.0, s.1 + x.1));
    out[big].0 = (out[big].0 + total.0).saturating_sub(d);
    out[big].1 = (out[big].1 + total.1).saturating_sub(u);
    out
}

// ---- programs ---------------------------------------------------------------------------------

/// What stays the same when a program updates itself into another folder (`app-1.0.9`, `124.0.6367`).
pub fn ident(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.to_lowercase().chars() {
        if !(c.is_ascii_digit() || c == '.' && out.ends_with('#')) {
            out.push(c);
        } else if !out.ends_with('#') {
            out.push('#');
        }
    }
    out
}
/// Whether this is the full path of a program on a drive. The helper with rights takes nothing else.
pub fn is_program(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() > 7
        && b.len() < 1000
        && b[0].is_ascii_alphabetic()
        && &b[1..3] == b":\\"
        && path.to_ascii_lowercase().ends_with(".exe")
        && !path[3..].contains(['/', ':', '"', '|', '*', '?', '<', '>'])
        && !path.chars().any(|c| c.is_control())
        && path[3..].split('\\').all(|p| !p.is_empty() && !p.ends_with(['.', ' ']))
}

// ---- history ----------------------------------------------------------------------------------

const DAY: i64 = 24;
/// So many days are kept, the last ones by the hour.
pub const KEEP: i64 = 31;
const FINE: i64 = 2;

type Hour = BTreeMap<u32, (u64, u64)>;
/// Traffic by local hour and program. Hours are counted from 1970; a whole day stands at its first hour.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    /// Programs; the hours name them by their place here.
    names: Vec<String>,
    hours: BTreeMap<i64, Hour>,
    /// Programs that have used the internet before, in the form of [`ident`].
    pub known: BTreeSet<String>,
    /// Those that were new lately: when (seconds since 1970) and which.
    pub fresh: Vec<(i64, String)>,
    /// When all this began.
    pub since: i64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Range {
    Live,
    Today,
    Week,
    Month,
}
impl Range {
    fn days(self) -> i64 {
        match self {
            Range::Live | Range::Today => 1,
            Range::Week => 7,
            Range::Month => 30,
        }
    }
    fn from(self, hour: i64) -> i64 {
        (hour.div_euclid(DAY) + 1 - self.days()) * DAY
    }
}
impl History {
    pub fn names(&self) -> &[String] {
        &self.names
    }
    pub fn add(&mut self, hour: i64, key: &str, down: u64, up: u64) {
        if down == 0 && up == 0 {
            return;
        }
        let i = match self.names.iter().position(|n| n == key) {
            Some(i) => i,
            None => {
                self.names.push(key.into());
                self.names.len() - 1
            }
        };
        let e = self.hours.entry(hour).or_default().entry(i as u32).or_default();
        *e = (e.0.saturating_add(down), e.1.saturating_add(up));
    }
    /// Every program and what it used, the hungriest first, without the total.
    pub fn sums(&self, r: Range, hour: i64) -> Vec<(&str, (u64, u64))> {
        let mut s = vec![(0u64, 0u64); self.names.len()];
        for h in self.hours.range(r.from(hour)..=hour).map(|h| h.1) {
            for (i, v) in h {
                if let Some(s) = s.get_mut(*i as usize) {
                    *s = (s.0.saturating_add(v.0), s.1.saturating_add(v.1));
                }
            }
        }
        let mut v: Vec<_> = self.names.iter().map(|n| n.as_str()).zip(s).filter(|(n, s)| *n != ALL && s.0 + s.1 > 0).collect();
        v.sort_by(|a, b| (b.1 .0 + b.1 .1).cmp(&(a.1 .0 + a.1 .1)).then(a.0.cmp(b.0)));
        v
    }
    /// The bars of a chart: by the hour for today, else by the day.
    pub fn series(&self, key: &str, r: Range, hour: i64) -> Vec<(u64, u64)> {
        let step = if r.days() == 1 { 1 } else { DAY };
        let from = r.from(hour);
        let mut out = vec![(0, 0); (r.days() * DAY / step) as usize];
        let Some(i) = self.names.iter().position(|n| n == key) else { return out };
        for (h, m) in self.hours.range(from..=hour) {
            if let (Some(v), Some(o)) = (m.get(&(i as u32)), out.get_mut(((h - from) / step) as usize)) {
                *o = (o.0 + v.0, o.1 + v.1);
            }
        }
        out
    }
    /// Put days together that are over, forget what is too old, and the names nobody uses any more.
    pub fn prune(&mut self, hour: i64) {
        let today = hour.div_euclid(DAY);
        let mut hours = BTreeMap::<i64, Hour>::new();
        for (h, m) in std::mem::take(&mut self.hours) {
            let day = h.div_euclid(DAY);
            // A clock that was wrong for a while must not leave bars in the future for ever.
            if day <= today - KEEP || day > today + 1 {
                continue;
            }
            let to = hours.entry(if day <= today - FINE { day * DAY } else { h }).or_default();
            for (i, v) in m {
                let e = to.entry(i).or_default();
                *e = (e.0.saturating_add(v.0), e.1.saturating_add(v.1));
            }
        }
        let mut place = vec![None; self.names.len()];
        let old = std::mem::take(&mut self.names);
        for m in hours.values_mut() {
            *m = std::mem::take(m)
                .into_iter()
                .filter_map(|(i, v)| {
                    let n = old.get(i as usize)?;
                    let p = *place[i as usize].get_or_insert_with(|| {
                        self.names.push(n.clone());
                        self.names.len() as u32 - 1
                    });
                    Some((p, v))
                })
                .collect();
        }
        self.hours = hours;
    }
    /// A program was seen on the internet. True the first time, except that on the first day ever nothing is news.
    pub fn meet(&mut self, key: &str, now: i64, quiet: bool) -> bool {
        let new = self.known.insert(ident(key)) && !quiet;
        if new {
            self.fresh.insert(0, (now, key.into()));
            self.fresh.truncate(50);
        }
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        for (b, s) in [(0, "0 B"), (1023, "1023 B"), (1024, "1.0 KB"), (1434, "1.4 KB"), (12 << 20, "12 MB"), (1023 << 20, "1.0 GB"), (u64::MAX, "16384 PB")] {
            assert_eq!(size(b), s);
        }
        assert_eq!((speed(0.0), speed(30.0), speed(2048.0)), ("0 KB/s".into(), "<1 KB/s".into(), "2.0 KB/s".into()));
        assert_eq!((round_up(3.0), round_up(900.0), round_up(1500.0), round_up(3.0 * 1048576.0)), (5.0, 1024.0, 2048.0, 5.0 * 1048576.0));
        assert_eq!((port(443).as_str(), port(50000).as_str()), ("Secure web", "Port 50000"));
    }
    #[test]
    fn near_and_far() {
        for a in ["10.1.2.3", "192.168.0.1", "172.16.0.1", "100.64.0.1", "169.254.1.1", "127.0.0.1", "224.0.0.251", "::1", "fe80::1", "fd00::1", "ff02::1", "::ffff:192.168.1.1"] {
            assert!(is_near(a.parse().unwrap()), "{a}");
        }
        for a in ["1.1.1.1", "172.32.0.1", "100.128.0.1", "2606:4700::1111", "::ffff:8.8.8.8"] {
            assert!(!is_near(a.parse().unwrap()), "{a}");
        }
    }
    fn row4(state: u32, from: [u8; 4], to: [u8; 4], port: u16, pid: u32) -> Vec<u8> {
        [&state.to_le_bytes()[..], &from, &[0; 4], &to, &port.to_be_bytes(), &[0; 2], &pid.to_le_bytes()].concat()
    }
    #[test]
    fn tables() {
        let mut b = 3u32.to_le_bytes().to_vec();
        b.extend(row4(5, [10, 0, 0, 2], [1, 2, 3, 4], 443, 77));
        b.extend(row4(5, [127, 0, 0, 1], [127, 0, 0, 1], 80, 78));
        b.extend(row4(2, [0; 4], [0; 4], 0, 79));
        // What is behind the last row is noise.
        b.extend(row4(5, [10, 0, 0, 2], [9, 9, 9, 9], 1, 80));
        let mut c = vec![];
        tcp(&b, false, &mut c);
        assert_eq!(c, [Conn { pid: 77, to: "1.2.3.4".parse().unwrap(), port: 443 }]);
        let to: Ipv6Addr = "2606::1".parse().unwrap();
        let r = [&1u32.to_le_bytes()[..], &[1; 16], &[0; 8], &to.octets(), &[0; 4], &443u16.to_be_bytes(), &[0; 2], &5u32.to_le_bytes(), &9u32.to_le_bytes()].concat();
        tcp(&r, true, &mut c);
        assert_eq!(c[1], Conn { pid: 9, to: to.into(), port: 443 });
        let u = [&2u32.to_le_bytes()[..], &[0; 8], &5u32.to_le_bytes(), &[127, 0, 0, 1, 0, 0, 0, 0], &6u32.to_le_bytes()].concat();
        let mut s = BTreeSet::new();
        udp(&u, false, &mut s);
        assert_eq!(s, BTreeSet::from([5]));
        tcp(&[], false, &mut c);
        tcp(&u32::MAX.to_le_bytes(), true, &mut c);
        assert_eq!(c.len(), 2);
    }
    #[test]
    fn events() {
        let e = |a: [u8; 4], b: [u8; 4]| [&7u32.to_le_bytes()[..], &1500u32.to_le_bytes(), &a, &b, &[0; 8]].concat();
        assert_eq!(event(11, &e([1, 1, 1, 1], [10, 0, 0, 2])), Some((7, 1500, true)));
        assert_eq!(event(42, &e([1, 1, 1, 1], [10, 0, 0, 2])), Some((7, 1500, false)));
        assert_eq!(event(10, &e([127, 0, 0, 1], [127, 0, 0, 1])), None);
        assert_eq!(event(10, &e([10, 0, 0, 2], [10, 0, 0, 2])), None);
        assert_eq!(event(12, &e([1, 1, 1, 1], [10, 0, 0, 2])), None);
        assert_eq!(event(26, &e([1, 1, 1, 1], [10, 0, 0, 2])), None);
    }
    #[test]
    fn messages() {
        let m = ByPid::from([(1, (2, 3)), (4, (5, 6))]);
        let b = pack(&m);
        assert_eq!(b[..4], 2u32.to_le_bytes());
        let mut n = ByPid::new();
        unpack(&b[4..], &mut n);
        assert_eq!(n, m);
        unpack(&b[4..], &mut n);
        assert_eq!(n[&4], (10, 12));
    }
    #[test]
    fn sharing() {
        let h = |moved, conns| Hint { moved, conns };
        let s = share((1000, 101), &[h(300, 1), h(100, 1), h(0, 5)]);
        assert_eq!(s.iter().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1)), (1000, 101));
        assert_eq!((s[1], s[2]), ((250, 25), (0, 0)));
        // One that copies files all day does not get everything.
        let s = share((1000, 0), &[h(u64::MAX, 1), h(1000, 1)]);
        assert_eq!(s, [(500, 0), (500, 0)]);
        assert_eq!(share((90, 0), &[h(0, 1), h(0, 2)]), [(30, 0), (60, 0)]);
        assert_eq!(share((90, 0), &[h(0, 0)]), [(0, 0)]);
        assert!(share((90, 0), &[]).is_empty());
    }
    #[test]
    fn days() {
        let now = 500 * DAY + 15;
        let mut h = History::default();
        h.add(now, "a", 10, 1);
        h.add(now, ALL, 10, 1);
        h.add(now - 3, "a", 5, 0);
        h.add(now - DAY, "b", 7, 7);
        h.add(now - 5 * DAY, "b", 1, 0);
        h.add(now - 5 * DAY + 1, "b", 1, 0);
        h.add(now - 40 * DAY, "old", 1, 0);
        h.add(now + 90 * DAY, "future", 1, 0);
        assert_eq!(h.sums(Range::Today, now), [("a", (15, 1))]);
        let week = h.series("b", Range::Week, now);
        let sums: Vec<_> = h.sums(Range::Week, now).into_iter().map(|(n, s)| (n.to_string(), s)).collect();
        h.prune(now);
        assert_eq!(h.series("b", Range::Week, now), week);
        assert_eq!((week.len(), week[5], week[1]), (7, (7, 7), (2, 0)));
        assert_eq!(h.sums(Range::Week, now).into_iter().map(|(n, s)| (n.to_string(), s)).collect::<Vec<_>>(), sums);
        assert_eq!((h.names.len(), h.hours.len()), (3, 4));
        let t = h.series("a", Range::Today, now);
        assert_eq!((t.len(), t[12], t[15]), (24, (5, 0), (10, 1)));
        assert_eq!(h.series("a", Range::Month, now).len(), 30);
        let s = serde_json::to_string(&h).unwrap();
        assert_eq!(serde_json::from_str::<History>(&s).unwrap(), h);
    }
    #[test]
    fn paths() {
        assert_eq!(ident(r"C:\D\app-1.0.9001\Discord.exe"), ident(r"c:\d\app-1.0.9017\discord.exe"));
        assert_ne!(ident(r"C:\a\b.exe"), ident(r"C:\a\c.exe"));
        for p in [r"C:\a\b.exe", r"d:\Program Files (x86)\Ä\b c.EXE"] {
            assert!(is_program(p), "{p}");
        }
        for p in ["", "b.exe", r"\\srv\a\b.exe", r"C:\a\..\b.exe", r"C:\a\b.dll", r"C:b\cdef.exe", "C:\\a\\b.exe\" x.exe", r"C:\a\b.txt:c.exe", r"C:\a|b.exe", r"C:\a\\b.exe"] {
            assert!(!is_program(p), "{p}");
        }
    }
    #[test]
    fn news() {
        let mut h = History::default();
        assert!(!h.meet(r"C:\1\a.exe", 1, true));
        assert!(!h.meet(r"C:\2\a.exe", 1, false));
        assert!(h.meet(r"C:\b.exe", 2, false) && !h.meet(r"C:\b.exe", 3, false));
        assert_eq!(h.fresh.len(), 1);
    }
}
