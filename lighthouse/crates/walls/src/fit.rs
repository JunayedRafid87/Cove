//! Laying a picture over a screen, and the slow drift of still pictures.

/// Left, top, right, bottom, 0 to 1 of the picture.
pub type Part = (f32, f32, f32, f32);

/// The middle part of a picture that fills the screen without being stretched.
pub fn cover(src: (u32, u32), dst: (u32, u32)) -> Part {
    let (sw, sh, dw, dh) = (src.0.max(1) as f32, src.1.max(1) as f32, dst.0.max(1) as f32, dst.1.max(1) as f32);
    let k = (dw / sw).max(dh / sh);
    let (w, h) = ((dw / (sw * k)).min(1.0), (dh / (sh * k)).min(1.0));
    ((1.0 - w) / 2.0, (1.0 - h) / 2.0, (1.0 + w) / 2.0, (1.0 + h) / 2.0)
}
/// Where the whole picture goes on the screen, in pixels: left, top, right, bottom.
pub fn contain(src: (u32, u32), dst: (u32, u32)) -> (i32, i32, i32, i32) {
    let (sw, sh, dw, dh) = (src.0.max(1) as f32, src.1.max(1) as f32, dst.0 as f32, dst.1 as f32);
    let k = (dw / sw).min(dh / sh);
    let (w, h) = ((sw * k).round(), (sh * k).round());
    let (x, y) = (((dw - w) / 2.0).round(), ((dh - h) / 2.0).round());
    (x as i32, y as i32, (x + w) as i32, (y + h) as i32)
}
/// Move slowly through a picture: `t` in seconds. The result always lies inside `p`.
pub fn drift(p: Part, t: f32) -> Part {
    let z = 0.90 + 0.04 * (t * 0.043).cos();
    let (w, h) = ((p.2 - p.0) * z, (p.3 - p.1) * z);
    let x = p.0 + (p.2 - p.0 - w) * (0.5 + 0.5 * (t * 0.031).sin());
    let y = p.1 + (p.3 - p.1 - h) * (0.5 + 0.5 * (t * 0.023 + 1.0).sin());
    (x, y, x + w, y + h)
}
/// How big a scene is drawn on a screen: by its own scale, but never more than `most` pixels.
pub fn reduced(screen: (u32, u32), scale: f32, most: u32) -> (u32, u32) {
    let (w, h) = (screen.0.max(1) as f32, screen.1.max(1) as f32);
    let k = scale.clamp(0.1, 1.0).min((most as f32 / (w * h)).sqrt());
    (((w * k).round() as u32).max(8), ((h * k).round() as u32).max(8))
}

/// The size a video is worth unpacking to: its own, or less when the screen is smaller.
pub fn enough(src: (u32, u32), screen: (u32, u32)) -> (u32, u32) {
    let (w, h) = (src.0.max(1) as f32, src.1.max(1) as f32);
    let k = (screen.0 as f32 / w).max(screen.1 as f32 / h).min(1.0);
    (((w * k).ceil() as u32).max(2), ((h * k).ceil() as u32).max(2))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video,
    Gif,
    Picture,
}
pub const VIDEOS: [&str; 7] = ["mp4", "m4v", "mov", "webm", "mkv", "avi", "wmv"];
pub const PICTURES: [&str; 7] = ["jpg", "jpeg", "png", "webp", "bmp", "heic", "jxl"];
pub fn kind(path: &str) -> Option<Kind> {
    let e = path.rsplit_once('.')?.1.to_lowercase();
    if e == "gif" {
        Some(Kind::Gif)
    } else if VIDEOS.contains(&e.as_str()) {
        Some(Kind::Video)
    } else if PICTURES.contains(&e.as_str()) {
        Some(Kind::Picture)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn covering() {
        assert_eq!(cover((1920, 1200), (2560, 1600)), (0.0, 0.0, 1.0, 1.0));
        let p = cover((3200, 1000), (1600, 1000));
        assert_eq!(p, (0.25, 0.0, 0.75, 1.0));
        let p = cover((1000, 2000), (1000, 1000));
        assert_eq!(p, (0.0, 0.25, 1.0, 0.75));
        assert!(cover((0, 0), (0, 0)).2 <= 1.0);
    }
    #[test]
    fn containing() {
        assert_eq!(contain((1920, 1080), (2560, 1600)), (0, 80, 2560, 1520));
        assert_eq!(contain((100, 200), (400, 400)), (100, 0, 300, 400));
    }
    #[test]
    fn drifting_stays_inside() {
        let p = cover((3000, 1000), (1600, 1000));
        let mut last = drift(p, 0.0);
        for i in 1..20000 {
            let d = drift(p, i as f32 / 30.0);
            assert!(d.0 >= p.0 - 1e-5 && d.1 >= p.1 - 1e-5 && d.2 <= p.2 + 1e-5 && d.3 <= p.3 + 1e-5);
            assert!((d.0 - last.0).abs() < 1e-3);
            last = d;
        }
    }
    #[test]
    fn scenes_are_drawn_small() {
        assert_eq!(reduced((2560, 1600), 0.5, 2_000_000), (1280, 800));
        let (w, h) = reduced((3840, 2160), 1.0, 1_000_000);
        assert!(w * h <= 1_002_000 && (w as f32 / h as f32 - 16.0 / 9.0).abs() < 0.01);
    }
    #[test]
    fn videos_are_unpacked_no_bigger_than_needed() {
        assert_eq!(enough((1920, 1080), (2560, 1600)), (1920, 1080));
        assert_eq!(enough((3840, 2160), (1920, 1080)), (1920, 1080));
        assert_eq!(enough((4000, 1000), (1000, 500)), (2000, 500));
    }
    #[test]
    fn kinds() {
        assert_eq!(kind(r"C:\a.b\Sea.MP4"), Some(Kind::Video));
        assert_eq!(kind("x.gif"), Some(Kind::Gif));
        assert_eq!(kind("x.webp"), Some(Kind::Picture));
        assert_eq!(kind("x.exe"), None);
        assert_eq!(kind("x"), None);
    }
}
