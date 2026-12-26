//! The few things asked of Windows here.
use crate::data::Load;
use crate::layout::Px;
use lh_os::stats::Sampler;
use lh_os::util::{monitors, text};
use windows::core::PWSTR;
use windows::Win32::Foundation::RECT;
use windows::Win32::Globalization::GetLocaleInfoEx;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug)]
pub struct Screen {
    pub name: String,
    /// Without the taskbar.
    pub work: Px,
    pub scale: f32,
}
/// The primary one first.
pub fn screens() -> Vec<Screen> {
    let mut out: Vec<Screen> = monitors()
        .into_iter()
        .map(|m| {
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let ok = unsafe { GetMonitorInfoW(HMONITOR(m.id as _), &mut i).as_bool() };
            let r = i.rcWork;
            let work = if ok && r.right > r.left && r.bottom > r.top { Px::new(r.left, r.top, r.right - r.left, r.bottom - r.top) } else { Px::new(m.x, m.y, m.w, m.h) };
            Screen { name: m.name, work, scale: m.scale }
        })
        .collect();
    if out.is_empty() {
        out.push(Screen { name: String::new(), work: Px::new(0, 0, 1280, 720), scale: 1.0 });
    }
    out
}

/// Nobody can see the desktop: a full screen program is in front, or the computer is locked.
pub fn unseen() -> bool {
    unsafe {
        let h = GetForegroundWindow();
        if !h.is_invalid() {
            let mut b = [0u16; 64];
            GetClassNameW(h, &mut b);
            let shell = matches!(text(&b).as_str(), "Progman" | "WorkerW" | "LighthouseWindow" | "LighthouseHost");
            let mut r = RECT::default();
            if !shell && GetWindowRect(h, &mut r).is_ok() {
                let all = monitors();
                // With several screens the others can still be seen.
                if all.len() == 1 && all.iter().any(|m| r.left <= m.x && r.top <= m.y && r.right >= m.x + m.w && r.bottom >= m.y + m.h) {
                    return true;
                }
            }
        }
        let (mut p, mut n) = (PWSTR::null(), 0);
        if WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut p, &mut n).is_err() || p.is_null() {
            return false;
        }
        let i = &*(p.0 as *const WTSINFOEXW);
        let locked = n as usize >= size_of::<WTSINFOEXW>() && i.Level == 1 && i.Data.WTSInfoExLevel1.SessionFlags as u32 == WTS_SESSIONSTATE_LOCK;
        WTSFreeMemory(p.0 as _);
        locked
    }
}

pub fn load(s: &mut Sampler) -> Load {
    let v = s.sample();
    let sys = std::env::var("SystemDrive").ok().and_then(|d| d.chars().next()).unwrap_or('C');
    let disk = v.disks.iter().find(|d| d.letter == sys).or(v.disks.first());
    let mut p = SYSTEM_POWER_STATUS::default();
    let _ = unsafe { GetSystemPowerStatus(&mut p) };
    Load {
        cpu: v.cpu,
        memory: v.mem_used as f32 / v.mem_total.max(1) as f32,
        memory_used: v.mem_used,
        memory_total: v.mem_total,
        disk: disk.map_or(0.0, |d| 1.0 - d.free as f32 / d.total.max(1) as f32),
        disk_free: disk.map_or(0, |d| d.free),
        // 128 in the flags: there is no battery.
        battery: (p.BatteryFlag & 128 == 0 && p.BatteryLifePercent <= 100).then_some(p.BatteryLifePercent as f32 / 100.0),
        charging: p.ACLineStatus == 1,
    }
}

/// Whether this computer is set to degrees Fahrenheit.
pub fn fahrenheit() -> bool {
    const LOCALE_IMEASURE: u32 = 0xd;
    let mut b = [0u16; 4];
    unsafe { GetLocaleInfoEx(None, LOCALE_IMEASURE, Some(&mut b)) > 0 && b[0] == b'1' as u16 }
}

pub fn alive(h: windows::Win32::Foundation::HWND) -> bool {
    unsafe { IsWindow(Some(h)).as_bool() }
}
/// The user has gone on to another program.
pub fn in_front(h: windows::Win32::Foundation::HWND) -> bool {
    unsafe { GetForegroundWindow() == h }
}
