//! This copy's name in the interface. The texts say "rustyfiles", the name of the project Cove is made from; they are renamed when
//! they are read, here and in build.rs, instead of in the thousands of places they are written.

pub const NAME: &str = "Cove";
const ORIGINAL: &str = "rustyfiles";

/// Whether the text may hold the original's name.
#[allow(dead_code)]
pub fn named(s: &str) -> bool {
    s.as_bytes().windows(ORIGINAL.len()).any(|w| w.eq_ignore_ascii_case(ORIGINAL.as_bytes()))
}

/// `s` with the original's name replaced; `None` when nothing changes. The name stays where it is part of a file name, a path, an
/// address or a variable (rustyfiles.exe, github.com/gelenmedya/rustyfiles, RUSTYFILES_DESKTOP_DIR): those are still called that.
pub fn renamed(s: &str) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    let (mut out, mut from) = (String::new(), 0);
    for (i, _) in lower.match_indices(ORIGINAL) {
        let end = i + ORIGINAL.len();
        let before = s[..i].chars().next_back();
        let mut after = s[end..].chars();
        let (a, b) = (after.next(), after.next());
        let part = before.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '\\' | '_' | '-' | '.' | '@' | '%'))
            || a.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '\\' | '_'))
            || matches!((a, b), (Some('.' | '-'), Some(c)) if c.is_ascii_alphanumeric());
        // ("rustyfiles --state": a command to type)
        if !part && !s[end..].starts_with(" --") {
            out.push_str(&s[from..i]);
            out.push_str(NAME);
            from = end;
            // ("rustyfiles' desktop": the new name does not end in s)
            if s[end..].starts_with("' ") {
                out.push_str("'s");
                from += 1;
            }
        }
    }
    (from > 0).then(|| out + &s[from..])
}

#[cfg(test)]
mod tests {
    use super::renamed;

    #[test]
    fn only_the_name_is_replaced() {
        assert_eq!(renamed("Restart rustyfiles.").as_deref(), Some("Restart Cove."));
        assert_eq!(renamed("RustyFiles'ın teması, rustyfiles").as_deref(), Some("Cove'ın teması, Cove"));
        assert_eq!(renamed("From now on rustyfiles' dock opens").as_deref(), Some("From now on Cove's dock opens"));
        for s in ["C:\\x\\rustyfiles.exe", "rustyfiles.com", "gelenmedya/rustyfiles", "RUSTYFILES_DESKTOP_DIR", "rustyfiles-elevated.exe", "rustyfiles --state", "Files"] {
            assert_eq!(renamed(s), None, "{s}");
        }
    }
}
