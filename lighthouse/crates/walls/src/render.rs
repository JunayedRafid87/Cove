//! The drawing thread. It has the graphics device, draws at the chosen pace, and sleeps for good while nothing moves.
use crate::fit;
use crate::gpu::{self, Gpu, Program, Texture};
use crate::media::{Gif, Video};
use crate::rules::Patience;
use crate::scene::Scene;
use lh_os::image::Pixels;
use lh_os::util::hwnd;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, PostMessageW};
use windows_numerics::Matrix3x2;

/// Scenes are soft; more pixels than this would only cost power.
const MOST: u32 = 1_700_000;
/// The still of a video is taken this many seconds in: many begin black.
const STILL_AT: f64 = 1.5;

#[derive(Clone, Debug)]
pub enum What {
    Scene(Box<Scene>, [f32; 3]),
    Video(String),
    Gif(String),
    /// A picture that is slowly moved over.
    Drift(String),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tune {
    pub fps: u32,
    pub volume: f32,
    /// Show all of it, with black beside it, rather than fill the screen.
    pub whole: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    /// 0 for none: then only the still is made.
    pub hwnd: isize,
    pub w: u32,
    pub h: u32,
}
pub enum Cmd {
    Show(What),
    Tune(Tune),
    Surfaces(Vec<Surface>),
    /// Which of them move.
    Moving(Vec<bool>),
    /// This window became visible: what was presented before may be lost.
    Visible(usize),
    Quit,
}
pub enum News {
    /// A frame for Windows' own wallpaper.
    Still(Pixels),
    /// It cannot be shown; why.
    Failed(String),
}

/// Orders for the drawing thread.
pub struct Orders {
    list: Mutex<VecDeque<Cmd>>,
    /// Handle of an event that is never closed, as the media engine may use it late.
    pub event: isize,
    /// Counts how often all windows were given up.
    pub let_go: AtomicU32,
}
impl Orders {
    pub fn new() -> Arc<Orders> {
        let e = unsafe { CreateEventW(None, false, false, None) }.unwrap_or_default();
        Arc::new(Orders { list: Default::default(), event: e.0 as isize, let_go: AtomicU32::new(0) })
    }
    pub fn send(&self, c: Cmd) {
        self.list.lock().unwrap_or_else(|e| e.into_inner()).push_back(c);
        unsafe {
            let _ = SetEvent(HANDLE(self.event as _));
        }
    }
    fn take(&self) -> VecDeque<Cmd> {
        std::mem::take(&mut *self.list.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// What a window shows: a chain of buffers, stretched over the window by Windows.
struct Shown {
    surface: Surface,
    chain: Option<Chain>,
    /// Its first frame is still to come.
    fresh: bool,
    moving: bool,
}
struct Chain {
    /// None: there is no window, only the still is wanted.
    chain: Option<IDXGISwapChain1>,
    back: ID3D11Texture2D,
    view: ID3D11RenderTargetView,
    w: u32,
    h: u32,
    _comp: Option<(IDCompositionDevice, IDCompositionTarget, IDCompositionVisual)>,
}
impl Chain {
    fn new(g: &Gpu, s: &Surface, w: u32, h: u32) -> Result<Chain> {
        unsafe {
            if s.hwnd == 0 {
                let (back, view) = g.canvas(w, h)?;
                return Ok(Chain { chain: None, back, view, w, h, _comp: None });
            }
            let dx: IDXGIDevice1 = g.dev.cast()?;
            let _ = dx.SetMaximumFrameLatency(1);
            let f: IDXGIFactory2 = dx.GetAdapter()?.GetParent()?;
            let mut d = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: 0,
                ..Default::default()
            };
            let h_ = hwnd(s.hwnd);
            let mut comp = None;
            // The desktop of Windows 11 24H2 has no surface of its own, so only the flip kind can show there.
            let made = f.CreateSwapChainForHwnd(&g.dev, h_, &d, None, None).or_else(|e| {
                if e.code() == E_ACCESSDENIED {
                    return Err(e);
                }
                let c = f.CreateSwapChainForComposition(&g.dev, &DXGI_SWAP_CHAIN_DESC1 { SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, ..d }, None)?;
                let dev: IDCompositionDevice = DCompositionCreateDevice(&dx.cast::<IDXGIDevice>()?)?;
                let t = dev.CreateTargetForHwnd(h_, true)?;
                let v = dev.CreateVisual()?;
                v.SetContent(&c)?;
                v.SetTransform2(&Matrix3x2 { M11: s.w as f32 / w as f32, M12: 0.0, M21: 0.0, M22: s.h as f32 / h as f32, M31: 0.0, M32: 0.0 })?;
                t.SetRoot(&v)?;
                dev.Commit()?;
                comp = Some((dev, t, v));
                Ok::<_, Error>(c)
            });
            let chain = match made {
                Ok(c) => c,
                Err(e) if e.code() == E_ACCESSDENIED => return Err(e),
                Err(_) => {
                    d.SwapEffect = DXGI_SWAP_EFFECT_DISCARD;
                    d.AlphaMode = DXGI_ALPHA_MODE_UNSPECIFIED;
                    d.BufferCount = 1;
                    f.CreateSwapChainForHwnd(&g.dev, h_, &d, None, None)?
                }
            };
            let _ = f.MakeWindowAssociation(h_, DXGI_MWA_NO_WINDOW_CHANGES | DXGI_MWA_NO_ALT_ENTER);
            let back: ID3D11Texture2D = chain.GetBuffer(0)?;
            let view = g.target(&back)?;
            Ok(Chain { chain: Some(chain), back, view, w, h, _comp: comp })
        }
    }
}

enum Player {
    Scene { program: Program, scale: f32, accent: [f32; 3], fps: u32 },
    /// Its frames go to a sheet first: the player holds on to what it draws into, and a window must be free of that.
    Video { video: Video, sheet: Option<Texture>, since: Instant, first: Option<Instant> },
    Gif { gif: Gif, tex: Texture, left: i64 },
    Drift { tex: Texture },
}

/// Why a frame was not drawn.
enum Bad {
    /// The device is gone; make another.
    Lost,
    Say(String),
}
impl From<Error> for Bad {
    fn from(e: Error) -> Bad {
        match e.code() {
            DXGI_ERROR_DEVICE_REMOVED | DXGI_ERROR_DEVICE_RESET | DXGI_ERROR_DEVICE_HUNG | DXGI_ERROR_DRIVER_INTERNAL_ERROR => Bad::Lost,
            _ => Bad::Say(format!("The graphics card refused: {}", e.message())),
        }
    }
}

struct Renderer {
    orders: Arc<Orders>,
    tell: Box<dyn Fn(News)>,
    /// Window and message that hear about first frames.
    host: (isize, u32),
    gpu: Option<Gpu>,
    what: Option<What>,
    player: Option<Player>,
    shown: Vec<Shown>,
    tune: Tune,
    time: f32,
    want_still: bool,
    patience: Patience,
    /// The card is still busy with this frame.
    pending: Option<(ID3D11Query, Instant)>,
    lost: u32,
    lost_at: Option<Instant>,
}

/// The drawing thread itself. Ends with `Cmd::Quit`.
pub fn run(orders: Arc<Orders>, host: (isize, u32), tell: Box<dyn Fn(News)>) {
    let mut r = Renderer {
        orders,
        tell,
        host,
        gpu: None,
        what: None,
        player: None,
        shown: vec![],
        tune: Tune { fps: 30, volume: 0.0, whole: false },
        time: gpu::START,
        want_still: false,
        patience: Default::default(),
        pending: None,
        lost: 0,
        lost_at: None,
    };
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        // The usual timers of Windows are too coarse for an even picture.
        let timer = CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0).or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0)).unwrap_or_default();
        let event = HANDLE(r.orders.event as _);
        let mut last = Instant::now();
        let mut due = Instant::now();
        loop {
            for c in r.orders.take() {
                if matches!(c, Cmd::Quit) {
                    r.close();
                    let _ = CloseHandle(timer);
                    return;
                }
                r.order(c);
            }
            if !r.active() {
                r.rest();
                WaitForSingleObject(event, INFINITE);
                last = Instant::now();
                due = last;
                continue;
            }
            let now = Instant::now();
            if now < due {
                let ticks = -(((due - now).as_nanos() / 100) as i64).max(1);
                if timer.is_invalid() || SetWaitableTimer(timer, &ticks, 0, None, None, false).is_err() {
                    WaitForSingleObject(event, (due - now).as_millis() as u32 + 1);
                } else {
                    WaitForMultipleObjects(&[event, timer], false, 1000);
                }
                continue;
            }
            let dt = (now - last).min(Duration::from_millis(200));
            last = now;
            // Keep to the beat, but do not try to catch up.
            let every = Duration::from_secs_f64(1.0 / r.rate() as f64);
            due = if now - due > every { now + every } else { due + every };
            match r.frame(dt) {
                Ok(()) => {}
                Err(Bad::Lost) => {
                    r.lose();
                    due = now + Duration::from_secs(1);
                }
                // Its window went away under it, as when Explorer starts anew: others will come.
                Err(Bad::Say(_)) if r.orphaned() => {}
                Err(Bad::Say(s)) => r.fail(s),
            }
        }
    }
}

impl Renderer {
    fn order(&mut self, c: Cmd) {
        match c {
            Cmd::Show(w) => {
                self.player = None;
                self.pending = None;
                self.what = Some(w);
                self.time = gpu::START;
                self.want_still = true;
                self.patience = Default::default();
                self.lost = 0;
                self.shown.iter_mut().for_each(|s| s.fresh = true);
            }
            Cmd::Tune(t) => {
                if t.whole != self.tune.whole {
                    self.shown.iter_mut().for_each(|s| s.fresh = true);
                }
                self.tune = t;
                if let Some(Player::Video { video, .. }) = &self.player {
                    video.volume(t.volume);
                }
            }
            Cmd::Surfaces(list) => {
                self.let_go();
                self.shown = list.into_iter().map(|surface| Shown { surface, chain: None, fresh: true, moving: false }).collect();
                self.orders.let_go.fetch_add(1, Ordering::Release);
            }
            Cmd::Moving(m) => self.shown.iter_mut().zip(m).for_each(|(s, m)| s.moving = m),
            Cmd::Visible(i) => {
                if let Some(s) = self.shown.get_mut(i) {
                    s.fresh = true;
                }
            }
            Cmd::Quit => {}
        }
    }
    fn orphaned(&mut self) -> bool {
        let n = self.shown.len();
        self.shown.retain(|s| s.surface.hwnd == 0 || unsafe { IsWindow(Some(hwnd(s.surface.hwnd))) }.as_bool());
        n != self.shown.len()
    }
    fn active(&self) -> bool {
        self.what.is_some() && !self.shown.is_empty() && (self.want_still || self.shown.iter().any(|s| s.fresh || s.moving))
    }
    fn rate(&self) -> u32 {
        let own = match &self.player {
            Some(Player::Scene { fps, .. }) => *fps,
            // Slow enough not to need more.
            Some(Player::Drift { .. }) => 30,
            _ => 60,
        };
        self.tune.fps.clamp(1, 60).min(own)
    }
    /// Nothing will happen for a while.
    fn rest(&mut self) {
        self.pending = None;
        if let Some(Player::Video { video, .. }) = &mut self.player {
            video.play(false);
        }
        if let Some(d) = self.gpu.as_ref().and_then(|g| g.dev.cast::<IDXGIDevice3>().ok()) {
            unsafe { d.Trim() }
        }
    }
    /// Give up all windows. The card only lets go of them once it is told to forget what was drawn last.
    fn let_go(&mut self) {
        self.pending = None;
        let clear = |g: &Option<Gpu>| {
            if let Some(g) = g {
                unsafe {
                    g.ctx.ClearState();
                    g.ctx.Flush();
                }
            }
        };
        clear(&self.gpu);
        self.shown.clear();
        clear(&self.gpu);
    }
    fn close(&mut self) {
        self.let_go();
        self.player = None;
        self.gpu = None;
    }
    fn fail(&mut self, why: String) {
        self.what = None;
        self.player = None;
        self.pending = None;
        (self.tell)(News::Failed(why));
    }
    fn lose(&mut self) {
        self.player = None;
        self.pending = None;
        self.shown.iter_mut().for_each(|s| (s.chain, s.fresh) = (None, true));
        self.gpu = None;
        // Losing it now and then is normal, as after a new driver. Again and again is the fault of what is drawn.
        if self.lost_at.is_some_and(|t| t.elapsed() > Duration::from_secs(120)) {
            self.lost = 0;
        }
        self.lost += 1;
        self.lost_at = Some(Instant::now());
        if self.lost >= 3 {
            self.fail("It is too much for the graphics card, so it was stopped.".into());
        }
    }
    fn load(&mut self) -> std::result::Result<(), Bad> {
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new(true)?);
        }
        let (Some(g), Some(what)) = (&self.gpu, &self.what) else { return Ok(()) };
        let most = self.shown.iter().map(|s| s.surface.w.max(s.surface.h)).max().unwrap_or(1920);
        self.player = Some(match what {
            What::Scene(s, accent) => {
                let code = gpu::build_scene(s).map_err(|e| Bad::Say(format!("This scene has a mistake: {e}")))?;
                Player::Scene { program: g.program(&code)?, scale: s.about.scale, accent: *accent, fps: s.about.fps }
            }
            What::Video(p) => {
                let v = Video::open(g, p, self.orders.event).map_err(|e| {
                    Bad::Say(if e.code() == E_NOTIMPL { "Windows has no media player here, so videos cannot be shown.".into() } else { format!("The video cannot be opened: {}", e.message()) })
                })?;
                v.volume(self.tune.volume);
                Player::Video { video: v, sheet: None, since: Instant::now(), first: None }
            }
            What::Gif(p) => {
                let mut gif = Gif::open(p).map_err(|_| Bad::Say("The GIF cannot be read.".into()))?;
                let left = gif.step().map_err(|_| Bad::Say("The GIF cannot be read.".into()))? as i64;
                let tex = g.picture(gif.canvas.w, gif.canvas.h, &gif.canvas.px)?;
                Player::Gif { gif, tex, left }
            }
            What::Drift(p) => {
                let i = lh_os::image::load(p, (most as f32 * 1.4) as u32).map_err(|_| Bad::Say("The picture cannot be read.".into()))?;
                Player::Drift { tex: g.picture(i.w, i.h, &i.bgra)? }
            }
        });
        Ok(())
    }
    fn frame(&mut self, dt: Duration) -> std::result::Result<(), Bad> {
        if self.player.is_none() {
            self.load()?;
        }
        let Some(g) = &mut self.gpu else { return Ok(()) };
        let Some(player) = &mut self.player else { return Ok(()) };
        // Is the card done with the frame before?
        if let Some((q, since)) = &self.pending {
            let mut done = BOOL(0);
            unsafe { g.ctx.GetData(q, Some(&mut done as *mut _ as _), size_of::<BOOL>() as u32, 0)? };
            let ms = since.elapsed().as_millis() as u32;
            if !done.as_bool() && ms < 2500 {
                unsafe { g.dev.GetDeviceRemovedReason()? };
                return Ok(());
            }
            self.pending = None;
            if matches!(player, Player::Scene { .. }) && self.patience.frame(ms) {
                return Err(Bad::Say("It is too heavy for this computer, so it was stopped.".into()));
            }
        }
        let moving = self.shown.iter().any(|s| s.moving);
        if moving {
            self.time += dt.as_secs_f32();
            // Six hours; beyond that small steps get lost in the number.
            if self.time > 21600.0 {
                self.time = gpu::START;
            }
        }
        let mut new = true;
        let mut still_ok = true;
        match player {
            Player::Video { video, sheet, since, first } => {
                if let Some(e) = video.error() {
                    return Err(Bad::Say(e));
                }
                video.play(true);
                new = video.tick().is_some();
                if new {
                    first.get_or_insert_with(Instant::now);
                    let most = self.shown.iter().fold((1, 1), |m, s| (s.surface.w.max(m.0), s.surface.h.max(m.1)));
                    let size = fit::enough(video.size.unwrap_or(most), most);
                    if sheet.as_ref().is_none_or(|t| (t.w, t.h) != size) {
                        *sheet = Some(g.sheet(size.0, size.1)?);
                    }
                    if let Some(t) = sheet {
                        video.transfer(t)?;
                    }
                } else if first.is_none() && since.elapsed() > Duration::from_secs(20) {
                    return Err(Bad::Say("Windows cannot play this video.".into()));
                }
                // The last frame stays on the sheet, for a window that is new.
                new |= first.is_some() && self.shown.iter().any(|s| s.fresh);
                still_ok = first.is_some_and(|f| f.elapsed().as_secs_f64() >= STILL_AT);
            }
            Player::Gif { gif, tex, left } => {
                if gif.moves() && moving {
                    *left -= dt.as_millis() as i64;
                    new = *left <= 0;
                    let mut n = 0;
                    while *left <= 0 && n < 8 {
                        *left += gif.step()? as i64;
                        n += 1;
                    }
                    *left = (*left).max(0);
                    if new {
                        g.upload(tex, &gif.canvas.px);
                    }
                } else {
                    new = false;
                }
            }
            _ => {}
        }
        let mut drawn = false;
        let mut still = None;
        for (i, s) in self.shown.iter_mut().enumerate() {
            let take = self.want_still && still_ok && still.is_none();
            if !(s.fresh || new && (s.moving || take)) || matches!(player, Player::Video { .. }) && !new {
                continue;
            }
            let size = (s.surface.w.max(1), s.surface.h.max(1));
            let (w, h) = match player {
                Player::Scene { scale, .. } => fit::reduced(size, *scale, MOST),
                _ => size,
            };
            if s.chain.as_ref().is_none_or(|c| (c.w, c.h) != (w, h)) {
                unsafe { g.ctx.ClearState() };
                s.chain = None;
                unsafe { g.ctx.Flush() };
                // The window may not be quite free yet of what showed there before.
                let mut made = Chain::new(g, &s.surface, w, h);
                for _ in 0..5 {
                    if !made.as_ref().is_err_and(|e| e.code() == E_ACCESSDENIED) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(30));
                    unsafe { g.ctx.Flush() };
                    made = Chain::new(g, &s.surface, w, h);
                }
                s.chain = Some(made?);
            }
            let Some(c) = &s.chain else { continue };
            let lay = |src: (u32, u32)| if self.tune.whole { ((0.0, 0.0, 1.0, 1.0), fit::contain(src, (w, h))) } else { (fit::cover(src, (w, h)), (0, 0, w as i32, h as i32)) };
            match player {
                Player::Scene { program, accent, .. } => g.draw_scene(program, &c.view, w, h, self.time, *accent),
                Player::Video { sheet: Some(tex), .. } | Player::Gif { tex, .. } => {
                    let (part, at) = lay((tex.w, tex.h));
                    g.draw_picture(tex, part, &c.view, at)?;
                }
                Player::Video { .. } => continue,
                Player::Drift { tex } => {
                    let part = fit::drift(fit::cover((tex.w, tex.h), (w, h)), self.time - gpu::START);
                    g.draw_picture(tex, part, &c.view, (0, 0, w as i32, h as i32))?;
                }
            }
            if take {
                still = Some(g.read(&c.back)?);
            }
            if let Some(c) = &c.chain {
                unsafe { c.Present(1, DXGI_PRESENT(0)).ok()? };
            }
            if std::mem::take(&mut s.fresh) {
                unsafe {
                    let _ = PostMessageW(Some(hwnd(self.host.0)), self.host.1, WPARAM(i), LPARAM(s.surface.hwnd));
                }
            }
            drawn = true;
        }
        if drawn && self.pending.is_none() {
            let mut q = None;
            unsafe {
                g.dev.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut q))?;
                if let Some(q) = q {
                    g.ctx.End(&q);
                    g.ctx.Flush();
                    self.pending = Some((q, Instant::now()));
                }
            }
        }
        if let Some(p) = still {
            self.want_still = false;
            (self.tell)(News::Still(p));
        }
        Ok(())
    }
}
