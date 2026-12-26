//! The window the shortcut opens: a field, and below it what was found.
use crate::rank::{Act, Item, Kind, What};
use crate::worker::How;
use crate::{Look, State};
use lh_kit::app::copy_text;
use lh_kit::keys::*;
use lh_kit::{icons, rect, Cx, Rect, Ui, View};
use std::cell::RefCell;
use std::rc::Rc;

pub const WIDTH: f32 = 680.0;
pub const FIELD: f32 = 66.0;
const ROW: f32 = 46.0;
const ANSWER: f32 = 68.0;
const FOOT: f32 = 34.0;
const LABEL: f32 = 26.0;
const PAD: f32 = 8.0;
const ICON: f32 = 26.0;

pub struct Popup {
    pub s: Rc<RefCell<State>>,
    fresh: bool,
    mouse: (f32, f32),
}
impl Popup {
    pub fn new(s: Rc<RefCell<State>>) -> Popup {
        Popup { s, fresh: true, mouse: (f32::NAN, 0.0) }
    }
}

fn row_height(i: &Item) -> f32 {
    if i.what.kind() == Kind::Answer {
        ANSWER
    } else {
        ROW
    }
}
pub fn height(s: &State) -> f32 {
    if s.items.is_empty() {
        return FIELD;
    }
    FIELD + PAD * 2.0 + if s.text.trim().is_empty() { LABEL } else { 0.0 } + s.items.iter().map(row_height).sum::<f32>() + FOOT
}

fn glyph(w: &What) -> char {
    match w {
        What::App(..) => icons::APPS,
        What::File(p) => match p.rsplit('.').next().unwrap_or_default().to_lowercase().as_str() {
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "bmp" => icons::PICTURE,
            "mp4" | "mkv" | "mov" | "avi" | "webm" => icons::VIDEO,
            "mp3" | "flac" | "wav" | "m4a" | "ogg" => icons::MUSIC,
            _ => icons::FILE,
        },
        What::Folder(_) => icons::FOLDER,
        What::Page(_) => icons::SETTINGS,
        What::Copy(_) => icons::CALCULATOR,
        What::Web(_) => icons::GLOBE,
        What::Do(Act::Lock) => icons::LOCK,
        What::Do(Act::EmptyBin) => icons::DELETE,
        What::Do(_) => icons::POWER,
    }
}

fn picture(ui: &mut Ui, s: &mut State, i: &Item, r: Rect) {
    if let Some(b) = s.icon(&i.what, (ICON * ui.p.scale).round() as i32) {
        return ui.p.image_fit(&b, r, 1.0);
    }
    if let What::App(..) = i.what {
        // Until its icon is there, and for programs that have none.
        ui.p.fill(r, 7.0, ui.pal.track);
        let first: String = i.title.chars().take(1).flat_map(char::to_uppercase).collect();
        return ui.text_center(r, &first, 13.0, 600, ui.pal.text);
    }
    ui.icon(r, glyph(&i.what), 17.0, ui.pal.dim);
}

/// What the keys do with the chosen line.
fn hints(w: &What) -> (&'static str, Option<&'static str>) {
    match w {
        What::App(..) => ("Enter  open", Some("Ctrl+Enter  as administrator")),
        What::File(_) | What::Folder(_) => ("Enter  open", Some("Ctrl+Enter  show in folder")),
        What::Copy(_) => ("Enter  copy", None),
        What::Web(_) => ("Enter  open in your browser", None),
        What::Page(_) => ("Enter  open", None),
        What::Do(_) => ("Enter  do it", None),
    }
}

impl View for Popup {
    fn ui(&mut self, ui: &mut Ui) {
        let cx = ui.cx.clone();
        let mut guard = self.s.borrow_mut();
        let s = &mut *guard;
        if std::mem::take(&mut self.fresh) {
            ui.focus_next();
        }
        // ---- keys that are not the field's
        let mut go: Option<How> = None;
        if ui.ctrl(VK_RETURN) {
            go = Some(match s.items.get(s.chosen).map(|i| i.what.kind()) {
                Some(Kind::File) => How::Reveal,
                Some(Kind::Program) => How::Admin,
                _ => How::Open,
            });
        }
        let n = s.items.len();
        let step = if ui.key(VK_DOWN) { 1 } else if ui.key(VK_UP) { n.max(1) - 1 } else { 0 };
        if step != 0 && n > 0 {
            s.chosen = (s.chosen + step) % n;
            s.moved = true;
            s.sure = false;
        }
        if ui.key(VK_ESCAPE) {
            if s.text.is_empty() {
                cx.this().inspect(|w| cx.close(*w));
            } else {
                s.text.clear();
                s.typed(&cx);
            }
        }

        // ---- the field
        let w = WIDTH;
        ui.icon(rect(18.0, 0.0, 30.0, FIELD), icons::SEARCH, 19.0, ui.pal.dim);
        let mut text = std::mem::take(&mut s.text);
        let e = ui.bare_field("query", rect(62.0, 0.0, w - 62.0 - 22.0, FIELD), &mut text, "Search, or type a sum", 23.0);
        s.text = text;
        if e.changed {
            s.typed(&cx);
        }
        if e.done && go.is_none() {
            go = Some(How::Open);
        }
        if ui.ctrl(VK_C) {
            if let Some(t) = s.items.get(s.chosen).and_then(|i| match &i.what {
                What::Copy(t) | What::Web(t) => Some(t.clone()),
                w => w.path().map(String::from),
            }) {
                if !cx.still() {
                    copy_text(&t);
                }
                s.note = Some("Copied".into());
            }
        }

        // ---- the window follows what there is to show
        let want = height(s);
        let h = ui.spring("height", want, ui.look.motion.retreat());
        ui.resize(WIDTH, h);
        if s.items.is_empty() {
            return;
        }
        ui.p.fill(rect(0.0, FIELD - 1.0, w, 1.0), 0.0, ui.pal.line);

        // ---- the lines
        let mut y = FIELD + PAD;
        if s.text.trim().is_empty() {
            ui.text(rect(22.0, y, 200.0, LABEL - 4.0), "Recent", 12.0, 600, ui.pal.faint);
            y += LABEL;
        }
        // The mark glides to the chosen line; the pointer chooses only when it moves.
        let top = y + s.items.iter().take(s.chosen).map(row_height).sum::<f32>();
        let tall = s.items.get(s.chosen).map_or(ROW, row_height);
        let at = ui.spring("mark", top, ui.look.motion.feedback());
        let tall = ui.spring("tall", tall, ui.look.motion.feedback());
        ui.p.fill(rect(PAD, at, w - PAD * 2.0, tall), 10.0, if ui.pal.dark { ui.pal.raised } else { ui.pal.text.alpha(0.08) });
        let stirred = self.mouse.0.is_finite() && self.mouse != ui.input.mouse;
        self.mouse = ui.input.mouse;
        let items = std::mem::take(&mut s.items);
        for (k, i) in items.iter().enumerate() {
            let r = rect(PAD, y, w - PAD * 2.0, row_height(i));
            y += r.h;
            let a = ui.click(("line", k), r);
            if a.hovered && stirred && s.chosen != k {
                (s.chosen, s.moved, s.sure) = (k, true, false);
                ui.redraw();
            }
            if a.clicked {
                s.chosen = k;
                go = Some(How::Open);
            }
            let on = s.chosen == k;
            picture(ui, s, i, rect(r.x + 14.0, r.cy() - ICON / 2.0, ICON, ICON));
            let mut t = rect(r.x + 54.0, r.y, r.w - 54.0 - 14.0, r.h);
            if i.what.kind() == Kind::Answer {
                ui.text(rect(t.x, r.y + 9.0, t.w, 30.0), &i.title, 22.0, 600, ui.pal.text);
                ui.text(rect(t.x, r.y + 39.0, t.w, 18.0), &i.about, 12.5, 400, ui.pal.dim);
                continue;
            }
            let side = if i.about.is_empty() { 0.0 } else { (ui.p.measure(&i.about, 12.5, 400) + 4.0).min(230.0) };
            let q = t.cut_right(side);
            t.w -= if side > 0.0 { 14.0 } else { 0.0 };
            ui.text(t, &i.title, 15.0, if on { 500 } else { 400 }, ui.pal.text);
            ui.text_right(q, &i.about, 12.5, 400, ui.pal.dim);
        }
        s.items = items;

        // ---- what the keys do
        let f = rect(22.0, want - FOOT, w - 44.0, FOOT);
        ui.p.fill(rect(0.0, f.y, w, 1.0), 0.0, ui.pal.line.alpha(ui.pal.line.a * 0.6));
        if let Some(i) = s.items.get(s.chosen) {
            let (enter, ctrl) = hints(&i.what);
            let (left, strong) = match (&s.note, s.sure) {
                (Some(n), _) => (n.clone(), true),
                (_, true) if i.what == What::Do(Act::EmptyBin) => ("Press Enter again to delete what is in it for good.".into(), true),
                (_, true) => ("Press Enter again to do it. Unsaved work may be lost.".into(), true),
                _ => (if i.what.kind() == Kind::File { i.what.path().unwrap_or_default().into() } else { String::new() }, false),
            };
            let right = ctrl.map_or(enter.to_string(), |c| format!("{enter}      {c}"));
            let rw = ui.p.measure(&right, 12.0, 400) + 4.0;
            if !strong {
                ui.text_right(f, &right, 12.0, 400, ui.pal.faint);
            }
            let col = if strong { ui.pal.text } else { ui.pal.faint };
            ui.text(rect(f.x, f.y, f.w - if strong { 0.0 } else { rw + 20.0 }, f.h), &left, 12.0, 400, col);
        }

        if let Some(how) = go {
            s.open_chosen(&cx, how);
            ui.redraw();
        }
    }
    fn closed(&mut self, _: &Cx) {
        let mut s = self.s.borrow_mut();
        s.win = None;
        s.look = Look::Closed;
    }
}
