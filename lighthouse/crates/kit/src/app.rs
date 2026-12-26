//! The loop, the windows that are open, and the tools that live in them.
use crate::drop::{self, Drag};
use crate::gfx::{Gfx, Screen};
use crate::painter::Painter;
use crate::ui::{Input, Memory, Press, Ui};
use crate::win::{self, Kind, Spec, CLASS, HOST, HOST_IN_COVE};
use lh_os::util::{hwnd, id, system_look};
use smooth_motion::Motion;
use smooth_shapes::color::{accent, rgb, vivid, Color, Palette};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Controls::{WM_MOUSEHOVER, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub type WinId = u32;

/// Something that fills a window or a page.
pub trait View {
    fn ui(&mut self, ui: &mut Ui);
    /// The window was closed, by whomever.
    fn closed(&mut self, _cx: &Cx) {}
    /// The user moved the window; pixels of the whole desktop.
    fn moved(&mut self, _cx: &Cx, _x: i32, _y: i32) {}
}

/// One of the tools.
pub trait Module {
    /// Short and fixed: the name of its settings file and of its commands.
    fn id(&self) -> &'static str;
    fn title(&self) -> &'static str;
    fn icon(&self) -> char;
    /// Called once, before anything is shown. Slow work belongs on a thread that ends with `Waker::wake`.
    fn start(&mut self, _cx: &Cx) {}
    /// Its page in the main window.
    fn page(&mut self, ui: &mut Ui);
    /// Its page was opened (true) or left (false): measure only while someone looks.
    fn shown(&mut self, _cx: &Cx, _on: bool) {}
    /// A thread called `Waker::wake`.
    fn wake(&mut self, _cx: &Cx) {}
    fn timer(&mut self, _cx: &Cx, _key: u8) {}
    /// A key combination taken with `Cx::hotkey` was pressed.
    fn hotkey(&mut self, _cx: &Cx, _key: u8) {}
    /// `lighthouse.exe <id> <args…>`, also when it is sent to a copy that already runs.
    fn command(&mut self, _cx: &Cx, _args: &[String]) {}
    /// A notice of `Cx::notify` was clicked.
    fn notice(&mut self, _cx: &Cx) {}
    /// Lines for the menu of the tray icon; `menu` hears which was picked.
    fn menu_items(&self) -> Vec<String> {
        vec![]
    }
    fn menu(&mut self, _cx: &Cx, _item: usize) {}
    /// Wallpaper, screens or theme changed.
    fn desktop_changed(&mut self, _cx: &Cx) {}
    /// Fill in made-up data, for pictures: nothing may be read from or written to the computer afterwards.
    fn demo(&mut self) {}
    /// Its other windows, for pictures: name, size, view.
    fn shots(&mut self) -> Vec<(String, (f32, f32), Box<dyn View>)> {
        vec![]
    }
    /// The program ends. Put back whatever was changed.
    fn stop(&mut self, _cx: &Cx) {}
}

/// Colours and movement, as Windows and the settings have them.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub pal: Palette,
    pub motion: Motion,
    pub transparency: bool,
    /// 24-hour clock.
    pub h24: bool,
    /// First day of the week, 0 = Monday.
    pub week: usize,
}

/// Lets a thread reach its tool. Send the news through a channel or a mutex, then wake.
#[derive(Clone, Copy)]
pub struct Waker {
    host: isize,
    module: usize,
}
impl Waker {
    pub fn wake(&self) {
        unsafe {
            let _ = PostMessageW(Some(hwnd(self.host)), WM_WAKE, WPARAM(self.module), LPARAM(0));
        }
    }
}

const WM_WAKE: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const TRAY: u32 = 1;
/// The host timer that takes the icon of a notice away again, inside Cove.
const TRAY_AWAY: usize = 2;

/// Started by Cove, which has this program among its own files: Cove's icon, menu and start with Windows stand for both.
static IN_COVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn in_cove() -> bool {
    IN_COVE.load(std::sync::atomic::Ordering::Relaxed)
}
/// What the user knows the program as.
pub fn name() -> &'static str {
    if in_cove() { "Cove" } else { crate::APP }
}
/// Say that this copy belongs to Cove, before `send` and `run`. A copy that was started on its own makes room for it.
pub fn belong_to_cove() {
    IN_COVE.store(true, std::sync::atomic::Ordering::Relaxed);
    let alone = || unsafe { FindWindowW(HOST, None).is_ok() && FindWindowW(HOST, HOST_IN_COVE).is_err() };
    if alone() {
        send(&["--quit".into()]);
        let end = Instant::now() + Duration::from_secs(5);
        while alone() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

enum Op {
    Open(WinId, Spec, Box<dyn View>),
    Close(WinId),
    Repaint(Option<WinId>),
    Place(WinId, Option<(i32, i32)>, Option<(f32, f32)>),
    Page(Option<usize>),
    Command(Vec<String>),
    Wake(usize),
    Timer(usize, u8),
    Hotkey(usize, u8),
    Notice,
    Menu(i32, i32),
    Desktop,
    Quit,
}
enum Ev {
    Move(f32, f32),
    Leave,
    Down(f32, f32, bool),
    Up(f32, f32),
    Right(f32, f32),
    Wheel(f32),
    Key(Press),
    Char(char),
    Drag(Drag),
    /// Nothing in particular; draw.
    Look,
}
struct Win {
    id: WinId,
    hwnd: HWND,
    spec: Spec,
    view: Option<Box<dyn View>>,
    mem: Memory,
    screen: Screen,
    input: Input,
    queue: VecDeque<Ev>,
    scale: f32,
    dirty: bool,
    /// Draw again at this moment.
    next: Option<Instant>,
    hot: Option<u64>,
    high: Option<u16>,
    tracked: bool,
}

struct Inner {
    gfx: Rc<Gfx>,
    host: HWND,
    wins: RefCell<Vec<Win>>,
    ops: RefCell<VecDeque<Op>>,
    modules: RefCell<Vec<Option<Box<dyn Module>>>>,
    look: Cell<Look>,
    next_id: Cell<WinId>,
    page: Cell<Option<usize>>,
    main: Cell<Option<WinId>>,
    make_main: Box<dyn Fn() -> (Spec, Box<dyn View>)>,
    noticer: Cell<usize>,
    pumping: Cell<bool>,
    drawing: Cell<Option<WinId>>,
    still: bool,
    taskbar: u32,
}

/// The way to everything that is shared. Cheap to clone; stays on the main thread.
/// Whatever it is told to do happens right after the current call returns.
#[derive(Clone)]
pub struct Cx(Rc<Inner>);

thread_local! {
    static APP: RefCell<Option<Cx>> = const { RefCell::new(None) };
}
fn app() -> Option<Cx> {
    APP.with(|a| a.try_borrow().ok().and_then(|a| a.clone()))
}

impl Cx {
    fn op(&self, o: Op) {
        self.0.ops.borrow_mut().push_back(o);
        unsafe {
            let _ = PostMessageW(Some(self.0.host), WM_NULL, WPARAM(0), LPARAM(0));
        }
    }
    /// Pictures are being made: change nothing on the computer.
    pub fn still(&self) -> bool {
        self.0.still
    }
    pub fn gfx(&self) -> &Rc<Gfx> {
        &self.0.gfx
    }
    pub fn look(&self) -> Look {
        self.0.look.get()
    }
    pub fn open(&self, spec: Spec, view: Box<dyn View>) -> WinId {
        let n = self.0.next_id.get();
        self.0.next_id.set(n + 1);
        self.op(Op::Open(n, spec, view));
        n
    }
    pub fn close(&self, w: WinId) {
        self.op(Op::Close(w));
    }
    pub fn repaint(&self, w: WinId) {
        self.op(Op::Repaint(Some(w)));
    }
    /// Draw every window again: after news that may show anywhere.
    pub fn repaint_all(&self) {
        self.op(Op::Repaint(None));
    }
    pub fn host(&self) -> HWND {
        self.0.host
    }
    /// The window that is being drawn.
    pub fn this(&self) -> Option<WinId> {
        self.0.drawing.get()
    }
    /// Move or resize a window; the size is in device-independent pixels.
    pub fn place(&self, w: WinId, at: Option<(i32, i32)>, size: Option<(f32, f32)>) {
        // Not at once: a window that is being drawn would be put back to its old size at the end of it.
        self.op(Op::Place(w, at, size));
    }
    fn place_now(&self, w: WinId, at: Option<(i32, i32)>, size: Option<(f32, f32)>) {
        let Some(h) = self.handle(w) else { return };
        unsafe {
            let k = GetDpiForWindow(h).max(96) as f32 / 96.0;
            let (x, y) = at.unwrap_or_default();
            let (cx, cy) = size.map_or((0, 0), |s| ((s.0 * k).round() as i32, (s.1 * k).round() as i32));
            let mut f = SWP_NOZORDER | SWP_NOACTIVATE;
            if at.is_none() {
                f |= SWP_NOMOVE;
            }
            if size.is_none() {
                f |= SWP_NOSIZE;
            }
            let _ = SetWindowPos(h, None, x, y, cx, cy, f);
        }
    }
    pub fn take_keyboard(&self) {
        if let Some(h) = self.this().and_then(|w| APP_WINDOWS.with(|a| a.borrow().iter().find(|x| x.0 == w).map(|x| x.1))) {
            unsafe {
                if GetForegroundWindow() != h {
                    win::front(h);
                }
            }
        }
    }
    /// Show the main window at the page of a tool, by its id; None for wherever it was.
    pub fn show_main(&self, module: Option<&str>) {
        let i = module.and_then(|m| self.module_ids().iter().position(|x| x.0 == m));
        self.op(Op::Page(i.or(self.0.page.get()).or(Some(0))));
    }
    pub fn module_ids(&self) -> Vec<(&'static str, &'static str, char)> {
        let m = self.0.modules.borrow();
        MODULES.with(|k| {
            let mut k = k.borrow_mut();
            if k.is_empty() {
                *k = m.iter().flatten().map(|m| (m.id(), m.title(), m.icon())).collect();
            }
            k.clone()
        })
    }
    pub fn page(&self) -> Option<usize> {
        self.0.page.get()
    }
    /// Use another tool. None while that tool is itself at work.
    pub fn with<R>(&self, i: usize, f: impl FnOnce(&mut dyn Module) -> R) -> Option<R> {
        let mut m = self.0.modules.try_borrow_mut().ok()?.get_mut(i)?.take()?;
        let r = f(&mut *m);
        self.0.modules.borrow_mut()[i] = Some(m);
        Some(r)
    }
    fn index(&self, module: &str) -> usize {
        self.module_ids().iter().position(|x| x.0 == module).unwrap_or(0)
    }
    pub fn waker(&self, module: &str) -> Waker {
        Waker { host: id(self.0.host), module: self.index(module) }
    }
    /// Call `Module::timer` every so often; None stops it.
    pub fn timer(&self, module: &str, key: u8, every: Option<Duration>) {
        let t = 0x1000 + (self.index(module) << 8) + key as usize;
        unsafe {
            match every {
                Some(d) => {
                    SetTimer(Some(self.0.host), t, d.as_millis().max(10) as u32, None);
                }
                None => {
                    let _ = KillTimer(Some(self.0.host), t);
                }
            }
        }
    }
    /// Take a key combination for the whole system, like `Alt+Space`; empty gives it back. False if it is taken or makes no sense.
    pub fn hotkey(&self, module: &str, key: u8, combo: &str) -> bool {
        let n = ((self.index(module) << 8) + key as usize) as i32;
        unsafe {
            let _ = UnregisterHotKey(Some(self.0.host), n);
            if combo.is_empty() {
                return true;
            }
            parse_combo(combo).is_some_and(|(m, k)| RegisterHotKey(Some(self.0.host), n, m | MOD_NOREPEAT, k.0 as u32).is_ok())
        }
    }
    /// A notice from Windows. `Module::notice` hears a click on it.
    pub fn notify(&self, module: &str, title: &str, text: &str) {
        if self.0.still {
            return;
        }
        self.0.noticer.set(self.index(module));
        if in_cove() {
            // Windows shows a notice only for an icon that is there.
            show_tray(self.0.host);
            unsafe { SetTimer(Some(self.0.host), TRAY_AWAY, 10_000, None) };
        }
        let mut n = tray(self.0.host);
        n.uFlags = NIF_INFO;
        copy(&mut n.szInfoTitle, title);
        copy(&mut n.szInfo, text);
        n.dwInfoFlags = NIIF_USER;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &n);
        }
    }
    /// A menu at the pointer. Waits for the answer. `None` items are lines; a leading `✓` marks a choice that is on.
    pub fn menu(&self, items: &[Option<&str>]) -> Option<usize> {
        let (x, y) = lh_os::util::cursor();
        self.menu_at(items, x, y)
    }
    fn menu_at(&self, items: &[Option<&str>], x: i32, y: i32) -> Option<usize> {
        unsafe {
            let m = CreatePopupMenu().ok()?;
            for (i, s) in items.iter().enumerate() {
                let _ = match s {
                    Some(s) => {
                        let on = s.starts_with('✓');
                        AppendMenuW(m, MF_STRING | if on { MF_CHECKED } else { MENU_ITEM_FLAGS(0) }, i + 1, &HSTRING::from(s.trim_start_matches('✓').trim_start()))
                    }
                    None => AppendMenuW(m, MF_SEPARATOR, 0, None),
                };
            }
            // Without this the menu would stay open when something else is clicked.
            let _ = SetForegroundWindow(self.0.host);
            let r = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, x, y, None, self.0.host, None);
            let _ = PostMessageW(Some(self.0.host), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(m);
            (r.0 > 0).then(|| r.0 as usize - 1)
        }
    }
    /// Let the user choose files (or folders). The answer comes through `f`, on another thread, which should wake the tool.
    pub fn pick(&self, folders: bool, many: bool, filter: &[(&str, &str)], f: impl FnOnce(Vec<String>) + Send + 'static) {
        let filter: Vec<(HSTRING, HSTRING)> = filter.iter().map(|x| (x.0.into(), x.1.into())).collect();
        let owner = self.0.main.get().and_then(|m| self.handle(m)).map_or(0, id);
        std::thread::spawn(move || unsafe {
            use windows::Win32::System::Com::*;
            use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let ask = || -> Result<Vec<String>> {
                let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
                let mut o = d.GetOptions()? | FOS_FORCEFILESYSTEM;
                if folders {
                    o |= FOS_PICKFOLDERS;
                }
                if many {
                    o |= FOS_ALLOWMULTISELECT;
                }
                d.SetOptions(o)?;
                let list: Vec<COMDLG_FILTERSPEC> = filter.iter().map(|x| COMDLG_FILTERSPEC { pszName: PCWSTR(x.0.as_ptr()), pszSpec: PCWSTR(x.1.as_ptr()) }).collect();
                if !folders && !list.is_empty() {
                    d.SetFileTypes(&list)?;
                }
                d.Show((owner != 0).then(|| hwnd(owner)))?;
                let r = d.GetResults()?;
                (0..r.GetCount()?).map(|i| Ok(lh_os::util::take(r.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?))).collect()
            };
            f(ask().unwrap_or_default());
        });
    }
    /// The handle of any open window, also while windows are being drawn.
    pub fn handle(&self, w: WinId) -> Option<HWND> {
        APP_WINDOWS.with(|a| a.borrow().iter().find(|x| x.0 == w).map(|x| x.1))
    }
    /// Read the colours again: after a change of settings, theme or wallpaper.
    pub fn restyle(&self) {
        self.op(Op::Desktop);
    }
    pub fn quit(&self) {
        self.op(Op::Quit);
    }
}

thread_local! {
    /// Handles, readable even while the windows themselves are in use.
    static APP_WINDOWS: RefCell<Vec<(WinId, HWND)>> = const { RefCell::new(vec![]) };
    static MODULES: RefCell<Vec<(&'static str, &'static str, char)>> = const { RefCell::new(vec![]) };
}

pub fn copy_text(s: &str) {
    if !s.is_empty() {
        lh_os::clipboard::write(app().map_or(0, |a| id(a.0.host)), &lh_os::clipboard::Clip::Text(s.into()));
    }
}
pub fn paste_text() -> Option<String> {
    match lh_os::clipboard::read(app().map_or(0, |a| id(a.0.host)))? {
        lh_os::clipboard::Clip::Text(t) => Some(t),
        _ => None,
    }
}

/// `Ctrl+Alt+K` and the like. At least one of Ctrl, Alt, Win is needed, except for F-keys.
pub fn parse_combo(s: &str) -> Option<(HOT_KEY_MODIFIERS, VIRTUAL_KEY)> {
    let (mut m, mut k) = (HOT_KEY_MODIFIERS(0), None);
    for p in s.split('+').map(|p| p.trim().to_lowercase()) {
        match p.as_str() {
            "ctrl" => m |= MOD_CONTROL,
            "alt" => m |= MOD_ALT,
            "shift" => m |= MOD_SHIFT,
            "win" => m |= MOD_WIN,
            "space" => k = Some(VK_SPACE),
            _ => {
                let c = p.chars().next()?;
                k = Some(match p.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
                    Some(n @ 1..=24) => VIRTUAL_KEY(VK_F1.0 + n - 1),
                    _ if p.len() == 1 && c.is_ascii_alphanumeric() => VIRTUAL_KEY(c.to_ascii_uppercase() as u16),
                    _ => return None,
                });
            }
        }
    }
    let k = k?;
    let alone = (VK_F1.0..=VK_F24.0).contains(&k.0);
    (alone || (m.0 & !MOD_SHIFT.0) != 0).then_some((m, k))
}
/// The combination a key press stands for, for a field that records one.
pub fn combo_of(p: &Press) -> Option<String> {
    let win = unsafe { GetKeyState(VK_LWIN.0 as i32) < 0 };
    let key = match p.key.0 {
        0x20 => "Space".to_string(),
        c @ (0x30..=0x39 | 0x41..=0x5a) => (c as u8 as char).to_string(),
        c @ 0x70..=0x87 => format!("F{}", c - 0x6f),
        _ => return None,
    };
    let mut s = String::new();
    for (on, n) in [(win, "Win+"), (p.ctrl, "Ctrl+"), (p.alt, "Alt+"), (p.shift, "Shift+")] {
        if on {
            s += n;
        }
    }
    s += &key;
    parse_combo(&s).map(|_| s)
}

fn copy(to: &mut [u16], s: &str) {
    let mut n = 0;
    for c in s.encode_utf16().take(to.len() - 1) {
        to[n] = c;
        n += 1;
    }
    to[n] = 0;
}
fn tray(host: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: host, uID: TRAY, ..Default::default() }
}
fn show_tray(host: HWND) {
    let mut n = tray(host);
    n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    n.uCallbackMessage = WM_TRAY;
    copy(&mut n.szTip, name());
    unsafe {
        let hi = GetModuleHandleW(None).unwrap_or_default();
        n.hIcon = LoadIconW(Some(hi.into()), PCWSTR(1 as _)).or_else(|_| LoadIconW(None, IDI_APPLICATION)).unwrap_or_default();
        let _ = Shell_NotifyIconW(NIM_ADD, &n);
    }
}

/// What the user can choose about the look, in `lighthouse.toml`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Style {
    /// How much of what is behind is covered, 0.3 to 0.95.
    pub glass: f32,
    /// `#rrggbb`, or empty for the colour of the wallpaper.
    pub accent: String,
    /// `dark`, `light`, or empty for what Windows has.
    pub theme: String,
    pub animations: bool,
}
impl Default for Style {
    fn default() -> Self {
        Style { glass: 0.42, accent: String::new(), theme: String::new(), animations: true }
    }
}
fn read_look(still: bool) -> Look {
    let s: Style = if still { Style::default() } else { crate::store::load("style") };
    let sys = system_look();
    let dark = match s.theme.as_str() {
        "dark" => true,
        "light" => false,
        _ => sys.dark,
    };
    let dark = std::env::var("LIGHTHOUSE_THEME").map_or(dark, |t| t != "light");
    let from_wall = || {
        if still {
            return None;
        }
        let m = lh_os::util::monitors();
        let m = m.first()?;
        accent(&lh_os::wallpaper::pixels(&lh_os::wallpaper::current(m.x + 1, m.y + 1), 64, 40).rgba())
    };
    let a = Color::parse(&s.accent).map(vivid).or_else(from_wall).unwrap_or_else(|| vivid(rgb(0xe8955a)));
    let motion = Motion { reduced: still || !s.animations || !sys.animations, ..Default::default() };
    Look { pal: Palette::new(dark, a, s.glass), motion, transparency: sys.transparency, h24: sys.h24, week: sys.week }
}

/// Send a command to the copy that runs. False if there is none.
pub fn send(args: &[String]) -> bool {
    unsafe {
        let Ok(h) = FindWindowW(HOST, None) else { return false };
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let s = args.join("\u{1f}");
        let d = COPYDATASTRUCT { dwData: 0x4c48, cbData: s.len() as u32, lpData: s.as_ptr() as _ };
        SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&d as *const _ as isize), SMTO_ABORTIFHUNG, 4000, None);
        true
    }
}

fn make(modules: Vec<Box<dyn Module>>, make_main: Box<dyn Fn() -> (Spec, Box<dyn View>)>, still: bool) -> Result<Cx> {
    unsafe {
        let _ = OleInitialize(None);
        let hi = GetModuleHandleW(None)?;
        let icon = LoadIconW(Some(hi.into()), PCWSTR(1 as _)).unwrap_or_default();
        for (class, style) in [(CLASS, CS_DBLCLKS), (HOST, WNDCLASS_STYLES(0))] {
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style,
                lpfnWndProc: Some(proc),
                hInstance: hi.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hIcon: icon,
                lpszClassName: class,
                ..Default::default()
            });
        }
        let host = CreateWindowExW(WS_EX_TOOLWINDOW, HOST, if in_cove() { HOST_IN_COVE } else { w!("Lighthouse") }, WS_POPUP, 0, 0, 0, 0, None, None, Some(hi.into()), None)?;
        let cx = Cx(Rc::new(Inner {
            gfx: Gfx::new()?,
            host,
            wins: Default::default(),
            ops: Default::default(),
            modules: RefCell::new(modules.into_iter().map(Some).collect()),
            look: Cell::new(read_look(still)),
            next_id: Cell::new(1),
            page: Cell::new(None),
            main: Cell::new(None),
            make_main,
            noticer: Cell::new(0),
            pumping: Cell::new(false),
            drawing: Cell::new(None),
            still,
            taskbar: RegisterWindowMessageW(w!("TaskbarCreated")),
        }));
        cx.module_ids();
        APP.with(|a| *a.borrow_mut() = Some(cx.clone()));
        Ok(cx)
    }
}

/// Run until the user quits. `make_main` builds the main window each time it is opened.
pub fn run(modules: Vec<Box<dyn Module>>, make_main: impl Fn() -> (Spec, Box<dyn View>) + 'static, args: Vec<String>) -> Result<()> {
    let cx = make(modules, Box::new(make_main), false)?;
    if !in_cove() {
        show_tray(cx.0.host);
    }
    for i in 0..cx.module_ids().len() {
        cx.with(i, |m| m.start(&cx));
    }
    cx.op(Op::Command(args));
    unsafe {
        let mut m = MSG::default();
        loop {
            cx.pump();
            let soon = cx.0.wins.borrow().iter().filter_map(|w| w.next).min();
            let wait = soon.map_or(u32::MAX, |t| t.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000) as u32);
            if wait > 0 {
                MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT {
                    return Ok(());
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
}

impl Cx {
    fn each(&self, f: impl Fn(&mut dyn Module)) {
        for i in 0..self.module_ids().len() {
            self.with(i, &f);
        }
    }
    /// Do what is waiting: orders, then events, then drawing.
    fn pump(&self) {
        // Windows can call us back in the middle of anything; whoever is at work will come here again.
        if self.0.wins.try_borrow_mut().is_err() || self.0.pumping.replace(true) {
            return;
        }
        for _ in 0..64 {
            let op = self.0.ops.borrow_mut().pop_front();
            if let Some(op) = op {
                self.exec(op);
                continue;
            }
            let id = self.0.wins.borrow().iter().find(|w| !w.queue.is_empty()).map(|w| w.id);
            let Some(id) = id else { break };
            self.events(id);
        }
        let now = Instant::now();
        let due: Vec<WinId> = self.0.wins.borrow().iter().filter(|w| w.dirty || w.next.is_some_and(|t| t <= now)).map(|w| w.id).collect();
        let moving = self.0.wins.borrow().iter().any(|w| w.next.is_some_and(|t| t <= now));
        for w in due {
            self.draw(w);
        }
        self.0.pumping.set(false);
        if moving {
            // The screen's own pace.
            unsafe {
                if DwmFlush().is_err() {
                    std::thread::sleep(Duration::from_millis(12));
                }
            }
        }
        if !self.0.ops.borrow().is_empty() {
            unsafe {
                let _ = PostMessageW(Some(self.0.host), WM_NULL, WPARAM(0), LPARAM(0));
            }
        }
    }
    fn exec(&self, op: Op) {
        match op {
            Op::Open(n, spec, view) => {
                let look = self.look();
                let Ok(h) = win::create(&spec, self.0.gfx.composed(), look.pal.dark) else {
                    let mut view = view;
                    return view.closed(self);
                };
                let scale = unsafe { GetDpiForWindow(h) }.max(96) as f32 / 96.0;
                APP_WINDOWS.with(|a| a.borrow_mut().push((n, h)));
                let screen = Screen::new(&self.0.gfx, h);
                self.0.wins.borrow_mut().push(Win {
                    id: n,
                    hwnd: h,
                    spec: spec.clone(),
                    view: Some(view),
                    mem: Memory::default(),
                    screen,
                    input: Input { mouse: (-1e5, -1e5), ..Default::default() },
                    queue: Default::default(),
                    scale,
                    dirty: true,
                    next: None,
                    hot: None,
                    high: None,
                    tracked: false,
                });
                drop::accept(h, |h, d| {
                    if let Some(a) = app() {
                        a.queue(h, Ev::Drag(d));
                        a.pump();
                    }
                });
                // Painted before it shows, so that it does not flash.
                self.draw(n);
                win::show(h, &spec);
            }
            Op::Close(n) => {
                let w = {
                    let mut wins = self.0.wins.borrow_mut();
                    wins.iter().position(|w| w.id == n).map(|i| wins.remove(i))
                };
                if let Some(mut w) = w {
                    APP_WINDOWS.with(|a| a.borrow_mut().retain(|x| x.0 != n));
                    drop::refuse(w.hwnd);
                    unsafe {
                        let _ = ShowWindow(w.hwnd, SW_HIDE);
                    }
                    if let Some(mut v) = w.view.take() {
                        v.closed(self);
                    }
                    let h = w.hwnd;
                    std::mem::drop(w);
                    unsafe {
                        let _ = DestroyWindow(h);
                    }
                    if self.0.main.get() == Some(n) {
                        self.0.main.set(None);
                        if let Some(p) = self.0.page.get() {
                            self.with(p, |m| m.shown(self, false));
                        }
                    }
                    if self.0.wins.borrow().iter().all(|w| w.spec.kind == Kind::Desktop) {
                        self.0.gfx.trim();
                        lh_os::util::give_back();
                    }
                }
            }
            Op::Repaint(n) => {
                for w in self.0.wins.borrow_mut().iter_mut().filter(|w| n.is_none_or(|n| n == w.id)) {
                    w.dirty = true;
                }
            }
            Op::Place(w, at, size) => self.place_now(w, at, size),
            Op::Page(p) => {
                let open = self.0.main.get();
                let old = self.0.page.replace(p);
                if old != p || open.is_none() {
                    if let (Some(o), Some(_)) = (old.filter(|_| old != p), open) {
                        self.with(o, |m| m.shown(self, false));
                    }
                    if let Some(p) = p {
                        self.with(p, |m| m.shown(self, true));
                    }
                }
                match open {
                    Some(m) => {
                        self.repaint(m);
                        if let Some(h) = self.handle(m) {
                            win::front(h);
                        }
                    }
                    None => {
                        let (spec, view) = (self.0.make_main)();
                        self.0.main.set(Some(self.open(spec, view)));
                    }
                }
            }
            Op::Command(a) => match a.first().map(String::as_str) {
                None => self.show_main(None),
                Some("--tray") => {}
                Some("--quit") => self.quit(),
                Some(first) => match self.module_ids().iter().position(|m| m.0 == first) {
                    Some(i) if a.len() > 1 => {
                        self.with(i, |m| m.command(self, &a[1..]));
                    }
                    Some(_) => self.show_main(Some(first)),
                    None => self.show_main(None),
                },
            },
            Op::Wake(i) => {
                self.with(i, |m| m.wake(self));
            }
            Op::Timer(i, k) => {
                self.with(i, |m| m.timer(self, k));
            }
            Op::Hotkey(i, k) => {
                self.with(i, |m| m.hotkey(self, k));
            }
            Op::Notice => {
                self.with(self.0.noticer.get(), |m| m.notice(self));
            }
            Op::Menu(x, y) => {
                let mut names = vec!["Open Lighthouse".to_string()];
                let mut what = vec![None];
                for i in 0..self.module_ids().len() {
                    for (k, s) in self.with(i, |m| m.menu_items()).unwrap_or_default().into_iter().enumerate() {
                        names.push(s);
                        what.push(Some((i, k)));
                    }
                }
                let mut items: Vec<Option<&str>> = names.iter().map(|s| Some(s.as_str())).collect();
                items.extend([None, Some("Quit")]);
                match self.menu_at(&items, x, y) {
                    Some(0) => self.show_main(None),
                    Some(n) if n < what.len() => {
                        if let Some((i, k)) = what[n] {
                            self.with(i, |m| m.menu(self, k));
                        }
                    }
                    Some(_) => self.quit(),
                    None => {}
                }
            }
            Op::Desktop => {
                self.0.look.set(read_look(self.0.still));
                let dark = self.look().pal.dark;
                let all: Vec<(HWND, Spec)> = self.0.wins.borrow().iter().map(|w| (w.hwnd, w.spec.clone())).collect();
                for (h, spec) in all {
                    win::dress(h, &spec, dark);
                }
                self.0.wins.borrow_mut().iter_mut().for_each(|w| w.dirty = true);
                self.each(|m| m.desktop_changed(self));
            }
            Op::Quit => {
                self.each(|m| m.stop(self));
                let all: Vec<WinId> = self.0.wins.borrow().iter().map(|w| w.id).collect();
                for w in all {
                    self.exec(Op::Close(w));
                }
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &tray(self.0.host));
                    PostQuitMessage(0);
                }
            }
        }
    }
    fn queue(&self, h: HWND, e: Ev) {
        if let Ok(mut wins) = self.0.wins.try_borrow_mut() {
            if let Some(w) = wins.iter_mut().find(|w| w.hwnd == h) {
                w.queue.push_back(e);
            }
        }
    }
    /// Hand over events up to the next change of a button, and draw if any of them can matter.
    fn events(&self, n: WinId) {
        let mut matters = false;
        {
            let mut wins = self.0.wins.borrow_mut();
            let Some(w) = wins.iter_mut().find(|w| w.id == n) else { return };
            while let Some(e) = w.queue.pop_front() {
                let i = &mut w.input;
                match e {
                    Ev::Move(x, y) => {
                        i.mouse = (x, y);
                        let hot = w.mem.top(x, y);
                        matters |= hot != w.hot || w.mem.busy() || hot.is_some() && i.held;
                        w.hot = hot;
                        continue;
                    }
                    Ev::Leave => {
                        if !i.held {
                            i.mouse = (-1e5, -1e5);
                            w.hot = None;
                        }
                    }
                    Ev::Down(x, y, double) => {
                        i.mouse = (x, y);
                        (i.held, i.pressed, i.double) = (true, true, double);
                    }
                    Ev::Up(x, y) => {
                        i.mouse = (x, y);
                        (i.held, i.released) = (false, true);
                    }
                    Ev::Right(x, y) => {
                        i.mouse = (x, y);
                        i.right = true;
                    }
                    Ev::Wheel(d) => i.wheel += d,
                    Ev::Key(k) => i.keys.push(k),
                    Ev::Char(c) => i.text.push(c),
                    Ev::Drag(d) => match d {
                        Drag::Over(x, y) => {
                            i.mouse = (x as f32 / w.scale, y as f32 / w.scale);
                            i.dragging = true;
                        }
                        Drag::Left => i.dragging = false,
                        Drag::Dropped(x, y, list) => {
                            i.mouse = (x as f32 / w.scale, y as f32 / w.scale);
                            i.dropped = list;
                        }
                    },
                    Ev::Look => {}
                }
                matters = true;
                break;
            }
        }
        if matters {
            self.draw(n);
        }
    }
    fn draw(&self, n: WinId) {
        // Twice when something changed after it had been drawn.
        for pass in 0..3 {
            let taken = {
                let mut wins = self.0.wins.borrow_mut();
                let Some(w) = wins.iter_mut().find(|w| w.id == n) else { return };
                let Some(view) = w.view.take() else { return };
                let input = Input {
                    keys: std::mem::take(&mut w.input.keys),
                    text: std::mem::take(&mut w.input.text),
                    dropped: std::mem::take(&mut w.input.dropped),
                    ..w.input.clone()
                };
                (w.input.pressed, w.input.released, w.input.double, w.input.right, w.input.wheel) = (false, false, false, false, 0.0);
                w.dirty = false;
                w.next = None;
                let mut r = RECT::default();
                unsafe {
                    let _ = GetClientRect(w.hwnd, &mut r);
                    if IsIconic(w.hwnd).as_bool() {
                        w.view = Some(view);
                        return;
                    }
                }
                let blank = Screen::blank(&self.0.gfx, w.hwnd);
                (view, input, std::mem::take(&mut w.mem), std::mem::replace(&mut w.screen, blank), w.scale, w.spec.clone(), (r.right as u32, r.bottom as u32))
            };
            let (mut view, input, mut mem, mut screen, scale, spec, size) = taken;
            let look = self.look();
            self.0.drawing.set(Some(n));
            let mut out = (None, false, None);
            let done = screen.paint(size.0, size.1, scale, |p| out = pass_over(self, &spec, look, p, input, &mut mem, &mut *view));
            self.0.drawing.set(None);
            let ok = done.is_ok();
            {
                let mut wins = self.0.wins.borrow_mut();
                let Some(w) = wins.iter_mut().find(|w| w.id == n) else { return };
                (w.view, w.mem, w.screen) = (Some(view), mem, screen);
                w.hot = w.mem.top(w.input.mouse.0, w.input.mouse.1);
                w.next = out.0.map(|d: Duration| Instant::now() + d);
            }
            if out.2.is_some() {
                // After painting, which would give a layered window its old size back.
                self.place(n, None, out.2);
                self.repaint(n);
            }
            if !ok && self.0.gfx.recover() {
                self.repaint_all();
                return;
            }
            if !out.1 || pass == 2 {
                return;
            }
        }
    }
}

fn pass_over(cx: &Cx, spec: &Spec, look: Look, p: &mut Painter, input: Input, mem: &mut Memory, view: &mut dyn View) -> (Option<Duration>, bool, Option<(f32, f32)>) {
    if spec.glass {
        let a = p.area();
        let pal = look.pal;
        if !cx.0.gfx.composed() {
            p.fill(a, 8.0, pal.solid);
        } else if !look.transparency {
            p.fill(a, 0.0, pal.solid);
        } else {
            let (t, b) = if spec.kind == Kind::Desktop { pal.tint } else { pal.panel };
            p.fill_gradient(a, 0.0, &[(0.0, t), (1.0, b)], false);
        }
    }
    let mut ui = Ui::new(p, look, input, cx.clone(), mem);
    view.ui(&mut ui);
    ui.finish()
}

/// Draw a view into a picture, over something like a wallpaper.
pub fn picture(cx: &Cx, view: &mut dyn View, glass: bool, w: f32, h: f32, scale: f32) -> Result<lh_os::image::Pixels> {
    let mut mem = Memory::default();
    let (pw, ph) = ((w * scale) as u32, (h * scale) as u32);
    let mut bgra = vec![];
    // The first time settles what needs a second look, like scroll bars.
    for _ in 0..2 {
        bgra = cx.0.gfx.offscreen(pw, ph, scale, |p| {
            let a = p.area();
            p.fill_gradient(a, 0.0, &[(0.0, rgb(0x27406b)), (0.55, rgb(0x8a5a78)), (1.0, rgb(0xd98a5b))], false);
            if glass {
                let (t, b) = cx.look().pal.panel;
                p.fill_gradient(a, 0.0, &[(0.0, t), (1.0, b)], false);
            }
            let mut ui = Ui::new(p, cx.look(), Input { mouse: (-1e5, -1e5), ..Default::default() }, cx.clone(), &mut mem);
            view.ui(&mut ui);
            ui.finish();
        })?;
    }
    Ok(lh_os::image::Pixels { w: pw, h: ph, bgra })
}
/// For pictures: everything set up, nothing shown and nothing started.
pub fn still(modules: Vec<Box<dyn Module>>) -> Result<Cx> {
    let cx = make(modules, Box::new(|| unreachable!()), true)?;
    cx.each(|m| m.demo());
    Ok(cx)
}
pub fn set_page(cx: &Cx, i: usize) {
    cx.0.page.set(Some(i));
}

fn point(l: LPARAM) -> (i32, i32) {
    (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32)
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let Some(cx) = app() else { return DefWindowProcW(h, m, w, l) };
        if h == cx.0.host {
            return host(&cx, h, m, w, l);
        }
        let r = window(&cx, h, m, w, l);
        cx.pump();
        r.unwrap_or_else(|| DefWindowProcW(h, m, w, l))
    }
}

unsafe fn host(cx: &Cx, h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_WAKE => cx.op(Op::Wake(w.0)),
            WM_TIMER if w.0 >= 0x1000 => cx.op(Op::Timer((w.0 - 0x1000) >> 8, w.0 as u8)),
            WM_TIMER if w.0 == 1 => {
                let _ = KillTimer(Some(h), 1);
                cx.op(Op::Desktop);
            }
            WM_TIMER if w.0 == TRAY_AWAY => {
                let _ = KillTimer(Some(h), TRAY_AWAY);
                let _ = Shell_NotifyIconW(NIM_DELETE, &tray(h));
            }
            WM_HOTKEY => cx.op(Op::Hotkey(w.0 >> 8, w.0 as u8)),
            WM_TRAY => match l.0 as u32 {
                WM_LBUTTONUP => cx.show_main(None),
                WM_RBUTTONUP => {
                    let (x, y) = lh_os::util::cursor();
                    cx.op(Op::Menu(x, y));
                }
                NIN_BALLOONUSERCLICK => cx.op(Op::Notice),
                _ => {}
            },
            WM_COPYDATA => {
                let d = &*(l.0 as *const COPYDATASTRUCT);
                if d.dwData == 0x4c48 && d.cbData < 1 << 20 {
                    let b = if d.cbData == 0 { &[] } else { std::slice::from_raw_parts(d.lpData as *const u8, d.cbData as usize) };
                    let s = String::from_utf8_lossy(b);
                    cx.op(Op::Command(s.split('\u{1f}').filter(|s| !s.is_empty()).map(String::from).collect()));
                }
                return LRESULT(1);
            }
            // Several of these come at once; the last one counts.
            WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
                SetTimer(Some(h), 1, 400, None);
            }
            WM_QUERYENDSESSION => return LRESULT(1),
            WM_ENDSESSION if w.0 != 0 => cx.each(|m| m.stop(cx)),
            _ if m == cx.0.taskbar => {
                if !in_cove() {
                    show_tray(h);
                }
                // Explorer has started again, and took the windows on the desktop with it.
                cx.op(Op::Desktop);
            }
            _ => return DefWindowProcW(h, m, w, l),
        }
        cx.pump();
        LRESULT(0)
    }
}

/// None: Windows should do what it does.
unsafe fn window(cx: &Cx, h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let find = |f: &mut dyn FnMut(&mut Win)| {
        if let Ok(mut wins) = cx.0.wins.try_borrow_mut() {
            if let Some(w) = wins.iter_mut().find(|w| w.hwnd == h) {
                f(w);
            }
        }
    };
    let mut scale = unsafe { GetDpiForWindow(h) }.max(96) as f32 / 96.0;
    let at = |p: (i32, i32), k: f32| (p.0 as f32 / k, p.1 as f32 / k);
    let client = |l: LPARAM| unsafe {
        let p = point(l);
        let mut p = POINT { x: p.0, y: p.1 };
        let _ = ScreenToClient(h, &mut p);
        (p.x, p.y)
    };
    unsafe {
        match m {
            WM_NCCALCSIZE if w.0 != 0 => return Some(LRESULT(0)),
            WM_NCACTIVATE => {
                // Always drawn as active: the system's blur turns plain in windows that are not.
                return Some(DefWindowProcW(h, m, WPARAM(1), LPARAM(-1)));
            }
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_PAINT => {
                let _ = ValidateRect(Some(h), None);
                return Some(LRESULT(0));
            }
            WM_SIZE => find(&mut |w| w.dirty = true),
            WM_DPICHANGED => {
                let r = &*(l.0 as *const RECT);
                scale = w.0 as u16 as f32 / 96.0;
                find(&mut |w| {
                    w.scale = scale;
                    w.dirty = true;
                });
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                return Some(LRESULT(0));
            }
            WM_GETMINMAXINFO => {
                find(&mut |w| {
                    if let Some((mw, mh)) = w.spec.min {
                        let i = &mut *(l.0 as *mut MINMAXINFO);
                        i.ptMinTrackSize = POINT { x: (mw * scale) as i32, y: (mh * scale) as i32 };
                    }
                });
            }
            WM_NCHITTEST => {
                let p = client(l);
                let (x, y) = at(p, scale);
                let mut r = HTCLIENT;
                find(&mut |w| {
                    let mut c = RECT::default();
                    let _ = GetClientRect(h, &mut c);
                    let e = (6.0 * scale) as i32;
                    let side = |v: i32, n: i32| if v < e { 0 } else if v >= n - e { 2 } else { 1 };
                    if w.spec.min.is_some() {
                        r = match (side(p.0, c.right), side(p.1, c.bottom)) {
                            (0, 0) => HTTOPLEFT,
                            (1, 0) => HTTOP,
                            (2, 0) => HTTOPRIGHT,
                            (0, 1) => HTLEFT,
                            (2, 1) => HTRIGHT,
                            (0, 2) => HTBOTTOMLEFT,
                            (1, 2) => HTBOTTOM,
                            (2, 2) => HTBOTTOMRIGHT,
                            _ => HTCLIENT,
                        };
                    }
                    if r == HTCLIENT && win::within(&w.mem.captions, x, y) && w.mem.top(x, y).is_none() {
                        r = HTCAPTION;
                    }
                });
                return Some(LRESULT(r as isize));
            }
            WM_MOUSEMOVE => {
                let (x, y) = at(point(l), scale);
                let mut new = false;
                find(&mut |w| new = !std::mem::replace(&mut w.tracked, true));
                if new {
                    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut t);
                }
                cx.queue(h, Ev::Move(x, y));
            }
            WM_NCMOUSEMOVE => {
                let (x, y) = at(client(l), scale);
                cx.queue(h, Ev::Move(x, y));
            }
            WM_MOUSELEAVE => {
                find(&mut |w| w.tracked = false);
                cx.queue(h, Ev::Leave);
            }
            WM_MOUSEHOVER => {}
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                SetCapture(h);
                let (x, y) = at(point(l), scale);
                cx.queue(h, Ev::Down(x, y, m == WM_LBUTTONDBLCLK));
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                let (x, y) = at(point(l), scale);
                cx.queue(h, Ev::Up(x, y));
            }
            WM_RBUTTONUP => {
                let (x, y) = at(point(l), scale);
                cx.queue(h, Ev::Right(x, y));
            }
            // Left to Windows it may wait for the button itself, and we would not hear of it.
            WM_NCRBUTTONDOWN => return Some(LRESULT(0)),
            WM_NCRBUTTONUP => {
                let (x, y) = at(client(l), scale);
                cx.queue(h, Ev::Right(x, y));
                return Some(LRESULT(0));
            }
            WM_MOUSEWHEEL => cx.queue(h, Ev::Wheel((w.0 >> 16) as i16 as f32 / 120.0)),
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let down = |k: VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
                let k = VIRTUAL_KEY(w.0 as u16);
                cx.queue(h, Ev::Key(Press { key: k, ctrl: down(VK_CONTROL), shift: down(VK_SHIFT), alt: down(VK_MENU) }));
                if m == WM_SYSKEYDOWN && k == VK_F4 {
                    return None;
                }
                return Some(LRESULT(0));
            }
            // Alt+Space would open the menu of the window.
            WM_SYSCHAR => return Some(LRESULT(0)),
            WM_SYSCOMMAND if w.0 & 0xfff0 == SC_KEYMENU as usize => return Some(LRESULT(0)),
            WM_CHAR => {
                let u = w.0 as u16;
                let mut out = None;
                find(&mut |w| {
                    if (0xd800..0xdc00).contains(&u) {
                        w.high = Some(u);
                    } else {
                        let pair = [w.high.take().unwrap_or(0), u];
                        let s = if pair[0] != 0 { &pair[..] } else { &pair[1..] };
                        out = char::decode_utf16(s.iter().copied()).next().and_then(|c| c.ok());
                    }
                });
                if let Some(c) = out.filter(|c| !c.is_control()) {
                    cx.queue(h, Ev::Char(c));
                }
                return Some(LRESULT(0));
            }
            WM_ACTIVATE => {
                if w.0 as u16 == 0 {
                    let mut gone = None;
                    find(&mut |w| gone = w.spec.dismiss.then_some(w.id));
                    if let Some(n) = gone {
                        cx.close(n);
                    }
                }
                cx.queue(h, Ev::Look);
            }
            WM_EXITSIZEMOVE => {
                let mut r = RECT::default();
                let _ = GetWindowRect(h, &mut r);
                let mut v = None;
                find(&mut |w| v = w.view.take().map(|v| (w.id, v)));
                if let Some((_, mut v)) = v {
                    v.moved(cx, r.left, r.top);
                    let mut v = Some(v);
                    find(&mut |w| w.view = v.take());
                }
            }
            // Something put a program below us, or us above it.
            WM_WINDOWPOSCHANGING => {
                let mut desk = false;
                find(&mut |w| desk = w.spec.kind == Kind::Desktop);
                if desk {
                    let p = &mut *(l.0 as *mut WINDOWPOS);
                    if !p.flags.contains(SWP_NOZORDER) {
                        p.hwndInsertAfter = HWND_BOTTOM;
                    }
                }
            }
            WM_MOUSEACTIVATE => {
                let mut desk = false;
                find(&mut |w| desk = w.spec.kind == Kind::Desktop);
                if desk {
                    return Some(LRESULT(MA_NOACTIVATE as isize));
                }
            }
            WM_CLOSE => {
                let mut n = None;
                find(&mut |w| n = Some(w.id));
                if let Some(n) = n {
                    cx.close(n);
                }
                return Some(LRESULT(0));
            }
            _ => {}
        }
        None
    }
}
