//! Draws the in-game overlay from Hachimi's per-frame present callback.
//!
//! Hachimi already hooks the game's Present to draw its own menu, and calls each
//! plugin's present callback from there. This plugin installs no hook of its own:
//! it only draws into the frame Hachimi hands it, then puts the GPU state back
//! exactly as it found it.

use std::ffi::c_void;
use std::sync::Mutex;

use windows::core::Interface;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::Win32::Graphics::Dxgi::IDXGISwapChain;
use windows::Win32::Foundation::RECT;

struct Gpu {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    renderer: egui_directx11::Renderer,
    egui: egui::Context,
}
unsafe impl Send for Gpu {}

static GPU: Mutex<Option<Gpu>> = Mutex::new(None);
static FAILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The pipeline state egui_directx11 changes, saved so the game never notices.
struct Saved {
    layout: Option<ID3D11InputLayout>,
    topology: D3D_PRIMITIVE_TOPOLOGY,
    vb: [Option<ID3D11Buffer>; 1],
    vb_stride: [u32; 1],
    vb_offset: [u32; 1],
    ib: Option<ID3D11Buffer>,
    ib_format: DXGI_FORMAT,
    ib_offset: u32,
    vs: Option<ID3D11VertexShader>,
    ps: Option<ID3D11PixelShader>,
    ps_srv: [Option<ID3D11ShaderResourceView>; 1],
    ps_sampler: [Option<ID3D11SamplerState>; 1],
    rs: Option<ID3D11RasterizerState>,
    viewports: [D3D11_VIEWPORT; 16],
    n_viewports: u32,
    scissors: [RECT; 16],
    n_scissors: u32,
    rtvs: [Option<ID3D11RenderTargetView>; 8],
    dsv: Option<ID3D11DepthStencilView>,
    blend: Option<ID3D11BlendState>,
    blend_factor: [f32; 4],
    sample_mask: u32,
    ds: Option<ID3D11DepthStencilState>,
    stencil_ref: u32,
}

unsafe fn save(c: &ID3D11DeviceContext) -> Saved {
    let mut s = Saved {
        layout: None,
        topology: Default::default(),
        vb: [None],
        vb_stride: [0],
        vb_offset: [0],
        ib: None,
        ib_format: Default::default(),
        ib_offset: 0,
        vs: None,
        ps: None,
        ps_srv: [None],
        ps_sampler: [None],
        rs: None,
        viewports: Default::default(),
        n_viewports: 16,
        scissors: Default::default(),
        n_scissors: 16,
        rtvs: Default::default(),
        dsv: None,
        blend: None,
        blend_factor: [0.0; 4],
        sample_mask: 0,
        ds: None,
        stencil_ref: 0,
    };
    unsafe {
        s.layout = c.IAGetInputLayout().ok();
        s.topology = c.IAGetPrimitiveTopology();
        c.IAGetVertexBuffers(0, 1, Some(s.vb.as_mut_ptr()), Some(s.vb_stride.as_mut_ptr()), Some(s.vb_offset.as_mut_ptr()));
        c.IAGetIndexBuffer(Some(&mut s.ib), Some(&mut s.ib_format), Some(&mut s.ib_offset));
        c.VSGetShader(&mut s.vs, None, None);
        c.PSGetShader(&mut s.ps, None, None);
        c.PSGetShaderResources(0, Some(&mut s.ps_srv));
        c.PSGetSamplers(0, Some(&mut s.ps_sampler));
        s.rs = c.RSGetState().ok();
        c.RSGetViewports(&mut s.n_viewports, Some(s.viewports.as_mut_ptr()));
        c.RSGetScissorRects(&mut s.n_scissors, Some(s.scissors.as_mut_ptr()));
        c.OMGetRenderTargets(Some(&mut s.rtvs), Some(&mut s.dsv));
        c.OMGetBlendState(Some(&mut s.blend), Some(&mut s.blend_factor), Some(&mut s.sample_mask));
        c.OMGetDepthStencilState(Some(&mut s.ds), Some(&mut s.stencil_ref));
    }
    s
}

unsafe fn restore(c: &ID3D11DeviceContext, s: Saved) {
    unsafe {
        c.IASetInputLayout(s.layout.as_ref());
        c.IASetPrimitiveTopology(s.topology);
        c.IASetVertexBuffers(0, 1, Some(s.vb.as_ptr()), Some(s.vb_stride.as_ptr()), Some(s.vb_offset.as_ptr()));
        c.IASetIndexBuffer(s.ib.as_ref(), s.ib_format, s.ib_offset);
        c.VSSetShader(s.vs.as_ref(), None);
        c.PSSetShader(s.ps.as_ref(), None);
        c.PSSetShaderResources(0, Some(&s.ps_srv));
        c.PSSetSamplers(0, Some(&s.ps_sampler));
        c.RSSetState(s.rs.as_ref());
        c.RSSetViewports(Some(&s.viewports[..s.n_viewports.min(16) as usize]));
        c.RSSetScissorRects(Some(&s.scissors[..s.n_scissors.min(16) as usize]));
        c.OMSetRenderTargets(Some(&s.rtvs), s.dsv.as_ref());
        c.OMSetBlendState(s.blend.as_ref(), Some(&s.blend_factor), s.sample_mask);
        c.OMSetDepthStencilState(s.ds.as_ref(), s.stencil_ref);
    }
}

/// Called by Hachimi once per frame, right before the frame is shown.
pub unsafe extern "C" fn on_present(swapchain: *mut c_void, _userdata: *mut c_void) {
    let _ = std::panic::catch_unwind(|| unsafe { present(swapchain) });
}

unsafe fn present(swapchain: *mut c_void) {
    if swapchain.is_null() || FAILED.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Some(plan) = crate::draw_plan() else { return };
    let Some(sc) = (unsafe { IDXGISwapChain::from_raw_borrowed(&swapchain) }) else { return };
    let Ok(desc) = (unsafe { sc.GetDesc() }) else { return };
    let (w, h) = (desc.BufferDesc.Width, desc.BufferDesc.Height);
    if w < 64 || h < 64 {
        return;
    }
    let Ok(device) = (unsafe { sc.GetDevice::<ID3D11Device>() }) else { return };

    let mut guard = GPU.lock().unwrap();
    if guard.as_ref().is_none_or(|g| g.device != device) {
        let context = match unsafe { device.GetImmediateContext() } {
            Ok(c) => c,
            Err(_) => return,
        };
        let renderer = match egui_directx11::Renderer::new(&device) {
            Ok(r) => r,
            Err(e) => {
                crate::log(&format!("in-game overlay: renderer setup failed ({e}); in-game overlay off"));
                FAILED.store(true, std::sync::atomic::Ordering::Relaxed);
                return;
            }
        };
        let egui = egui::Context::default();
        crate::overlay::install_fonts(&egui);
        crate::log("in-game overlay ready");
        *guard = Some(Gpu { device: device.clone(), context, renderer, egui });
    }
    let gpu = guard.as_mut().unwrap();

    // a view on this frame's back buffer, released before we return (so the
    // game can resize its window freely)
    let Ok(back) = (unsafe { sc.GetBuffer::<ID3D11Texture2D>(0) }) else { return };
    let mut rtv = None;
    if unsafe { device.CreateRenderTargetView(&back, None, Some(&mut rtv)) }.is_err() {
        return;
    }
    let Some(rtv) = rtv else { return };

    let size = egui::vec2(w as f32, h as f32);
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        ..Default::default()
    };
    gpu.egui.begin_pass(input);
    crate::overlay::draw_race(&gpu.egui, size, &plan.race, &plan.key, plan.t, plan.running, plan.age, &plan.settings);
    let out = gpu.egui.end_pass();
    let (render_out, _, _) = egui_directx11::split_output(out);

    let saved = unsafe { save(&gpu.context) };
    let res = gpu.renderer.render(&gpu.context, &rtv, &gpu.egui, render_out);
    unsafe { restore(&gpu.context, saved) };
    if let Err(e) = res {
        crate::log(&format!("in-game overlay: draw failed ({e})"));
    }
}
