//! Making windows. What happens in them is in `app`.
use smooth_shapes::Rect;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("LighthouseWindow");
pub const HOST: PCWSTR = w!("LighthouseHost");
/// The title of the host window of a copy that belongs to Cove.
pub const HOST_IN_COVE: PCWSTR = w!("Cove tools");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An ordinary window with a place on the taskbar.
    Main,
    /// Above everything, not on the taskbar; goes away when another window is used if `Spec::dismiss` is set.
    Popup,
    /// On the desktop: above the wallpaper, below every program. Never takes the keyboard unless clicked in a text field.
    Desktop,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// The middle of the screen the pointer is on.
    Center,
    /// The same, but this far down (0 to 1).
    Upper(f32),
    /// The corner by the clock of the primary screen; `n` places up for several.
    Corner(u32),
    /// Pixels of the whole desktop.
    At(i32, i32),
}
#[derive(Clone, Debug)]
pub struct Spec {
    pub kind: Kind,
    pub title: String,
    /// In device-independent pixels.
    pub size: (f32, f32),
    pub place: Place,
    /// Blur what is behind and tint it. Without this the window is clear, except for what the view draws.
    pub glass: bool,
    pub dismiss: bool,
    /// The smallest size; the window can be resized when it is set.
    pub min: Option<(f32, f32)>,
    /// Take the keyboard when it opens.
    pub focus: bool,
}
impl Spec {
    pub fn new(kind: Kind, title: &str, w: f32, h: f32) -> Spec {
        Spec { kind, title: title.into(), size: (w, h), place: Place::Center, glass: true, dismiss: false, min: None, focus: kind != Kind::Desktop }
    }
    pub fn at(self, place: Place) -> Spec {
        Spec { place, ..self }
    }
    pub fn dismiss(self) -> Spec {
        Spec { dismiss: true, ..self }
    }
    pub fn clear(self) -> Spec {
        Spec { glass: false, ..self }
    }
    pub fn quiet(self) -> Spec {
        Spec { focus: false, ..self }
    }
    pub fn min(self, w: f32, h: f32) -> Spec {
        Spec { min: Some((w, h)), ..self }
    }
}

/// Where a window goes: x, y, w, h in pixels, and the scale of its screen.
pub fn frame(s: &Spec) -> (i32, i32, i32, i32, f32) {
    let ms = lh_os::util::monitors();
    let (cx, cy) = match s.place {
        Place::At(x, y) => (x, y),
        _ => lh_os::util::cursor(),
    };
    let on = |m: &&lh_os::util::Monitor| cx >= m.x && cx < m.x + m.w && cy >= m.y && cy < m.y + m.h;
    let m = match s.place {
        Place::Corner(_) => ms.first(),
        _ => ms.iter().find(on).or(ms.first()),
    };
    let Some(m) = m else { return (0, 0, s.size.0 as i32, s.size.1 as i32, 1.0) };
    let k = m.scale;
    let px = |v: f32| (v * k).round() as i32;
    let (w, h) = (px(s.size.0), px(s.size.1));
    let (x, y) = match s.place {
        Place::Center => (m.x + (m.w - w) / 2, m.y + (m.h - h) / 2),
        Place::Upper(t) => (m.x + (m.w - w) / 2, m.y + (m.h as f32 * t) as i32),
        Place::Corner(n) => (m.x + m.w - w - px(16.0), m.y + m.h - px(64.0) - (h + px(12.0)) * (n as i32 + 1)),
        Place::At(x, y) => (x, y),
    };
    (x, y, w, h, k)
}

pub fn create(s: &Spec, composed: bool, dark: bool) -> Result<HWND> {
    let (x, y, w, h, _) = frame(s);
    unsafe {
        let hi = GetModuleHandleW(None)?;
        let mut ex = match s.kind {
            Kind::Main => WS_EX_APPWINDOW,
            Kind::Popup => WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            Kind::Desktop => WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        };
        ex |= if composed { WS_EX_NOREDIRECTIONBITMAP } else { WS_EX_LAYERED };
        // With a frame that takes no room the window gets the system's corners, shadow and backdrop.
        let mut style = WS_POPUP;
        if composed && s.glass {
            // No WS_SYSMENU: with it Windows draws its own buttons, which shine through the glass.
            style |= WS_CAPTION | if s.min.is_some() { WS_THICKFRAME } else { WINDOW_STYLE(0) } | if s.kind == Kind::Main { WS_MINIMIZEBOX } else { WINDOW_STYLE(0) };
        }
        let owner = if s.kind == Kind::Desktop { FindWindowW(w!("Progman"), None).ok() } else { None };
        let hwnd = CreateWindowExW(ex, CLASS, &HSTRING::from(&s.title), style, x, y, w, h, owner, None, Some(hi.into()), None)?;
        dress(hwnd, s, dark);
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        Ok(hwnd)
    }
}
/// The system's part of the look: corners, blur, dark frame.
pub fn dress(h: HWND, s: &Spec, dark: bool) {
    unsafe {
        let set = |a: DWMWINDOWATTRIBUTE, v: u32| {
            let _ = DwmSetWindowAttribute(h, a, &v as *const _ as _, 4);
        };
        set(DWMWA_USE_IMMERSIVE_DARK_MODE, dark as u32);
        if s.glass {
            set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0 as u32);
            set(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW.0 as u32);
            let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 });
        }
        if s.kind == Kind::Desktop {
            set(DWMWA_EXCLUDED_FROM_PEEK, 1);
            set(DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
            // Drawn as active for good, or the blur would go.
            SendMessageW(h, WM_NCACTIVATE, Some(WPARAM(1)), None);
        }
    }
}
pub fn show(h: HWND, s: &Spec) {
    unsafe {
        if s.kind == Kind::Desktop {
            let _ = SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        } else {
            let _ = ShowWindow(h, if s.focus { SW_SHOW } else { SW_SHOWNOACTIVATE });
            if s.focus {
                front(h);
            }
        }
    }
}
pub fn front(h: HWND) {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        if !SetForegroundWindow(h).as_bool() {
            lh_os::util::earn_foreground();
            let _ = SetForegroundWindow(h);
        }
    }
}
/// The part of a list of rectangles that holds a point.
pub fn within(list: &[Rect], x: f32, y: f32) -> bool {
    list.iter().any(|r| r.contains(x, y))
}
