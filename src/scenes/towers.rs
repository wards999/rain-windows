//! "Skyscrapers" – a dense city seen from a high floor (port of TowersWorld.swift).
//! Facades are drawn far to near and opaque; windows are worked out in the shader.

use super::{Emitter, SceneWorld};
use crate::util::*;

struct Building { d: f32, x: f32, w: f32, depth: f32, h: f32 }

struct Beacon { pos: Vec2, radius: f32, intensity: f32, color: Vec3, seed: f32, period: f32, phase: f32 }

/// Must match `crownColor()` in rain.hlsl.
const CROWN_COLORS: [Vec3; 5] = [
    Vec3::new(1.0, 0.85, 0.55), Vec3::new(0.6, 0.8, 1.0), Vec3::new(1.0, 1.0, 1.0), Vec3::new(0.3, 0.6, 1.0),
    Vec3::new(1.0, 0.3, 0.5),
];
const FOCAL: f32 = 0.9;

pub struct Towers {
    rng: Rng,
    em: Emitter,
    facades: Vec<GpuShape>,
    beacons: Vec<Beacon>,
    aspect: f32,
    time: f32,
    cam_h: f32,
    horizon: f32,
    vanish_x: f32,
}

impl Towers {
    pub fn new(seed: u64) -> Self {
        Towers { rng: Rng::new(seed), em: Emitter::new(), facades: vec![], beacons: vec![], aspect: 0.0, time: 0.0,
                 cam_h: 160.0, horizon: 0.5, vanish_x: 0.9 }
    }

    fn gaussian(&mut self) -> f32 {
        let u1 = self.rng.unit().max(1e-6);
        let u2 = self.rng.unit();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f32::consts::PI * u2).cos()
    }
    fn lognormal(&mut self, median: f32, sigma: f32) -> f32 { median * (sigma * self.gaussian()).exp() }

    fn build(&mut self) {
        self.facades.clear(); self.beacons.clear();
        self.cam_h = self.rng.range(140.0, 190.0);
        self.horizon = self.rng.range(0.47, 0.53);
        self.vanish_x = self.aspect * self.rng.range(0.42, 0.58);

        let mut b: Vec<Building> = Vec::with_capacity(1100);
        let spread = |d: f32| (0.45 + d / 2600.0 * 1.5) * 900.0;
        for _ in 0..120 {
            let d = 180.0 + 2420.0 * self.rng.unit().powf(1.3);
            let x = self.rng.range(-1.0, 1.0) * spread(d);
            let w = self.rng.range(25.0, 60.0);
            let depth = self.rng.range(25.0, 60.0);
            let h = self.lognormal(190.0, 0.4).clamp(110.0, 480.0);
            b.push(Building { d, x, w, depth, h });
        }
        for _ in 0..520 {
            let d = 200.0 + 2800.0 * self.rng.unit().powf(1.1);
            let x = self.rng.range(-1.0, 1.0) * spread(d);
            let w = self.rng.range(25.0, 80.0);
            let depth = self.rng.range(20.0, 70.0);
            let h = self.lognormal(70.0, 0.45).clamp(25.0, 150.0);
            b.push(Building { d, x, w, depth, h });
        }
        for _ in 0..160 {
            let d = self.rng.range(120.0, 420.0);
            let x = self.rng.range(-1.0, 1.0) * spread(d) * 1.2;
            let w = self.rng.range(30.0, 70.0);
            let depth = self.rng.range(25.0, 60.0);
            let h = self.rng.range(70.0, 140.0);
            b.push(Building { d, x, w, depth, h });
        }
        for _ in 0..260 {
            let d = self.rng.range(2800.0, 4500.0);
            let half_view = (self.aspect * 0.65) / FOCAL * d;
            let x = self.rng.range(-1.0, 1.0) * half_view;
            let w = self.rng.range(30.0, 90.0);
            let h = self.lognormal(110.0, 0.5).clamp(40.0, 300.0);
            b.push(Building { d, x, w, depth: 40.0, h });
        }
        let (d1, x1, h1) = (self.rng.range(180.0, 260.0), -self.rng.range(260.0, 360.0), self.rng.range(260.0, 380.0));
        b.push(Building { d: d1, x: x1, w: 55.0, depth: 45.0, h: h1 });
        let (d2, x2, h2) = (self.rng.range(220.0, 320.0), self.rng.range(300.0, 420.0), self.rng.range(220.0, 340.0));
        b.push(Building { d: d2, x: x2, w: 50.0, depth: 50.0, h: h2 });
        b.sort_by(|a, c| c.d.partial_cmp(&a.d).unwrap());

        for bl in &b { self.add_building(bl); }
    }

    fn sx(&self, x: f32, z: f32) -> f32 { self.vanish_x + x / z * FOCAL }
    fn sy(&self, y: f32, z: f32) -> f32 { self.horizon + (self.cam_h - y) / z * FOCAL }
    fn coc(d: f32) -> f32 { 0.05 * (1.0 - 0.5 / (d / 100.0).max(1.0)) }

    fn add_building(&mut self, b: &Building) {
        let r = &mut self.rng;
        let seed = r.range(0.0, 100.0);
        let p_lit = r.range(0.05, 0.32);
        let office = r.range(0.0, 0.18);
        let bright = r.range(0.18, 0.4) * (1.0 + 300.0 / (b.d + 300.0)) * (-b.d / 3500.0).exp();
        let haze = 1.0 - (-b.d / 1800.0).exp();
        let crown = if b.h > 110.0 && r.chance(0.4) { (1 + (r.unit() * 4.999) as i32) as f32 } else { 0.0 };
        let floors = (b.h / 3.8).max(10.0);
        let kind = 3.0 + haze * 0.49;

        for (xe, side) in [(b.x - b.w / 2.0, 1.0f32), (b.x + b.w / 2.0, -1.0)] {
            if xe * side <= 0.0 { continue; }
            let (near, far) = (b.d, b.d + b.depth);
            let q = [v2(self.sx(xe, far), self.sy(b.h, far)), v2(self.sx(xe, near), self.sy(b.h, near)),
                     v2(self.sx(xe, near), self.sy(0.0, near)), v2(self.sx(xe, far), self.sy(0.0, far))];
            self.add_facade(&q, seed + 50.0, p_lit, office, bright * 0.6, (b.depth / 3.2).max(4.0), floors, 0.0, kind);
        }

        let x0 = self.sx(b.x - b.w / 2.0, b.d);
        let x1 = self.sx(b.x + b.w / 2.0, b.d);
        let yt = self.sy(b.h, b.d);
        let yb = self.sy(0.0, b.d);
        self.add_facade(&[v2(x0, yt), v2(x1, yt), v2(x1, yb), v2(x0, yb)], seed, p_lit, office, bright,
                        (b.w / 3.2).max(4.0), floors, crown, kind);

        let cx = self.sx(b.x, b.d);
        let half_w = b.w / 2.0 / b.d * FOCAL;
        let r = &mut self.rng;
        if b.h > 200.0 && (b.d < 1100.0 || r.chance(0.2)) {
            let px = cx + r.range(-0.6, 0.6) * half_w;
            let seed = r.unit();
            let period = r.range(1.4, 2.6);
            let phase = r.range(0.0, 3.0);
            self.beacons.push(Beacon { pos: v2(px, yt - 0.004), radius: Self::coc(b.d) * 0.75,
                                       intensity: 0.9 * (1.0 + 200.0 / (b.d + 200.0)), color: v3(1.0, 0.05, 0.03),
                                       seed, period, phase });
        }
        let r = &mut self.rng;
        if crown > 0.0 && b.d < 800.0 {
            let px = cx + r.range(-0.6, 0.6) * half_w;
            let seed = r.unit();
            self.beacons.push(Beacon { pos: v2(px, yt + 0.01), radius: Self::coc(b.d), intensity: bright,
                                       color: CROWN_COLORS[crown as usize - 1] * 0.8, seed, period: 0.0, phase: 0.0 });
        }
        let r = &mut self.rng;
        if b.h > 110.0 && b.d < 1000.0 && r.chance(0.2) {
            let px = cx + r.range(-1.0, 1.0) * half_w;
            let py = yt + r.range(0.02, 0.9) * (b.h / b.d * FOCAL);
            let intensity = r.range(0.06, 0.14);
            let seed = r.unit();
            self.beacons.push(Beacon { pos: v2(px, py), radius: Self::coc(b.d) * 0.8, intensity,
                                       color: v3(1.0, 0.8, 0.55), seed, period: 0.0, phase: 0.0 });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add_facade(&mut self, q: &[Vec2; 4], seed: f32, p_lit: f32, office: f32, bright: f32, cols: f32, floors: f32,
                  crown: f32, kind: f32) {
        let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for p in q { x0 = x0.min(p.x); x1 = x1.max(p.x); y0 = y0.min(p.y); y1 = y1.max(p.y); }
        if !(x1 > 0.0 && x0 < self.aspect && y1 > 0.0 && y0 < 1.0) { return; }
        self.facades.push(GpuShape {
            a: [q[0].x, q[0].y, q[1].x, q[1].y],
            b: [q[2].x, q[2].y, q[3].x, q[3].y],
            c: [seed, p_lit, office, bright],
            d: [kind, cols.floor(), floors.floor(), crown],
        });
    }
}

impl SceneWorld for Towers {
    fn scene_params(&self) -> [f32; 4] { [self.vanish_x, self.horizon, self.cam_h, 0.0] }
    fn set_keep_clock_corner_clear(&mut self, on: bool) { self.em.keep_clock_corner_clear = on; }

    fn update(&mut self, dt: f32, aspect: f32) {
        if (aspect - self.aspect).abs() > 0.01 {
            self.aspect = aspect;
            self.em.aspect = aspect;
            self.build();
        }
        self.time += dt;
        self.em.begin();
        for f in &self.facades { self.em.shape(*f); }
        for b in &self.beacons {
            let mut level = 1.0;
            if b.period > 0.0 {
                level = if fmod((self.time + b.phase) / b.period, 1.0) < 0.35 { 1.0 } else { 0.08 };
            }
            self.em.light(b.pos.x, b.pos.y, b.radius, b.intensity * level, b.color, b.seed);
        }
    }

    fn lights(&self) -> &[GpuBokeh] { &self.em.lights }
    fn shapes(&self) -> &[GpuShape] { &self.em.shapes }
}
