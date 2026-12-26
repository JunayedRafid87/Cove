//! Made-up programs and traffic, for pictures.
use crate::logic::{ALL, SERVICES, SYSTEM};
use crate::sys::Info;
use crate::work::{Common, Live, Remote, Shared, SPAN};
use std::sync::{Arc, Mutex};

pub const BROWSER: &str = r"C:\Program Files\Mozilla Firefox\firefox.exe";

pub fn make() -> Common {
    // Path, name, maker, connections, share of the traffic down and up.
    let all: [(&str, &str, &str, u32, f32, f32); 9] = [
        (BROWSER, "Firefox", "Mozilla Corporation", 14, 0.62, 0.20),
        (r"C:\Program Files (x86)\Steam\steam.exe", "Steam", "Valve Corporation", 5, 0.24, 0.05),
        (r"C:\Users\Ada\AppData\Local\Discord\app-1.0.9017\Discord.exe", "Discord", "Discord Inc.", 6, 0.06, 0.34),
        (r"C:\Users\Ada\AppData\Roaming\Spotify\Spotify.exe", "Spotify", "Spotify AB", 4, 0.05, 0.02),
        (r"C:\Users\Ada\AppData\Local\Microsoft\OneDrive\OneDrive.exe", "Microsoft OneDrive", "Microsoft Corporation", 3, 0.01, 0.33),
        (SERVICES, "Windows services", "", 7, 0.015, 0.03),
        (r"C:\Program Files\Mozilla Thunderbird\thunderbird.exe", "Thunderbird", "Mozilla Corporation", 2, 0.004, 0.02),
        (r"C:\Program Files\Weather Bar\weatherbar.exe", "Weather Bar", "", 1, 0.0, 0.0),
        (SYSTEM, "Windows", "", 1, 0.0, 0.0),
    ];
    let mut s = Shared::default();
    s.firewall = true;
    s.hour = lh_os::util::local_now().div_euclid(3600);
    let now = lh_os::util::now();
    s.hist.since = now - 40 * 86400;
    // The same each time.
    let mut seed = 11u32;
    let mut rnd = move || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / (1 << 24) as f32
    };
    for t in 0..SPAN + 2 {
        let x = t as f32;
        let hill = |at: f32, w: f32| (-((x - at) / w).powi(2)).exp();
        let d = 3.2e6 * hill(48.0, 10.0) + 5.1e6 * hill(121.0, 15.0) + 1.6e6 * hill(172.0, 9.0) + 3.5e5 + 5e5 * rnd();
        let u = 4.0e5 * hill(60.0, 14.0) + 9.0e5 * hill(140.0, 10.0) + 1.2e5 + 1.2e5 * rnd();
        s.total.ring.push_back((d, u));
        for (k, _, _, conns, a, b) in all {
            let l = s.apps.entry(k.into()).or_insert_with(|| Live { conns, ..Default::default() });
            l.now = (d * a * (0.8 + 0.4 * rnd()), u * b * (0.8 + 0.4 * rnd()));
            l.calm = l.now.0 + l.now.1;
            l.ring.push_back(l.now);
        }
        s.total.now = (d, u);
    }
    s.total.conns = 43;
    let day = s.hour.div_euclid(24);
    for h in (day - 29) * 24..=s.hour {
        let (d, hour) = (h.div_euclid(24), h.rem_euclid(24));
        // Awake from seven to midnight, more in the evening and on weekends.
        let busy = if hour < 7 { 0.02 } else { 0.35 + (-((hour as f32 - 20.0) / 3.5).powi(2)).exp() } * if (d + 3).rem_euclid(7) >= 5 { 1.6 } else { 1.0 };
        let all_of = 5.4e8 * busy * (0.4 + rnd());
        let mut sum = (0, 0);
        for (k, _, _, _, a, b) in all {
            let v = ((all_of * a) as u64, (all_of * 0.12 * b) as u64);
            sum = (sum.0 + v.0, sum.1 + v.1);
            s.hist.add(h, k, v.0, v.1);
        }
        s.hist.add(h, ALL, sum.0, sum.1);
    }
    const BLOCKED: &str = r"C:\Program Files\Free Converter\updater.exe";
    let more = [(BLOCKED, "Free Converter Updater", ""), (r"C:\Users\Ada\Downloads\setup-tool.exe", "Setup Tool", "Example Software")];
    for (k, n, m) in all.iter().map(|a| (a.0, a.1, a.2)).chain(more) {
        s.info.insert(k.into(), Info { name: n.into(), maker: m.into(), icon: None });
    }
    s.blocked = vec![BLOCKED.into()];
    s.hist.fresh = vec![(now - 5400, all[7].0.into()), (now - 3 * 86400, more[1].0.into())];
    for (to, port, count, host) in [
        ("34.107.243.93", 443, 1, Some("push.services.mozilla.com")),
        ("104.16.132.229", 443, 6, Some("cdn.example.com")),
        ("140.82.121.4", 443, 2, Some("github.com")),
        ("151.101.1.140", 443, 3, Some("www.example.org")),
        ("192.168.1.20", 445, 1, None),
        ("203.0.113.7", 443, 1, None),
    ] {
        let to = to.parse().unwrap();
        s.remotes.push(Remote { to, port, count });
        s.hosts.insert(to, host.map(|h| h.into()));
    }
    Arc::new(Mutex::new(s))
}
