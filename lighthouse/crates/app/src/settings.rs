//! What concerns all tools: the look, starting with Windows.
use lh_kit::app::Style;
use lh_kit::{icons, rect, rgb, store, Color, Cx, Module, Ui};
use lh_os::util::{reg_delete, reg_set_text, reg_text};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Offered next to the colour of the wallpaper.
const COLOURS: [u32; 7] = [0xe8955a, 0xe0607e, 0xa97be8, 0x6d8cf0, 0x45b4d8, 0x4fbf8b, 0xd9b44a];

#[derive(Default)]
pub struct Settings {
    style: Style,
    autostart: bool,
}
impl Module for Settings {
    fn id(&self) -> &'static str {
        "settings"
    }
    fn title(&self) -> &'static str {
        "Settings"
    }
    fn icon(&self) -> char {
        icons::SETTINGS
    }
    fn start(&mut self, _: &Cx) {
        self.style = store::load("style");
        if lh_kit::app::in_cove() {
            // Cove starts it, and has the switch for its own start with Windows.
            reg_delete(HKEY_CURRENT_USER, RUN, lh_kit::APP);
        }
        self.autostart = reg_text(HKEY_CURRENT_USER, RUN, lh_kit::APP).is_some();
    }
    fn page(&mut self, ui: &mut Ui) {
        let mut a = ui.area();
        a.w = a.w.min(640.0);
        let mut changed = false;
        if !lh_kit::app::in_cove() && ui.switch_row("auto", a.cut_top(60.0), "Start with Windows", "Needed for the launcher shortcut, widgets and wallpapers to be there after a restart.", &mut self.autostart) && !ui.cx.still() {
            if self.autostart {
                let exe = std::env::current_exe().unwrap_or_default();
                let _ = reg_set_text(HKEY_CURRENT_USER, RUN, lh_kit::APP, &format!("\"{}\" --tray", exe.display()));
            } else {
                reg_delete(HKEY_CURRENT_USER, RUN, lh_kit::APP);
            }
        }
        if !lh_kit::app::in_cove() {
            a.cut_top(24.0);
        }
        ui.heading(a.cut_top(24.0), "Look");
        a.cut_top(8.0);
        let line = |ui: &mut Ui, a: &mut lh_kit::Rect, title: &str, about: &str| {
            let r = a.cut_top(60.0);
            a.cut_top(8.0);
            ui.card(r);
            ui.titled(rect(r.x + 16.0, r.y, r.w * 0.5, r.h), title, about);
            rect(r.x + r.w * 0.5 + 16.0, r.cy() - 16.0, r.w * 0.5 - 32.0, 32.0)
        };
        let r = line(ui, &mut a, "Theme", "");
        let mut i = ["", "dark", "light"].iter().position(|t| *t == self.style.theme).unwrap_or(0);
        if ui.segmented("theme", r, &["Windows", "Dark", "Light"], &mut i) {
            self.style.theme = ["", "dark", "light"][i].into();
            changed = true;
        }
        let r = line(ui, &mut a, "Glass", "How much of what is behind shows through");
        let mut v = 1.0 - (self.style.glass - 0.3) / 0.65;
        if ui.slider("glass", r, &mut v) {
            self.style.glass = 0.3 + (1.0 - v) * 0.65;
            changed = true;
        }
        let r = line(ui, &mut a, "Colour", "Taken from the wallpaper, or one of these");
        for (i, c) in std::iter::once(None).chain(COLOURS.map(Some)).enumerate() {
            let b = rect(r.right() - (8 - i) as f32 * 32.0, r.y + 2.0, 28.0, 28.0);
            let hex = c.map_or(String::new(), |c| rgb(c).hex());
            let on = self.style.accent == hex;
            let k = ui.spring(("dot", i), if on { 11.0 } else { 9.0 }, ui.look.motion.bounce());
            match c {
                Some(c) => ui.p.circle(b.cx(), b.cy(), k, rgb(c)),
                None => ui.icon(b, icons::PICTURE, 16.0, if on { ui.pal.accent } else { ui.pal.dim }),
            }
            if on {
                ui.p.stroke(b, 14.0, 1.5, ui.pal.text.alpha(0.7));
            }
            if ui.click(("colour", i), b).clicked {
                self.style.accent = hex;
                changed = true;
            }
        }
        if ui.switch_row("anim", a.cut_top(60.0), "Animations", "Follows Windows too: off there means off here.", &mut self.style.animations) {
            changed = true;
        }
        if changed && !ui.cx.still() {
            store::save("style", &self.style);
            ui.cx.restyle();
        }
        a.cut_top(24.0);
        let col: Color = ui.pal.faint;
        ui.text(a.cut_top(18.0), &format!("Lighthouse {} · free software under the GPL 3.0, with parts from Islet and Smooth", env!("CARGO_PKG_VERSION")), 12.0, 400, col);
    }
}
