//! The windows behind the desktop icons, and the events that say when to stand still.
//!
//! They live on a thread of their own: a child window of another program ties the input of both
//! threads together, so this one must always answer at once. All slow work is in `render`.
use crate::render::{self, Cmd, News, Orders, Surface, Tune, What};
use crate::rules::{self, Why, World};
use lh_os::util::{self, hwnd, id};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::*;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::SystemServices::*;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub tune: Tune,
    pub spare_battery: bool,
    /// Only on the main screen.
    pub one: bool,
}
pub enum Ask {
    Show(What),
    Options(Options),
    Pause(bool),
    Quit,
}
pub enum Heard {
    Still(lh_os::image::Pixels),
    Failed(String),
    Paused(Option<Why>),
    /// No place behind the icons was found: only a still can be shown.
    Homeless(bool),
}
type Tell = Arc<dyn Fn(Heard) + Send + Sync>;

const CLASS: PCWSTR = w!("LighthouseWallpaper");
const WM_ASK: u32 = WM_APP + 1;
const WM_FIRST: u32 = WM_APP + 2;
const CHECK: usize = 1;
const PLACE: usize = 2;
const HEALTH: usize = 3;

/// The way to the thread.
pub struct Host {
    asks: Arc<Mutex<VecDeque<Ask>>>,
    window: Arc<Mutex<isize>>,
    thread: Option<JoinHandle<()>>,
}
impl Host {
    pub fn start(options: Options, paused: bool, tell: impl Fn(Heard) + Send + Sync + 'static) -> Host {
        let asks: Arc<Mutex<VecDeque<Ask>>> = Default::default();
        let window: Arc<Mutex<isize>> = Default::default();
        let (a, w) = (asks.clone(), window.clone());
        let thread = std::thread::Builder::new().name("walls".into()).spawn(move || run(a, w, options, paused, Arc::new(tell))).ok();
        Host { asks, window, thread }
    }
    pub fn ask(&self, a: Ask) {
        let w = self.window.lock().unwrap_or_else(|e| e.into_inner());
        self.asks.lock().unwrap_or_else(|e| e.into_inner()).push_back(a);
        if *w != 0 {
            unsafe {
                let _ = PostMessageW(Some(hwnd(*w)), WM_ASK, WPARAM(0), LPARAM(0));
            }
        }
    }
    /// Take the windows away. With a limit, wait until they are gone.
    pub fn stop(mut self, wait: Option<Duration>) {
        self.ask(Ask::Quit);
        if let (Some(t), Some(d)) = (self.thread.take(), wait) {
            let end = Instant::now() + d;
            while !t.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

struct Wall {
    hwnd: HWND,
    parent: HWND,
    /// It has to lie right below this one.
    above: Option<HWND>,
    screen: util::Monitor,
}
struct State {
    main: HWND,
    asks: Arc<Mutex<VecDeque<Ask>>>,
    orders: Arc<Orders>,
    drawing: Option<JoinHandle<()>>,
    tell: Tell,
    options: Options,
    world: World,
    walls: Vec<Wall>,
    hooks: Vec<HWINEVENTHOOK>,
    follow: Option<(HWINEVENTHOOK, u32)>,
    taskbar: u32,
    said: Option<Option<Why>>,
    sent: Vec<bool>,
    tries: u32,
    pending: bool,
}
thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}
/// Nothing in here may be asked for twice at once: messages can arrive in the middle of a call.
fn with(f: impl FnOnce(&mut State)) {
    STATE.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            if let Some(s) = s.as_mut() {
                f(s);
            }
        }
    });
}

fn run(asks: Arc<Mutex<VecDeque<Ask>>>, window: Arc<Mutex<isize>>, options: Options, paused: bool, tell: Tell) {
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = SetThreadDpiHostingBehavior(DPI_HOSTING_BEHAVIOR_MIXED);
        let hi: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(proc), hInstance: hi, lpszClassName: CLASS, ..Default::default() });
        let Ok(main) = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, w!("Lighthouse wallpaper"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hi), None) else { return };
        let orders = Orders::new();
        orders.send(Cmd::Tune(options.tune));
        let drawing = {
            let (o, t, m) = (orders.clone(), tell.clone(), id(main));
            std::thread::Builder::new()
                .name("walls-draw".into())
                .spawn(move || {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                    render::run(
                        o,
                        (m, WM_FIRST),
                        Box::new(move |n| {
                            t(match n {
                                News::Still(p) => Heard::Still(p),
                                News::Failed(s) => Heard::Failed(s),
                            })
                        }),
                    )
                })
                .ok()
        };
        let mut power = SYSTEM_POWER_STATUS::default();
        let _ = GetSystemPowerStatus(&mut power);
        let world = World { on_battery: power.ACLineStatus == 0, saver: power.SystemStatusFlag == 1, remote: GetSystemMetrics(SM_REMOTESESSION) != 0, paused, ..Default::default() };
        let out = WINEVENT_OUTOFCONTEXT;
        let hooks = [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND), (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND)]
            .iter()
            .map(|(a, b)| SetWinEventHook(*a, *b, None, Some(event), 0, 0, out))
            .collect();
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                main,
                asks,
                orders,
                drawing,
                tell,
                options,
                world,
                walls: vec![],
                hooks,
                follow: None,
                taskbar: RegisterWindowMessageW(w!("TaskbarCreated")),
                said: None,
                sent: vec![],
                tries: 0,
                pending: false,
            })
        });
        let _ = WTSRegisterSessionNotification(main, NOTIFY_FOR_THIS_SESSION);
        for g in [&GUID_ACDC_POWER_SOURCE, &GUID_CONSOLE_DISPLAY_STATE, &GUID_POWER_SAVING_STATUS] {
            let _ = RegisterPowerSettingNotification(HANDLE(main.0), g, DEVICE_NOTIFY_WINDOW_HANDLE);
        }
        with(|s| s.place());
        with(|s| s.follow());
        SetTimer(Some(main), HEALTH, 10_000, None);
        {
            // From here on messages reach us; what was asked before is waiting.
            let mut w = window.lock().unwrap_or_else(|e| e.into_inner());
            *w = id(main);
            let _ = PostMessageW(Some(main), WM_ASK, WPARAM(0), LPARAM(0));
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        *window.lock().unwrap_or_else(|e| e.into_inner()) = 0;
        if let Some(mut s) = STATE.with(|s| s.borrow_mut().take()) {
            s.orders.send(Cmd::Quit);
            // The drawing goes first, but its windows must still answer while it does.
            let end = Instant::now() + Duration::from_secs(3);
            while s.drawing.as_ref().is_some_and(|d| !d.is_finished()) && Instant::now() < end {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            s.hooks.drain(..).chain(s.follow.take().map(|f| f.0)).for_each(|h| {
                let _ = UnhookWinEvent(h);
            });
            let _ = WTSUnRegisterSessionNotification(main);
            s.clear();
        }
        let _ = DestroyWindow(main);
    }
}

/// Where a wallpaper window goes: its parent, and what it has to lie right below.
fn behind_the_icons() -> Option<(HWND, Option<HWND>)> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), None).ok()?;
        // Asks the desktop to make a layer between the wallpaper and the icons. Harmless when it is there already.
        for l in [0, 1] {
            SendMessageTimeoutW(progman, 0x052c, WPARAM(0xd), LPARAM(l), SMTO_NORMAL | SMTO_ABORTIFHUNG, 1000, None);
        }
        let raised = GetWindowLongPtrW(progman, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP.0 != 0;
        let icons = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None).ok();
        let layer = FindWindowExW(Some(progman), None, w!("WorkerW"), None).ok();
        if let Some(icons) = icons.filter(|_| raised || layer.is_some()) {
            // Windows 11 24H2 and later: all of it inside Progman.
            return Some((progman, Some(icons)));
        }
        // Before that: the icons are in one window, and the layer is the one after it.
        unsafe extern "system" fn look(h: HWND, l: LPARAM) -> BOOL {
            unsafe {
                if FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None).is_ok() {
                    if let Ok(w) = FindWindowExW(None, Some(h), w!("WorkerW"), None) {
                        *(l.0 as *mut Option<HWND>) = Some(w);
                    }
                }
                true.into()
            }
        }
        let mut found: Option<HWND> = None;
        let _ = EnumWindows(Some(look), LPARAM(&mut found as *mut _ as isize));
        found.map(|w| (w, None))
    }
}

impl State {
    fn clear(&mut self) {
        for w in self.walls.drain(..) {
            unsafe {
                let _ = DestroyWindow(w.hwnd);
            }
        }
    }
    fn screens(&self) -> Vec<util::Monitor> {
        let mut m = util::monitors();
        if self.options.one {
            let i = m.iter().position(|m| m.primary).unwrap_or(0);
            if i < m.len() {
                m = vec![m.swap_remove(i)];
            }
        }
        m
    }
    /// Make the windows, one for each screen.
    fn place(&mut self) {
        let screens = self.screens();
        if !self.walls.is_empty() {
            // The old ones keep showing until this moment. Give the drawing a chance to let go of them first.
            let before = self.orders.let_go.load(Ordering::Acquire);
            self.orders.send(Cmd::Surfaces(vec![]));
            let end = Instant::now() + Duration::from_millis(250);
            while self.orders.let_go.load(Ordering::Acquire) == before && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(3));
            }
        }
        self.clear();
        let place = behind_the_icons();
        for m in &screens {
            let Some((parent, above)) = place else { break };
            unsafe {
                let mut p = [POINT { x: m.x, y: m.y }];
                MapWindowPoints(None, Some(parent), &mut p);
                let hi: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
                let ex = WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_NOPARENTNOTIFY;
                // Shown after its first frame, so that nothing flashes.
                let Ok(h) = CreateWindowExW(ex, CLASS, w!("Lighthouse wallpaper"), WS_CHILD | WS_CLIPSIBLINGS, p[0].x, p[0].y, m.w, m.h, Some(parent), None, Some(hi), None) else { continue };
                let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
                let _ = SetWindowPos(h, Some(above.unwrap_or(HWND_TOP)), p[0].x, p[0].y, m.w, m.h, SWP_NOACTIVATE);
                self.walls.push(Wall { hwnd: h, parent, above, screen: m.clone() });
            }
        }
        let homeless = self.walls.is_empty();
        if homeless {
            // Explorer may still be starting. Later the slow check goes on looking.
            self.tries += 1;
            if self.tries <= 20 {
                unsafe { SetTimer(Some(self.main), PLACE, 1500, None) };
            }
        } else {
            self.tries = 0;
        }
        let list = if homeless {
            let m = screens.first();
            vec![Surface { hwnd: 0, w: m.map_or(1920, |m| m.w as u32), h: m.map_or(1080, |m| m.h as u32) }]
        } else {
            self.walls.iter().map(|w| Surface { hwnd: id(w.hwnd), w: w.screen.w as u32, h: w.screen.h as u32 }).collect()
        };
        self.orders.send(Cmd::Surfaces(list));
        if !homeless || self.tries >= 3 {
            (self.tell)(Heard::Homeless(homeless));
        }
        self.sent.clear();
        self.check();
    }
    /// Are the windows still where they belong? Explorer may have started anew, or moved its own about.
    fn healthy(&self) -> bool {
        let screens = self.screens();
        !self.walls.is_empty()
            && self.walls.len() == screens.len()
            && self.walls.iter().zip(&screens).all(|(w, m)| unsafe {
                (w.screen.x, w.screen.y, w.screen.w, w.screen.h) == (m.x, m.y, m.w, m.h) && IsWindow(Some(w.hwnd)).as_bool() && IsWindow(Some(w.parent)).as_bool() && w.above.is_none_or(|a| IsWindow(Some(a)).as_bool() && GetParent(a).is_ok_and(|p| p == w.parent))
            })
    }
    /// Back to right below the icons, if something slipped in between.
    fn settle(&self) {
        let ours: Vec<HWND> = self.walls.iter().map(|w| w.hwnd).collect();
        for w in &self.walls {
            let Some(a) = w.above else { continue };
            unsafe {
                let mut up = GetWindow(w.hwnd, GW_HWNDPREV).ok();
                while up.is_some_and(|u| ours.contains(&u)) {
                    up = up.and_then(|u| GetWindow(u, GW_HWNDPREV).ok());
                }
                if up != Some(a) {
                    let _ = SetWindowPos(w.hwnd, Some(a), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }
        }
    }
    fn heal(&mut self) {
        if self.healthy() {
            self.settle();
        } else if !self.walls.is_empty() || behind_the_icons().is_some() {
            self.place();
        }
    }
    /// Hear when the window in front changes its size. Only that one: all windows together never stop talking.
    fn follow(&mut self) {
        unsafe {
            let (mut pid, h) = (0, GetForegroundWindow());
            let tid = GetWindowThreadProcessId(h, Some(&mut pid));
            if self.follow.as_ref().is_some_and(|f| f.1 == tid) {
                return;
            }
            if let Some((h, _)) = self.follow.take() {
                let _ = UnhookWinEvent(h);
            }
            if tid != 0 && pid != GetCurrentProcessId() {
                self.follow = Some((SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(event), pid, tid, WINEVENT_OUTOFCONTEXT), tid));
            }
        }
    }
    /// Look again a moment later: such events come in bunches.
    fn soon(&mut self) {
        if !std::mem::replace(&mut self.pending, true) {
            unsafe { SetTimer(Some(self.main), CHECK, 180, None) };
        }
    }
    /// Look which screens are covered, and tell the drawing thread what follows.
    fn check(&mut self) {
        let screens = if self.walls.is_empty() { self.screens() } else { self.walls.iter().map(|w| w.screen.clone()).collect() };
        self.world.covered = covered(&screens);
        self.decide();
    }
    fn decide(&mut self) {
        let mut m = rules::moving(&self.world, self.options.spare_battery);
        if self.walls.is_empty() {
            m.clear();
            m.push(false);
        }
        if self.sent != m {
            self.sent = m.clone();
            self.orders.send(Cmd::Moving(m));
        }
        let why = rules::pause(&self.world, self.options.spare_battery);
        if self.said != Some(why) {
            self.said = Some(why);
            (self.tell)(Heard::Paused(why));
        }
    }
    fn asked(&mut self) {
        loop {
            let a = self.asks.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
            match a {
                Some(Ask::Show(w)) => self.orders.send(Cmd::Show(w)),
                Some(Ask::Options(o)) => {
                    let again = o.one != self.options.one;
                    self.options = o;
                    self.orders.send(Cmd::Tune(self.options.tune));
                    if again {
                        self.place();
                    }
                    self.decide();
                }
                Some(Ask::Pause(p)) => {
                    self.world.paused = p;
                    self.decide();
                }
                Some(Ask::Quit) => unsafe { PostQuitMessage(0) },
                None => break,
            }
        }
    }
}

/// Per screen: does an app fill it?
fn covered(screens: &[util::Monitor]) -> Vec<bool> {
    struct Look {
        work: Vec<rules::Box4>,
        out: Vec<bool>,
    }
    unsafe extern "system" fn look(h: HWND, l: LPARAM) -> BOOL {
        unsafe {
            let s = &mut *(l.0 as *mut Look);
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
                return true.into();
            }
            let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
            // Bars, overlays and the like are not apps.
            if (ex & (WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)).0 != 0 {
                return true.into();
            }
            let mut cloak = 0u32;
            if DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloak as *mut _ as _, 4).is_ok() && cloak != 0 {
                return true.into();
            }
            let mut r = RECT::default();
            if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32).is_err() && GetWindowRect(h, &mut r).is_err() {
                return true.into();
            }
            for i in 0..s.work.len() {
                if !s.out[i] && rules::covers((r.left, r.top, r.right, r.bottom), s.work[i]) {
                    let mut b = [0u16; 64];
                    let n = GetClassNameW(h, &mut b);
                    s.out[i] = !["Progman", "WorkerW", "Shell_TrayWnd", "#32769"].contains(&String::from_utf16_lossy(&b[..n.max(0) as usize]).as_str());
                }
            }
            true.into()
        }
    }
    let work = screens
        .iter()
        .map(|m| unsafe {
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(HMONITOR(m.id as _), &mut i).as_bool() {
                (i.rcWork.left, i.rcWork.top, i.rcWork.right, i.rcWork.bottom)
            } else {
                (m.x, m.y, m.x + m.w, m.y + m.h)
            }
        })
        .collect();
    let mut s = Look { work, out: vec![false; screens.len()] };
    unsafe {
        let _ = EnumWindows(Some(look), LPARAM(&mut s as *mut _ as isize));
    }
    s.out
}

unsafe extern "system" fn event(_: HWINEVENTHOOK, e: u32, _: HWND, object: i32, child: i32, _: u32, _: u32) {
    if e == EVENT_OBJECT_LOCATIONCHANGE && (object != OBJID_WINDOW.0 || child != 0) {
        return;
    }
    with(|s| {
        if e == EVENT_SYSTEM_FOREGROUND {
            s.follow();
        }
        s.soon();
    });
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_ERASEBKGND => return LRESULT(1),
            WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_PAINT => {
                let _ = ValidateRect(Some(h), None);
                return LRESULT(0);
            }
            _ => {}
        }
        let mut done = false;
        with(|s| {
            // Not taken away by us, or the state would be in use: its parent is gone, and Explorer with it.
            if m == WM_NCDESTROY && s.walls.iter().any(|w| w.hwnd == h) {
                s.orders.send(Cmd::Surfaces(vec![]));
                SetTimer(Some(s.main), PLACE, 1500, None);
            }
            if h != s.main {
                return;
            }
            done = true;
            match m {
                WM_ASK => s.asked(),
                WM_FIRST => {
                    if let Some(wall) = s.walls.get(w.0).filter(|x| id(x.hwnd) == l.0 && !IsWindowVisible(x.hwnd).as_bool()) {
                        // Whether the parent is visible does not matter here, only our own style; ask for that below.
                        if GetWindowLongPtrW(wall.hwnd, GWL_STYLE) as u32 & WS_VISIBLE.0 == 0 {
                            let _ = ShowWindow(wall.hwnd, SW_SHOWNA);
                            s.orders.send(Cmd::Visible(w.0));
                            s.settle();
                        }
                    }
                }
                WM_TIMER => match w.0 {
                    CHECK => {
                        let _ = KillTimer(Some(h), CHECK);
                        s.pending = false;
                        s.check();
                    }
                    PLACE => {
                        let _ = KillTimer(Some(h), PLACE);
                        s.place();
                    }
                    HEALTH => {
                        s.heal();
                        s.check();
                    }
                    _ => {}
                },
                WM_DISPLAYCHANGE => {
                    SetTimer(Some(h), PLACE, 700, None);
                }
                WM_WTSSESSION_CHANGE => {
                    match w.0 as u32 {
                        WTS_SESSION_LOCK => s.world.locked = true,
                        WTS_SESSION_UNLOCK => s.world.locked = false,
                        WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT | WTS_REMOTE_DISCONNECT | WTS_CONSOLE_DISCONNECT => s.world.remote = GetSystemMetrics(SM_REMOTESESSION) != 0,
                        _ => {}
                    }
                    s.decide();
                }
                WM_POWERBROADCAST if w.0 as u32 == PBT_POWERSETTINGCHANGE && l.0 != 0 => {
                    let p = &*(l.0 as *const POWERBROADCAST_SETTING);
                    if p.DataLength >= 4 {
                        let v = std::ptr::read_unaligned(p.Data.as_ptr() as *const u32);
                        match p.PowerSetting {
                            // 0 is the mains; 1 the battery; 2 a battery for when the mains fail.
                            GUID_ACDC_POWER_SOURCE => s.world.on_battery = v != 0,
                            GUID_CONSOLE_DISPLAY_STATE => s.world.display_off = v == 0,
                            GUID_POWER_SAVING_STATUS => s.world.saver = v != 0,
                            _ => {}
                        }
                        s.decide();
                    }
                }
                _ if m == s.taskbar => {
                    // Explorer is back, but its desktop may need a moment.
                    SetTimer(Some(h), PLACE, 1200, None);
                }
                _ => done = false,
            }
        });
        if done {
            return LRESULT(if m == WM_POWERBROADCAST { 1 } else { 0 });
        }
        DefWindowProcW(h, m, w, l)
    }
}
