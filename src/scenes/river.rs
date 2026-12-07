//! "River" – the view from a high window across a river at night (port of RiverWorld.swift).

use super::{Emitter, SceneWorld};
use crate::util::*;

#[derive(Clone, Copy)]
struct Light {
    x: f32, y: f32, color: Vec3, intensity: f32, radius: f32,
    length: f32, // reflection length; 0 = no reflection
    seed: f32, level: f32, target: f32, timer: f32,
}

struct BoatLight { dx: f32, dy: f32, color: Vec3, intensity: f32, radius: f32, reflects: bool, seed: f32 }

struct Boat { x: f32, y: f32, scale: f32, heading: f32, speed: f32, length: f32, lights: Vec<BoatLight> }

const HORIZON: f32 = 0.44;
const R0: f32 = 0.052;
const WARM: [Vec3; 3] = [Vec3::new(1.0, 0.80, 0.50), Vec3::new(1.0, 0.86, 0.62), Vec3::new(1.0, 0.72, 0.42)];
const SODIUM: Vec3 = Vec3::new(1.0, 0.55, 0.18);
const LED: Vec3 = Vec3::new(0.85, 0.90, 1.0);

pub struct River {
    rng: Rng,
    em: Emitter,
    shore: Vec<Light>,
    windows: Vec<Light>,
    boats: Vec<Boat>,
    aspect: f32,
    time: f32,
    skyline_seed: f32,
}

impl River {
    pub fn new(seed: u64) -> Self {
        River { rng: Rng::new(seed), em: Emitter::new(), shore: vec![], windows: vec![], boats: vec![],
                aspect: 0.0, time: 0.0, skyline_seed: 0.0 }
    }

    fn build(&mut self) {
        let hz = HORIZON;
        self.shore.clear(); self.windows.clear(); self.boats.clear();
        self.skyline_seed = self.rng.range(0.0, 100.0);

        let mut x = self.rng.range(0.0, 0.05);
        while x < self.aspect {
            let r = &mut self.rng;
            let led = r.chance(0.4);
            let intensity = r.range(0.35, 0.8);
            let radius = R0 * r.range(0.85, 1.0);
            let length = r.range(0.12, 0.25);
            let seed = r.unit();
            self.shore.push(Light { x, y: hz - 0.012, color: if led { LED } else { SODIUM }, intensity, radius, length,
                                    seed, level: 1.0, target: 1.0, timer: 0.0 });
            x += self.rng.range(0.12, 0.3);
        }

        let from_left = self.rng.chance(0.5);
        for i in 0..8 {
            let t = i as f32 / 7.0;
            let a = self.aspect;
            let bx = if from_left { t * 0.55 * a } else { a - t * 0.55 * a };
            let by = hz - 0.035 - 0.05 * (std::f32::consts::PI * (t / 0.8).min(1.0)).sin() * (1.0 - t * 0.3) + t * t * 0.02;
            let seed = self.rng.unit();
            self.shore.push(Light { x: bx, y: by, color: SODIUM, intensity: 0.55, radius: R0 * 0.9, length: 0.16, seed,
                                    level: 1.0, target: 1.0, timer: 0.0 });
        }

        let cols = [v3(1.0, 0.75, 0.45), v3(1.0, 0.85, 0.6), v3(0.8, 0.88, 1.0)];
        for _ in 0..14 {
            let r = &mut self.rng;
            let on = r.chance(0.75);
            let x = r.range(0.0, self.aspect);
            let y = hz - r.range(0.03, 0.2);
            let color = cols[(r.unit() * 2.999) as usize];
            let intensity = r.range(0.06, 0.22);
            let radius = R0 * r.range(0.5, 0.8);
            let seed = r.unit();
            let lv = if on { 1.0 } else { 0.0 };
            let timer = r.range(15.0, 120.0);
            self.windows.push(Light { x, y, color, intensity, radius, length: 0.0, seed, level: lv, target: lv, timer });
        }

        let b1 = self.make_boat(1.25, hz + 0.24, 2, 1.6, true);
        let b2 = self.make_boat(0.45, hz + 0.035, 1, 0.9, true);
        self.boats.push(b1);
        self.boats.push(b2);
    }

    fn make_boat(&mut self, scale: f32, y: f32, decks: usize, brightness: f32, on_screen: bool) -> Boat {
        let r = &mut self.rng;
        let heading: f32 = if r.chance(0.5) { 1.0 } else { -1.0 };
        let length = 0.42 * scale;
        let mut lights = Vec::new();
        for deck in 0..decks {
            let n = ((11.0 * scale) as i32 - deck as i32 * 2).max(1);
            for i in 0..n {
                if !r.chance(0.85) { continue; }
                let t = (i as f32 + 0.5) / n as f32;
                let color = WARM[(r.unit() * 2.999) as usize];
                let intensity = brightness * r.range(0.5, 0.85);
                let seed = r.unit();
                lights.push(BoatLight {
                    dx: -length / 2.0 + t * length * (1.0 - deck as f32 * 0.12) + deck as f32 * length * 0.05,
                    dy: -(deck as f32) * 0.028 * scale,
                    color, intensity, radius: R0 * 0.62 * scale.powf(0.3), reflects: true, seed,
                });
            }
        }
        let s1 = r.unit();
        lights.push(BoatLight { dx: heading * length / 2.0, dy: -0.01,
                                color: if heading > 0.0 { v3(1.0, 0.05, 0.03) } else { v3(0.1, 1.0, 0.4) },
                                intensity: brightness * 0.8, radius: R0 * 0.7, reflects: true, seed: s1 });
        let s2 = r.unit();
        lights.push(BoatLight { dx: -heading * length / 2.0, dy: -0.01, color: v3(1.0, 0.95, 0.9),
                                intensity: brightness * 0.5, radius: R0 * 0.7, reflects: false, seed: s2 });
        let s3 = r.unit();
        lights.push(BoatLight { dx: heading * length * 0.2, dy: -0.07 * scale, color: v3(1.0, 0.95, 0.9),
                                intensity: brightness * 0.6, radius: R0 * 0.6, reflects: false, seed: s3 });

        let small = scale < 1.0;
        let speed = if small { r.range(0.018, 0.028) } else { r.range(0.010, 0.016) };
        let x = if on_screen { r.range(0.15, 0.85) * self.aspect } else if heading > 0.0 { -length } else { self.aspect + length };
        Boat { x, y, scale, heading, speed, length, lights }
    }

    fn reflect(&mut self, x: f32, y: f32, intensity: f32, color: Vec3, length: f32, r: f32, seed: f32) {
        if length <= 0.0 { return; }
        let y0 = HORIZON + (HORIZON - y) * 0.6 + 0.004;
        let t = self.time;
        let wobble = 0.004 * (t * 1.7 + seed * 20.0).sin() + 0.002 * (t * 3.1 + seed * 7.0).sin();
        self.em.light(x + wobble, y0, r * 0.85, intensity * 0.22, color, seed + 0.3);
        self.em.light(x - wobble * 1.4, y0 + length * 0.35, r * 0.85, intensity * 0.08, color, seed + 0.6);
        let w = r * 0.45;
        self.em.shape(GpuShape::simple(
            &[v2(x - w, y0), v2(x + w, y0), v2(x + w, y0 + length * 1.8), v2(x - w, y0 + length * 1.8)],
            color, intensity * 0.9, 2.0));
    }
}

impl SceneWorld for River {
    fn scene_params(&self) -> [f32; 4] { [HORIZON, self.skyline_seed, 0.0, 0.0] }
    fn set_keep_clock_corner_clear(&mut self, on: bool) { self.em.keep_clock_corner_clear = on; }

    fn update(&mut self, dt: f32, aspect: f32) {
        if (aspect - self.aspect).abs() > 0.01 {
            self.aspect = aspect;
            self.em.aspect = aspect;
            self.build();
        }
        self.time += dt;

        for w in self.windows.iter_mut() {
            w.timer -= dt;
            if w.timer <= 0.0 {
                w.target = if w.target > 0.5 { 0.0 } else { 1.0 };
                w.timer = self.rng.range(20.0, 150.0);
            }
            w.level += (w.target - w.level) * (dt * 4.0).min(1.0);
        }

        for i in 0..self.boats.len() {
            let b = &mut self.boats[i];
            b.x += b.heading * b.speed * dt;
            if b.x < -b.length * 0.8 || b.x > self.aspect + b.length * 0.8 {
                let big = b.scale >= 1.0;
                let (scale, y) = (b.scale, b.y);
                self.boats[i] = self.make_boat(scale, y, if big { 2 } else { 1 }, if big { 1.6 } else { 0.9 }, false);
            }
        }

        self.em.begin();
        for i in 0..self.shore.len() {
            let l = self.shore[i];
            self.em.light(l.x, l.y, l.radius, l.intensity, l.color, l.seed);
            self.reflect(l.x, l.y, l.intensity, l.color, l.length, l.radius, l.seed);
        }
        for i in 0..self.windows.len() {
            let w = self.windows[i];
            self.em.light(w.x, w.y, w.radius, w.intensity * w.level, w.color, w.seed);
        }
        for bi in 0..self.boats.len() {
            for li in 0..self.boats[bi].lights.len() {
                let b = &self.boats[bi];
                let l = &b.lights[li];
                let (x, y) = (b.x + l.dx, b.y + l.dy);
                let (r, inten, col, seed, refl, bs) = (l.radius, l.intensity, l.color, l.seed, l.reflects, b.scale);
                self.em.light(x, y, r, inten, col, seed);
                if refl { self.reflect(x, y, inten * 0.6, col, 0.10 * bs, R0 * 0.6, seed); }
            }
        }
    }

    fn lights(&self) -> &[GpuBokeh] { &self.em.lights }
    fn shapes(&self) -> &[GpuShape] { &self.em.shapes }
}
