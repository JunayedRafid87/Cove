//! Small pictures for the page.
use crate::fit::{self, Kind};
use crate::gpu::{Gpu, START};
use crate::scene::{self, Scene};
use lh_os::image::{self, Pixels};
use windows::core::*;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::UI::Shell::*;

const W: u32 = 480;
const H: u32 = 300;

/// The scenes of ours come with theirs.
pub fn own(id: &str) -> Option<Pixels> {
    let b: &[u8] = match id {
        "lighthouse" => include_bytes!("../assets/lighthouse.jpg"),
        "aurora" => include_bytes!("../assets/aurora.jpg"),
        "rain" => include_bytes!("../assets/rain.jpg"),
        "stars" => include_bytes!("../assets/stars.jpg"),
        "flow" => include_bytes!("../assets/flow.jpg"),
        "fireflies" => include_bytes!("../assets/fireflies.jpg"),
        _ => return None,
    };
    image::decode(b, 0).ok()
}
/// A scene somebody wrote. Drawn on the processor once, then kept.
pub fn of_scene(s: &Scene) -> std::result::Result<Pixels, String> {
    let key = lh_os::util::sha256(scene::program(s).as_bytes());
    let file = crate::desk::folder().join("thumbs").join(format!("{}.png", &key[..key.len().min(24)]));
    if let Ok(p) = image::load(&file.to_string_lossy(), 0) {
        return Ok(p);
    }
    let p = Gpu::new(false).map_err(|e| e.message())?.shoot(s, W, H, START, [0.91, 0.58, 0.35])?;
    let _ = file.parent().map(std::fs::create_dir_all);
    let _ = image::save_png(&file, &p);
    Ok(p)
}
pub fn of_file(path: &str) -> Option<Pixels> {
    let shell = |only: bool| unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let b = f.GetImage(SIZE { cx: W as i32, cy: W as i32 }, SIIGBF_RESIZETOFIT | if only { SIIGBF_THUMBNAILONLY } else { SIIGBF_BIGGERSIZEOK }).ok()?;
        let p = image::from_hbitmap(b);
        let _ = DeleteObject(b.into());
        p
    };
    let mut p = match fit::kind(path)? {
        Kind::Video => shell(true),
        _ => image::load(path, W).ok(),
    }?;
    p.bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
    Some(p)
}
/// Made-up pictures for the demonstration.
pub fn gradient(top: u32, bottom: u32, sun: (f32, f32)) -> Pixels {
    let c = |v: u32, i: u32| (v >> (8 * i) & 255) as f32;
    let mut bgra = Vec::with_capacity((W * H * 4) as usize);
    for y in 0..H {
        for x in 0..W {
            let t = y as f32 / H as f32;
            let d = ((x as f32 / W as f32 - sun.0) * 1.6).hypot(t - sun.1);
            let light = (-d * d * 90.0).exp() * 0.85 + (-d * 4.0).exp() * 0.35;
            let hill = 0.70 + 0.06 * (x as f32 / 61.0).sin() + 0.03 * (x as f32 / 23.0).cos();
            let dark = if t > hill { 0.42 } else { 1.0 };
            bgra.extend((0..3).map(|i| ((c(top, i) * (1.0 - t) + c(bottom, i) * t + 255.0 * light) * dark).min(255.0) as u8));
            bgra.push(255);
        }
    }
    Pixels { w: W, h: H, bgra }
}
