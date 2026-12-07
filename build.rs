//! Compiles shaders/rain.hlsl once at build time (no shader compiler work at start-up).

use std::path::PathBuf;
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
use windows::Win32::Graphics::Direct3D::ID3DBlob;

const ENTRIES: &[(&str, &str)] = &[
    ("fullscreenVertex", "vs_5_0"),
    ("bokehVertex", "vs_5_0"),
    ("shapeVertex", "vs_5_0"),
    ("dropVertex", "vs_5_0"),
    ("blurFragment", "ps_5_0"),
    ("downFragment", "ps_5_0"),
    ("sceneFragment", "ps_5_0"),
    ("bokehFragment", "ps_5_0"),
    ("shapeFragment", "ps_5_0"),
    ("dropFragment", "ps_5_0"),
    ("fogFragment", "ps_5_0"),
    ("paneFragment", "ps_5_0"),
    ("compositeFragment", "ps_5_0"),
];

fn main() {
    println!("cargo:rerun-if-changed=shaders/rain.hlsl");
    println!("cargo:rerun-if-changed=build.rs");
    let src = std::fs::read_to_string("shaders/rain.hlsl").expect("read shader");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let _ = PCWSTR::null();
    for (entry, target) in ENTRIES {
        let e = format!("{entry}\0");
        let t = format!("{target}\0");
        let mut code: Option<ID3DBlob> = None;
        let mut errors: Option<ID3DBlob> = None;
        let r = unsafe {
            D3DCompile(
                src.as_ptr() as *const _,
                src.len(),
                PCSTR(b"rain.hlsl\0".as_ptr()),
                None,
                None,
                PCSTR(e.as_ptr()),
                PCSTR(t.as_ptr()),
                D3DCOMPILE_OPTIMIZATION_LEVEL3,
                0,
                &mut code,
                Some(&mut errors),
            )
        };
        let msg = errors.map(|b| unsafe {
            String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize())).into_owned()
        });
        if let Err(err) = r {
            panic!("shader {entry} failed: {err:?}\n{}", msg.unwrap_or_default());
        }
        if let Some(m) = msg {
            if !m.trim().is_empty() {
                println!("cargo:warning={entry}: {}", m.lines().next().unwrap_or(""));
            }
        }
        let code = code.unwrap();
        let bytes = unsafe { std::slice::from_raw_parts(code.GetBufferPointer() as *const u8, code.GetBufferSize()) };
        std::fs::write(out.join(format!("{entry}.cso")), bytes).unwrap();
    }
}
