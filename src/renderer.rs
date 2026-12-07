//! Direct3D 11 frame pipeline (port of RainRenderer.swift).
//!
//!  0. shapes    – neon tubes / panels / streaks (½ res), blurred at three radii (½, ¼, ⅛ res)
//!  1. scene     – the world behind the glass + bokeh (½ res, HDR)
//!  2. blur      – heavy gaussian of the scene, seen through condensation (⅙ res)
//!  3. water     – drops splatted as metaballs: R = height, G = height·radius (½ res)
//!  4. fog       – persistent condensation map: R = fog, G = wetness (½ res, ping-pong)
//!  5. composite – refraction, fog, micro-beads, tonemap (swap chain, sRGB)
//!
//! Every size here is relative to the swap chain, which is itself smaller than the window
//! (see `render_scale`): DXGI stretches it on scan-out for free.

use crate::clock::NeonClock;
use crate::drops::DropSimulation;
use crate::scenes::{Scene, SceneWorld, MAX_LIGHTS, MAX_SHAPES};
use crate::util::*;
use windows::core::{Interface, Result};
use windows::Win32::Foundation::{DXGI_STATUS_OCCLUDED, HWND};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

const MAX_DROPS: usize = 4096;
const WINDSCREEN_INCLINE: f32 = 0.6;
const STREET_SHIFT: f32 = 0.006;
const BOKEH_SHIFT: f32 = 0.016;
const GLASS_SHIFT: f32 = 0.030;

const RGBA16F: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
const RG16F: DXGI_FORMAT = DXGI_FORMAT_R16G16_FLOAT;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Uniforms {
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    d: [f32; 4],
    e: [f32; 4],
    f: [f32; 4],
    k: [f32; 4],
    g: [f32; 4],
    h: [f32; 4],
    m: [f32; 4],
}

macro_rules! shader {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".cso"))
    };
}

/// Everything compiled once and shared by every window.
pub struct Gpu {
    pub device: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    factory: IDXGIFactory2,
    vs_full: ID3D11VertexShader,
    vs_bokeh: ID3D11VertexShader,
    vs_shape: ID3D11VertexShader,
    vs_drop: ID3D11VertexShader,
    ps_blur: ID3D11PixelShader,
    ps_down: ID3D11PixelShader,
    ps_scene: ID3D11PixelShader,
    ps_bokeh: ID3D11PixelShader,
    ps_shape: ID3D11PixelShader,
    ps_drop: ID3D11PixelShader,
    ps_fog: ID3D11PixelShader,
    ps_pane: ID3D11PixelShader,
    ps_composite: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    additive: ID3D11BlendState,
    raster: ID3D11RasterizerState,
    cb_uniforms: ID3D11Buffer,
    cb_draw: ID3D11Buffer,
    cb_blur: ID3D11Buffer,
    drops_buf: ID3D11Buffer,
    drops_srv: ID3D11ShaderResourceView,
    lights_buf: ID3D11Buffer,
    lights_srv: ID3D11ShaderResourceView,
    shapes_buf: ID3D11Buffer,
    shapes_srv: ID3D11ShaderResourceView,
    blank_srv: ID3D11ShaderResourceView,
}

pub struct Target {
    _tex: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
    w: u32,
    h: u32,
}

impl Gpu {
    pub fn new() -> Result<Gpu> {
        unsafe {
            let mut device = None;
            let mut ctx = None;
            let levels = [D3D_FEATURE_LEVEL_11_0];
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                              Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx))?;
            let device: ID3D11Device = device.unwrap();
            let ctx = ctx.unwrap();
            let factory: IDXGIFactory2 = CreateDXGIFactory1()?;
            // never queue more than one frame: lower latency, no wasted work
            if let Ok(dx) = device.cast::<IDXGIDevice1>() { let _ = dx.SetMaximumFrameLatency(1); }

            let vs = |b: &[u8]| -> Result<ID3D11VertexShader> {
                let mut s = None;
                device.CreateVertexShader(b, None, Some(&mut s))?;
                Ok(s.unwrap())
            };
            let ps = |b: &[u8]| -> Result<ID3D11PixelShader> {
                let mut s = None;
                device.CreatePixelShader(b, None, Some(&mut s))?;
                Ok(s.unwrap())
            };

            let sd = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut sampler = None;
            device.CreateSamplerState(&sd, Some(&mut sampler))?;

            let mut bd = D3D11_BLEND_DESC::default();
            bd.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_ONE,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_ONE,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut additive = None;
            device.CreateBlendState(&bd, Some(&mut additive))?;

            let rd = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                DepthClipEnable: true.into(),
                ..Default::default()
            };
            let mut raster = None;
            device.CreateRasterizerState(&rd, Some(&mut raster))?;

            let cb = |size: u32| -> Result<ID3D11Buffer> {
                let d = D3D11_BUFFER_DESC {
                    ByteWidth: size,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    ..Default::default()
                };
                let mut b = None;
                device.CreateBuffer(&d, None, Some(&mut b))?;
                Ok(b.unwrap())
            };
            let structured = |stride: u32, count: u32| -> Result<(ID3D11Buffer, ID3D11ShaderResourceView)> {
                let d = D3D11_BUFFER_DESC {
                    ByteWidth: stride * count,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
                    StructureByteStride: stride,
                };
                let mut b = None;
                device.CreateBuffer(&d, None, Some(&mut b))?;
                let b: ID3D11Buffer = b.unwrap();
                let sd = D3D11_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_UNKNOWN,
                    ViewDimension: D3D11_SRV_DIMENSION_BUFFER,
                    Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                        Buffer: D3D11_BUFFER_SRV {
                            Anonymous1: D3D11_BUFFER_SRV_0 { FirstElement: 0 },
                            Anonymous2: D3D11_BUFFER_SRV_1 { NumElements: count },
                        },
                    },
                };
                let mut v = None;
                device.CreateShaderResourceView(&b, Some(&sd), Some(&mut v))?;
                Ok((b, v.unwrap()))
            };
            let (drops_buf, drops_srv) = structured(32, MAX_DROPS as u32)?;
            let (lights_buf, lights_srv) = structured(32, MAX_LIGHTS as u32)?;
            let (shapes_buf, shapes_srv) = structured(64, MAX_SHAPES as u32)?;

            let blank_srv = texture_srv(&device, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, &[0, 0, 0, 255], 4)?;

            Ok(Gpu {
                vs_full: vs(shader!("fullscreenVertex"))?,
                vs_bokeh: vs(shader!("bokehVertex"))?,
                vs_shape: vs(shader!("shapeVertex"))?,
                vs_drop: vs(shader!("dropVertex"))?,
                ps_blur: ps(shader!("blurFragment"))?,
                ps_down: ps(shader!("downFragment"))?,
                ps_scene: ps(shader!("sceneFragment"))?,
                ps_bokeh: ps(shader!("bokehFragment"))?,
                ps_shape: ps(shader!("shapeFragment"))?,
                ps_drop: ps(shader!("dropFragment"))?,
                ps_fog: ps(shader!("fogFragment"))?,
                ps_pane: ps(shader!("paneFragment"))?,
                ps_composite: ps(shader!("compositeFragment"))?,
                sampler: sampler.unwrap(),
                additive: additive.unwrap(),
                raster: raster.unwrap(),
                cb_uniforms: cb(std::mem::size_of::<Uniforms>() as u32)?,
                cb_draw: cb(16)?,
                cb_blur: cb(16)?,
                drops_buf, drops_srv, lights_buf, lights_srv, shapes_buf, shapes_srv, blank_srv,
                device, ctx, factory,
            })
        }
    }

    fn target(&self, w: u32, h: u32, format: DXGI_FORMAT) -> Result<Target> {
        let (w, h) = (w.max(1), h.max(1));
        let d = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        unsafe {
            let mut t = None;
            self.device.CreateTexture2D(&d, None, Some(&mut t))?;
            let t: ID3D11Texture2D = t.unwrap();
            let (mut rtv, mut srv) = (None, None);
            self.device.CreateRenderTargetView(&t, None, Some(&mut rtv))?;
            self.device.CreateShaderResourceView(&t, None, Some(&mut srv))?;
            Ok(Target { _tex: t, rtv: rtv.unwrap(), srv: srv.unwrap(), w, h })
        }
    }

    fn upload<T: Copy>(&self, buf: &ID3D11Buffer, data: &[T]) {
        if data.is_empty() { return; }
        unsafe {
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            if self.ctx.Map(buf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m)).is_ok() {
                std::ptr::copy_nonoverlapping(data.as_ptr() as *const u8, m.pData as *mut u8, std::mem::size_of_val(data));
                self.ctx.Unmap(buf, 0);
            }
        }
    }
}

/// An immutable texture from CPU pixels.
pub fn texture_srv(device: &ID3D11Device, w: u32, h: u32, format: DXGI_FORMAT, data: &[u8], pitch: u32)
                   -> Result<ID3D11ShaderResourceView> {
    let d = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_IMMUTABLE,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    let init = D3D11_SUBRESOURCE_DATA { pSysMem: data.as_ptr() as *const _, SysMemPitch: pitch, SysMemSlicePitch: 0 };
    unsafe {
        let mut t = None;
        device.CreateTexture2D(&d, Some(&init), Some(&mut t))?;
        let mut v = None;
        device.CreateShaderResourceView(&t.unwrap(), None, Some(&mut v))?;
        Ok(v.unwrap())
    }
}

struct Targets {
    scene: Target,
    small: Target,
    small_tmp: Target,
    blur: Target,
    water: Target,
    pane: Target,
    fog: [Target; 2],
    shapes: Target,
    half_tmp: Target,
    sharp: Target,
    quarter: Target,
    quarter_tmp: Target,
    soft: Target,
    eighth: Target,
    eighth_tmp: Target,
    haze: Target,
}

pub struct Options {
    pub scene: Scene,
    pub clock: bool,
    pub heavy_rain: bool,
    pub still_camera: bool,
    pub detail: f32,
}

/// One window's renderer: its swap chain, its targets and its own world.
pub struct Renderer {
    swap: IDXGISwapChain1,
    backbuffer: Option<ID3D11RenderTargetView>,
    size: (u32, u32),
    targets: Option<Targets>,
    sim: DropSimulation,
    world: Box<dyn SceneWorld>,
    scene: Scene,
    clock: Option<NeonClock>,
    heavy_rain: bool,
    still_camera: bool,
    seed: f32,
    camera_phase: [f32; 4],
    time: f32,
    drift: f32,
    fog_index: usize,
    needs_fog_init: bool,
    needs_pane_bake: bool,
    drops: Vec<GpuDrop>,
    pub occluded: bool,
    /// Save the next frame as a PNG (see shot.rs).
    pub capture: Option<String>,
}

impl Renderer {
    pub fn new(gpu: &Gpu, hwnd: HWND, w: u32, h: u32, opts: &Options, world_seed: u64, drop_seed: u64) -> Result<Renderer> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w.max(8),
            Height: h.max(8),
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        };
        let swap = unsafe {
            let s = gpu.factory.CreateSwapChainForHwnd(&gpu.device, hwnd, &desc, None, None)?;
            let _ = gpu.factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES);
            s
        };
        let mut sim = DropSimulation::new(drop_seed, opts.detail);
        if opts.scene == Scene::Traffic { sim.incline = WINDSCREEN_INCLINE; }
        sim.rain_intensity = if opts.heavy_rain { 2.0 } else { 1.0 };
        let mut prng = Rng::new(world_seed.wrapping_mul(0x9E37_79B9));
        let camera_phase = [prng.range(0.0, 6.283), prng.range(0.0, 6.283), prng.range(0.0, 6.283), prng.range(0.0, 6.283)];
        let mut r = Renderer {
            swap,
            backbuffer: None,
            size: (0, 0),
            targets: None,
            sim,
            world: opts.scene.make_world(world_seed.wrapping_mul(2_654_435_761)),
            scene: opts.scene,
            clock: if opts.clock { Some(NeonClock::new(world_seed.wrapping_mul(0x2545_F491_4F6C_DD1D))) } else { None },
            heavy_rain: opts.heavy_rain,
            still_camera: opts.still_camera,
            seed: (world_seed % 1000) as f32 / 1000.0,
            camera_phase,
            time: 0.0,
            drift: if opts.still_camera { 0.0 } else { 1.0 },
            fog_index: 0,
            needs_fog_init: true,
            needs_pane_bake: true,
            drops: Vec::with_capacity(MAX_DROPS),
            occluded: false,
            capture: None,
        };
        r.resize(gpu, w, h)?;
        Ok(r)
    }

    /// New swap chain size (the render resolution, not the window's).
    pub fn resize(&mut self, gpu: &Gpu, w: u32, h: u32) -> Result<()> {
        let (w, h) = (w.max(8), h.max(8));
        if (w, h) == self.size && self.backbuffer.is_some() { return Ok(()); }
        unsafe {
            gpu.ctx.OMSetRenderTargets(None, None);
            self.backbuffer = None;
            if self.size != (0, 0) {
                self.swap.ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            }
            let bb: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            let rd = D3D11_RENDER_TARGET_VIEW_DESC {
                Format: DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
                ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            let mut rtv = None;
            gpu.device.CreateRenderTargetView(&bb, Some(&rd), Some(&mut rtv))?;
            self.backbuffer = rtv;
        }
        self.size = (w, h);
        let (hw, hh) = (w / 2, h / 2);
        let (sw, sh) = (w / 6, h / 6);
        let (qw, qh) = (w / 4, h / 4);
        let (ew, eh) = (w / 8, h / 8);
        self.targets = Some(Targets {
            scene: gpu.target(hw, hh, RGBA16F)?,
            small: gpu.target(sw, sh, RGBA16F)?,
            small_tmp: gpu.target(sw, sh, RGBA16F)?,
            blur: gpu.target(sw, sh, RGBA16F)?,
            water: gpu.target(hw, hh, RG16F)?,
            pane: gpu.target(hw, hh, RGBA16F)?,
            fog: [gpu.target(hw, hh, RG16F)?, gpu.target(hw, hh, RG16F)?],
            shapes: gpu.target(hw, hh, RGBA16F)?,
            half_tmp: gpu.target(hw, hh, RGBA16F)?,
            sharp: gpu.target(hw, hh, RGBA16F)?,
            quarter: gpu.target(qw, qh, RGBA16F)?,
            quarter_tmp: gpu.target(qw, qh, RGBA16F)?,
            soft: gpu.target(qw, qh, RGBA16F)?,
            eighth: gpu.target(ew, eh, RGBA16F)?,
            eighth_tmp: gpu.target(ew, eh, RGBA16F)?,
            haze: gpu.target(ew, eh, RGBA16F)?,
        });
        self.fog_index = 0;
        self.needs_fog_init = true;
        self.needs_pane_bake = true;
        Ok(())
    }

    fn camera_position(&mut self, dt: f32) -> Vec2 {
        self.drift += ((if self.still_camera { 0.0 } else { 1.0 }) - self.drift) * (dt * 1.5).min(1.0);
        let t = self.time;
        let p = self.camera_phase;
        let x = 0.6 * (t * 0.31 + p[0]).sin() + 0.4 * (t * 0.19 + p[1]).sin();
        let y = 0.55 * (t * 0.23 + p[2]).sin() + 0.3 * (t * 0.13 + p[3]).sin();
        v2(x, y * 0.7) * self.drift
    }

    /// Simulates and draws one frame, then presents with `sync` vertical blanks (0 = don't wait).
    pub fn render(&mut self, gpu: &Gpu, dt: f32, sync: u32) {
        let (width, height) = self.size;
        // Covered or display off: don't draw at all, only check now and then.
        if self.occluded {
            let hr = unsafe { self.swap.Present(0, DXGI_PRESENT_TEST) };
            if hr == DXGI_STATUS_OCCLUDED { return; }
            self.occluded = false;
        }
        let Some(backbuffer) = self.backbuffer.clone() else { return };
        let Some(t) = self.targets.take() else { return };

        self.time += dt;
        let aspect = width as f32 / height as f32;
        self.sim.update(dt, aspect);
        self.world.set_keep_clock_corner_clear(self.clock.is_some());
        self.world.update(dt, aspect);
        self.sim.write(&mut self.drops);
        let drop_count = self.drops.len().min(MAX_DROPS);
        let lights = self.world.lights();
        let light_count = lights.len().min(MAX_LIGHTS);
        let shapes = self.world.shapes();
        let shape_count = shapes.len().min(MAX_SHAPES);
        let opaque = if self.scene.opaque_shapes() { shape_count } else { self.world.opaque_shape_count().min(shape_count) };
        gpu.upload(&gpu.drops_buf, &self.drops[..drop_count]);
        gpu.upload(&gpu.lights_buf, &lights[..light_count]);
        gpu.upload(&gpu.shapes_buf, &shapes[..shape_count]);

        let mut u = Uniforms {
            a: [aspect, self.time, dt, if self.needs_fog_init { 1.0 } else { 0.0 }],
            b: [width as f32, height as f32, t.water.w as f32, t.water.h as f32],
            c: [1.0, 0.0, 0.8, 0.11],
            d: [16.0, 7.0, 1.0, self.seed],
            e: self.world.scene_params(),
            m: self.scene.shader_params(),
            ..Default::default()
        };
        let cam = self.camera_position(dt);
        let street = -cam * STREET_SHIFT;
        let lights_off = -cam * BOKEH_SHIFT;
        let pane = -cam * GLASS_SHIFT;
        u.f = [street.x, street.y, lights_off.x * aspect, lights_off.y];
        u.k = [pane.x, pane.y, 1.0 + 2.2 * GLASS_SHIFT, 1.0 + 2.2 * STREET_SHIFT];
        self.needs_fog_init = false;

        let mut clock_srvs: [Option<ID3D11ShaderResourceView>; 4] = Default::default();
        if let Some(clock) = self.clock.as_mut() {
            let (region, level) = clock.update(&gpu.device, dt, aspect);
            u.g = region;
            u.h = [level, 1.0, 0.0, 0.0];
            for (i, s) in clock.textures().iter().enumerate() { clock_srvs[i] = Some(s.clone()); }
        }
        u.h[2] = if self.heavy_rain { 1.0 } else { 0.0 };
        u.h[3] = if self.scene == Scene::Traffic { 1.0 - 0.55 * WINDSCREEN_INCLINE } else { 1.0 };
        gpu.upload(&gpu.cb_uniforms, std::slice::from_ref(&u));

        let ctx = &gpu.ctx;
        unsafe {
            ctx.IASetInputLayout(None);
            ctx.RSSetState(&gpu.raster);
            ctx.VSSetConstantBuffers(0, Some(&[Some(gpu.cb_uniforms.clone()), Some(gpu.cb_draw.clone()), Some(gpu.cb_blur.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(gpu.cb_uniforms.clone()), Some(gpu.cb_draw.clone()), Some(gpu.cb_blur.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(gpu.sampler.clone())]));
        }

        // 0b. neon tubes, panels and streaks, then their three blurs
        let blank = &gpu.blank_srv;
        let mut shape_layers = [blank.clone(), blank.clone(), blank.clone()];
        if shape_count > 0 {
            self.pass(gpu, &t.shapes, Some([0.0; 4]));
            unsafe {
                ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                ctx.VSSetShader(&gpu.vs_shape, None);
                ctx.PSSetShader(&gpu.ps_shape, None);
                ctx.VSSetShaderResources(0, Some(&[Some(gpu.shapes_srv.clone())]));
                if opaque > 0 {
                    ctx.OMSetBlendState(None, None, 0xffff_ffff);
                    self.set_base(gpu, 0);
                    ctx.DrawInstanced(4, opaque as u32, 0, 0);
                }
                if shape_count > opaque {
                    ctx.OMSetBlendState(&gpu.additive, None, 0xffff_ffff);
                    self.set_base(gpu, opaque as u32);
                    ctx.DrawInstanced(4, (shape_count - opaque) as u32, 0, 0);
                }
            }
            // radii as fractions of the screen height: 0.35 %, 1.2 %, 6 %
            self.blur(gpu, &t.shapes, &t.half_tmp, &t.sharp, (t.sharp.h as f32 * 0.0035).max(0.8));
            self.downsample(gpu, &t.shapes, &t.quarter);
            self.blur(gpu, &t.quarter, &t.quarter_tmp, &t.soft, (t.soft.h as f32 * 0.012).max(0.8));
            self.downsample(gpu, &t.quarter, &t.eighth);
            self.blur(gpu, &t.eighth, &t.eighth_tmp, &t.haze, (t.haze.h as f32 * 0.06).max(0.8));
            shape_layers = [t.sharp.srv.clone(), t.soft.srv.clone(), t.haze.srv.clone()];
        }

        // 1. scene behind the glass, then the bokeh lights on top
        self.pass(gpu, &t.scene, Some([0.0, 0.0, 0.0, 1.0]));
        unsafe {
            ctx.OMSetBlendState(None, None, 0xffff_ffff);
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&gpu.vs_full, None);
            ctx.PSSetShader(&gpu.ps_scene, None);
            let c = |i: usize| clock_srvs[i].clone().or_else(|| Some(blank.clone()));
            ctx.PSSetShaderResources(0, Some(&[
                Some(blank.clone()), c(0), c(1), c(2), c(3),
                Some(shape_layers[0].clone()), Some(shape_layers[1].clone()), Some(shape_layers[2].clone()),
            ]));
            ctx.Draw(3, 0);
            if light_count > 0 {
                ctx.OMSetBlendState(&gpu.additive, None, 0xffff_ffff);
                ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                ctx.VSSetShader(&gpu.vs_bokeh, None);
                ctx.PSSetShader(&gpu.ps_bokeh, None);
                ctx.VSSetShaderResources(0, Some(&[Some(gpu.lights_srv.clone())]));
                self.set_base(gpu, 0);
                ctx.DrawInstanced(4, light_count as u32, 0, 0);
            }
        }

        // 2. heavy blur for the condensation layer
        self.downsample(gpu, &t.scene, &t.small);
        self.blur(gpu, &t.small, &t.small_tmp, &t.blur, (t.small.h as f32 * 0.03).max(2.0));

        // 3. water height field
        self.pass(gpu, &t.water, Some([0.0; 4]));
        if drop_count > 0 {
            unsafe {
                ctx.OMSetBlendState(&gpu.additive, None, 0xffff_ffff);
                ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                ctx.VSSetShader(&gpu.vs_drop, None);
                ctx.PSSetShader(&gpu.ps_drop, None);
                ctx.VSSetShaderResources(0, Some(&[Some(gpu.drops_srv.clone())]));
                self.set_base(gpu, 0);
                ctx.DrawInstanced(4, drop_count as u32, 0, 0);
            }
        }

        // 4. condensation / wetness memory (ping-pong)
        let src = self.fog_index;
        let dst = 1 - src;
        self.fog_index = dst;
        self.pass(gpu, &t.fog[dst], None);
        self.fullscreen(gpu, &gpu.ps_fog, &[t.fog[src].srv.clone(), t.water.srv.clone()]);

        // 4b. the pane's static noise, once per size
        if self.needs_pane_bake {
            self.pass(gpu, &t.pane, None);
            self.fullscreen(gpu, &gpu.ps_pane, &[]);
            self.needs_pane_bake = false;
        }

        // 5. composite to the swap chain
        unsafe {
            ctx.PSSetShaderResources(0, Some(&[None, None, None, None, None, None, None, None]));
            ctx.OMSetRenderTargets(Some(&[Some(backbuffer)]), None);
            ctx.RSSetViewports(Some(&[viewport(width, height)]));
        }
        self.fullscreen(gpu, &gpu.ps_composite,
                        &[t.scene.srv.clone(), t.blur.srv.clone(), t.water.srv.clone(), t.fog[dst].srv.clone(), t.pane.srv.clone()]);

        self.targets = Some(t);
        if let Some(path) = self.capture.take() { let _ = self.save(gpu, &path); }
        let hr = unsafe { self.swap.Present(sync, DXGI_PRESENT(0)) };
        if hr == DXGI_STATUS_OCCLUDED { self.occluded = true; }
    }

    fn save(&self, gpu: &Gpu, path: &str) -> Result<()> {
        unsafe {
            let bb: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            bb.GetDesc(&mut d);
            d.Usage = D3D11_USAGE_STAGING;
            d.BindFlags = 0;
            d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            d.MiscFlags = 0;
            let mut st = None;
            gpu.device.CreateTexture2D(&d, None, Some(&mut st))?;
            let st = st.unwrap();
            gpu.ctx.CopyResource(&st, &bb);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            gpu.ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let data = std::slice::from_raw_parts(m.pData as *const u8, m.RowPitch as usize * d.Height as usize);
            let _ = crate::shot::write_png(path, d.Width, d.Height, data, m.RowPitch as usize);
            gpu.ctx.Unmap(&st, 0);
        }
        Ok(())
    }

    fn set_base(&self, gpu: &Gpu, base: u32) {
        gpu.upload(&gpu.cb_draw, &[base, 0, 0, 0]);
    }

    /// Binds `target` as the only render target (unbinding every texture first).
    fn pass(&self, gpu: &Gpu, target: &Target, clear: Option<[f32; 4]>) {
        unsafe {
            gpu.ctx.PSSetShaderResources(0, Some(&[None, None, None, None, None, None, None, None]));
            gpu.ctx.OMSetRenderTargets(Some(&[Some(target.rtv.clone())]), None);
            gpu.ctx.RSSetViewports(Some(&[viewport(target.w, target.h)]));
            if let Some(c) = clear { gpu.ctx.ClearRenderTargetView(&target.rtv, &c); }
        }
    }

    fn fullscreen(&self, gpu: &Gpu, ps: &ID3D11PixelShader, srvs: &[ID3D11ShaderResourceView]) {
        unsafe {
            let ctx = &gpu.ctx;
            ctx.OMSetBlendState(None, None, 0xffff_ffff);
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&gpu.vs_full, None);
            ctx.PSSetShader(ps, None);
            if !srvs.is_empty() {
                let list: Vec<Option<ID3D11ShaderResourceView>> = srvs.iter().map(|s| Some(s.clone())).collect();
                ctx.PSSetShaderResources(0, Some(&list));
            }
            ctx.Draw(3, 0);
        }
    }

    fn downsample(&self, gpu: &Gpu, src: &Target, dst: &Target) {
        gpu.upload(&gpu.cb_blur, &[1.0 / dst.w as f32, 1.0 / dst.h as f32, 0.0, 0.0]);
        self.pass(gpu, dst, None);
        self.fullscreen(gpu, &gpu.ps_down, &[src.srv.clone()]);
    }

    /// Separable gaussian: src → tmp (horizontal) → dst (vertical). All three the same size.
    fn blur(&self, gpu: &Gpu, src: &Target, tmp: &Target, dst: &Target, sigma: f32) {
        let radius = (sigma * 3.0).ceil().min(64.0);
        gpu.upload(&gpu.cb_blur, &[1.0 / src.w as f32, 0.0, sigma, radius]);
        self.pass(gpu, tmp, None);
        self.fullscreen(gpu, &gpu.ps_blur, &[src.srv.clone()]);
        gpu.upload(&gpu.cb_blur, &[0.0, 1.0 / src.h as f32, sigma, radius]);
        self.pass(gpu, dst, None);
        self.fullscreen(gpu, &gpu.ps_blur, &[tmp.srv.clone()]);
    }
}

fn viewport(w: u32, h: u32) -> D3D11_VIEWPORT {
    D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: w as f32, Height: h as f32, MinDepth: 0.0, MaxDepth: 1.0 }
}
