//! Videos through Windows' own media engine, and GIFs through its picture decoder.
use crate::gif::{delay_ms, Canvas, Dispose, Place};
use crate::gpu::{function, Gpu, Texture};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PROPVARIANT};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::SetEvent;
use windows::Win32::System::Variant::{VT_UI1, VT_UI2};

type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Attributes = unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT;
type Manager = unsafe extern "system" fn(*mut u32, *mut Option<IMFDXGIDeviceManager>) -> HRESULT;
type CreateFile = unsafe extern "system" fn(MF_FILE_ACCESSMODE, MF_FILE_OPENMODE, MF_FILE_FLAGS, PCWSTR, *mut Option<IMFByteStream>) -> HRESULT;
fn mf(name: PCSTR) -> Result<unsafe extern "system" fn() -> isize> {
    function(w!("mfplat.dll"), name).ok_or_else(|| E_NOTIMPL.into())
}

/// What the engine told us, from whichever thread of its own.
#[derive(Default)]
struct Heard {
    ready: AtomicBool,
    ended: AtomicBool,
    /// 0: none; otherwise MF_MEDIA_ENGINE_ERR + 1.
    error: AtomicU32,
}
#[implement(IMFMediaEngineNotify)]
struct Listener {
    heard: Arc<Heard>,
    /// Wakes the drawing thread. Lives as long as the program.
    wake: isize,
}
impl IMFMediaEngineNotify_Impl for Listener_Impl {
    fn EventNotify(&self, event: u32, param1: usize, _: u32) -> Result<()> {
        match MF_MEDIA_ENGINE_EVENT(event as i32) {
            MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA => self.heard.ready.store(true, Ordering::Release),
            MF_MEDIA_ENGINE_EVENT_ENDED => self.heard.ended.store(true, Ordering::Release),
            MF_MEDIA_ENGINE_EVENT_ERROR => self.heard.error.store(param1 as u32 + 1, Ordering::Release),
            _ => return Ok(()),
        }
        unsafe { SetEvent(HANDLE(self.wake as _)) }
    }
}

pub struct Video {
    engine: IMFMediaEngine,
    heard: Arc<Heard>,
    _manager: IMFDXGIDeviceManager,
    /// The size it should be seen at.
    pub size: Option<(u32, u32)>,
    pub playing: bool,
}
impl Video {
    pub fn open(gpu: &Gpu, path: &str, wake: isize) -> Result<Video> {
        unsafe {
            let start: Startup = std::mem::transmute(mf(s!("MFStartup"))?);
            let attributes: Attributes = std::mem::transmute(mf(s!("MFCreateAttributes"))?);
            let manager: Manager = std::mem::transmute(mf(s!("MFCreateDXGIDeviceManager"))?);
            // Once is enough; it is never shut down, as an engine may still be winding up.
            static STARTED: std::sync::Once = std::sync::Once::new();
            let mut r = Ok(());
            STARTED.call_once(|| r = start(MF_VERSION, MFSTARTUP_FULL).ok());
            r?;
            // The decoder works on threads of its own with the same device.
            if let Ok(m) = gpu.ctx.cast::<ID3D11Multithread>() {
                let _ = m.SetMultithreadProtected(true);
            }
            let (mut token, mut man) = (0, None);
            manager(&mut token, &mut man).ok()?;
            let man = man.ok_or_else(Error::empty)?;
            man.ResetDevice(&gpu.dev, token)?;
            let mut a = None;
            attributes(&mut a, 3).ok()?;
            let a = a.ok_or_else(Error::empty)?;
            let heard = Arc::new(Heard::default());
            let ear: IMFMediaEngineNotify = Listener { heard: heard.clone(), wake }.into();
            a.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &ear)?;
            a.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &man)?;
            a.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            let f: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let engine = f.CreateInstance(0, &a)?;
            let v = Video { engine, heard, _manager: man, size: None, playing: false };
            v.engine.SetLoop(true)?;
            v.engine.SetMuted(true)?;
            v.engine.SetAutoPlay(false)?;
            // As a stream: names with # or % would be misread as an address.
            let url = BSTR::from(path);
            let stream = || -> Result<()> {
                let create: CreateFile = std::mem::transmute(mf(s!("MFCreateFile"))?);
                let mut b = None;
                create(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE, PCWSTR(HSTRING::from(path).as_ptr()), &mut b).ok()?;
                v.engine.cast::<IMFMediaEngineEx>()?.SetSourceFromByteStream(&b.ok_or_else(Error::empty)?, &url)
            };
            if stream().is_err() {
                v.engine.SetSource(&url)?;
            }
            Ok(v)
        }
    }
    pub fn volume(&self, v: f32) {
        unsafe {
            let _ = self.engine.SetVolume(v.clamp(0.0, 1.0) as f64);
            let _ = self.engine.SetMuted(v <= 0.005);
        }
    }
    pub fn play(&mut self, on: bool) {
        if self.playing != on {
            self.playing = on;
            unsafe {
                let _ = if on { self.engine.Play() } else { self.engine.Pause() };
            }
        }
    }
    pub fn error(&self) -> Option<String> {
        let e = self.heard.error.load(Ordering::Acquire);
        (e != 0).then(|| {
            match e - 1 {
                // MF_MEDIA_ENGINE_ERR_DECODE, MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED
                3 | 4 => "Windows cannot play this kind of video.",
                _ => "The video cannot be read.",
            }
            .into()
        })
    }
    /// Is there a new frame? Says when it belongs, in seconds.
    pub fn tick(&mut self) -> Option<f64> {
        if !self.heard.ready.load(Ordering::Acquire) {
            return None;
        }
        unsafe {
            // It should start over by itself; where it does not, this helps.
            if self.heard.ended.swap(false, Ordering::AcqRel) {
                let _ = self.engine.SetCurrentTime(0.0);
                let _ = self.engine.Play();
            }
            if self.size.is_none() {
                let (mut w, mut h) = (0, 0);
                self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h)).ok()?;
                if w == 0 || h == 0 {
                    return None;
                }
                // Some videos are stored narrower than they are shown.
                let (mut ax, mut ay) = (0, 0);
                if self.engine.GetVideoAspectRatio(Some(&mut ax), Some(&mut ay)).is_ok() && ax > 0 && ay > 0 {
                    h = ((w as u64 * ay as u64 / ax as u64) as u32).max(1);
                }
                self.size = Some((w, h));
            }
            let mut at = 0i64;
            // S_FALSE says that there is nothing new; the wrapper would hide that.
            let r = (Interface::vtable(&self.engine).OnVideoStreamTick)(Interface::as_raw(&self.engine), &mut at);
            (r == S_OK).then_some(at as f64 / 1e7)
        }
    }
    /// Put the frame of now on a sheet, all of it.
    pub fn transfer(&self, to: &Texture) -> Result<()> {
        let src = MFVideoNormalizedRect { left: 0.0, top: 0.0, right: 1.0, bottom: 1.0 };
        let black = MFARGB { rgbBlue: 0, rgbGreen: 0, rgbRed: 0, rgbAlpha: 255 };
        unsafe { self.engine.TransferVideoFrame(&to.tex, Some(&src), &RECT { left: 0, top: 0, right: to.w as i32, bottom: to.h as i32 }, Some(&black)) }
    }
}
impl Drop for Video {
    fn drop(&mut self) {
        unsafe {
            let _ = self.engine.Shutdown();
        }
    }
}

/// A GIF, decoded one frame at a time while it plays.
pub struct Gif {
    file: IWICBitmapDecoder,
    wic: IWICImagingFactory,
    count: u32,
    next: u32,
    pub canvas: Canvas,
    frame: Vec<u8>,
}
fn number(q: &IWICMetadataQueryReader, name: PCWSTR) -> Option<u16> {
    unsafe {
        let mut v = PROPVARIANT::default();
        q.GetMetadataByName(name, &mut v).ok()?;
        let i = &v.Anonymous.Anonymous;
        let n = match i.vt {
            VT_UI1 => Some(i.Anonymous.bVal as u16),
            VT_UI2 => Some(i.Anonymous.uiVal),
            _ => None,
        };
        let _ = PropVariantClear(&mut v);
        n
    }
}
impl Gif {
    pub fn open(path: &str) -> Result<Gif> {
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let file = wic.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
            let count = file.GetFrameCount()?;
            let (mut w, mut h) = (0, 0);
            file.GetFrame(0)?.GetSize(&mut w, &mut h)?;
            // The first frame may be smaller than the whole.
            if let Ok(q) = file.GetMetadataQueryReader() {
                w = number(&q, w!("/logscrdesc/Width")).map_or(w, |v| w.max(v as u32));
                h = number(&q, w!("/logscrdesc/Height")).map_or(h, |v| h.max(v as u32));
            }
            if w == 0 || h == 0 || w as u64 * h as u64 > 64_000_000 {
                return Err(E_INVALIDARG.into());
            }
            Ok(Gif { file, wic, count, next: 0, canvas: Canvas::new(w, h), frame: vec![] })
        }
    }
    pub fn moves(&self) -> bool {
        self.count > 1
    }
    /// Put the next frame on the canvas. Says how long it stays, in milliseconds.
    pub fn step(&mut self) -> Result<u32> {
        unsafe {
            if self.next == 0 {
                self.canvas.restart();
            }
            let f = self.file.GetFrame(self.next)?;
            self.next = (self.next + 1) % self.count.max(1);
            let mut p = Place::default();
            f.GetSize(&mut p.w, &mut p.h)?;
            let (mut wait, mut dispose) = (100, Dispose::Keep);
            if let Ok(q) = f.GetMetadataQueryReader() {
                p.x = number(&q, w!("/imgdesc/Left")).unwrap_or(0) as u32;
                p.y = number(&q, w!("/imgdesc/Top")).unwrap_or(0) as u32;
                wait = delay_ms(number(&q, w!("/grctlext/Delay")).unwrap_or(0));
                dispose = Dispose::of(number(&q, w!("/grctlext/Disposal")).unwrap_or(0) as u8);
            }
            let c = self.wic.CreateFormatConverter()?;
            c.Initialize(&f, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            self.frame.resize(p.w as usize * p.h as usize * 4, 0);
            c.CopyPixels(std::ptr::null(), p.w * 4, &mut self.frame)?;
            self.canvas.add(p, &self.frame, dispose);
            Ok(wait)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Two frames written by hand: a red 2×1, then a blue dot at the right.
    const TINY: &[u8] = &[
        b'G', b'I', b'F', b'8', b'9', b'a', 2, 0, 1, 0, 0x80, 0, 0, 255, 0, 0, 0, 0, 255, // red, blue
        0x21, 0xf9, 4, 0x04, 20, 0, 0, 0, 0x2c, 0, 0, 0, 0, 2, 0, 1, 0, 0, 2, 2, 0x04, 0x0a, 0, // 200 ms
        0x21, 0xf9, 4, 0x08, 0, 0, 0, 0, 0x2c, 1, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x4c, 0x01, 0, // no time given
        0x3b,
    ];
    #[test]
    fn a_small_gif() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let p = std::env::temp_dir().join("lh-walls-tiny.gif");
        std::fs::write(&p, TINY).unwrap();
        let mut g = Gif::open(&p.to_string_lossy()).unwrap();
        assert_eq!((g.canvas.w, g.canvas.h, g.count), (2, 1, 2));
        for _ in 0..2 {
            assert_eq!(g.step().unwrap(), 200);
            assert_eq!(g.canvas.px, [0, 0, 255, 255, 0, 0, 255, 255]);
            assert_eq!(g.step().unwrap(), 100);
            assert_eq!(g.canvas.px, [0, 0, 255, 255, 255, 0, 0, 255]);
        }
    }
}
