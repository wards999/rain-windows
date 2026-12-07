//! A cyan neon clock sign hanging behind the glass, top-right (port of NeonClock.swift).
//!
//! The time follows the user's short time format (12/24 h). Whenever the text changes it is
//! rasterised with GDI and blurred into four glow layers (tube core → wide haze) on a worker
//! thread, so the render loop never stalls; the shader only adds the layers up.

use crate::renderer::texture_srv;
use crate::util::Rng;
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver};
use windows::core::PCWSTR;
use windows::Win32::Globalization::*;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11ShaderResourceView};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R16G16_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::SystemInformation::GetLocalTime;

const FONT_SIZE: f32 = 0.12; // glass units (fraction of screen height)
const PADDING: f32 = 0.24; // room for the widest glow
const MARGIN: f32 = 0.07; // from the top and right edges
const PPU: f32 = 1100.0; // pixels per glass unit in the sign's textures
/// Gaussian radii in glass units: tube core, inner glow, outer glow, haze.
const SIGMAS: [f32; 4] = [3.06 / 900.0, 5.0 / 900.0, 18.2 / 900.0, 70.1 / 900.0];

struct Built {
    w: u32,
    h: u32,
    layers: Vec<Vec<u16>>, // 4 × (w·h·2) R16G16: R lit tubes, G switched-off tubes
    text_width: f32,
}

pub struct NeonClock {
    textures: Vec<ID3D11ShaderResourceView>,
    region: [f32; 2],
    text_width: f32,
    shown: String,
    check_timer: f32,
    pending: Option<Receiver<Option<Built>>>,
    rng: Rng,
    level: f32,
    burst: VecDeque<(f32, f32)>,
    step_left: f32,
    next_flicker: f32,
}

impl NeonClock {
    pub fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed | 1);
        let next_flicker = rng.range(4.0, 12.0);
        NeonClock { textures: vec![], region: [0.0; 2], text_width: 0.0, shown: String::new(), check_timer: 0.0,
                    pending: None, rng, level: 1.0, burst: VecDeque::new(), step_left: 0.0, next_flicker }
    }

    pub fn textures(&self) -> &[ID3D11ShaderResourceView] {
        &self.textures
    }

    /// Advances the clock. Returns the sign's region (x, y, width, height in glass units) and its brightness.
    pub fn update(&mut self, device: &ID3D11Device, dt: f32, aspect: f32) -> ([f32; 4], f32) {
        if let Some(rx) = &self.pending {
            if let Ok(result) = rx.try_recv() {
                self.pending = None;
                if let Some(b) = result {
                    let tex: Vec<_> = b.layers.iter()
                        .filter_map(|l| texture_srv(device, b.w, b.h, DXGI_FORMAT_R16G16_UNORM,
                                                    bytemuck_u16(l), b.w * 4).ok())
                        .collect();
                    if tex.len() == 4 {
                        self.textures = tex;
                        self.region = [b.w as f32 / PPU, b.h as f32 / PPU];
                        self.text_width = b.text_width;
                    }
                }
            }
        }
        self.check_timer -= dt;
        if self.check_timer <= 0.0 && self.pending.is_none() {
            self.check_timer = 0.5;
            let parts = time_parts();
            let key = format!("{}|{:?}", parts.0, parts.1);
            if key != self.shown {
                self.shown = key;
                let (tx, rx) = channel();
                self.pending = Some(rx);
                std::thread::spawn(move || { let _ = tx.send(build(&parts.0, parts.1)); });
            }
        }
        self.update_flicker(dt);
        if self.textures.is_empty() { return ([0.0; 4], 0.0); }
        let x = aspect - MARGIN - self.text_width - PADDING;
        let y = MARGIN - PADDING;
        ([x, y, self.region[0], self.region[1]], self.level)
    }

    /// Steady stretches broken by bursts of quick dropouts, like a tube with a tired transformer.
    fn update_flicker(&mut self, dt: f32) {
        if !self.burst.is_empty() {
            self.step_left -= dt;
            if self.step_left <= 0.0 {
                self.burst.pop_front();
                self.step_left = self.burst.front().map(|b| b.1).unwrap_or(0.0);
            }
            if let Some(&(lv, _)) = self.burst.front() {
                self.level += (lv - self.level) * (dt * if lv > self.level { 45.0 } else { 90.0 }).min(1.0);
                return;
            }
        }
        self.level += (1.0 - self.level) * (dt * 30.0).min(1.0);
        self.next_flicker -= dt;
        if self.next_flicker <= 0.0 {
            let r = &mut self.rng;
            let long = r.chance(0.2);
            let count = if long { r.range(6.0, 12.0) as usize } else { r.range(2.0, 6.99) as usize };
            self.burst.clear();
            for i in 0..count {
                let off = if r.chance(0.75) { r.range(0.0, 0.08) } else { r.range(0.15, 0.45) };
                let d = r.range(0.03, 0.09);
                self.burst.push_back((off, d));
                let on = r.range(0.7, 1.0);
                let d2 = if i == count - 1 { 0.05 } else { r.range(0.04, if long { 0.18 } else { 0.12 }) };
                self.burst.push_back((on, d2));
            }
            self.step_left = self.burst.front().map(|b| b.1).unwrap_or(0.0);
            self.next_flicker = self.rng.range(6.0, 22.0);
        }
    }
}

fn bytemuck_u16(v: &[u16]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2) }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn locale_string(t: u32) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), t, Some(&mut buf)) };
    if n <= 1 { return String::new(); }
    String::from_utf16_lossy(&buf[..n as usize - 1])
}

/// The time without its day period, and for a 12-hour clock: (AM, PM, is AM, period leads).
type Period = Option<(String, String, bool, bool)>;

fn time_parts() -> (String, Period) {
    let pattern = locale_string(LOCALE_SSHORTTIME);
    let pattern = if pattern.is_empty() { "HH:mm".to_string() } else { pattern };
    let st = unsafe { GetLocalTime() };
    let period_at = pattern.find('t');
    let stripped: String = pattern.chars().filter(|c| *c != 't').collect();
    let stripped = stripped.trim_matches(|c: char| c.is_whitespace() || c == '\u{a0}' || c == '\u{202f}').to_string();
    let fmt = wide(&stripped);
    let mut out = [0u16; 64];
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_FORMAT_FLAGS(0), Some(&st), PCWSTR(fmt.as_ptr()), Some(&mut out)) };
    let time = if n > 1 { String::from_utf16_lossy(&out[..n as usize - 1]) } else { format!("{:02}:{:02}", st.wHour, st.wMinute) };
    let period = period_at.map(|pi| {
        let hi = pattern.find(['h', 'H']).unwrap_or(0);
        let am = locale_string(LOCALE_S1159);
        let pm = locale_string(LOCALE_S2359);
        (if am.is_empty() { "AM".into() } else { am }, if pm.is_empty() { "PM".into() } else { pm }, st.wHour < 12, pi < hi)
    });
    (time, period)
}

/// A GDI canvas: white text on black, greyscale antialiasing.
struct Canvas {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl Canvas {
    fn new(w: i32, h: i32) -> Option<Canvas> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let old = SelectObject(dc, bmp.into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, windows::Win32::Foundation::COLORREF(0x00FF_FFFF));
            Some(Canvas { dc, bmp, old, bits: bits as *mut u8, w, h })
        }
    }

    fn clear(&self) {
        unsafe { std::ptr::write_bytes(self.bits, 0, (self.w * self.h * 4) as usize) };
    }

    fn text(&self, font: HFONT, s: &str, x: i32, y: i32) {
        let w: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let prev = SelectObject(self.dc, font.into());
            let _ = TextOutW(self.dc, x, y, &w);
            SelectObject(self.dc, prev);
            let _ = GdiFlush();
        }
    }

    fn pixel(&self, x: i32, y: i32) -> u8 {
        unsafe { *self.bits.add(((y * self.w + x) * 4 + 1) as usize) }
    }

    /// Ink bounds (min x, min y, max x, max y) of everything drawn, or None.
    fn ink(&self) -> Option<[i32; 4]> {
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for y in 0..self.h {
            for x in 0..self.w {
                if self.pixel(x, y) > 8 {
                    x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x + 1); y1 = y1.max(y + 1);
                }
            }
        }
        (x0 < x1).then_some([x0, y0, x1, y1])
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

fn make_font(px: f32) -> HFONT {
    let mut lf = LOGFONTW {
        lfHeight: -(px.round() as i32),
        lfWeight: 300,
        lfQuality: ANTIALIASED_QUALITY,
        ..Default::default()
    };
    for (i, c) in "Segoe UI Light".encode_utf16().enumerate() { lf.lfFaceName[i] = c; }
    unsafe { CreateFontIndirectW(&lf) }
}

/// Ink bounds of `s` drawn at the origin, relative to the TextOut position.
fn ink_bounds(font: HFONT, s: &str, px: f32) -> Option<[i32; 4]> {
    let m = (px * 0.5) as i32;
    let w = (px * (s.chars().count() as f32 * 0.8 + 1.0)) as i32 + 2 * m;
    let h = (px * 1.6) as i32 + 2 * m;
    let c = Canvas::new(w, h)?;
    c.clear();
    c.text(font, s, m, m);
    c.ink().map(|b| [b[0] - m, b[1] - m, b[2] - m, b[3] - m])
}

fn build(time: &str, period: Period) -> Option<Built> {
    let px = FONT_SIZE * PPU;
    let font = make_font(px);
    let tb = ink_bounds(font, time, px)?;
    // pieces: (font, text, origin x, origin y, bounds, lit)
    let mut pieces: Vec<(HFONT, String, i32, i32, [i32; 4], bool)> = vec![(font, time.to_string(), 0, 0, tb, true)];
    let mut extra_font = None;

    // AM above PM, together exactly as tall as the digits, with a gap between
    if let Some((am, pm, is_am, leading)) = period {
        let digit_h = (tb[3] - tb[1]) as f32;
        let ta = ink_bounds(font, &am, px).map(|b| b[3] - b[1]).unwrap_or(1);
        let tp = ink_bounds(font, &pm, px).map(|b| b[3] - b[1]).unwrap_or(1);
        let tallest = ta.max(tp).max(1) as f32;
        let spx = px * 0.40 * digit_h / tallest;
        let sf = make_font(spx);
        extra_font = Some(sf);
        if let (Some(ab), Some(pb)) = (ink_bounds(sf, &am, spx), ink_bounds(sf, &pm, spx)) {
            let stack_w = (ab[2] - ab[0]).max(pb[2] - pb[0]);
            let gap = (0.2 * digit_h) as i32;
            let stack_x = if leading { tb[0] - gap - stack_w } else { tb[2] + gap };
            let x = |b: [i32; 4]| if leading { stack_x + stack_w - b[2] } else { stack_x - b[0] };
            pieces.push((sf, am, x(ab), tb[1] - ab[1], ab, is_am));
            pieces.push((sf, pm, x(pb), tb[3] - pb[3], pb, !is_am));
        }
    }

    let (mut u0, mut v0, mut u1, mut v1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for p in &pieces {
        u0 = u0.min(p.2 + p.4[0]); v0 = v0.min(p.3 + p.4[1]);
        u1 = u1.max(p.2 + p.4[2]); v1 = v1.max(p.3 + p.4[3]);
    }
    let pad = (PADDING * PPU) as i32;
    let w = u1 - u0 + 2 * pad;
    let h = v1 - v0 + 2 * pad;
    let (sx, sy) = (pad - u0, pad - v0);

    let canvas = Canvas::new(w, h)?;
    let n = (w * h) as usize;
    let mut masks = [vec![0f32; n], vec![0f32; n]];
    for (ch, lit) in [true, false].iter().enumerate() {
        canvas.clear();
        for p in pieces.iter().filter(|p| p.5 == *lit) { canvas.text(p.0, &p.1, p.2 + sx, p.3 + sy); }
        for y in 0..h {
            for x in 0..w { masks[ch][(y * w + x) as usize] = canvas.pixel(x, y) as f32 / 255.0; }
        }
    }
    drop(canvas);
    unsafe {
        let _ = DeleteObject(font.into());
        if let Some(f) = extra_font { let _ = DeleteObject(f.into()); }
    }

    let (wu, hu) = (w as usize, h as usize);
    let layers = SIGMAS.iter().map(|s| {
        let sigma = s * PPU;
        let r = gaussian(&masks[0], wu, hu, sigma);
        let g = gaussian(&masks[1], wu, hu, sigma);
        let mut out = vec![0u16; n * 2];
        for i in 0..n {
            out[2 * i] = (r[i].clamp(0.0, 1.0) * 65535.0) as u16;
            out[2 * i + 1] = (g[i].clamp(0.0, 1.0) * 65535.0) as u16;
        }
        out
    }).collect();
    Some(Built { w: w as u32, h: h as u32, layers, text_width: (u1 - u0) as f32 / PPU })
}

/// Gaussian approximated by three box blurs (zero outside the image).
fn gaussian(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let n = 3.0;
    let ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = ideal.floor() as i32;
    if wl % 2 == 0 { wl -= 1; }
    let wu = wl + 2;
    let m = ((12.0 * sigma * sigma - n * (wl * wl) as f32 - 4.0 * n * wl as f32 - 3.0 * n) / (-4.0 * wl as f32 - 4.0)).round() as i32;
    let mut a = src.to_vec();
    let mut b = vec![0f32; a.len()];
    for i in 0..3 {
        let size = if i < m { wl } else { wu };
        let r = ((size - 1) / 2).max(0) as usize;
        box_h(&a, &mut b, w, h, r);
        box_v(&b, &mut a, w, h, r);
    }
    a
}

fn box_h(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize) {
    let inv = 1.0 / (2 * r + 1) as f32;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let mut acc: f32 = row[..r.min(w)].iter().sum();
        for x in 0..w {
            if x + r < w { acc += row[x + r]; }
            dst[y * w + x] = acc * inv;
            if x >= r { acc -= row[x - r]; }
        }
    }
}

fn box_v(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize) {
    let inv = 1.0 / (2 * r + 1) as f32;
    let mut acc = vec![0f32; w];
    for y in 0..r.min(h) { for x in 0..w { acc[x] += src[y * w + x]; } }
    for y in 0..h {
        if y + r < h { for x in 0..w { acc[x] += src[(y + r) * w + x]; } }
        for x in 0..w { dst[y * w + x] = acc[x] * inv; }
        if y >= r { for x in 0..w { acc[x] -= src[(y - r) * w + x]; } }
    }
}
