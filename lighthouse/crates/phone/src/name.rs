//! Names of files that come from someone else.
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

/// The longest name kept, in UTF-16 units, with room for ` (99)` and folders before it.
const LONGEST: usize = 180;

/// Characters that turn the direction of text or cannot be seen: they can make `exe` look like `jpg`.
fn hidden(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// Make any text a plain file name that Windows can store: no folders, no streams, no device names.
pub fn clean(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let s: String = last.chars().filter(|c| !hidden(*c)).map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    let s = s.trim_start().trim_end_matches(['.', ' ']);
    if s.is_empty() {
        return "file".into();
    }
    let s = shorten(s);
    if reserved(&s) {
        format!("_{s}")
    } else {
        s
    }
}
fn reserved(s: &str) -> bool {
    let base = s.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    if matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$") {
        return true;
    }
    let rest = base.strip_prefix("COM").or(base.strip_prefix("LPT"));
    rest.is_some_and(|r| r.chars().count() == 1 && r.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c)))
}
/// Cut a name in the middle: the ending says what it is.
fn shorten(s: &str) -> String {
    let len = |s: &str| s.encode_utf16().count();
    if len(s) <= LONGEST {
        return s.into();
    }
    let (stem, ext) = split(s);
    let ext = if len(ext) > 20 { "" } else { ext };
    let mut out = String::new();
    let mut n = len(ext);
    for c in stem.chars() {
        n += c.len_utf16();
        if n > LONGEST {
            break;
        }
        out.push(c);
    }
    format!("{}{ext}", out.trim_end_matches(['.', ' ']))
}
/// `a.tar.gz` → `a.tar`, `.gz`.
fn split(s: &str) -> (&str, &str) {
    match s.rfind('.') {
        Some(i) if i > 0 => s.split_at(i),
        _ => (s, ""),
    }
}

/// Take a name in `dir` that is free: ` (2)`, ` (3)`… is added when it is not. The file is made, empty, so that nobody else gets it.
pub fn reserve(dir: &Path, name: &str) -> io::Result<PathBuf> {
    let (stem, ext) = split(name);
    for n in 1..10_000 {
        let p = dir.join(if n == 1 { name.to_string() } else { format!("{stem} ({n}){ext}") });
        match OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(_) => return Ok(p),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            // A folder of that name is "access denied" on Windows.
            Err(_) if p.exists() => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free name"))
}
/// A new file next to the final ones, for what is not complete yet.
pub fn partial(dir: &Path, mark: &str) -> io::Result<(PathBuf, File)> {
    let p = dir.join(format!("{mark}.lighthouse-part"));
    let f = OpenOptions::new().write(true).create_new(true).open(&p)?;
    Ok((p, f))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_cannot_leave_the_folder() {
        for (a, b) in [
            ("../../etc/passwd", "passwd"),
            (r"..\..\Windows\win.ini", "win.ini"),
            (r"C:\x\a.txt", "a.txt"),
            ("C:a.txt", "C_a.txt"),
            ("a.txt:evil.exe", "a.txt_evil.exe"),
            ("a.txt::$DATA", "a.txt__$DATA"),
            ("..", "file"),
            ("", "file"),
            ("a/", "file"),
            ("   ", "file"),
            ("trail. . ", "trail"),
            ("a\0b\n.txt", "a_b_.txt"),
            ("CON", "_CON"),
            ("nul.txt", "_nul.txt"),
            ("NUL .txt", "_NUL .txt"),
            ("com1.log", "_com1.log"),
            ("LPT².x", "_LPT².x"),
            ("conin$", "_conin$"),
            ("COMPUTER.txt", "COMPUTER.txt"),
            ("photo\u{202e}gpj.exe", "photogpj.exe"),
            (".profile", ".profile"),
            ("Urlaub in Köln 日本.jpg", "Urlaub in Köln 日本.jpg"),
        ] {
            assert_eq!(clean(a), b, "{a:?}");
        }
    }
    #[test]
    fn long_names_keep_their_ending() {
        let s = clean(&format!("{}.jpeg", "ä".repeat(400)));
        assert!(s.ends_with(".jpeg") && s.encode_utf16().count() <= LONGEST);
        assert!(clean(&"😀".repeat(300)).encode_utf16().count() <= LONGEST);
    }
    #[test]
    fn a_taken_name_gets_a_number() {
        let d = std::env::temp_dir().join(format!("lh-name-{}", std::process::id()));
        std::fs::create_dir_all(d.join("dir")).unwrap();
        let n = |s: &str| reserve(&d, s).unwrap().file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!([n("a.txt"), n("a.txt"), n("a.txt"), n("b"), n("b"), n("dir")], ["a.txt", "a (2).txt", "a (3).txt", "b", "b (2)", "dir (2)"]);
        std::fs::remove_dir_all(d).unwrap();
    }
}
