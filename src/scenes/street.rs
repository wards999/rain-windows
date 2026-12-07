//! "Street" – procedural light sources of a night street, seen out of focus (port of BokehField.swift).

use super::{Emitter, SceneWorld};
use crate::util::*;

#[derive(Clone, Copy, PartialEq)]
enum Kind { Window, Neon, Screen }

struct Lamp { lane: f32, height: f32, depth: f32, color: Vec3, power: f32, size: f32, seed: f32, faulty: bool }

struct Car {
    lane: f32, depth: f32, speed: f32, cruise: f32, oncoming: bool, color: Vec3,
    power: f32, size: f32, seed: f32, brake: f32, age: f32,
}

struct Glow { x: f32, y: f32, color: Vec3, power: f32, size: f32, seed: f32, level: f32, target: f32, timer: f32, kind: Kind }

const SODIUM: Vec3 = Vec3::new(1.0, 0.50, 0.15);
const LED_WHITE: Vec3 = Vec3::new(0.82, 0.90, 1.0);
const HEAD_WARM: Vec3 = Vec3::new(1.0, 0.90, 0.74);
const HEAD_LED: Vec3 = Vec3::new(0.86, 0.93, 1.0);
const TAIL_RED: Vec3 = Vec3::new(1.0, 0.035, 0.02);
const WINDOW_COLORS: [Vec3; 4] = [
    Vec3::new(1.0, 0.72, 0.42), Vec3::new(1.0, 0.84, 0.60), Vec3::new(0.95, 0.62, 0.30), Vec3::new(0.78, 0.86, 1.0),
];
const NEON_COLORS: [Vec3; 4] = [
    Vec3::new(1.0, 0.12, 0.55), Vec3::new(0.10, 0.80, 1.0), Vec3::new(0.30, 0.35, 1.0), Vec3::new(1.0, 0.25, 0.10),
];

pub struct Street {
    rng: Rng,
    em: Emitter,
    style: usize, // 0 sodium, 1 modern, 2 neon district, 3 mixed
    cam_height: f32,
    focal: f32,
    horizon: f32,
    vanish_frac: f32,
    base_radius: f32,
    signal_depth: f32,
    signal_lane: f32,
    has_signal: bool,
    signal_offset: f32,
    car_interval: (f32, f32),
    warmth: f32,
    skyline_seed: f32,
    lamps: Vec<Lamp>,
    cars: Vec<Car>,
    glows: Vec<Glow>,
    aspect: f32,
    time: f32,
    next_car: f32,
}

impl Street {
    pub fn new(seed: u64) -> Self {
        Street {
            rng: Rng::new(seed), em: Emitter::new(), style: 3, cam_height: 1.45, focal: 0.8, horizon: 0.5,
            vanish_frac: 0.5, base_radius: 0.058, signal_depth: 30.0, signal_lane: 5.2, has_signal: true,
            signal_offset: 0.0, car_interval: (1.0, 4.5), warmth: 1.0, skyline_seed: 0.0, lamps: vec![],
            cars: vec![], glows: vec![], aspect: 0.0, time: 0.0, next_car: 0.5,
        }
    }

    fn project(&self, lane: f32, height: f32, depth: f32) -> Vec2 {
        v2(self.aspect * self.vanish_frac + lane / depth * self.focal,
           self.horizon + (self.cam_height - height) / depth * self.focal)
    }
    fn blur_radius(&self, depth: f32) -> f32 { self.base_radius * (1.0 - 0.5 / depth.max(1.0)) }
    fn fade_far(depth: f32) -> f32 { 1.0 - smooth_step(95.0, 135.0, depth) }

    fn build(&mut self) {
        self.lamps.clear();
        self.glows.clear();
        self.cars.clear();
        let r = &mut self.rng;
        self.style = ((r.unit() * 4.0) as usize) % 4;
        self.horizon = r.range(0.40, 0.60);
        self.vanish_frac = r.range(0.28, 0.72);
        self.cam_height = r.range(1.1, 2.4);
        self.focal = r.range(0.65, 1.0);
        self.base_radius = r.range(0.042, 0.078);
        self.has_signal = r.chance(0.75);
        self.signal_depth = r.range(18.0, 45.0);
        self.signal_lane = (if r.chance(0.5) { 1.0 } else { -1.0 }) * r.range(4.5, 6.5);
        self.signal_offset = r.range(0.0, 34.0);
        let busy = r.range(0.6, 4.0);
        self.car_interval = (busy * 0.6, busy * 2.2);
        self.skyline_seed = r.range(0.0, 100.0);

        let sodium_share = match self.style {
            0 => { self.warmth = 1.0; 0.95 }
            1 => { self.warmth = 0.25; 0.05 }
            2 => { self.warmth = 0.55; 0.4 }
            _ => { self.warmth = 0.7; 0.6 }
        };

        for side in [-1.0f32, 1.0] {
            let sodium_street = self.rng.chance(sodium_share);
            let spacing = self.rng.range(11.0, 22.0);
            let mut depth = self.rng.range(5.0, 10.0);
            while depth < 130.0 {
                let base = if sodium_street { SODIUM } else { LED_WHITE };
                let r = &mut self.rng;
                let lane = side * r.range(6.5, 8.0);
                let height = r.range(5.5, 7.0);
                let color = base * r.range(0.9, 1.05);
                let power = r.range(0.85, 1.2);
                let size = r.range(0.9, 1.1);
                let seed = r.unit();
                let faulty = r.chance(0.07);
                self.lamps.push(Lamp { lane, height, depth, color, power, size, seed, faulty });
                depth += spacing * self.rng.range(0.85, 1.15);
            }
        }

        let neon = self.style == 2;
        let window_count = if neon { self.rng.range(18.0, 30.0) as usize } else { self.rng.range(6.0, 24.0) as usize };
        let neon_count = if neon { self.rng.range(5.0, 9.0) as usize } else { self.rng.range(0.0, 4.0) as usize };
        let screen_count = self.rng.range(0.0, 3.99) as usize;
        let aspect = self.aspect;

        for _ in 0..window_count {
            let r = &mut self.rng;
            let x = r.range(0.0, aspect);
            let side = (x / aspect - 0.5).abs() * 2.0;
            let y = self.horizon - if side > 0.3 { r.range(0.04, 0.36) } else { r.range(0.02, 0.12) };
            let on = r.chance(0.7);
            let color = WINDOW_COLORS[r.index(4)];
            let power = r.range(0.12, 0.35);
            let size = r.range(0.55, 0.9);
            let seed = r.unit();
            let lv = if on { 1.0 } else { 0.0 };
            let timer = r.range(10.0, 150.0);
            self.glows.push(Glow { x, y, color, power, size, seed, level: lv, target: lv, timer, kind: Kind::Window });
        }
        for _ in 0..neon_count {
            let r = &mut self.rng;
            let right = r.chance(0.5);
            let x = aspect * if right { r.range(0.62, 0.98) } else { r.range(0.02, 0.38) };
            let y = self.horizon + r.range(-0.2, -0.02);
            let color = NEON_COLORS[r.index(4)];
            let power = r.range(0.45, 0.8);
            let size = r.range(0.75, 1.0);
            let seed = r.unit();
            self.glows.push(Glow { x, y, color, power, size, seed, level: 1.0, target: 1.0, timer: 0.0, kind: Kind::Neon });
        }
        for _ in 0..screen_count {
            let r = &mut self.rng;
            let x = r.range(0.0, aspect);
            let y = self.horizon + r.range(-0.3, -0.08);
            let power = r.range(0.15, 0.25);
            let size = r.range(0.6, 0.8);
            let seed = r.unit();
            self.glows.push(Glow { x, y, color: v3(0.55, 0.68, 1.0), power, size, seed, level: 1.0, target: 1.0,
                                   timer: 0.0, kind: Kind::Screen });
        }

        let n = self.rng.range(2.0, 7.0) as usize;
        for _ in 0..n { self.spawn_car(true); }
    }

    fn signal_phase(&self) -> f32 { fmod(self.time + self.signal_offset, 34.0) }
    fn signal_stop(&self) -> bool { self.has_signal && self.signal_phase() >= 15.0 }
    fn signal_color(&self) -> Vec3 {
        let p = self.signal_phase();
        if p < 15.0 { v3(0.10, 1.0, 0.55) } else if p < 18.0 { v3(1.0, 0.62, 0.04) } else { v3(1.0, 0.05, 0.03) }
    }

    fn spawn_car(&mut self, random_depth: bool) {
        let r = &mut self.rng;
        let oncoming = r.chance(0.55);
        let cruise = r.range(8.0, 15.0);
        let depth = if random_depth { r.range(10.0, 100.0) } else if oncoming { 135.0 } else { 2.2 };
        let lane = if oncoming { -r.range(1.4, 2.4) } else { r.range(1.4, 2.4) };
        let color = if r.chance(0.5) { HEAD_WARM } else { HEAD_LED };
        let power = r.range(0.8, 1.2);
        let size = r.range(0.93, 1.07);
        let seed = r.unit();
        self.cars.push(Car { lane, depth, speed: cruise, cruise, oncoming, color, power, size, seed, brake: 0.0,
                             age: if random_depth { 10.0 } else { 0.0 } });
        if self.cars.len() > 14 { self.cars.remove(0); }
    }

    fn update_cars(&mut self, dt: f32) {
        self.next_car -= dt;
        if self.next_car <= 0.0 {
            self.spawn_car(false);
            self.next_car = self.rng.range(self.car_interval.0, self.car_interval.1);
        }
        let stop = self.signal_stop();
        let sd = self.signal_depth;
        for c in self.cars.iter_mut() {
            c.age += dt;
            if c.oncoming {
                c.depth -= c.speed * dt;
            } else {
                let stopping = stop && c.depth > sd - 14.0 && c.depth < sd - 2.0;
                let target = if stopping { 0.0 } else { c.cruise };
                c.speed += (target - c.speed) * (dt * if stopping { 0.9 } else { 0.5 }).min(1.0);
                c.brake += ((if stopping { 1.0 } else { 0.0 }) - c.brake) * (dt * 6.0).min(1.0);
                c.depth += c.speed * dt;
            }
        }
        self.cars.retain(|c| if c.oncoming { c.depth >= 1.6 } else { c.depth <= 140.0 });
    }

    fn update_glows(&mut self, dt: f32) {
        let time = self.time;
        for g in self.glows.iter_mut() {
            match g.kind {
                Kind::Window => {
                    g.timer -= dt;
                    if g.timer <= 0.0 {
                        g.target = if g.target > 0.5 { 0.0 } else { 1.0 };
                        g.timer = self.rng.range(20.0, 150.0);
                    }
                    g.level += (g.target - g.level) * (dt * 4.0).min(1.0);
                }
                Kind::Neon => {
                    if g.timer > 0.0 {
                        g.timer -= dt;
                        g.level = if self.rng.chance(0.5) { 1.0 } else { 0.08 };
                    } else {
                        g.level += (1.0 - g.level) * (dt * 10.0).min(1.0);
                        if self.rng.chance(dt * 0.04) { g.timer = self.rng.range(0.25, 1.2); }
                    }
                }
                Kind::Screen => {
                    g.level = 0.55 + 0.45 * (time * 2.3 + g.seed * 30.0).sin() * (time * 0.7 + g.seed * 11.0).sin();
                }
            }
        }
    }

    fn emit(&mut self, p: Vec2, radius: f32, intensity: f32, color: Vec3, seed: f32) {
        self.em.light(p.x, p.y, radius, intensity, color, seed);
    }

    fn emit_reflected(&mut self, lane: f32, height: f32, depth: f32, radius: f32, intensity: f32, color: Vec3, seed: f32) {
        self.emit(self.project(lane, height, depth), radius, intensity, color, seed);
        self.emit(self.project(lane, -height * 0.55, depth), radius * 0.95, intensity * 0.22, color, seed + 0.31);
        self.emit(self.project(lane, -height, depth), radius * 0.9, intensity * 0.14, color, seed + 0.57);
        self.emit(self.project(lane, -height * 1.6, depth), radius * 0.85, intensity * 0.07, color, seed + 0.83);
    }

    fn emit_all(&mut self) {
        self.em.begin();
        let time = self.time;
        for i in 0..self.lamps.len() {
            let l = &self.lamps[i];
            let mut level = 1.0;
            if l.faulty {
                let f = (time * 17.0 + l.seed * 40.0).sin() * (time * 5.3 + l.seed * 13.0).sin();
                level = if f > 0.55 { 0.12 } else { 1.0 };
            }
            let (lane, h, d, size, power, color, seed) = (l.lane, l.height, l.depth, l.size, l.power, l.color, l.seed);
            let r = self.blur_radius(d) * size;
            self.emit_reflected(lane, h, d, r, power * level * 2.6 / (1.0 + d * 0.11) * Self::fade_far(d), color, seed);
        }
        if self.has_signal {
            let (sl, sd) = (self.signal_lane, self.signal_depth);
            let r = self.blur_radius(sd) * 0.9;
            let c = self.signal_color();
            self.emit_reflected(sl, 4.2, sd, r, 0.95, c, 0.77);
        }
        for i in 0..self.cars.len() {
            let c = &self.cars[i];
            let near_fade = if c.oncoming { smooth_step(1.6, 4.5, c.depth) } else { 1.0 };
            let fade = Self::fade_far(c.depth) * (c.age * 1.2).min(1.0) * near_fade;
            let (clane, cd, oncoming, power, ccol, seed, brake) = (c.lane, c.depth, c.oncoming, c.power, c.color, c.seed, c.brake);
            let r = self.blur_radius(cd) * c.size;
            for side in [-1.0f32, 1.0] {
                let lane = clane + side * 0.78;
                if oncoming {
                    self.emit_reflected(lane, 0.68, cd, r, power * 3.2 / (1.0 + cd * 0.09) * fade, ccol, seed + side * 0.1);
                } else {
                    self.emit_reflected(lane, 0.8, cd, r * 0.9, power * (0.55 + 1.3 * brake) * 2.2 / (1.0 + cd * 0.09) * fade,
                                        TAIL_RED, seed + side * 0.1);
                }
            }
        }
        for i in 0..self.glows.len() {
            let g = &self.glows[i];
            let (p, r, inten, col, seed) = (v2(g.x, g.y), self.base_radius * g.size, g.power * g.level, g.color, g.seed);
            self.emit(p, r, inten, col, seed);
        }
    }
}

impl SceneWorld for Street {
    fn scene_params(&self) -> [f32; 4] { [self.vanish_frac, self.horizon, self.warmth, self.skyline_seed] }
    fn set_keep_clock_corner_clear(&mut self, on: bool) { self.em.keep_clock_corner_clear = on; }
    fn update(&mut self, dt: f32, aspect: f32) {
        if (aspect - self.aspect).abs() > 0.01 {
            self.aspect = aspect;
            self.em.aspect = aspect;
            self.build();
        }
        self.time += dt;
        self.update_cars(dt);
        self.update_glows(dt);
        self.emit_all();
    }
    fn lights(&self) -> &[GpuBokeh] { &self.em.lights }
    fn shapes(&self) -> &[GpuShape] { &self.em.shapes }
}
