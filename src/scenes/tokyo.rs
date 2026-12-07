//! "Tokyo" – a narrow street packed with neon, seen from a first-floor window (port of TokyoWorld.swift).

use super::{Emitter, SceneWorld};
use crate::util::*;
use std::f32::consts::PI;

#[derive(Clone, Copy)]
enum Behaviour { Steady, Blink(f32, f32), Pulse(f32), Flicker, Dead }

#[derive(Clone, Copy)]
struct Highlight { pos: Vec2, radius: f32, intensity: f32, color: Vec3, seed: f32 }

struct Sign {
    shapes: Vec<GpuShape>,
    highlights: Vec<Highlight>,
    behaviour: Behaviour,
    level: f32,
    phase: f32,
    burst: std::collections::VecDeque<(f32, f32)>,
    step_left: f32,
    next_flicker: f32,
}

impl Sign {
    fn new() -> Self {
        Sign { shapes: vec![], highlights: vec![], behaviour: Behaviour::Steady, level: 1.0, phase: 0.0,
               burst: Default::default(), step_left: 0.0, next_flicker: 5.0 }
    }
}

struct Car { lane: f32, z: f32, speed: f32, oncoming: bool, color: Vec3, taxi: bool, age: f32, seed: f32 }

const PALETTE: [Vec3; 10] = [
    Vec3::new(1.0, 0.10, 0.62), Vec3::new(0.10, 0.90, 1.0), Vec3::new(0.20, 0.38, 1.0), Vec3::new(1.0, 0.22, 0.45),
    Vec3::new(0.62, 0.25, 1.0), Vec3::new(0.55, 1.0, 0.25), Vec3::new(1.0, 0.62, 0.10), Vec3::new(1.0, 0.05, 0.12),
    Vec3::new(1.0, 0.95, 1.0), Vec3::new(0.1, 1.0, 0.7),
];
const WHITE: Vec3 = Vec3::new(1.0, 0.95, 1.0);
const AMBER: Vec3 = Vec3::new(1.0, 0.62, 0.10);
const LIME: Vec3 = Vec3::new(0.55, 1.0, 0.25);
const CAM_H: f32 = 4.2;
const HORIZON: f32 = 0.56;
const FOCAL: f32 = 0.85;
const R0: f32 = 0.045;

pub struct Tokyo {
    rng: Rng,
    em: Emitter,
    signs: Vec<Sign>,
    gate_bulbs: Vec<Highlight>,
    lamps: Vec<Highlight>,
    signals: Vec<(Highlight, Vec2)>,
    cars: Vec<Car>,
    aspect: f32,
    time: f32,
    next_car: f32,
    yaw: f32,
    cam_x: f32,
}

impl Tokyo {
    pub fn new(seed: u64) -> Self {
        Tokyo { rng: Rng::new(seed), em: Emitter::new(), signs: vec![], gate_bulbs: vec![], lamps: vec![], signals: vec![],
                cars: vec![], aspect: 0.0, time: 0.0, next_car: 1.0, yaw: 0.33, cam_x: -3.8 }
    }

    fn project(&self, p: Vec3) -> Option<Vec3> {
        let x = p.x - self.cam_x;
        let z = p.z;
        let (s, c) = self.yaw.sin_cos();
        let xr = x * c - z * s;
        let zr = x * s + z * c;
        if zr <= 0.4 { return None; }
        Some(v3(self.aspect * 0.5 + xr / zr * FOCAL, HORIZON + (CAM_H - p.y) / zr * FOCAL, zr))
    }

    fn coc(zr: f32) -> f32 { R0 * (1.0 - 0.5 / zr.max(1.0)) }
    fn pick(&mut self) -> Vec3 { PALETTE[self.rng.index(PALETTE.len())] }

    fn tube(&self, s: &mut Sign, a: Vec3, b: Vec3, color: Vec3, intensity: f32, width: f32, reflect: bool) {
        let (Some(pa), Some(pb)) = (self.project(a), self.project(b)) else { return };
        let w = width * (10.0 / ((pa.z + pb.z) * 0.5)).clamp(0.35, 1.0);
        s.shapes.push(GpuShape::tube(v2(pa.x, pa.y), v2(pb.x, pb.y), w, color, intensity, false));
        if reflect {
            if let (Some(ra), Some(rb)) = (self.project(v3(a.x, -a.y, a.z)), self.project(v3(b.x, -b.y, b.z))) {
                s.shapes.push(GpuShape::tube(v2(ra.x, ra.y), v2(rb.x, rb.y), w * 1.5, color, intensity * 0.28, true));
            }
        }
    }

    fn polyline(&self, s: &mut Sign, pts: &[Vec3], closed: bool, color: Vec3, intensity: f32, width: f32, reflect: bool) {
        if pts.len() < 2 { return; }
        for i in 0..pts.len() - 1 { self.tube(s, pts[i], pts[i + 1], color, intensity, width, reflect); }
        if closed { self.tube(s, pts[pts.len() - 1], pts[0], color, intensity, width, reflect); }
    }

    fn panel(&self, s: &mut Sign, q: &[Vec3; 4], color: Vec3, intensity: f32, pattern: f32, reflect: bool) {
        let p: Vec<Vec2> = q.iter().filter_map(|v| self.project(*v)).map(|v| v2(v.x, v.y)).collect();
        if p.len() != 4 { return; }
        s.shapes.push(GpuShape::panel(&p, color, intensity, pattern, false, 0.0));
        if reflect {
            let r: Vec<Vec2> = q.iter().filter_map(|v| self.project(v3(v.x, -v.y, v.z))).map(|v| v2(v.x, v.y)).collect();
            if r.len() == 4 {
                s.shapes.push(GpuShape::panel(&r, color, intensity * 0.28, pattern, true, 0.0));
            }
        }
    }

    fn highlights(&mut self, s: &mut Sign, pts: &[Vec3], n: usize, color: Vec3, intensity: f32) {
        if pts.is_empty() { return; }
        for _ in 0..n {
            let i = self.rng.index(pts.len());
            let Some(p) = self.project(pts[i]) else { continue };
            let radius = Self::coc(p.z) * self.rng.range(0.6, 0.95);
            let inten = intensity * self.rng.range(0.15, 0.4);
            let seed = self.rng.unit();
            s.highlights.push(Highlight { pos: v2(p.x, p.y), radius, intensity: inten, color, seed });
        }
    }

    fn facade(l: f32, u: f32, v: f32) -> Vec3 { v3(l, v, u) }

    fn random_behaviour(&mut self) -> Behaviour {
        let r = self.rng.unit();
        if r < 0.55 { return Behaviour::Steady; }
        if r < 0.70 {
            let p = self.rng.range(0.6, 2.5);
            let d = self.rng.range(0.5, 0.85);
            return Behaviour::Blink(p, d);
        }
        if r < 0.85 { return Behaviour::Flicker; }
        if r < 0.95 { return Behaviour::Pulse(self.rng.range(1.5, 4.0)); }
        Behaviour::Dead
    }

    fn flat_sign(&mut self, l: f32, u0: f32, v0: f32, du: f32, dv: f32) -> Sign {
        let mut s = Sign::new();
        const KINDS: [&str; 9] = ["ring", "frame", "arrow", "screen", "banner", "wave", "double", "triangle", "banner"];
        let kind = KINDS[self.rng.index(KINDS.len())];
        let color = self.pick();
        let i = self.rng.range(0.7, 1.8);
        let f = Self::facade;
        let quad = [f(l, u0, v0), f(l, u0 + du, v0), f(l, u0 + du, v0 + dv), f(l, u0, v0 + dv)];

        match kind {
            "ring" => {
                let r = du.min(dv) / 2.0;
                let (cu, cv) = (u0 + du / 2.0, v0 + dv / 2.0);
                let ring: Vec<Vec3> = (0..39).map(|k| {
                    let t = k as f32 / 39.0 * 2.0 * PI;
                    f(l, cu + r * t.cos(), cv + r * t.sin())
                }).collect();
                self.polyline(&mut s, &ring, true, color, i, 0.0045, true);
                self.highlights(&mut s, &ring, 2, color, i);
                if self.rng.chance(0.5) {
                    let r2 = r * 0.62;
                    let inner: Vec<Vec3> = (0..31).map(|k| {
                        let t = k as f32 / 31.0 * 2.0 * PI;
                        f(l, cu + r2 * t.cos(), cv + r2 * t.sin())
                    }).collect();
                    let c2 = self.pick();
                    self.polyline(&mut s, &inner, true, c2, i * 0.8, 0.0025, true);
                }
            }
            "frame" | "double" => {
                self.polyline(&mut s, &quad, true, color, i, 0.0045, true);
                let pat = self.rng.range(150.0, 300.0);
                self.panel(&mut s, &quad, color, i * 0.12, pat, false);
                self.highlights(&mut s, &quad, 2, color, i);
                if kind == "double" {
                    let e = 0.25;
                    let c2 = self.pick();
                    self.polyline(&mut s, &[f(l, u0 + e, v0 + e), f(l, u0 + du - e, v0 + e), f(l, u0 + du - e, v0 + dv - e),
                                            f(l, u0 + e, v0 + dv - e)], true, c2, i * 0.8, 0.0022, true);
                }
            }
            "arrow" => {
                let n = self.rng.range(2.0, 3.99) as i32;
                for k in 0..n {
                    let uu = u0 + k as f32 * du / n as f32;
                    let chevron = [f(l, uu, v0), f(l, uu + du / n as f32 * 0.8, v0 + dv / 2.0), f(l, uu, v0 + dv)];
                    self.polyline(&mut s, &chevron, false, color, i, 0.003, true);
                    self.highlights(&mut s, &chevron, 1, color, i);
                }
            }
            "triangle" => {
                let tri = [f(l, u0, v0), f(l, u0 + du, v0), f(l, u0 + du / 2.0, v0 + dv)];
                self.polyline(&mut s, &tri, true, color, i, 0.003, true);
                self.highlights(&mut s, &tri, 1, color, i);
            }
            "wave" => {
                let pts: Vec<Vec3> = (0..24).map(|k| {
                    let u = u0 + du * k as f32 / 23.0;
                    f(l, u, v0 + dv / 2.0 + dv * 0.3 * ((u - u0) / du * 4.0 * PI).sin())
                }).collect();
                self.polyline(&mut s, &pts, false, color, i, 0.003, true);
                self.highlights(&mut s, &pts, 1, color, i);
            }
            "screen" => {
                self.panel(&mut s, &quad, color, i * 0.55, -1.0, true);
                let c2 = self.pick();
                self.panel(&mut s, &quad, c2, i * 0.55, -2.0, true);
                self.highlights(&mut s, &quad, 2, color, i);
            }
            _ => {
                let q = [f(l, u0, v0), f(l, u0 + du, v0), f(l, u0 + du, v0 + dv * 0.45), f(l, u0, v0 + dv * 0.45)];
                let pat = self.rng.range(60.0, 140.0);
                self.panel(&mut s, &q, color, i * 0.8, pat, true);
                self.highlights(&mut s, &q, 2, color, i);
            }
        }
        s
    }

    fn blade_sign(&mut self, l: f32, side: f32, z: f32, v0: f32, dv: f32, width: f32) -> Sign {
        let mut s = Sign::new();
        let color = self.pick();
        let i = self.rng.range(0.8, 1.9);
        let s0 = l - side * 0.3;
        let s1 = l - side * (0.3 + width);
        let q = [v3(s0, v0, z), v3(s1, v0, z), v3(s1, v0 + dv, z), v3(s0, v0 + dv, z)];
        self.panel(&mut s, &q, color, i * 0.35, 0.0, true);
        self.polyline(&mut s, &q, true, color, i, 0.0022, true);
        self.highlights(&mut s, &q, 2, color, i);
        let glyph = if self.rng.chance(0.5) { WHITE } else { self.pick() };
        let mid = (s0 + s1) / 2.0;
        let n = ((dv / (width * 0.9)) as i32).max(2);
        for k in 0..n {
            let cv = v0 + dv * (k as f32 + 0.5) / n as f32;
            let h = dv / n as f32 * 0.36;
            let strokes = self.rng.range(2.0, 3.99) as i32;
            for _ in 0..strokes {
                if self.rng.chance(0.5) {
                    let a = self.rng.range(-0.35, 0.35) * width;
                    let vv = cv + self.rng.range(-h, h);
                    self.tube(&mut s, v3(mid + a - width * 0.3, vv, z), v3(mid + a + width * 0.3, vv, z), glyph, i * 0.9, 0.0016, false);
                } else {
                    let a = self.rng.range(-0.3, 0.3) * width;
                    self.tube(&mut s, v3(mid + a, cv - h, z), v3(mid + a, cv + h, z), glyph, i * 0.9, 0.0016, false);
                }
            }
        }
        s
    }

    fn add(&mut self, mut s: Sign, behaviour: Option<Behaviour>) {
        if s.shapes.is_empty() && s.highlights.is_empty() { return; }
        s.behaviour = match behaviour { Some(b) => b, None => self.random_behaviour() };
        s.phase = self.rng.range(0.0, 10.0);
        s.next_flicker = self.rng.range(2.0, 15.0);
        self.signs.push(s);
    }

    fn build(&mut self) {
        self.signs.clear(); self.gate_bulbs.clear(); self.lamps.clear(); self.signals.clear(); self.cars.clear();

        let turn = self.rng.range(16.0, 22.0) * PI / 180.0;
        self.yaw = if self.rng.chance(0.5) { turn } else { -turn };
        let near_side: f32 = if self.yaw > 0.0 { 1.0 } else { -1.0 };
        self.cam_x = -3.8 * near_side;

        for side in [-1.0f32, 1.0] {
            let l = 6.0 * side;
            let mut z: f32 = if side == near_side { 3.0 } else { 14.0 };
            while z < 150.0 {
                let n = self.rng.range(1.0, 3.99) as i32;
                for _ in 0..n {
                    if !self.rng.chance(0.75) { continue; }
                    let (a, b, c, d) = (self.rng.range(3.0, 16.0), self.rng.range(1.5, 4.5), self.rng.range(0.9, 3.0), z);
                    let s = self.flat_sign(l, d, a, b, c);
                    self.add(s, None);
                }
                if self.rng.chance(0.65) {
                    let zz = z + self.rng.range(0.0, 2.0);
                    let (v0, dv, w) = (self.rng.range(3.5, 9.0), self.rng.range(3.0, 8.0), self.rng.range(0.7, 1.2));
                    let s = self.blade_sign(l, side, zz, v0, dv, w);
                    self.add(s, None);
                }
                if self.rng.chance(0.7) && z > 7.0 {
                    let mut s = Sign::new();
                    let color = if self.rng.chance(0.25) { WHITE } else { self.pick() };
                    let w = self.rng.range(2.0, 3.5);
                    let f = Self::facade;
                    let q = [f(l, z, 0.3), f(l, z + w, 0.3), f(l, z + w, 2.6), f(l, z, 2.6)];
                    let (inten, pat) = (self.rng.range(0.12, 0.3), self.rng.range(40.0, 90.0));
                    self.panel(&mut s, &q, color, inten, pat, true);
                    self.highlights(&mut s, &q, 1, color, 0.8);
                    self.add(s, Some(Behaviour::Steady));
                }
                z += self.rng.range(2.2, 5.0) * (1.0 + z / 80.0);
            }
        }

        let gz = self.rng.range(45.0, 70.0);
        let mut gate = Sign::new();
        let gate_color = self.pick();
        let gq = [v3(-6.0, 7.2, gz), v3(6.0, 7.2, gz), v3(6.0, 9.4, gz), v3(-6.0, 9.4, gz)];
        self.panel(&mut gate, &gq, gate_color, 1.2, 80.0, true);
        self.polyline(&mut gate, &[v3(-6.0, 7.0, gz), v3(6.0, 7.0, gz), v3(6.0, 9.6, gz), v3(-6.0, 9.6, gz)], true, WHITE, 0.8, 0.0025, true);
        self.highlights(&mut gate, &gq, 4, gate_color, 1.2);
        self.add(gate, Some(Behaviour::Steady));
        for i in 0..16 {
            let x = -5.6 + 11.2 * i as f32 / 15.0;
            if let Some(p) = self.project(v3(x, 9.9, gz)) {
                self.gate_bulbs.push(Highlight { pos: v2(p.x, p.y), radius: Self::coc(p.z) * 0.7, intensity: 0.35,
                                                 color: AMBER, seed: i as f32 / 16.0 });
            }
        }

        let mut zz = 10.0;
        while zz < 60.0 {
            for x in [-4.5f32, 4.5] {
                if let Some(p) = self.project(v3(x, 6.5, zz)) {
                    let seed = self.rng.unit();
                    self.lamps.push(Highlight { pos: v2(p.x, p.y), radius: Self::coc(p.z), intensity: 0.6 / (1.0 + p.z * 0.08),
                                                color: v3(0.85, 0.9, 1.0), seed });
                }
            }
            zz += 18.0;
        }
        for x in [-4.2f32, 4.2] {
            if let (Some(p), Some(r)) = (self.project(v3(x, 5.0, 22.0)), self.project(v3(x, -5.0, 22.0))) {
                let seed = self.rng.unit();
                self.signals.push((Highlight { pos: v2(p.x, p.y), radius: Self::coc(p.z) * 0.8, intensity: 0.9,
                                               color: Vec3::ZERO, seed }, v2(r.x, r.y)));
            }
        }
        let n = self.rng.range(2.0, 5.0) as i32;
        for _ in 0..n { self.spawn_car(true); }
    }

    fn spawn_car(&mut self, random_z: bool) {
        let r = &mut self.rng;
        let oncoming = r.chance(0.5);
        let speed = r.range(7.0, 13.0);
        let z = if random_z { r.range(8.0, 100.0) } else if oncoming { 140.0 } else { 5.0 };
        let seed_taxi = oncoming && r.chance(0.5);
        let seed = r.unit();
        self.cars.push(Car { lane: if oncoming { -1.6 } else { 1.6 }, z, speed, oncoming,
                             color: if oncoming { v3(1.0, 0.93, 0.82) } else { v3(1.0, 0.04, 0.03) },
                             taxi: seed_taxi, age: if random_z { 10.0 } else { 0.0 }, seed });
        if self.cars.len() > 10 { self.cars.remove(0); }
    }

    fn signal_color(&self) -> Vec3 {
        let p = fmod(self.time, 30.0);
        if p < 14.0 { v3(0.1, 1.0, 0.55) } else if p < 17.0 { v3(1.0, 0.62, 0.04) } else { v3(1.0, 0.06, 0.03) }
    }

    fn update_level(rng: &mut Rng, time: f32, s: &mut Sign, dt: f32) {
        let mut target = 1.0;
        match s.behaviour {
            Behaviour::Steady => target = 1.0,
            Behaviour::Dead => target = 0.04,
            Behaviour::Pulse(speed) => target = 0.55 + 0.45 * (time * speed + s.phase).sin(),
            Behaviour::Blink(period, duty) => {
                target = if fmod((time + s.phase) / period, 1.0) < duty { 1.0 } else { 0.05 };
            }
            Behaviour::Flicker => {
                if !s.burst.is_empty() {
                    s.step_left -= dt;
                    if s.step_left <= 0.0 {
                        s.burst.pop_front();
                        s.step_left = s.burst.front().map(|b| b.1).unwrap_or(0.0);
                    }
                    target = s.burst.front().map(|b| b.0).unwrap_or(1.0);
                } else {
                    s.next_flicker -= dt;
                    if s.next_flicker <= 0.0 {
                        let count = rng.range(2.0, 7.0) as i32;
                        for _ in 0..count {
                            let lv = if rng.chance(0.75) { rng.range(0.0, 0.08) } else { rng.range(0.15, 0.45) };
                            let du = rng.range(0.03, 0.09);
                            s.burst.push_back((lv, du));
                            let lv2 = rng.range(0.7, 1.0);
                            let du2 = rng.range(0.04, 0.12);
                            s.burst.push_back((lv2, du2));
                        }
                        s.step_left = s.burst.front().map(|b| b.1).unwrap_or(0.0);
                        s.next_flicker = rng.range(3.0, 14.0);
                    }
                }
            }
        }
        s.level += (target - s.level) * (dt * if target > s.level { 40.0 } else { 90.0 }).min(1.0);
    }
}

impl SceneWorld for Tokyo {
    fn scene_params(&self) -> [f32; 4] { [self.aspect * 0.5 - self.yaw.tan() * FOCAL, HORIZON, 0.0, 0.0] }
    fn set_keep_clock_corner_clear(&mut self, on: bool) { self.em.keep_clock_corner_clear = on; }

    fn update(&mut self, dt: f32, aspect: f32) {
        if (aspect - self.aspect).abs() > 0.01 {
            self.aspect = aspect;
            self.em.aspect = aspect;
            self.build();
        }
        self.time += dt;
        let time = self.time;
        for s in self.signs.iter_mut() { Self::update_level(&mut self.rng, time, s, dt); }

        self.next_car -= dt;
        if self.next_car <= 0.0 {
            self.spawn_car(false);
            self.next_car = self.rng.range(1.5, 5.0);
        }
        for c in self.cars.iter_mut() {
            c.age += dt;
            c.z += (if c.oncoming { -1.0 } else { 1.0 }) * c.speed * dt;
        }
        self.cars.retain(|c| if c.oncoming { c.z >= 3.0 } else { c.z <= 150.0 });

        self.em.begin();
        for s in &self.signs {
            for shape in &s.shapes {
                let mut sh = *shape;
                sh.c[3] *= s.level;
                self.em.shape(sh);
            }
            for h in &s.highlights {
                self.em.light(h.pos.x, h.pos.y, h.radius, h.intensity * s.level, h.color, h.seed);
            }
        }
        for b in &self.gate_bulbs {
            let on = if fmod(time * 1.5 - b.seed, 1.0) < 0.5 { 1.0 } else { 0.35 };
            self.em.light(b.pos.x, b.pos.y, b.radius, b.intensity * on, b.color, b.seed);
        }
        for l in &self.lamps { self.em.light(l.pos.x, l.pos.y, l.radius, l.intensity, l.color, l.seed); }
        let sc = self.signal_color();
        for (l, r) in &self.signals {
            self.em.light(l.pos.x, l.pos.y, l.radius, l.intensity, sc, l.seed);
            self.em.light(r.x, r.y, l.radius, l.intensity * 0.15, sc, l.seed + 0.5);
        }
        for ci in 0..self.cars.len() {
            let c = &self.cars[ci];
            let fade = (c.age * 1.2).min(1.0) * (1.0 - smooth_step(110.0, 145.0, c.z)) * smooth_step(3.0, 8.0, c.z);
            let (lane, z, oncoming, color, seed, taxi) = (c.lane, c.z, c.oncoming, c.color, c.seed, c.taxi);
            for sgn in [-1.0f32, 1.0] {
                let Some(p) = self.project(v3(lane + sgn * 0.75, 0.7, z)) else { continue };
                let i = (if oncoming { 1.6 } else { 1.2 }) / (1.0 + p.z * 0.08) * fade;
                self.em.light(p.x, p.y, Self::coc(p.z), i, color, seed + sgn * 0.1);
                for (k, m) in [0.3f32, 0.15, 0.07].iter().enumerate() {
                    if let Some(r) = self.project(v3(lane + sgn * 0.75, -0.7 * (1.0 + k as f32 * 0.9), z)) {
                        self.em.light(r.x, r.y, Self::coc(r.z) * 0.9, i * m, color, seed + 0.3 + k as f32 * 0.1);
                    }
                }
            }
            if taxi {
                if let Some(p) = self.project(v3(lane, 1.7, z)) {
                    self.em.light(p.x, p.y, Self::coc(p.z) * 0.6, 0.8 / (1.0 + p.z * 0.08) * fade, LIME, seed + 0.9);
                }
            }
        }
    }

    fn lights(&self) -> &[GpuBokeh] { &self.em.lights }
    fn shapes(&self) -> &[GpuShape] { &self.em.shapes }
}
