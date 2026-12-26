//! Stands in for the desktop of Windows where there is none, as under Wine: `desktop new|old [seconds]`.
//! `cover` is an app that fills the screen. `new` is the one of 24H2 with everything inside Progman, `old` the one before.
#[cfg(windows)]
fn main() {
    use windows::core::*;
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe {
            if m == WM_DESTROY {
                PostQuitMessage(0);
            }
            DefWindowProcW(h, m, w, l)
        }
    }
    let old = std::env::args().nth(1).is_some_and(|a| a == "old");
    let seconds: u32 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(600);
    unsafe {
        let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        for (name, colour) in [(w!("Progman"), 0x402010), (w!("WorkerW"), 0x206020), (w!("SHELLDLL_DefView"), 0xf0f0f0)] {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: name, hbrBackground: CreateSolidBrush(COLORREF(colour)), ..Default::default() });
        }
        let make = |class, ex, style, parent| CreateWindowExW(ex, class, None, style | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS, 0, 0, w, h, parent, None, None, None).unwrap();
        let none = WINDOW_EX_STYLE(0);
        if std::env::args().nth(1).is_some_and(|a| a == "cover") {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("App"), hbrBackground: CreateSolidBrush(COLORREF(0x8080)), ..Default::default() });
            let _ = SetForegroundWindow(make(w!("App"), none, WS_POPUP, None));
            SetTimer(None, 0, seconds * 1000, None);
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() && m.message != WM_TIMER {
                DispatchMessageW(&m);
            }
            return;
        }
        let icons_in;
        if old {
            make(w!("Progman"), WS_EX_TOOLWINDOW, WS_POPUP, None);
            make(w!("WorkerW"), WS_EX_TOOLWINDOW, WS_POPUP, None);
            icons_in = make(w!("WorkerW"), WS_EX_TOOLWINDOW, WS_POPUP, None);
        } else {
            icons_in = make(w!("Progman"), WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP, WS_POPUP, None);
            make(w!("WorkerW"), none, WS_CHILD, Some(icons_in));
        }
        let icons = make(w!("SHELLDLL_DefView"), none, WS_CHILD, Some(icons_in));
        let _ = SetWindowPos(icons, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        // Only a few squares of it can be seen, like icons.
        let shape = |to| {
            let all = CreateRectRgn(0, 0, 0, 0);
            for i in 0..5 {
                let r = CreateRectRgn(30, 30 + i * 110, 90, 90 + i * 110);
                CombineRgn(Some(all), Some(all), Some(r), RGN_OR);
            }
            SetWindowRgn(to, Some(all), true);
        };
        shape(icons);
        if old {
            shape(icons_in);
        }
        SetTimer(None, 0, seconds * 1000, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if m.message == WM_TIMER {
                break;
            }
            DispatchMessageW(&m);
        }
    }
}
#[cfg(not(windows))]
fn main() {}
