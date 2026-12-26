//! Remembers the wallpaper Windows had before a still of ours took its place.
//!
//! The rule that matters: our own still is never taken for the original, whatever crashed in between.
use serde::{Deserialize, Serialize};

/// The wallpaper as Windows describes it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desktop {
    /// The same picture on every screen, or empty for a plain colour or when `screens` differ.
    pub picture: String,
    /// `DESKTOP_WALLPAPER_POSITION`.
    pub position: i32,
    /// `0x00bbggrr`.
    pub colour: u32,
    /// The folder or the pictures of a slide show.
    pub slides: Vec<String>,
    pub screens: Vec<Screen>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Screen {
    pub id: String,
    pub picture: String,
}

/// What is kept in `walls-original.toml`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The wallpaper to go back to. None while Windows has its own.
    pub original: Option<Desktop>,
    /// The still that Windows was seen to show.
    pub still: String,
}

/// Is `path` in `folder`? Case and the kind of slash do not matter.
pub fn inside(path: &str, folder: &str) -> bool {
    let n = |s: &str| s.replace('/', "\\").trim_start_matches(r"\\?\").trim_end_matches('\\').to_lowercase();
    let (p, f) = (n(path), n(folder));
    !f.is_empty() && p.strip_prefix(&f).is_some_and(|r| r.starts_with('\\'))
}

impl Desktop {
    /// Any of its pictures is one of ours.
    pub fn is_ours(&self, folder: &str) -> bool {
        inside(&self.picture, folder) || self.screens.iter().any(|s| inside(&s.picture, folder))
    }
    /// Without anything of ours in it.
    fn cleaned(&self, folder: &str) -> Desktop {
        let mut d = self.clone();
        if inside(&d.picture, folder) {
            d.picture.clear();
        }
        d.screens.retain(|s| !inside(&s.picture, folder));
        d.slides.retain(|s| !inside(s, folder));
        d
    }
}

impl Kept {
    /// Call before a still is set, with what Windows shows now. True: this must be saved first.
    pub fn before(&mut self, now: &Desktop, folder: &str) -> bool {
        if !now.is_ours(folder) {
            // Not ours: this is what the user has, also if something older was remembered.
            let new = Some(now.clone());
            let changed = self.original != new;
            self.original = new;
            changed
        } else if self.original.is_none() {
            // Ours, and the note about the original is lost. Keep what can be known: colour, position, other screens.
            self.original = Some(now.cleaned(folder));
            true
        } else {
            false
        }
    }
    /// What to put back, given what Windows shows now. The user's own later choice stays.
    pub fn back(&self, now: &Desktop, folder: &str) -> Option<&Desktop> {
        self.original.as_ref().filter(|o| now.is_ours(folder) || **o == *now)
    }
    /// The still was in place, and now something new is: the user chose another wallpaper.
    /// The original itself does not count: another virtual desktop may still have it.
    pub fn replaced(&self, now: &Desktop, folder: &str) -> bool {
        !self.still.is_empty() && !now.is_ours(folder) && self.original.as_ref().is_some_and(|o| o != now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const F: &str = r"C:\Users\Eve\AppData\Local\Lighthouse\walls";
    fn pic(p: &str) -> Desktop {
        Desktop { picture: p.into(), position: 4, ..Default::default() }
    }
    fn ours() -> Desktop {
        pic(r"c:\users\eve\appdata\local\lighthouse\WALLS\still-1.png")
    }
    #[test]
    fn paths() {
        assert!(inside(r"C:\A\b\c.png", r"c:\a\B\"));
        assert!(inside(r"\\?\C:\a\c.png", r"C:/a"));
        assert!(!inside(r"C:\ab\c.png", r"C:\a"));
        assert!(!inside("", r"C:\a"));
        assert!(!inside(r"C:\a\c.png", ""));
    }
    #[test]
    fn our_still_never_becomes_the_original() {
        let mut k = Kept::default();
        assert!(k.before(&pic(r"D:\sea.jpg"), F));
        // A crash, and a new start: Windows still shows ours.
        assert!(!k.before(&ours(), F));
        assert_eq!(k.original, Some(pic(r"D:\sea.jpg")));
        assert_eq!(k.back(&ours(), F), Some(&pic(r"D:\sea.jpg")));
    }
    #[test]
    fn a_lost_note_does_not_name_ours() {
        let mut k = Kept::default();
        let mut now = ours();
        now.screens = vec![Screen { id: "a".into(), picture: now.picture.clone() }, Screen { id: "b".into(), picture: r"D:\b.jpg".into() }];
        assert!(k.before(&now, F));
        let o = k.original.unwrap();
        assert_eq!((o.picture.as_str(), o.position, o.screens.len()), ("", 4, 1));
        assert!(!o.is_ours(F));
    }
    #[test]
    fn the_users_own_choice_wins() {
        let mut k = Kept::default();
        k.before(&pic(r"D:\sea.jpg"), F);
        k.still = ours().picture;
        assert!(!k.replaced(&ours(), F));
        assert!(!k.replaced(&pic(r"D:\sea.jpg"), F));
        assert!(k.replaced(&pic(r"D:\new.jpg"), F));
        assert_eq!(k.back(&pic(r"D:\new.jpg"), F), None);
        k.before(&pic(r"D:\new.jpg"), F);
        assert_eq!(k.original, Some(pic(r"D:\new.jpg")));
    }
    #[test]
    fn survives_the_file() {
        let k = Kept { original: Some(Desktop { screens: vec![Screen { id: r"\\?\DISPLAY#1".into(), picture: "x".into() }], slides: vec!["y".into()], colour: 7, ..pic("z") }), still: "s".into() };
        assert_eq!(toml::from_str::<Kept>(&toml::to_string_pretty(&k).unwrap()).unwrap(), k);
    }
}
