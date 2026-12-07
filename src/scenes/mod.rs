//! What lies behind the glass (port of SceneWorld.swift and the *World.swift files).
//! Every scene produces, each frame, bokeh lights and shapes; the background itself
//! (sky, buildings, water…) is painted by the scene shader.

use crate::util::{GpuBokeh, GpuShape, Vec3};

mod airport;
mod landing;
mod river;
mod street;
mod tokyo;
mod towers;
mod traffic;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scene {
    Street,
    River,
    Tokyo,
    Towers,
    Landing,
    Airport,
    Traffic,
}

impl Scene {
    pub const ALL: [Scene; 7] =
        [Scene::Street, Scene::River, Scene::Tokyo, Scene::Towers, Scene::Landing, Scene::Airport, Scene::Traffic];

    pub fn title(self) -> &'static str {
        match self {
            Scene::Street => "Street",
            Scene::River => "River",
            Scene::Tokyo => "Tokyo",
            Scene::Towers => "Skyscrapers",
            Scene::Landing => "Landing",
            Scene::Airport => "Airport",
            Scene::Traffic => "Traffic jam",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Scene::Street => "street",
            Scene::River => "river",
            Scene::Tokyo => "tokyo",
            Scene::Towers => "towers",
            Scene::Landing => "landing",
            Scene::Airport => "airport",
            Scene::Traffic => "traffic",
        }
    }

    pub fn from_key(s: &str) -> Scene {
        Scene::ALL.iter().copied().find(|x| x.key() == s).unwrap_or(Scene::Street)
    }

    /// Facades are opaque and drawn far to near; every other shape glows additively.
    pub fn opaque_shapes(self) -> bool {
        self == Scene::Towers
    }

    /// Shader id and blur weights for the shape layer: (kind, sharp, soft, haze).
    pub fn shader_params(self) -> [f32; 4] {
        match self {
            Scene::Street => [0.0, 0.0, 0.0, 0.0],
            Scene::River => [1.0, 0.20, 0.90, 0.15],
            Scene::Tokyo => [2.0, 0.75, 0.45, 0.35],
            Scene::Towers => [3.0, 0.85, 0.22, 0.07],
            Scene::Landing => [4.0, 0.30, 0.70, 0.30],
            Scene::Airport => [5.0, 0.80, 0.25, 0.05],
            Scene::Traffic => [6.0, 0.25, 0.70, 0.30],
        }
    }

    pub fn make_world(self, seed: u64) -> Box<dyn SceneWorld> {
        match self {
            Scene::Street => Box::new(street::Street::new(seed)),
            Scene::River => Box::new(river::River::new(seed)),
            Scene::Tokyo => Box::new(tokyo::Tokyo::new(seed)),
            Scene::Towers => Box::new(towers::Towers::new(seed)),
            Scene::Landing => Box::new(landing::Landing::new(seed)),
            Scene::Airport => Box::new(airport::Airport::new(seed)),
            Scene::Traffic => Box::new(traffic::Traffic::new(seed)),
        }
    }
}

pub const MAX_LIGHTS: usize = 1024;
pub const MAX_SHAPES: usize = 8192;

pub trait SceneWorld {
    /// Passed to the scene shader as `Ue`.
    fn scene_params(&self) -> [f32; 4];
    fn set_keep_clock_corner_clear(&mut self, on: bool);
    fn update(&mut self, dt: f32, aspect: f32);
    fn lights(&self) -> &[GpuBokeh];
    fn shapes(&self) -> &[GpuShape];
    /// The first this many shapes are opaque (drawn far to near), the rest additive.
    fn opaque_shape_count(&self) -> usize {
        0
    }
}

/// Collects one frame's lights and shapes, culling what is off screen
/// (and, with the neon clock on, keeping its corner free of street lights).
pub struct Emitter {
    pub lights: Vec<GpuBokeh>,
    pub shapes: Vec<GpuShape>,
    pub aspect: f32,
    pub keep_clock_corner_clear: bool,
    max_lights: usize,
}

impl Emitter {
    pub fn new() -> Self {
        Self::with_max(512)
    }
    pub fn with_max(max_lights: usize) -> Self {
        Emitter {
            lights: Vec::with_capacity(max_lights),
            shapes: Vec::with_capacity(1024),
            aspect: 16.0 / 9.0,
            keep_clock_corner_clear: false,
            max_lights,
        }
    }

    pub fn begin(&mut self) {
        self.lights.clear();
        self.shapes.clear();
    }

    pub fn light(&mut self, x: f32, y: f32, r: f32, intensity: f32, color: Vec3, seed: f32) {
        if intensity <= 0.004 || r <= 0.001 || self.lights.len() >= self.max_lights { return; }
        if !(x > -r && x < self.aspect + r && y > -r && y < 1.0 + r) { return; }
        if self.keep_clock_corner_clear && x > self.aspect - 0.62 && y < 0.33 { return; }
        self.lights.push(GpuBokeh { a: [x, y, r, intensity], b: [color.x, color.y, color.z, seed] });
    }

    pub fn shape(&mut self, s: GpuShape) {
        if self.shapes.len() >= MAX_SHAPES || s.c[3] <= 0.002 { return; }
        self.shapes.push(s);
    }
}
