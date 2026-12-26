//! Send files to devices nearby, and take theirs.
#![cfg(windows)]
mod gate;
mod os;
mod page;
mod popup;
mod state;
mod words;

pub use gate::helper;
use lh_kit::{icons, store, Cx, Module, Ui, View};
use popup::{Popup, Target};
use state::{Ev, Link, Net, Pair, Phone, Shared, Stage, Tell};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Share {
    s: Shared,
    rx: Option<Receiver<Ev>>,
}

impl Module for Share {
    fn id(&self) -> &'static str {
        "share"
    }
    fn title(&self) -> &'static str {
        "Share"
    }
    fn icon(&self) -> char {
        icons::SHARE
    }
    fn start(&mut self, cx: &Cx) {
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let mut s = self.s.borrow_mut();
        s.set = store::load("share");
        s.name_told = s.set.name.clone();
        s.tell = Some(Tell(tx, cx.waker("share")));
        s.in_send_to = os::in_send_to();
        if s.set.on {
            // Not by the user's hand just now, so only paired devices see it.
            s.turn_on(false);
        }
        let target = s.set.target;
        drop(s);
        if target {
            let w = Target::open(&self.s, cx);
            self.s.borrow_mut().target = Some(w);
        }
    }
    fn page(&mut self, ui: &mut Ui) {
        page::draw(&self.s, ui);
    }
    fn wake(&mut self, cx: &Cx) {
        let mut s = self.s.borrow_mut();
        while let Some(e) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) {
            s.hear(&self.s, cx, e);
        }
        cx.repaint_all();
    }
    fn timer(&mut self, cx: &Cx, key: u8) {
        if !self.s.borrow_mut().tidy(cx) {
            cx.timer("share", key, None);
        }
        cx.repaint_all();
    }
    fn command(&mut self, cx: &Cx, args: &[String]) {
        if args.first().is_some_and(|a| a == "send") {
            let v: Vec<String> = args[1..].iter().filter(|a| Path::new(a).is_absolute() && Path::new(a).exists()).cloned().collect();
            if !v.is_empty() {
                let mut s = self.s.borrow_mut();
                s.pending = v;
                s.call_phones();
                s.options = false;
            }
        }
        cx.show_main(Some("share"));
        cx.repaint_all();
    }
    fn notice(&mut self, _: &Cx) {
        if let Some(p) = &self.s.borrow().last {
            lh_os::util::reveal(&p.to_string_lossy());
        }
    }
    fn stop(&mut self, cx: &Cx) {
        let mut s = self.s.borrow_mut();
        s.phone_off(cx);
        // Wait for it: the others should hear that this PC is gone.
        s.turn_off(cx, true);
    }

    fn demo(&mut self) {
        let mut s = self.s.borrow_mut();
        let peer = |id: &str, name: &str, os: &str, trusted: bool| rf_nearby::Peer { id: id.into(), name: name.into(), os: os.into(), trusted, ..Default::default() };
        s.set.name = "Studio PC".into();
        s.name_told = s.set.name.clone();
        s.set.folder = r"C:\Users\Sam\Downloads\Lighthouse".into();
        s.net = Net::On;
        s.until = Some(Instant::now() + Duration::from_secs(9 * 60 - 20));
        s.peers = vec![peer("a", "Anna's laptop", "windows", true), peer("b", "Living room", "linux", true), peer("quick:p", "Pixel 9", "android", false), peer("c", "Jonas MacBook", "macos", false)];
        s.trusted = s.peers[..2].to_vec();
        s.phone_on = true;
        let url = "http://192.168.1.24:51822/q8XbT0vJw3kLm_Zr5yNcEa7d".to_string();
        s.phone = Some(Phone { code: state::picture(&url), url, server: None, addresses: vec![], at: None, seen: Some("iPhone".into()) });
        s.up = vec![("Boarding pass.pdf".into(), r"C:\a".into(), 412_000), ("Trip/IMG_2041.jpg".into(), r"C:\b".into(), 4_812_000)];
        let mut m = s.fresh(Link::Near(1), "Anna's laptop", "Holiday.mp4".into(), 1, 734_003_200);
        m.done = 298_000_000;
        m.rate.bps = 61.0 * 1048576.0;
        s.push(m);
        let mut m = s.fresh(Link::Phone(2), "iPhone", "IMG_2040.heic and 11 more".into(), 12, 38_300_000);
        (m.incoming, m.stage, m.done) = (true, Stage::Done, 38_300_000);
        m.paths = vec![r"C:\Users\Sam\Downloads\Lighthouse\IMG_2040.heic".into()];
        s.moves.push(m);
    }
    fn shots(&mut self) -> Vec<(String, (f32, f32), Box<dyn View>)> {
        let mut s = self.s.borrow_mut();
        let ask = {
            let mut m = s.fresh(Link::Near(8), "Jonas MacBook", "Offer 2026.pdf and 3 more".into(), 4, 19_400_000);
            (m.incoming, m.stage) = (true, Stage::Asking(8));
            m
        };
        let going = {
            let mut m = s.fresh(Link::Phone(9), "iPhone", "IMG_2040.heic and 11 more".into(), 12, 38_300_000);
            (m.incoming, m.done) = (true, 21_000_000);
            m.rate.bps = 9.4 * 1048576.0;
            m
        };
        let done = {
            let mut m = s.fresh(Link::Phone(10), "iPhone", "IMG_2040.heic and 11 more".into(), 12, 38_300_000);
            (m.incoming, m.stage) = (true, Stage::Done);
            m.paths = vec![r"C:\Users\Sam\Downloads\Lighthouse\IMG_2040.heic".into()];
            m
        };
        let ids = [ask.id, going.id, done.id];
        s.pair = Some(Pair::new("c", "Jonas MacBook", "482913"));
        // Apart from the page's own, so that its picture stays as it is.
        let apart: Shared = Default::default();
        {
            let mut a = apart.borrow_mut();
            a.moves = vec![ask, going, done];
            a.pair = s.pair.take();
        }
        let files: Shared = Default::default();
        {
            let mut f = files.borrow_mut();
            f.net = Net::On;
            f.set.name = "Studio PC".into();
            f.peers = s.peers.clone();
            f.trusted = s.trusted.clone();
            f.pending = vec!["C:\\Report.pdf".into(), "C:\\Numbers.xlsx".into(), "C:\\Plan".into()];
        }
        let options: Shared = Default::default();
        {
            let mut o = options.borrow_mut();
            o.name_told = s.name_told.clone();
            (o.options, o.net, o.set, o.trusted, o.in_send_to) = (true, Net::On, s.set.clone(), s.trusted.clone(), true);
        }
        let shut: Shared = Default::default();
        {
            let mut f = shut.borrow_mut();
            (f.net, f.phone_on, f.gate) = (Net::On, true, gate::Gate::Shut);
            f.set.name = "Studio PC".into();
        }
        let page = (760.0, 588.0);
        vec![
            ("ask".into(), state::POPUP, Box::new(Popup::incoming(apart.clone(), ids[0]))),
            ("going".into(), state::POPUP, Box::new(Popup::incoming(apart.clone(), ids[1]))),
            ("done".into(), state::POPUP, Box::new(Popup::incoming(apart.clone(), ids[2]))),
            ("pair".into(), state::POPUP, Box::new(Popup::pairing(apart))),
            ("off".into(), page, Box::new(page::Alone(Default::default()))),
            ("ready".into(), page, Box::new(page::Alone(files))),
            ("options".into(), page, Box::new(page::Alone(options))),
            ("shut".into(), page, Box::new(page::Alone(shut))),
            ("target".into(), (popup::TARGET, popup::TARGET), Box::new(Target { s: self.s.clone() })),
        ]
    }
}
