//! Lighthouse: five small tools in one program.
#![cfg_attr(not(test), windows_subsystem = "windows")]
#[cfg(windows)]
mod main_window;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod shot;

#[cfg(windows)]
fn modules() -> Vec<Box<dyn lh_kit::Module>> {
    vec![
        Box::new(lh_net::Net::default()),
        Box::new(lh_find::Find::default()),
        Box::new(lh_widgets::Widgets::default()),
        Box::new(lh_share::Share::default()),
        Box::new(lh_walls::Walls::default()),
        Box::new(settings::Settings::default()),
    ]
}

#[cfg(windows)]
fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--net-helper") {
        lh_os::util::end(!lh_net::helper(&args[1..]) as u32);
    }
    if args.first().is_some_and(|a| a == "--share-helper") {
        lh_os::util::end(!lh_share::helper(&args[1..]) as u32);
    }
    std::panic::set_hook(Box::new(|p| {
        // The first one tells what went wrong; those after it only follow from it.
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let t = format!("{} {p}\n{}", env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
            eprintln!("{t}");
            lh_kit::store::write(&lh_kit::store::dir().join("crash.txt"), t.as_bytes());
        });
    }));
    if args.first().is_some_and(|a| a == "--shot") {
        if let Err(e) = shot::run(&args[1..], modules()) {
            eprintln!("{e}");
            lh_os::util::end(1);
        }
        lh_os::util::end(0);
    }
    if args.first().is_some_and(|a| a == "--in-cove") {
        args.remove(0);
        lh_kit::app::belong_to_cove();
        if args.is_empty() {
            args.push("--tray".into());
        }
    }
    if lh_kit::app::send(&args) || args.first().is_some_and(|a| a == "--quit") {
        return;
    }
    if let Err(e) = lh_kit::run(modules(), main_window::make, args) {
        lh_kit::store::write(&lh_kit::store::dir().join("crash.txt"), format!("could not start: {e}").as_bytes());
    }
}
#[cfg(not(windows))]
fn main() {
    println!("Lighthouse is for Windows.");
}
