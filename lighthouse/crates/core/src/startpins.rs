//! What is pinned in the Start menu of Windows, as `Export-StartLayout` writes it down.
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub enum Pin {
    App(String),
    Link(Link),
}
/// A shortcut, with what the file says about itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    pub path: String,
    /// The app id, if the shortcut has one of its own.
    pub id: String,
    pub target: String,
}

/// The pins in their order. `var` knows the variables of the environment. What is not an app is left out.
pub fn read(json: &str, var: impl Fn(&str) -> Option<String>) -> Vec<Pin> {
    let v: Value = serde_json::from_str(json.trim_start_matches('\u{feff}')).unwrap_or_default();
    let text = |p: &Value, k: &str| p.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
    let pin = |p: &Value| {
        let id = text(p, "packagedAppId").or_else(|| text(p, "desktopAppId"));
        id.map(Pin::App).or_else(|| Some(Pin::Link(Link { path: expand(&text(p, "desktopAppLink")?, &var), ..Default::default() })))
    };
    v.get("pinnedList").and_then(Value::as_array).into_iter().flatten().filter_map(pin).collect()
}
/// `%APPDATA%\x` → `C:\…\x`. An unknown variable stays as it is.
fn expand(s: &str, var: impl Fn(&str) -> Option<String>) -> String {
    let mut parts = s.splitn(3, '%');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(""), Some(name), Some(rest)) => var(name).map_or(s.into(), |v| v + rest),
        _ => s.into(),
    }
}

/// The app ids of these pins. `apps` are `(id, name, target)`.
pub fn ids(pins: &[Pin], apps: &[(&str, &str, &str)]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for p in pins {
        let id = match p {
            Pin::App(id) => id.clone(),
            Pin::Link(l) => app_of(l, apps),
        };
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}
/// Several apps can have the same name or start the same program, so the surest sign goes first.
/// A shortcut that fits none stands for itself: it can be started and has an icon.
fn app_of(l: &Link, apps: &[(&str, &str, &str)]) -> String {
    let file = l.path.rsplit('\\').next().unwrap_or("");
    let name = file.rsplit_once('.').map_or(file, |f| f.0);
    let same = |t: &str| !t.is_empty() && t.eq_ignore_ascii_case(&l.target);
    let by_id = || apps.iter().find(|a| !l.id.is_empty() && a.0 == l.id);
    let by_both = || apps.iter().find(|a| a.1 == name && same(a.2));
    let by_name = || apps.iter().find(|a| a.1 == name);
    let by_target = || apps.iter().find(|a| same(a.2));
    by_id().or_else(by_both).or_else(by_name).or_else(by_target).map_or(l.path.clone(), |a| a.0.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn var(n: &str) -> Option<String> {
        (n == "APPDATA").then(|| r"C:\Me".into())
    }
    #[test]
    fn what_windows_writes() {
        let json = "\u{feff}{\"pinnedList\":[{\"packagedAppId\":\"Calc!App\"},{\"desktopAppLink\":\"%APPDATA%\\\\Start\\\\Edit.lnk\"},{\"desktopAppId\":\"MSEdge\"},{\"secondaryTile\":{}},{\"desktopAppLink\":\"%WHO%\\\\x.lnk\"}]}";
        let link = |p: &str| Pin::Link(Link { path: p.into(), ..Default::default() });
        assert_eq!(read(json, var), [Pin::App("Calc!App".into()), link(r"C:\Me\Start\Edit.lnk"), Pin::App("MSEdge".into()), link(r"%WHO%\x.lnk")]);
        for bad in ["", "[]", "{", r#"{"pinnedList":3}"#, r#"{"pinnedList":[1,null,"x"]}"#] {
            assert!(read(bad, var).is_empty(), "{bad}");
        }
    }
    #[test]
    fn shortcuts_find_their_apps() {
        let apps = [("a.one", "Twin", r"C:\1\twin.exe"), ("a.two", "Twin", r"D:\2\twin.exe"), ("a.see", "See", ""), ("a.old", "Old name", r"C:\o.exe")];
        let id = |name: &str, id: &str, target: &str| ids(&[Pin::Link(Link { path: format!(r"C:\S\{name}.lnk"), id: id.into(), target: target.into() })], &apps).remove(0);
        assert_eq!(id("Twin", "a.two", ""), "a.two");
        assert_eq!(id("Twin", "", r"d:\2\TWIN.exe"), "a.two");
        assert_eq!(id("See", "", r"C:\see.exe"), "a.see");
        assert_eq!(id("New name", "", r"C:\o.exe"), "a.old");
        assert_eq!(id("Nobody v1.0", "", ""), r"C:\S\Nobody v1.0.lnk");
        let twice = [Pin::App("a.see".into()), Pin::Link(Link { path: r"C:\See.lnk".into(), ..Default::default() })];
        assert_eq!(ids(&twice, &apps), ["a.see"]);
    }
}
