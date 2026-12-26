//! Widgets from files. A file only describes what to draw, so nothing in it can run.
//! It grew out of the clock styles of Islet, which can be used as they are. See docs/WIDGETS.md.
use crate::data::{needs_of, Data, Needs};
use serde::Deserialize;
use smooth_core::clock::{self, lettering};
use smooth_core::feeds::Sky;

/// Those that come with the program: name, contents, whether it is offered among the clocks.
pub const BUILT_IN: [(&str, &str, bool); 11] = [
    ("dusk", include_str!("../../core/clocks/dusk.toml"), true),
    ("dial", include_str!("../../core/clocks/dial.toml"), true),
    ("words", include_str!("../../core/clocks/words.toml"), true),
    ("rings", include_str!("../../core/clocks/rings.toml"), true),
    ("segments", include_str!("../../core/clocks/segments.toml"), true),
    ("cutout", include_str!("../../core/clocks/cutout.toml"), true),
    ("orbit", include_str!("../gallery/orbit.toml"), false),
    ("horizon", include_str!("../gallery/horizon.toml"), false),
    ("year", include_str!("../gallery/year.toml"), false),
    ("pulse", include_str!("../gallery/pulse.toml"), false),
    ("leaf", include_str!("../gallery/leaf.toml"), false),
];
/// A widget is small; anything large is something else.
pub const MOST: u64 = 64 * 1024;

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Style {
    pub name: String,
    pub width: f32,
    pub height: f32,
    /// On a pane of glass, or right on the wallpaper.
    pub glass: bool,
    pub layer: Vec<Layer>,
}
impl Default for Style {
    fn default() -> Self {
        Style { name: String::new(), width: 400.0, height: 200.0, glass: false, layer: vec![] }
    }
}
/// One thing to draw. Fields a kind has no use for are left alone.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Layer {
    #[serde(rename = "type")]
    pub kind: String,
    pub text: String,
    /// The value of a hand, ring, bar or graph.
    pub of: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Where a line ends.
    pub x2: f32,
    pub y2: f32,
    pub r: f32,
    pub size: f32,
    pub weight: u16,
    pub align: String,
    pub length: f32,
    pub tail: f32,
    pub width: f32,
    pub count: u32,
    pub color: String,
    pub opacity: f32,
    /// How much of the empty part of a ring or bar shows.
    pub track: f32,
    /// A picture beside the file, or the name of an icon.
    pub file: String,
    pub icon: String,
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
            x2: 0.0,
            y2: 0.0,
            r: 0.0,
            size: 20.0,
            weight: 400,
            align: "center".into(),
            length: 10.0,
            tail: 0.0,
            width: 2.0,
            count: 12,
            color: "text".into(),
            opacity: 1.0,
            track: 0.0,
            file: String::new(),
            icon: String::new(),
        }
    }
}

/// What is left to do once the values are known.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// Centred on `y`; `align` says what `x` is; `w` is the room it has, 0 for any.
    Text { text: String, x: f32, y: f32, w: f32, size: f32, weight: u16, align: i8 },
    Line { from: (f32, f32), to: (f32, f32), width: f32 },
    /// A line with square ends, for lettering.
    Stroke { from: (f32, f32), to: (f32, f32), width: f32 },
    Arc { x: f32, y: f32, r: f32, width: f32, value: f32 },
    Circle { x: f32, y: f32, r: f32 },
    Rect { x: f32, y: f32, w: f32, h: f32, round: f32 },
    /// A bar filled from the left, or from below if it is higher than wide.
    Bar { x: f32, y: f32, w: f32, h: f32, value: f32 },
    Graph { x: f32, y: f32, w: f32, h: f32, width: f32 },
    Icon { glyph: char, x: f32, y: f32, size: f32 },
    Sky { sky: Sky, day: bool, x: f32, y: f32, size: f32 },
    Image { file: String, x: f32, y: f32, w: f32, h: f32, round: f32 },
}

/// A widget from its file, or why it is not one, in words for whoever wrote it.
pub fn parse(text: &str) -> Result<Style, String> {
    let mut s: Style = toml::from_str(text).map_err(|e| {
        let line = e.span().map_or(1, |r| text[..r.start.min(text.len())].matches('\n').count() + 1);
        format!("Line {line}: {}", e.message().replace("f32", "a number").replace("u16", "a whole number").replace("u32", "a whole number"))
    })?;
    if s.layer.is_empty() {
        return Err("There is nothing to draw: it has no [[layer]].".into());
    }
    // A file from elsewhere must not ask for a wall-sized picture or endless work.
    let num = |v: &mut f32, lo: f32, hi: f32| *v = if v.is_finite() { v.clamp(lo, hi) } else { lo };
    num(&mut s.width, 40.0, 1600.0);
    num(&mut s.height, 40.0, 900.0);
    cut(&mut s.name, 60);
    s.layer.truncate(100);
    for l in &mut s.layer {
        for v in [&mut l.x, &mut l.y, &mut l.x2, &mut l.y2, &mut l.length, &mut l.tail] {
            num(v, -4000.0, 4000.0);
        }
        for v in [&mut l.w, &mut l.h, &mut l.r] {
            num(v, 0.0, 4000.0);
        }
        num(&mut l.width, 0.0, 400.0);
        num(&mut l.size, 4.0, 400.0);
        num(&mut l.opacity, 0.0, 1.0);
        num(&mut l.track, 0.0, 1.0);
        l.weight = l.weight.clamp(100, 900);
        l.count = l.count.min(120);
        cut(&mut l.text, 200);
        // Pictures only from the folder of the file itself.
        if l.file.contains(['/', '\\', ':']) || l.file.starts_with('.') {
            return Err(format!("\"{}\": a picture has to lie beside the file.", l.file));
        }
    }
    Ok(s)
}
fn cut(s: &mut String, chars: usize) {
    if let Some((i, _)) = s.char_indices().nth(chars) {
        s.truncate(i);
    }
}

fn icon(name: &str) -> Option<char> {
    use lh_kit::icons::*;
    Some(match name {
        "clock" => CLOCK,
        "calendar" => CALENDAR,
        "battery" => BATTERY,
        "sun" => SUN,
        "note" => NOTE,
        "music" => MUSIC,
        "wifi" => WIFI,
        "globe" => GLOBE,
        "pc" => PC,
        "power" => POWER,
        "bulb" => LIGHTBULB,
        "folder" => FOLDER,
        "picture" => PICTURE,
        "pin" => PIN,
        _ => return None,
    })
}

impl Style {
    pub fn needs(&self) -> Needs {
        let mut n = Needs::default();
        for l in &self.layer {
            match l.kind.as_str() {
                "hand" | "ring" | "bar" => n |= needs_of(&l.of),
                "graph" => n.load = true,
                "weather" => n.weather = true,
                "text" | "segments" | "cut" => {
                    for p in l.text.split('{').skip(1) {
                        if let Some((name, _)) = p.split_once('}') {
                            n |= needs_of(name);
                        }
                    }
                }
                _ => {}
            }
        }
        n
    }
    /// What to draw now, each with its layer.
    pub fn shapes<'s>(&'s self, d: &Data) -> Vec<(&'s Layer, Shape)> {
        let mut out = vec![];
        let at = |x: f32, y: f32, turn: f32, len: f32| {
            let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
            (x + len * sin, y - len * cos)
        };
        for l in &self.layer {
            let value = d.level(&l.of).unwrap_or(0.0).clamp(0.0, 1.0);
            let (x, y) = (l.x, l.y);
            let shape = match l.kind.as_str() {
                "text" => {
                    let align = match l.align.as_str() {
                        "left" => -1,
                        "right" => 1,
                        _ => 0,
                    };
                    Shape::Text { text: d.fill(&l.text), x, y, w: l.w, size: l.size, weight: l.weight, align }
                }
                "hand" => Shape::Line { from: at(x, y, value, -l.tail), to: at(x, y, value, l.length), width: l.width },
                "line" => Shape::Line { from: (x, y), to: (l.x2, l.y2), width: l.width },
                "ring" => Shape::Arc { x, y, r: l.r, width: l.width, value },
                "bar" => Shape::Bar { x, y, w: l.w, h: l.h, value },
                "graph" => Shape::Graph { x, y, w: l.w, h: l.h, width: l.width },
                "ticks" => {
                    for i in 0..l.count {
                        let v = i as f32 / l.count.max(1) as f32;
                        out.push((l, Shape::Line { from: at(x, y, v, l.r - l.length), to: at(x, y, v, l.r), width: l.width }));
                    }
                    continue;
                }
                "segments" | "cut" => {
                    let c = clock::Layer { kind: l.kind.clone(), x, y, r: l.r, size: l.size, width: l.width, ..Default::default() };
                    for s in lettering(&c, &d.fill(&l.text)) {
                        out.push((
                            l,
                            match s {
                                clock::Shape::Stroke { from, to, width } => Shape::Stroke { from, to, width },
                                clock::Shape::Circle { x, y, r } => Shape::Circle { x, y, r },
                                clock::Shape::Text { text, x, y, size, weight, align } => Shape::Text { text, x, y, w: 0.0, size, weight, align },
                                _ => continue,
                            },
                        ));
                    }
                    continue;
                }
                "circle" => Shape::Circle { x, y, r: l.r },
                "rect" => Shape::Rect { x, y, w: l.w, h: l.h, round: l.r },
                "icon" => match icon(&l.icon) {
                    Some(glyph) => Shape::Icon { glyph, x, y, size: l.size },
                    None => continue,
                },
                "weather" => match d.weather() {
                    Some(w) => Shape::Sky { sky: w.sky, day: w.day, x, y, size: l.size },
                    None => continue,
                },
                "image" if !l.file.is_empty() => Shape::Image { file: l.file.clone(), x, y, w: l.w, h: l.h, round: l.r },
                // A newer kind than this version knows.
                _ => continue,
            };
            out.push((l, shape));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::tests::data;
    #[test]
    fn the_built_in_ones_are_read() {
        for (key, text, _) in BUILT_IN {
            let s = parse(text).unwrap_or_else(|e| panic!("{key}: {e}"));
            assert!(!s.name.is_empty() && !s.shapes(&data()).is_empty(), "{key}");
            for (l, x) in s.shapes(&data()) {
                if let Shape::Text { text, .. } = x {
                    assert!(!text.contains('{'), "{key}: {}", l.text);
                }
            }
        }
    }
    #[test]
    fn the_example_in_the_document_works() {
        let doc = include_str!("../../../docs/WIDGETS.md");
        let ex = doc.split("```toml").nth(1).unwrap().split("```").next().unwrap();
        assert!(parse(ex).unwrap().shapes(&data()).len() > 3);
    }
    #[test]
    fn broken_files_say_why() {
        assert!(parse("name = \"empty\"").unwrap_err().contains("nothing to draw"));
        assert!(parse("name = \"x\"\nnot a widget {").unwrap_err().starts_with("Line 2"));
        assert!(parse("name = \"ż\"\nwidth = \"wide\"").unwrap_err().starts_with("Line 2"));
        assert!(parse("[[layer]]\ntype=\"image\"\nfile=\"..\\\\secret.png\"").is_err());
    }
    #[test]
    fn nothing_grows_without_bounds() {
        let mut t = String::from("width = 1e9\nheight = nan\n");
        for _ in 0..500 {
            t += "[[layer]]\ntype = \"ticks\"\ncount = 4000000\nsize = inf\nx = nan\n";
        }
        let s = parse(&t).unwrap();
        assert_eq!((s.width, s.height, s.layer.len()), (1600.0, 40.0, 100));
        assert!(s.shapes(&data()).len() <= 12_000);
    }
    #[test]
    fn it_hears_only_what_it_shows() {
        let n = |t: &str| parse(t).unwrap().needs();
        assert_eq!(n("[[layer]]\ntype='text'\ntext='{h}:{mm}'"), Needs { minutes: true, ..Default::default() });
        assert_eq!(n("[[layer]]\ntype='ring'\nof='cpu'"), Needs { load: true, ..Default::default() });
        assert_eq!(n("[[layer]]\ntype='hand'\nof='second'"), Needs { seconds: true, ..Default::default() });
        assert_eq!(n("[[layer]]\ntype='circle'\nof='second'"), Needs::default());
    }
}
