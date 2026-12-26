//! A small window for what a widget has to be told: a place, a date, a style.
use crate::data::{Data, Item};
use crate::draw::{self, Pen};
use crate::page::preview;
use crate::state::{Shared, State};
use lh_kit::{icons, keys, rect, Cx, Kind, Rect, Spec, Ui, View};
use smooth_core::date::Date;
use smooth_core::i18n::month;
use std::time::{Duration, Instant};

pub struct Options {
    id: u32,
    st: Shared,
    kind: String,
    text: String,
    typed: Option<Instant>,
    pub month: Date,
    begun: bool,
}
pub fn size(kind: &str) -> (f32, f32) {
    match kind {
        "clock" => (600.0, 496.0),
        "weather" => (400.0, 430.0),
        _ => (330.0, 424.0),
    }
}
pub fn open(st: &Shared, cx: &Cx, id: u32) {
    let mut s = st.borrow_mut();
    if let Some(w) = s.options.take() {
        cx.close(w);
    }
    let v = Options::new(id, &s, st.clone());
    let (w, h) = size(&v.kind);
    s.options = Some(cx.open(Spec::new(Kind::Popup, "Lighthouse", w, h).dismiss(), Box::new(v)));
}

impl Options {
    pub fn new(id: u32, s: &State, st: Shared) -> Options {
        let i = s.item(id).cloned().unwrap_or_default();
        let text = if i.kind == "countdown" { i.label.clone() } else { String::new() };
        let today = Date::of(s.data.now);
        Options { id, st, kind: i.kind, text, typed: None, month: Date::parse(&i.date).unwrap_or(today), begun: false }
    }
}

impl View for Options {
    fn ui(&mut self, ui: &mut Ui) {
        let cx = ui.cx.clone();
        let close = |cx: &Cx| {
            cx.this().inspect(|w| cx.close(*w));
        };
        let item = {
            let mut s = self.st.borrow_mut();
            s.refresh(&cx);
            s.item(self.id).cloned()
        };
        let Some(item) = item.or(cx.still().then(Item::default)) else { return close(&cx) };
        if ui.key(keys::VK_ESCAPE) {
            return close(&cx);
        }
        let mut a = ui.area().inset(20.0, 16.0);
        let mut top = a.cut_top(30.0);
        a.cut_top(12.0);
        ui.caption(rect(0.0, 0.0, ui.area().w, 54.0));
        if ui.icon_button("close", top.cut_right(30.0), icons::CLOSE, "") {
            close(&cx);
        }
        let title = match self.kind.as_str() {
            "clock" => "Clock",
            "weather" => "Place",
            _ => "Countdown",
        };
        ui.text(top, title, 17.0, 600, ui.pal.text);
        match self.kind.as_str() {
            "clock" => self.clock(ui, &cx, a, &item),
            "weather" => self.weather(ui, &cx, a),
            _ => self.countdown(ui, &cx, a, &item),
        }
        self.begun = true;
    }
    fn closed(&mut self, cx: &Cx) {
        if let Ok(mut s) = self.st.try_borrow_mut() {
            if s.options.is_some_and(|w| cx.handle(w).is_none()) {
                s.options = None;
            }
        }
    }
}

impl Options {
    fn clock(&mut self, ui: &mut Ui, cx: &Cx, mut a: Rect, item: &Item) {
        let foot = a.cut_bottom(48.0);
        a.cut_bottom(8.0);
        let keys: Vec<(String, String)> = {
            let s = self.st.borrow();
            let files = s.styles.iter().filter(|e| e.clock).filter_map(|e| Some((e.key.clone(), e.style.as_ref().ok()?.name.clone())));
            std::iter::once((String::new(), "Digits".to_string())).chain(files).collect()
        };
        let mut pick = None;
        let (w, h) = ((a.w - 14.0 - 20.0) / 3.0, 140.0);
        ui.scroll("styles", a, keys.len().div_ceil(3) as f32 * (h + 10.0), |ui, r| {
            let s = self.st.borrow();
            for (n, (key, name)) in keys.iter().enumerate() {
                let b = rect(r.x + (n % 3) as f32 * (w + 10.0), r.y + (n / 3) as f32 * (h + 10.0), w, h);
                let on = item.style == *key;
                let c = ui.click(("style", key), b);
                let mut i = Item { style: key.clone(), ..item.clone() };
                i.size = 1;
                i.glass = s.style_of(&i).is_none_or(|s| s.glass);
                let view = rect(b.x, b.y, b.w, b.h - 26.0);
                preview(ui, view, &i, &s);
                if on || c.hovered {
                    ui.p.stroke(view.inset(-1.0, -1.0), 10.0, if on { 2.0 } else { 1.0 }, if on { ui.pal.accent } else { ui.pal.dim });
                }
                ui.text_center(rect(b.x, b.bottom() - 24.0, b.w, 22.0), name, 12.5, if on { 600 } else { 400 }, if on { ui.pal.text } else { ui.pal.dim });
                if c.clicked && !on {
                    pick = Some((key.clone(), i.glass));
                }
            }
        });
        if let Some((key, glass)) = pick {
            self.st.borrow_mut().alter(cx, self.id, |i| (i.style, i.glass) = (key, glass));
        }
        if item.style.is_empty() {
            let c = foot.columns(2, 24.0);
            for (n, (name, title)) in [("date", "Show the date"), ("seconds", "Show seconds")].into_iter().enumerate() {
                let mut on = if n == 0 { item.show_date } else { item.seconds };
                ui.label(c[n], title);
                if ui.toggle(name, c[n], &mut on) {
                    self.st.borrow_mut().alter(cx, self.id, |i| *(if n == 0 { &mut i.show_date } else { &mut i.seconds }) = on);
                }
            }
        }
    }

    fn weather(&mut self, ui: &mut Ui, cx: &Cx, mut a: Rect) {
        if !self.begun {
            ui.focus_next();
        }
        let e = ui.text_field("town", a.cut_top(36.0), &mut self.text, "Type a city");
        a.cut_top(10.0);
        let foot = a.cut_bottom(34.0);
        if e.changed {
            self.typed = Some(Instant::now());
        }
        // Asked once the typing pauses.
        const PAUSE: Duration = Duration::from_millis(400);
        if let Some(t) = self.typed {
            if e.done || t.elapsed() >= PAUSE {
                self.typed = None;
                let q = self.text.trim().to_string();
                if q.chars().count() >= 2 {
                    self.st.borrow_mut().search(cx, &q);
                }
            } else {
                ui.again(PAUSE - t.elapsed());
            }
        }
        let (now, towns, busy, f) = {
            let s = self.st.borrow();
            (s.cfg.town.clone(), s.towns.clone(), s.searching, s.data.fahrenheit)
        };
        let mut pick = None;
        if self.text.trim().is_empty() {
            if let Some(t) = &now {
                let r = a.cut_top(48.0);
                ui.icon(rect(r.right() - 34.0, r.y, 28.0, r.h), icons::CHECK, 14.0, ui.pal.accent);
                ui.titled(rect(r.x + 12.0, r.y, r.w - 50.0, r.h), &t.name, &t.region);
            }
        } else if busy && towns.is_none() {
            ui.dim(a.cut_top(30.0), "Looking…");
        } else {
            match &towns {
                None if self.typed.is_none() && !busy => ui.dim(a.cut_top(30.0), "No connection. Try again in a moment."),
                Some(v) if v.is_empty() && !busy => ui.dim(a.cut_top(30.0), "Nothing of that name."),
                Some(v) => {
                    for (n, t) in v.iter().enumerate() {
                        let r = a.cut_top(44.0);
                        if r.h < 44.0 {
                            break;
                        }
                        if ui.row(("town", n), r, false).clicked || e.done && n == 0 && !busy {
                            pick = Some(t.clone());
                        }
                        ui.titled(rect(r.x + 12.0, r.y, r.w - 24.0, r.h), &t.name, &t.region);
                    }
                }
                _ => {}
            }
        }
        let mut at = f as usize;
        if ui.segmented("unit", rect(foot.right() - 120.0, foot.y, 120.0, foot.h), &["°C", "°F"], &mut at) {
            let mut s = self.st.borrow_mut();
            s.cfg.fahrenheit = Some(at == 1);
            s.changed(cx);
        }
        ui.p.text("Weather by Open-Meteo", rect(foot.x, foot.y, 200.0, foot.h), lh_kit::TextStyle { size: 12.0, weight: 400, align: lh_kit::Align::Left, color: ui.pal.faint, wrap: false });
        if let Some(t) = pick {
            self.st.borrow_mut().set_town(cx, t);
            cx.this().inspect(|w| cx.close(*w));
        }
    }

    fn countdown(&mut self, ui: &mut Ui, cx: &Cx, mut a: Rect, item: &Item) {
        if !self.begun {
            ui.focus_next();
        }
        let e = ui.text_field("name", a.cut_top(36.0), &mut self.text, "What for");
        a.cut_top(14.0);
        if e.changed {
            let t: String = self.text.chars().take(60).collect();
            self.st.borrow_mut().alter(cx, self.id, |i| i.label = t);
        }
        if e.done {
            cx.this().inspect(|w| cx.close(*w));
        }
        let mut head = a.cut_top(32.0);
        if ui.icon_button("next", head.cut_right(32.0), icons::RIGHT, "") {
            self.month = self.month.add_months(1);
        }
        if ui.icon_button("back", head.cut_right(32.0), icons::LEFT, "") {
            self.month = self.month.add_months(-1);
        }
        ui.text(rect(head.x + 8.0, head.y, head.w, head.h), &format!("{} {}", month(self.month.m), self.month.y), 14.0, 600, ui.pal.text);
        let (today, week) = {
            let Data { now, week, .. } = self.st.borrow().data;
            (Date::of(now), week)
        };
        let chosen = Date::parse(&item.date).unwrap_or_default();
        if let Some(d) = draw::days(ui, &Pen { clear: false }, a, self.month, today, week, Some(chosen)) {
            self.st.borrow_mut().alter(cx, self.id, |i| i.date = d.key());
        }
    }
}
