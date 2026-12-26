//! Where widgets go. Everything in pixels of the whole desktop.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Px {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Px {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Px {
        Px { x, y, w, h }
    }
    fn right(&self) -> i32 {
        self.x + self.w
    }
    fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn holds(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    fn near(&self, o: &Px, by: i32) -> bool {
        self.x < o.right() + by && o.x < self.right() + by && self.y < o.bottom() + by && o.y < self.bottom() + by
    }
}

/// Room between widgets and around them, and how far they are pulled; before scaling.
const MARGIN: f32 = 16.0;
const GAP: f32 = 12.0;
const REACH: f32 = 16.0;
const GRID: f32 = 8.0;

/// The place as parts of the free room, so that what sits at the right edge stays there on another screen.
pub fn fraction(work: &Px, r: &Px) -> (f32, f32) {
    let part = |at: i32, free: i32| if free <= 0 { 0.0 } else { (at as f32 / free as f32).clamp(0.0, 1.0) };
    (part(r.x - work.x, work.w - r.w), part(r.y - work.y, work.h - r.h))
}
/// The other way round; always on the screen.
pub fn place(work: &Px, w: i32, h: i32, f: (f32, f32)) -> (i32, i32) {
    let at = |f: f32, free: i32| (if f.is_finite() { f.clamp(0.0, 1.0) } else { 0.5 } * free.max(0) as f32).round() as i32;
    (work.x + at(f.0, work.w - w), work.y + at(f.1, work.h - h))
}

/// Where a widget that was let go at `r` settles: at an edge, beside or in line with another one, or on a fine grid.
pub fn snap(work: &Px, r: &Px, others: &[Px], k: f32) -> (i32, i32) {
    let px = |v: f32| (v * k).round() as i32;
    let (margin, gap, reach) = (px(MARGIN), px(GAP), px(REACH));
    let near: Vec<&Px> = others.iter().filter(|o| r.near(o, px(80.0))).collect();
    let axis = |at: i32, len: i32, from: i32, size: i32, others: &[(i32, i32)]| {
        let at = at.clamp(from, from + (size - len).max(0));
        let mut to = vec![from + margin, from + size - margin - len];
        for (o, l) in others {
            to.extend([*o, o + l - len, o + l + gap, o - gap - len]);
        }
        let best = to.into_iter().min_by_key(|t| (t - at).abs()).filter(|t| (t - at).abs() <= reach);
        let g = px(GRID).max(1);
        best.unwrap_or(from + ((at - from) as f32 / g as f32).round() as i32 * g).clamp(from, from + (size - len).max(0))
    };
    let xs: Vec<_> = near.iter().map(|o| (o.x, o.w)).collect();
    let ys: Vec<_> = near.iter().map(|o| (o.y, o.h)).collect();
    (axis(r.x, r.w, work.x, work.w, &xs), axis(r.y, r.h, work.y, work.h, &ys))
}

/// A place for a new widget: from the top right down, then further left. Icons are usually on the left.
pub fn free_spot(work: &Px, w: i32, h: i32, others: &[Px], k: f32) -> (i32, i32) {
    let px = |v: f32| ((v * k).round() as i32).max(1);
    let (margin, gap) = (px(MARGIN), px(GAP));
    let mut x = work.right() - margin - w;
    while x >= work.x + margin {
        let mut y = work.y + margin;
        while y + h <= work.bottom() - margin {
            let r = Px::new(x, y, w, h);
            match others.iter().find(|o| r.near(o, gap)) {
                None => return (x, y),
                Some(o) => y = o.bottom() + gap,
            }
        }
        x -= px(GRID);
    }
    place(work, w, h, (0.5, 0.5))
}

#[cfg(test)]
mod tests {
    use super::*;
    const W: Px = Px { x: 0, y: 0, w: 1600, h: 900 };
    #[test]
    fn stays_on_another_screen() {
        let f = fraction(&W, &Px::new(1300, 100, 300, 200));
        assert_eq!(place(&W, 300, 200, f), (1300, 100));
        assert_eq!(place(&Px::new(-800, 0, 800, 600), 300, 200, f).0, -300);
        assert_eq!(place(&W, 300, 200, (7.0, f32::NAN)), (1300, 350));
        // Larger than the screen: its corner shows.
        assert_eq!(place(&W, 3000, 2000, (1.0, 1.0)), (0, 0));
    }
    #[test]
    fn pulls() {
        let r = |x, y| Px::new(x, y, 200, 100);
        assert_eq!(snap(&W, &r(10, 1000), &[], 1.0), (16, 784));
        assert_eq!(snap(&W, &r(303, 301), &[], 1.0), (304, 304));
        assert_eq!(snap(&W, &r(-500, 5000), &[], 1.0), (16, 784));
        let o = Px::new(400, 300, 200, 100);
        assert_eq!(snap(&W, &r(605, 306), &[o], 1.0), (612, 300));
        assert_eq!(snap(&W, &r(396, 405), &[o], 1.0), (400, 412));
    }
    #[test]
    fn new_ones_do_not_cover_others() {
        let mut all: Vec<Px> = vec![];
        for _ in 0..12 {
            let (x, y) = free_spot(&W, 300, 200, &all, 1.0);
            let r = Px::new(x, y, 300, 200);
            assert!(all.iter().all(|o| !r.near(o, 0)), "{r:?}");
            all.push(r);
        }
        assert_eq!((all[0].x, all[0].y, all[1].y), (1284, 16, 228));
    }
}
