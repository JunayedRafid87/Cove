//! Cove's tools: network monitor, launcher, desktop widgets, sharing and live wallpapers.
//!
//! They are a program of their own (Lighthouse) that lies beside this one and is started with it. It has no icon and no start with
//! Windows of its own there, and stays while Cove is in the notification area, so closing a window leaves widgets and wallpaper be.
//! WHY a second process: the tools draw on the desktop and hold global keys with a small interface of their own; in this process they
//! would share its memory and its crashes. A copy of Cove without that program shows nothing of them.

use std::path::PathBuf;

/// The tools' pages: the name the program knows, the label.
pub const PAGES: [(&str, &str); 5] =
    [("net", "Network"), ("find", "Search"), ("widgets", "Widgets"), ("share", "Share"), ("walls", "Wallpapers")];

const PROGRAM: &str = "lighthouse.exe";
/// Tells the program that it belongs to Cove; what follows is for the copy that runs, which it starts if there is none.
const IN_COVE: &str = "--in-cove";

fn program() -> Option<PathBuf> {
    static AT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    AT.get_or_init(|| std::env::current_exe().ok().map(|e| e.with_file_name(PROGRAM)).filter(|p| cfg!(windows) && p.is_file())).clone()
}

pub fn here() -> bool {
    program().is_some()
}

fn run(args: &[&str]) {
    let Some(exe) = program() else { return };
    if let Err(e) = std::process::Command::new(exe).args(args).spawn() {
        log::warn!("tools: {e}");
    }
}

/// With Cove's own start. A start with Windows that the tools had on their own becomes Cove's.
pub fn start() {
    let Some(exe) = program() else { return };
    std::thread::spawn(move || {
        const ALONE: &str = "Lighthouse";
        if rf_win::dialogs::starts_with_windows_as(ALONE) {
            let mine = std::env::current_exe().map(|e| rf_win::package::launch_path(&e));
            match mine.map(|mine| rf_win::dialogs::set_start_with_windows(&mine, true)) {
                Ok(Ok(())) => {
                    let _ = rf_win::dialogs::set_start_with_windows_as(ALONE, &exe, &[], false);
                }
                other => log::warn!("tools: start with Windows: {other:?}"),
            }
        }
        run(&[IN_COVE]);
    });
}

/// Opens their window, at `page` or where it was; "find" opens the launcher.
pub fn open(page: Option<&str>) {
    match page {
        // (the launcher itself, not its settings)
        Some("find") => run(&[IN_COVE, "find", "toggle"]),
        Some(page) => run(&[IN_COVE, page]),
        None => run(&[IN_COVE, "open"]),
    }
}

/// With Cove's own end.
pub fn stop() {
    run(&["--quit"]);
}
