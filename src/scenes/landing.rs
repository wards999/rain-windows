//! "Landing" – night at the end of a runway; a lit jet passes overhead and lands (port of LandingWorld.swift).

use super::{Emitter, SceneWorld};
use crate::util::*;
use std::f32::consts::PI;

struct Lamp { p: Vec3, intensity: f32, color: Vec3, size: f32, reflect: f32, seed: f32 }
struct Blink { p: Vec3, age: f32, duration: f32, seed: f32 }

const WHITE: Vec3 = Vec3::new(1.0, 0.95, 0.85);
const GREEN: Vec3 = Vec3::new(0.2, 1.0, 0.45);
const RED: Vec3 = Vec3::new(1.0, 0.07, 0.04);
const STROBE: Vec3 = Vec3::new(0.9, 0.95, 1.0);
const R0: f32 = 0.05;
const APPROACH_SPEED: f32 = 66.0;
const TAXI_SPEED: f32 = 12.0;
const BRAKING: f32 = 3.5;
const SPAWN_Z: f32 = -60.0;
const LIFETIME: f32 = 15.0;

pub struct Landing {
    rng: Rng,
    em: Emitter,
    lamps: Vec<Lamp>,
    blink_spots: Vec<Vec3>,
    blinks: Vec<Blink>,
    next_blink: f32,
    aspect: f32,
    time: f32,
    reflect_scale: f32,
    cam_x: f32,
    yaw: f32,
    cam_h: f32,
    horizon: f32,
    focal: f32,
    zt: f32,
    touchdown: f32,
    runway_width: f32,
    sky_seed: f32,
    plane_z: Option<f32>,
    plane_speed: f32,
    plane_age: f32,
    plane_seed: f32,
    next_plane: f32,
}

impl Landing {
    pub fn new(seed: u64) -> Self {
        Landing {
            rng: Rng::new(seed), em: Emitter::new(), lamps: vec![], blink_spots: vec![], blinks: vec![], next_blink: 0.0,
            aspect: 0.0, time: 0.0, reflect_scale: 1.0, cam_x: 10.0, yaw: 0.0, cam_h: 6.0, horizon: 0.55, focal: 1.2,
            zt: 60.0, touchdown: 310.0, runway_width: 45.0, sky_seed: 0.0, plane_z: None, plane_speed: 0.0,
            plane_age: 0.0, plane_seed: 0.0, next_plane: 0.0,
        }
    }

    fn project(&self, p: Vec3) -> Option<Vec3> {
        let x = p.x - self.cam_x;
        let z = p.z;
        let (s, c) = self.yaw.sin_cos();
        let xr = x * c - z * s;
        let zr = x * s + z * c;
        if zr <= 0.4 { return None; }
        Some(v3(self.aspect * 0.5 + xr / zr * self.focal, self.horizon + (self.cam_h - p.y) / zr * self.focal, zr))
    }

    fn coc(zr: f32) -> f32 { R0 * (1.0 - 0.5 / zr.max(1.0)) }

    fn lamp(&mut self, x: f32, y: f32, z: f32, i: f32, col: Vec3, size: f32, reflect: f32) {
        let seed = self.rng.unit();
        self.lamps.push(Lamp { p: v3(x, y, z), intensity: i, color: col, size, reflect, seed });
    }

    fn build(&mut self) {
        self.lamps.clear(); self.blink_spots.clear(); self.blinks.clear();
        let r = &mut self.rng;
        let side = if r.chance(0.5) { 1.0 } else { -1.0 };
        self.cam_x = side * r.range(0.5, 3.0);
        self.yaw = (r.unit() * 2.0 - 1.0) * 1.6 * PI / 180.0;
        self.cam_h = r.range(4.0, 9.0);
        self.horizon = r.range(0.50, 0.60);
        self.focal = r.range(1.0, 1.35);
        self.zt = r.range(35.0, 95.0);
        self.touchdown = self.zt + r.range(220.0, 290.0);
        self.runway_width = [30.0, 45.0, 45.0, 60.0][((r.unit() * 4.0) as usize) % 4];
        self.sky_seed = r.range(0.0, 100.0);
        let rw = self.runway_width;
        let zt = self.zt;

        let bar = self.rng.range(8.0, 14.0) as i32;
        for k in 0..bar {
            self.lamp(-rw / 2.0 + 1.0 + k as f32 * (rw - 2.0) / (bar - 1) as f32, 0.3, zt, 0.8, GREEN, 0.95, 0.22);
        }
        if self.rng.chance(0.7) {
            for k in [-1.0f32, 1.0] {
                let n = self.rng.range(3.0, 6.0) as i32;
                for m in 0..n { self.lamp(k * (rw / 2.0 + 3.0 + m as f32 * 3.0), 0.3, zt, 0.7, GREEN, 0.9, 0.22); }
            }
        }
        let spacing = self.rng.range(50.0, 75.0);
        let reach = self.rng.range(350.0, 600.0);
        let mut ze = zt + spacing;
        while ze < zt + reach {
            for x in [-rw / 2.0, rw / 2.0] {
                self.lamp(x, 0.4, ze, 0.35 * (-ze / 450.0).exp(), WHITE, 1.0, 0.12);
                self.blink_spots.push(v3(x, 0.6, ze));
            }
            ze += spacing;
        }
        let papi_side = if self.rng.chance(0.5) { 1.0 } else { -1.0 };
        let td = self.touchdown;
        for (k, col) in [WHITE, WHITE, RED, RED].iter().enumerate() {
            self.lamp(papi_side * (rw / 2.0 + 15.0 + k as f32 * 9.0), 0.8, td, 0.5, *col, 0.9, 0.22);
        }
        let taxi_side = if self.rng.chance(0.5) { 1.0 } else { -1.0 };
        let taxi_x = taxi_side * self.rng.range(100.0, 220.0);
        let taxi_step = self.rng.range(50.0, 90.0);
        let mut z = self.rng.range(0.0, 60.0);
        let end = self.rng.range(450.0, 900.0);
        while z < end {
            self.lamp(taxi_x, 0.3, z, 0.25, RED, 0.85, 0.12);
            self.blink_spots.push(v3(taxi_x, 0.5, z));
            z += taxi_step;
        }
        if self.rng.chance(0.6) {
            let ax = -taxi_side * self.rng.range(260.0, 600.0);
            let az = self.rng.range(250.0, 900.0);
            let n = self.rng.range(4.0, 10.0) as i32;
            for _ in 0..n {
                let (x, y, z, i) = (ax + self.rng.range(-120.0, 120.0), self.rng.range(8.0, 22.0),
                                    az + self.rng.range(-80.0, 80.0), self.rng.range(0.25, 0.5));
                self.lamp(x, y, z, i, v3(1.0, 0.62, 0.28), 1.0, 0.18);
            }
        }
        let n = self.rng.range(10.0, 30.0) as i32;
        for _ in 0..n {
            let sx = if self.rng.chance(0.5) { 1.0 } else { -1.0 };
            let (x, y, z, i) = (sx * self.rng.range(600.0, 3000.0), self.rng.range(2.0, 20.0),
                                self.rng.range(3000.0, 6000.0), self.rng.range(0.08, 0.25));
            let c = if self.rng.chance(0.5) { v3(1.0, 0.7, 0.35) } else { v3(0.9, 0.9, 1.0) };
            self.lamp(x, y, z, i, c, 0.9, 0.05);
        }

        self.plane_z = None;
        self.next_plane = self.rng.range(2.0, 3.0);
        self.next_blink = self.rng.range(0.2, 0.8);
    }

    #[allow(clippy::too_many_arguments)]
    fn light(&mut self, p: Vec3, intensity: f32, color: Vec3, size: f32, reflect: f32, seed: f32) {
        if intensity <= 0.001 { return; }
        let Some(q) = self.project(p) else { return };
        let fade = 1.0 / (1.0 + q.z * 0.0015);
        self.em.light(q.x, q.y, Self::coc(q.z) * size, intensity * fade, color, seed);
        if reflect * self.reflect_scale > 0.002 {
            if let Some(r) = self.project(v3(p.x, -p.y - 1.5, p.z)) {
                self.em.light(r.x, r.y, Self::coc(r.z) * size * 0.9, intensity * fade * reflect * self.reflect_scale, color, seed + 0.5);
            }
        }
    }

    fn gear_height(&self, z: f32) -> f32 {
        let d = self.touchdown - z;
        let t = (3.0 * PI / 180.0).tan();
        if d <= 0.0 { return 0.0; }
        t * if d > 60.0 { d - 30.0 } else { d * d / 120.0 }
    }

    fn skin(&mut self, pts: &[Vec3; 4], color: Vec3, intensity: f32) {
        let mut q = [Vec2::ZERO; 4];
        let mut zr = 0.0;
        for (k, p) in pts.iter().enumerate() {
            let Some(r) = self.project(*p) else { return };
            q[k] = v2(r.x, r.y);
            zr += r.z;
        }
        let i = intensity / (1.0 + zr / 4.0 * 0.004);
        self.em.shape(GpuShape::simple(&q, color, i, 0.0));
    }

    fn edge(&mut self, a: Vec3, b: Vec3, width: f32, color: Vec3, intensity: f32) {
        let (Some(p), Some(q)) = (self.project(a), self.project(b)) else { return };
        let w = width / ((p.z + q.z) * 0.5) * self.focal;
        let i = intensity / (1.0 + (p.z + q.z) * 0.002);
        self.em.shape(GpuShape::tube(v2(p.x, p.y), v2(q.x, q.y), w.max(0.0015), color, i, false));
    }

    fn airframe(&mut self, z: f32, c: f32, out: f32) {
        let hull = v3(0.55, 0.62, 0.75);
        let i = out;
        self.skin(&[v3(-2.0, c - 1.8, z - 16.0), v3(2.0, c - 1.8, z - 16.0), v3(2.0, c - 1.8, z + 18.0), v3(-2.0, c - 1.8, z + 18.0)], hull, 0.08 * i);
        self.skin(&[v3(-1.2, c - 1.0, z - 22.0), v3(1.2, c - 1.0, z - 22.0), v3(2.0, c - 1.8, z - 16.0), v3(-2.0, c - 1.8, z - 16.0)], hull, 0.06 * i);
        self.skin(&[v3(-2.1, c - 2.1, z - 8.0), v3(2.1, c - 2.1, z - 8.0), v3(2.1, c + 2.1, z - 8.0), v3(-2.1, c + 2.1, z - 8.0)], hull, 0.05 * i);
        for k in [-1.0f32, 1.0] {
            self.skin(&[v3(k * 2.0, c - 1.2, z + 4.0), v3(k * 17.0, c + 0.4, z - 9.0), v3(k * 17.0, c + 0.4, z - 11.5), v3(k * 2.0, c - 1.2, z - 4.0)], hull, 0.07 * i);
            self.edge(v3(k * 2.2, c - 1.1, z + 4.0), v3(k * 16.5, c + 0.4, z - 9.0), 0.35, v3(0.85, 0.88, 0.95), 0.16 * i);
            self.skin(&[v3(k * 1.5, c + 0.4, z - 15.0), v3(k * 7.0, c + 1.0, z - 19.5), v3(k * 7.0, c + 1.0, z - 21.0), v3(k * 1.2, c + 0.4, z - 20.0)], hull, 0.05 * i);
            self.skin(&[v3(k * 6.0 - 1.3, c - 3.8, z + 1.0), v3(k * 6.0 + 1.3, c - 3.8, z + 1.0), v3(k * 6.0 + 1.3, c - 1.4, z + 1.0), v3(k * 6.0 - 1.3, c - 1.4, z + 1.0)], hull, 0.06 * i);
        }
        let logo = v3(1.0, 0.93, 0.82);
        self.skin(&[v3(0.3, c + 1.8, z - 13.0), v3(0.3, c + 10.0, z - 18.5), v3(0.3, c + 10.0, z - 21.0), v3(0.3, c + 1.8, z - 20.0)], logo, 0.22 * i);
        self.edge(v3(0.0, c + 2.0, z - 17.0), v3(0.0, c + 9.8, z - 20.0), 0.9, logo, 0.25 * i);
        for k in 0..14 {
            let wz = z - 12.0 + k as f32 * 2.0;
            let wx = if self.cam_x > 0.0 { 2.05 } else { -2.05 };
            self.edge(v3(wx, c + 0.5, wz), v3(wx, c + 0.5, wz + 0.6), 0.35, v3(1.0, 0.8, 0.55), 0.18 * i);
        }
    }

    fn aircraft(&mut self, z: f32) {
        let gh = self.gear_height(z);
        let h = gh + 3.0;
        let out = ((LIFETIME - self.plane_age) / 3.0).clamp(0.0, 1.0);
        let span = 34.0;
        let seed = self.plane_seed;
        let airborne = (gh / 8.0).min(1.0);
        self.airframe(z, h + 1.0, out);
        self.reflect_scale = 0.35 * (-gh / 2.5).exp();

        for x in [-4.0f32, 4.0] {
            self.light(v3(x, h - 1.5, z + 2.0), (0.25 + 2.75 * airborne) * out, v3(1.0, 0.97, 0.92), 1.1, 0.25, seed);
        }
        let pool = v3(0.0, 0.2, z + 90.0);
        self.light(pool, (0.25 + 0.35 * airborne) * out, v3(1.0, 0.95, 0.85), 1.6, 0.5, seed + 0.05);
        if let Some(q) = self.project(pool) {
            let (rx, ry) = (0.1, 0.05);
            let glare = (0.15 + 0.3 * airborne) * out / (1.0 + q.z * 0.0008);
            self.em.shape(GpuShape::simple(&[v2(q.x - rx, q.y - ry), v2(q.x + rx, q.y - ry), v2(q.x + rx, q.y + ry), v2(q.x - rx, q.y + ry)],
                                           v3(0.9, 0.92, 0.95), glare, 4.0));
        }
        self.light(v3(0.0, h + 2.0, z - 18.0), 0.9 * out, v3(1.0, 1.0, 1.0), 0.7, 0.15, seed + 0.1);
        self.light(v3(-span / 2.0, h + 1.0, z), 0.8 * out, RED, 0.7, 0.15, seed + 0.2);
        self.light(v3(span / 2.0, h + 1.0, z), 0.8 * out, v3(0.1, 1.0, 0.4), 0.7, 0.15, seed + 0.3);
        if fmod(self.time + seed, 1.0) < 0.15 {
            self.light(v3(0.0, h + 4.0, z - 2.0), 0.9 * out, RED, 0.6, 0.1, seed + 0.4);
            self.light(v3(0.0, h - 2.0, z + 4.0), 0.7 * out, RED, 0.6, 0.1, seed + 0.45);
        }
        let st = fmod(self.time + seed * 3.0, 1.2);
        if st < 0.05 || (st > 0.12 && st < 0.17) {
            self.light(v3(span / 2.0 + 1.0, h + 1.0, z), 2.0 * out, v3(1.0, 1.0, 1.0), 0.8, 0.2, seed + 0.5);
            self.light(v3(-span / 2.0 - 1.0, h + 1.0, z), 2.0 * out, v3(1.0, 1.0, 1.0), 0.8, 0.2, seed + 0.6);
        }
        self.reflect_scale = 1.0;
    }
}

impl SceneWorld for Landing {
    fn scene_params(&self) -> [f32; 4] { [self.horizon, self.sky_seed, 0.0, 0.0] }
    fn set_keep_clock_corner_clear(&mut self, on: bool) { self.em.keep_clock_corner_clear = on; }

    fn update(&mut self, dt: f32, aspect: f32) {
        if (aspect - self.aspect).abs() > 0.01 {
            self.aspect = aspect;
            self.em.aspect = aspect;
            self.build();
        }
        self.time += dt;

        self.next_plane -= dt;
        if self.next_plane <= 0.0 {
            self.plane_z = Some(SPAWN_Z);
            self.plane_speed = APPROACH_SPEED;
            self.plane_age = 0.0;
            self.plane_seed = self.rng.unit();
            self.next_plane = self.rng.range(16.0, 20.0);
        }
        if let Some(z) = self.plane_z {
            if z > self.touchdown { self.plane_speed = (self.plane_speed - BRAKING * dt).max(TAXI_SPEED); }
            self.plane_z = Some(z + self.plane_speed * dt);
            self.plane_age += dt;
            if self.plane_age > LIFETIME { self.plane_z = None; }
        }

        self.next_blink -= dt;
        if self.next_blink <= 0.0 && !self.blink_spots.is_empty() {
            let p = self.blink_spots[self.rng.index(self.blink_spots.len())];
            let duration = self.rng.range(0.08, 0.2);
            let seed = self.rng.unit();
            self.blinks.push(Blink { p, age: 0.0, duration, seed });
            self.next_blink = self.rng.range(0.25, 1.1);
        }
        for b in self.blinks.iter_mut() { b.age += dt; }
        self.blinks.retain(|b| b.age <= b.duration);

        self.em.begin();
        for i in 0..self.lamps.len() {
            let l = &self.lamps[i];
            let (p, inten, col, size, refl, seed) = (l.p, l.intensity, l.color, l.size, l.reflect, l.seed);
            self.light(p, inten, col, size, refl, seed);
        }
        for i in 0..self.blinks.len() {
            let b = &self.blinks[i];
            let k = 1.0 - b.age / b.duration;
            let (p, seed) = (b.p, b.seed);
            self.light(p, 1.6 * k, STROBE, 1.05, 0.2, seed);
        }
        if let Some(z) = self.plane_z { self.aircraft(z); }
    }

    fn lights(&self) -> &[GpuBokeh] { &self.em.lights }
    fn shapes(&self) -> &[GpuShape] { &self.em.shapes }
}
