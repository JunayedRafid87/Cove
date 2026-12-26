//! Which programs use the internet.
//!
//! `work` measures on a thread and keeps what it finds in `Shared`, `page` draws it, `sys` asks
//! Windows, `logic` calculates. `helper` and the writing half of `fire` run in a second copy of the
//! program with rights, and only after a click.
#![cfg(windows)]
mod demo;
mod fire;
mod helper;
mod logic;
mod page;
mod sys;
mod work;

use lh_kit::{icons, store, Cx, Module, Ui, View};
use page::{Alone, Link, Page, Place};
use work::{lock, Msg};

/// What the copy with rights does: `--net-helper count|block|unblock <what>`. True when it was done.
pub fn helper(args: &[String]) -> bool {
    helper::main(args)
}

pub struct Net {
    page: Page,
    /// The rules of the firewall were read once.
    ruled: bool,
    shown: bool,
}
impl Default for Net {
    fn default() -> Self {
        Net { page: Page::new(Default::default()), ruled: false, shown: false }
    }
}

impl Module for Net {
    fn id(&self) -> &'static str {
        "net"
    }
    fn title(&self) -> &'static str {
        "Network"
    }
    fn icon(&self) -> char {
        icons::NETWORK
    }
    fn start(&mut self, cx: &Cx) {
        self.page.options = store::load("net");
        let (tx, rx) = std::sync::mpsc::channel();
        let (common, waker) = (self.page.common.clone(), cx.waker("net"));
        {
            let mut c = lock(&common);
            c.hist = work::load();
            c.hour = lh_os::util::local_now().div_euclid(3600);
        }
        self.page.link = Some(Link { tx, waker });
        lh_os::util::thread("net", move || work::run(common, rx, waker));
    }
    fn command(&mut self, cx: &Cx, args: &[String]) {
        if args[0] == "exact" {
            self.page.count();
        }
        cx.show_main(Some("net"));
    }
    fn page(&mut self, ui: &mut Ui) {
        self.page.ui(ui);
    }
    fn shown(&mut self, _: &Cx, on: bool) {
        self.shown = on;
        let Some(l) = &self.page.link else { return };
        let _ = l.tx.send(Msg::Shown(on));
        if on && !std::mem::replace(&mut self.ruled, true) {
            work::rules(self.page.common.clone(), l.waker);
        }
    }
    fn wake(&mut self, cx: &Cx) {
        let tell = std::mem::take(&mut lock(&self.page.common).tell);
        if self.page.options.tell {
            match &tell[..] {
                [] => {}
                [(path, name)] => cx.notify("net", &format!("{name} is online for the first time"), path),
                many => cx.notify("net", &format!("{} programs are online for the first time", many.len()), &many.iter().map(|m| m.1.as_str()).collect::<Vec<_>>().join(", ")),
            }
        }
        if self.shown {
            cx.repaint_all();
        }
    }
    fn notice(&mut self, cx: &Cx) {
        self.page.go(Place::New);
        cx.show_main(Some("net"));
    }
    fn demo(&mut self) {
        self.page = Page::new(demo::make());
    }
    fn shots(&mut self) -> Vec<(String, (f32, f32), Box<dyn View>)> {
        let c = &self.page.common;
        let v = |name: &str, place, range| (name.to_string(), (776.0, 628.0), Box::new(Alone::at(c, place, range)) as Box<dyn View>);
        vec![
            v("app", Place::App(demo::BROWSER.into()), 0),
            v("today", Place::List, 1),
            v("week", Place::List, 2),
            v("month", Place::App(demo::BROWSER.into()), 3),
            v("new", Place::New, 0),
            v("blocked", Place::Blocked, 0),
        ]
    }
    fn stop(&mut self, _: &Cx) {
        self.page.stop_counting();
        work::save(&self.page.common);
    }
}
