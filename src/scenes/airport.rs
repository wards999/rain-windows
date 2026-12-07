//! "Airport" – a wet, floodlit apron seen from a terminal window (port of AirportWorld.swift).
//! Airframes are opaque shapes drawn far to near; light pools, reflections and glare are additive.

use super::{Emitter, SceneWorld};
use crate::util::*;
use std::f32::consts::PI;

#[derive(Clone, Copy)]
struct Lamp { p: Vec3, intensity: f32, color: Vec3, size: f32, reflect: f32, streak: bool, seed: f32 }

#[derive(Clone)]
struct Plane {
    base: Vec3, heading: f32, livery: Vec3, beacon: bool, next_toggle: f32, windows: Vec<f32>, seed: f32,
}

#[derive(Clone, Copy)]
struct Vehicle { p: Vec3, speed: f32, phase: f32, seed: f32 }

#[derive(Clone, Copy)]
struct Flight { landing: bool, dir: f32, x: f32, y: f32, speed: f32, age: f32, touchdown_x: f32, seed: f32 }

#[derive(Clone)]
struct Part { q: [Vec2; 4], depth: f32, color: Vec3 }

#[derive(Clone)]
struct Occluder { q: [Vec2; 4], lo: Vec2, hi: Vec2, depth: f32 }

#[derive(Clone)]
struct OccluderGroup { lo: Vec2, hi: Vec2, near: f32, items: Vec<Occluder> }

#[derive(Clone, Copy)]
struct Glint { p: Vec3, intensity: f32, color: Vec3, seed: f32 }

struct Frame { base: Vec3, f: Vec3, s: Vec3 }
impl Frame {
    fn l(&self, a: f32, b: f32, h: f32) -> Vec3 { self.base + self.f * a + self.s * b + v3(0.0, h, 0.0) }
}

const WHITE: Vec3 = Vec3::new(1.0, 0.95, 0.88);
const SODIUM: Vec3 = Vec3::new(1.0, 0.58, 0.26);
const LED: Vec3 = Vec3::new(0.86, 0.92, 1.0);
const RED: Vec3 = Vec3::new(1.0, 0.07, 0.04);
const GREEN: Vec3 = Vec3::new(0.15, 1.0, 0.45);
const BLUE: Vec3 = Vec3::new(0.25, 0.4, 1.0);
const AMBER: Vec3 = Vec3::new(1.0, 0.55, 0.08);
const CABIN: Vec3 = Vec3::new(1.0, 0.82, 0.58);
const LIVERIES: [Vec3; 7] = [
    Vec3::new(0.15, 0.3, 0.85), Vec3::new(0.85, 0.12, 0.12), Vec3::new(0.1, 0.6, 0.65), Vec3::new(0.9, 0.55, 0.1),
    Vec3::new(0.55, 0.2, 0.7), Vec3::new(0.92, 0.92, 0.95), Vec3::new(0.1, 0.25, 0.45),
];
const CY: f32 = 3.6;
const R0: f32 = 0.032;

pub struct Airport {
    rng: Rng,
    em: Emitter,
    aspect: f32,
    time: f32,
    cam_h: f32,
    yaw: f32,
    horizon: f32,
    focal: f32,
    warmth: f32,
    sky_seed: f32,
    flood_color: Option<Vec3>,
    runway_z: f32,
    lamps: Vec<Lamp>,
    masts: Vec<(Vec3, Vec3)>,
    statics: Vec<Part>,
    planes: Vec<Plane>,
    taxiing: Option<Plane>,
    taxi_dir: f32,
    next_taxi: f32,
    vehicles: Vec<Vehicle>,
    flights: Vec<Flight>,
    next_flight: f32,
    static_shapes: Vec<GpuShape>,
    static_depths: Vec<f32>,
    parked_groups: Vec<OccluderGroup>,
    parked_glints: Vec<Vec<Glint>>,
    taxi_group: Option<OccluderGroup>,
    parts: Vec<Part>,
    occluders: Vec<Occluder>,
    opaque_count: usize,
}

impl Airport {
    pub fn new(seed: u64) -> Self {
        Airport {
            rng: Rng::new(seed), em: Emitter::new(), aspect: 0.0, time: 0.0, cam_h: 15.0, yaw: 0.0, horizon: 0.41,
            focal: 1.1, warmth: 1.0, sky_seed: 0.0, flood_color: None, runway_z: 750.0, lamps: vec![], masts: vec![],
            statics: vec![], planes: vec![], taxiing: None, taxi_dir: 1.0, next_taxi: 0.0, vehicles: vec![],
            flights: vec![], next_flight: 0.0, static_shapes: vec![], static_depths: vec![], parked_groups: vec![],
            parked_glints: vec![], taxi_group: None, parts: vec![], occluders: vec![], opaque_count: 0,
        }
    }

    fn project(&self, p: Vec3) -> Option<Vec3> {
        let (s, c) = self.yaw.sin_cos();
        let xr = p.x * c - p.z * s;
        let zr = p.x * s + p.z * c;
        if zr <= 0.5 { return None; }
        Some(v3(self.aspect * 0.5 + xr / zr * self.focal, self.horizon + (self.cam_h - p.y) / zr * self.focal, zr))
    }

    fn cam_pos(&self) -> Vec3 { v3(0.0, self.cam_h, 0.0) }
    fn coc(zr: f32) -> f32 { R0 * (1.0 - 0.5 / zr.max(1.0)) }
    fn flood(&mut self) -> Vec3 { self.flood_color.unwrap_or_else(|| if self.rng.chance(0.5) { SODIUM } else { LED }) }

    #[allow(clippy::too_many_arguments)]
    fn add_lamp(&mut self, p: Vec3, i: f32, c: Vec3, size: f32, reflect: f32, streak: bool) {
        let seed = self.rng.unit();
        self.lamps.push(Lamp { p, intensity: i, color: c, size, reflect, streak, seed });
    }

    fn solid(&mut self, pts: [Vec3; 4], c: Vec3) {
        let mut q = [Vec2::ZERO; 4];
        let mut d = 0.0;
        for (k, p) in pts.iter().enumerate() {
            let Some(r) = self.project(*p) else { return };
            q[k] = v2(r.x, r.y);
            d += r.z;
        }
        self.statics.push(Part { q, depth: d / 4.0, color: c });
    }

    fn build(&mut self) {
        self.lamps.clear(); self.masts.clear(); self.statics.clear(); self.planes.clear();
        self.vehicles.clear(); self.flights.clear();

        let r = &mut self.rng;
        self.horizon = r.range(0.38, 0.44);
        self.cam_h = r.range(13.0, 18.0);
        self.yaw = r.range(-6.0, 6.0) * PI / 180.0;
        self.focal = r.range(1.0, 1.2);
        self.sky_seed = r.range(0.0, 100.0);
        let u = r.unit();
        if u < 0.45 { self.flood_color = Some(SODIUM); self.warmth = 1.0; }
        else if u < 0.78 { self.flood_color = Some(LED); self.warmth = 0.0; }
        else { self.flood_color = None; self.warmth = 0.5; }

        // the town beyond the airfield
        let n = self.rng.range(25.0, 45.0) as i32;
        for _ in 0..n {
            let r = &mut self.rng;
            let p = v3(r.range(-3000.0, 3000.0), r.range(2.0, 25.0), r.range(1600.0, 4000.0));
            let i = r.range(0.06, 0.22);
            let c = if r.chance(0.5) { v3(1.0, 0.7, 0.35) } else { v3(0.9, 0.9, 1.0) };
            self.add_lamp(p, i, c, 0.8, 0.05, false);
        }
        // the control tower
        let tx = (if self.rng.chance(0.5) { 1.0 } else { -1.0 }) * self.rng.range(250.0, 700.0);
        let tz = self.rng.range(900.0, 1300.0);
        self.solid([v3(tx - 3.0, 0.0, tz), v3(tx + 3.0, 0.0, tz), v3(tx + 3.0, 60.0, tz), v3(tx - 3.0, 60.0, tz)], v3(0.010, 0.010, 0.012));
        self.solid([v3(tx - 7.0, 58.0, tz), v3(tx + 7.0, 58.0, tz), v3(tx + 6.0, 72.0, tz), v3(tx - 6.0, 72.0, tz)], v3(0.012, 0.012, 0.014));
        self.solid([v3(tx - 6.5, 63.0, tz - 1.0), v3(tx + 6.5, 63.0, tz - 1.0), v3(tx + 6.0, 69.0, tz - 1.0), v3(tx - 6.0, 69.0, tz - 1.0)],
                   v3(0.10, 0.20, 0.16));
        self.add_lamp(v3(tx, 75.0, tz), 0.6, RED, 0.6, 0.1, false);
        // hangars
        let n = self.rng.range(1.0, 3.0) as i32;
        for _ in 0..n {
            let r = &mut self.rng;
            let (hx, hz, w, h) = (r.range(-1500.0, 1500.0), r.range(1100.0, 1500.0), r.range(80.0, 180.0), r.range(18.0, 30.0));
            self.solid([v3(hx - w, 0.0, hz), v3(hx + w, 0.0, hz), v3(hx + w, h, hz), v3(hx - w, h, hz)], v3(0.008, 0.008, 0.010));
            let c = self.flood();
            if self.rng.chance(0.6) {
                let dw = w * self.rng.range(0.3, 0.6);
                self.solid([v3(hx - dw, 0.0, hz - 1.0), v3(hx + dw, 0.0, hz - 1.0), v3(hx + dw, h * 0.8, hz - 1.0), v3(hx - dw, h * 0.8, hz - 1.0)],
                           c * 0.25);
            }
            let mut x = hx - w;
            while x < hx + w { self.add_lamp(v3(x, h + 1.0, hz), 0.12, c, 0.7, 0.1, false); x += 25.0; }
        }
        // runway and taxiway
        self.runway_z = self.rng.range(650.0, 850.0);
        let rz = self.runway_z;
        let mut x = -3000.0;
        while x < 3000.0 {
            self.add_lamp(v3(x, 0.4, rz), 0.12, WHITE, 0.55, 0.1, false);
            self.add_lamp(v3(x + 60.0, 0.4, rz + 45.0), 0.09, WHITE, 0.55, 0.1, false);
            x += 120.0;
        }
        let taxi_z = self.rng.range(300.0, 420.0);
        let mut x = -2000.0;
        while x < 2000.0 { self.add_lamp(v3(x, 0.2, taxi_z), 0.12, GREEN, 0.6, 0.2, false); x += 45.0; }
        let mut x = -2000.0;
        while x < 2000.0 {
            self.add_lamp(v3(x, 0.4, taxi_z - 12.0), 0.10, BLUE, 0.6, 0.15, false);
            self.add_lamp(v3(x + 45.0, 0.4, taxi_z + 12.0), 0.10, BLUE, 0.6, 0.15, false);
            x += 90.0;
        }
        // floodlight masts
        let n = self.rng.range(5.0, 9.0) as i32;
        for _ in 0..n {
            let mz = self.rng.range(40.0, 280.0);
            let mx = self.rng.range(-0.55, 0.55) * self.aspect / self.focal * mz;
            let mh = self.rng.range(25.0, 35.0);
            let c = self.flood();
            self.masts.push((v3(mx, mh, mz), c));
            self.solid([v3(mx - 0.4, 0.0, mz), v3(mx + 0.4, 0.0, mz), v3(mx + 0.25, mh, mz), v3(mx - 0.25, mh, mz)], v3(0.006, 0.006, 0.007));
            let n = self.rng.range(3.0, 6.0) as i32;
            for k in 0..n {
                let i = self.rng.range(0.45, 0.8);
                self.add_lamp(v3(mx + (k as f32 - (n - 1) as f32 / 2.0) * 1.3, mh + (k % 2) as f32 * 0.8, mz), i, c, 0.55, 0.45, true);
            }
        }
        // jets at their stands
        let gates = if self.rng.chance(0.55) { 2 } else { 3 };
        for i in 0..gates {
            let u = (i as f32 + 0.5) / gates as f32 + self.rng.range(-0.06, 0.06);
            let z = if gates == 2 { self.rng.range(48.0, 66.0) } else { self.rng.range(62.0, 80.0) };
            let heading = 180.0 + self.rng.range(-35.0, 35.0);
            let p = self.make_plane(v3((u - 0.5) * self.aspect / self.focal * z, 0.0, z), heading, true);
            self.planes.push(p);
        }
        self.planes.sort_by(|a, b| b.base.z.partial_cmp(&a.base.z).unwrap());
        self.taxiing = None;
        if self.rng.chance(0.85) {
            let p = self.rng.range(0.2, 0.7);
            self.spawn_taxi(p);
        } else {
            self.next_taxi = self.rng.range(4.0, 12.0);
        }
        let n = self.rng.range(4.0, 9.0) as i32;
        for _ in 0..n {
            let r = &mut self.rng;
            let p = v3(r.range(-110.0, 110.0), 0.0, r.range(25.0, 120.0));
            let speed = if r.chance(0.5) { 0.0 } else { (if r.chance(0.5) { 1.0 } else { -1.0 }) * r.range(3.0, 6.0) };
            let phase = r.range(0.0, 6.283);
            let seed = r.unit();
            self.vehicles.push(Vehicle { p, speed, phase, seed });
        }
        let p = self.rng.range(0.2, 0.6);
        self.spawn_flight(p);
        self.next_flight = self.rng.range(14.0, 26.0);

        // bake everything that stays put
        self.parts.clear();
        self.parked_groups.clear();
        let planes = self.planes.clone();
        for p in &planes {
            self.occluders.clear();
            self.airframe(p);
            if let Some(g) = Self::group(&self.occluders) { self.parked_groups.push(g); }
        }
        let mut still: Vec<Part> = self.statics.iter().cloned().chain(self.parts.iter().cloned()).collect();
        still.sort_by(|a, b| b.depth.partial_cmp(&a.depth).unwrap());
        self.static_shapes = still.iter().map(|p| GpuShape::simple(&p.q, p.color, 1.0, 5.0)).collect();
        self.static_depths = still.iter().map(|p| p.depth).collect();
        self.parked_glints = planes.iter().map(|p| self.glints(p)).collect();
        self.parts.clear();
        self.occluders.clear();
    }

    fn group(items: &[Occluder]) -> Option<OccluderGroup> {
        let first = items.first()?;
        let (mut lo, mut hi, mut near) = (first.lo, first.hi, f32::INFINITY);
        for o in items { lo = lo.min(o.lo); hi = hi.max(o.hi); near = near.min(o.depth); }
        Some(OccluderGroup { lo, hi, near, items: items.to_vec() })
    }

    fn make_plane(&mut self, base: Vec3, heading: f32, parked: bool) -> Plane {
        let r = &mut self.rng;
        let mut w = Vec::with_capacity(50);
        for _ in 0..50 { w.push(if r.chance(0.06) { 0.0 } else { r.range(1.6, 2.6) }); }
        let livery = LIVERIES[r.index(LIVERIES.len())];
        let beacon = !parked || r.chance(0.3);
        let next_toggle = r.range(30.0, 120.0);
        let seed = r.unit();
        Plane { base, heading, livery, beacon, next_toggle, windows: w, seed }
    }

    fn spawn_taxi(&mut self, progress: f32) {
        self.taxi_dir = if self.rng.chance(0.5) { 1.0 } else { -1.0 };
        let z = self.rng.range(150.0, 220.0);
        let half = self.aspect * 0.5 / self.focal * z + 40.0;
        let x = -self.taxi_dir * half + self.taxi_dir * 2.0 * half * progress;
        let heading = self.taxi_dir * 90.0 + self.rng.range(-8.0, 8.0);
        self.taxiing = Some(self.make_plane(v3(x, 0.0, z), heading, false));
    }

    fn spawn_flight(&mut self, progress: f32) {
        let landing = self.rng.chance(0.5);
        let dir = if self.rng.chance(0.5) { 1.0 } else { -1.0 };
        let half = self.aspect * 0.5 / self.focal * self.runway_z;
        let tdx = -dir * half * self.rng.range(0.3, 0.7);
        let seed = self.rng.unit();
        let mut f = Flight { landing, dir, x: 0.0, y: 0.0, speed: 0.0, age: 0.0, touchdown_x: tdx, seed };
        if landing { f.x = f.touchdown_x - dir * 2600.0; f.speed = 70.0; } else { f.x = -dir * (half + 150.0); f.speed = 35.0; }
        let steps = (progress * 50.0 / 0.1) as i32;
        for _ in 0..steps { Self::advance(&mut f, 0.1); }
        self.flights.push(f);
    }

    fn advance(f: &mut Flight, dt: f32) {
        f.age += dt;
        if f.landing {
            let d = (f.touchdown_x - f.x) * f.dir;
            if d <= 0.0 { f.speed = (f.speed - 3.0 * dt).max(15.0); }
            f.x += f.dir * f.speed * dt;
            let d2 = (f.touchdown_x - f.x) * f.dir;
            f.y = if d2 > 0.0 { d2 * (3.0 * PI / 180.0).tan() } else { 0.0 };
        } else {
            f.speed = (f.speed + 2.4 * dt).min(90.0);
            f.x += f.dir * f.speed * dt * (if f.y > 0.0 { 0.14f32 } else { 0.0 }).cos();
            if f.speed > 74.0 { f.y += f.speed * 0.14f32.sin() * dt; }
        }
    }

    fn glare(&mut self, x: f32, y: f32, rx: f32, ry: f32, color: Vec3, intensity: f32) {
        self.em.shape(GpuShape::simple(&[v2(x - rx, y - ry), v2(x + rx, y - ry), v2(x + rx, y + ry), v2(x - rx, y + ry)],
                                       color, intensity, 4.0));
    }

    fn hidden(&self, x: f32, y: f32, z: f32) -> bool {
        self.parked_groups.iter().any(|g| Self::hidden_by(x, y, z, g))
            || self.taxi_group.as_ref().is_some_and(|g| Self::hidden_by(x, y, z, g))
    }

    fn hidden_by(x: f32, y: f32, z: f32, g: &OccluderGroup) -> bool {
        if !(g.near < z - 2.0 && x >= g.lo.x && x <= g.hi.x && y >= g.lo.y && y <= g.hi.y) { return false; }
        for o in &g.items {
            if o.depth >= z - 2.0 { continue; }
            if !(x >= o.lo.x && x <= o.hi.x && y >= o.lo.y && y <= o.hi.y) { continue; }
            let mut inside = false;
            let mut j = 3;
            for i in 0..4 {
                let (a, b) = (o.q[i], o.q[j]);
                if (a.y > y) != (b.y > y) && x < (b.x - a.x) * (y - a.y) / (b.y - a.y) + a.x { inside = !inside; }
                j = i;
            }
            if inside { return true; }
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn light(&mut self, p: Vec3, intensity: f32, color: Vec3, size: f32, reflect: f32, streak: bool, seed: f32) {
        if intensity <= 0.002 { return; }
        let Some(q) = self.project(p) else { return };
        if !(q.x > -0.1 && q.x < self.aspect + 0.1 && q.y > -0.1 && q.y < 1.1) { return; }
        if self.hidden(q.x, q.y, q.z) { return; }
        let fade = 1.0 / (1.0 + q.z * 0.0012);
        self.em.light(q.x, q.y, Self::coc(q.z) * size, intensity * fade, color, seed);
        if reflect <= 0.0 || p.y <= 0.2 { return; }
        let Some(r) = self.project(v3(p.x, -p.y, p.z)) else { return };
        if r.y >= 1.05 { return; }
        self.em.light(r.x, r.y, Self::coc(r.z) * size * 0.85, intensity * fade * reflect * 0.5, color, seed + 0.5);
        if streak {
            let l = ((r.y - q.y) * 0.9).min(0.35);
            let w = 0.012;
            self.em.shape(GpuShape::simple(&[v2(r.x - w, r.y - 0.01), v2(r.x + w, r.y - 0.01), v2(r.x + w, r.y + l), v2(r.x - w, r.y + l)],
                                           color, intensity * fade * reflect * 0.12, 2.0));
        }
    }

    fn frame(p: &Plane) -> Frame {
        let th = p.heading * PI / 180.0;
        let f = v3(th.sin(), 0.0, th.cos());
        Frame { base: p.base, f, s: v3(f.z, 0.0, -f.x) }
    }

    fn part(&mut self, pts: [Vec3; 4], color: Vec3, bias: f32, occludes: bool) {
        let mut q = [Vec2::ZERO; 4];
        let mut d = 0.0;
        for (k, p) in pts.iter().enumerate() {
            let Some(r) = self.project(*p) else { return };
            q[k] = v2(r.x, r.y);
            d += r.z;
        }
        let depth = d / 4.0 - bias;
        self.parts.push(Part { q, depth, color });
        if occludes {
            let (mut lo, mut hi) = (q[0], q[0]);
            for v in &q { lo = lo.min(*v); hi = hi.max(*v); }
            self.occluders.push(Occluder { q, lo, hi, depth });
        }
    }

    fn shade(&self, n: Vec3, p: Vec3, paint: f32, gloss: f32) -> Vec3 {
        let key = v3(0.25, 1.0, -0.35).normalize();
        let lit = self.flood_color.unwrap_or(WHITE).lerp(WHITE, 0.35);
        let v = (self.cam_pos() - p).normalize();
        let hh = (key + v).normalize();
        let nl = n.dot(key).max(0.0);
        let nh = n.dot(hh).max(0.0);
        let nv = n.dot(v).max(0.0);
        let diffuse = (v3(0.012, 0.014, 0.018) + lit * (0.15 * nl + 0.025 * (-n.y).max(0.0))) * paint;
        let specular = lit * gloss * (0.55 * nh.powf(40.0) + 0.08 * nh.powf(6.0)) + v3(0.02, 0.022, 0.028) * gloss * (1.0 - nv).powi(3);
        diffuse + specular
    }

    fn airframe(&mut self, p: &Plane) {
        let f = Self::frame(p);
        let cy = CY;
        let lit = self.flood_color.unwrap_or(WHITE);
        let cam = self.cam_pos();
        let side = if f.s.dot(cam - p.base) > 0.0 { 1.0 } else { -1.0 };
        let up = v3(0.0, 1.0, 0.0);

        for b in [-1.0f32, 1.0] {
            let c = self.shade(up, f.l(-3.0, b * 9.0, cy - 0.8), 0.6, 0.6);
            self.part([f.l(3.0, b * 2.0, cy - 1.4), f.l(-5.5, b * 17.0, cy - 0.2), f.l(-8.0, b * 17.0, cy - 0.2), f.l(-4.0, b * 2.0, cy - 1.4)], c, 0.0, true);
            let c = self.shade(up, f.l(-17.0, b * 4.0, cy + 0.9), 0.7, 0.6);
            self.part([f.l(-14.5, b * 1.4, cy + 0.6), f.l(-18.0, b * 6.5, cy + 1.2), f.l(-19.5, b * 6.5, cy + 1.2), f.l(-18.5, b * 1.2, cy + 0.6)], c, 0.0, true);
            let e0 = f.l(6.5, b * 5.8, cy - 2.3);
            let e1 = f.l(1.5, b * 5.8, cy - 2.1);
            let vd_e = (e0 - cam).normalize();
            let mut pp = (e0 - e1).normalize().cross(vd_e).normalize();
            if pp.y < 0.0 { pp = -pp; }
            let c = self.shade((pp - vd_e * 0.6).normalize(), e0, 0.6, 1.0);
            self.part([e0 + pp * 1.15, e1 + pp * 1.0, e1 + pp * 0.2, e0 + pp * 0.25], c, 0.0, true);
            let c = self.shade((-pp * 0.6 - vd_e).normalize(), e0, 0.5, 1.0);
            self.part([e0 + pp * 0.25, e1 + pp * 0.2, e1 - pp * 1.0, e0 - pp * 1.15], c, 0.0, true);
            let c = self.shade(f.s * side, f.l(2.0, b * 5.8, cy - 1.6), 0.6, 1.0);
            self.part([f.l(3.5, b * 5.8, cy - 1.2), f.l(0.5, b * 5.8, cy - 1.4), f.l(0.5, b * 5.8, cy - 1.9), f.l(3.5, b * 5.8, cy - 1.9)], c, 0.0, true);
        }
        let gear = lit * 0.03 + Vec3::splat(0.004);
        self.part([f.l(15.2, -0.15, cy - 1.8), f.l(15.6, -0.15, cy - 1.8), f.l(15.6, -0.15, 0.5), f.l(15.2, -0.15, 0.5)], gear, 0.0, true);
        self.part([f.l(15.2, 0.15, cy - 1.8), f.l(15.6, 0.15, cy - 1.8), f.l(15.6, 0.15, 0.5), f.l(15.2, 0.15, 0.5)], gear, 0.0, true);
        for b in [-0.45f32, 0.45] {
            self.part([f.l(14.95, b, 0.0), f.l(15.85, b, 0.0), f.l(15.85, b, 0.9), f.l(14.95, b, 0.9)], v3(0.005, 0.005, 0.006), 0.05, true);
        }
        let cf = f.l(0.0, 0.0, cy);
        let vd = (cf - cam).normalize();
        let mut perp = f.f.cross(vd).normalize();
        if perp.y < 0.0 { perp = -perp; }
        const N: usize = 20;
        let mut centres = [Vec3::ZERO; N];
        let mut radii = [0.0f32; N];
        for i in 0..N {
            let a = -19.5 + 38.5 * i as f32 / (N - 1) as f32;
            let (mut r, mut hc) = (2.0f32, cy);
            if a > 14.0 { r = 2.0 * (1.0 - ((a - 14.0) / 5.0).powi(2)).max(0.0).sqrt(); hc = cy - (a - 14.0) * 0.12; }
            else if a < -12.0 { let t = (-12.0 - a) / 7.5; r = 2.0 - 1.4 * t; hc = cy + 1.2 * t; }
            centres[i] = f.l(a, 0.0, hc);
            radii[i] = r.max(0.25);
        }
        let ks = [-1.0f32, -0.6, -0.2, 0.2, 0.5, 0.75, 0.9, 1.0];
        for j in 0..ks.len() - 1 {
            let km = (ks[j] + ks[j + 1]) / 2.0;
            let normal = (perp * km - vd * (1.0 - km * km).max(0.0).sqrt()).normalize();
            let col = self.shade(normal, cf, 0.85, 1.0);
            for i in 0..N - 1 {
                self.part([centres[i] + perp * radii[i] * ks[j + 1], centres[i + 1] + perp * radii[i + 1] * ks[j + 1],
                           centres[i + 1] + perp * radii[i + 1] * ks[j], centres[i] + perp * radii[i] * ks[j]], col, 0.0, true);
            }
        }
        let fs = f.s * side;
        let c = p.livery * 0.30 + self.shade(fs, f.l(-16.0, 0.0, cy + 4.0), 0.3, 0.5);
        self.part([f.l(-11.5, 0.0, cy + 1.6), f.l(-14.2, 0.0, cy + 5.8), f.l(-19.3, 0.0, cy + 5.9), f.l(-19.2, 0.0, cy + 1.8)], c, 0.0, true);
        let c = p.livery * 0.16 + self.shade(fs, f.l(-17.0, 0.0, cy + 8.0), 0.3, 0.5);
        self.part([f.l(-14.2, 0.0, cy + 5.8), f.l(-16.8, 0.0, cy + 10.0), f.l(-19.4, 0.0, cy + 10.0), f.l(-19.3, 0.0, cy + 5.9)], c, 0.0, true);
        for (i, w) in p.windows.iter().enumerate() {
            if *w <= 0.0 { continue; }
            let a = -13.0 + i as f32 * 0.52;
            if a >= 12.5 { break; }
            self.part([f.l(a, side * 1.97, cy + 0.55), f.l(a + 0.22, side * 1.97, cy + 0.55),
                       f.l(a + 0.22, side * 1.97, cy + 0.95), f.l(a, side * 1.97, cy + 0.95)], CABIN * *w, 0.1, false);
        }
        self.part([f.l(16.2, side * 1.4, cy + 0.5), f.l(17.4, side * 1.0, cy + 0.4), f.l(17.3, side * 0.95, cy + 0.95),
                   f.l(16.1, side * 1.3, cy + 1.05)], v3(0.25, 0.32, 0.4), 0.1, false);
    }

    fn glints(&self, p: &Plane) -> Vec<Glint> {
        let f = Self::frame(p);
        let cam = self.cam_pos();
        let mut out = Vec::new();
        let vd = (f.l(0.0, 0.0, CY) - cam).normalize();
        for (k, (mp, mc)) in self.masts.iter().enumerate() {
            let (mut best, mut ba) = (9.0f32, 0.0f32);
            for i in 0..=48 {
                let a = -12.0 + i as f32 * 0.5;
                let p0 = f.l(a, 0.0, CY);
                let sv = (*mp - p0).normalize().dot(f.f) + (cam - p0).normalize().dot(f.f);
                if sv.abs() < best { best = sv.abs(); ba = a; }
            }
            if best >= 0.15 { continue; }
            let p0 = f.l(ba, 0.0, CY);
            let mut h = ((*mp - p0).normalize() + (cam - p0).normalize()).normalize();
            h -= f.f * h.dot(f.f);
            if h.length() <= 0.01 { continue; }
            h = h.normalize();
            if h.dot(vd) >= -0.05 { continue; }
            out.push(Glint { p: p0 + h * 2.0, intensity: 0.55 * (1.0 - best / 0.15), color: *mc, seed: p.seed + k as f32 * 0.07 });
        }
        out
    }

    fn aircraft_lights(&mut self, p: &Plane, glints: &[Glint], taxi: bool) {
        let f = Self::frame(p);
        let s = p.seed;
        for g in glints { self.light(g.p, g.intensity, g.color, 0.45, 0.0, false, g.seed); }
        self.light(f.l(-6.5, -17.2, CY - 0.2), 0.7, RED, 0.65, 0.3, false, s);
        self.light(f.l(-6.5, 17.2, CY - 0.2), 0.7, GREEN, 0.65, 0.3, false, s + 0.1);
        self.light(f.l(-19.8, 0.0, CY + 1.6), 0.5, WHITE, 0.55, 0.3, false, s + 0.2);
        for b in [-1.0f32, 1.0] { self.light(f.l(-17.8, b * 4.5, CY + 1.6), 0.3, WHITE, 0.5, 0.3, false, s + 0.3); }
        if p.beacon && fmod(self.time + s, 1.0) < 0.15 {
            self.light(f.l(0.0, 0.0, CY + 2.2), 1.0, RED, 0.6, 0.3, false, s + 0.4);
            self.light(f.l(-2.0, 0.0, CY - 2.1), 0.8, RED, 0.6, 0.3, false, s + 0.5);
        }
        if taxi {
            self.light(f.l(17.0, 0.0, CY - 2.5), 2.6, v3(1.0, 0.97, 0.9), 1.1, 0.5, true, s + 0.6);
            if let Some(q) = self.project(f.l(17.0, 0.0, CY - 2.0)) {
                self.glare(q.x, q.y, 0.085, 0.06, WHITE, 0.3 / (1.0 + q.z * 0.002));
            }
        }
    }

    fn vehicle_lights(&mut self, v: Vehicle) {
        let ph = fmod(self.time * 1.3 + v.phase, 1.0);
        let flash = 0.2 + 0.8 * (-((ph - 0.5) / 0.12).powi(2)).exp();
        self.light(v.p + v3(0.0, 2.6, 0.0), 1.1 * flash, AMBER, 0.6, 0.5, false, v.seed);
        let dir = if v.speed >= 0.0 { 1.0 } else { -1.0 };
        let headlights = v.speed != 0.0 || v.seed < 0.5;
        for d in [-0.8f32, 0.8] {
            if headlights {
                self.light(v.p + v3(dir * 1.5, 0.9, d), 0.8, v3(1.0, 0.92, 0.75), 0.6, 0.5, false, v.seed + 0.1);
            } else {
                self.light(v.p + v3(-dir * 1.5, 0.9, d), 0.5, RED, 0.55, 0.5, false, v.seed + 0.2);
            }
        }
    }

    fn flight_lights(&mut self, f: Flight) {
        let (x, y, z, hx, s) = (f.x, f.y + 3.0, self.runway_z + 20.0, f.dir, f.seed);
        let off = if f.landing && f.y <= 0.0 { ((80.0 - f.age) / 4.0).clamp(0.0, 1.0) } else { 1.0 };
        let land = (if f.landing { 3.0 } else { 2.2 }) * off;
        for dz in [-2.5f32, 2.5] {
            self.light(v3(x + hx * 8.0, y - 1.5, z + dz), land, v3(1.0, 0.97, 0.92), 1.1, 0.4, false, s);
        }
        if let Some(q) = self.project(v3(x, y, z)) { self.glare(q.x, q.y, 0.156, 0.104, WHITE, 0.35 * off); }
        self.light(v3(x - hx * 14.0, y + 1.0, z), 0.5 * off, WHITE, 0.6, 0.1, false, s + 0.1);
        self.light(v3(x, y, z - 17.0), 0.6 * off, if hx > 0.0 { RED } else { GREEN }, 0.6, 0.1, false, s + 0.2);
        if fmod(self.time + s, 1.0) < 0.15 { self.light(v3(x, y + 2.5, z), 0.7 * off, RED, 0.6, 0.1, false, s + 0.3); }
        let st = fmod(self.time + s * 3.0, 1.2);
        if st < 0.05 || (st > 0.12 && st < 0.17) {
            self.light(v3(x, y, z + 18.0), 1.6 * off, Vec3::ONE, 0.7, 0.1, false, s + 0.4);
            self.light(v3(x, y, z - 18.0), 1.6 * off, Vec3::ONE, 0.7, 0.1, false, s + 0.5);
        }
    }
}

impl SceneWorld for Airport {
    fn scene_params(&self) -> [f32; 4] { [self.horizon, self.sky_seed, self.warmth, 0.0] }
    fn set_keep_clock_corner_clear(&mut self, on: bool) { self.em.keep_clock_corner_clear = on; }

    fn update(&mut self, dt: f32, aspect: f32) {
        if (aspect - self.aspect).abs() > 0.01 {
            self.aspect = aspect;
            self.em.aspect = aspect;
            self.build();
        }
        self.time += dt;

        for p in self.planes.iter_mut() {
            p.next_toggle -= dt;
            if p.next_toggle <= 0.0 {
                p.beacon = !p.beacon;
                p.next_toggle = self.rng.range(40.0, 140.0);
            }
        }
        if let Some(mut t) = self.taxiing.take() {
            let th = t.heading * PI / 180.0;
            t.base += v3(th.sin(), 0.0, th.cos()) * 7.0 * dt;
            let half = self.aspect * 0.5 / self.focal * t.base.z + 60.0;
            if t.base.x * self.taxi_dir > half { self.next_taxi = self.rng.range(8.0, 25.0); } else { self.taxiing = Some(t); }
        } else {
            self.next_taxi -= dt;
            if self.next_taxi <= 0.0 { self.spawn_taxi(0.0); }
        }
        for v in self.vehicles.iter_mut() {
            if v.speed == 0.0 { continue; }
            v.p.x += v.speed * dt;
            if v.p.x > 140.0 { v.p.x = -140.0; }
            if v.p.x < -140.0 { v.p.x = 140.0; }
        }
        for f in self.flights.iter_mut() { Self::advance(f, dt); }
        let half = self.aspect * 0.5 / self.focal * self.runway_z;
        self.flights.retain(|f| !(f.x * f.dir > half + 2500.0 || f.y > 600.0 || f.age > 90.0));
        self.next_flight -= dt;
        if self.next_flight <= 0.0 && self.flights.len() < 2 {
            self.spawn_flight(0.0);
            self.next_flight = self.rng.range(22.0, 40.0);
        }

        self.parts.clear();
        self.occluders.clear();
        self.taxi_group = None;
        if let Some(t) = self.taxiing.clone() {
            self.airframe(&t);
            self.taxi_group = Self::group(&self.occluders);
            self.parts.sort_by(|a, b| b.depth.partial_cmp(&a.depth).unwrap());
        }

        self.em.begin();
        let mut k = 0;
        for i in 0..self.parts.len() {
            let p = &self.parts[i];
            while k < self.static_shapes.len() && self.static_depths[k] >= p.depth {
                self.em.shape(self.static_shapes[k]);
                k += 1;
            }
            let sh = GpuShape::simple(&p.q, p.color, 1.0, 5.0);
            self.em.shape(sh);
        }
        while k < self.static_shapes.len() { self.em.shape(self.static_shapes[k]); k += 1; }
        self.opaque_count = self.em.shapes.len();

        for i in 0..self.masts.len() {
            let (mp, mc) = self.masts[i];
            let Some(q) = self.project(v3(mp.x, 0.0, mp.z)) else { continue };
            let r = mp.y * 1.6;
            let rx = r / q.z * self.focal * 1.6;
            let ry = rx * (self.cam_h / q.z).min(1.0);
            self.glare(q.x, q.y, rx, ry, mc, 0.013);
        }
        for i in 0..self.lamps.len() {
            let l = self.lamps[i];
            self.light(l.p, l.intensity, l.color, l.size, l.reflect, l.streak, l.seed);
        }
        let planes = std::mem::take(&mut self.planes);
        let glints = std::mem::take(&mut self.parked_glints);
        for (i, p) in planes.iter().enumerate() { self.aircraft_lights(p, &glints[i], false); }
        self.planes = planes;
        self.parked_glints = glints;
        if let Some(t) = self.taxiing.clone() {
            let g = self.glints(&t);
            self.aircraft_lights(&t, &g, true);
        }
        for i in 0..self.vehicles.len() { let v = self.vehicles[i]; self.vehicle_lights(v); }
        for i in 0..self.flights.len() { let f = self.flights[i]; self.flight_lights(f); }
    }

    fn lights(&self) -> &[GpuBokeh] { &self.em.lights }
    fn shapes(&self) -> &[GpuShape] { &self.em.shapes }
    fn opaque_shape_count(&self) -> usize { self.opaque_count }
}
