//! The page: devices and transfers on the left, the phone on the right.
use crate::gate::Gate;
use crate::os;
use crate::popup::Target;
use crate::state::{last, Ev, For, Move, Net, Shared, Stage, State};
use crate::words::{bytes, files, names, plain};
use lh_kit::{icons, rect, Rect, TextStyle, Ui, View};
use std::path::PathBuf;
use std::time::Duration;

const ROW: f32 = 58.0;

/// The page as a window of its own, for pictures.
pub struct Alone(pub Shared);
impl View for Alone {
    fn ui(&mut self, ui: &mut Ui) {
        let a = ui.area().inset(12.0, 12.0);
        ui.within(a, |ui| draw(&self.0, ui));
    }
}

/// What a click asks for. Done after drawing, when nothing is borrowed any more.
enum Do {
    On,
    Off,
    Everyone(bool),
    Look,
    Options(bool),
    Pick(For, bool),
    Send(String, Vec<String>),
    Up(Vec<String>),
    Down(Option<PathBuf>),
    Pending(Vec<String>),
    Pair(String),
    DeviceMenu(String),
    Phone(bool),
    Allow,
    FirewallSettings,
    AddressMenu,
    CopyAddress,
    Cancel(u64),
    Show(PathBuf),
    Drop(Option<u64>),
    Renew,
    SendTo(bool),
    Target(bool),
    Quick(bool),
    Forget(String),
}

pub fn draw(sh: &Shared, ui: &mut Ui) {
    let mut todo = vec![];
    {
        let mut s = sh.borrow_mut();
        let s = &mut *s;
        if !ui.cx.still() && (s.phone_on || s.net != Net::Off) {
            s.watch_gate();
            ui.again(Duration::from_secs(if s.gate == Gate::Open { 30 } else { 4 }) + Duration::from_millis(50));
        }
        s.calm_phones();
        if s.options {
            options(s, ui, &mut todo);
        } else {
            let mut a = ui.area();
            let right = a.cut_right((a.w * 0.37).clamp(232.0, 280.0));
            a.cut_right(16.0);
            phone(s, ui, right, &mut todo);
            left(s, ui, a, &mut todo);
        }
    }
    for d in todo {
        act(sh, ui, d);
        ui.redraw();
    }
}

fn act(sh: &Shared, ui: &mut Ui, d: Do) {
    let cx = ui.cx.clone();
    if cx.still() {
        return;
    }
    match d {
        // A menu runs Windows' own loop, and other things happen meanwhile: nothing may be borrowed.
        Do::DeviceMenu(id) => {
            let paired = sh.borrow().peers.iter().find(|p| p.id == id).is_some_and(|p| p.trusted);
            match cx.menu(&[Some("Send files…"), Some("Send a folder…"), None, Some(if paired { "Unpair" } else { "Pair…" })]) {
                Some(0) => act(sh, ui, Do::Pick(For::Device(id), false)),
                Some(1) => act(sh, ui, Do::Pick(For::Device(id), true)),
                Some(3) if paired => sh.borrow_mut().forget(&id),
                Some(3) => sh.borrow_mut().start_pairing(&id),
                _ => {}
            }
        }
        Do::AddressMenu => {
            let (v, at) = sh.borrow().phone.as_ref().map(|p| (p.addresses.clone(), p.at)).unwrap_or_default();
            let names: Vec<String> = v.iter().map(|a| format!("{}{} ({})", if Some(a.0) == at { "✓ " } else { "" }, a.1, a.0)).collect();
            if let Some(i) = cx.menu(&names.iter().map(|n| Some(n.as_str())).collect::<Vec<_>>()) {
                let mut s = sh.borrow_mut();
                s.phone_off(&cx);
                s.phone_on(Some(v[i].0));
            }
        }
        Do::Pick(to, folder) => {
            let Some(tell) = sh.borrow().tell.clone() else { return };
            let many = !matches!(to, For::Folder);
            cx.pick(folder, many, &[], move |v| tell.say(Ev::Picked(to, v)));
        }
        Do::Target(on) => {
            let old = {
                let mut s = sh.borrow_mut();
                s.set.target = on;
                s.save(&cx);
                s.target.take()
            };
            old.inspect(|w| cx.close(*w));
            if on {
                let w = Target::open(sh, &cx);
                sh.borrow_mut().target = Some(w);
            }
        }
        d => {
            let s = &mut *sh.borrow_mut();
            match d {
                Do::On => {
                    s.set.on = true;
                    s.save(&cx);
                    s.turn_on(true);
                }
                Do::Off => {
                    s.set.on = false;
                    s.save(&cx);
                    s.turn_off(&cx, false);
                }
                Do::Everyone(on) => s.show_to_everyone(on),
                Do::Look => {
                    if let Some(n) = &s.nearby {
                        n.refresh();
                    }
                    s.call_phones();
                }
                Do::Options(on) => {
                    s.options = on;
                    if on {
                        s.in_send_to = os::in_send_to();
                    } else if s.name_told != s.set.name {
                        s.save(&cx);
                        s.renew(&cx);
                    }
                }
                Do::Send(to, v) => {
                    s.pending.clear();
                    s.send(&to, v);
                }
                Do::Up(v) => {
                    s.pending.clear();
                    s.put_up(v);
                }
                Do::Down(p) => s.take_down(p.as_ref()),
                Do::Pending(v) => {
                    if !v.is_empty() {
                        s.call_phones();
                    }
                    s.pending = v;
                }
                Do::Pair(id) => s.start_pairing(&id),
                Do::Phone(true) => s.phone_on(None),
                Do::Allow => s.open_gate(),
                Do::FirewallSettings => {
                    lh_os::util::open("windowsdefender://network");
                }
                Do::Phone(false) => s.phone_off(&cx),
                Do::CopyAddress => {
                    if let Some(p) = &s.phone {
                        lh_kit::app::copy_text(&p.url);
                        s.say("The address is copied.", false);
                    }
                }
                Do::Cancel(id) => s.cancel(id),
                Do::Show(p) => lh_os::util::reveal(&p.to_string_lossy()),
                Do::Drop(id) => s.moves.retain(|m| m.live() || id.is_some_and(|i| i != m.id)),
                Do::Renew => {
                    s.save(&cx);
                    s.renew(&cx);
                }
                Do::SendTo(on) => {
                    if os::set_send_to(on) {
                        s.in_send_to = on;
                    } else {
                        s.say("Windows did not allow that.", true);
                    }
                }
                Do::Forget(id) => s.forget(&id),
                Do::Quick(on) => {
                    s.set.quick = on;
                    s.save(&cx);
                    s.quick_off(&cx, false);
                    if on && s.net != Net::Off {
                        s.quick_on();
                    }
                }
                _ => {}
            }
        }
    }
}

// ---- the left side ----------------------------------------------------------------------------

fn left(s: &mut State, ui: &mut Ui, mut a: Rect, todo: &mut Vec<Do>) {
    let whole = a;
    bottom(s, ui, &mut a, todo);
    if matches!(s.net, Net::Off | Net::Failed(_)) {
        welcome(s, ui, a, todo);
    } else {
        // Where this PC stands.
        let mut c = a.cut_top(96.0);
        ui.card(c);
        c = c.inset(16.0, 10.0);
        let mut on = true;
        let mut r = c.cut_top(36.0);
        if ui.toggle("on", r.cut_right(48.0), &mut on) {
            todo.push(Do::Off);
        }
        let everyone = s.until.is_some();
        let about = match (&s.net, s.until) {
            (Net::Starting, _) => "Starting…".into(),
            (_, Some(t)) => {
                ui.again(Duration::from_secs(15));
                let left = t.saturating_duration_since(ui.now).as_secs().div_ceil(60).max(1);
                format!("Everyone nearby sees it for {left} more {}", if left == 1 { "minute" } else { "minutes" })
            }
            _ if s.quick.is_some() => "Android phones and paired devices see it".into(),
            _ => "Only paired devices see it".into(),
        };
        ui.titled(r, &s.set.shown_name(), &about);
        c.cut_top(8.0);
        let mut i = !everyone as usize;
        if ui.segmented("seen", c, &["Everyone, 10 minutes", "Paired only"], &mut i) {
            todo.push(Do::Everyone(i == 0));
        }
        // The phone card says it too, so once is enough.
        if s.gate == Gate::Shut && !s.phone_on {
            a.cut_top(12.0);
            let c = a.cut_top(60.0);
            ui.card(c);
            let mut r = c.inset(16.0, 0.0);
            let w = ui.button_width("Allow").max(76.0);
            let b = r.cut_right(w).center(w, 32.0);
            r.cut_right(10.0);
            if s.asking {
                ui.dim(b, "Asking…");
            } else if ui.primary("allow", b, "Allow") {
                todo.push(Do::Allow);
            }
            ui.icon(r.cut_left(20.0), icons::SHIELD, 17.0, ui.pal.warn);
            r.cut_left(12.0);
            ui.titled(r, "The firewall keeps devices out", "Let those in your network in");
        }
        a.cut_top(12.0);
        let mut h = a.cut_top(32.0);
        if ui.icon_button("options", h.cut_right(32.0), icons::SETTINGS, "Options") {
            todo.push(Do::Options(true));
        }
        if ui.icon_button("look", h.cut_right(32.0), icons::REFRESH, "Look again") {
            todo.push(Do::Look);
        }
        ui.heading(h, "Devices nearby");
        a.cut_top(4.0);
        list(s, ui, a, todo);
    }
    // What was not dropped on a device waits until one is chosen.
    let v = ui.dropped(whole);
    if !v.is_empty() {
        todo.push(Do::Pending(v));
    }
}

fn welcome(s: &State, ui: &mut Ui, a: Rect, todo: &mut Vec<Do>) {
    ui.card(a);
    if ui.icon_button("options", rect(a.right() - 40.0, a.y + 8.0, 32.0, 32.0), icons::SETTINGS, "Options") {
        todo.push(Do::Options(true));
    }
    let c = a.center((a.w - 48.0).min(340.0), 268.0);
    let over = ui.dragged_over(a);
    let k = ui.spring("lift", over as u8 as f32, ui.look.motion.bounce());
    let b = rect(c.cx() - 32.0, c.y - 4.0 * k, 64.0, 64.0);
    ui.p.fill(b, 20.0, ui.pal.accent.alpha(0.16 + 0.1 * k.clamp(0.0, 1.0)));
    ui.icon(b, icons::SEND, 26.0, ui.pal.accent);
    ui.text_center(rect(c.x, c.y + 80.0, c.w, 24.0), "Send files to phones and PCs", 16.0, 600, ui.pal.text);
    let (about, col): (&str, _) = match &s.net {
        Net::Failed(e) => {
            ui.tip(rect(c.x, c.y + 108.0, c.w, 40.0), &plain(e));
            ("Windows did not let Lighthouse use the network. Another program may be in the way.", ui.pal.bad)
        }
        _ => ("Android phones use their own Quick Share, PCs use Cove, all in the same Wi-Fi. No account, no cloud.", ui.pal.dim),
    };
    middle(ui, rect(c.x, c.y + 108.0, c.w, 40.0), about, 13.0, col);
    if ui.primary("on", rect(c.cx() - 70.0, c.y + 160.0, 140.0, 36.0), if s.net == Net::Off { "Turn on" } else { "Try again" }) {
        todo.push(Do::On);
    }
    middle(ui, rect(c.x, c.y + 212.0, c.w, 40.0), "If Windows Firewall is in the way, you can allow it here afterwards.", 12.0, ui.pal.faint);
}
fn middle(ui: &mut Ui, r: Rect, s: &str, size: f32, color: lh_kit::Color) {
    ui.p.text(s, r, TextStyle { size, weight: 400, align: lh_kit::Align::Center, color, wrap: true });
}

/// Files that wait for a device, and what there is to say.
fn bottom(s: &mut State, ui: &mut Ui, a: &mut Rect, todo: &mut Vec<Do>) {
    if let Some((text, bad, at)) = s.note.clone() {
        let left = Duration::from_secs(7).saturating_sub(ui.now.saturating_duration_since(at));
        if left.is_zero() {
            s.note = None;
        } else {
            ui.again(left);
            let r = a.cut_bottom(26.0);
            ui.text(r, &text, 12.5, 400, if bad { ui.pal.bad } else { ui.pal.dim });
        }
    }
    if s.pending.is_empty() {
        return;
    }
    let mut r = a.cut_bottom(52.0);
    a.cut_bottom(12.0);
    ui.p.fill(r, lh_kit::ui::CARD, ui.pal.accent.alpha(0.16));
    ui.p.stroke(r, lh_kit::ui::CARD, 1.0, ui.pal.accent.alpha(0.5));
    r = r.inset(14.0, 0.0);
    if ui.icon_button("unready", r.cut_right(30.0).center(30.0, 30.0), icons::CANCEL, "Do not send") {
        todo.push(Do::Pending(vec![]));
    }
    ui.icon(r.cut_left(20.0), icons::FILE, 16.0, ui.pal.accent);
    r.cut_left(10.0);
    let v: Vec<String> = s.pending.iter().map(|p| last(p)).collect();
    ui.titled(r, &names(&v), if s.net == Net::On { "Choose a device" } else { "Turn on sharing, or drop them on the phone card" });
}

fn list(s: &State, ui: &mut Ui, a: Rect, todo: &mut Vec<Do>) {
    let devices = s.devices();
    let ready = !s.pending.is_empty();
    let peers = devices.len().max(1) as f32 * (ROW + 6.0) + if devices.is_empty() { 26.0 } else { 0.0 };
    let shown: Vec<&Move> = s.moves.iter().filter(|m| !matches!(m.stage, Stage::Asking(_))).collect();
    let head = if shown.is_empty() { 0.0 } else { 44.0 };
    let high = peers + head + shown.len() as f32 * (ROW + 10.0);
    ui.scroll("list", a, high, |ui, mut c| {
        c.w -= if high > a.h { 12.0 } else { 0.0 };
        if devices.is_empty() {
            let r = c.cut_top(peers - 6.0);
            ui.p.fill(r, lh_kit::ui::CARD, ui.pal.well);
            ui.icon(rect(r.x + 16.0, r.y, 24.0, r.h), icons::WIFI, 20.0, ui.pal.faint);
            ui.label(rect(r.x + 54.0, r.y + 13.0, r.w - 66.0, 20.0), if s.net == Net::Starting { "Starting…" } else { "Looking for devices" });
            ui.text_wrap(rect(r.x + 54.0, r.y + 34.0, r.w - 66.0, 36.0), "On a phone, share with Quick Share, or open its Quick Share screen to receive. On a PC, turn on sharing.", 12.5, 400, ui.pal.dim);
            c.cut_top(6.0);
        }
        for p in &devices {
            let r = c.cut_top(ROW);
            c.cut_top(6.0);
            ui.scoped(&p.id, |ui| {
                ui.card(r);
                let a = ui.row("device", r, false);
                let over = ui.dragged_over(r);
                let t = ui.anim("over", (over || (ready && a.hovered)) as u8 as f32);
                ui.p.fill(r, lh_kit::ui::CARD, ui.pal.accent.alpha(0.14 * t));
                ui.p.stroke(r, lh_kit::ui::CARD, 1.5, ui.pal.accent.alpha(t));
                let mut i = r.inset(12.0, 0.0);
                let b = i.cut_left(36.0).center(36.0, 36.0);
                ui.p.fill(b, 11.0, ui.pal.accent.alpha(0.14));
                ui.icon(b, if p.os == "android" { icons::PHONE } else { icons::PC }, 17.0, ui.pal.accent);
                i.cut_left(12.0);
                let quick = p.id.starts_with("quick:");
                let mut pair = false;
                if ready || over {
                    let g = i.cut_right(24.0);
                    ui.icon(g, icons::SEND, 16.0, ui.pal.accent);
                } else {
                    let g = i.cut_right(32.0).center(32.0, 32.0);
                    if !quick && ui.icon_button("more", g, icons::MORE, "") {
                        todo.push(Do::DeviceMenu(p.id.clone()));
                    }
                    if !p.trusted && !quick {
                        i.cut_right(4.0);
                        let g = i.cut_right(64.0).center(64.0, 30.0);
                        pair = ui.button("pair", g, "Pair");
                    }
                }
                let what = match (p.trusted, s.pairing.as_ref() == Some(&p.id)) {
                    (_, true) => "Asking the device…",
                    (true, _) => "Paired",
                    _ => match p.os.as_str() {
                        "android" | "quick" => "Quick Share",
                        "macos" => "Mac, not paired",
                        "linux" => "Linux PC, not paired",
                        _ => "Not paired",
                    },
                };
                ui.titled(i, &plain(&p.name), what);
                let v = ui.dropped(r);
                if !v.is_empty() {
                    todo.push(Do::Send(p.id.clone(), v));
                } else if pair {
                    todo.push(Do::Pair(p.id.clone()));
                } else if a.right && !quick {
                    todo.push(Do::DeviceMenu(p.id.clone()));
                } else if a.clicked && ready {
                    todo.push(Do::Send(p.id.clone(), s.pending.clone()));
                } else if a.clicked {
                    todo.push(Do::Pick(For::Device(p.id.clone()), false));
                }
            });
        }
        if !shown.is_empty() {
            c.cut_top(6.0);
            let mut h = c.cut_top(32.0);
            if shown.iter().any(|m| !m.live()) {
                let w = ui.button_width("Clear");
                if ui.button("clear", h.cut_right(w).center(w, 26.0), "Clear") {
                    todo.push(Do::Drop(None));
                }
            }
            ui.heading(h, "Transfers");
            c.cut_top(6.0);
        }
        for m in shown {
            let r = c.cut_top(ROW + 4.0);
            c.cut_top(6.0);
            ui.scoped(("move", m.id), |ui| transfer(ui, r, m, todo));
        }
    });
    if devices.is_empty() || ready {
        return;
    }
    // Only while there is room for it.
    if a.h - high > 48.0 {
        let r = rect(a.x, a.bottom() - 32.0, a.w, 32.0);
        let w = ui.button_width("Choose files") + 14.0;
        if ui.button_with("choose", rect(r.x, r.y, w, 32.0), icons::ADD, "Choose files") {
            todo.push(Do::Pick(For::Later, false));
        }
        ui.dim(rect(r.x + w + 12.0, r.y, r.w - w - 12.0, 32.0), "or drop them on a device");
    }
}

fn transfer(ui: &mut Ui, r: Rect, m: &Move, todo: &mut Vec<Do>) {
    ui.card(r);
    let mut i = r.inset(12.0, 0.0);
    let (glyph, col) = match &m.stage {
        Stage::Done => (icons::CHECK, ui.pal.good),
        Stage::Failed(_) => (icons::WARNING, ui.pal.bad),
        Stage::Cancelled => (icons::CANCEL, ui.pal.faint),
        _ if m.incoming => (icons::ARROW_DOWN, ui.pal.accent),
        _ => (icons::ARROW_UP, ui.pal.accent),
    };
    ui.icon(i.cut_left(24.0), glyph, 16.0, col);
    i.cut_left(12.0);
    if m.live() {
        if ui.icon_button("stop", i.cut_right(32.0).center(32.0, 32.0), icons::CANCEL, "Cancel") {
            todo.push(Do::Cancel(m.id));
        }
    } else {
        if ui.icon_button("drop", i.cut_right(32.0).center(32.0, 32.0), icons::CANCEL, "Remove from this list") {
            todo.push(Do::Drop(Some(m.id)));
        }
        if let Some(p) = m.paths.first() {
            if ui.icon_button("show", i.cut_right(32.0).center(32.0, 32.0), icons::FOLDER, "Show in folder") {
                todo.push(Do::Show(p.clone()));
            }
        }
    }
    let who = format!("{} {}", if m.incoming { "From" } else { "To" }, m.who);
    let about = match &m.stage {
        Stage::Waiting => format!("{who}, waiting for a yes there{}", m.code.as_ref().map(|c| format!(", code {c}")).unwrap_or_default()),
        Stage::Going => {
            let speed = if m.rate.bps > 0.0 { format!(", {}/s", bytes(m.rate.bps as u64)) } else { String::new() };
            format!("{who}, {} of {}{speed}", bytes(m.done), bytes(m.total))
        }
        Stage::Failed(e) => format!("{who}. {e}"),
        Stage::Cancelled => format!("{who}, cancelled"),
        _ if m.incoming => format!("{who}, {}, {}", files(m.files), bytes(m.total)),
        _ if m.total > 0 => format!("{who}, {}", bytes(m.total)),
        _ => who,
    };
    if m.stage == Stage::Going {
        let v = if m.total > 0 { m.done as f32 / m.total as f32 } else { 0.0 };
        let v = ui.spring("bar", v, ui.look.motion.feedback());
        ui.titled(rect(i.x, i.y - 5.0, i.w, i.h), &m.what, &about);
        ui.progress(rect(i.x, r.bottom() - 13.0, i.w, 4.0), v);
    } else {
        ui.titled(i, &m.what, &about);
    }
    if ui.p.measure(&about, 12.5, 400) > i.w {
        ui.tip(i, &about);
    }
}

// ---- the phone --------------------------------------------------------------------------------

fn phone(s: &State, ui: &mut Ui, r: Rect, todo: &mut Vec<Do>) {
    ui.card(r);
    let over = ui.dragged_over(r);
    let t = ui.anim("phone-over", over as u8 as f32);
    ui.p.fill(r, lh_kit::ui::CARD, ui.pal.accent.alpha(0.12 * t));
    ui.p.stroke(r, lh_kit::ui::CARD, 1.5, ui.pal.accent.alpha(t));
    let mut a = r.inset(16.0, 12.0);
    let h = a.cut_top(32.0);
    let mut on = s.phone_on;
    if ui.toggle("phone", h, &mut on) {
        todo.push(Do::Phone(on));
    }
    ui.icon(rect(h.x, h.y, 20.0, h.h), icons::PHONE, 17.0, if on { ui.pal.accent } else { ui.pal.dim });
    ui.heading(rect(h.x + 30.0, h.y, h.w - 80.0, h.h), "Phone");
    a.cut_top(8.0);
    // The files at the bottom, as many as there is room for.
    let mut foot = a.cut_bottom(34.0);
    let ready = !s.pending.is_empty();
    if ready {
        if ui.button_with("put", foot, icons::ADD, "Put them here") {
            todo.push(Do::Up(s.pending.clone()));
        }
    } else {
        let c = if s.up.is_empty() { foot } else { foot.cut_left(foot.w - 42.0) };
        if ui.button_with("add", c, icons::ADD, "Files for the phone") {
            todo.push(Do::Pick(For::Phone, false));
        }
        if !s.up.is_empty() && ui.icon_button("none", foot.cut_right(34.0), icons::DELETE, "Take all back") {
            todo.push(Do::Down(None));
        }
    }
    a.cut_bottom(8.0);
    let v = ui.dropped(r);
    if !v.is_empty() {
        todo.push(Do::Up(v));
    }
    if s.phone_on && matches!(s.gate, Gate::Shut | Gate::Sealed) {
        // A code that leads nowhere would only puzzle.
        let c = a.center(a.w, 236.0);
        ui.icon(rect(c.x, c.y, c.w, 40.0), icons::SHIELD, 32.0, ui.pal.warn);
        ui.text_center(rect(c.x, c.y + 48.0, c.w, 22.0), "Your phone can't get in yet", 14.0, 600, ui.pal.text);
        let sealed = s.gate == Gate::Sealed;
        let about = if sealed {
            "Windows Firewall blocks all incoming connections. Turn that off for this network, and the code appears here."
        } else {
            "Windows Firewall blocks it. Allow devices in your own network to reach Lighthouse, and the code appears here."
        };
        middle(ui, rect(c.x, c.y + 76.0, c.w, 72.0), about, 12.5, ui.pal.dim);
        let b = rect(c.cx() - 70.0, c.y + 156.0, 140.0, 36.0);
        if s.asking {
            ui.text_center(b, "Asking Windows…", 13.0, 400, ui.pal.dim);
        } else if ui.primary("allow", b, if sealed { "Open settings" } else { "Allow" }) {
            todo.push(if sealed { Do::FirewallSettings } else { Do::Allow });
        }
        if !sealed {
            middle(ui, rect(c.x, c.y + 200.0, c.w, 36.0), "Windows asks you to confirm.", 12.0, ui.pal.faint);
        }
        return;
    }
    match s.phone.as_ref().filter(|_| s.phone_on) {
        Some(p) => {
            let q = (a.w - 16.0).min(a.h - 150.0).clamp(120.0, 196.0);
            let b = a.cut_top(q).center(q, q);
            ui.p.fill(b, 14.0, lh_kit::Color::WHITE);
            if let Some(c) = &p.code {
                ui.image(b.inset(12.0, 12.0), c, 0.0);
            }
            a.cut_top(8.0);
            let mut l = a.cut_top(20.0);
            let short = p.url[7..].split('/').next().unwrap_or_default().to_string();
            match &p.seen {
                Some(who) => ui.text_center(l, &format!("{who} opened the page"), 12.5, 500, ui.pal.good),
                None => ui.text_center(l, "Scan it with the camera", 13.0, 500, ui.pal.text),
            }
            l = a.cut_top(22.0);
            let many = p.addresses.len() > 1;
            let more = if many { 22.0 } else { 0.0 };
            let g = l.center(ui.p.measure(&short, 12.0, 400) + 30.0 + more, 22.0);
            let c = ui.click("copy", g);
            ui.text(rect(g.x + 4.0, g.y, g.w - 22.0 - more, g.h), &short, 12.0, 400, if c.hovered { ui.pal.text } else { ui.pal.dim });
            ui.icon(rect(g.right() - 18.0 - more, g.y, 16.0, g.h), icons::COPY, 12.0, ui.pal.dim);
            ui.tip(g, "Copy the whole address");
            if c.clicked {
                todo.push(Do::CopyAddress);
            }
            if many && ui.icon_button("other", rect(g.right() - 20.0, g.y, 22.0, 22.0), icons::DOWN, "Another network of this PC") {
                todo.push(Do::AddressMenu);
            }
            a.cut_top(6.0);
            let note = if p.seen.is_none() { "The phone has to be in this same Wi-Fi, not on mobile data. Not encrypted." } else { "Only works in the same Wi-Fi. Not encrypted, so use it on networks you trust." };
            let n = ui.p.height(note, 12.0, 400, a.w).min(48.0);
            middle(ui, a.cut_top(n + 2.0), note, 12.0, ui.pal.dim);
        }
        None => {
            let h = if s.up.is_empty() { a.h } else { 150.0 };
            let c = a.cut_top(h.min(a.h));
            let c = c.center(c.w, 150.0);
            ui.icon(rect(c.x, c.y, c.w, 40.0), icons::QR, 32.0, ui.pal.faint);
            middle(ui, rect(c.x, c.y + 52.0, c.w, 40.0), if s.phone_on { "Starting…" } else { "Scan a code, and the phone sends and takes files. No app needed." }, 13.0, ui.pal.text);
            middle(ui, rect(c.x, c.y + 98.0, c.w, 52.0), "Same Wi-Fi only. Not encrypted, so use it on networks you trust.", 12.0, ui.pal.dim);
        }
    }
    if s.up.is_empty() || a.h < 30.0 {
        return;
    }
    a.cut_top(8.0);
    let high = s.up.len() as f32 * 34.0;
    ui.scroll("up", a, high, |ui, mut c| {
        c.w -= if high > a.h { 10.0 } else { 0.0 };
        for u in &s.up {
            let mut r = c.cut_top(34.0);
            if !ui.p.sees(r) {
                continue;
            }
            ui.scoped(&u.1, |ui| {
                if ui.icon_button("down", r.cut_right(26.0).center(26.0, 26.0), icons::CANCEL, "Take it back") {
                    todo.push(Do::Down(Some(u.1.clone())));
                }
                ui.icon(r.cut_left(18.0), icons::FILE, 13.0, ui.pal.dim);
                r.cut_left(8.0);
                let size = bytes(u.2);
                let w = ui.p.measure(&size, 12.0, 400);
                ui.text_right(r.cut_right(w + 6.0), &size, 12.0, 400, ui.pal.faint);
                r.cut_right(6.0);
                ui.text(r, &plain(&u.0), 12.5, 400, ui.pal.text);
            });
        }
    });
}

// ---- options ----------------------------------------------------------------------------------

fn options(s: &mut State, ui: &mut Ui, todo: &mut Vec<Do>) {
    let mut a = ui.area();
    let mut h = a.cut_top(36.0);
    if ui.icon_button("back", h.cut_left(34.0), icons::BACK, "Back") || ui.key(lh_kit::keys::VK_ESCAPE) {
        todo.push(Do::Options(false));
    }
    h.cut_left(6.0);
    ui.heading(h, "Options");
    a.cut_top(8.0);
    let high = 6.0 * 68.0 + if s.trusted.is_empty() { 0.0 } else { 44.0 + s.trusted.len() as f32 * 54.0 };
    ui.scroll("options", a, high, |ui, mut c| {
        c.w = (c.w - 12.0).min(640.0);
        let line = |ui: &mut Ui, c: &mut Rect| {
            let r = c.cut_top(60.0);
            c.cut_top(8.0);
            ui.card(r);
            r.inset(16.0, 0.0)
        };
        let mut r = line(ui, &mut c);
        let f = r.cut_right(220.0).center(220.0, 34.0);
        ui.titled(r, "Name", "What other devices see");
        let hint = crate::state::Settings::default().shown_name();
        let e = ui.text_field("name", f, &mut s.set.name, &hint);
        if e.changed && s.set.name.chars().count() > 40 {
            s.set.name = s.set.name.chars().take(40).collect();
        }
        if e.done {
            ui.blur();
        }
        // Told to the network once it is typed to the end.
        if !e.focused && s.name_told != s.set.name {
            todo.push(Do::Renew);
        }
        let mut r = line(ui, &mut c);
        if ui.button("folder", r.cut_right(92.0).center(92.0, 32.0), "Change") {
            todo.push(Do::Pick(For::Folder, true));
        }
        r.cut_right(12.0);
        if ui.icon_button("open", r.cut_right(32.0).center(32.0, 32.0), icons::FOLDER_OPEN, "Open the folder") {
            let p = s.set.inbox();
            if !ui.cx.still() {
                let _ = std::fs::create_dir_all(&p);
                lh_os::util::open(&p.to_string_lossy());
            }
        }
        ui.titled(r, "Save files in", &s.set.inbox().to_string_lossy());
        let r = c.cut_top(60.0);
        c.cut_top(8.0);
        if ui.switch_row("trust", r, "Take files from paired devices without asking", "Everyone else is always asked about.", &mut s.set.trust) {
            todo.push(Do::Renew);
        }
        let r = c.cut_top(60.0);
        c.cut_top(8.0);
        let mut on = s.set.quick;
        if ui.switch_row("quick", r, "Android's Quick Share", "Phones in the same Wi-Fi see this PC while sharing is on. You are always asked.", &mut on) {
            todo.push(Do::Quick(on));
        }
        let r = c.cut_top(60.0);
        c.cut_top(8.0);
        let mut on = s.in_send_to;
        if ui.switch_row("sendto", r, "Show in Explorer's \"Send to\" menu", "Right-click files, then Send to, then Lighthouse.", &mut on) {
            todo.push(Do::SendTo(on));
        }
        let r = c.cut_top(60.0);
        c.cut_top(8.0);
        let mut on = s.set.target;
        if ui.switch_row("target", r, "Drop target on the desktop", "A small window that takes files. Move it where you like.", &mut on) {
            todo.push(Do::Target(on));
        }
        if s.trusted.is_empty() {
            return;
        }
        c.cut_top(8.0);
        ui.heading(c.cut_top(28.0), "Paired devices");
        c.cut_top(8.0);
        for p in &s.trusted {
            let r = c.cut_top(48.0);
            c.cut_top(6.0);
            ui.scoped(&p.id, |ui| {
                ui.card(r);
                let mut i = r.inset(16.0, 0.0);
                if ui.button("forget", i.cut_right(82.0).center(82.0, 30.0), "Unpair") {
                    todo.push(Do::Forget(p.id.clone()));
                }
                ui.label(i, &plain(&p.name));
            });
        }
    });
}
