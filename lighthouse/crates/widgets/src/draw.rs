//! How widgets look. All sizes are for the natural size of a widget; `Ui::zoomed` does the rest.
use crate::data::{month_grid, sky_name, until, Data, Item, Needs};
use crate::engine::{Layer, Shape, Style};
use lh_kit::{icons, rect, rgb, Align, Bitmap, Color, Palette, Rect, TextStyle, Ui};
use smooth_core::date::Date;
use smooth_core::feeds::Sky;
use smooth_core::i18n::{month, weekday, weekday_short};
use std::collections::HashMap;
use std::rc::Rc;

pub type Pictures = HashMap<String, Option<Rc<Bitmap>>>;

/// Name, icon, and what it is for.
pub const KINDS: [(&str, &str, char); 7] = [
    ("clock", "Clock", icons::CLOCK),
    ("weather", "Weather", icons::SUN),
    ("notes", "Note", icons::NOTE),
    ("todo", "Checklist", icons::CHECK),
    ("calendar", "Calendar", icons::CALENDAR),
    ("system", "System", icons::PC),
    ("countdown", "Countdown", icons::HISTORY),
];
/// Styles from files in small, medium and large.
const STEPS: [f32; 3] = [0.7, 1.0, 1.35];

/// How large a widget is, and how much it is zoomed for that.
pub fn size(i: &Item, style: Option<&Style>) -> ((f32, f32), f32) {
    if let Some(s) = style {
        let k = STEPS[i.size.min(2) as usize];
        return ((s.width * k, s.height * k), k);
    }
    let (w, h, k) = match (i.kind.as_str(), i.size) {
        ("clock", 0) => (184.0, 92.0, 0.7),
        ("clock", 1) => (264.0, 132.0, 1.0),
        ("clock", _) => (376.0, 188.0, 1.424),
        ("weather" | "system" | "countdown" | "calendar", 0) => (164.0, 164.0, 1.0),
        ("weather", 1) => (336.0, 164.0, 1.0),
        ("weather", _) => (336.0, 348.0, 1.0),
        ("notes" | "todo", 0) => (220.0, 200.0, 1.0),
        ("notes" | "todo", 1) => (280.0, 280.0, 1.0),
        ("notes" | "todo", _) => (360.0, 420.0, 1.0),
        ("calendar", 1) => (272.0, 284.0, 1.0),
        ("calendar", _) => (354.0, 369.0, 1.3),
        ("system", 1) => (336.0, 128.0, 1.0),
        ("system", _) => (336.0, 232.0, 1.0),
        ("countdown", 1) => (336.0, 128.0, 1.0),
        _ => (437.0, 166.0, 1.3),
    };
    ((w, h), k)
}

pub fn needs(i: &Item, style: Option<&Style>) -> Needs {
    if let Some(s) = style {
        return s.needs();
    }
    let none = Needs::default();
    match i.kind.as_str() {
        "clock" => Needs { seconds: i.seconds, minutes: true, ..none },
        "weather" => Needs { weather: true, ..none },
        "system" => Needs { load: true, ..none },
        _ => none,
    }
}

/// White on whatever wallpaper there is, for widgets without glass.
pub fn clear(mut p: Palette) -> Palette {
    let light = Palette::new(true, p.accent, 0.42);
    (p.text, p.dim, p.faint) = (Color::WHITE, Color::WHITE.alpha(0.85), Color::WHITE.alpha(0.65));
    (p.track, p.line, p.well, p.raised, p.glow) = (Color::WHITE.alpha(0.24), Color::WHITE.alpha(0.2), light.well, light.raised, light.glow);
    // Palettes for light windows have a dark accent.
    let (h, s, l) = p.accent.hsl();
    p.accent = Color::from_hsl(h, s, l.max(0.64));
    p
}

pub struct Pen {
    /// Without glass everything gets a soft shadow.
    pub clear: bool,
}
const L: Align = Align::Left;
const C: Align = Align::Center;
const R: Align = Align::Right;

impl Pen {
    #[allow(clippy::too_many_arguments)]
    pub fn text(&self, ui: &mut Ui, r: Rect, s: &str, size: f32, weight: u16, align: Align, color: Color) {
        let t = TextStyle { size, weight, align, color, wrap: false };
        if self.clear {
            ui.p.text(s, r.offset(0.0, (size / 40.0).clamp(1.0, 3.0)), TextStyle { color: Color::BLACK.alpha(0.38 * color.a), ..t });
        }
        ui.p.text(s, r, t);
    }
}

/// Draw a built-in widget, or the style in its place, over the whole area. Notes only show their text here.
pub fn widget(ui: &mut Ui, i: &Item, style: Option<&Style>, d: &Data, pics: &Pictures) {
    let old = ui.pal;
    if !i.glass {
        ui.pal = clear(old);
    }
    let ((..), k) = size(i, style);
    let a = ui.area();
    ui.zoomed(a, k, |ui| {
        let pen = Pen { clear: !i.glass };
        match (style, i.kind.as_str()) {
            (Some(s), _) => file(ui, &pen, s, d, pics),
            (_, "clock") => digits(ui, &pen, i, d),
            (_, "weather") => weather(ui, &pen, i, d),
            (_, "calendar") => calendar(ui, &pen, i, d),
            (_, "system") => system(ui, &pen, i, d),
            (_, "countdown") => countdown(ui, &pen, i, d),
            (_, "notes") => {
                note_head(ui);
                let r = note_body(ui.area());
                let (s, col) = if i.text.is_empty() { ("Write something", ui.pal.faint) } else { (i.text.as_str(), ui.pal.text) };
                ui.text_wrap(r, s, NOTE, 400, col);
            }
            // Only looked at here.
            (_, "todo") => {
                crate::list::ui(ui, &mut i.clone(), &mut None);
            }
            _ => {}
        }
    });
    ui.pal = old;
}

// ---- clock ------------------------------------------------------------------------------

fn digits(ui: &mut Ui, pen: &Pen, i: &Item, d: &Data) {
    let a = ui.area();
    let p = ui.pal;
    let (time, half, s) = (d.time(), d.half(), format!("{:02}", d.hms().2));
    let size = if i.seconds { 58.0 } else { 66.0 };
    let w = ui.p.measure(&time, size, 300);
    let side = if half.is_empty() && !i.seconds { 0.0 } else { 26.0 };
    let x = a.cx() - (w + side) / 2.0;
    let row = if i.show_date { rect(0.0, 14.0, a.w, 74.0) } else { a };
    pen.text(ui, rect(x - 4.0, row.y, w + 12.0, row.h), &time, size, 300, L, p.text);
    let base = row.cy() + size * 0.34;
    let mut y = base - 16.0;
    if i.seconds {
        pen.text(ui, rect(x + w + 6.0, y - 2.0, 40.0, 20.0), &s, 17.0, 400, L, p.accent);
        y -= 19.0;
    }
    pen.text(ui, rect(x + w + 6.0, y, 40.0, 18.0), half, 12.5, 600, L, p.dim);
    if i.show_date {
        let t = d.date();
        let s = format!("{}, {} {}", weekday(t.weekday()), t.d, month(t.m));
        pen.text(ui, rect(0.0, 92.0, a.w, 22.0), &s, 14.0, 400, C, p.dim);
    }
}

// ---- weather ----------------------------------------------------------------------------

fn weather(ui: &mut Ui, pen: &Pen, i: &Item, d: &Data) {
    let p = ui.pal;
    let a = ui.area();
    let Some(town) = &d.town else {
        sky(ui, Sky::Partly, true, a.cx(), a.h / 2.0 - 24.0, 44.0);
        pen.text(ui, rect(0.0, a.h / 2.0 + 8.0, a.w, 20.0), "Choose a place", 14.0, 600, C, p.text);
        pen.text(ui, rect(0.0, a.h / 2.0 + 28.0, a.w, 18.0), "for the weather", 12.5, 400, C, p.dim);
        return;
    };
    let Some(w) = d.weather() else {
        pen.text(ui, rect(20.0, 16.0, a.w - 40.0, 20.0), &town.name, 13.5, 600, L, p.text);
        pen.text(ui, rect(0.0, a.h / 2.0 - 4.0, a.w, 20.0), "No weather yet", 12.5, 400, C, p.dim);
        return;
    };
    let small = i.size == 0;
    let sky_w = if small { 40.0 } else { 48.0 };
    pen.text(ui, rect(20.0, 16.0, if small { a.w - 74.0 } else { 160.0 }, 20.0), &town.name, 13.5, 600, L, p.text);
    pen.text(ui, rect(18.0, 38.0, 120.0, 52.0), &d.degrees(w.temp), 44.0, 300, L, p.text);
    sky(ui, w.sky, w.day, a.w - 20.0 - sky_w / 2.0, if small { 34.0 } else { 38.0 }, sky_w);
    let range = w.days.first().map_or(String::new(), |t| format!("{} / {}", d.degrees(t.2), d.degrees(t.1)));
    let now = d.age().unwrap_or_else(|| sky_name(w.sky, w.day).into());
    if small {
        pen.text(ui, rect(20.0, 102.0, a.w - 32.0, 18.0), &now, 13.0, 400, L, p.text);
        pen.text(ui, rect(20.0, 122.0, a.w - 32.0, 18.0), &range, 12.5, 400, L, p.dim);
        return;
    }
    // Beside the drawing: what it is called.
    pen.text(ui, rect(130.0, 44.0, a.w - 130.0 - 24.0 - sky_w, 18.0), &now, 13.0, 400, R, p.text);
    pen.text(ui, rect(130.0, 63.0, a.w - 130.0 - 24.0 - sky_w, 18.0), &range, 12.5, 400, R, p.dim);
    for (c, (h, t, s, _, day)) in rect(12.0, 96.0, a.w - 24.0, 60.0).columns(7, 0.0).iter().zip(w.hours.iter().skip(1)) {
        let name = if d.h24 { format!("{h:02}") } else { format!("{}{}", (h + 11) % 12 + 1, if *h < 12 { "am" } else { "pm" }) };
        pen.text(ui, rect(c.x, c.y, c.w, 16.0), &name, 11.0, 400, C, p.dim);
        sky(ui, *s, *day, c.cx(), c.y + 27.0, 21.0);
        pen.text(ui, rect(c.x + 2.0, c.y + 39.0, c.w, 18.0), &d.degrees(*t), 12.5, 600, C, p.text);
    }
    if i.size < 2 {
        return;
    }
    ui.separator(20.0, 170.0, a.w - 40.0);
    let days = &w.days[..w.days.len().min(5)];
    let lo = days.iter().map(|x| x.1).fold(f32::MAX, f32::min);
    let hi = days.iter().map(|x| x.2).fold(f32::MIN, f32::max);
    for (n, (date, l, h, s)) in days.iter().enumerate() {
        let y = 180.0 + n as f32 * 31.0;
        let name = if *date == d.date() { "Today" } else { weekday(date.weekday()) };
        pen.text(ui, rect(20.0, y, 96.0, 31.0), name, 13.0, 400, L, if n == 0 { p.text } else { p.dim });
        sky(ui, *s, true, 132.0, y + 15.5, 21.0);
        pen.text(ui, rect(150.0, y, 34.0, 31.0), &d.degrees(*l), 12.5, 400, R, p.dim);
        let bar = rect(196.0, y + 13.5, 80.0, 4.0);
        let at = |t: f32| bar.x + bar.w * (t - lo) / (hi - lo).max(1.0);
        ui.p.fill(bar, 2.0, p.track);
        ui.p.fill(rect(at(*l), bar.y, (at(*h) - at(*l)).max(4.0), 4.0), 2.0, p.accent);
        pen.text(ui, rect(280.0, y, 36.0, 31.0), &d.degrees(*h), 12.5, 600, R, p.text);
    }
}

/// The sky as a small drawing around a point, `s` wide.
pub fn sky(ui: &mut Ui, sky: Sky, day: bool, x: f32, y: f32, s: f32) {
    let pal = ui.pal;
    let white = pal.text.luminance() > 0.5;
    // Shapes lie over each other, so nothing here may be see-through.
    let cloud = if white { rgb(0xe9edf3) } else { rgb(0x9aa4b2) };
    let dark = if white { rgb(0xb4bdca) } else { rgb(0x76808f) };
    let sun = if white { rgb(0xffc857) } else { rgb(0xf0a020) };
    let moon = if white { rgb(0xdfe3f5) } else { rgb(0x7b86a8) };
    let drop = if white { rgb(0x7cc4ff) } else { rgb(0x3b8fd8) };
    let p = &mut *ui.p;
    let body = |p: &lh_kit::Painter, x: f32, y: f32, s: f32, c: Color| {
        p.fill(rect(x - s * 0.45, y - s * 0.02, s * 0.9, s * 0.3), s * 0.15, c);
        p.circle(x - s * 0.2, y + s * 0.02, s * 0.17, c);
        p.circle(x + s * 0.08, y - s * 0.07, s * 0.24, c);
    };
    let light = |p: &lh_kit::Painter, x: f32, y: f32, s: f32| {
        if day {
            p.circle(x, y, s * 0.24, sun);
            for i in 0..8 {
                let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                p.line((x + s * 0.34 * sin, y - s * 0.34 * cos), (x + s * 0.44 * sin, y - s * 0.44 * cos), s * 0.06, sun);
            }
        } else {
            // A crescent: a circle without the part a second one covers, up to the right of it.
            let (r, inner, off) = (s * 0.36, 0.82f32, 0.5f32);
            let up = (-40.0f32).to_radians();
            let wide = ((1.0 + off * off - inner * inner) / (2.0 * off)).acos();
            let back = ((off * off + inner * inner - 1.0) / (2.0 * off * inner)).acos();
            let (mx, my) = (x + r * off * up.cos(), y + r * off * up.sin());
            let turn = std::f32::consts::TAU;
            let part = |i: usize| i as f32 / 24.0;
            let mut pts: Vec<(f32, f32)> = (0..=24).map(|i| up + wide + (turn - 2.0 * wide) * part(i)).map(|a| (x + r * a.cos(), y + r * a.sin())).collect();
            pts.extend((1..24).map(|i| up - back - (turn - 2.0 * back) * part(i)).map(|a| (mx + r * inner * a.cos(), my + r * inner * a.sin())));
            p.polygon(&pts, moon);
        }
    };
    let below = |p: &lh_kit::Painter, n: usize, f: &dyn Fn(&lh_kit::Painter, f32, f32)| {
        for i in 0..n {
            f(p, x + (i as f32 - (n as f32 - 1.0) / 2.0) * s * 0.24, y + s * 0.33);
        }
    };
    match sky {
        Sky::Clear => light(p, x, y, s),
        Sky::Partly => {
            light(p, x + s * 0.2, y - s * 0.18, s * 0.72);
            body(p, x - s * 0.06, y + s * 0.1, s * 0.86, cloud);
        }
        Sky::Cloudy => {
            body(p, x + s * 0.16, y - s * 0.1, s * 0.66, dark);
            body(p, x - s * 0.05, y + s * 0.06, s * 0.9, cloud);
        }
        Sky::Fog => {
            body(p, x, y - s * 0.12, s * 0.86, cloud);
            for i in 0..2 {
                let y = y + s * (0.26 + 0.14 * i as f32);
                p.line((x - s * 0.34, y), (x + s * 0.34, y), s * 0.06, dark);
            }
        }
        Sky::Rain => {
            body(p, x, y - s * 0.12, s * 0.9, cloud);
            below(p, 3, &|p, x, y| p.line((x + s * 0.03, y - s * 0.07), (x - s * 0.03, y + s * 0.08), s * 0.065, drop));
        }
        Sky::Snow => {
            body(p, x, y - s * 0.12, s * 0.9, cloud);
            below(p, 3, &|p, x, y| p.circle(x, y, s * 0.055, drop));
        }
        Sky::Storm => {
            body(p, x, y - s * 0.12, s * 0.9, dark);
            let q = |a: f32, b: f32| (x + a * s, y + b * s);
            p.polygon(&[q(0.06, 0.06), q(-0.14, 0.32), q(-0.01, 0.32), q(-0.07, 0.52), q(0.15, 0.24), q(0.02, 0.24)], sun);
        }
    }
}

// ---- notes ------------------------------------------------------------------------------

pub const NOTE: f32 = 14.0;
/// The strip a note is moved by.
pub const HEAD: f32 = 26.0;
pub fn note_head(ui: &mut Ui) {
    let a = ui.area();
    ui.p.fill(rect(a.cx() - 14.0, 11.0, 28.0, 3.0), 1.5, ui.pal.accent.alpha(0.9));
}
pub fn note_body(a: Rect) -> Rect {
    rect(18.0, HEAD, a.w - 28.0, a.h - HEAD - 14.0)
}

// ---- calendar ---------------------------------------------------------------------------

fn calendar(ui: &mut Ui, pen: &Pen, i: &Item, d: &Data) {
    let p = ui.pal;
    let a = ui.area();
    let t = d.date();
    if i.size == 0 {
        pen.text(ui, rect(0.0, 20.0, a.w, 20.0), weekday(t.weekday()), 13.5, 600, C, p.accent);
        pen.text(ui, rect(0.0, 40.0, a.w, 80.0), &t.d.to_string(), 64.0, 300, C, p.text);
        pen.text(ui, rect(0.0, 122.0, a.w, 20.0), month(t.m), 13.5, 400, C, p.dim);
        return;
    }
    pen.text(ui, rect(22.0, 16.0, 160.0, 22.0), month(t.m), 15.0, 600, L, p.text);
    pen.text(ui, rect(120.0, 16.0, a.w - 142.0, 22.0), &t.y.to_string(), 13.0, 400, R, p.dim);
    days(ui, pen, rect(14.0, 44.0, a.w - 28.0, a.h - 56.0), t, t, d.week, None);
}
/// The days of the month of `shown`. With `pick`, they can be clicked and that one is marked too; returns which was.
pub fn days(ui: &mut Ui, pen: &Pen, r: Rect, shown: Date, today: Date, week: usize, pick: Option<Date>) -> Option<Date> {
    let p = ui.pal;
    let grid = month_grid(shown, week);
    let head = 24.0;
    let cw = r.w / 7.0;
    for c in 0..7 {
        let s = weekday_short((week + c) % 7);
        pen.text(ui, rect(r.x + c as f32 * cw, r.y, cw, head), &s.chars().take(2).collect::<String>(), 11.5, 400, C, p.faint);
    }
    // Always room for six rows, but five are spread over it.
    let rows = grid.len().div_ceil(7).max(5) as f32;
    let ch = (r.h - head) / rows;
    let mut out = None;
    for (n, day) in grid.iter().enumerate() {
        if day.m != shown.m {
            continue;
        }
        let c = rect(r.x + (n % 7) as f32 * cw, r.y + head + (n / 7) as f32 * ch, cw, ch);
        let dot = (cw.min(ch) / 2.0 - 1.0).min(15.0);
        let mut col = if day.weekday() >= 5 { p.dim } else { p.text };
        let mut weight = 400;
        if pick.is_some() {
            let a = ui.click(("day", day.days()), c);
            if a.hovered {
                ui.p.circle(c.cx(), c.cy(), dot, p.track);
            }
            if a.clicked {
                out = Some(*day);
            }
        }
        if pick == Some(*day) || pick.is_none() && *day == today {
            ui.p.circle(c.cx(), c.cy(), dot, p.accent);
            (col, weight) = (p.on_accent, 600);
        } else if *day == today {
            (col, weight) = (p.accent, 600);
        }
        ui.p.text(&day.d.to_string(), c, TextStyle { size: 12.5, weight, align: C, color: col, wrap: false });
    }
    out
}

// ---- system -----------------------------------------------------------------------------

fn system(ui: &mut Ui, pen: &Pen, i: &Item, d: &Data) {
    let p = ui.pal;
    let a = ui.area();
    let l = d.load.unwrap_or_default();
    let percent = |v: f32| format!("{}%", (v * 100.0).round());
    if i.size == 0 {
        // Two rings: the processor outside, the memory inside.
        ui.p.ring(a.cx(), 66.0, 44.0, 6.0, l.cpu, p.accent, p.track);
        ui.p.ring(a.cx(), 66.0, 34.0, 6.0, l.memory, p.text.alpha(0.6), p.track);
        pen.text(ui, rect(0.0, 50.0, a.w, 32.0), &percent(l.cpu), 17.0, 600, C, p.text);
        let m = rect(12.0, 126.0, a.w - 24.0, 18.0);
        pen.text(ui, m, &format!("Memory {}", percent(l.memory)), 12.5, 400, C, p.dim);
        return;
    }
    let mut all = vec![("Processor", l.cpu), ("Memory", l.memory), ("Disk", l.disk)];
    if let Some(b) = l.battery {
        all.push(("Battery", b));
    }
    let n = all.len();
    for (c, (name, v)) in rect(14.0, 0.0, a.w - 28.0, 128.0).columns(n, 0.0).iter().zip(all) {
        let col = match name {
            "Battery" if v < 0.2 && !l.charging => p.bad,
            "Battery" => p.accent,
            _ if v > 0.92 => p.warn,
            _ => p.accent,
        };
        ui.p.ring(c.cx(), 52.0, 27.0, 5.0, v, col, p.track);
        pen.text(ui, rect(c.x, 40.0, c.w, 24.0), &format!("{}", (v * 100.0).round()), 15.0, 600, C, p.text);
        pen.text(ui, rect(c.x, 92.0, c.w, 18.0), name, 12.0, 400, C, p.dim);
    }
    if i.size == 2 {
        let r = rect(0.0, 158.0, a.w, a.h - 158.0);
        ui.p.chart(r, &d.cpu, 1.8, p.accent, true);
        pen.text(ui, rect(20.0, 130.0, a.w - 40.0, 18.0), "Processor, last two minutes", 12.0, 400, L, p.faint);
        if d.load.is_some() {
            let m = format!("{} of {}", crate::data::bytes(l.memory_used), crate::data::bytes(l.memory_total));
            pen.text(ui, rect(180.0, 130.0, a.w - 200.0, 18.0), &m, 12.0, 400, R, p.faint);
        }
    }
}

// ---- countdown --------------------------------------------------------------------------

fn countdown(ui: &mut Ui, pen: &Pen, i: &Item, d: &Data) {
    let p = ui.pal;
    let a = ui.area();
    let to = Date::parse(&i.date);
    let (n, unit) = to.map_or((String::from("–"), "no date yet"), |t| until(d.date(), t));
    let label = if i.label.is_empty() { "Countdown" } else { &i.label };
    let on = to.map_or(String::new(), |t| format!("{} {} {}", t.d, month(t.m), t.y));
    if i.size == 0 {
        let size = if n.len() > 3 { 36.0 } else { 54.0 };
        pen.text(ui, rect(14.0, 18.0, a.w - 28.0, 20.0), label, 13.5, 600, C, p.accent);
        pen.text(ui, rect(0.0, 42.0, a.w, 70.0), &n, size, 300, C, p.text);
        pen.text(ui, rect(0.0, 118.0, a.w, 20.0), if unit.is_empty() { &on } else { unit }, 12.5, 400, C, p.dim);
        return;
    }
    let size = if n.len() > 3 { 38.0 } else { 56.0 };
    let w = ui.p.measure(&n, size, 300).max(84.0);
    pen.text(ui, rect(22.0, 18.0, w + 8.0, 68.0), &n, size, 300, C, p.text);
    pen.text(ui, rect(22.0, 88.0, w + 8.0, 18.0), unit, 12.5, 400, C, p.dim);
    let x = 22.0 + w + 30.0;
    ui.p.fill(rect(x - 12.0, 38.0, 2.0, a.h - 76.0), 1.0, p.accent);
    pen.text(ui, rect(x + 6.0, a.h / 2.0 - 24.0, a.w - x - 22.0, 24.0), label, 17.0, 600, L, p.text);
    pen.text(ui, rect(x + 6.0, a.h / 2.0 + 2.0, a.w - x - 22.0, 20.0), &on, 12.5, 400, L, p.dim);
}

// ---- from files -------------------------------------------------------------------------

fn colour(p: &Palette, l: &Layer) -> Color {
    let c = match l.color.as_str() {
        "text" | "" => p.text,
        "dim" => p.dim,
        "faint" => p.faint,
        "accent" => p.accent,
        "on accent" => p.on_accent,
        "good" => p.good,
        "warn" => p.warn,
        "bad" => p.bad,
        c => match Color::parse(c) {
            // Old clock styles are white throughout; on light glass that means the colour of text.
            Some(c) if c == Color::WHITE => p.text,
            Some(c) => c,
            None => p.text,
        },
    };
    c.alpha(c.a * l.opacity)
}
fn file(ui: &mut Ui, pen: &Pen, s: &Style, d: &Data, pics: &Pictures) {
    let pal = ui.pal;
    let shade = |c: Color| Color::BLACK.alpha(if pen.clear { 0.35 * c.a } else { 0.0 });
    let down = |p: (f32, f32)| (p.0, p.1 + 1.5);
    for (l, shape) in s.shapes(d) {
        let col = colour(&pal, l);
        let track = pal.text.alpha(l.track);
        match shape {
            Shape::Text { text, x, y, w, size, weight, align } => {
                let w = if w > 0.0 { w } else { 1600.0 };
                let (x, al) = match align {
                    -1 => (x, L),
                    1 => (x - w, R),
                    _ => (x - w / 2.0, C),
                };
                pen.text(ui, rect(x, y - size, w, size * 2.0), &text, size, weight, al, col);
            }
            Shape::Line { from, to, width } => {
                if pen.clear {
                    ui.p.line(down(from), down(to), width, shade(col));
                }
                ui.p.line(from, to, width, col);
            }
            Shape::Stroke { from, to, width } => {
                if pen.clear {
                    ui.p.stroke_line(down(from), down(to), width, shade(col));
                }
                ui.p.stroke_line(from, to, width, col);
            }
            Shape::Arc { x, y, r, width, value } => {
                if track.a > 0.0 {
                    ui.p.arc(x, y, r, width, 0.0, 1.0, track);
                }
                ui.p.arc(x, y, r, width, 0.0, value, col);
            }
            Shape::Circle { x, y, r } => ui.p.circle(x, y, r, col),
            Shape::Rect { x, y, w, h, round } => ui.p.fill(rect(x, y, w, h), round, col),
            Shape::Bar { x, y, w, h, value } => {
                if track.a > 0.0 {
                    ui.p.fill(rect(x, y, w, h), l.r, track);
                }
                let part = if h > w { rect(x, y + h * (1.0 - value), w, h * value) } else { rect(x, y, w * value, h) };
                ui.p.fill(part, l.r, col);
            }
            Shape::Graph { x, y, w, h, width } => ui.p.chart(rect(x, y, w, h), &d.cpu, width, col, true),
            Shape::Icon { glyph, x, y, size } => ui.icon(rect(x - size, y - size, size * 2.0, size * 2.0), glyph, size, col),
            Shape::Sky { sky: s, day, x, y, size } => sky(ui, s, day, x, y, size),
            Shape::Image { file, x, y, w, h, round } => {
                if let Some(Some(b)) = pics.get(&file) {
                    ui.p.image(b, rect(x, y, w, h), round, l.opacity);
                }
            }
        }
    }
}
