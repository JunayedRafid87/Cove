//! `lighthouse --shot <what> <out.png> [scale]`: pictures of pages and windows with made-up data.
//! `what` is the id of a tool, or `id:name` for one of its other windows, or `all` with a folder as `out`.
use crate::main_window::Main;
use lh_kit::{app, Module, View};
use std::path::Path;

pub fn run(args: &[String], modules: Vec<Box<dyn Module>>) -> windows::core::Result<()> {
    let what = args.first().map_or("all", |s| s);
    let out = args.get(1).map_or("shots", |s| s);
    let scale = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.5);
    let cx = app::still(modules)?;
    let all = what == "all";
    if all {
        let _ = std::fs::create_dir_all(out);
    }
    let file = |name: &str| if all { Path::new(out).join(format!("{}.png", name.replace(':', "-"))) } else { out.into() };
    for (i, (id, ..)) in cx.module_ids().into_iter().enumerate() {
        if all || what == id {
            app::set_page(&cx, i);
            let p = app::picture(&cx, &mut Main::default(), true, 980.0, 660.0, scale)?;
            lh_os::image::save_png(&file(id), &p)?;
        }
        let others: Vec<(String, (f32, f32), Box<dyn View>)> = cx.with(i, |m| m.shots()).unwrap_or_default();
        for (name, (w, h), mut v) in others {
            let name = format!("{id}:{name}");
            if all || what == name {
                let p = app::picture(&cx, &mut *v, true, w, h, scale)?;
                lh_os::image::save_png(&file(&name), &p)?;
            }
        }
    }
    Ok(())
}
