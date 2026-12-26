//! The graphics card, as far as a wallpaper needs it: a device, small programs, and pixels in and out.
use crate::fit::Part;
use crate::scene::{self, Scene};
use lh_os::image::Pixels;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::System::LibraryLoader::*;

/// A function of a library that is only loaded when a wallpaper runs. Editions of Windows without media have some of them missing.
pub fn function(dll: PCWSTR, name: PCSTR) -> Option<unsafe extern "system" fn() -> isize> {
    unsafe { GetProcAddress(LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?, name) }
}

type Compile = unsafe extern "system" fn(*const u8, usize, PCSTR, *const D3D_SHADER_MACRO, *mut core::ffi::c_void, PCSTR, PCSTR, u32, u32, *mut Option<ID3DBlob>, *mut Option<ID3DBlob>) -> HRESULT;
fn bytes(b: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()) }
}
pub fn compile(code: &str, entry: PCSTR, target: PCSTR) -> std::result::Result<Vec<u8>, String> {
    let f = function(w!("d3dcompiler_47.dll"), s!("D3DCompile")).ok_or("Windows has no compiler for scenes.")?;
    unsafe {
        let f: Compile = std::mem::transmute(f);
        let (mut out, mut err) = (None, None);
        // No other files can be included: the include handler is missing on purpose.
        let r = f(code.as_ptr(), code.len(), s!("scene"), std::ptr::null(), std::ptr::null_mut(), entry, target, 1 << 15, 0, &mut out, &mut err);
        match out {
            Some(b) if r.is_ok() => Ok(bytes(&b).to_vec()),
            _ => Err(err.map_or(r.message(), |e| String::from_utf8_lossy(bytes(&e)).trim_end_matches(['\0', '\n']).to_string())),
        }
    }
}
/// The two halves of a program, ready for the card.
pub struct Code {
    vs: Vec<u8>,
    ps: Vec<u8>,
}
pub fn build(code: &str) -> std::result::Result<Code, String> {
    Ok(Code { vs: compile(code, s!("vs"), s!("vs_4_0"))?, ps: compile(code, s!("ps"), s!("ps_4_0"))? })
}
/// Compile a scene, but do not wait for it forever.
pub fn build_scene(s: &Scene) -> std::result::Result<Code, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let code = scene::program(s);
    lh_os::util::thread("scene", move || {
        let _ = tx.send(build(&code));
    });
    rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap_or_else(|_| Err("It takes too long to prepare.".into()))
}

const PICTURE: &str = "
cbuffer Frame : register(b0) { float4 Part; float4 Place; };
Texture2D pic : register(t0);
SamplerState smp : register(s0);
void vs(uint i : SV_VertexID, out float4 pos : SV_Position, out float2 uv : TEXCOORD0) {
    float2 t = float2((i << 1) & 2, i & 2);
    uv = lerp(Part.xy, Part.zw, t);
    pos = float4(t.x * 2.0 - 1.0, 1.0 - t.y * 2.0, 0.0, 1.0);
}
float4 ps(float4 pos : SV_Position, float2 uv : TEXCOORD0) : SV_Target { return float4(pic.Sample(smp, uv).rgb, 1.0); }
";

pub struct Program {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
}
pub struct Gpu {
    pub dev: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    frame: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    picture: Option<Program>,
}
pub struct Texture {
    pub tex: ID3D11Texture2D,
    pub view: ID3D11ShaderResourceView,
    pub w: u32,
    pub h: u32,
}

impl Gpu {
    /// On the graphics card, or on the processor for small pictures.
    pub fn new(hardware: bool) -> Result<Gpu> {
        unsafe {
            let base = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            let mut tries = vec![(D3D_DRIVER_TYPE_WARP, base)];
            if hardware {
                tries.splice(0..0, [(D3D_DRIVER_TYPE_HARDWARE, base | D3D11_CREATE_DEVICE_VIDEO_SUPPORT), (D3D_DRIVER_TYPE_HARDWARE, base)]);
            } else {
                tries.push((D3D_DRIVER_TYPE_HARDWARE, base));
            }
            let (mut dev, mut ctx, mut last) = (None, None, Error::empty());
            for (kind, flags) in tries {
                match D3D11CreateDevice(None, kind, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx)) {
                    Ok(()) => break,
                    Err(e) => last = e,
                }
            }
            let (Some(dev), Some(ctx)) = (dev, ctx) else { return Err(last) };
            let (mut frame, mut sampler) = (None, None);
            dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: 32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, None, Some(&mut frame))?;
            let clamp = D3D11_TEXTURE_ADDRESS_CLAMP;
            dev.CreateSamplerState(&D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: clamp, AddressV: clamp, AddressW: clamp, MaxLOD: f32::MAX, ComparisonFunc: D3D11_COMPARISON_NEVER, MaxAnisotropy: 1, ..Default::default() }, Some(&mut sampler))?;
            Ok(Gpu { dev, ctx, frame: frame.ok_or_else(Error::empty)?, sampler: sampler.ok_or_else(Error::empty)?, picture: None })
        }
    }
    pub fn program(&self, c: &Code) -> Result<Program> {
        unsafe {
            let (mut vs, mut ps) = (None, None);
            self.dev.CreateVertexShader(&c.vs, None, Some(&mut vs))?;
            self.dev.CreatePixelShader(&c.ps, None, Some(&mut ps))?;
            Ok(Program { vs: vs.ok_or_else(Error::empty)?, ps: ps.ok_or_else(Error::empty)? })
        }
    }
    pub fn target(&self, t: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView> {
        unsafe {
            let mut v = None;
            self.dev.CreateRenderTargetView(t, None, Some(&mut v))?;
            v.ok_or_else(Error::empty)
        }
    }
    unsafe fn run(&self, p: &Program, texture: Option<(&Texture, &ID3D11SamplerState)>, to: &ID3D11RenderTargetView, at: (i32, i32, i32, i32), values: &[f32; 8]) {
        unsafe {
            let c = &self.ctx;
            // The video player draws with the same context, and leaves its own things set.
            c.ClearState();
            if let Some((t, s)) = texture {
                c.PSSetShaderResources(0, Some(&[Some(t.view.clone())]));
                c.PSSetSamplers(0, Some(&[Some(s.clone())]));
            }
            c.UpdateSubresource(&self.frame, 0, None, values.as_ptr() as _, 0, 0);
            c.OMSetRenderTargets(Some(&[Some(to.clone())]), None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: at.0 as f32, TopLeftY: at.1 as f32, Width: (at.2 - at.0) as f32, Height: (at.3 - at.1) as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
            c.IASetInputLayout(None);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&p.vs, None);
            c.PSSetShader(&p.ps, None);
            c.VSSetConstantBuffers(0, Some(&[Some(self.frame.clone())]));
            c.PSSetConstantBuffers(0, Some(&[Some(self.frame.clone())]));
            c.Draw(3, 0);
        }
    }
    pub fn draw_scene(&self, p: &Program, to: &ID3D11RenderTargetView, w: u32, h: u32, time: f32, accent: [f32; 3]) {
        unsafe { self.run(p, None, to, (0, 0, w as i32, h as i32), &[w as f32, h as f32, time, w as f32 / h.max(1) as f32, accent[0], accent[1], accent[2], 0.0]) }
    }
    /// A part of a picture at a place of the target; the rest is black.
    pub fn draw_picture(&mut self, t: &Texture, part: Part, to: &ID3D11RenderTargetView, at: (i32, i32, i32, i32)) -> Result<()> {
        if self.picture.is_none() {
            let c = build(PICTURE).map_err(|e| Error::new(E_FAIL, e))?;
            self.picture = Some(self.program(&c)?);
        }
        unsafe {
            self.ctx.ClearRenderTargetView(to, &[0.0, 0.0, 0.0, 1.0]);
            if let Some(p) = &self.picture {
                self.run(p, Some((t, &self.sampler)), to, at, &[part.0, part.1, part.2, part.3, 0.0, 0.0, 0.0, 0.0]);
            }
            // It may be drawn into next.
            self.ctx.PSSetShaderResources(0, Some(&[None]));
        }
        Ok(())
    }
    fn texture(&self, w: u32, h: u32, usage: D3D11_USAGE, bind: D3D11_BIND_FLAG, cpu: u32, data: Option<&[u8]>) -> Result<ID3D11Texture2D> {
        let d = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: usage,
            BindFlags: bind.0 as u32,
            CPUAccessFlags: cpu,
            MiscFlags: 0,
        };
        let s = data.map(|b| D3D11_SUBRESOURCE_DATA { pSysMem: b.as_ptr() as _, SysMemPitch: w * 4, SysMemSlicePitch: 0 });
        let mut t = None;
        unsafe { self.dev.CreateTexture2D(&d, s.as_ref().map(|s| s as _), Some(&mut t))? };
        t.ok_or_else(Error::empty)
    }
    /// A picture on the card. Its pixels can be replaced with `upload`.
    pub fn picture(&self, w: u32, h: u32, bgra: &[u8]) -> Result<Texture> {
        if w == 0 || h == 0 || bgra.len() < w as usize * h as usize * 4 {
            return Err(E_INVALIDARG.into());
        }
        self.seen(self.texture(w, h, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0, Some(bgra))?, w, h)
    }
    /// An empty one that something else draws into, such as the video player.
    pub fn sheet(&self, w: u32, h: u32) -> Result<Texture> {
        self.seen(self.texture(w, h, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET, 0, None)?, w, h)
    }
    fn seen(&self, tex: ID3D11Texture2D, w: u32, h: u32) -> Result<Texture> {
        let mut view = None;
        unsafe { self.dev.CreateShaderResourceView(&tex, None, Some(&mut view))? };
        Ok(Texture { tex, view: view.ok_or_else(Error::empty)?, w, h })
    }
    pub fn upload(&self, t: &Texture, bgra: &[u8]) {
        if bgra.len() >= t.w as usize * t.h as usize * 4 {
            unsafe { self.ctx.UpdateSubresource(&t.tex, 0, None, bgra.as_ptr() as _, t.w * 4, 0) }
        }
    }
    pub fn canvas(&self, w: u32, h: u32) -> Result<(ID3D11Texture2D, ID3D11RenderTargetView)> {
        let t = self.texture(w, h, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET, 0, None)?;
        let v = self.target(&t)?;
        Ok((t, v))
    }
    pub fn read(&self, t: &ID3D11Texture2D) -> Result<Pixels> {
        unsafe {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            t.GetDesc(&mut d);
            let copy = self.texture(d.Width, d.Height, D3D11_USAGE_STAGING, D3D11_BIND_FLAG(0), D3D11_CPU_ACCESS_READ.0 as u32, None)?;
            self.ctx.CopyResource(&copy, t);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let mut bgra = Vec::with_capacity((d.Width * d.Height * 4) as usize);
            for y in 0..d.Height as usize {
                bgra.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), d.Width as usize * 4));
            }
            self.ctx.Unmap(&copy, 0);
            bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
            Ok(Pixels { w: d.Width, h: d.Height, bgra })
        }
    }
    /// One picture of a scene, not on any screen.
    pub fn shoot(&self, s: &Scene, w: u32, h: u32, time: f32, accent: [f32; 3]) -> std::result::Result<Pixels, String> {
        let c = build_scene(s)?;
        let go = || {
            let p = self.program(&c)?;
            let (t, v) = self.canvas(w, h)?;
            self.draw_scene(&p, &v, w, h, time, accent);
            self.read(&t)
        };
        go().map_err(|e| e.message())
    }
}
/// The moment every scene starts with; its thumbnail and its still show the same.
pub const START: f32 = 24.0;

#[cfg(test)]
mod tests {
    use super::*;
    /// Draws every scene of ours. With a folder `Z:\tmp\scenes` the pictures are kept there: small ones for the page too.
    #[test]
    fn scenes_draw() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let g = Gpu::new(false).unwrap();
        let dir = std::path::Path::new(r"Z:\tmp\scenes");
        for s in scene::builtin() {
            for (n, t) in [("a", START), ("b", START + 7.0)] {
                let p = g.shoot(&s, 960, 600, t, [0.91, 0.58, 0.35]).unwrap_or_else(|e| panic!("{}: {e}", s.id));
                let low = p.bgra.iter().step_by(4).min().unwrap();
                let high = p.bgra.iter().step_by(4).max().unwrap();
                assert!(high - low > 20, "{} is one colour", s.id);
                if dir.is_dir() {
                    lh_os::image::save_png(&dir.join(format!("{}-{n}.png", s.id)), &p).unwrap();
                }
            }
        }
    }
    #[test]
    fn errors_name_the_line() {
        let s = scene::parse("bad", "\n---\nfloat3 scene(float2 p, float2 uv) {\n return nothing;\n}").unwrap();
        let e = build_scene(&s).err().unwrap();
        assert!(e.contains("bad"), "{e}");
    }
}
