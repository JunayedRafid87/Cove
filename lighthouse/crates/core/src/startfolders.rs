//! Folders of pins in Start, and the order pins were dragged into. Kept by the bar alone:
//! Windows' own layout of Start is only ever read.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Folder {
    pub name: String,
    pub apps: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    /// Pins in the order they were dragged into; a pin not named here comes after these.
    pub order: Vec<String>,
    pub folders: Vec<Folder>,
}

/// One place in the grid.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Pin(String),
    /// Which of the folders, and those of its apps that are pinned.
    Folder(usize, Vec<String>),
}

const FOLDER: &str = "folder:";

impl Item {
    /// What names it while it is dragged.
    pub fn key(&self) -> String {
        match self {
            Item::Pin(id) => id.clone(),
            Item::Folder(i, _) => format!("{FOLDER}{i}"),
        }
    }
    pub fn apps(&self) -> &[String] {
        match self {
            Item::Pin(id) => std::slice::from_ref(id),
            Item::Folder(_, apps) => apps,
        }
    }
}

/// Which folder a key names, if it names one.
pub fn folder_of(key: &str) -> Option<usize> {
    key.strip_prefix(FOLDER)?.parse().ok()
}

impl Layout {
    /// The grid for these pins. A folder stands where the first of its apps would.
    pub fn arrange(&self, pins: &[String]) -> Vec<Item> {
        let mut sorted: Vec<&String> = pins.iter().collect();
        sorted.sort_by_key(|p| self.order.iter().position(|o| o == *p).unwrap_or(usize::MAX));
        let mut out: Vec<Item> = vec![];
        let mut seen = vec![false; self.folders.len()];
        for p in sorted {
            let inside = self.folders.iter().position(|f| f.apps.contains(p));
            let members = |i: usize| self.folders[i].apps.iter().filter(|a| pins.contains(a)).cloned().collect::<Vec<_>>();
            match inside.map(|i| (i, members(i))) {
                // A folder with one app left is just that app.
                Some((i, m)) if m.len() > 1 => {
                    if !std::mem::replace(&mut seen[i], true) {
                        out.push(Item::Folder(i, m));
                    }
                }
                _ => out.push(Item::Pin(p.clone())),
            }
        }
        out
    }

    /// Put what `key` names before or `after` what `onto` names.
    pub fn move_to(&mut self, pins: &[String], key: &str, onto: &str, after: bool) {
        let mut items = self.arrange(pins);
        let Some(from) = items.iter().position(|i| i.key() == key) else { return };
        let moved = items.remove(from);
        let Some(to) = items.iter().position(|i| i.key() == onto) else { return };
        items.insert(to + after as usize, moved);
        self.order = items.iter().flat_map(|i| i.apps().iter().cloned()).collect();
    }

    /// Drop the app onto another app, which makes a folder of the two, or onto a folder.
    pub fn combine(&mut self, pins: &[String], app: &str, onto: &str, name: &str) {
        if app == onto || folder_of(app).is_some() || !pins.iter().any(|p| p == app) {
            return;
        }
        let into = folder_of(onto);
        if into.is_none() && !pins.iter().any(|p| p == onto) {
            return;
        }
        // The order as seen now, so that the folder stays where its target is.
        self.order = self.arrange(pins).iter().flat_map(|i| i.apps().iter().cloned()).filter(|a| a != app).collect();
        let at = |order: &[String], of: &str| order.iter().position(|o| o == of).map_or(order.len(), |i| i + 1);
        for f in &mut self.folders {
            f.apps.retain(|a| a != app);
        }
        match into {
            Some(i) => {
                let Some(f) = self.folders.get_mut(i) else { return };
                let last = f.apps.iter().filter_map(|a| self.order.iter().position(|o| o == a)).max();
                self.order.insert(last.map_or(self.order.len(), |i| i + 1), app.into());
                f.apps.push(app.into());
            }
            None => {
                let i = at(&self.order, onto);
                self.order.insert(i, app.into());
                match self.folders.iter_mut().find(|f| f.apps.iter().any(|a| a == onto)) {
                    Some(f) => f.apps.push(app.into()),
                    None => self.folders.push(Folder { name: name.into(), apps: vec![onto.into(), app.into()] }),
                }
            }
        }
        self.tidy();
    }

    pub fn take_out(&mut self, app: &str) {
        for f in &mut self.folders {
            f.apps.retain(|a| a != app);
        }
        self.tidy();
    }
    pub fn dissolve(&mut self, i: usize) {
        if i < self.folders.len() {
            self.folders.remove(i);
        }
    }
    fn tidy(&mut self) {
        self.folders.retain(|f| f.apps.len() > 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(s: &str) -> Vec<String> {
        s.split(' ').map(String::from).collect()
    }
    fn keys(l: &Layout, pins: &[String]) -> Vec<String> {
        l.arrange(pins).iter().map(Item::key).collect()
    }

    #[test]
    fn dropping_one_pin_on_another_makes_a_folder_where_the_target_was() {
        let pins = v("a b c d");
        let mut l = Layout::default();
        l.combine(&pins, "a", "c", "Folder");
        assert_eq!(keys(&l, &pins), v("b folder:0 d"));
        assert_eq!(l.arrange(&pins)[1], Item::Folder(0, v("c a")));
        l.combine(&pins, "d", "folder:0", "Folder");
        assert_eq!(keys(&l, &pins), v("b folder:0"));
        l.take_out("a");
        l.take_out("d");
        assert!(l.folders.is_empty());
        assert_eq!(keys(&l, &pins), v("b c a d"));
    }

    #[test]
    fn pins_are_moved_and_unpinned_apps_leave_their_folder() {
        let pins = v("a b c");
        let mut l = Layout::default();
        l.move_to(&pins, "c", "a", false);
        assert_eq!(keys(&l, &pins), v("c a b"));
        l.move_to(&pins, "c", "b", true);
        assert_eq!(keys(&l, &pins), v("a b c"));
        l.combine(&pins, "a", "b", "Folder");
        assert_eq!(keys(&l, &v("a c")), v("a c"));
        assert_eq!(keys(&l, &v("a b c new")), v("folder:0 c new"));
    }
}
