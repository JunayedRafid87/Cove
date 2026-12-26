//! When a wallpaper may move, and when it stands still to save the battery.

/// What is known about the computer. All of it comes from events.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    pub on_battery: bool,
    pub saver: bool,
    pub locked: bool,
    pub display_off: bool,
    pub remote: bool,
    /// Per screen: an app covers it.
    pub covered: Vec<bool>,
    /// The user pressed pause.
    pub paused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    User,
    Locked,
    Remote,
    Saver,
    Battery,
    Covered,
}
impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Why::User => "Paused",
            Why::Locked => "Paused while the screen is off or locked",
            Why::Remote => "Paused during a remote session",
            Why::Saver => "Paused by battery saver",
            Why::Battery => "Paused on battery",
            Why::Covered => "Paused while an app fills the screen",
        }
    }
}

/// Why nothing moves at all; None if something does.
pub fn pause(w: &World, spare_battery: bool) -> Option<Why> {
    if w.paused {
        Some(Why::User)
    } else if w.locked || w.display_off {
        Some(Why::Locked)
    } else if w.remote {
        Some(Why::Remote)
    } else if w.saver {
        Some(Why::Saver)
    } else if w.on_battery && spare_battery {
        Some(Why::Battery)
    } else if !w.covered.is_empty() && w.covered.iter().all(|c| *c) {
        Some(Why::Covered)
    } else {
        None
    }
}
/// Which screens move.
pub fn moving(w: &World, spare_battery: bool) -> Vec<bool> {
    let still = pause(w, spare_battery).is_some();
    w.covered.iter().map(|c| !still && !c).collect()
}

/// Left, top, right, bottom.
pub type Box4 = (i32, i32, i32, i32);
/// Does a window hide this screen? A maximised one leaves the taskbar free, and its edges may be a little off.
pub fn covers(win: Box4, work: Box4) -> bool {
    const OFF: i32 = 2;
    win.0 <= work.0 + OFF && win.1 <= work.1 + OFF && win.2 >= work.2 - OFF && win.3 >= work.3 - OFF
}

/// Tells when frames keep taking too long: every slow one counts, every quick one takes one back.
#[derive(Default)]
pub struct Patience {
    score: u32,
}
impl Patience {
    pub const SLOW_MS: u32 = 120;
    const ENOUGH: u32 = 12;
    /// True: stop drawing this.
    pub fn frame(&mut self, ms: u32) -> bool {
        match ms {
            // A second or more is no hiccup.
            1000.. => self.score += 6,
            Self::SLOW_MS.. => self.score += 1,
            _ => self.score = self.score.saturating_sub(1),
        }
        self.score >= Self::ENOUGH
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn world(covered: &[bool]) -> World {
        World { covered: covered.to_vec(), ..Default::default() }
    }
    #[test]
    fn a_covered_screen_stops_alone() {
        assert_eq!(moving(&world(&[true, false]), true), [false, true]);
        assert_eq!(pause(&world(&[true, false]), true), None);
        assert_eq!(pause(&world(&[true, true]), true), Some(Why::Covered));
        assert_eq!(pause(&world(&[]), true), None);
    }
    #[test]
    fn battery_is_a_choice_but_saver_is_not() {
        let mut w = World { on_battery: true, ..world(&[false]) };
        assert_eq!(pause(&w, true), Some(Why::Battery));
        assert_eq!(pause(&w, false), None);
        w.saver = true;
        assert_eq!(pause(&w, false), Some(Why::Saver));
        assert_eq!(moving(&w, false), [false]);
    }
    #[test]
    fn the_user_comes_first() {
        let w = World { paused: true, locked: true, ..world(&[true]) };
        assert_eq!(pause(&w, true), Some(Why::User));
        let w = World { display_off: true, ..world(&[false]) };
        assert_eq!(pause(&w, true), Some(Why::Locked));
    }
    #[test]
    fn maximised_and_full_screen() {
        let work = (0, 0, 2560, 1528);
        assert!(covers((0, 0, 2560, 1528), work));
        assert!(covers((-8, -8, 2568, 1536), work));
        assert!(covers((0, 0, 2560, 1600), work));
        assert!(!covers((0, 0, 1280, 1528), work));
        assert!(!covers((2560, 0, 5120, 1600), work));
    }
    #[test]
    fn patience_ends() {
        let mut p = Patience::default();
        for _ in 0..200 {
            assert!(!p.frame(150));
            assert!(!p.frame(20));
        }
        assert!(!p.frame(1500));
        assert!(p.frame(1500));
        let mut p = Patience::default();
        assert_eq!((0..50).position(|_| p.frame(130)), Some(11));
    }
}
