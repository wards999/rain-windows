//! Options (HKCU\Software\RainSaver) and the settings window (port of RainOptions.swift).

use crate::scenes::Scene;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::BST_CHECKED;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

const KEY: PCWSTR = w!("Software\\RainSaver");

#[derive(Clone, Copy)]
pub struct Config {
    pub scene: Scene,
    pub clock: bool,
    pub heavy_rain: bool,
    pub still_camera: bool,
    pub different_views: bool,
    pub power_saving: bool,
    /// 60 fps at full resolution instead of 30 fps at 75 %: smoother, but about three times the GPU work.
    pub smooth: bool,
}

fn get_dword(name: PCWSTR, default: bool) -> bool {
    let mut v: u32 = 0;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, KEY, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut size))
    };
    if r == ERROR_SUCCESS { v != 0 } else { default }
}

fn set_dword(name: PCWSTR, v: bool) {
    let d: u32 = v as u32;
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, KEY, name, REG_DWORD.0, Some(&d as *const u32 as *const _), 4);
    }
}

impl Config {
    pub fn load() -> Config {
        let mut buf = [0u16; 64];
        let mut size = (buf.len() * 2) as u32;
        let r = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, KEY, w!("Scene"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size))
        };
        let scene = if r == ERROR_SUCCESS {
            let n = buf.iter().position(|c| *c == 0).unwrap_or(0);
            Scene::from_key(&String::from_utf16_lossy(&buf[..n]))
        } else {
            Scene::Street
        };
        Config {
            scene,
            clock: get_dword(w!("ShowClock"), false),
            heavy_rain: get_dword(w!("HeavyRain"), false),
            still_camera: get_dword(w!("StillCamera"), false),
            different_views: get_dword(w!("DifferentViews"), false),
            power_saving: get_dword(w!("PowerSaving"), true),
            smooth: get_dword(w!("Smooth"), false),
        }
    }

    pub fn save(&self) {
        let s: Vec<u16> = self.scene.key().encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, KEY, w!("Scene"), REG_SZ.0, Some(s.as_ptr() as *const _), (s.len() * 2) as u32);
        }
        set_dword(w!("ShowClock"), self.clock);
        set_dword(w!("HeavyRain"), self.heavy_rain);
        set_dword(w!("StillCamera"), self.still_camera);
        set_dword(w!("DifferentViews"), self.different_views);
        set_dword(w!("PowerSaving"), self.power_saving);
        set_dword(w!("Smooth"), self.smooth);
    }
}

const ID_SCENE: i32 = 100;
const CHECKS: [(i32, &str); 6] = [
    (101, "Show the neon clock"),
    (102, "Heavy rain"),
    (103, "Still camera (no drift)"),
    (104, "Different view on each display"),
    (105, "Save energy on battery"),
    (106, "Smooth motion (60 fps, full resolution: uses more power)"),
];

fn checks_of(c: &Config) -> [bool; 6] {
    [c.clock, c.heavy_rain, c.still_camera, c.different_views, c.power_saving, c.smooth]
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_COMMAND => {
                let id = (wp.0 & 0xffff) as i32;
                if id == IDOK.0 {
                    let mut c = Config::load();
                    let combo = GetDlgItem(Some(hwnd), ID_SCENE).unwrap_or_default();
                    let sel = SendMessageW(combo, CB_GETCURSEL, None, None).0;
                    if sel >= 0 { c.scene = Scene::ALL[(sel as usize).min(6)]; }
                    let get = |id: i32| {
                        let h = GetDlgItem(Some(hwnd), id).unwrap_or_default();
                        SendMessageW(h, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize
                    };
                    c.clock = get(101);
                    c.heavy_rain = get(102);
                    c.still_camera = get(103);
                    c.different_views = get(104);
                    c.power_saving = get(105);
                    c.smooth = get(106);
                    c.save();
                    let _ = DestroyWindow(hwnd);
                } else if id == IDCANCEL.0 {
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Shows the settings window, modal to `parent` if given, and returns when it closes.
pub fn show_dialog(parent: Option<HWND>) {
    let cfg = Config::load();
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: inst.into(),
            lpszClassName: w!("RainSaverConfig"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let s = GetDpiForSystem() as f32 / 96.0;
        let px = |v: f32| (v * s).round() as i32;

        let mut ncm = NONCLIENTMETRICSW { cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
        let _ = SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, ncm.cbSize, Some(&mut ncm as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let font = CreateFontIndirectW(&ncm.lfMessageFont);

        let style = WS_CAPTION | WS_SYSMENU | WS_VISIBLE;
        let mut rc = RECT { left: 0, top: 0, right: px(420.0), bottom: px(340.0) };
        let _ = AdjustWindowRect(&mut rc, style, false);
        let (ww, wh) = (rc.right - rc.left, rc.bottom - rc.top);
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("RainSaverConfig"), w!("Rain: options"), style,
                                   (sw - ww) / 2, (sh - wh) / 2, ww, wh, parent, None, Some(inst.into()), None)
            .unwrap_or_default();

        let child = |class: PCWSTR, text: &str, style: WINDOW_STYLE, x: f32, y: f32, w: f32, h: f32, id: i32| -> HWND {
            let t: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let c = CreateWindowExW(WINDOW_EX_STYLE(0), class, PCWSTR(t.as_ptr()), WS_CHILD | WS_VISIBLE | style,
                                    px(x), px(y), px(w), px(h), Some(hwnd), Some(HMENU(id as isize as *mut _)),
                                    Some(inst.into()), None)
                .unwrap_or_default();
            SendMessageW(c, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            c
        };

        child(w!("STATIC"), "Scene", WINDOW_STYLE(0), 20.0, 22.0, 80.0, 20.0, 0);
        let combo = child(w!("COMBOBOX"), "", WS_TABSTOP | WINDOW_STYLE(CBS_DROPDOWNLIST as u32) | WS_VSCROLL,
                          110.0, 18.0, 290.0, 240.0, ID_SCENE);
        for sc in Scene::ALL {
            let t: Vec<u16> = sc.title().encode_utf16().chain(std::iter::once(0)).collect();
            SendMessageW(combo, CB_ADDSTRING, None, Some(LPARAM(t.as_ptr() as isize)));
        }
        let idx = Scene::ALL.iter().position(|x| *x == cfg.scene).unwrap_or(0);
        SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(idx)), None);

        let values = checks_of(&cfg);
        for (i, (id, label)) in CHECKS.iter().enumerate() {
            let h = child(w!("BUTTON"), label, WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
                          20.0, 60.0 + i as f32 * 30.0, 380.0, 24.0, *id);
            if values[i] { SendMessageW(h, BM_SETCHECK, Some(WPARAM(BST_CHECKED.0 as usize)), None); }
        }
        child(w!("STATIC"), "A port of Rain by Mariusz Ostrowski (MIT licence).", WINDOW_STYLE(0),
              20.0, 248.0, 380.0, 20.0, 0);
        child(w!("BUTTON"), "OK", WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32), 212.0, 294.0, 90.0, 28.0, IDOK.0);
        child(w!("BUTTON"), "Cancel", WS_TABSTOP, 312.0, 294.0, 90.0, 28.0, IDCANCEL.0);

        if let Some(p) = parent { let _ = EnableWindow(p, false); }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if !IsDialogMessageW(hwnd, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if let Some(p) = parent {
            let _ = EnableWindow(p, true);
            let _ = SetForegroundWindow(p);
        }
        let _ = DeleteObject(font.into());
    }
}
