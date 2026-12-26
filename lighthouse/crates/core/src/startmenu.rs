//! What the list of all apps in Start leaves out, and the order it shows the rest in.
use std::collections::BTreeMap;

/// A local path with a drive letter. Nothing else can be said to be missing.
fn local(p: &str) -> bool {
    p.get(1..3) == Some(":\\")
}
fn ends(p: &str, any: &[&str]) -> bool {
    let p = p.to_lowercase();
    any.iter().any(|e| p.ends_with(e))
}

/// Uninstallers, manuals and links to websites, told by what the shortcut is called.
pub fn clutter_name(name: &str) -> bool {
    let n = name.to_lowercase();
    // "Revo Uninstaller" is a program; "Uninstall Revo" is not.
    n == "uninstall"
        || ["uninstall ", "odinstaluj ", "deinstall "].iter().any(|s| n.starts_with(s))
        || [" uninstall", " help", " documentation", " website", " web site", " on the web", " release notes"].iter().any(|s| n.ends_with(s))
        || n.split(|c: char| !c.is_alphanumeric()).any(|w| w == "readme")
        || n.starts_with("read me")
        || n == "release notes"
}
/// The same, told by what the shortcut starts.
pub fn clutter_target(target: &str, args: &str) -> bool {
    let t = target.to_lowercase();
    let file = t.rsplit('\\').next().unwrap_or_default();
    let stem = file.strip_suffix(".exe").unwrap_or_default();
    let inno = stem.strip_prefix("unins").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    inno || stem == "uninstall"
        || stem == "uninst"
        || (file == "msiexec.exe" && args.to_lowercase().trim_start().starts_with("/x"))
        || t.starts_with("http")
        || ends(&t, &[".url", ".chm", ".txt", ".pdf", ".html", ".htm", ".rtf"])
}

/// The programs and scripts named in the arguments of a shortcut.
fn named(args: &str) -> impl Iterator<Item = &str> {
    args.split('"').enumerate().flat_map(|(i, s)| if i % 2 == 1 { vec![s] } else { s.split_whitespace().collect() }).filter(|s| local(s) && ends(s, &[".exe", ".bat", ".cmd"]))
}
/// Whether a shortcut leads nowhere. `exists` must say yes where it cannot know.
pub fn dead(target: &str, args: &str, icon: &str, exists: impl Fn(&str) -> bool) -> bool {
    if local(target) && !exists(target) {
        return true;
    }
    // A script, or a command prompt that runs one, is only as good as what it was made for. A program
    // that is there works without its icon, so this is asked of scripts alone.
    let script = ends(target, &[".bat", ".cmd", "\\cmd.exe"]);
    script && ((local(icon) && !exists(icon)) || named(args).any(|p| !exists(p)))
}

/// The heading a name goes under.
pub fn letter(name: &str) -> char {
    match name.trim_start().chars().next().map(crate::search::fold) {
        Some(c) if c.is_alphabetic() => c.to_uppercase().next().unwrap_or(c),
        _ => '#',
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    App(usize),
    /// A folder of the Start menu and what is in it.
    Folder(String, Vec<usize>),
}
/// Names and folders of all apps, in the order they are sorted in, to what the list shows under
/// each letter. A folder of one is no folder.
pub fn sections(apps: &[(&str, &str)]) -> Vec<(char, Vec<Node>)> {
    let mut folders: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, a) in apps.iter().enumerate().filter(|a| !a.1 .1.is_empty()) {
        folders.entry(a.1).or_default().push(i);
    }
    let mut all: Vec<(&str, Node)> = apps.iter().enumerate().filter(|(_, a)| folders.get(a.1).is_none_or(|f| f.len() < 2)).map(|(i, a)| (a.0, Node::App(i))).collect();
    all.extend(folders.into_iter().filter(|f| f.1.len() > 1).map(|(name, inside)| (name, Node::Folder(name.into(), inside))));
    all.sort_by_cached_key(|a| a.0.chars().flat_map(|c| crate::search::fold(c).to_lowercase()).collect::<String>());
    let mut out: BTreeMap<char, Vec<Node>> = BTreeMap::new();
    for (name, node) in all {
        out.entry(letter(name)).or_default().push(node);
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uninstallers_and_manuals_are_clutter_and_programs_are_not() {
        for n in ["Uninstall Foo", "Foo Uninstall", "Foo Help", "Foo ReadMe", "Read Me First", "Foo Website"] {
            assert!(clutter_name(n), "{n}");
        }
        for n in ["Revo Uninstaller", "HelpNDoc", "Website Builder", "Thread Meter"] {
            assert!(!clutter_name(n), "{n}");
        }
        assert!(clutter_target(r"C:\A\unins000.exe", ""));
        assert!(clutter_target(r"C:\W\msiexec.exe", "/X{1}"));
        assert!(!clutter_target(r"C:\A\uninstaller.exe", ""));
        assert!(!clutter_target(r"C:\A\unison.exe", ""));
    }
    #[test]
    fn a_script_needs_what_it_names_and_a_program_only_itself() {
        let there = |p: &str| !p.contains("gone");
        assert!(dead(r"C:\gone\a.exe", "", "", there));
        assert!(dead(r"C:\X\run.bat", r#""C:\X\gone\tool.exe" -x"#, "", there));
        assert!(dead(r"C:\X\run.bat", "-gui", r"C:\gone\ide.exe", there));
        assert!(dead(r"C:\Windows\System32\cmd.exe", r#"/k "C:\gone\env.bat""#, "", there));
        assert!(!dead(r"C:\X\run.bat", r"-o C:\gone\out.log", r"C:\X\ide.ico", there));
        assert!(!dead(r"C:\X\a.exe", "", r"C:\gone\a.ico", there));
        assert!(!dead("", "", "", there));
    }
    #[test]
    fn letters_and_folders() {
        let v = sections(&[("7-Zip", ""), ("Łącze", ""), ("Make", "Tools"), ("Ninja", "Tools"), ("Solo", "Zed")]);
        assert_eq!(v.iter().map(|s| s.0).collect::<String>(), "#LST");
        assert_eq!(v[2].1, [Node::App(4)]);
        assert_eq!(v[3].1, [Node::Folder("Tools".into(), vec![2, 3])]);
    }
}
