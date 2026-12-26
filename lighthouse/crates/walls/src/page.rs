//! The page: what plays, what could play, and a few choices.
use crate::fit::Kind;
use crate::{fit, name_of, Thumb, Walls, RATES, SCENE};
use lh_kit::ui::{CARD, SMALL};
use lh_kit::{icons, rect, Rect, Ui};
use std::time::Duration;

const GAP: f32 = 14.0;
const NAME: f32 = 28.0;
const HEAD: f32 = 34.0;

enum Do {
    Use(String),
    Remove(String),
    Add,
}

pub fn draw(w: &mut Walls, ui: &mut Ui) {
    let all = ui.area();
    let mut a = all;
    let cx = ui.cx.clone();
    top(w, ui, a.cut_top(60.0));
    a.cut_top(14.0);
    let bottom = a.cut_bottom(66.0);
    a.cut_bottom(14.0);
    options(w, ui, bottom);

    let columns = ((a.w + GAP) / 236.0).floor().max(2.0);
    let tile_w = (a.w - 6.0 - GAP * (columns - 1.0)) / columns;
    let tile_h = (tile_w * 0.6).round();
    let rows = |n: usize| (n as f32 / columns).ceil() * (tile_h + NAME + 8.0);
    let height = HEAD * 2.0 + rows(w.scenes.len()) + rows(w.saved.files.len() + 1) + 4.0;
    let mut act = None;
    ui.scroll("list", a, height, |ui, c| {
        let place = |i: usize, y: f32| {
            let (col, row) = (i as f32 % columns, (i as f32 / columns).floor());
            rect(c.x + 1.0 + col * (tile_w + GAP), y + row * (tile_h + NAME + 8.0), tile_w, tile_h)
        };
        ui.heading(rect(c.x + 2.0, c.y, c.w, 24.0), "Scenes");
        let y = c.y + HEAD;
        for (i, s) in w.scenes.iter().enumerate() {
            let key = format!("{SCENE}{}", s.id);
            if let Some(d) = tile(w, ui, place(i, y), &key, &s.about.name, None) {
                act = Some(d);
            }
        }
        let y = y + rows(w.scenes.len());
        ui.heading(rect(c.x + 2.0, y, c.w, 24.0), "Yours");
        let y = y + HEAD;
        for (i, f) in w.saved.files.iter().enumerate() {
            let glyph = match fit::kind(f) {
                Some(Kind::Video) => icons::VIDEO,
                Some(Kind::Gif) => icons::PLAY,
                _ => icons::PICTURE,
            };
            if let Some(d) = tile(w, ui, place(i, y), f, &name_of(f), Some(glyph)) {
                act = Some(d);
            }
        }
        let r = place(w.saved.files.len(), y);
        let id = ui.id("add");
        let h = ui.interact(id, r);
        ui.p.fill(r, CARD, ui.pal.card);
        ui.p.stroke(r, CARD, 1.0, ui.pal.line);
        ui.glow(id, r, CARD, h);
        ui.icon(rect(r.x, r.cy() - 26.0, r.w, 24.0), icons::ADD, 18.0, ui.pal.dim);
        ui.text_center(rect(r.x, r.cy() + 4.0, r.w, 20.0), "Add a video or picture", 12.5, 400, ui.pal.dim);
        if h.clicked {
            act = Some(Do::Add);
        }
    });
    match act {
        Some(Do::Use(k)) => w.choose(&cx, &k),
        Some(Do::Remove(f)) => w.remove(&cx, &f),
        Some(Do::Add) if !w.demo => w.pick(&cx),
        _ => {}
    }

    let over = ui.dragged_over(all);
    let t = ui.anim("drop", over as u8 as f32);
    if t > 0.01 {
        ui.p.fill(all, CARD, ui.pal.solid.alpha(0.86 * t));
        ui.p.stroke(all.inset(1.0, 1.0), CARD, 2.0, ui.pal.accent.alpha(t));
        ui.text_center(all, "Drop to add", 16.0, 600, ui.pal.text.alpha(t));
    }
    let files = ui.dropped(all);
    if !files.is_empty() {
        w.add(&cx, files);
    }
}

fn top(w: &mut Walls, ui: &mut Ui, r: Rect) {
    let cx = ui.cx.clone();
    ui.card(r);
    let mut i = r.inset(16.0, 0.0);
    let s = i.cut_right(56.0);
    let mut on = w.saved.on;
    if ui.toggle("on", s, &mut on) {
        w.switch(&cx, on);
    }
    let b = i.cut_right(80.0);
    if ui.button_with("new", rect(b.x, b.cy() - 16.0, 72.0, 32.0), icons::ADD, "Add") && !w.demo {
        w.pick(&cx);
    }
    if w.moves() {
        let b = i.cut_right(40.0);
        let (g, t) = if w.paused { (icons::PLAY, "Resume") } else { (icons::PAUSE, "Pause") };
        if ui.icon_button("pause", rect(b.x, b.cy() - 17.0, 34.0, 34.0), g, t) {
            w.pause(&cx, !w.paused);
        }
    }
    let (title, about) = if w.saved.on || w.problem.is_some() { (w.name(), state(w)) } else { ("Moving wallpaper".into(), "Off. Your own wallpaper is shown.".into()) };
    let title = if title.is_empty() { "Moving wallpaper".into() } else { title };
    match &w.problem {
        Some(p) => {
            ui.label(rect(i.x, i.cy() - 19.0, i.w, 20.0), &title);
            ui.text(rect(i.x, i.cy() + 1.0, i.w, 18.0), p, 12.5, 400, ui.pal.bad);
            ui.tip(i, p);
        }
        None => ui.titled(i, &title, &about),
    }
}
fn state(w: &Walls) -> String {
    if !w.moves() {
        return "Set as the wallpaper of Windows".into();
    }
    match w.why {
        Some(y) => y.text().into(),
        None if w.paused => "Paused".into(),
        None if w.homeless => "This desktop has no place for moving wallpapers, so a still is shown".into(),
        None => "Playing".into(),
    }
}

fn tile(w: &Walls, ui: &mut Ui, r: Rect, key: &str, name: &str, own: Option<char>) -> Option<Do> {
    if !ui.p.sees(rect(r.x, r.y, r.w, r.h + NAME)) {
        return None;
    }
    let mut out = None;
    ui.scoped(key.to_string(), |ui| {
        let chosen = w.saved.current == key;
        let a = ui.click("tile", r);
        let x = r;
        let bin = rect(r.right() - 36.0, r.y + 6.0, 30.0, 30.0);
        // The button lies on the picture; the pointer on it is still the pointer on the picture.
        let near = a.hovered || own.is_some() && bin.contains(ui.input.mouse.0, ui.input.mouse.1) && !ui.input.dragging;
        let k = ui.anim("near", near as u8 as f32);
        match w.thumbs.get(key) {
            Some(Thumb::Here(b)) => {
                let t = ui.now.duration_since(w_epoch()).as_secs_f32();
                let still = ui.look.motion.reduced;
                if near && !still {
                    ui.again(Duration::from_millis(33));
                }
                let go = if still { (0.0, 0.0) } else { ((t * 0.9).sin() * k, (t * 0.63).cos() * k) };
                ui.p.image_zoomed(b, x, CARD, 1.0, 1.0 + 0.10 * k, go);
            }
            t => {
                ui.p.fill(x, CARD, ui.pal.well);
                let g = if matches!(t, Some(Thumb::Missing)) { own.unwrap_or(icons::WARNING) } else { icons::PICTURE };
                ui.icon(x, g, 24.0, ui.pal.faint);
            }
        }
        let c = ui.anim("chosen", chosen as u8 as f32);
        ui.p.stroke(x, CARD, 1.0, ui.pal.line);
        if c > 0.01 {
            ui.p.stroke(x.inset(1.0, 1.0), CARD - 1.0, 2.5, ui.pal.accent.alpha(c));
            ui.p.circle(r.x + 20.0, r.y + 20.0, 10.0 * c, ui.pal.accent);
            ui.icon(rect(r.x + 10.0, r.y + 10.0, 20.0, 20.0), icons::CHECK, 11.0, ui.pal.on_accent.alpha(c));
        }
        let mut n = rect(r.x + 2.0, r.bottom() + 5.0, r.w - 4.0, 20.0);
        if let Some(g) = own {
            let i = n.cut_left(16.0);
            ui.icon(i, g, 12.0, ui.pal.faint);
            n.cut_left(6.0);
        }
        let col = ui.pal.dim.mix(ui.pal.text, c.max(k));
        ui.text(n, name, 12.5, if chosen { 600 } else { 400 }, col);
        if a.clicked && !(own.is_some() && bin.contains(ui.press_at().0, ui.press_at().1)) {
            out = Some(Do::Use(key.into()));
        }
        if own.is_some() && near {
            ui.p.fill(bin, SMALL, ui.pal.solid.alpha(0.82));
            if ui.icon_button("remove", bin, icons::DELETE, "Remove from this list. The file stays.") {
                out = Some(Do::Remove(key.into()));
            }
        }
    });
    out
}
/// A fixed moment to count from.
fn w_epoch() -> std::time::Instant {
    static E: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    *E.get_or_init(std::time::Instant::now)
}

fn options(w: &mut Walls, ui: &mut Ui, r: Rect) {
    let cx = ui.cx.clone();
    ui.card(r);
    let picture = w.kind() == Some(Kind::Picture);
    let many = w.screens > 1;
    let cells = r.inset(16.0, 0.0).columns(if many { 5 } else { 4 }, 20.0);
    let mut changed = false;
    let part = |ui: &mut Ui, r: &Rect, s: &str| {
        ui.text(rect(r.x, r.y + 8.0, r.w, 18.0), s, 12.0, 400, ui.pal.dim);
        rect(r.x, r.y + 29.0, r.w, 28.0)
    };
    let b = part(ui, &cells[0], "Frames a second");
    let mut i = RATES.iter().position(|f| *f == w.saved.fps).unwrap_or(1);
    if ui.segmented("fps", b, &["15", "30", "60"], &mut i) {
        w.saved.fps = RATES[i];
        changed = true;
    }
    let b = part(ui, &cells[1], "Size");
    let mut i = w.saved.whole as usize;
    if ui.segmented("fit", b, &["Fill", "Whole"], &mut i) {
        w.saved.whole = i == 1;
        changed = true;
    }
    let left = |b: Rect| rect(b.x, b.y, 40.0, b.h);
    if picture {
        let b = part(ui, &cells[2], "Slow movement");
        changed |= ui.toggle("drift", left(b), &mut w.saved.drift);
    } else {
        let b = part(ui, &cells[2], "Sound of videos");
        let mut v = w.saved.volume;
        if ui.slider("sound", b, &mut v) {
            w.saved.volume = if v < 0.02 { 0.0 } else { v };
            changed = true;
        }
    }
    let b = part(ui, &cells[3], "Pause on battery");
    changed |= ui.toggle("battery", left(b), &mut w.saved.spare_battery);
    if many {
        let b = part(ui, &cells[4], "Main screen only");
        changed |= ui.toggle("one", left(b), &mut w.saved.main_screen_only);
    }
    if changed {
        w.changed(&cx);
    }
}
