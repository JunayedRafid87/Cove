//! The page: every widget there is, as it would look now.
use crate::data::Item;
use crate::draw::{self, KINDS};
use crate::state::{folder, Shared, State};
use crate::{backdrop, options};
use lh_kit::{icons, rect, Rect, TextStyle, Ui};
use std::rc::Rc;
use std::time::Duration;

const CARD_H: f32 = 200.0;
const GAP: f32 = 12.0;

/// A widget with its pane of glass, `k` times its size.
pub fn pane(ui: &mut Ui, r: Rect, k: f32, i: &Item, s: &State) {
    if i.glass {
        let t = ui.pal.solid.alpha(if ui.pal.dark { 0.78 } else { 0.82 });
        ui.p.fill(r, 8.0 * k.max(0.8), t);
        ui.p.stroke(r, 8.0 * k.max(0.8), 1.0, ui.pal.line);
    }
    let style = s.style_of(i);
    ui.zoomed(r, k, |ui| draw::widget(ui, i, style.as_deref(), &s.data, &s.pics));
}
/// The same in the middle of `r`, as large as fits.
pub fn preview(ui: &mut Ui, r: Rect, i: &Item, s: &State) {
    backdrop(ui, r, s.wall.as_deref());
    let ((w, h), _) = draw::size(i, s.style_of(i).as_deref());
    let k = ((r.w - 24.0) / w).min((r.h - 24.0) / h).min(1.0);
    pane(ui, r.center(w * k, h * k), k, i, s);
}

struct Card {
    kind: String,
    name: String,
    trouble: Option<String>,
}

pub fn page(st: &Shared, ui: &mut Ui) {
    let cx = ui.cx.clone();
    let mut a = ui.area();
    let whole = a;
    {
        let mut s = st.borrow_mut();
        s.page = cx.this();
        s.refresh(&cx);
        let all: Vec<Rc<crate::engine::Style>> = s.styles.iter().filter_map(|e| e.style.as_ref().ok().cloned()).collect();
        for y in all {
            s.pictures(&cx, &y);
        }
    }

    let mut top = a.cut_top(34.0);
    a.cut_top(14.0);
    let b = top.cut_left(168.0);
    if ui.button_with("folder", b, icons::FOLDER, "Open widgets folder") && !cx.still() {
        let f = folder();
        let _ = std::fs::create_dir_all(&f);
        lh_os::util::open(&f.to_string_lossy());
    }
    let mut on = !st.borrow().cfg.hidden;
    let sw = top.cut_right(170.0);
    if ui.toggle("on", sw, &mut on) {
        let mut s = st.borrow_mut();
        s.cfg.hidden = !on;
        s.changed(&cx);
    }
    ui.text_right(rect(sw.x, sw.y, sw.w - 52.0, sw.h), "Show on desktop", 14.0, 400, ui.pal.text);
    let trouble = st.borrow().trouble.clone();
    top.cut_left(14.0);
    ui.text(top, &trouble, 12.5, 400, ui.pal.warn);

    let mut cards: Vec<Card> = KINDS.iter().map(|k| Card { kind: k.0.into(), name: k.1.into(), trouble: None }).collect();
    let first = cards.len();
    for e in st.borrow().styles.iter().filter(|e| !e.clock) {
        match &e.style {
            Ok(y) => cards.push(Card { kind: e.key.clone(), name: if y.name.is_empty() { e.key.clone() } else { y.name.clone() }, trouble: None }),
            Err(why) => cards.push(Card { kind: e.key.clone(), name: e.key.clone(), trouble: Some(why.clone()) }),
        }
    }
    let rows = |n: usize| n.div_ceil(3) as f32;
    let head = 44.0;
    let split = rows(first) * (CARD_H + GAP);
    let height = split + head + rows(cards.len() - first) * (CARD_H + GAP);
    let mut add = None;
    ui.scroll("gallery", a, height, |ui, r| {
        let w = (r.w - 14.0 - GAP * 2.0) / 3.0;
        ui.heading(rect(r.x, r.y + split + 6.0, 200.0, 24.0), "From files");
        ui.text_right(rect(r.x + 100.0, r.y + split + 6.0, r.w - 114.0, 24.0), "Drop a widget file here to add it", 12.5, 400, ui.pal.dim);
        for (n, c) in cards.iter().enumerate() {
            let (k, y) = if n < first { (n, r.y) } else { (n - first, r.y + split + head) };
            let b = rect(r.x + (k % 3) as f32 * (w + GAP), y + (k / 3) as f32 * (CARD_H + GAP), w, CARD_H);
            if ui.p.sees(b) && ui.scoped(("card", &c.kind), |ui| card(ui, b, c, &st.borrow())) {
                add = Some(c.kind.clone());
            }
        }
    });
    if let Some(kind) = add {
        let id = st.borrow_mut().add(&cx, &kind);
        // These have to be told something first.
        let ask = kind == "countdown" || kind == "weather" && st.borrow().cfg.town.is_none();
        if let Some(id) = id.filter(|_| ask) {
            options::open(st, &cx, id);
        }
    }

    if ui.dragged_over(whole) {
        let r = whole.inset(-4.0, -4.0);
        ui.p.fill(r, 12.0, ui.pal.solid.alpha(0.86));
        ui.p.stroke(r, 12.0, 1.5, ui.pal.accent);
        ui.text_center(r, "Drop to add to the widgets", 15.0, 600, ui.pal.text);
    }
    let files = ui.dropped(whole);
    if !files.is_empty() {
        st.borrow_mut().take_in(&cx, &files);
    }
    if !cx.still() {
        let s = lh_os::util::now() % 60;
        ui.again(Duration::from_secs(60 - s as u64) + Duration::from_millis(15));
    }
}

/// True when it is to be added.
fn card(ui: &mut Ui, r: Rect, c: &Card, s: &State) -> bool {
    ui.card(r);
    let mut r = r.inset(8.0, 8.0);
    let foot = r.cut_bottom(36.0);
    r.cut_bottom(6.0);
    let name = rect(foot.x + 6.0, foot.y, foot.w - 84.0, foot.h);
    if let Some(why) = &c.trouble {
        ui.p.fill(r, 9.0, ui.pal.well);
        ui.icon(rect(r.x, r.y + 14.0, r.w, 28.0), icons::WARNING, 20.0, ui.pal.warn);
        ui.p.text(why, rect(r.x + 12.0, r.y + 48.0, r.w - 24.0, r.h - 52.0), TextStyle { size: 12.5, weight: 400, align: lh_kit::Align::Center, color: ui.pal.dim, wrap: true });
        ui.titled(name, &c.name, "This file has a mistake");
        return false;
    }
    let mut i = s.fresh(&c.kind);
    if c.kind == "notes" {
        (i.size, i.text) = (0, "Milk, bread, two lemons\n\nCall Anna back".into());
    } else if c.kind == "todo" {
        (i.size, i.todo) = (0, crate::data::example());
    } else if c.kind == "calendar" {
        i.size = 1;
    }
    preview(ui, r, &i, s);
    let n = s.cfg.item.iter().filter(|i| i.kind == c.kind).count();
    let where_ = match n {
        0 => String::new(),
        1 => "On the desktop".into(),
        n => format!("{n} on the desktop"),
    };
    ui.titled(name, &c.name, &where_);
    ui.button("add", rect(foot.right() - 68.0, foot.y + 3.0, 68.0, 30.0), "Add")
}
