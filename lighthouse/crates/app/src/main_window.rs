//! The main window: the tools on the left, the page of one of them on the right.
use lh_kit::{icons, rect, Kind, Spec, Ui, View};

const RAIL: f32 = 188.0;
const TOP: f32 = 48.0;

pub fn make() -> (Spec, Box<dyn View>) {
    (Spec::new(Kind::Main, lh_kit::app::name(), 980.0, 660.0).min(820.0, 560.0), Box::new(Main::default()))
}

#[derive(Default)]
pub struct Main {
    page: Option<usize>,
}

impl View for Main {
    fn ui(&mut self, ui: &mut Ui) {
        let a = ui.area();
        ui.caption(rect(0.0, 0.0, a.w, TOP));
        ui.caption(rect(0.0, 0.0, RAIL, a.h));
        let cx = ui.cx.clone();
        let tools = cx.module_ids();
        let at = cx.page().unwrap_or(0).min(tools.len() - 1);
        if self.page != Some(at) {
            self.page = Some(at);
            ui.forget(("page", at));
        }

        ui.icon(rect(14.0, 12.0, 24.0, 24.0), icons::LIGHTBULB, 16.0, ui.pal.accent);
        ui.text(rect(46.0, 12.0, 130.0, 24.0), lh_kit::app::name(), 14.0, 600, ui.pal.text);
        // The mark beside the chosen tool slides to it. Settings sit at the bottom.
        let y = |i: usize| if i + 1 == tools.len() { a.h - 52.0 } else { TOP + 12.0 + i as f32 * 42.0 };
        let mark = ui.spring("mark", y(at), ui.look.motion.follow());
        for (i, (id, title, glyph)) in tools.iter().enumerate() {
            let r = rect(10.0, y(i), RAIL - 20.0, 38.0);
            if ui.row(("tool", *id), r, i == at).clicked {
                cx.show_main(Some(id));
            }
            let t = ui.anim(("lit", *id), (i == at) as u8 as f32);
            let col = ui.pal.dim.mix(ui.pal.accent, t);
            ui.icon(rect(r.x + 8.0, r.y, 26.0, r.h), *glyph, 16.0, col);
            let col = ui.pal.dim.mix(ui.pal.text, t);
            ui.text(rect(r.x + 42.0, r.y, r.w - 48.0, r.h), title, 13.5, if i == at { 600 } else { 400 }, col);
        }
        ui.p.fill(rect(10.0, mark + 11.0, 3.0, 16.0), 1.5, ui.pal.accent);

        if ui.icon_button("close", rect(a.w - 44.0, 8.0, 34.0, 32.0), icons::CLOSE, "") {
            cx.this().inspect(|w| cx.close(*w));
        }
        if ui.icon_button("minimize", rect(a.w - 82.0, 8.0, 34.0, 32.0), icons::MINIMIZE, "") {
            if let Some(h) = cx.this().and_then(|w| cx.handle(w)) {
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(h, windows::Win32::UI::WindowsAndMessaging::SW_MINIMIZE);
                }
            }
        }
        ui.text(rect(RAIL + 16.0, 10.0, a.w - RAIL - 120.0, 30.0), tools[at].1, 20.0, 600, ui.pal.text);

        let page = rect(RAIL + 16.0, TOP + 8.0, a.w - RAIL - 32.0, a.h - TOP - 24.0);
        let t = ui.enter(("page", at));
        ui.slide(t, 0.0, 14.0, |ui| {
            ui.within(page, |ui| {
                ui.scoped(tools[at].0, |ui| cx.with(at, |m| m.page(ui)));
            });
        });
    }
}
