//! The small windows in the corner: may these files come in, is this the same code; and the drop target.
use crate::state::{Shared, Stage};
use crate::words::{bytes, code, files};
use lh_kit::{icons, rect, Cx, Rect, Ui, View, WinId};
use std::time::Duration;

/// A click meant for what was there before must not answer a question that just appeared.
const CALM: Duration = Duration::from_millis(600);

pub struct Popup {
    s: Shared,
    /// None: pairing.
    id: Option<u64>,
    born: Option<std::time::Instant>,
}
impl Popup {
    pub fn incoming(s: Shared, id: u64) -> Popup {
        Popup { s, id: Some(id), born: None }
    }
    pub fn pairing(s: Shared) -> Popup {
        Popup { s, id: None, born: None }
    }
    /// Two buttons at the bottom right; the second is the one that says yes.
    fn buttons(&mut self, ui: &mut Ui, r: Rect, no: &str, yes: &str) -> Option<bool> {
        let born = *self.born.get_or_insert(ui.now);
        let early = ui.now.duration_since(born) < CALM && !ui.cx.still();
        if early {
            ui.again(CALM);
        }
        let c = r.columns(2, 8.0);
        let (n, y) = (ui.button("no", c[0], no), ui.primary("yes", c[1], yes));
        (!early && (n || y)).then_some(y)
    }
    fn head(ui: &mut Ui, a: Rect, glyph: char, title: &str, about: &str) {
        let b = rect(a.x, a.y, 40.0, 40.0);
        ui.p.fill(b, 12.0, ui.pal.accent.alpha(0.18));
        ui.icon(b, glyph, 18.0, ui.pal.accent);
        ui.text(rect(a.x + 52.0, a.y, a.w - 52.0, 20.0), title, 14.0, 600, ui.pal.text);
        ui.text(rect(a.x + 52.0, a.y + 20.0, a.w - 52.0, 18.0), about, 12.5, 400, ui.pal.dim);
    }
    fn pair(&mut self, ui: &mut Ui, mut a: Rect) {
        let Some((name, digits, said)) = self.s.borrow().pair.as_ref().map(|p| (p.name.clone(), p.code.clone(), p.said)) else { return };
        Popup::head(ui, a.cut_top(40.0), icons::LINK, &format!("Pair with {name}"), if said { "Now confirm it on the other device." } else { "Does it show the same code?" });
        let b = a.cut_bottom(34.0);
        if said {
            ui.text_center(a, &code(&digits), 30.0, 600, ui.pal.dim);
            if ui.button("hide", b, "Hide") {
                close(ui);
            }
            return;
        }
        ui.text_center(a, &code(&digits), 30.0, 600, ui.pal.text);
        if let Some(yes) = self.buttons(ui, b, "No", "Same code") {
            self.s.borrow_mut().answer_pair(yes);
            if !yes {
                close(ui);
            }
        }
    }
    fn files(&mut self, ui: &mut Ui, mut a: Rect, id: u64) {
        let mut s = self.s.borrow_mut();
        let Some(m) = s.get(id) else { return close(ui) };
        let glyph = if matches!(m.link, crate::state::Link::Phone(_) | crate::state::Link::Quick(_)) { icons::PHONE } else { icons::PC };
        let (who, what, stage) = (m.who.clone(), m.what.clone(), m.stage.clone());
        let (n, done, total, bps, since, to) = (m.files, m.done, m.total, m.rate.bps, m.since, m.paths.first().cloned());
        let paired = m.paired;
        let pin = m.code.clone().map(|c| format!(", code {c}")).unwrap_or_default();
        drop(s);
        let size = format!("{}, {}", files(n), bytes(total));
        let top = a.cut_top(40.0);
        let foot = a.cut_bottom(34.0);
        let line = rect(a.x, a.y + 14.0, a.w, 20.0);
        let small = rect(a.x, a.y + 34.0, a.w, 18.0);
        match stage {
            Stage::Asking(_) => {
                Popup::head(ui, top, glyph, &who, if paired { "Paired. Wants to send you" } else { "Wants to send you" });
                ui.label(line, &what);
                ui.dim(small, &if total > 0 { format!("{size}{pin}") } else { pin.trim_start_matches(", c").replacen("ode", "Code", 1) });
                if let Some(yes) = self.buttons(ui, foot, "Decline", "Accept") {
                    self.s.borrow_mut().answer(id, yes);
                    if !yes {
                        close(ui);
                    }
                }
            }
            Stage::Going | Stage::Waiting => {
                Popup::head(ui, top, glyph, &what, &format!("From {who}"));
                let v = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                let v = ui.spring("bar", v, ui.look.motion.feedback());
                ui.progress(rect(a.x, a.y + 18.0, a.w, 6.0), v);
                ui.dim(rect(a.x, a.y + 30.0, a.w, 18.0), &format!("{} of {}", bytes(done), bytes(total)));
                if bps > 0.0 {
                    ui.text_right(rect(a.x, a.y + 30.0, a.w, 18.0), &format!("{}/s", bytes(bps as u64)), 12.5, 400, ui.pal.dim);
                }
                let c = foot.columns(2, 8.0);
                if ui.button("stop", c[0], "Cancel") {
                    self.s.borrow_mut().cancel(id);
                }
                if ui.button("hide", c[1], "Hide") {
                    close(ui);
                }
            }
            Stage::Done => {
                Popup::head(ui, top, icons::CHECK, &what, &format!("From {who}, {}", bytes(total)));
                if let Some(d) = to.as_ref().and_then(|p| p.parent()) {
                    ui.dim(rect(a.x, a.y + 16.0, a.w, 18.0), &format!("Saved in {}", d.display()));
                }
                let c = foot.columns(2, 8.0);
                if ui.button("close", c[0], "Close") {
                    close(ui);
                }
                if ui.primary("show", c[1], "Show in folder") {
                    if let Some(p) = &to {
                        lh_os::util::reveal(&p.to_string_lossy());
                    }
                    close(ui);
                }
                self.fade(ui, since, 12);
            }
            Stage::Failed(e) => {
                Popup::head(ui, top, icons::WARNING, &what, &format!("From {who}"));
                ui.text_wrap(rect(a.x, a.y + 10.0, a.w, 40.0), &e, 12.5, 400, ui.pal.bad);
                if ui.button("close", foot, "Close") {
                    close(ui);
                }
                self.fade(ui, since, 20);
            }
            Stage::Cancelled => close(ui),
        }
    }
    /// Go away after a while, but not under the pointer.
    fn fade(&self, ui: &mut Ui, since: std::time::Instant, secs: u64) {
        let (age, all) = (ui.now.duration_since(since), Duration::from_secs(secs));
        let a = ui.area();
        if ui.pointer(a).is_some() {
            ui.again(Duration::from_secs(2));
        } else if age >= all {
            close(ui);
        } else {
            ui.again(all - age);
        }
    }
}
fn close(ui: &Ui) {
    if let Some(w) = ui.cx.this() {
        ui.cx.close(w);
    }
}
impl View for Popup {
    fn ui(&mut self, ui: &mut Ui) {
        let a = ui.area();
        ui.caption(a);
        let t = ui.enter("in");
        ui.slide(t, 0.0, 10.0, |ui| match self.id {
            Some(id) => self.files(ui, a.inset(16.0, 16.0), id),
            None => self.pair(ui, a.inset(16.0, 16.0)),
        });
    }
    fn closed(&mut self, _: &Cx) {
        let Ok(mut s) = self.s.try_borrow_mut() else { return };
        match self.id {
            Some(id) => {
                // Closed without an answer: that is a no.
                s.answer(id, false);
                if let Some(m) = s.get(id) {
                    m.win = None;
                }
            }
            None if s.pair.as_ref().is_some_and(|p| !p.said) => s.answer_pair(false),
            None => {}
        }
    }
}

/// A small place on the desktop to drop files on.
pub struct Target {
    pub s: Shared,
}
pub const TARGET: f32 = 116.0;
impl Target {
    pub fn open(s: &Shared, cx: &Cx) -> WinId {
        use lh_kit::{Kind, Place, Spec};
        let at = s.borrow().set.target_at.or_else(|| {
            let m = lh_os::util::monitors().into_iter().next()?;
            let k = m.scale;
            Some((m.x + m.w - ((TARGET + 16.0) * k) as i32, m.y + (m.h - (TARGET * k) as i32) / 2))
        });
        let spec = Spec::new(Kind::Popup, "Lighthouse", TARGET, TARGET).at(at.map_or(Place::Center, |a| Place::At(a.0, a.1))).quiet();
        cx.open(spec, Box::new(Target { s: s.clone() }))
    }
}
impl View for Target {
    fn ui(&mut self, ui: &mut Ui) {
        let a = ui.area();
        ui.caption(a);
        let over = ui.dragged_over(a);
        let t = ui.spring("over", over as u8 as f32, ui.look.motion.bounce());
        let r = a.inset(8.0 + 2.0 * t, 8.0 + 2.0 * t);
        ui.p.stroke(r, 10.0, 1.5, ui.pal.line.mix(ui.pal.accent, t.clamp(0.0, 1.0)));
        ui.icon(rect(a.x, a.y + 26.0, a.w, 32.0), icons::SEND, 22.0 + 4.0 * t, if over { ui.pal.accent } else { ui.pal.dim });
        ui.text_center(rect(a.x, a.y + 66.0, a.w, 20.0), "Drop to send", 12.5, 500, ui.pal.text);
        let v = ui.dropped(a);
        if !v.is_empty() {
            self.s.borrow_mut().pending = v;
            ui.cx.show_main(Some("share"));
        }
    }
    fn moved(&mut self, cx: &Cx, x: i32, y: i32) {
        let mut s = self.s.borrow_mut();
        s.set.target_at = Some((x, y));
        s.save(cx);
    }
    fn closed(&mut self, _: &Cx) {
        if let Ok(mut s) = self.s.try_borrow_mut() {
            s.target = None;
        }
    }
}
