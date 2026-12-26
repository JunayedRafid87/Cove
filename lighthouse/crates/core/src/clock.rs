//! Desktop clock styles. A style is a small text file that only describes what to draw, so a new
//! one can be added without a new build, and nothing in it can run.
use crate::date::Date;
use crate::letters;
use serde::Deserialize;

/// Those that come with the program.
pub const BUILT_IN: [(&str, &str); 6] = [
    ("dusk", include_str!("../clocks/dusk.toml")),
    ("dial", include_str!("../clocks/dial.toml")),
    ("words", include_str!("../clocks/words.toml")),
    ("rings", include_str!("../clocks/rings.toml")),
    ("segments", include_str!("../clocks/segments.toml")),
    ("cutout", include_str!("../clocks/cutout.toml")),
];

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Style {
    pub name: String,
    pub width: f32,
    pub height: f32,
    /// Where on the screen: `top`, `bottom-left`, `center` and so on, moved by `x` and `y`.
    pub anchor: String,
    pub x: f32,
    pub y: f32,
    pub layer: Vec<Layer>,
}
impl Default for Style {
    fn default() -> Self {
        Style { name: String::new(), width: 400.0, height: 200.0, anchor: "top".into(), x: 0.0, y: 60.0, layer: vec![] }
    }
}

/// One thing to draw. Fields a kind has no use for are left alone.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Layer {
    #[serde(rename = "type")]
    pub kind: String,
    pub text: String,
    /// `hour`, `minute` or `second`, for hands and rings.
    pub of: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
    pub size: f32,
    pub weight: u16,
    pub align: String,
    pub length: f32,
    pub tail: f32,
    pub width: f32,
    pub count: u32,
    /// `accent`, `text`, or `#rrggbb`.
    pub color: String,
    pub opacity: f32,
}
impl Default for Layer {
    fn default() -> Self {
        Layer {
            kind: String::new(),
            text: String::new(),
            of: "minute".into(),
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            r: 0.0,
            size: 20.0,
            weight: 400,
            align: "center".into(),
            length: 10.0,
            tail: 0.0,
            width: 2.0,
            count: 12,
            color: "#ffffff".into(),
            opacity: 1.0,
        }
    }
}

/// What is left to do once the time is known.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// Centred on `y`; `align` says what `x` is.
    Text {
        text: String,
        x: f32,
        y: f32,
        size: f32,
        weight: u16,
        align: i8,
    },
    Line {
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
    },
    Arc {
        x: f32,
        y: f32,
        r: f32,
        width: f32,
        value: f32,
    },
    /// A stroke with square ends, for lettering.
    Stroke {
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
    },
    Circle {
        x: f32,
        y: f32,
        r: f32,
    },
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        round: f32,
    },
}

pub struct When<'a> {
    pub date: Date,
    /// Seconds since midnight.
    pub second: u32,
    pub h24: bool,
    pub weekday: &'a str,
    pub month: &'a str,
}

/// A style from its file, or why it is not one.
pub fn parse(text: &str) -> Result<Style, String> {
    let mut s: Style = toml::from_str(text).map_err(|e| e.message().to_string())?;
    if s.layer.is_empty() {
        return Err("no layers".into());
    }
    // A file from elsewhere must not ask for a wall-sized picture or endless work.
    s.width = s.width.clamp(40.0, 1600.0);
    s.height = s.height.clamp(40.0, 900.0);
    s.layer.truncate(64);
    for l in &mut s.layer {
        l.count = l.count.min(120);
        l.size = l.size.clamp(4.0, 400.0);
        l.text.truncate(l.text.char_indices().nth(120).map_or(l.text.len(), |c| c.0));
    }
    Ok(s)
}

impl Style {
    /// Whether it has to be drawn again every second.
    pub fn has_seconds(&self) -> bool {
        self.layer.iter().any(|l| l.of == "second" && matches!(l.kind.as_str(), "hand" | "ring") || l.text.contains("{ss}"))
    }
    /// The top left corner on an area of this size.
    pub fn place(&self, width: f32, height: f32) -> (f32, f32) {
        let a = self.anchor.as_str();
        let x = if a.ends_with("left") {
            0.0
        } else if a.ends_with("right") {
            width - self.width
        } else {
            (width - self.width) / 2.0
        };
        let y = if a.starts_with("top") {
            0.0
        } else if a.starts_with("bottom") {
            height - self.height
        } else {
            (height - self.height) / 2.0
        };
        ((x + self.x).clamp(0.0, (width - self.width).max(0.0)), (y + self.y).clamp(0.0, (height - self.height).max(0.0)))
    }
    /// What to draw now, each with its layer.
    pub fn shapes<'s>(&'s self, t: &When) -> Vec<(&'s Layer, Shape)> {
        let mut out = vec![];
        let (h, m, s) = (t.second / 3600 % 24, t.second / 60 % 60, t.second % 60);
        let turn = |of: &str| match of {
            "hour" => (h % 12) as f32 / 12.0 + m as f32 / 720.0,
            "second" => s as f32 / 60.0,
            _ => m as f32 / 60.0,
        };
        let at = |x: f32, y: f32, turn: f32, len: f32| {
            let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
            (x + len * sin, y - len * cos)
        };
        for l in &self.layer {
            let shape = match l.kind.as_str() {
                "text" => {
                    let align = match l.align.as_str() {
                        "left" => -1,
                        "right" => 1,
                        _ => 0,
                    };
                    Shape::Text { text: fill(&l.text, t), x: l.x, y: l.y, size: l.size, weight: l.weight, align }
                }
                "hand" => {
                    let v = turn(&l.of);
                    Shape::Line { from: at(l.x, l.y, v, -l.tail), to: at(l.x, l.y, v, l.length), width: l.width }
                }
                "ring" => Shape::Arc { x: l.x, y: l.y, r: l.r, width: l.width, value: turn(&l.of) },
                "ticks" => {
                    for i in 0..l.count {
                        let v = i as f32 / l.count.max(1) as f32;
                        out.push((l, Shape::Line { from: at(l.x, l.y, v, l.r - l.length), to: at(l.x, l.y, v, l.r), width: l.width }));
                    }
                    continue;
                }
                "segments" | "cut" => {
                    for s in lettering(l, &fill(&l.text, t)) {
                        out.push((l, s));
                    }
                    continue;
                }
                "circle" => Shape::Circle { x: l.x, y: l.y, r: l.r },
                "rect" => Shape::Rect { x: l.x, y: l.y, w: l.w, h: l.h, round: l.r },
                // A newer kind than this version knows.
                _ => continue,
            };
            out.push((l, shape));
        }
        out
    }
}

/// `text` in strokes, `size` high and centred on the layer's place; `r` is the space between
/// letters. A word with a letter that has not been drawn is set in type instead.
pub fn lettering(l: &Layer, text: &str) -> Vec<Shape> {
    let segments = l.kind == "segments";
    let tall = l.size;
    let gap = if l.r > 0.0 { l.r } else { tall * 0.2 };
    let chars: Vec<char> = text.chars().flat_map(char::to_uppercase).collect();
    if !segments && chars.iter().any(|c| *c != ' ' && letters::cut(*c).is_none()) {
        return vec![Shape::Text { text: text.to_uppercase(), x: l.x, y: l.y, size: tall, weight: 300, align: 0 }];
    }
    let wide = |c: char| match c {
        ':' => tall * 0.12,
        ' ' => tall * 0.4,
        'I' if !segments => tall * 0.25,
        'W' | 'M' if !segments => tall * 1.05,
        _ => tall * if segments { 0.5 } else { 0.75 },
    };
    let all = chars.iter().map(|c| wide(*c)).sum::<f32>() + gap * chars.len().saturating_sub(1) as f32;
    let (mut x, y) = (l.x - all / 2.0, l.y - tall / 2.0);
    let mut out = vec![];
    for c in chars {
        let w = wide(c);
        if c == ':' {
            for k in [0.3, 0.7] {
                out.push(Shape::Circle { x: x + w / 2.0, y: y + tall * k, r: l.width / 2.0 });
            }
        }
        let strokes = if segments { letters::segments(c).unwrap_or_default() } else { letters::cut(c).map_or_else(Vec::new, <[_]>::to_vec) };
        for (a, b, c, d) in strokes {
            out.push(Shape::Stroke { from: (x + a * w, y + b * tall), to: (x + c * w, y + d * tall), width: l.width });
        }
        x += w + gap;
    }
    out
}

fn fill(text: &str, t: &When) -> String {
    let (h, m, s) = (t.second / 3600 % 24, t.second / 60 % 60, t.second % 60);
    let shown = if t.h24 { h } else { (h + 11) % 12 + 1 };
    let mut out = text.to_string();
    // Capitals, for styles that shout; before the others, which they do not contain.
    for (k, v) in [("{WEEKDAY}", t.weekday.to_uppercase()), ("{MONTH}", t.month.to_uppercase()), ("{MON}", t.month.chars().take(3).collect::<String>().to_uppercase())] {
        out = out.replace(k, &v);
    }
    for (k, v) in [
        ("{words}", words(h, m)),
        ("{weekday}", t.weekday.to_string()),
        ("{month}", t.month.to_string()),
        ("{day}", t.date.d.to_string()),
        ("{year}", t.date.y.to_string()),
        (
            "{ampm}",
            if t.h24 {
                String::new()
            } else if h < 12 {
                "AM".into()
            } else {
                "PM".into()
            },
        ),
        ("{hh}", format!("{shown:02}")),
        ("{h}", shown.to_string()),
        ("{mm}", format!("{m:02}")),
        ("{ss}", format!("{s:02}")),
    ] {
        out = out.replace(k, &v);
    }
    out
}

/// The time to the nearest five minutes, as one would say it.
pub fn words(h: u32, m: u32) -> String {
    const N: [&str; 12] = ["twelve", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven"];
    let five = (m + 2) / 5;
    let next = five > 6;
    let hour = N[((h + (next || five == 12) as u32) % 12) as usize];
    match five {
        0 | 12 => format!("{hour} o'clock"),
        6 => format!("half past {hour}"),
        _ => {
            let n = if next { 12 - five } else { five };
            let what = ["five", "ten", "quarter", "twenty", "twenty-five"][(n - 1) as usize];
            format!("{what} {} {hour}", if next { "to" } else { "past" })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn when(second: u32) -> When<'static> {
        When { date: Date::new(2026, 12, 26), second, h24: false, weekday: "Saturday", month: "December" }
    }
    #[test]
    fn the_built_in_styles_are_read() {
        for (name, text) in BUILT_IN {
            let s = parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!s.shapes(&when(45_296)).is_empty(), "{name}");
        }
        assert!(parse("name = \"empty\"").is_err());
        assert!(parse("not a style at all {").is_err());
    }
    #[test]
    fn time_in_words() {
        assert_eq!(words(9, 0), "nine o'clock");
        assert_eq!(words(9, 14), "quarter past nine");
        assert_eq!(words(9, 30), "half past nine");
        assert_eq!(words(9, 40), "twenty to ten");
        assert_eq!(words(23, 58), "twelve o'clock");
    }
    #[test]
    fn text_is_filled_in_and_hands_point() {
        assert_eq!(fill("{h}:{mm} {ampm}, {weekday} {day} {month}", &when(13 * 3600 + 5 * 60)), "1:05 PM, Saturday 26 December");
        let s = parse("[[layer]]\ntype = \"hand\"\nof = \"hour\"\nx = 10\ny = 10\nlength = 5").unwrap();
        let Shape::Line { to, .. } = s.shapes(&when(3 * 3600))[0].1 else { panic!() };
        assert!((to.0 - 15.0).abs() < 0.01 && (to.1 - 10.0).abs() < 0.01);
    }
}
