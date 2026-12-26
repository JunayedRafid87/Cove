//! Putting the frames of a GIF together. Each holds only what changes, and says what to do with it afterwards.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dispose {
    #[default]
    Keep,
    /// Clear its place.
    Clear,
    /// Back to how it was before the frame.
    Previous,
}
impl Dispose {
    pub fn of(n: u8) -> Dispose {
        match n {
            2 => Dispose::Clear,
            3 => Dispose::Previous,
            _ => Dispose::Keep,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}
/// How long a frame stays, from the hundredths of a second in the file. Very small numbers mean "as usual", as in browsers.
pub fn delay_ms(hundredths: u16) -> u32 {
    if hundredths <= 1 {
        100
    } else {
        hundredths as u32 * 10
    }
}

/// The picture as it stands. Premultiplied BGRA.
pub struct Canvas {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
    before: Vec<u8>,
    last: Option<(Place, Dispose)>,
}
impl Canvas {
    pub fn new(w: u32, h: u32) -> Canvas {
        Canvas { w, h, px: vec![0; w as usize * h as usize * 4], before: vec![], last: None }
    }
    /// The first frame follows: start over.
    pub fn restart(&mut self) {
        self.px.fill(0);
        self.last = None;
    }
    fn clear(&mut self, p: Place) {
        let (x0, x1) = (p.x.min(self.w) as usize, (p.x + p.w).min(self.w) as usize);
        for y in p.y.min(self.h)..(p.y + p.h).min(self.h) {
            let row = y as usize * self.w as usize;
            self.px[(row + x0) * 4..(row + x1) * 4].fill(0);
        }
    }
    /// Add a frame. `bgra` is `p.w`×`p.h`, premultiplied; what is transparent leaves what was there.
    pub fn add(&mut self, p: Place, bgra: &[u8], d: Dispose) {
        match self.last.take() {
            Some((q, Dispose::Clear)) => self.clear(q),
            Some((_, Dispose::Previous)) if self.before.len() == self.px.len() => self.px.copy_from_slice(&self.before),
            _ => {}
        }
        if d == Dispose::Previous {
            self.before.clone_from(&self.px);
        }
        self.last = Some((p, d));
        if p.w == 0 || p.x >= self.w {
            return;
        }
        let n = p.w.min(self.w - p.x) as usize * 4;
        for (y, row) in bgra.chunks_exact(p.w as usize * 4).enumerate() {
            let y = p.y as usize + y;
            if y >= self.h as usize {
                break;
            }
            let at = (y * self.w as usize + p.x as usize) * 4;
            for (to, from) in self.px[at..at + n].as_chunks_mut::<4>().0.iter_mut().zip(row.as_chunks::<4>().0) {
                if from[3] >= 128 {
                    *to = [from[0], from[1], from[2], 255];
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn solid(p: Place, c: u8) -> Vec<u8> {
        [c, c, c, 255].repeat((p.w * p.h) as usize)
    }
    fn red(c: &Canvas) -> Vec<u8> {
        c.px.as_chunks::<4>().0.iter().map(|p| p[0]).collect()
    }
    const ALL: Place = Place { x: 0, y: 0, w: 3, h: 1 };
    const MID: Place = Place { x: 1, y: 0, w: 1, h: 1 };
    #[test]
    fn frames_pile_up() {
        let mut c = Canvas::new(3, 1);
        c.add(ALL, &solid(ALL, 1), Dispose::Keep);
        c.add(MID, &solid(MID, 2), Dispose::Keep);
        assert_eq!(red(&c), [1, 2, 1]);
        c.add(ALL, &[0; 12], Dispose::Keep);
        assert_eq!(red(&c), [1, 2, 1]);
    }
    #[test]
    fn disposal() {
        let last = Place { x: 2, ..MID };
        for (d, want) in [(Dispose::Keep, [1, 2, 3]), (Dispose::Clear, [1, 0, 3]), (Dispose::Previous, [1, 1, 3])] {
            let mut c = Canvas::new(3, 1);
            c.add(ALL, &solid(ALL, 1), Dispose::Keep);
            c.add(MID, &solid(MID, 2), d);
            assert_eq!(red(&c), [1, 2, 1]);
            c.add(last, &solid(last, 3), Dispose::Keep);
            assert_eq!(red(&c), want);
            c.restart();
            assert_eq!(red(&c), [0, 0, 0]);
        }
    }
    #[test]
    fn frames_outside_do_no_harm() {
        let mut c = Canvas::new(3, 2);
        let p = Place { x: 2, y: 1, w: 5, h: 5 };
        c.add(p, &solid(p, 9), Dispose::Clear);
        assert_eq!(red(&c), [0, 0, 0, 0, 0, 9]);
        let p = Place { x: 9, y: 9, w: 2, h: 2 };
        c.add(p, &solid(p, 9), Dispose::Clear);
        c.add(ALL, &solid(ALL, 4), Dispose::Keep);
        assert_eq!(red(&c), [4, 4, 4, 0, 0, 0]);
    }
    #[test]
    fn delays() {
        assert_eq!((delay_ms(0), delay_ms(1), delay_ms(2), delay_ms(10)), (100, 100, 20, 100));
    }
}
