//! A note whose lines can be ticked off.
use crate::data::{Item, Todo};
use crate::draw::{self, NOTE};
use lh_kit::{icons, keys, rect, Rect, Response, Ui};

/// The most lines, and the most letters in one.
const MOST: usize = 200;
const LONG: usize = 500;
/// Left of the text: the circle to tick.
const LEFT: f32 = 30.0;
const RIGHT: f32 = 26.0;

/// What was done to the lines, for whoever keeps them.
enum Do {
    Tick(usize),
    Remove(usize),
    Edit(usize),
    /// Text for a line; more lines become more items.
    Text(usize, String),
    /// Go on in a new line below.
    Split(usize),
    New,
}
/// Clean text into lines, as pasting brings them.
fn lines(s: &str) -> Vec<String> {
    s.split(['\n', '\r']).map(|l| l.chars().filter(|c| !c.is_control()).take(LONG).collect()).collect()
}
/// Change the list; returns whether anything changed. `at` is the line that is being written.
fn apply(v: &mut Vec<Todo>, at: &mut Option<usize>, d: Do) -> bool {
    match d {
        Do::Tick(i) => v[i].done = !v[i].done,
        Do::Remove(i) => {
            v.remove(i);
            *at = match *at {
                Some(a) if a == i => None,
                Some(a) if a > i => Some(a - 1),
                a => a,
            };
        }
        Do::Edit(i) => {
            *at = Some(i);
            return false;
        }
        Do::Text(i, s) => {
            let mut l = lines(&s).into_iter();
            v[i].text = l.next().unwrap_or_default();
            for t in l.filter(|t| !t.trim().is_empty()) {
                let n = at.unwrap_or(i) + 1;
                if v.len() < MOST {
                    v.insert(n, Todo { text: t, done: false });
                    *at = Some(n);
                }
            }
        }
        Do::Split(i) if v.len() < MOST => {
            v.insert(i + 1, Todo::default());
            *at = Some(i + 1);
        }
        Do::New if v.len() < MOST => {
            v.push(Todo::default());
            *at = Some(v.len() - 1);
        }
        Do::Split(_) | Do::New => return false,
    }
    true
}
/// Empty lines go once nobody writes in them.
fn tidy(v: &mut Vec<Todo>, at: &mut Option<usize>) -> bool {
    let n = v.len();
    for i in (0..n).rev() {
        if *at != Some(i) && v[i].text.trim().is_empty() {
            apply(v, at, Do::Remove(i));
        }
    }
    v.len() != n
}

/// Draws the list and lets the user change it. True when it was changed.
pub fn ui(ui: &mut Ui, item: &mut Item, at: &mut Option<usize>) -> bool {
    let a = ui.area();
    draw::note_head(ui);
    let v = &mut item.todo;
    if at.is_some_and(|i| i >= v.len()) {
        *at = None;
    }
    let mut todo: Vec<Do> = vec![];
    let old = *at;
    if let Some(i) = *at {
        // These are for the list; the line itself would take them otherwise.
        if ui.key(keys::VK_RETURN) {
            todo.push(if v[i].text.trim().is_empty() { Do::Remove(i) } else { Do::Split(i) });
        } else if v[i].text.is_empty() && ui.key(keys::VK_BACK) {
            todo.push(Do::Remove(i));
            if i > 0 {
                todo.push(Do::Edit(i - 1));
            }
        } else if ui.key(keys::VK_ESCAPE) {
            *at = None;
            ui.blur();
        }
    }
    let view = rect(12.0, draw::HEAD, a.w - 18.0, a.h - draw::HEAD - 12.0);
    let wide = view.w - LEFT - RIGHT - 8.0;
    let one = ui.p.height("Ag", NOTE, 400, wide);
    let high: Vec<f32> = v.iter().map(|t| ui.p.height(if t.text.is_empty() { "Ag" } else { &t.text }, NOTE, 400, wide).max(one) + 10.0).collect();
    let all = high.iter().sum::<f32>() + 32.0;
    ui.scroll("list", view, all, |ui, mut c| {
        for (i, t) in v.iter().enumerate() {
            let r = c.cut_top(high[i]);
            if !ui.p.sees(r) && *at != Some(i) {
                continue;
            }
            ui.scoped(("item", i), |ui| row(ui, r, i, t, *at == Some(i), &mut todo));
        }
        let r = c.cut_top(32.0);
        let n = ui.click("new", rect(r.x, r.y, r.w - 10.0, r.h));
        let col = if n.hovered { ui.pal.text } else { ui.pal.faint };
        ui.icon(rect(r.x, r.y, 24.0, r.h), icons::ADD, 12.0, col);
        ui.text(rect(r.x + LEFT, r.y, r.w - LEFT, r.h), if v.is_empty() { "Add the first thing to do" } else { "Add" }, NOTE, 400, col);
        ask_keyboard(ui, n);
        if n.clicked {
            todo.push(Do::New);
        }
    });
    let mut changed = false;
    for d in todo {
        let fits = match &d {
            Do::Tick(i) | Do::Remove(i) | Do::Edit(i) | Do::Text(i, _) | Do::Split(i) => *i < v.len(),
            Do::New => true,
        };
        if fits {
            changed |= apply(v, at, d);
        }
    }
    // Also when the window lost the keyboard since.
    changed |= tidy(v, at);
    if *at != old {
        ui.blur();
        if let Some(i) = *at {
            ui.focus_next();
            let y = high.iter().take(i).sum::<f32>();
            ui.reveal("list", view.h, y, high.get(i).copied().unwrap_or(one + 10.0) + 32.0);
        }
        ui.redraw();
    }
    changed
}

/// With the press already, so that the keyboard is there when the line opens.
fn ask_keyboard(ui: &mut Ui, r: Response) {
    if r.held && ui.input.pressed {
        ui.cx.take_keyboard();
    }
}
fn row(ui: &mut Ui, r: Rect, i: usize, t: &Todo, writing: bool, todo: &mut Vec<Do>) {
    let whole = ui.click("text", rect(r.x + LEFT - 4.0, r.y, r.w - LEFT, r.h));
    let tick = ui.click("tick", rect(r.x, r.y, LEFT - 4.0, r.h));
    ask_keyboard(ui, whole);
    let k = ui.anim("done", t.done as u8 as f32);
    // On the first line of the text.
    let (x, y) = (r.x + 12.0, r.y + 5.0 + NOTE * 0.67);
    let ring = if tick.hovered { ui.pal.accent } else { ui.pal.dim };
    if k < 1.0 {
        ui.p.ring(x, y, 7.5, 1.5, 0.0, ring, ring.alpha(1.0 - k));
    }
    if k > 0.0 {
        ui.p.circle(x, y, 8.5 * (0.6 + 0.4 * k), ui.pal.accent.alpha(k));
        let on = if ui.pal.accent.luminance() > 0.4 { lh_kit::Color::BLACK } else { lh_kit::Color::WHITE };
        ui.p.line((x - 3.6, y + 0.2), (x - 1.0, y + 2.9), 1.6, on.alpha(k));
        ui.p.line((x - 1.0, y + 2.9), (x + 3.8, y - 2.6), 1.6, on.alpha(k));
    }
    let b = rect(r.x + LEFT, r.y + 5.0, r.w - LEFT - RIGHT, r.h - 10.0);
    if writing {
        let mut s = t.text.clone();
        if ui.text_area("write", b, &mut s, "", NOTE).changed {
            todo.push(Do::Text(i, s));
        }
    } else {
        let col = ui.pal.text.mix(ui.pal.faint, k);
        ui.text_wrap(rect(b.x, b.y, b.w - 8.0, b.h), &t.text, NOTE, 400, col);
        if k > 0.0 && ui.p.height(&t.text, NOTE, 400, b.w - 8.0) < NOTE * 2.0 {
            let w = ui.p.measure(&t.text, NOTE, 400).min(b.w - 8.0);
            ui.p.stroke_line((b.x, y + 0.5), (b.x + w * k, y + 0.5), 1.0, col);
        }
        if whole.clicked {
            todo.push(Do::Edit(i));
        }
    }
    let x = rect(r.right() - RIGHT - 6.0, r.y + 5.0 + NOTE * 0.67 - 11.0, 22.0, 22.0);
    let c = ui.click("remove", x);
    if whole.hovered || tick.hovered || c.hovered {
        ui.icon(x, icons::CANCEL, 11.0, if c.hovered { ui.pal.text } else { ui.pal.faint });
    }
    if c.clicked {
        todo.push(Do::Remove(i));
    } else if tick.clicked {
        todo.push(Do::Tick(i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn list(s: &[&str]) -> Vec<Todo> {
        s.iter().map(|t| Todo { text: t.to_string(), done: false }).collect()
    }
    fn texts(v: &[Todo]) -> Vec<&str> {
        v.iter().map(|t| t.text.as_str()).collect()
    }
    #[test]
    fn writing_one_after_the_other() {
        let (mut v, mut at) = (vec![], None);
        apply(&mut v, &mut at, Do::New);
        apply(&mut v, &mut at, Do::Text(0, "milk".into()));
        apply(&mut v, &mut at, Do::Split(0));
        assert_eq!((texts(&v), at), (vec!["milk", ""], Some(1)));
        at = None;
        assert!(tidy(&mut v, &mut at));
        assert_eq!(texts(&v), ["milk"]);
    }
    #[test]
    fn pasting_many_lines() {
        let (mut v, mut at) = (list(&["a", "z"]), Some(0));
        apply(&mut v, &mut at, Do::Text(0, "a1\r\nb\n\nc".into()));
        assert_eq!((texts(&v), at), (vec!["a1", "b", "c", "z"], Some(2)));
    }
    #[test]
    fn ticking_and_removing() {
        let (mut v, mut at) = (list(&["a", "b", "c"]), Some(2));
        apply(&mut v, &mut at, Do::Tick(1));
        apply(&mut v, &mut at, Do::Remove(0));
        assert_eq!((texts(&v), at, v[0].done), (vec!["b", "c"], Some(1), true));
        apply(&mut v, &mut at, Do::Remove(1));
        assert_eq!(at, None);
    }
    #[test]
    fn it_does_not_grow_without_end() {
        let (mut v, mut at) = (list(&["a"]), Some(0));
        apply(&mut v, &mut at, Do::Text(0, "x\n".repeat(1000)));
        assert_eq!(v.len(), MOST);
        assert!(!apply(&mut v, &mut at, Do::New));
    }
}
