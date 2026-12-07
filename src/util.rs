//! Small shared pieces: the xorshift generator, smoothstep, and the GPU instance layouts.

pub use glam::{Vec2, Vec3};

/// xorshift64, identical to RandomGenerator in DropSimulation.swift.
#[derive(Clone)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng { state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed } }
    }
    pub fn next(&mut self) -> u64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        self.state
    }
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 * (1.0 / 16_777_216.0)
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }
    pub fn chance(&mut self, p: f32) -> bool {
        self.unit() < p
    }
    /// Index into a list of `n` items.
    pub fn index(&mut self, n: usize) -> usize {
        ((self.unit() * n as f32) as usize) % n.max(1)
    }
}

#[inline]
pub fn smooth_step(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Swift's truncatingRemainder (sign follows the dividend), which is Rust's `%`.
#[inline]
pub fn fmod(a: f32, b: f32) -> f32 {
    a % b
}

pub fn v3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}
pub fn v2(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

/// Must match `Inst2` in rain.hlsl: a = x, y, radius, intensity | b = rgb, seed.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct GpuBokeh {
    pub a: [f32; 4],
    pub b: [f32; 4],
}

/// Must match `Inst2` in rain.hlsl: a = x, y, radius, stretch | b = vx, vy, -, -.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct GpuDrop {
    pub a: [f32; 4],
    pub b: [f32; 4],
}

/// Must match `ShapeInstance` in rain.hlsl.
/// Kinds: 0 panel, 1 tube, 2 water streak, 3 facade, 4 glare, 5 solid (opaque).
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct GpuShape {
    pub a: [f32; 4], // p0.xy, p1.xy (glass units)
    pub b: [f32; 4], // p2.xy, p3.xy
    pub c: [f32; 4], // rgb, intensity
    pub d: [f32; 4], // kind, width, pattern, reflection
}

impl GpuShape {
    pub fn tube(p0: Vec2, p1: Vec2, width: f32, color: Vec3, intensity: f32, reflection: bool) -> Self {
        GpuShape {
            a: [p0.x, p0.y, p1.x, p1.y],
            b: [0.0; 4],
            c: [color.x, color.y, color.z, intensity],
            d: [1.0, width, 0.0, if reflection { 1.0 } else { 0.0 }],
        }
    }

    /// Corners in order around the panel. `pattern` > 0: lettering rows; −1/−2: two halves of an LED screen.
    pub fn panel(p: &[Vec2], color: Vec3, intensity: f32, pattern: f32, reflection: bool, kind: f32) -> Self {
        GpuShape {
            a: [p[0].x, p[0].y, p[1].x, p[1].y],
            b: [p[2].x, p[2].y, p[3].x, p[3].y],
            c: [color.x, color.y, color.z, intensity],
            d: [kind, 0.0, pattern, if reflection { 1.0 } else { 0.0 }],
        }
    }

    pub fn simple(p: &[Vec2], color: Vec3, intensity: f32, kind: f32) -> Self {
        Self::panel(p, color, intensity, 0.0, false, kind)
    }
}
