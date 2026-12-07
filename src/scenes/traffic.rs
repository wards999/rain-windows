//! "Traffic jam" – three lanes on a wet night, seen through our own windscreen, with the
//! street behind us in the rear-view mirror (port of TrafficWorld.swift).

use super::{SceneWorld, MAX_LIGHTS};
use crate::util::*;

pub const CAM_HEIGHT: f32 = 1.15;
pub const FOCAL: f32 = 0.92;
pub const MIRROR_FOCAL: f32 = 0.30;

/// Must match `trafficMirror` in rain.hlsl: centre and half size (glass units).
pub fn mirror(aspect: f32) -> (Vec2, Vec2) {
    let hw = (aspect * 0.16).min(0.27);
    (v2(aspect - 0.035 - hw, 0.115), v2(hw, 0.085))
}

const LANE_XS: [f32; 3] = [-3.5, 0.0, 3.5];
const SODIUM: Vec3 = Vec3::new(1.0, 0.50, 0.15);
const LED_WHITE: Vec3 = Vec3::new(0.82, 0.90, 1.0);
const TAIL_RED: Vec3 = Vec3::new(1.0, 0.035, 0.02);
const AMBER: Vec3 = Vec3::new(1.0, 0.50, 0.05);
const HEADS: [Vec3; 4] = [Vec3::new(1.0, 0.9, 0.74), Vec3::new(0.86, 0.93, 1.0), Vec3::new(0.8, 0.88, 1.0), Vec3::new(1.0, 0.95, 0.88)];
const WINDOW_COLORS: [Vec3; 4] = [
    Vec3::new(1.0, 0.72, 0.42), Vec3::new(1.0, 0.84, 0.60), Vec3::new(0.95, 0.62, 0.30), Vec3::new(0.78, 0.86, 1.0),
];

#[derive(Clone, Copy)]
struct Car {
    z: f32, v: f32, length: f32, span: f32, height: f32, power: f32, seed: f32, head: Vec3,
    brake: f32, signal: f32, rear_fog: bool, reaction: f32, is_us: bool,
}

struct Lane { x: f32, cars: Vec<Car>, pace: f32, target: f32, timer: f32 }
struct Lamp { x: f32, h: f32, z: f32, color: Vec3, power: f32, seed: f32 }
struct Oncoming { x: f32, z: f32, v: f32, power: f32, seed: f32, head: Vec3 }
struct Glow { x: f32, y: f32, color: Vec3, power: f32, seed: f32 }
#[derive(Clone, Copy)]
struct Body { x0: f32, x1: f32, y0: f32, y1: f32, d: f32 }

pub struct Traffic {
    rng: Rng,
    aspect: f32,
    time: f32,
    horizon: f32,
    vanish: f32,
    base_radius: f32,
    warmth: f32,
    sodium_share: f32,
    lanes: Vec<Lane>,
    lamps: Vec<Lamp>,
    oncoming: Vec<Oncoming>,
    glows: Vec<Glow>,
    next_oncoming: f32,
    signal_z: f32,
    signal_offset: f32,
    eye_z: f32,
    lights: Vec<GpuBokeh>,
    shapes: Vec<GpuShape>,
    bodies: Vec<Body>,
    mirror_bodies: Vec<Body>,
    opaque_count: usize,
    mirror_box: [f32; 4],
    keep_clock_corner_clear: bool,
    ahead: Vec<(f32, Car, f32)>, // scratch: lane x, car, distance
}

impl Traffic {
    pub fn new(seed: u64) -> Self {
        Traffic {
            rng: Rng::new(seed), aspect: 0.0, time: 0.0, horizon: 0.5, vanish: 0.5, base_radius: 0.058, warmth: 1.0,
            sodium_share: 0.6, lanes: vec![], lamps: vec![], oncoming: vec![], glows: vec![], next_oncoming: 1.0,
            signal_z: 100.0, signal_offset: 0.0, eye_z: 0.0, lights: Vec::with_capacity(MAX_LIGHTS),
            shapes: Vec::with_capacity(512), bodies: vec![], mirror_bodies: vec![], opaque_count: 0,
            mirror_box: [0.0; 4], keep_clock_corner_clear: false, ahead: vec![],
        }
    }

    fn build(&mut self) {
        let r = &mut self.rng;
        self.horizon = r.range(0.46, 0.53);
        self.vanish = 0.5 + r.range(-0.04, 0.04);
        self.base_radius = r.range(0.05, 0.066);
        self.warmth = [1.0, 0.7, 0.3][((r.unit() * 3.0) as usize) % 3];
        self.sodium_share = if self.warmth > 0.9 { 0.95 } else if self.warmth > 0.5 { 0.6 } else { 0.1 };
        self.time = 0.0;
        self.eye_z = 2.3;

        self.lanes = LANE_XS.iter().map(|&x| {
            let pace = self.rng.range(0.3, 2.5);
            let target = self.rng.range(0.0, 3.0);
            let timer = self.rng.range(3.0, 12.0);
            Lane { x, cars: vec![], pace, target, timer }
        }).collect();
        for li in 0..self.lanes.len() {
            let mut z = -95.0;
            let mut cars: Vec<Car> = Vec::new();
            let pace = self.lanes[li].pace;
            while z < 165.0 {
                let mut c = self.make_car(z, pace);
                if li == 1 && z > -6.0 && !cars.iter().any(|c| c.is_us) {
                    c = self.make_car(z, pace);
                    c.is_us = true;
                    c.length = 4.5;
                }
                cars.push(c);
                z = c.z + c.length + self.gap(c.v);
            }
            cars.reverse();
            self.lanes[li].cars = cars;
        }

        self.lamps.clear();
        for side in [-1.0f32, 1.0] {
            let sod = self.rng.chance(self.sodium_share);
            let spacing = self.rng.range(22.0, 34.0);
            let mut z = self.rng.range(-100.0, -80.0);
            while z < 170.0 {
                let r = &mut self.rng;
                let x = side * r.range(12.5, 14.0);
                let h = r.range(7.5, 9.0);
                let color = (if sod { SODIUM } else { LED_WHITE }) * r.range(0.9, 1.05);
                let power = r.range(0.9, 1.2);
                let seed = r.unit();
                self.lamps.push(Lamp { x, h, z, color, power, seed });
                z += spacing * self.rng.range(0.9, 1.1);
            }
        }

        self.oncoming.clear();
        let n = self.rng.range(3.0, 8.0) as i32;
        for _ in 0..n {
            let z = self.eye_z + self.rng.range(-90.0, 150.0);
            self.spawn_oncoming(z);
        }

        self.glows.clear();
        let n = self.rng.range(8.0, 22.0) as i32;
        for _ in 0..n {
            let r = &mut self.rng;
            let x = r.range(0.0, self.aspect);
            let side = (x / self.aspect - self.vanish).abs() * 2.0;
            let y = self.horizon - if side > 0.35 { r.range(0.04, 0.3) } else { r.range(0.02, 0.08) };
            let color = WINDOW_COLORS[((r.unit() * 4.0) as usize) % 4];
            let power = r.range(0.1, 0.3);
            let seed = r.unit();
            self.glows.push(Glow { x, y, color, power, seed });
        }

        self.signal_z = self.eye_z + self.rng.range(60.0, 110.0);
        self.signal_offset = self.rng.range(0.0, 30.0);
    }

    fn gap(&mut self, v: f32) -> f32 { self.rng.range(1.8, 4.2) + v * 1.2 }

    fn make_car(&mut self, z: f32, v: f32) -> Car {
        let r = &mut self.rng;
        let length = r.range(4.1, 4.9);
        let span = r.range(0.6, 0.75);
        let height = r.range(0.75, 0.95);
        let power = r.range(0.8, 1.15);
        let seed = r.unit();
        let head = HEADS[((r.unit() * 4.0) as usize) % 4];
        let signal = if r.chance(0.05) { if r.chance(0.5) { -1.0 } else { 1.0 } } else { 0.0 };
        let rear_fog = r.chance(0.04);
        let reaction = r.range(0.8, 1.3);
        Car { z, v, length, span, height, power, seed, head, brake: 1.0, signal, rear_fog, reaction, is_us: false }
    }

    fn spawn_oncoming(&mut self, z: f32) {
        let r = &mut self.rng;
        let x = -(if r.chance(0.5) { r.range(10.8, 12.5) } else { r.range(14.0, 16.5) });
        let v = r.range(9.0, 14.0);
        let power = r.range(0.8, 1.1);
        let seed = r.unit();
        let head = HEADS[((r.unit() * 4.0) as usize) % 4];
        self.oncoming.push(Oncoming { x, z, v, power, seed, head });
    }

    fn update_lanes(&mut self, dt: f32) {
        for li in 0..self.lanes.len() {
            let lane = &mut self.lanes[li];
            lane.timer -= dt;
            if lane.timer <= 0.0 {
                lane.target = if self.rng.chance(0.35) { 0.0 } else { self.rng.range(0.6, 3.6) };
                lane.timer = self.rng.range(5.0, 16.0);
            }
            lane.pace += (lane.target - lane.pace) * (dt * 0.4).min(1.0);
            let pace = lane.pace;
            let cars = &mut lane.cars;
            for i in 0..cars.len() {
                let mut c = cars[i];
                let desired = if i == 0 {
                    pace
                } else {
                    let lead = cars[i - 1];
                    let room = lead.z - (c.z + c.length);
                    ((room - 2.0) / (1.3 * c.reaction)).clamp(0.0, 4.5)
                };
                let a = ((desired - c.v) * 1.2 / c.reaction).clamp(-3.5, 1.2);
                c.v = (c.v + a * dt).max(0.0);
                c.z += c.v * dt;
                if i > 0 { c.z = c.z.min(cars[i - 1].z - c.length - 0.8); }
                let braking = if a < -0.25 || c.v < 0.15 { 1.0 } else { 0.0 };
                c.brake += (braking - c.brake) * (dt * 8.0).min(1.0);
                cars[i] = c;
            }
        }
        if let Some(us) = self.lanes[1].cars.iter().find(|c| c.is_us) { self.eye_z = us.z + 2.3; }

        for li in 0..self.lanes.len() {
            let mut cars = std::mem::take(&mut self.lanes[li].cars);
            if let Some(first) = cars.first().copied() {
                if first.z - self.eye_z < 150.0 {
                    let z = first.z + first.length + self.gap(first.v);
                    let c = self.make_car(z, first.v);
                    cars.insert(0, c);
                }
            }
            if cars.len() > 1 && !cars[0].is_us && cars[0].z - self.eye_z > 170.0 { cars.remove(0); }
            if let Some(last) = cars.last().copied() {
                if last.z + last.length - self.eye_z > -85.0 {
                    let mut c = self.make_car(0.0, last.v);
                    c.z = last.z - self.gap(last.v) - c.length;
                    cars.push(c);
                }
            }
            if cars.len() > 1 {
                let last = cars[cars.len() - 1];
                if !last.is_us && last.z + last.length - self.eye_z < -100.0 { cars.pop(); }
            }
            self.lanes[li].cars = cars;
        }
    }

    fn update_scenery(&mut self, dt: f32) {
        for left in [true, false] {
            let mut front = f32::NEG_INFINITY;
            for l in &self.lamps { if (l.x < 0.0) == left { front = front.max(l.z); } }
            for i in 0..self.lamps.len() {
                if (self.lamps[i].x < 0.0) == left && self.lamps[i].z - self.eye_z < -100.0 {
                    front += self.rng.range(22.0, 34.0);
                    self.lamps[i].z = front;
                }
            }
        }
        for o in self.oncoming.iter_mut() { o.z -= o.v * dt; }
        let ez = self.eye_z;
        self.oncoming.retain(|o| o.z - ez >= -95.0);
        self.next_oncoming -= dt;
        if self.next_oncoming <= 0.0 {
            self.spawn_oncoming(ez + 165.0);
            self.next_oncoming = self.rng.range(1.5, 7.0);
        }
        if self.signal_z - self.eye_z < 25.0 { self.signal_z = self.eye_z + self.rng.range(90.0, 160.0); }
    }

    fn project(&self, x: f32, h: f32, d: f32) -> Vec2 {
        v2(self.aspect * self.vanish + x / d * FOCAL, self.horizon + (CAM_HEIGHT - h) / d * FOCAL)
    }

    fn project_mirror(&self, x: f32, h: f32, d: f32) -> Vec2 {
        let (c, _) = mirror(self.aspect);
        v2(c.x + x / d * MIRROR_FOCAL, c.y + 0.006 + (CAM_HEIGHT - h) / d * MIRROR_FOCAL)
    }

    fn coc(&self, d: f32) -> f32 { self.base_radius * (1.0 - 0.5 / d.max(1.0)) }
    fn far(d: f32) -> f32 { (1.0 - smooth_step(70.0, 130.0, d)) * (-d / 40.0).exp() }

    fn emit(&mut self, p: Vec2, r: f32, intensity: f32, color: Vec3, seed: f32) {
        if intensity <= 0.004 || r <= 0.001 || self.lights.len() >= MAX_LIGHTS { return; }
        if !(p.x > -r && p.x < self.aspect + r && p.y > -r && p.y < 1.0 + r) { return; }
        if seed < 10.0 {
            if self.keep_clock_corner_clear && p.x > self.aspect - 0.62 && p.y < 0.33 { return; }
            let m = self.mirror_box;
            if (p.x - m[0]).abs() < m[2] - r - 0.02 && (p.y - m[1]).abs() < m[3] - r - 0.02 { return; }
        }
        self.lights.push(GpuBokeh { a: [p.x, p.y, r, intensity], b: [color.x, color.y, color.z, seed] });
    }

    fn hidden(p: Vec2, d: f32, list: &[Body]) -> bool {
        list.iter().any(|b| b.d < d - 1.0 && p.x > b.x0 && p.x < b.x1 && p.y > b.y0 && p.y < b.y1)
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_ahead(&mut self, x: f32, h: f32, d: f32, r: f32, intensity: f32, color: Vec3, seed: f32) {
        if d <= 1.5 || intensity <= 0.004 { return; }
        let p = self.project(x, h, d);
        if Self::hidden(p, d, &self.bodies) { return; }
        self.emit(p, r, intensity, color, seed);
        let n = if d < 25.0 { 4 } else if d < 60.0 { 2 } else { 1 };
        for k in 1..=n {
            let t = k as f32 / n as f32;
            let q = self.project(x, -h * (0.25 + 2.2 * t), d);
            if Self::hidden(q, d, &self.bodies) { continue; }
            self.emit(q, r * (0.55 - 0.15 * t), intensity * 0.09 * (1.15 - t) * if n == 1 { 1.5 } else { 1.0 },
                      color, seed + 0.1 * k as f32);
        }
    }

    fn emit_behind(&mut self, x: f32, h: f32, d: f32, intensity: f32, color: Vec3, seed: f32) {
        if d <= 1.5 { return; }
        let (mc, mh) = mirror(self.aspect);
        let p = self.project_mirror(x, h, d);
        if !((p.x - mc.x).abs() < mh.x + 0.01 && (p.y - mc.y).abs() < mh.y + 0.01) { return; }
        if Self::hidden(p, d, &self.mirror_bodies) { return; }
        let r = 0.0065 * (1.0 - 0.5 / d.max(1.0));
        let fade = 1.0 - smooth_step(60.0, 95.0, d);
        self.emit(p, r, intensity * fade, color, seed + 20.0);
        let q = self.project_mirror(x, -h * 0.9, d);
        self.emit(q, r * 0.6, intensity * fade * 0.12, color, seed + 20.4);
    }

    /// A car's dark silhouette through a projection of (offset across the car, height).
    fn car_body(proj: impl Fn(f32, f32) -> Vec2) -> ([f32; 4], [GpuShape; 2]) {
        let (bw, bh, waist) = (0.92, 1.45, 0.9);
        let dark = v3(0.010, 0.009, 0.010);
        let tl = proj(-bw, bh);
        let br = proj(bw, 0.0);
        let mid = proj(0.0, waist).y;
        let ct = proj(-bw * 0.78, bh);
        let cb = proj(bw * 0.78, waist);
        ([tl.x, tl.y, br.x, br.y], [
            GpuShape::simple(&[v2(tl.x, mid), v2(br.x, mid), br, v2(tl.x, br.y)], dark, 1.0, 5.0),
            GpuShape::simple(&[ct, v2(cb.x, ct.y), v2(cb.x, mid), v2(ct.x, mid)], dark, 1.0, 5.0),
        ])
    }

    fn emit_all(&mut self) {
        let (mc, mh) = mirror(self.aspect);
        self.mirror_box = [mc.x, mc.y, mh.x, mh.y];
        self.lights.clear();
        self.shapes.clear();
        self.bodies.clear();
        self.mirror_bodies.clear();
        self.ahead.clear();

        for li in 0..self.lanes.len() {
            let lx = self.lanes[li].x;
            for ci in 0..self.lanes[li].cars.len() {
                let c = self.lanes[li].cars[ci];
                if c.is_us { continue; }
                let d = c.z - self.eye_z;
                if d > 2.5 && d < 150.0 { self.ahead.push((lx, c, d)); }
                let db = self.eye_z - (c.z + c.length);
                if db > 1.5 && db < 45.0 {
                    let (rect, parts) = Self::car_body(|x, h| self.project_mirror(lx + x, h, db));
                    self.mirror_bodies.push(Body { x0: rect[0], x1: rect[2], y0: rect[1], y1: rect[3], d: db });
                    for mut sh in parts { sh.d[3] = 2.0; self.shapes.push(sh); }
                }
            }
        }
        self.ahead.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap());
        for i in 0..self.ahead.len() {
            let (lx, _, d) = self.ahead[i];
            if d >= 90.0 { continue; }
            let (rect, parts) = Self::car_body(|x, h| self.project(lx + x, h, d));
            self.bodies.push(Body { x0: rect[0], x1: rect[2], y0: rect[1], y1: rect[3], d });
            self.shapes.extend_from_slice(&parts);
        }
        self.opaque_count = self.shapes.len();

        for i in 0..self.ahead.len() {
            let (lx, c, d) = self.ahead[i];
            if d >= 30.0 { continue; }
            let g = c.brake * c.power * 0.05 / (1.0 + d * 0.08);
            if g <= 0.002 { continue; }
            let p0 = self.project(lx - 1.3, 0.0, d);
            let p1 = self.project(lx + 1.3, 0.0, d);
            let p2 = self.project(lx + 1.6, 0.0, (d - 4.0).max(1.6));
            let p3 = self.project(lx - 1.6, 0.0, (d - 4.0).max(1.6));
            self.shapes.push(GpuShape::simple(&[p0, p1, p2, p3], TAIL_RED, g, 4.0));
        }
        let pool = [self.project(-1.6, 0.0, 9.0), self.project(1.6, 0.0, 9.0), self.project(2.2, 0.0, 2.4), self.project(-2.2, 0.0, 2.4)];
        self.shapes.push(GpuShape::simple(&pool, v3(0.95, 0.93, 0.88), 0.05, 4.0));

        for i in (0..self.ahead.len()).rev() {
            let (lx, c, d) = self.ahead[i];
            let near = d < 10.0;
            let r = self.coc(d) * if near { 1.1 } else { 1.0 };
            let inten = c.power * (0.9 + 1.5 * c.brake) / (1.0 + d * 0.04) * Self::far(d) * if near { 1.3 } else { 1.0 };
            for s in [-1.0f32, 1.0] {
                self.emit_ahead(lx + s * c.span, c.height, d, r, inten, TAIL_RED, c.seed + s * 0.1);
            }
            if c.brake > 0.05 {
                self.emit_ahead(lx, c.height + 0.5, d, r * 0.5, inten * 0.4 * c.brake, TAIL_RED, c.seed + 0.3);
            }
            if c.rear_fog { self.emit_ahead(lx - c.span * 0.6, 0.45, d, r * 0.8, inten * 0.7, TAIL_RED, c.seed + 0.6); }
            if c.signal != 0.0 && fmod(self.time * 1.4 + c.seed, 1.0) < 0.5 {
                self.emit_ahead(lx + c.signal * (c.span + 0.08), c.height + 0.02, d, r * 0.8, inten.max(0.5) * 1.1, AMBER, c.seed + 0.7);
            }
        }

        for i in 0..self.oncoming.len() {
            let o = &self.oncoming[i];
            let d = o.z - self.eye_z;
            let (ox, power, head, seed) = (o.x, o.power, o.head, o.seed);
            if d > 2.0 {
                let inten = power * 2.2 / (1.0 + d * 0.05) * Self::far(d);
                let r = self.coc(d) * 0.9;
                for s in [-1.0f32, 1.0] { self.emit_ahead(ox + s * 0.75, 0.65, d, r, inten, head, seed + s * 0.1); }
            } else if d < -2.0 {
                for s in [-1.0f32, 1.0] { self.emit_behind(ox + s * 0.75, 0.8, -d - 4.5, power * 0.9, TAIL_RED, seed + s * 0.1); }
            }
        }

        for i in 0..self.lamps.len() {
            let l = &self.lamps[i];
            let d = l.z - self.eye_z;
            let (lx, lh, color, power, seed) = (l.x, l.h, l.color, l.power, l.seed);
            if d > 2.0 {
                let r = self.coc(d) * (0.9 + 0.2 * seed);
                self.emit_ahead(lx, lh, d, r, power * 2.4 / (1.0 + d * 0.09) * Self::far(d), color, seed);
            } else if d < -2.0 {
                self.emit_behind(lx, lh, -d, power * 2.0 / (1.0 + -d * 0.09), color, seed);
            }
        }
        let phase = fmod(self.time + self.signal_offset, 30.0);
        let sc = if phase < 14.0 { v3(0.1, 1.0, 0.55) } else if phase < 17.0 { v3(1.0, 0.62, 0.04) } else { v3(1.0, 0.05, 0.03) };
        let sd = self.signal_z - self.eye_z;
        for s in [-1.0f32, 1.0] {
            let r = self.coc(sd) * 0.85;
            self.emit_ahead(s * 7.5, 5.0, sd, r, 0.9 * (1.0 - smooth_step(100.0, 150.0, sd)), sc, 0.77 + s * 0.1);
        }
        for i in 0..self.glows.len() {
            let g = &self.glows[i];
            let (p, r, pw, c, s) = (v2(g.x, g.y), self.base_radius * (0.5 + 0.3 * g.seed), g.power, g.color, g.seed);
            self.emit(p, r, pw, c, s);
        }

        for li in 0..self.lanes.len() {
            let lx = self.lanes[li].x;
            for ci in 0..self.lanes[li].cars.len() {
                let c = self.lanes[li].cars[ci];
                if c.is_us { continue; }
                let d = self.eye_z - (c.z + c.length);
                if !(d > 1.5 && d < 95.0) { continue; }
                let inten = c.power * 2.4 / (1.0 + d * 0.05);
                for s in [-1.0f32, 1.0] { self.emit_behind(lx + s * (c.span + 0.05), 0.68, d, inten, c.head, c.seed + s * 0.1); }
            }
        }
    }
}

impl SceneWorld for Traffic {
    fn scene_params(&self) -> [f32; 4] { [self.vanish, self.horizon, self.warmth, fmod(self.eye_z, 900.0)] }
    fn set_keep_clock_corner_clear(&mut self, on: bool) { self.keep_clock_corner_clear = on; }

    fn update(&mut self, dt: f32, aspect: f32) {
        if (aspect - self.aspect).abs() > 0.01 {
            self.aspect = aspect;
            self.build();
        }
        let dt = dt.min(0.1);
        self.time += dt;
        self.update_lanes(dt);
        self.update_scenery(dt);
        self.emit_all();
    }

    fn lights(&self) -> &[GpuBokeh] { &self.lights }
    fn shapes(&self) -> &[GpuShape] { &self.shapes }
    fn opaque_shape_count(&self) -> usize { self.opaque_count }
}
