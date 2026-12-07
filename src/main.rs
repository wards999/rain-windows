//! Rain: rain on a misted window at night, a Windows screen saver.
//! A port of github.com/mariuszostrowski/rain (MIT) from Swift/Metal to Rust/Direct3D 11.
//!
//! Screen saver arguments: /s run, /p <hwnd> preview, /c[:hwnd] settings (also with no argument).
//! Extra: /w runs in an ordinary window (for trying it out).
#![windows_subsystem = "windows"]

mod clock;
mod config;
mod drops;
mod renderer;
mod scenes;
mod shot;
mod util;

use config::Config;
use renderer::{Gpu, Options, Renderer};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering::Relaxed};
use windows::core::{w, BOOL};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Threading::{
    CreateWaitableTimerExW, GetCurrentProcessId, SetWaitableTimer, Sleep, WaitForSingleObject,
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE, TIMER_ALL_ACCESS,
};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Screen,
    Preview(HWND),
    Window,
}

static QUIT: AtomicBool = AtomicBool::new(false);
static EXIT_ON_INPUT: AtomicBool = AtomicBool::new(false);
static MOUSE_X: AtomicI32 = AtomicI32::new(i32::MIN);
static MOUSE_Y: AtomicI32 = AtomicI32::new(i32::MIN);
/// /w mode: the window's new client size (w << 32 | h), 0 = unchanged.
static RESIZED: AtomicU64 = AtomicU64::new(0);
static WINDOWS_ALIVE: AtomicU32 = AtomicU32::new(0);

fn parse_hwnd(s: &str) -> Option<HWND> {
    s.trim().parse::<isize>().ok().map(|v| HWND(v as *mut _))
}

fn main() {
    unsafe { let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first().map(|s| s.to_lowercase()).unwrap_or_default();
    let (flag, rest) = match first.find([':', ' ']) {
        Some(i) => (first[..i].to_string(), Some(first[i + 1..].to_string())),
        None => (first.clone(), None),
    };
    let next_hwnd = || rest.as_deref().and_then(parse_hwnd).or_else(|| args.get(1).and_then(|s| parse_hwnd(s)));
    match flag.as_str() {
        "/s" | "-s" => run(Mode::Screen),
        "/p" | "-p" | "/l" => {
            if let Some(h) = next_hwnd() { run(Mode::Preview(h)); }
        }
        "/w" | "-w" => run(Mode::Window),
        "/c" | "-c" => config::show_dialog(next_hwnd()),
        _ => config::show_dialog(None),
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let exit_on_input = EXIT_ON_INPUT.load(Relaxed);
    let quit = || {
        QUIT.store(true, Relaxed);
        LRESULT(0)
    };
    unsafe {
        match msg {
            WM_SETCURSOR if exit_on_input => {
                SetCursor(None);
                LRESULT(1)
            }
            WM_MOUSEMOVE if exit_on_input => {
                let x = (lp.0 & 0xffff) as i16 as i32;
                let y = ((lp.0 >> 16) & 0xffff) as i16 as i32;
                let mut p = POINT { x, y };
                let _ = ClientToScreen(hwnd, &mut p);
                let (ox, oy) = (MOUSE_X.load(Relaxed), MOUSE_Y.load(Relaxed));
                if ox == i32::MIN {
                    MOUSE_X.store(p.x, Relaxed);
                    MOUSE_Y.store(p.y, Relaxed);
                } else if (p.x - ox).abs() > 8 || (p.y - oy).abs() > 8 {
                    return quit();
                }
                LRESULT(0)
            }
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
            | WM_MOUSEWHEEL | WM_MOUSEHWHEEL
                if exit_on_input => quit(),
            WM_ACTIVATEAPP if exit_on_input && wp.0 == 0 => quit(),
            WM_SYSCOMMAND if exit_on_input && (wp.0 & 0xfff0) as u32 == SC_SCREENSAVE => LRESULT(0),
            WM_KEYDOWN if wp.0 == 0x1B => quit(), // Esc closes the /w window too
            WM_SIZE => {
                let (w, h) = ((lp.0 & 0xffff) as u64, ((lp.0 >> 16) & 0xffff) as u64);
                if w > 0 && h > 0 { RESIZED.store(w << 32 | h, Relaxed); }
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_CLOSE => quit(),
            WM_DESTROY => {
                if WINDOWS_ALIVE.fetch_sub(1, Relaxed) <= 1 { QUIT.store(true, Relaxed); }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

extern "system" fn collect_monitor(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    let list = unsafe { &mut *(data.0 as *mut Vec<RECT>) };
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if unsafe { GetMonitorInfoW(m, &mut mi) }.as_bool() { list.push(mi.rcMonitor); }
    true.into()
}

fn splitmix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) | 1
}

fn qpc() -> i64 {
    let mut v = 0;
    unsafe { let _ = QueryPerformanceCounter(&mut v); }
    v
}

/// On battery, or with Windows' energy saver on.
fn on_battery() -> bool {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).is_ok() && (s.ACLineStatus == 0 || s.SystemStatusFlag == 1) }
}

/// Render resolution as a share of the window, and the target frame rate.
fn budget(cfg: &Config, mode: Mode, battery: bool) -> (f32, u32) {
    if matches!(mode, Mode::Preview(_)) { return (1.0, 30); }
    match (cfg.smooth, cfg.power_saving && battery) {
        (true, false) => (1.0, 60),
        (true, true) => (0.75, 30),
        (false, false) => (0.75, 30),
        (false, true) => (0.6, 30),
    }
}

fn scaled(w: i32, h: i32, s: f32) -> (u32, u32) {
    (((w as f32 * s).round() as u32).max(8), ((h as f32 * s).round() as u32).max(8))
}

fn run(mode: Mode) {
    let mut cfg = Config::load();
    // testing aids (with /w): RAIN_SCENE=tokyo, RAIN_CLOCK=1, RAIN_SHOT=out.png [RAIN_SHOT_AFTER=seconds]
    let shot = std::env::var("RAIN_SHOT").ok().filter(|_| mode == Mode::Window);
    let shot_after: f32 = std::env::var("RAIN_SHOT_AFTER").ok().and_then(|v| v.parse().ok()).unwrap_or(6.0);
    if let Ok(s) = std::env::var("RAIN_SCENE") { cfg.scene = scenes::Scene::from_key(&s); }
    if std::env::var("RAIN_CLOCK").is_ok() { cfg.clock = true; }
    if std::env::var("RAIN_SMOOTH").is_ok() { cfg.smooth = true; }
    let mut elapsed = 0.0f32;
    EXIT_ON_INPUT.store(mode == Mode::Screen, Relaxed);
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst.into(),
            lpszClassName: w!("RainSaver"),
            hCursor: if mode == Mode::Window { LoadCursorW(None, IDC_ARROW).unwrap_or_default() } else { HCURSOR::default() },
            ..Default::default()
        };
        RegisterClassW(&wc);

        // one window per display (or one child window / one ordinary window)
        let mut rects: Vec<RECT> = Vec::new();
        match mode {
            Mode::Screen => {
                let _ = EnumDisplayMonitors(None, None, Some(collect_monitor), LPARAM(&mut rects as *mut _ as isize));
            }
            Mode::Preview(parent) => {
                let mut r = RECT::default();
                let _ = GetClientRect(parent, &mut r);
                rects.push(r);
            }
            Mode::Window => rects.push(RECT { left: 100, top: 100, right: 100 + 1280, bottom: 100 + 720 }),
        }
        let mut hwnds = Vec::new();
        for r in &rects {
            let (x, y, w, h) = (r.left, r.top, r.right - r.left, r.bottom - r.top);
            let hwnd = match mode {
                Mode::Screen => CreateWindowExW(WS_EX_TOPMOST, w!("RainSaver"), w!("Rain"), WS_POPUP | WS_VISIBLE,
                                                x, y, w, h, None, None, Some(inst.into()), None),
                Mode::Preview(parent) => CreateWindowExW(WINDOW_EX_STYLE(0), w!("RainSaver"), w!("Rain"), WS_CHILD | WS_VISIBLE,
                                                         0, 0, w, h, Some(parent), None, Some(inst.into()), None),
                Mode::Window => {
                    let mut rc = RECT { left: 0, top: 0, right: w, bottom: h };
                    let _ = AdjustWindowRect(&mut rc, WS_OVERLAPPEDWINDOW, false);
                    CreateWindowExW(WINDOW_EX_STYLE(0), w!("RainSaver"), w!("Rain (Esc to close)"), WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                                    x, y, rc.right - rc.left, rc.bottom - rc.top, None, None, Some(inst.into()), None)
                }
            };
            if let Ok(hw) = hwnd {
                WINDOWS_ALIVE.fetch_add(1, Relaxed);
                hwnds.push((hw, w, h));
            }
        }
        if mode == Mode::Screen { ShowCursor(false); }

        let Ok(gpu) = Gpu::new() else { return };
        let activation_seed = splitmix(qpc() as u64 ^ ((GetCurrentProcessId() as u64) << 32));
        let mut battery = on_battery();
        let (mut scale, mut fps) = budget(&cfg, mode, battery);
        let opts = Options {
            scene: cfg.scene,
            clock: cfg.clock,
            heavy_rain: cfg.heavy_rain,
            still_camera: cfg.still_camera,
            detail: if matches!(mode, Mode::Preview(_)) { 0.6 } else { 1.0 },
        };
        let mut renderers = Vec::new();
        for (i, (hwnd, w, h)) in hwnds.iter().enumerate() {
            // all displays share one world unless "different view on each display" is on;
            // the drops are always each display's own
            let seed = if cfg.different_views && mode == Mode::Screen { splitmix(activation_seed ^ (i as u64 + 1)) } else { activation_seed };
            let (rw, rh) = scaled(*w, *h, scale);
            if let Ok(r) = Renderer::new(&gpu, *hwnd, rw, rh, &opts, seed, splitmix(activation_seed.wrapping_add(i as u64 * 7919))) {
                renderers.push((r, *w, *h));
            }
        }
        if renderers.is_empty() { return; }

        let mut freq = 0;
        let _ = QueryPerformanceFrequency(&mut freq);
        let mut last = qpc();
        let mut power_check = last;
        // frames are paced by a high-resolution timer, not by vertical-blank counts, so the
        // rate is right on any refresh rate (30 fps on 165 Hz is 5.5 refreshes a frame)
        let timer = CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0).ok();
        let mut next_frame = last;
        let (mut fps_count, mut fps_since) = (0u32, last);
        let mut msg = MSG::default();
        while !QUIT.load(Relaxed) {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT { QUIT.store(true, Relaxed); }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if QUIT.load(Relaxed) { break; }
            // the preview's parent (the Screen Saver Settings dialog) can go away without destroying us
            if let Mode::Preview(parent) = mode {
                if !IsWindow(Some(parent)).as_bool() { break; }
            }

            let now = qpc();
            // power source re-checked every few seconds
            if (now - power_check) as f64 / freq as f64 > 5.0 {
                power_check = now;
                let b = on_battery();
                if b != battery {
                    battery = b;
                    (scale, fps) = budget(&cfg, mode, battery);
                    for (r, w, h) in renderers.iter_mut() {
                        let (rw, rh) = scaled(*w, *h, scale);
                        let _ = r.resize(&gpu, rw, rh);
                    }
                }
            }
            let resized = RESIZED.swap(0, Relaxed);
            if resized != 0 && mode == Mode::Window {
                let (w, h) = ((resized >> 32) as i32, (resized & 0xffff_ffff) as i32);
                if let Some((r, rw0, rh0)) = renderers.first_mut() {
                    *rw0 = w;
                    *rh0 = h;
                    let (rw, rh) = scaled(w, h, scale);
                    let _ = r.resize(&gpu, rw, rh);
                }
            }

            let dt = ((now - last) as f64 / freq as f64).clamp(0.0, 0.1) as f32;
            last = now;
            elapsed += dt;
            if let Some(path) = shot.as_ref() {
                if elapsed >= shot_after {
                    renderers[0].0.capture = Some(path.clone());
                    QUIT.store(true, Relaxed);
                }
            }
            // the first display presents on the next vertical blank (no tearing); the rest don't wait
            for (i, (r, _, _)) in renderers.iter_mut().enumerate() {
                r.render(&gpu, dt, if i == 0 { 1 } else { 0 });
            }
            if mode == Mode::Window {
                fps_count += 1;
                if (now - fps_since) as f64 >= freq as f64 {
                    let t: Vec<u16> = format!("Rain (Esc to close) {fps_count} fps").encode_utf16().chain(std::iter::once(0)).collect();
                    let _ = SetWindowTextW(hwnds[0].0, windows::core::PCWSTR(t.as_ptr()));
                    fps_count = 0;
                    fps_since = now;
                }
            }
            if renderers.iter().all(|(r, _, _)| r.occluded) {
                Sleep(250);
                next_frame = qpc();
                continue;
            }
            // wait for the next frame's start
            let period = freq / fps as i64;
            next_frame += period;
            let now = qpc();
            if next_frame < now - period { next_frame = now; }
            let wait = next_frame - now;
            if wait > 0 {
                let due = -(wait * 10_000_000 / freq); // relative, in 100 ns
                match timer {
                    Some(t) if SetWaitableTimer(t, &due, 0, None, None, false).is_ok() => { WaitForSingleObject(t, INFINITE); }
                    _ => Sleep((wait * 1000 / freq) as u32),
                }
            }
        }
        if mode == Mode::Screen { ShowCursor(true); }
        if let Some(t) = timer { let _ = CloseHandle(t); }
        drop(renderers);
        for (h, _, _) in hwnds { let _ = DestroyWindow(h); }
    }
}
