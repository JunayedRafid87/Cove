//! Text of several lines to type in: wraps, scrolls, selects, takes and gives the clipboard, undoes.
use crate::painter::{Align, Shared, TextStyle};
use crate::ui::{edit, Edit, Ui};
use smooth_core::edit::{Move, TextBox};
use smooth_shapes::{rect, Rect};
use std::hash::Hash;
use windows::Win32::Graphics::DirectWrite::DWRITE_LINE_METRICS;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Default)]
pub struct Area {
    text: TextBox,
    shift: f32,
    /// Where the caret wants to be while it goes up and down.
    goal: Option<f32>,
    undo: Vec<TextBox>,
    redo: Vec<TextBox>,
}

struct Row {
    /// Characters: the first, the one after the last (without a line break), and the first of the next row.
    from: usize,
    to: usize,
    next: usize,
    y: f32,
    h: f32,
    text: String,
}
/// Laid out text, asked by characters. Places are measured here: the hit tests of DirectWrite count in
/// UTF-16, and Wine has none.
struct Lines<'s> {
    rows: Vec<Row>,
    shared: &'s Shared,
    size: f32,
}
impl<'s> Lines<'s> {
    fn new(shared: &'s Shared, text: &str, size: f32, w: f32) -> Lines<'s> {
        let mut m = vec![DWRITE_LINE_METRICS::default(); text.matches('\n').count() + 32];
        let mut n = 0;
        if let Ok(l) = shared.layout(text, size, 400, Some(w)) {
            unsafe {
                if l.GetLineMetrics(Some(&mut m), &mut n).is_err() {
                    m.resize(n as usize, Default::default());
                    let _ = l.GetLineMetrics(Some(&mut m), &mut n);
                }
            }
        }
        m.truncate(n as usize);
        let mut chars = text.chars();
        let mut rows: Vec<Row> = vec![];
        let (mut at, mut y) = (0, 0.0);
        for l in m {
            let mut all = String::new();
            let mut left = l.length as i32;
            while left > 0 {
                let Some(c) = chars.next() else { break };
                left -= c.len_utf16() as i32;
                all.push(c);
            }
            let next = at + all.chars().count();
            let text = all.trim_end_matches('\n').to_string();
            rows.push(Row { from: at, to: at + text.chars().count(), next, y, h: l.height, text });
            (at, y) = (next, y + l.height);
        }
        // After a break at the very end there is one more row.
        if rows.last().is_none_or(|r| r.next > r.to) {
            let h = rows.last().map_or(size * 1.35, |r| r.h);
            rows.push(Row { from: at, to: at, next: at, y, h, text: String::new() });
        }
        Lines { rows, shared, size }
    }
    fn x(&self, r: &Row, i: usize) -> f32 {
        let s: String = r.text.chars().take(i.saturating_sub(r.from)).collect();
        if s.is_empty() { 0.0 } else { self.shared.measure(&s, self.size, 400, None).0 }
    }
    /// x, y and height of the caret.
    fn at(&self, i: usize) -> (f32, f32, f32) {
        let r = self.rows.iter().find(|r| i < r.next || i <= r.to && r.next > r.to).unwrap_or(&self.rows[self.rows.len() - 1]);
        (self.x(r, i), r.y, r.h)
    }
    fn hit(&self, x: f32, y: f32) -> usize {
        let n = self.rows.iter().position(|r| y < r.y + r.h).unwrap_or(self.rows.len() - 1);
        let r = &self.rows[n];
        // The end of a row that was only wrapped is the beginning of the next one.
        let soft = n + 1 < self.rows.len() && r.next == r.to;
        let (mut lo, mut hi) = (r.from, if soft { r.to.saturating_sub(1).max(r.from) } else { r.to });
        while lo < hi {
            let m = (lo + hi) / 2;
            if x > (self.x(r, m) + self.x(r, m + 1)) / 2.0 {
                lo = m + 1;
            } else {
                hi = m;
            }
        }
        lo
    }
    fn boxes(&self, a: usize, b: usize) -> Vec<Rect> {
        let touched = self.rows.iter().filter(|r| a < r.next.max(r.to) && b > r.from);
        touched
            .map(|r| {
                let (x0, x1) = (self.x(r, a.max(r.from)), self.x(r, b.min(r.to)));
                // A chosen line break shows as a little room behind the text.
                rect(x0, r.y, (x1 - x0 + if b > r.to && r.next > r.to { 5.0 } else { 0.0 }).max(0.0), r.h)
            })
            .collect()
    }
}

impl Area {
    fn remember(&mut self) {
        self.redo.clear();
        self.undo.push(self.text.clone());
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
    }
}

impl Ui<'_, '_> {
    /// Several lines of text to type in, without a box around them.
    pub fn text_area(&mut self, name: impl Hash, r: Rect, v: &mut String, hint: &str, size: f32) -> Edit {
        let id = self.id(name);
        let a = self.interact(id, r);
        if std::mem::take(&mut self.mem.focus_next) {
            self.mem.focus = Some(id);
        }
        if a.held && self.input.pressed {
            self.mem.focus = Some(id);
            self.cx.take_keyboard();
        }
        let focused = self.mem.focus == Some(id);
        let mut f = self.mem.areas.remove(&id).unwrap_or_default();
        if f.text.text != *v {
            f = Area { text: TextBox::new(v), ..Default::default() };
        }
        let sh = self.p.shared();
        let w = r.w - 8.0;
        let lay = |s: &str| Lines::new(sh, s, size, w);
        let caret = f.text.caret;
        let (mx, my) = (self.input.mouse.0 - r.x, self.input.mouse.1 - r.y + f.shift);
        let press = self.press_at();
        let moved = (self.input.mouse.0 - press.0).abs().max((self.input.mouse.1 - press.1).abs()) > 3.0;
        if a.held && (self.input.pressed || moved) {
            let at = lay(&f.text.text).hit(mx, my);
            let shift = self.input.keys.iter().any(|k| k.shift);
            f.text.place(at, !self.input.pressed || shift);
            f.goal = None;
        }
        if a.double {
            // The word.
            f.text.go(Move::Right, false);
            f.text.go(Move::WordLeft, false);
            let c: Vec<char> = f.text.text.chars().collect();
            let end = (f.text.caret..c.len()).find(|i| c[*i].is_whitespace()).unwrap_or(c.len());
            f.text.place(end, true);
        }
        if focused {
            for k in std::mem::take(&mut self.input.keys) {
                let page = r.h * 0.9;
                let step = match k.key {
                    VK_UP => Some(-1.0),
                    VK_DOWN => Some(1.0),
                    VK_PRIOR => Some(-page),
                    VK_NEXT => Some(page),
                    _ => None,
                };
                if let Some(s) = step {
                    let l = lay(&f.text.text);
                    let (x, y, h) = l.at(f.text.caret);
                    let x = *f.goal.get_or_insert(x);
                    let by = if s.abs() > 1.0 { s } else { s * h };
                    let to = y + h / 2.0 + by;
                    let end = l.at(f.text.len());
                    let at = if to < 0.0 {
                        0
                    } else if to > end.1 + end.2 {
                        f.text.len()
                    } else {
                        l.hit(x, to)
                    };
                    f.text.place(at, k.shift);
                    continue;
                }
                f.goal = None;
                match k.key {
                    VK_HOME | VK_END if !k.ctrl => {
                        let l = lay(&f.text.text);
                        let (_, y, h) = l.at(f.text.caret);
                        let at = l.hit(if k.key == VK_HOME { -1.0 } else { 1e4 }, y + h / 2.0);
                        f.text.place(at, k.shift);
                    }
                    VK_RETURN if !k.alt => {
                        f.remember();
                        f.text.insert_lines("\n");
                    }
                    VK_V if k.ctrl => {
                        if let Some(s) = crate::app::paste_text() {
                            f.remember();
                            f.text.insert_lines(&s);
                        }
                    }
                    VK_Z if k.ctrl => {
                        if let Some(t) = f.undo.pop() {
                            f.redo.push(std::mem::replace(&mut f.text, t));
                        }
                    }
                    VK_Y if k.ctrl => {
                        if let Some(t) = f.redo.pop() {
                            f.undo.push(std::mem::replace(&mut f.text, t));
                        }
                    }
                    _ => {
                        let was = f.text.clone();
                        if !edit(&mut f.text, k) {
                            self.input.keys.push(k);
                        } else if was.text != f.text.text {
                            let now = std::mem::replace(&mut f.text, was);
                            f.remember();
                            f.text = now;
                        }
                    }
                }
            }
            if !self.input.text.is_empty() {
                let s = std::mem::take(&mut self.input.text);
                // A word at a time is undone, not a letter.
                if s.contains(char::is_whitespace) || f.undo.is_empty() || f.undo.last().is_some_and(|u| u.len().abs_diff(f.text.len()) > 24) {
                    f.remember();
                }
                f.text.insert_lines(&s);
                f.goal = None;
            }
        }
        let changed = f.text.text != *v;
        if changed {
            v.clone_from(&f.text.text);
            self.redo = true;
        }
        let l = lay(&f.text.text);
        let (cx, cy, ch) = l.at(f.text.caret);
        let last = l.at(f.text.len());
        let height = last.1 + last.2;
        if changed || caret != f.text.caret {
            f.shift = f.shift.clamp((cy + ch - r.h).max(0.0), cy);
        }
        if r.contains(self.input.mouse.0, self.input.mouse.1) {
            f.shift -= std::mem::take(&mut self.input.wheel) * 48.0;
        }
        let max = (height - r.h).max(0.0);
        f.shift = f.shift.clamp(0.0, max);
        let top = r.y - f.shift;
        self.p.clip(r.inset(-2.0, 0.0));
        let (from, to) = f.text.selection();
        if focused && from != to {
            for b in l.boxes(from, to) {
                self.p.fill(b.offset(r.x, top), 3.0, self.pal.accent.alpha(0.35));
            }
        }
        if v.is_empty() {
            self.p.text(hint, r, TextStyle { size, weight: 400, align: Align::Left, color: self.pal.faint, wrap: true });
        } else {
            self.p.text(v, rect(r.x, top, w, height + size * 2.0), TextStyle { size, weight: 400, align: Align::Left, color: self.pal.text, wrap: true });
        }
        if focused {
            self.p.fill(rect(r.x + cx - 0.5, top + cy, 1.5, ch), 0.75, self.pal.accent);
        }
        self.p.unclip();
        if max > 0.0 {
            let h = (r.h * r.h / height).max(20.0);
            self.p.fill(rect(r.right() - 3.0, r.y + (r.h - h) * f.shift / max, 3.0, h), 1.5, self.pal.text.alpha(0.18));
        }
        self.mem.areas.insert(id, f);
        Edit { changed, done: false, focused }
    }
}
