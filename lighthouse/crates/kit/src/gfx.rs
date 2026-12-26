//! One Direct2D device for the process, and the two ways a window can show what is painted:
//! DirectComposition, and a layered window where that is missing.
use crate::painter::{Painter, Shared};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::Matrix3x2;

pub struct Gfx {
    pub factory: ID2D1Factory1,
    pub shared: Rc<Shared>,
    device: RefCell<ID2D1Device>,
    d3d: RefCell<ID3D11Device>,
    comp: RefCell<Option<IDCompositionDesktopDevice>>,
    generation: Cell<u64>,
}

/// Painting happens on the processor: a page is a few milliseconds of work, and a device on the
/// graphics card costs some 80 MB of driver memory and keeps a laptop's card awake.
fn d3d_device() -> Result<ID3D11Device> {
    unsafe {
        let mut dev = None;
        let mut last = Error::empty();
        for kind in [D3D_DRIVER_TYPE_WARP, D3D_DRIVER_TYPE_HARDWARE] {
            match D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None) {
                Ok(()) => break,
                Err(e) => last = e,
            }
        }
        dev.ok_or(last)
    }
}

fn composition(d: &ID2D1Device) -> Option<IDCompositionDesktopDevice> {
    if std::env::var_os("LIGHTHOUSE_SOFT").is_some() {
        return None;
    }
    unsafe { DCompositionCreateDevice2(d).ok() }
}

impl Gfx {
    pub fn new() -> Result<Rc<Gfx>> {
        unsafe {
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d3d = d3d_device()?;
            let device = factory.CreateDevice(&d3d.cast::<IDXGIDevice>()?)?;
            let comp = composition(&device);
            Ok(Rc::new(Gfx { shared: Rc::new(Shared::new(&factory)?), factory, comp: RefCell::new(comp), device: RefCell::new(device), d3d: RefCell::new(d3d), generation: Cell::new(1) }))
        }
    }
    pub fn composed(&self) -> bool {
        self.comp.borrow().is_some()
    }
    pub fn generation(&self) -> u64 {
        self.generation.get()
    }
    /// Call when painting fails. True when the device was replaced and everything must be repainted.
    pub fn recover(&self) -> bool {
        unsafe {
            if self.d3d.borrow().GetDeviceRemovedReason().is_ok() {
                return false;
            }
            let Ok(d3d) = d3d_device() else { return false };
            let Ok(device) = d3d.cast::<IDXGIDevice>().and_then(|x| self.factory.CreateDevice(&x)) else { return false };
            if self.comp.borrow().is_some() {
                *self.comp.borrow_mut() = composition(&device);
            }
            *self.d3d.borrow_mut() = d3d;
            *self.device.borrow_mut() = device;
            self.generation.set(self.generation.get() + 1);
            true
        }
    }
    /// Give back memory kept for speed; called when no window is open.
    pub fn trim(&self) {
        unsafe {
            self.device.borrow().ClearResources(0);
            if let Ok(d) = self.d3d.borrow().cast::<IDXGIDevice3>() {
                d.Trim();
            }
        }
    }
    /// Paint into memory. Pixels are premultiplied BGRA.
    pub fn offscreen(&self, w: u32, h: u32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<Vec<u8>> {
        unsafe {
            let dc = self.device.borrow().CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
            let mut props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: format, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET, ..Default::default() };
            let size = D2D_SIZE_U { width: w, height: h };
            let target = dc.CreateBitmap(size, None, 0, &props)?;
            props.bitmapOptions = D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
            let read = dc.CreateBitmap(size, None, 0, &props)?;
            dc.SetTarget(&target);
            dc.BeginDraw();
            dc.Clear(None);
            let base = Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: 0.0, M32: 0.0 };
            draw(&mut Painter::new(&dc, self, base, scale, (w as f32 / scale, h as f32 / scale)));
            dc.EndDraw(None, None)?;
            read.CopyFromBitmap(None, &target, None)?;
            let m = read.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h as usize {
                out.extend_from_slice(std::slice::from_raw_parts(m.bits.add(y * m.pitch as usize), w as usize * 4));
            }
            read.Unmap()?;
            Ok(out)
        }
    }
}

/// What a window shows.
pub struct Screen {
    gfx: Rc<Gfx>,
    hwnd: HWND,
    comp: Option<Composed>,
}
struct Composed {
    _target: IDCompositionTarget,
    visual: IDCompositionVisual2,
    surface: Option<(IDCompositionSurface, (u32, u32))>,
    generation: u64,
}

impl Screen {
    pub fn new(gfx: &Rc<Gfx>, hwnd: HWND) -> Screen {
        Screen { gfx: gfx.clone(), hwnd, comp: Self::compose(gfx, hwnd) }
    }
    /// Stands in while the real one is in use.
    pub fn blank(gfx: &Rc<Gfx>, hwnd: HWND) -> Screen {
        Screen { gfx: gfx.clone(), hwnd, comp: None }
    }
    fn compose(gfx: &Rc<Gfx>, hwnd: HWND) -> Option<Composed> {
        let c = gfx.comp.borrow();
        let c = c.as_ref()?;
        unsafe {
            let t = c.CreateTargetForHwnd(hwnd, true).ok()?;
            let v = c.CreateVisual().ok()?;
            t.SetRoot(&v).ok()?;
            Some(Composed { _target: t, visual: v, surface: None, generation: gfx.generation() })
        }
    }
    /// Forget the pixels, for a window that is hidden.
    pub fn drop_pixels(&mut self) {
        if let Some(c) = &mut self.comp {
            c.surface = None;
            unsafe {
                let _ = c.visual.SetContent(None);
                if let Some(d) = self.gfx.comp.borrow().as_ref() {
                    let _ = d.Commit();
                }
            }
        }
    }
    pub fn paint(&mut self, w: u32, h: u32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<()> {
        let (w, h) = (w.max(1), h.max(1));
        if self.comp.as_ref().is_some_and(|c| c.generation != self.gfx.generation()) {
            self.comp = None;
            self.comp = Self::compose(&self.gfx, self.hwnd);
        }
        let Some(c) = &mut self.comp else { return self.layered(w, h, scale, draw) };
        unsafe {
            let d = self.gfx.comp.borrow();
            let d = d.as_ref().ok_or_else(Error::empty)?;
            let fresh = c.surface.as_ref().is_none_or(|s| s.1 != (w, h));
            if fresh {
                c.surface = Some((d.CreateSurface(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?, (w, h)));
            }
            let s = &c.surface.as_ref().unwrap().0;
            let mut at = POINT::default();
            let dc: ID2D1DeviceContext = s.BeginDraw(None, &mut at)?;
            dc.SetDpi(96.0, 96.0);
            let base = Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: at.x as f32, M32: at.y as f32 };
            dc.SetTransform(&base);
            dc.Clear(None);
            draw(&mut Painter::new(&dc, &self.gfx, base, scale, (w as f32 / scale, h as f32 / scale)));
            s.EndDraw()?;
            if fresh {
                c.visual.SetContent(s)?;
            }
            d.Commit()
        }
    }
    fn layered(&self, w: u32, h: u32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<()> {
        let px = self.gfx.offscreen(w, h, scale, draw)?;
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let made = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0);
            if let Ok(b) = &made {
                std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u8, px.len());
                let old = SelectObject(dc, (*b).into());
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
                let _ = UpdateLayeredWindow(self.hwnd, Some(screen), None, Some(&SIZE { cx: w as i32, cy: h as i32 }), Some(dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
                SelectObject(dc, old);
                let _ = DeleteObject((*b).into());
            }
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            made.map(|_| ())
        }
    }
}
