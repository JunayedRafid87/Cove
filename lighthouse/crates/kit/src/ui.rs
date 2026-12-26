//! Controls. Each is drawn and asked about in one call.
use crate::app::{Cx, Look};
use crate::painter::{Align, Bitmap, Painter, TextStyle};
use smooth_core::edit::{Move, TextBox};
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub type Id = u64;
/// Far from everything: where the pointer is while it is not over the window.
const AWAY: (f32, f32) = (-1e5, -1e5);
/// The corner of cards, buttons and fields.
pub const CARD: f32 = 12.0;
pub const SMALL: f32 = 8.0;

#[derive(Clone, Copy, Debug)]
pub struct Press {
    pub key: VIRTUAL_KEY,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}
/// What happened since the last time the view was asked.
#[derive(Clone, Debug, Default)]
pub struct Input {
    pub mouse: (f32, f32),
    pub held: bool,
    pub pressed: bool,
    pub released: bool,
    pub double: bool,
    pub right: bool,
    pub wheel: f32,
    pub keys: Vec<Press>,
    pub text: String,
    /// Files are being dragged over the window; `mouse` says where.
    pub dragging: bool,
    pub dropped: Vec<String>,
}
struct Scroll {
    to: f32,
    max: f32,
}
struct Field {
    text: TextBox,
    shift: f32,
}
/// What a window remembers between two drawings.
pub struct Memory {
    anims: HashMap<Id, Animated>,
    scrolls: HashMap<Id, Scroll>,
    fields: HashMap<Id, Field>,
    pub(crate) areas: HashMap<Id, crate::area::Area>,
    pub(crate) focus: Option<Id>,
    pub(crate) focus_next: bool,
    active: Option<Id>,
    press_at: (f32, f32),
    last_drag: (f32, f32),
    /// What can be pointed at, as of the last drawing; later ones are on top.
    pub(crate) hits: Vec<(Id, Rect)>,
    pub(crate) captions: Vec<Rect>,
    pub(crate) follow: bool,
    tip: Option<(Id, Instant)>,
}
impl Default for Memory {
    fn default() -> Self {
        Memory {
            anims: Default::default(),
            scrolls: Default::default(),
            fields: Default::default(),
            areas: Default::default(),
            focus: None,
            focus_next: false,
            active: None,
            press_at: AWAY,
            last_drag: AWAY,
            hits: vec![],
            captions: vec![],
            follow: false,
            tip: None,
        }
    }
}
impl Memory {
    pub fn top(&self, x: f32, y: f32) -> Option<Id> {
        self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0)
    }
    pub(crate) fn busy(&self) -> bool {
        self.active.is_some() || self.follow
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Response {
    pub hovered: bool,
    pub held: bool,
    pub clicked: bool,
    pub double: bool,
    pub right: bool,
    /// Movement since the last time, while it is held.
    pub drag: Option<(f32, f32)>,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Edit {
    pub changed: bool,
    /// Enter was pressed.
    pub done: bool,
    pub focused: bool,
}

pub struct Ui<'u, 'a> {
    pub p: &'u mut Painter<'a>,
    pub pal: Palette,
    pub look: Look,
    pub input: Input,
    pub cx: Cx,
    pub now: Instant,
    pub(crate) mem: &'u mut Memory,
    hits: Vec<(Id, Rect)>,
    captions: Vec<Rect>,
    follow: bool,
    scope: Id,
    clip: Option<Rect>,
    /// Where `within` has put us in the window.
    origin: (f32, f32),
    tips: Vec<(Rect, String)>,
    pub(crate) again: Option<Duration>,
    pub(crate) redo: bool,
    pub(crate) size: Option<(f32, f32)>,
}

fn hash(scope: Id, v: impl Hash) -> Id {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    scope.hash(&mut h);
    v.hash(&mut h);
    h.finish()
}

impl<'u, 'a> Ui<'u, 'a> {
    pub(crate) fn new(p: &'u mut Painter<'a>, look: Look, input: Input, cx: Cx, mem: &'u mut Memory) -> Self {
        Ui { p, pal: look.pal, look, input, cx, now: Instant::now(), mem, hits: vec![], captions: vec![], follow: false, scope: 0, clip: None, origin: (0.0, 0.0), tips: vec![], again: None, redo: false, size: None }
    }
    pub(crate) fn finish(mut self) -> (Option<Duration>, bool, Option<(f32, f32)>) {
        self.draw_tips();
        if self.input.pressed && self.mem.top(self.input.mouse.0, self.input.mouse.1).is_none_or(|t| Some(t) != self.mem.focus) {
            self.mem.focus = None;
        }
        if self.input.released || !self.input.held {
            self.mem.active = None;
        }
        self.mem.hits = self.hits;
        self.mem.captions = self.captions;
        self.mem.follow = self.follow;
        (self.again, self.redo, self.size)
    }
    /// The whole window.
    pub fn area(&self) -> Rect {
        self.p.area()
    }
    pub fn id(&self, v: impl Hash) -> Id {
        hash(self.scope, v)
    }
    /// Names used inside `f` do not clash with the same names outside: for rows of a list.
    pub fn scoped<R>(&mut self, v: impl Hash, f: impl FnOnce(&mut Self) -> R) -> R {
        let old = self.scope;
        self.scope = hash(old, v);
        let r = f(self);
        self.scope = old;
        r
    }

    /// Draw inside `r` as if it were the whole window: `area()` and all positions then start at its corner.
    pub fn within<R>(&mut self, r: Rect, f: impl FnOnce(&mut Self) -> R) -> R {
        let (size, mouse, hits, clip, base) = (self.p.size, self.input.mouse, std::mem::take(&mut self.hits), self.clip, self.origin);
        self.p.push_origin(r.x, r.y);
        self.p.size = (r.w, r.h);
        self.input.mouse = (mouse.0 - r.x, mouse.1 - r.y);
        self.clip = clip.map(|c| c.offset(-r.x, -r.y));
        self.origin = (base.0 + r.x, base.1 + r.y);
        let caps = std::mem::take(&mut self.captions);
        let tips = std::mem::take(&mut self.tips);
        let out = f(self);
        self.p.pop_origin();
        self.p.size = size;
        self.input.mouse = mouse;
        self.clip = clip;
        self.origin = base;
        let new = std::mem::replace(&mut self.hits, hits);
        self.hits.extend(new.into_iter().map(|(i, h)| (i, h.offset(r.x, r.y))));
        let new = std::mem::replace(&mut self.captions, caps);
        self.captions.extend(new.into_iter().map(|h| h.offset(r.x, r.y)));
        let new = std::mem::replace(&mut self.tips, tips);
        self.tips.extend(new.into_iter().map(|(h, s)| (h.offset(r.x, r.y), s)));
        out
    }

    /// A picture of what `f` draws, in `r` and `k` times its size. Nothing in it can be pointed at: for previews.
    pub fn zoomed<R>(&mut self, r: Rect, k: f32, f: impl FnOnce(&mut Self) -> R) -> R {
        let (size, scale, mouse, clip) = (self.p.size, self.p.scale, self.input.mouse, self.clip.take());
        let (hits, captions, tips) = (self.hits.len(), self.captions.len(), self.tips.len());
        self.p.push_zoom(r.x, r.y, k);
        self.p.size = (r.w / k, r.h / k);
        self.input.mouse = AWAY;
        let out = f(self);
        self.p.pop_origin();
        (self.p.size, self.p.scale, self.input.mouse, self.clip) = (size, scale, mouse, clip);
        self.hits.truncate(hits);
        self.captions.truncate(captions);
        self.tips.truncate(tips);
        out
    }

    // ---- time -----------------------------------------------------------------------------

    /// Draw again after this long, for things that change by themselves.
    pub fn again(&mut self, after: Duration) {
        self.again = Some(self.again.map_or(after, |a| a.min(after)));
    }
    /// Draw again at once: something changed after it was drawn.
    pub fn redraw(&mut self) {
        self.redo = true;
    }
    /// Let the window have this size from the next drawing on. Can be told every time; follow a spring to animate it.
    pub fn resize(&mut self, w: f32, h: f32) {
        let half = 0.5 / self.p.scale;
        if !self.cx.still() && ((self.p.size.0 - w).abs() > half || (self.p.size.1 - h).abs() > half) {
            self.size = Some((w, h));
        }
    }
    /// A value on its way to `target`. Starts there the first time.
    pub fn anim(&mut self, v: impl Hash, target: f32) -> f32 {
        self.spring(v, target, self.look.motion.feedback())
    }
    pub fn spring(&mut self, v: impl Hash, target: f32, s: Option<Spring>) -> f32 {
        let id = self.id(("anim", hash(0, v)));
        let now = self.now;
        let a = self.mem.anims.entry(id).or_insert_with(|| Animated::new(target));
        if a.target() != target {
            a.go(now, target, s);
        }
        let (x, done) = (a.value(now), a.settled(now));
        if !done {
            self.again(Duration::ZERO);
        }
        x
    }
    /// From 0 to 1 the first time this is asked for: for things that appear.
    pub fn enter(&mut self, v: impl Hash) -> f32 {
        let v = hash(1, v);
        let id = self.id(("anim", hash(0, v)));
        if !self.mem.anims.contains_key(&id) {
            self.mem.anims.insert(id, Animated::new(0.0));
        }
        self.spring(v, 1.0, self.look.motion.retreat())
    }
    /// Let `enter` and `anim` of this name start over.
    pub fn forget(&mut self, v: impl Hash + Copy) {
        for k in [hash(0, v), hash(0, hash(1, v))] {
            let id = self.id(("anim", k));
            self.mem.anims.remove(&id);
        }
    }
    /// Draw `f` moved by `dy` and faded, by how far `t` is from 1.
    pub fn slide<R>(&mut self, t: f32, dx: f32, dy: f32, f: impl FnOnce(&mut Self) -> R) -> R {
        if t > 0.995 {
            return f(self);
        }
        self.p.push_shift(dx * (1.0 - t), dy * (1.0 - t), t);
        let r = f(self);
        self.p.pop_shift();
        r
    }

    // ---- pointer and keys -----------------------------------------------------------------

    /// Make a place that can be pointed at. What is asked for later lies on top.
    pub fn interact(&mut self, id: Id, r: Rect) -> Response {
        let seen = match self.clip {
            Some(c) => {
                let (x, y) = (r.x.max(c.x), r.y.max(c.y));
                rect(x, y, (r.right().min(c.right()) - x).max(0.0), (r.bottom().min(c.bottom()) - y).max(0.0))
            }
            None => r,
        };
        if seen.w > 0.0 && seen.h > 0.0 {
            self.hits.push((id, seen));
        }
        let (x, y) = self.input.mouse;
        let over = self.mem.top(x + self.origin.0, y + self.origin.1) == Some(id) && !self.input.dragging;
        let mut out = Response { hovered: over && self.mem.active.is_none_or(|a| a == id), ..Default::default() };
        if over && self.input.pressed {
            self.mem.active = Some(id);
            self.mem.press_at = (x, y);
            self.mem.last_drag = (x, y);
            self.redo = true;
        }
        let mine = self.mem.active == Some(id);
        out.held = mine && self.input.held;
        if out.held {
            let l = self.mem.last_drag;
            out.drag = Some((x - l.0, y - l.1));
            self.mem.last_drag = (x, y);
        }
        if mine && self.input.released && over {
            out.clicked = true;
            self.redo = true;
        }
        out.double = over && self.input.double;
        out.right = over && self.input.right;
        self.redo |= out.double || out.right;
        out
    }
    pub fn click(&mut self, name: impl Hash, r: Rect) -> Response {
        let id = self.id(name);
        self.interact(id, r)
    }
    /// Where the pointer was when the button went down.
    pub fn press_at(&self) -> (f32, f32) {
        self.mem.press_at
    }
    /// The pointer, if it is in `r`. The view is then drawn whenever it moves: for charts.
    pub fn pointer(&mut self, r: Rect) -> Option<(f32, f32)> {
        let (x, y) = self.input.mouse;
        self.follow |= r.contains(x, y);
        r.contains(x, y).then_some((x, y))
    }
    /// The window can be moved by this part, unless there is a control.
    pub fn caption(&mut self, r: Rect) {
        self.captions.push(r);
    }
    /// Was this key pressed? A text field with the keyboard takes its keys first if it was drawn before.
    pub fn key(&mut self, k: VIRTUAL_KEY) -> bool {
        let i = self.input.keys.iter().position(|p| p.key == k && !p.ctrl && !p.alt);
        i.map(|i| self.input.keys.remove(i)).is_some_and(|_| {
            self.redo = true;
            true
        })
    }
    pub fn ctrl(&mut self, k: VIRTUAL_KEY) -> bool {
        let i = self.input.keys.iter().position(|p| p.key == k && p.ctrl);
        i.map(|i| self.input.keys.remove(i)).is_some_and(|_| {
            self.redo = true;
            true
        })
    }
    /// Give the keyboard to the next text field that is drawn.
    pub fn focus_next(&mut self) {
        self.mem.focus_next = true;
    }
    pub fn has_focus(&self) -> bool {
        self.mem.focus.is_some()
    }
    pub fn blur(&mut self) {
        self.mem.focus = None;
    }
    /// Files dropped into `r` just now.
    pub fn dropped(&mut self, r: Rect) -> Vec<String> {
        let (x, y) = self.input.mouse;
        if self.input.dropped.is_empty() || !r.contains(x, y) {
            return vec![];
        }
        self.redo = true;
        std::mem::take(&mut self.input.dropped)
    }
    /// Files are being dragged over `r`.
    pub fn dragged_over(&self, r: Rect) -> bool {
        self.input.dragging && r.contains(self.input.mouse.0, self.input.mouse.1)
    }

    // ---- text -----------------------------------------------------------------------------

    pub fn text(&mut self, r: Rect, s: &str, size: f32, weight: u16, col: Color) {
        self.p.text(s, r, TextStyle { size, weight, align: Align::Left, color: col, wrap: false });
    }
    pub fn text_center(&mut self, r: Rect, s: &str, size: f32, weight: u16, col: Color) {
        self.p.text(s, r, TextStyle { size, weight, align: Align::Center, color: col, wrap: false });
    }
    pub fn text_right(&mut self, r: Rect, s: &str, size: f32, weight: u16, col: Color) {
        self.p.text(s, r, TextStyle { size, weight, align: Align::Right, color: col, wrap: false });
    }
    /// Text in lines; returns how high it is.
    pub fn text_wrap(&mut self, r: Rect, s: &str, size: f32, weight: u16, col: Color) -> f32 {
        self.p.text(s, r, TextStyle { size, weight, align: Align::Left, color: col, wrap: true });
        self.p.height(s, size, weight, r.w)
    }
    /// Body text, and the quieter kind.
    pub fn label(&mut self, r: Rect, s: &str) {
        self.text(r, s, 14.0, 400, self.pal.text)
    }
    pub fn dim(&mut self, r: Rect, s: &str) {
        self.text(r, s, 12.5, 400, self.pal.dim)
    }
    pub fn heading(&mut self, r: Rect, s: &str) {
        self.text(r, s, 15.0, 600, self.pal.text)
    }
    pub fn icon(&mut self, r: Rect, glyph: char, size: f32, col: Color) {
        self.p.icon(glyph, r, size, col)
    }
    pub fn image(&mut self, r: Rect, b: &Bitmap, radius: f32) {
        self.p.image(b, r, radius, 1.0)
    }
    /// Explain what is at `r` when the pointer rests there.
    pub fn tip(&mut self, r: Rect, s: &str) {
        let (x, y) = self.input.mouse;
        if self.clip.is_none_or(|c| c.contains(x, y)) && r.contains(x, y) && !self.input.held {
            self.tips.push((r, s.into()));
        }
    }
    fn draw_tips(&mut self) {
        let Some((r, s)) = self.tips.pop() else {
            self.mem.tip = None;
            return;
        };
        let id = hash(7, &s);
        let since = match self.mem.tip {
            Some((i, t)) if i == id => t,
            _ => {
                self.mem.tip = Some((id, self.now));
                self.now
            }
        };
        const WAIT: Duration = Duration::from_millis(450);
        let age = self.now.duration_since(since);
        if age < WAIT {
            self.again(WAIT - age);
            return;
        }
        let area = self.area();
        let w = (self.p.measure(&s, 12.0, 400) + 20.0).min(area.w - 16.0);
        let x = (r.cx() - w / 2.0).clamp(8.0, (area.w - w - 8.0).max(8.0));
        let y = if r.bottom() + 34.0 < area.h { r.bottom() + 6.0 } else { r.y - 34.0 };
        let b = rect(x, y, w, 28.0);
        self.p.fill(b, SMALL, self.pal.solid.alpha(0.98));
        self.p.stroke(b, SMALL, 1.0, self.pal.line);
        self.text_center(b, &s, 12.0, 400, self.pal.text);
    }

    // ---- controls -------------------------------------------------------------------------

    pub fn card(&mut self, r: Rect) {
        self.p.fill(r, CARD, self.pal.card);
        self.p.stroke(r, CARD, 1.0, self.pal.line.alpha(self.pal.line.a * 0.6));
    }
    pub fn separator(&mut self, x: f32, y: f32, w: f32) {
        self.p.fill(rect(x, y, w, 1.0), 0.0, self.pal.line);
    }
    /// Light under the pointer, for rows and anything else that can be clicked.
    pub fn glow(&mut self, id: Id, r: Rect, radius: f32, a: Response) {
        let t = self.anim(("glow", id), if a.held { 1.7 } else { a.hovered as u8 as f32 });
        self.p.fill(r, radius, self.pal.glow.alpha(self.pal.glow.a * t));
    }
    /// A row of a list that can be clicked. Draw its contents afterwards.
    pub fn row(&mut self, name: impl Hash, r: Rect, chosen: bool) -> Response {
        let id = self.id(name);
        let a = self.interact(id, r);
        let t = self.anim(("row", id), chosen as u8 as f32);
        self.p.fill(r, SMALL, self.pal.raised.alpha(self.pal.raised.a * 0.7 * t));
        self.glow(id, r, SMALL, a);
        a
    }
    pub fn button(&mut self, name: impl Hash, r: Rect, s: &str) -> bool {
        self.push(name, r, s, None, self.pal.track, self.pal.text)
    }
    /// The button for what is most likely wanted. One at most in view.
    pub fn primary(&mut self, name: impl Hash, r: Rect, s: &str) -> bool {
        self.push(name, r, s, None, self.pal.accent, self.pal.on_accent)
    }
    pub fn danger(&mut self, name: impl Hash, r: Rect, s: &str) -> bool {
        self.push(name, r, s, None, self.pal.bad.alpha(0.18), self.pal.bad)
    }
    pub fn button_with(&mut self, name: impl Hash, r: Rect, glyph: char, s: &str) -> bool {
        self.push(name, r, s, Some(glyph), self.pal.track, self.pal.text)
    }
    fn push(&mut self, name: impl Hash, r: Rect, s: &str, glyph: Option<char>, back: Color, front: Color) -> bool {
        let id = self.id(name);
        let a = self.interact(id, r);
        let k = self.spring(("press", id), if a.held { 1.0 } else { 0.0 }, self.look.motion.follow());
        let b = r.inset(k * 1.5, k * 1.0);
        self.p.fill(b, SMALL, back);
        self.glow(id, b, SMALL, a);
        match glyph {
            Some(g) => {
                let w = self.p.measure(s, 13.0, 500) + 22.0;
                let mut c = b.center(w.min(b.w - 8.0), b.h);
                let i = c.cut_left(16.0);
                self.icon(i, g, 14.0, front);
                c.cut_left(6.0);
                self.text(c, s, 13.0, 500, front);
            }
            None => self.text_center(b.inset(6.0, 0.0), s, 13.0, 500, front),
        }
        a.clicked
    }
    /// How wide a button with this text wants to be.
    pub fn button_width(&self, s: &str) -> f32 {
        (self.p.measure(s, 13.0, 500) + 32.0).max(72.0)
    }
    pub fn icon_button(&mut self, name: impl Hash, r: Rect, glyph: char, tip: &str) -> bool {
        let id = self.id(name);
        let a = self.interact(id, r);
        self.glow(id, r, SMALL, a);
        let k = self.spring(("press", id), if a.held { 0.86 } else { 1.0 }, self.look.motion.bounce());
        let col = if a.hovered { self.pal.text } else { self.pal.dim };
        self.icon(r, glyph, (r.h * 0.46).min(18.0) * k, col);
        if !tip.is_empty() {
            self.tip(r, tip);
        }
        a.clicked
    }
    /// A switch, 40×22, at the right end of `r`. The whole of `r` can be clicked. True when it changed.
    pub fn toggle(&mut self, name: impl Hash, r: Rect, on: &mut bool) -> bool {
        let id = self.id(name);
        let a = self.interact(id, r);
        if a.clicked {
            *on = !*on;
        }
        let t = self.spring(("switch", id), *on as u8 as f32, self.look.motion.follow());
        let b = rect(r.right() - 40.0, r.cy() - 11.0, 40.0, 22.0);
        self.p.fill(b, 11.0, self.pal.track.mix(self.pal.accent, t.clamp(0.0, 1.0)));
        let grow = self.anim(("grow", id), if a.held { 3.0 } else { 0.0 });
        let w = 16.0 + grow;
        let x = b.x + 3.0 + (b.w - 6.0 - w) * t;
        self.p.fill(rect(x, b.y + 3.0, w, 16.0), 8.0, self.pal.dim.alpha(1.0).mix(self.pal.on_accent, t.clamp(0.0, 1.0)));
        a.clicked
    }
    /// A line of settings: a title, what it means, and a switch.
    pub fn switch_row(&mut self, name: impl Hash, r: Rect, title: &str, about: &str, on: &mut bool) -> bool {
        self.card(r);
        let mut i = r.inset(16.0, 0.0);
        let changed = self.toggle(name, i, on);
        i.w -= 56.0;
        self.titled(i, title, about);
        changed
    }
    /// A title with a quieter line below, centred in height.
    pub fn titled(&mut self, r: Rect, title: &str, about: &str) {
        if about.is_empty() {
            self.label(r, title);
        } else {
            self.label(rect(r.x, r.cy() - 19.0, r.w, 20.0), title);
            self.dim(rect(r.x, r.cy() + 1.0, r.w, 18.0), about);
        }
    }
    /// 0 to 1. True while it is being changed.
    pub fn slider(&mut self, name: impl Hash, r: Rect, v: &mut f32) -> bool {
        let id = self.id(name);
        let a = self.interact(id, r);
        let mut changed = false;
        if a.held {
            let to = ((self.input.mouse.0 - r.x - 8.0) / (r.w - 16.0)).clamp(0.0, 1.0);
            changed = to != *v;
            *v = to;
        }
        let x = r.x + 8.0 + (r.w - 16.0) * v.clamp(0.0, 1.0);
        let bar = rect(r.x + 2.0, r.cy() - 2.0, r.w - 4.0, 4.0);
        self.p.fill(bar, 2.0, self.pal.track);
        self.p.fill(rect(bar.x, bar.y, x - bar.x, 4.0), 2.0, self.pal.accent);
        let q = self.anim(("knob", id), if a.held { 6.5 } else if a.hovered { 8.5 } else { 7.5 });
        self.p.circle(x, r.cy(), q, self.pal.accent);
        self.p.circle(x, r.cy(), q * 0.45, self.pal.on_accent);
        changed
    }
    /// A few choices side by side. True when another one was picked.
    pub fn segmented(&mut self, name: impl Hash, r: Rect, items: &[&str], at: &mut usize) -> bool {
        let id = self.id(name);
        self.p.fill(r, SMALL, self.pal.well);
        let cells = r.inset(3.0, 3.0).columns(items.len(), 2.0);
        let x = self.spring(("seg", id), *at as f32, self.look.motion.follow());
        if let Some(c) = cells.first() {
            self.p.fill(rect(c.x + x * (c.w + 2.0), c.y, c.w, c.h), 6.0, self.pal.raised);
        }
        let mut changed = false;
        for (i, (c, s)) in cells.iter().zip(items).enumerate() {
            let a = self.interact(hash(id, i), *c);
            if a.clicked && *at != i {
                *at = i;
                changed = true;
            }
            let col = if *at == i || a.hovered { self.pal.text } else { self.pal.dim };
            self.text_center(*c, s, 12.5, if *at == i { 600 } else { 400 }, col);
        }
        changed
    }
    pub fn progress(&mut self, r: Rect, v: f32) {
        self.p.fill(r, r.h / 2.0, self.pal.track);
        self.p.fill(rect(r.x, r.y, (r.w * v.clamp(0.0, 1.0)).max(r.h), r.h), r.h / 2.0, self.pal.accent);
    }
    /// One line of text to type in.
    pub fn text_field(&mut self, name: impl Hash, r: Rect, v: &mut String, hint: &str) -> Edit {
        self.p.fill(r, SMALL, self.pal.well);
        let e = self.bare_field(name, r.inset(12.0, 0.0), v, hint, 14.0);
        let t = self.anim(("line", self.scope, r.x as i32, r.y as i32), e.focused as u8 as f32);
        self.p.stroke(r, SMALL, 1.0, self.pal.line.mix(self.pal.accent, t));
        e
    }
    /// The same without a box around it.
    pub fn bare_field(&mut self, name: impl Hash, r: Rect, v: &mut String, hint: &str, size: f32) -> Edit {
        let id = self.id(name);
        let a = self.interact(id, r.inset(-8.0, 0.0));
        if std::mem::take(&mut self.mem.focus_next) {
            self.mem.focus = Some(id);
        }
        if a.held && self.input.pressed {
            self.mem.focus = Some(id);
            self.cx.take_keyboard();
        }
        let focused = self.mem.focus == Some(id);
        let mut f = self.mem.fields.remove(&id).unwrap_or(Field { text: TextBox::new(v), shift: 0.0 });
        if f.text.text != *v {
            f.text.set(v);
        }
        let sh = self.p.shared();
        // Only once it moves, or a double click would lose its selection again.
        if a.held && (self.input.pressed || (self.input.mouse.0 - self.mem.press_at.0).abs() > 3.0) {
            let at = sh.char_at(&f.text.text, size, 400, self.input.mouse.0 - r.x + f.shift);
            f.text.place(at, !self.input.pressed);
        }
        if a.double {
            f.text.select_all();
        }
        let mut done = false;
        if focused {
            for k in std::mem::take(&mut self.input.keys) {
                if !edit(&mut f.text, k) {
                    done |= k.key == VK_RETURN;
                    self.input.keys.push(k);
                }
            }
            if !self.input.text.is_empty() {
                f.text.insert(&std::mem::take(&mut self.input.text));
            }
        }
        let changed = f.text.text != *v;
        if changed {
            v.clone_from(&f.text.text);
            self.redo = true;
        }
        let w = |n: usize| sh.measure(&f.text.before(n), size, 400, None).0;
        let caret = w(f.text.caret);
        f.shift = f.shift.clamp((caret - r.w + 2.0).max(0.0), caret.max(0.0));
        self.p.clip(r.inset(-2.0, 0.0));
        let h = size * 1.35;
        if focused {
            let (from, to) = f.text.selection();
            if from != to {
                self.p.fill(rect(r.x + w(from) - f.shift, r.cy() - h / 2.0, w(to) - w(from), h), 3.0, self.pal.accent.alpha(0.35));
            }
        }
        if v.is_empty() {
            self.text(r, hint, size, 400, self.pal.faint);
        } else {
            let all = rect(r.x - f.shift, r.y, w(f.text.len()) + 20.0, r.h);
            self.text(all, v, size, 400, self.pal.text);
        }
        if focused {
            let x = self.spring(("caret", id), caret, self.look.motion.feedback());
            self.p.fill(rect(r.x + x - f.shift, r.cy() - h / 2.0, 1.5, h), 0.75, self.pal.accent);
        }
        self.p.unclip();
        self.mem.fields.insert(id, f);
        Edit { changed, done, focused }
    }
    /// A part that scrolls. `f` gets where the contents start and draws them `height` high.
    pub fn scroll(&mut self, name: impl Hash, view: Rect, height: f32, f: impl FnOnce(&mut Self, Rect)) {
        let id = self.id(name);
        let max = (height - view.h).max(0.0);
        let over = view.contains(self.input.mouse.0, self.input.mouse.1);
        let wheel = if over { std::mem::take(&mut self.input.wheel) } else { 0.0 };
        let s = self.mem.scrolls.entry(id).or_insert(Scroll { to: 0.0, max });
        s.max = max;
        s.to = (s.to - wheel * 96.0).clamp(0.0, max);
        let to = s.to;
        let y = self.spring(("scroll", id), to, self.look.motion.follow().map(|m| Spring { zeta: 1.0, ..m })).clamp(0.0, max);
        self.p.clip(view);
        let old = self.clip;
        self.clip = Some(match old {
            Some(o) => {
                let (x, y) = (o.x.max(view.x), o.y.max(view.y));
                rect(x, y, (o.right().min(view.right()) - x).max(0.0), (o.bottom().min(view.bottom()) - y).max(0.0))
            }
            None => view,
        });
        f(self, rect(view.x, view.y - y, view.w, height));
        self.clip = old;
        self.p.unclip();
        if max > 0.0 {
            let h = (view.h * view.h / height).max(28.0);
            let track = rect(view.right() - 7.0, view.y + 2.0, 7.0, view.h - 4.0);
            let a = self.interact(hash(id, "bar"), track);
            if let Some((_, dy)) = a.drag {
                let s = self.mem.scrolls.get_mut(&id).unwrap();
                s.to = (s.to + dy * max / (track.h - h)).clamp(0.0, max);
            }
            let t = self.anim(("bar", id), if a.hovered || a.held { 1.0 } else if over { 0.5 } else { 0.0 });
            let at = track.y + (track.h - h) * y / max;
            self.p.fill(rect(track.right() - 3.0 - 2.0 * t, at, 3.0 + t, h), 2.0, self.pal.text.alpha(0.12 + 0.2 * t));
        }
    }
    /// Scroll so that `y..y+h` of the contents shows.
    pub fn reveal(&mut self, name: impl Hash, view_h: f32, y: f32, h: f32) {
        let id = self.id(name);
        if let Some(s) = self.mem.scrolls.get_mut(&id) {
            let to = s.to.min(y).max(y + h - view_h).clamp(0.0, s.max.max(0.0));
            if to != s.to {
                s.to = to;
                self.redo = true;
            }
        }
    }
    pub fn scroll_to_top(&mut self, name: impl Hash) {
        let id = self.id(name);
        if let Some(s) = self.mem.scrolls.get_mut(&id) {
            s.to = 0.0;
        }
        let a = self.id(("anim", hash(0, ("scroll", id))));
        self.mem.anims.remove(&a);
    }
    /// Something to look at while there is nothing: an icon, a line, and what to do about it.
    pub fn empty(&mut self, r: Rect, glyph: char, title: &str, about: &str) {
        let c = r.center(r.w.min(420.0), 120.0);
        self.icon(rect(c.x, c.y, c.w, 44.0), glyph, 34.0, self.pal.faint);
        self.text_center(rect(c.x, c.y + 56.0, c.w, 24.0), title, 15.0, 600, self.pal.text);
        self.p.text(about, rect(c.x, c.y + 82.0, c.w, 40.0), TextStyle { size: 13.0, weight: 400, align: Align::Center, color: self.pal.dim, wrap: true });
    }
}

/// One key in a text field. False if it has no use for it.
pub(crate) fn edit(t: &mut TextBox, k: Press) -> bool {
    let m = match k.key {
        VK_LEFT => Some(if k.ctrl { Move::WordLeft } else { Move::Left }),
        VK_RIGHT => Some(if k.ctrl { Move::WordRight } else { Move::Right }),
        VK_HOME => Some(Move::Start),
        VK_END => Some(Move::End),
        _ => None,
    };
    if let Some(m) = m {
        t.go(m, k.shift);
        return true;
    }
    match k.key {
        VK_BACK => t.delete(if k.ctrl { Move::WordLeft } else { Move::Left }),
        VK_DELETE => t.delete(if k.ctrl { Move::WordRight } else { Move::Right }),
        VK_A if k.ctrl => t.select_all(),
        // Without a selection the keys are left for the view: it may have something better to copy.
        VK_C if k.ctrl && t.caret != t.anchor => {
            crate::app::copy_text(&t.selected());
        }
        VK_X if k.ctrl => {
            crate::app::copy_text(&t.selected());
            if t.caret != t.anchor {
                t.insert("");
            }
        }
        VK_V if k.ctrl => {
            if let Some(s) = crate::app::paste_text() {
                t.insert(&s);
            }
        }
        _ => return false,
    }
    true
}
