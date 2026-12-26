//! Sums and conversions typed into the field: `12 km in miles`, `72 f`, `100 + 10%`.
use smooth_core::calc;

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// What was understood.
    pub asked: String,
    pub answer: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Of {
    Length,
    Weight,
    Heat,
    Data,
    Time,
    Speed,
    Volume,
}
struct Unit {
    of: Of,
    /// How many of the base unit it is; for temperatures the number of the scale.
    size: f64,
    show: &'static str,
    names: &'static [&'static str],
    /// What it becomes when nothing was said.
    into: &'static str,
}
const fn u(of: Of, size: f64, show: &'static str, names: &'static [&'static str], into: &'static str) -> Unit {
    Unit { of, size, show, names, into }
}
const UNITS: &[Unit] = &[
    u(Of::Length, 0.001, "mm", &["mm", "millimeter", "millimeters", "millimetre", "millimetres"], "in"),
    u(Of::Length, 0.01, "cm", &["cm", "centimeter", "centimeters", "centimetre", "centimetres"], "in"),
    u(Of::Length, 1.0, "m", &["m", "meter", "meters", "metre", "metres"], "ft"),
    u(Of::Length, 1000.0, "km", &["km", "kilometer", "kilometers", "kilometre", "kilometres", "kms"], "mi"),
    u(Of::Length, 0.0254, "in", &["in", "inch", "inches", "\""], "cm"),
    u(Of::Length, 0.3048, "ft", &["ft", "foot", "feet", "'"], "m"),
    u(Of::Length, 0.9144, "yd", &["yd", "yard", "yards"], "m"),
    u(Of::Length, 1609.344, "miles", &["mi", "mile", "miles"], "km"),
    u(Of::Length, 1852.0, "nautical miles", &["nmi"], "km"),
    u(Of::Weight, 1e-6, "mg", &["mg", "milligram", "milligrams"], "g"),
    u(Of::Weight, 0.001, "g", &["g", "gram", "grams"], "oz"),
    u(Of::Weight, 1.0, "kg", &["kg", "kilo", "kilos", "kilogram", "kilograms", "kgs"], "lb"),
    u(Of::Weight, 1000.0, "t", &["t", "ton", "tons", "tonne", "tonnes"], "lb"),
    u(Of::Weight, 0.028349523125, "oz", &["oz", "ounce", "ounces"], "g"),
    u(Of::Weight, 0.45359237, "lb", &["lb", "lbs", "pound", "pounds"], "kg"),
    u(Of::Weight, 6.35029318, "stone", &["st", "stone", "stones"], "kg"),
    u(Of::Heat, 0.0, "°C", &["c", "°c", "celsius"], "f"),
    u(Of::Heat, 1.0, "°F", &["f", "°f", "fahrenheit"], "c"),
    u(Of::Heat, 2.0, "K", &["k", "kelvin"], "c"),
    u(Of::Data, 0.125, "bits", &["bit", "bits"], ""),
    u(Of::Data, 1.0, "bytes", &["b", "byte", "bytes"], ""),
    u(Of::Data, 1e3, "KB", &["kb", "kilobyte", "kilobytes"], ""),
    u(Of::Data, 1e6, "MB", &["mb", "megabyte", "megabytes"], ""),
    u(Of::Data, 1e9, "GB", &["gb", "gigabyte", "gigabytes"], ""),
    u(Of::Data, 1e12, "TB", &["tb", "terabyte", "terabytes"], ""),
    u(Of::Data, 1024.0, "KiB", &["kib"], ""),
    u(Of::Data, 1048576.0, "MiB", &["mib"], ""),
    u(Of::Data, 1073741824.0, "GiB", &["gib"], ""),
    u(Of::Data, 1099511627776.0, "TiB", &["tib"], ""),
    u(Of::Data, 125e3, "megabits", &["mbit", "megabit", "megabits"], ""),
    u(Of::Data, 125e6, "gigabits", &["gbit", "gigabit", "gigabits"], ""),
    u(Of::Time, 0.001, "ms", &["ms", "millisecond", "milliseconds"], ""),
    u(Of::Time, 1.0, "seconds", &["s", "sec", "secs", "second", "seconds"], ""),
    u(Of::Time, 60.0, "minutes", &["min", "mins", "minute", "minutes"], ""),
    u(Of::Time, 3600.0, "hours", &["h", "hr", "hrs", "hour", "hours"], ""),
    u(Of::Time, 86400.0, "days", &["d", "day", "days"], ""),
    u(Of::Time, 604800.0, "weeks", &["w", "week", "weeks"], ""),
    u(Of::Time, 31557600.0, "years", &["y", "yr", "year", "years"], ""),
    u(Of::Speed, 1.0, "m/s", &["m/s", "mps"], "km/h"),
    u(Of::Speed, 1.0 / 3.6, "km/h", &["km/h", "kmh", "kph"], "mph"),
    u(Of::Speed, 0.44704, "mph", &["mph", "mi/h"], "km/h"),
    u(Of::Speed, 0.514444444, "knots", &["knot", "knots", "kn"], "km/h"),
    u(Of::Volume, 0.001, "ml", &["ml", "millilitre", "milliliter", "millilitres", "milliliters"], "cup"),
    u(Of::Volume, 1.0, "l", &["l", "litre", "litres", "liter", "liters"], "gal"),
    u(Of::Volume, 3.785411784, "gallons", &["gal", "gallon", "gallons"], "l"),
    u(Of::Volume, 0.473176473, "pints", &["pint", "pints"], "l"),
    u(Of::Volume, 0.2365882365, "cups", &["cup", "cups"], "ml"),
];

fn unit(s: &str) -> Option<&'static Unit> {
    let s = s.trim();
    UNITS.iter().find(|u| u.names.contains(&s))
}
fn number(s: &str) -> Option<f64> {
    let t = s.trim().replace(',', ".");
    t.parse().ok().filter(|_| t.chars().any(|c| c.is_ascii_digit())).or_else(|| calc::eval(s))
}
/// A number with the unit behind it: `5 kg`, `(2+3)m`.
fn amount(s: &str) -> Option<(f64, &'static Unit)> {
    let s = s.trim();
    let cut = s.rfind(|c: char| c.is_ascii_digit() || c == ')' || c == ' ').map(|i| i + 1)?;
    // `5 m/s` is cut at the space, `5km/h` after the digit.
    Some((number(&s[..cut])?, unit(&s[cut..])?))
}
fn convert(v: f64, a: &Unit, b: &Unit) -> f64 {
    if a.of != Of::Heat {
        return v * a.size / b.size;
    }
    let c = match a.size as u8 {
        0 => v,
        1 => (v - 32.0) / 1.8,
        _ => v - 273.15,
    };
    match b.size as u8 {
        0 => c,
        1 => c * 1.8 + 32.0,
        _ => c + 273.15,
    }
}
/// As many places as say something, thousands apart.
pub fn pretty(v: f64) -> String {
    let places = match v.abs() {
        x if x >= 1000.0 => 2,
        x if x >= 1.0 || x == 0.0 => 4,
        x => (3 - x.log10().floor() as i32).clamp(4, 10) as usize,
    };
    let k = 10f64.powi(places as i32);
    let s = if v.abs() < 1e12 { calc::show((v * k).round() / k) } else { calc::show(v) };
    apart(&s)
}
/// `1234567.5` as `1 234 567.5`, with spaces that do not break.
fn apart(s: &str) -> String {
    let (sign, rest) = s.strip_prefix('-').map_or(("", s), |r| ("-", r));
    let (whole, part) = rest.split_once('.').map_or((rest, None), |(a, b)| (a, Some(b)));
    let mut out = String::from(sign);
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && whole.len() > 4 && (whole.len() - i) % 3 == 0 {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    part.inspect(|p| out = format!("{out}.{p}"));
    out
}
/// The answer the way another program wants it.
pub fn plain(s: &str) -> String {
    s.replace('\u{a0}', "")
}

fn conversion(q: &str) -> Option<Answer> {
    let out = |v: f64, a: &Unit, b: &Unit| Some(Answer { asked: format!("{} {}", pretty(v), a.show), answer: format!("{} {}", pretty(convert(v, a, b)), b.show) });
    for by in [" in ", " to ", " as ", " into ", "=", " na "] {
        // The last one: `5 in in cm`.
        if let Some((l, r)) = q.rsplit_once(by) {
            if let (Some((v, a)), Some(b)) = (amount(l), unit(r.trim_start_matches('?'))) {
                return (a.of == b.of).then(|| out(v, a, b)).flatten();
            }
        }
    }
    let (v, a) = amount(q)?;
    let b = unit(a.into)?;
    out(v, a, b)
}
fn percent(q: &str) -> Option<Answer> {
    // `20 as % of 80`
    for by in [" as % of ", " is what % of ", " in % of "] {
        if let Some((a, b)) = q.split_once(by) {
            let v = number(a)? / number(b)? * 100.0;
            return v.is_finite().then(|| Answer { asked: q.trim().into(), answer: format!("{}%", pretty(v)) });
        }
    }
    // `100 + 10%` is a tenth more, as on a pocket calculator.
    let body = q.trim().strip_suffix('%')?;
    let i = body.rfind(['+', '-']).filter(|i| *i > 0)?;
    let part: f64 = body[i + 1..].trim().replace(',', ".").parse().ok()?;
    let base = number(&body[..i])?;
    let v = base * (1.0 + if body.as_bytes()[i] == b'-' { -part } else { part } / 100.0);
    Some(Answer { asked: q.trim().into(), answer: pretty(v) })
}
fn date_like(q: &str) -> bool {
    let p: Vec<&str> = q.trim().split(['-', '/', '.']).collect();
    p.len() >= 2 && p.len() <= 3 && p.iter().all(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit())) && (p[0].len() == 4 || p.len() == 3)
}

/// The answer, if this is something to work out.
pub fn answer(q: &str) -> Option<Answer> {
    if q.len() > 200 || !q.chars().any(|c| c.is_ascii_digit()) && !q.contains("pi") || date_like(q) {
        return None;
    }
    let low = q.trim().to_lowercase();
    percent(&low).or_else(|| conversion(&low)).or_else(|| {
        // `7 x 8`
        let c: Vec<char> = low.chars().collect();
        let near = |i: usize, back: bool| if back { c[..i].iter().rev().find(|c| !c.is_whitespace()) } else { c[i + 1..].iter().find(|c| !c.is_whitespace()) }.is_some_and(|c| c.is_ascii_digit() || "()".contains(*c));
        let times: String = c.iter().enumerate().map(|(i, x)| if *x == 'x' && near(i, true) && near(i, false) && !low.starts_with("0x") { '*' } else { *x }).collect();
        let v = calc::eval(&times)?;
        Some(Answer { asked: q.trim().trim_end_matches('=').trim().into(), answer: if v.abs() < 1e15 && v == v.trunc() { apart(&calc::show(v)) } else { pretty_sum(v) } })
    })
}
fn pretty_sum(v: f64) -> String {
    if v != 0.0 && (v.abs() >= 1e15 || v.abs() < 1e-7) {
        return format!("{v:.6e}");
    }
    apart(&calc::show(v))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn a(q: &str) -> Option<String> {
        answer(q).map(|a| plain(&a.answer))
    }
    #[test]
    fn converts() {
        for (q, w) in [
            ("12 km in miles", "7.4565 miles"),
            ("5 in in cm", "12.7 cm"),
            ("5in to cm", "12.7 cm"),
            ("72 f", "22.2222 °C"),
            ("100 C to F", "212 °F"),
            ("0 k in c", "-273.15 °C"),
            ("80kg", "176.3698 lb"),
            ("1 gb in mb", "1000 MB"),
            ("1 GiB in MB", "1073.74 MB"),
            ("90 min in h", "1.5 hours"),
            ("100 km/h", "62.1371 mph"),
            ("2*3 ft in m", "1.8288 m"),
            ("1,5 kg to g", "1500 g"),
            ("3 mm in m", "0.003 m"),
        ] {
            assert_eq!(a(q).as_deref(), Some(w), "{q}");
        }
        for q in ["5 kg in miles", "5 min", "mp3", "7zip", "3d", "windows 11", "24 hours of le mans", "2024-05-10", "1.2.2024", "x64", "0x10"] {
            assert_eq!(a(q), None, "{q}");
        }
    }
    #[test]
    fn sums_and_percent() {
        for (q, w) in [("100 + 10%", "110"), ("80 - 25%", "60"), ("15% of 80", "12"), ("20 as % of 80", "25%"), ("7 x 8", "56"), ("1/3", "0.3333333333"), ("2^40", "1099511627776"), ("(2+3)*4 =", "20")] {
            assert_eq!(a(q).as_deref(), Some(w), "{q}");
        }
        assert_eq!(answer("1000*1000").unwrap().answer, "1\u{a0}000\u{a0}000");
    }
}
