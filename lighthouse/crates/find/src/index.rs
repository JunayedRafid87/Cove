//! The names of files and folders, small in memory and quick to look through.
//! Every entry knows only its own name and the entry of its folder; folders always come before what is in them.
use smooth_core::search::fold;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::path::{Path, PathBuf};

const FOLDER: u32 = 1 << 31;
const NONE: u32 = FOLDER - 1;
/// Set in the letters of every entry that is still there.
const ALIVE: u32 = 1 << 31;
const MAGIC: &[u8; 8] = b"LHFILES2";

#[derive(Default)]
pub struct Index {
    /// All names one after the other. A root has its whole path as a name.
    names: Vec<u8>,
    at: Vec<u32>,
    parent: Vec<u32>,
    /// Which letters are in the name, so that most entries need no look at it.
    letters: Vec<u32>,
    /// When it was changed, in days since 1970.
    day: Vec<u16>,
    dead: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub path: String,
    pub name: String,
    pub folder: bool,
    pub score: i32,
}
/// One thing in a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub folder: bool,
    pub day: u16,
}

fn bit(b: u8) -> u32 {
    match b {
        b'a'..=b'z' => 1 << (b - b'a'),
        b'0'..=b'9' => 1 << (26 + (b - b'0') / 3),
        _ => 1 << 30,
    }
}
fn letters(folded: &[u8]) -> u32 {
    folded.iter().fold(ALIVE, |m, b| m | bit(*b))
}
/// Lower case without accents.
fn fold_into(s: &[u8], out: &mut Vec<u8>) {
    out.clear();
    if s.is_ascii() {
        out.extend(s.iter().map(|b| b.to_ascii_lowercase()));
    } else {
        let mut b = [0; 4];
        for c in String::from_utf8_lossy(s).chars() {
            out.extend_from_slice(fold(c).encode_utf8(&mut b).as_bytes());
        }
    }
}
fn folded(s: &str) -> Vec<u8> {
    let mut v = vec![];
    fold_into(s.as_bytes(), &mut v);
    v
}
/// Files that belong to programs rather than to people.
const DULL: [&[u8]; 14] = [b".dll", b".sys", b".pyc", b".o", b".obj", b".class", b".pdb", b".lib", b".tmp", b".log", b".dat", b".bin", b".ini", b".cache"];

/// How well one word fits a name. `raw` is the name before folding.
fn fits(word: &[u8], name: &[u8], raw: &[u8], stem: usize) -> i32 {
    let n = word.len();
    let mut best = 0;
    if n > name.len() {
        return 0;
    }
    let same = raw.len() == name.len();
    for i in 0..=name.len() - n {
        if name[i] != word[0] || name[i..i + n] != *word {
            continue;
        }
        let start = i == 0
            || name[i - 1] < 0x80 && !name[i - 1].is_ascii_alphanumeric()
            || name[i].is_ascii_digit() && !name[i - 1].is_ascii_digit()
            || same && raw[i].is_ascii_uppercase() && raw[i - 1].is_ascii_lowercase();
        let s = if i == 0 && (n == name.len() || n == stem) {
            1000
        } else if i == 0 {
            800
        } else if i > stem {
            260
        } else if start {
            600
        } else {
            300 - i.min(40) as i32
        };
        best = best.max(s + n as i32 * 4);
        if start && i <= stem {
            break;
        }
    }
    best
}

impl Index {
    /// How many things are in it.
    pub fn len(&self) -> usize {
        self.at.len() - self.dead
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Much of it is about things that are gone.
    pub fn stale(&self) -> bool {
        self.dead > 2000 && self.dead * 4 > self.at.len()
    }
    #[cfg(test)]
    fn bytes(&self) -> usize {
        self.names.capacity() + self.at.capacity() * 4 + self.parent.capacity() * 4 + self.letters.capacity() * 4 + self.day.capacity() * 2
    }
    fn raw(&self, i: usize) -> &[u8] {
        let end = self.at.get(i + 1).map_or(self.names.len(), |e| *e as usize);
        &self.names[self.at[i] as usize..end]
    }
    pub fn name(&self, i: u32) -> &str {
        std::str::from_utf8(self.raw(i as usize)).unwrap_or_default()
    }
    fn up(&self, i: u32) -> Option<u32> {
        Some(self.parent[i as usize] & NONE).filter(|p| *p != NONE)
    }
    fn is_folder(&self, i: u32) -> bool {
        self.parent[i as usize] & FOLDER != 0
    }
    pub fn path(&self, i: u32) -> String {
        let mut parts = vec![self.name(i)];
        let mut at = i;
        while let Some(p) = self.up(at) {
            parts.push(self.name(p));
            at = p;
        }
        let mut out = String::new();
        for p in parts.iter().rev() {
            if !out.is_empty() && !out.ends_with('\\') {
                out.push('\\');
            }
            out += p;
        }
        out
    }
    pub fn add(&mut self, parent: Option<u32>, f: &Found) -> Option<u32> {
        // Four billion letters are enough, and so are two billion files.
        if self.names.len() + f.name.len() >= u32::MAX as usize || self.at.len() >= NONE as usize {
            return None;
        }
        let i = self.at.len() as u32;
        self.at.push(self.names.len() as u32);
        self.names.extend_from_slice(f.name.as_bytes());
        self.parent.push(parent.unwrap_or(NONE) | if f.folder { FOLDER } else { 0 });
        // A root is not looked for by its path.
        self.letters.push(if parent.is_some() { letters(&folded(&f.name)) } else { ALIVE });
        self.day.push(f.day);
        Some(i)
    }
    pub fn add_root(&mut self, path: &str) -> Option<u32> {
        self.add(None, &Found { name: path.into(), folder: true, day: 0 })
    }
    /// Everything below a folder that is already in. `list` reads one folder.
    pub fn walk(&mut self, from: u32, path: PathBuf, list: &mut dyn FnMut(&Path) -> Vec<Found>) {
        let mut todo = vec![(from, path)];
        while let Some((i, p)) = todo.pop() {
            for f in list(&p) {
                if let (Some(n), true) = (self.add(Some(i), &f), f.folder) {
                    todo.push((n, p.join(&f.name)));
                }
            }
        }
    }
    pub fn shrink(&mut self) {
        self.names.shrink_to_fit();
        self.at.shrink_to_fit();
        self.parent.shrink_to_fit();
        self.letters.shrink_to_fit();
        self.day.shrink_to_fit();
    }
    fn alive(&self, i: usize) -> bool {
        self.letters[i] & ALIVE != 0
    }
    fn children(&self, of: u32) -> impl Iterator<Item = u32> + '_ {
        (of as usize + 1..self.at.len()).filter(move |i| self.parent[*i] & NONE == of && self.alive(*i)).map(|i| i as u32)
    }
    /// The entry of a folder.
    pub fn find(&self, path: &str) -> Option<u32> {
        let root = (0..self.at.len() as u32).filter(|i| self.up(*i).is_none()).find(|i| {
            let r = self.name(*i).trim_end_matches('\\');
            path.get(..r.len()).is_some_and(|p| p.eq_ignore_ascii_case(r)) && path[r.len()..].chars().next().is_none_or(|c| c == '\\')
        })?;
        let rest = &path[self.name(root).trim_end_matches('\\').len()..];
        let mut at = root;
        for part in rest.split('\\').filter(|p| !p.is_empty()) {
            let r = self.children(at).find(|i| self.name(*i).eq_ignore_ascii_case(part))?;
            at = r;
        }
        Some(at)
    }
    /// Make a folder be what was just read from the disk. Returns the folders that are new and still have to be read.
    pub fn update(&mut self, folder: &str, now: Vec<Found>) -> Vec<PathBuf> {
        let Some(at) = self.find(folder) else { return vec![] };
        let mut old: HashMap<String, u32> = self.children(at).map(|i| (self.name(i).to_string(), i)).collect();
        let mut fresh = vec![];
        for f in now {
            match old.get(&f.name) {
                Some(i) if self.is_folder(*i) == f.folder => {
                    self.day[*i as usize] = f.day;
                    old.remove(&f.name);
                }
                _ => {
                    // Not twice as much room for one more file.
                    if self.at.len() == self.at.capacity() {
                        self.at.reserve_exact(4096);
                        self.parent.reserve_exact(4096);
                        self.letters.reserve_exact(4096);
                        self.day.reserve_exact(4096);
                    }
                    if self.names.capacity() - self.names.len() < f.name.len() {
                        self.names.reserve_exact(65536);
                    }
                    if self.add(Some(at), &f).is_some() && f.folder {
                        fresh.push(Path::new(folder).join(&f.name));
                    }
                }
            }
        }
        if !old.is_empty() {
            let first = *old.values().min().unwrap() as usize;
            for i in old.values() {
                self.letters[*i as usize] = 0;
                self.dead += 1;
            }
            // What is in a folder comes after it, so one pass finds everything below.
            for i in first..self.at.len() {
                let p = self.parent[i] & NONE;
                if p != NONE && self.alive(i) && !self.alive(p as usize) {
                    self.letters[i] = 0;
                    self.dead += 1;
                }
            }
        }
        fresh
    }

    /// The best `max` entries for what was typed. `stop` is asked now and then whether anyone still wants to know.
    pub fn search(&self, query: &str, max: usize, today: u16, stop: &dyn Fn() -> bool) -> Vec<Hit> {
        let q = folded(query);
        let words: Vec<&[u8]> = q.split(|b| *b == b' ').filter(|w| !w.is_empty()).take(8).collect();
        if words.iter().map(|w| w.len()).sum::<usize>() < 2 {
            return vec![];
        }
        let masks: Vec<u32> = words.iter().map(|w| letters(w)).collect();
        let all = masks.iter().fold(0, |a, b| a | b);
        const KEEP: usize = 48;
        let mut top: BinaryHeap<Reverse<(i32, u32)>> = BinaryHeap::with_capacity(KEEP + 1);
        let mut name = Vec::with_capacity(256);
        let many = words.len() > 1;
        let full = ((1u16 << words.len()) - 1) as u8;
        // Which words a folder or one around it has; folders come before what is in them.
        let mut inside = vec![0u8; if many { self.at.len() } else { 0 }];
        for i in 0..self.at.len() {
            if i % 8192 == 0 && stop() {
                return vec![];
            }
            let l = self.letters[i];
            if l & ALIVE == 0 {
                continue;
            }
            let folder = self.parent[i] & FOLDER != 0;
            // The words that are in the folders around it: `invoice 2024`.
            let around = if many { self.up(i as u32).map_or(0, |p| inside[p as usize]) } else { 0 };
            let can = if l & all == all { full } else if many { masks.iter().enumerate().fold(0u8, |m, (k, w)| m | ((l & w == *w) as u8) << k) } else { 0 };
            if can == 0 || !folder && can | around != full {
                if many && folder {
                    inside[i] = around;
                }
                continue;
            }
            let raw = self.raw(i);
            fold_into(raw, &mut name);
            let stem = if folder { name.len() } else { name.iter().rposition(|b| *b == b'.').filter(|p| *p > 0).unwrap_or(name.len()) };
            let (mut total, mut own) = (0, 0u8);
            for (k, w) in words.iter().enumerate().filter(|(k, _)| can >> k & 1 == 1) {
                let s = fits(w, &name, raw, stem);
                own |= ((s > 0) as u8) << k;
                total += s;
            }
            if many && folder && self.up(i as u32).is_some() {
                inside[i] = around | own;
            }
            if own == 0 || own | around != full {
                continue;
            }
            total += 250 * (full & !own).count_ones() as i32;
            total -= name.len() as i32 / 4;
            if !folder && DULL.contains(&&name[stem..]) {
                total -= 220;
            }
            total += match today.saturating_sub(self.day[i]) {
                0..=7 => 30,
                8..=60 => 15,
                _ => 0,
            };
            if top.len() < KEEP || total > top.peek().map_or(i32::MIN, |t| t.0 .0) {
                top.push(Reverse((total, i as u32)));
                if top.len() > KEEP {
                    top.pop();
                }
            }
        }
        let mut out: Vec<(i32, u32)> = top
            .into_iter()
            .map(|Reverse((s, i))| {
                let mut depth = 0;
                let mut at = i;
                while let Some(p) = self.up(at) {
                    depth += 1;
                    at = p;
                }
                (s - (depth - 2i32).clamp(0, 8) * 8, i)
            })
            .collect();
        out.sort_by_key(|x| (Reverse(x.0), x.1));
        out.truncate(max);
        out.into_iter().map(|(score, i)| Hit { path: self.path(i), name: self.name(i).into(), folder: self.is_folder(i), score }).collect()
    }

    pub fn save(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(24 + self.names.len() + self.at.len() * 14);
        o.extend_from_slice(MAGIC);
        o.extend((self.at.len() as u32).to_le_bytes());
        o.extend((self.names.len() as u32).to_le_bytes());
        o.extend((self.dead as u32).to_le_bytes());
        for v in [&self.at, &self.parent, &self.letters] {
            for x in v.iter() {
                o.extend(x.to_le_bytes());
            }
        }
        for x in &self.day {
            o.extend(x.to_le_bytes());
        }
        o.extend_from_slice(&self.names);
        o
    }
    /// None if this is not what `save` wrote.
    pub fn load(b: &[u8]) -> Option<Index> {
        let u = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
        if b.get(..8)? != MAGIC {
            return None;
        }
        let (n, text) = (u(8)? as usize, u(12)? as usize);
        if b.len() != 20usize.checked_add(n.checked_mul(14)?)?.checked_add(text)? {
            return None;
        }
        let list = |from: usize| b[from..from + n * 4].chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect::<Vec<u32>>();
        let i = Index {
            at: list(20),
            parent: list(20 + n * 4),
            letters: list(20 + n * 8),
            day: b[20 + n * 12..20 + n * 14].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect(),
            names: b[20 + n * 14..].to_vec(),
            dead: u(16)? as usize,
        };
        let s = std::str::from_utf8(&i.names).ok()?;
        let fine = i.dead <= n
            && i.at.is_sorted()
            && i.at.iter().all(|a| s.is_char_boundary(*a as usize) && *a as usize <= text)
            && i.parent.iter().enumerate().all(|(k, p)| p & NONE == NONE || ((p & NONE) as usize) < k);
        fine.then_some(i)
    }
    /// The folders it was made from.
    pub fn roots(&self) -> Vec<&str> {
        (0..self.at.len() as u32).filter(|i| self.up(*i).is_none()).map(|i| self.name(i)).collect()
    }
}

/// Folders that are full of files nobody looks for.
pub fn boring(name: &str) -> bool {
    name.starts_with(['.', '$']) || ["node_modules", "target", "appdata", "__pycache__", "venv", "site-packages", "system volume information"].iter().any(|n| name.eq_ignore_ascii_case(n))
}
/// Leave out folders that are inside another one of the list.
pub fn outermost(list: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let low = |s: &str| s.trim_end_matches('\\').to_lowercase() + "\\";
    for p in list.iter().filter(|p| !p.is_empty()) {
        let inside = list.iter().any(|o| !o.is_empty() && low(p) != low(o) && low(p).starts_with(&low(o)));
        if !inside && !out.iter().any(|o| low(o) == low(p)) {
            out.push(p.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn f(name: &str, folder: bool) -> Found {
        Found { name: name.into(), folder, day: 100 }
    }
    fn small() -> Index {
        let mut x = Index::default();
        let r = x.add_root(r"C:\Users\Me").unwrap();
        let d = x.add(Some(r), &f("Documents", true)).unwrap();
        let y = x.add(Some(d), &f("2024", true)).unwrap();
        x.add(Some(y), &f("Invoice March.pdf", false));
        x.add(Some(d), &f("Rechnung Müller.pdf", false));
        x.add(Some(d), &f("myInvoiceDraft.docx", false));
        x.add(Some(d), &f("invoice.dll", false));
        x.add(Some(r), &f("Downloads", true));
        x
    }
    fn names(x: &Index, q: &str) -> Vec<String> {
        x.search(q, 8, 100, &|| false).into_iter().map(|h| h.name).collect()
    }
    #[test]
    fn finds_and_ranks() {
        let x = small();
        assert_eq!(names(&x, "invoice"), ["Invoice March.pdf", "invoice.dll", "myInvoiceDraft.docx"]);
        assert_eq!(names(&x, "muller"), ["Rechnung Müller.pdf"]);
        assert_eq!(names(&x, "MÜLLER rech"), ["Rechnung Müller.pdf"]);
        assert_eq!(names(&x, "invoice 2024"), ["Invoice March.pdf"]);
        assert_eq!(names(&x, "march inv"), ["Invoice March.pdf"]);
        assert!(names(&x, "users").is_empty());
        assert!(names(&x, "i").is_empty());
        assert_eq!(x.search("march", 1, 0, &|| false)[0].path, r"C:\Users\Me\Documents\2024\Invoice March.pdf");
    }
    #[test]
    fn follows_changes_and_survives_the_disk() {
        let mut x = small();
        let new = x.update(r"c:\users\me\documents", vec![f("Rechnung Müller.pdf", false), f("Plans", true)]);
        assert_eq!(new, [PathBuf::from(r"c:\users\me\documents\Plans")]);
        assert!(names(&x, "invoice").is_empty());
        assert!(x.update(r"C:\Users\Me\Documents\Plans", vec![f("garden plan.txt", false)]).is_empty());
        assert_eq!(names(&x, "garden"), ["garden plan.txt"]);
        assert_eq!(x.len(), 6);
        assert!(x.update(r"C:\Elsewhere", vec![f("a", false)]).is_empty());
        let mut b = x.save();
        let y = Index::load(&b).unwrap();
        assert_eq!((names(&y, "garden"), y.len(), y.roots()), (vec!["garden plan.txt".to_string()], 6, vec![r"C:\Users\Me"]));
        b.pop();
        assert!(Index::load(&b).is_none() && Index::load(b"nonsense").is_none());
    }
    #[test]
    fn roots() {
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(outermost(v(&[r"C:\Users\Me", r"D:\", r"c:\users\me\Desktop", r"d:\x", r"C:\Users\Me2", r"C:\users\me\"])), v(&[r"C:\Users\Me", r"D:\", r"C:\Users\Me2"]));
        assert!(boring("node_modules") && boring(".git") && boring("AppData") && !boring("Targets"));
    }
    #[test]
    fn a_big_one_is_small_and_quick() {
        let words = ["report", "holiday", "IMG", "invoice", "project", "final", "notes", "draft", "budget", "screenshot", "meeting", "photo", "song", "backup", "summer", "data"];
        let ext = ["pdf", "jpg", "docx", "txt", "png", "mp3", "xlsx", "zip"];
        let mut x = Index::default();
        let mut seed = 7u64;
        let mut roll = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let r = x.add_root(r"C:\Users\Me").unwrap();
        let mut dirs = vec![r];
        while x.at.len() < 300_000 {
            let p = dirs[roll(dirs.len())];
            if x.at.len() % 10 == 0 {
                let n = format!("{} {}", words[roll(16)], roll(3000));
                dirs.extend(x.add(Some(p), &f(&n, true)));
            } else {
                let n = format!("{}_{} {}.{}", words[roll(16)], words[roll(16)], roll(100_000), ext[roll(8)]);
                x.add(Some(p), &f(&n, false));
            }
        }
        x.shrink();
        println!("{} entries, {:.1} MB", x.len(), x.bytes() as f64 / 1e6);
        assert!(x.bytes() < 16_000_000);
        for q in ["re", "report", "in", "budget 2024", "holiday photo", "zzzz", "summer notes pdf", "a 1"] {
            let t = std::time::Instant::now();
            let n = x.search(q, 8, 100, &|| false).len();
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            println!("{q:20} {n} hits {ms:.1} ms");
            // Generous: other work may be going on. On its own it stays below 15.
            assert!(ms < 120.0);
        }
        let t = std::time::Instant::now();
        let y = Index::load(&x.save()).unwrap();
        println!("saved and loaded in {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(y.len(), x.len());
    }
}
