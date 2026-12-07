//! CPU simulation of water drops on a vertical pane (port of DropSimulation.swift).
//! Units: y = 0…1 (top → bottom), x = 0…aspect. Radii are fractions of screen height.

use crate::util::{GpuDrop, Rng};

#[derive(Clone, Copy)]
struct Drop {
    x: f32,
    y: f32,
    r: f32,
    vx: f32,
    vy: f32,
    moving: bool,
    stall: f32,
    travelled: f32,
    next_trail: f32,
    grow: f32,
    stretch: f32,
    evaporation: f32,
    dead: bool,
}

impl Drop {
    fn new(x: f32, y: f32, r: f32) -> Self {
        Drop { x, y, r, vx: 0.0, vy: 0.0, moving: false, stall: 0.0, travelled: 0.0, next_trail: 0.0,
               grow: 1.0, stretch: 1.0, evaporation: 0.0, dead: false }
    }
}

const MIN_RADIUS: f32 = 0.0022;
const MAX_RADIUS: f32 = 0.0125;
const SLIDE_RADIUS: f32 = 0.0068;
const STOP_RADIUS: f32 = 0.0042;
const MAX_MERGED_RADIUS: f32 = 0.028;
const CELL_SIZE: f32 = 0.041;

pub struct DropSimulation {
    drops: Vec<Drop>,
    pending: Vec<Drop>,
    rng: Rng,
    spawn_acc: f32,
    aspect: f32,
    time: f32,
    detail: f32,
    pub rain_intensity: f32,
    /// How far the pane leans back: 0 upright, ~0.6 a car's raked windscreen.
    pub incline: f32,
    cell_start: Vec<usize>,
    cursor: Vec<usize>,
    cell_of: Vec<usize>,
    bucketed: Vec<usize>,
}

impl DropSimulation {
    pub fn new(seed: u64, detail: f32) -> Self {
        DropSimulation {
            drops: Vec::with_capacity(2600),
            pending: Vec::with_capacity(64),
            rng: Rng::new(seed),
            spawn_acc: 0.0,
            aspect: 0.0,
            time: 0.0,
            detail,
            rain_intensity: 1.0,
            incline: 0.0,
            cell_start: Vec::new(),
            cursor: Vec::new(),
            cell_of: Vec::new(),
            bucketed: Vec::new(),
        }
    }

    fn soft_limit(&self) -> usize { (1600.0 * self.detail) as usize }
    fn hard_limit(&self) -> usize { (2400.0 * self.detail) as usize }

    pub fn update(&mut self, dt: f32, aspect: f32) {
        if (aspect - self.aspect).abs() > 0.01 {
            self.aspect = aspect;
            self.reseed();
        }
        self.time += dt;
        let t = self.time;
        let gust = 0.55 + 0.9 * (0.5 + 0.5 * (t * 0.11).sin() * (t * 0.047 + 1.3).sin());
        self.spawn_acc += 26.0 * self.aspect * self.rain_intensity * (1.0 + 0.35 * self.incline) * self.detail * gust * dt;
        while self.spawn_acc >= 1.0 {
            self.spawn_acc -= 1.0;
            self.spawn_rain_drop();
        }

        for i in 0..self.drops.len() {
            let mut d = self.drops[i];
            if d.dead { continue; }
            if d.grow < 1.0 { d.grow = (d.grow + dt * 9.0).min(1.0); }
            if d.moving { self.slide(&mut d, dt) } else { self.rest(&mut d, dt) }
            self.drops[i] = d;
        }

        self.merge_sliding();

        self.drops.retain(|d| !d.dead);
        self.drops.append(&mut self.pending);
        let hard = self.hard_limit();
        if self.drops.len() > hard {
            let extra = self.drops.len() - hard;
            self.drops.drain(0..extra);
        }
    }

    pub fn write(&self, out: &mut Vec<GpuDrop>) {
        out.clear();
        for d in &self.drops {
            let g = 1.0 - (1.0 - d.grow) * (1.0 - d.grow);
            out.push(GpuDrop { a: [d.x, d.y, d.r * g, d.stretch], b: [d.vx, d.vy, 0.0, 0.0] });
        }
    }

    fn rest(&mut self, d: &mut Drop, dt: f32) {
        if d.evaporation > 0.0 {
            d.r -= d.evaporation * dt;
            if d.r < 0.0008 { d.dead = true; return; }
        }
        d.stretch += (1.0 - d.stretch) * (dt * 5.0).min(1.0);
        let let_go = SLIDE_RADIUS * (1.0 + 0.3 * self.incline);
        if d.r > let_go && self.rng.chance((d.r - let_go) * 140.0 * dt) {
            d.moving = true;
            d.vy = 0.02;
            d.evaporation = 0.0;
            d.travelled = 0.0;
            d.next_trail = d.r * self.rng.range(1.0, 2.5);
        }
    }

    fn slide(&mut self, d: &mut Drop, dt: f32) {
        let terminal = ((d.r - 0.0045) * 52.0).clamp(0.04, 0.5) * (1.0 - 0.6 * self.incline);
        if d.stall > 0.0 {
            d.stall -= dt;
            d.vy *= (-dt * 14.0).exp();
        } else {
            d.vy += (terminal - d.vy) * (dt * 3.0).min(1.0);
            let stall_rate = (1.4 - (d.r - SLIDE_RADIUS) * 120.0).max(0.1);
            if self.rng.chance(stall_rate * dt) { d.stall = self.rng.range(0.08, 0.9); }
        }

        d.vx = d.vx * (-dt * 3.0).exp() + self.rng.range(-1.0, 1.0) * d.vy * 1.6 * dt;
        let lim = d.vy * 0.35;
        d.vx = d.vx.clamp(-lim, lim);

        d.x += d.vx * dt;
        d.y += d.vy * dt;
        d.travelled += d.vy * dt;

        if d.travelled >= d.next_trail {
            d.travelled = 0.0;
            let tr = d.r * self.rng.range(0.14, 0.34);
            let mut t = Drop::new(d.x + self.rng.range(-0.35, 0.35) * d.r, d.y - d.r * self.rng.range(1.15, 1.7), tr);
            t.evaporation = tr / self.rng.range(25.0, 70.0);
            self.pending.push(t);
            d.r = (d.r * d.r - tr * tr * 0.5).max(0.0).sqrt();
            d.next_trail = d.r * self.rng.range(0.9, 3.2);
        }

        d.stretch = 1.0 + (d.vy * 1.8).min(0.75);

        if d.r < STOP_RADIUS {
            d.moving = false;
            d.vx = 0.0;
            d.vy = 0.0;
            d.evaporation = d.r / self.rng.range(60.0, 120.0);
        }
        if d.y - d.r > 1.05 || d.x < -0.1 || d.x > self.aspect + 0.1 { d.dead = true; }
    }

    /// Spatial grid (counting sort): a sliding drop only looks at its 3×3 neighbourhood.
    fn merge_sliding(&mut self) {
        if !self.drops.iter().any(|d| d.moving && !d.dead) { return; }
        let n = self.drops.len();
        let cols = (((self.aspect + 0.1) / CELL_SIZE).ceil() as usize).max(1);
        let rows = ((1.25 / CELL_SIZE).ceil() as usize).max(1);
        let cells = cols * rows;
        if self.cell_start.len() != cells + 1 {
            self.cell_start = vec![0; cells + 1];
            self.cursor = vec![0; cells + 1];
        } else {
            self.cell_start.iter_mut().for_each(|c| *c = 0);
        }
        if self.cell_of.len() < n {
            self.cell_of = vec![0; n + 256];
            self.bucketed = vec![0; n + 256];
        }
        let cell_x = |x: f32| (((x + 0.05) / CELL_SIZE) as i32).clamp(0, cols as i32 - 1) as usize;
        let cell_y = |y: f32| (((y + 0.1) / CELL_SIZE) as i32).clamp(0, rows as i32 - 1) as usize;

        for i in 0..n {
            let c = cell_y(self.drops[i].y) * cols + cell_x(self.drops[i].x);
            self.cell_of[i] = c;
            self.cell_start[c + 1] += 1;
        }
        for k in 0..cells { self.cell_start[k + 1] += self.cell_start[k]; }
        self.cursor[..cells].copy_from_slice(&self.cell_start[..cells]);
        for i in 0..n {
            let c = self.cell_of[i];
            self.bucketed[self.cursor[c]] = i;
            self.cursor[c] += 1;
        }

        let drops = &mut self.drops;
        for i in 0..n {
            if !drops[i].moving || drops[i].dead { continue; }
            let cx = self.cell_of[i] % cols;
            let cy = self.cell_of[i] / cols;
            for gy in cy.saturating_sub(1)..=(cy + 1).min(rows - 1) {
                for gx in cx.saturating_sub(1)..=(cx + 1).min(cols - 1) {
                    let c = gy * cols + gx;
                    for k in self.cell_start[c]..self.cell_start[c + 1] {
                        let j = self.bucketed[k];
                        if j == i || drops[j].dead || drops[i].dead { continue; }
                        let dx = drops[j].x - drops[i].x;
                        let dy = drops[j].y - drops[i].y;
                        let lim = (drops[i].r + drops[j].r) * 0.72;
                        if dx * dx + dy * dy >= lim * lim { continue; }
                        let a2 = drops[i].r * drops[i].r;
                        let b2 = drops[j].r * drops[j].r;
                        let total = a2 + b2;
                        drops[i].x = (drops[i].x * a2 + drops[j].x * b2) / total;
                        drops[i].y = drops[i].y.max((drops[i].y * a2 + drops[j].y * b2) / total);
                        drops[i].r = total.sqrt().min(MAX_MERGED_RADIUS);
                        drops[i].vy += 0.04;
                        drops[i].stall = 0.0;
                        drops[j].dead = true;
                    }
                }
            }
        }
    }

    fn random_radius(&mut self) -> f32 {
        if self.rng.chance(0.04) { return self.rng.range(0.011, 0.016); }
        MIN_RADIUS + (MAX_RADIUS - MIN_RADIUS) * self.rng.unit().powf(2.8)
    }

    fn spawn_rain_drop(&mut self) {
        let r = self.random_radius();
        let x = self.rng.range(-0.01, self.aspect + 0.01);
        let y = self.rng.range(-0.02, 1.0);
        for d in self.drops.iter_mut() {
            if d.dead { continue; }
            let dx = d.x - x;
            let dy = d.y - y;
            let lim = (d.r + r) * 0.8;
            if dx * dx + dy * dy < lim * lim {
                d.r = (d.r * d.r + r * r).sqrt().min(MAX_MERGED_RADIUS);
                d.evaporation = 0.0;
                return;
            }
        }
        if self.drops.len() >= self.soft_limit() { return; }
        let mut d = Drop::new(x, y, r);
        d.grow = 0.0;
        self.drops.push(d);
    }

    fn reseed(&mut self) {
        self.drops.clear();
        let count = (420.0 * self.detail * self.aspect / 1.6) as usize;
        for _ in 0..count {
            let mut r = self.random_radius();
            if r > SLIDE_RADIUS { r = self.rng.range(0.004, SLIDE_RADIUS); }
            let x = self.rng.range(0.0, self.aspect);
            let y = self.rng.range(0.0, 1.0);
            self.drops.push(Drop::new(x, y, r));
        }
    }
}
