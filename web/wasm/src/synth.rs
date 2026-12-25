//! Synthetic 3D Christmas tree + living room video simulator & Sim(3) accuracy evaluator.
//!
//! Models:
//! - Spiral LED string with 3D branch randomness + optional floor lead-in & dead bulbs
//! - Volumetric 3D tree occlusion (opaque trunk + procedural bough/needle density pockets)
//! - Living room background with configurable contrast, sunlit high-contrast window edge,
//!   slow auto-exposure / cloud drift, sensor noise
//! - Softly reflective hardwood floor (mirror reflection across z = z_floor) & back/side wall bounce
//! - Per-frame handheld camera shake (rotational / pixel tremor)
//! - Exact Green/Blue sync flashes & Sequential White or RGB 3x Multiplex sweeps at arbitrary FPS
//! - Umeyama Sim(3) Procrustes alignment comparing reconstructed 3D points against ground-truth actuals

use nalgebra::{Matrix3, Vector2, Vector3};
use crate::extract::ViewExtractorCore;
use crate::solve::solve_multiview_3d;
use crate::types::{ExtractConfig, PatternMode, SolveConfig, SolveResult, ViewDetections};

#[derive(Clone, Debug)]
pub struct CameraSpec {
    /// Horizontal angle around tree in degrees
    pub azimuth_deg: f64,
    /// Camera height in tree coordinates (tree spans z in [-0.82 .. +0.95], floor at -1.0)
    pub height_z: f64,
    /// Horizontal distance from tree axis
    pub distance: f64,
    /// Vertical focal length as multiple of image height (e.g. 0.58 ~ 21mm equiv, 0.78 ~ 28mm)
    pub focal_rel_h: f64,
    /// Slight camera roll around optical axis in degrees (handheld tilt)
    pub roll_deg: f64,
    /// Video frame rate (e.g. 24.0, 30.0, 60.0)
    pub fps: f64,
    /// Optional mild VFR jitter fraction (e.g. 0.03)
    pub vfr_jitter: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrapeStyle {
    SpiralUp,
    SpiralDown,
    VerticalZigZag,
}

#[derive(Clone, Debug)]
pub struct SimConfig {
    pub seed: u64,
    pub num_real_leds: usize,
    /// Total sweep slots (e.g. num_real_leds + 15 to test auto-trim of dark tail)
    pub sweep_num_leds: usize,
    pub pattern: PatternMode,
    pub drape: DrapeStyle,
    /// Tree cone base radius relative to half-height (0.36 = skinny pencil tree, 0.68 = wide spruce)
    pub tree_base_radius: f64,
    pub step_ms: f64,
    /// Frame dimensions (upright portrait, e.g. 270x480 or 360x640)
    pub width: usize,
    pub height: usize,
    /// LED brightness contrast (0.0 = dim LEDs / washed-out exposure, 1.0 = vivid LEDs)
    pub contrast: f64,
    /// Room interior wall brightness (0.0 = dark evening ~18, 1.0 = bright sunlit white wall ~215)
    pub wall_brightness: f64,
    /// 3D room window brightness (0.0 = night/blinds shut, 1.0 = clipped 255 blown-out daylight)
    pub window_brightness: f64,
    /// 0.0 = transparent wireframe tree, 1.0 = very dense evergreen blocking most back-side LEDs
    pub tree_density: f64,
    /// Hardwood floor specular reflection strength (0.0 .. 0.6)
    pub floor_reflectivity: f64,
    /// Soft diffuse wall bounce strength (0.0 .. 0.4)
    pub wall_reflectivity: f64,
    /// Handheld camera shake amplitude in pixels at working resolution (e.g. 0.0 .. 3.0)
    pub shake_px: f64,
    /// Slow ambient exposure / cloud brightness drift amplitude (0.0 .. 0.25)
    pub ae_drift: f64,
    /// Per-pixel sensor noise sigma (0..8)
    pub noise_sigma: f64,
    /// Fraction of physically dead LEDs that never turn on (0.0 .. 0.15)
    pub dead_fraction: f64,
    /// Include floor lead-in cord (LEDs 0..4 lying on floor)
    pub floor_lead_in: bool,
    pub cameras: Vec<CameraSpec>,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            seed: 42,
            num_real_leds: 180,
            sweep_num_leds: 180,
            pattern: PatternMode::SequentialWhite,
            drape: DrapeStyle::SpiralUp,
            tree_base_radius: 0.56,
            step_ms: 120.0,
            width: 270,
            height: 480,
            contrast: 0.75,
            wall_brightness: 0.30,
            window_brightness: 0.75,
            tree_density: 0.60,
            floor_reflectivity: 0.30,
            wall_reflectivity: 0.14,
            shake_px: 1.2,
            ae_drift: 0.06,
            noise_sigma: 2.0,
            dead_fraction: 0.0,
            floor_lead_in: false,
            cameras: vec![
                CameraSpec { azimuth_deg: 0.0,   height_z: -0.28, distance: 1.98, focal_rel_h: 0.60, roll_deg: -2.0, fps: 24.0, vfr_jitter: 0.0 },
                CameraSpec { azimuth_deg: 76.0,  height_z:  0.42, distance: 2.90, focal_rel_h: 0.70, roll_deg:  2.5, fps: 24.0, vfr_jitter: 0.0 },
                CameraSpec { azimuth_deg: 196.0, height_z:  0.08, distance: 2.35, focal_rel_h: 0.65, roll_deg: -1.5, fps: 24.0, vfr_jitter: 0.0 },
                CameraSpec { azimuth_deg: -74.0, height_z: -0.15, distance: 2.68, focal_rel_h: 0.62, roll_deg:  1.8, fps: 24.0, vfr_jitter: 0.0 },
            ],
        }
    }
}

pub struct GroundTruth {
    pub leds: Vec<Vector3<f64>>,
    pub dead: Vec<bool>,
    pub z_floor: f64,
    pub z_base: f64,
    pub z_top: f64,
    pub base_radius: f64,
    boughs: Vec<Bough>,
}

struct Bough {
    center: Vector3<f64>,
    inv_rx2: f64,
    inv_ry2: f64,
    inv_rz2: f64,
    density: f64,
}

#[derive(Clone, Debug)]
pub struct EvalMetrics {
    pub tier: String,
    pub expected_leds: usize,
    pub solved_leds: usize,
    pub triangulated: usize,
    pub single_view_ray: usize,
    pub interpolated: usize,
    pub reproj_median_px: f64,
    /// Median 3D error as fraction of tree height (e.g. 0.01 = 1% of height = 21mm on 7ft tree)
    pub err_3d_median_pct: f64,
    /// 95th percentile 3D error (% of tree height)
    pub err_3d_p95_pct: f64,
    /// Median 3D error on triangulated LEDs only (% of tree height)
    pub err_tri_median_pct: f64,
    /// Max 3D error across all LEDs (% of tree height)
    pub err_3d_max_pct: f64,
    /// Equivalent median 3D error in millimeters on a 2130mm (7 ft) tree
    pub err_3d_median_mm: f64,
    /// Mean camera azimuth alignment error in degrees
    pub cam_az_err_deg: f64,
    /// Per-view detection summary (strict count, visibility fraction)
    pub view_found: Vec<usize>,
}

struct SimRng(u64);
impl SimRng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E3779B97F4A7C15).max(1))
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn f01(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64)
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.f01()
    }
    fn normal(&mut self) -> f64 {
        let u1 = self.f01().max(1e-12);
        let u2 = self.f01();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }
}

/// Generate a realistic Christmas tree LED string (spiral up, spiral down, or vertical zig-zag)
/// with correlated 3D branch randomness, randomized cone width, & 3D foliage boughs.
pub fn generate_ground_truth(cfg: &SimConfig) -> GroundTruth {
    let mut rng = SimRng::new(cfg.seed);
    let z_floor = -1.0;
    let z_base = -0.82;
    let z_top = 0.94;
    let base_radius = cfg.tree_base_radius.clamp(0.30, 0.72);

    let n = cfg.num_real_leds;
    let lead_n = if cfg.floor_lead_in && n > 20 { 5 } else { 0 };
    let tree_n = n - lead_n;
    let turns = (tree_n as f64 / 28.0).clamp(6.0, 18.0);
    let zig_lobes = (tree_n as f64 / 24.0).clamp(5.0, 14.0).round();

    let mut leds = Vec::with_capacity(n);
    let mut dead = vec![false; n];

    // Floor lead-in cord walking from power strip to tree base
    for i in 0..lead_n {
        let frac = i as f64 / lead_n as f64;
        let x = (base_radius + 0.18) * (1.0 - frac) + base_radius * frac;
        let y = 0.20 * (1.0 - frac);
        let z = z_floor + 0.02 + 0.12 * frac * frac;
        leds.push(Vector3::new(x, y, z));
    }

    // Correlated 3D branch randomness (low-pass random walk + per-bulb jitter)
    let mut r_walk = 0.0f64;
    let mut z_walk = 0.0f64;
    let mut a_walk = 0.0f64;
    for k in 0..tree_n {
        let u = k as f64 / (tree_n.saturating_sub(1).max(1) as f64);
        let (h_frac, theta_nom) = match cfg.drape {
            DrapeStyle::SpiralUp => {
                let hf = 1.0 - (1.0 - u).powf(0.72);
                (hf, turns * std::f64::consts::TAU * u)
            }
            DrapeStyle::SpiralDown => {
                let hf = (1.0 - u).powf(0.72);
                (hf, turns * std::f64::consts::TAU * u)
            }
            DrapeStyle::VerticalZigZag => {
                // Up-and-down vertical columns marching around the circumference
                let phase = u * zig_lobes;
                let lobe_i = phase.floor();
                let frac = phase - lobe_i;
                let hf = if (lobe_i as usize) % 2 == 0 { frac } else { 1.0 - frac };
                let az = (lobe_i + 0.5 * frac) / zig_lobes * std::f64::consts::TAU;
                (hf, az)
            }
        };
        let z_nom = z_base + h_frac * (z_top - z_base);
        let r_cone = base_radius * (1.0 - h_frac).powf(0.92) + 0.03;

        r_walk = 0.80 * r_walk + 0.035 * rng.normal();
        z_walk = 0.80 * z_walk + 0.020 * rng.normal();
        a_walk = 0.80 * a_walk + 0.070 * rng.normal();

        let theta = theta_nom + a_walk + 0.05 * rng.normal();
        let r = (r_cone * (0.86 + 0.14 * rng.f01()) + r_walk).clamp(0.02, base_radius * 1.12);
        let z = (z_nom + z_walk + 0.015 * rng.normal()).clamp(z_base - 0.04, z_top + 0.03);
        leds.push(Vector3::new(r * theta.cos(), r * theta.sin(), z));
    }

    // Optional dead pixels (skip endpoints so auto-trim count stays deterministic)
    if cfg.dead_fraction > 0.0 && n > 10 {
        for i in 3..(n - 3) {
            if rng.f01() < cfg.dead_fraction {
                dead[i] = true;
            }
        }
    }

    // Procedural 3D foliage bough ellipsoids creating realistic occlusion & needle gaps
    let mut boughs = Vec::with_capacity(220);
    for _ in 0..220 {
        let h = rng.f01();
        let z = z_base + h * (z_top - z_base);
        let r_cone = base_radius * (1.0 - h).powf(0.92) + 0.03;
        let ang = rng.range(0.0, std::f64::consts::TAU);
        let rad = r_cone * rng.range(0.15, 0.88);
        let rx = (r_cone * rng.range(0.22, 0.42)).max(0.06);
        let ry = (r_cone * rng.range(0.22, 0.42)).max(0.06);
        let rz = rng.range(0.06, 0.14);
        boughs.push(Bough {
            center: Vector3::new(rad * ang.cos(), rad * ang.sin(), z),
            inv_rx2: 1.0 / (rx * rx),
            inv_ry2: 1.0 / (ry * ry),
            inv_rz2: 1.0 / (rz * rz),
            density: rng.range(0.65, 1.45),
        });
    }

    GroundTruth {
        leds,
        dead,
        z_floor,
        z_base,
        z_top,
        base_radius,
        boughs,
    }
}

struct SimCamera {
    pos: Vector3<f64>,
    r_w2c: Matrix3<f64>,
    f_px: f64,
    cx: f64,
    cy: f64,
}

impl SimCamera {
    fn from_spec(spec: &CameraSpec, w: usize, h: usize) -> Self {
        let az = spec.azimuth_deg.to_radians();
        // Match TreeMap3D convention: az = 0 sits on -Y looking toward +Y
        let pos = Vector3::new(spec.distance * az.sin(), -spec.distance * az.cos(), spec.height_z);
        let target = Vector3::new(0.0, 0.0, 0.02);
        let forward = (target - pos).normalize();
        let world_up = Vector3::new(0.0, 0.0, 1.0);
        let right0 = forward.cross(&world_up).normalize();
        let down0 = forward.cross(&right0).normalize(); // image +v points down
        let roll = spec.roll_deg.to_radians();
        let (sr, cr) = (roll.sin(), roll.cos());
        let right = right0 * cr + down0 * sr;
        let cam_down = -right0 * sr + down0 * cr;
        let r_w2c = Matrix3::from_rows(&[
            right.transpose(),
            cam_down.transpose(),
            forward.transpose(),
        ]);
        Self {
            pos,
            r_w2c,
            f_px: spec.focal_rel_h * (h as f64),
            cx: w as f64 * 0.5,
            cy: h as f64 * 0.5,
        }
    }

    fn project(&self, p_world: &Vector3<f64>) -> Option<(f64, f64, f64)> {
        let pc = self.r_w2c * (p_world - self.pos);
        if pc.z <= 0.1 {
            return None;
        }
        let u = self.f_px * (pc.x / pc.z) + self.cx;
        let v = self.f_px * (pc.y / pc.z) + self.cy;
        Some((u, v, pc.z))
    }
}

/// Ray-march optical transmission T in [0..1] from camera to LED through the 3D evergreen canopy.
/// Models opaque trunk + volumetric foliage boughs + random needle-gap pockets so front LEDs
/// shine clearly, mid-depth LEDs dim through needles, and back-side LEDs are mostly blocked.
fn compute_tree_transmission(gt: &GroundTruth, cam_pos: &Vector3<f64>, led_pos: &Vector3<f64>, tree_density: f64) -> f64 {
    if tree_density <= 1e-4 {
        return 1.0;
    }
    let dir = led_pos - cam_pos;
    let dist = dir.norm();
    if dist < 1e-4 {
        return 1.0;
    }
    let steps = 28usize;
    let ds = dist / steps as f64;
    let mut tau = 0.0f64;

    // March from near the tree up to just in front of the LED (t in 0.45..0.96)
    for s in 12..27 {
        let t = (s as f64 + 0.5) / steps as f64;
        let p = cam_pos + dir * t;
        if p.z < gt.z_base - 0.03 || p.z > gt.z_top + 0.03 {
            continue;
        }
        let h = ((p.z - gt.z_base) / (gt.z_top - gt.z_base)).clamp(0.0, 1.0);
        let r_xy = p.x.hypot(p.y);
        let r_cone = gt.base_radius * (1.0 - h).powf(0.92) + 0.04;
        if r_xy > r_cone * 1.08 {
            continue;
        }
        // Opaque central wooden trunk blocks rays directly behind it
        let r_trunk = 0.065 * (1.0 - 0.7 * h);
        if r_xy < r_trunk {
            return 0.0;
        }

        // Smooth inner foliage core density + bough clumping
        let depth_in = ((r_cone - r_xy) / r_cone.max(0.05)).clamp(0.0, 1.0);
        let mut local = 1.6 * depth_in;
        for b in &gt.boughs {
            let dx = p.x - b.center.x;
            let dy = p.y - b.center.y;
            let dz = p.z - b.center.z;
            let q = dx * dx * b.inv_rx2 + dy * dy * b.inv_ry2 + dz * dz * b.inv_rz2;
            if q < 1.0 {
                local += b.density * (1.0 - q);
            }
        }
        tau += local * ds * (4.2 * tree_density);
    }

    (-tau).exp().clamp(0.0, 1.0)
}

/// Surface tag per background pixel so floor/wall reflections never shine through the tree!
/// 0 = wall/window, 1 = hardwood floor, 2 = evergreen tree canopy
struct RoomBackdrop {
    rgb: Vec<u8>,
    surface: Vec<u8>,
}

/// Pre-render a 3D living-room backdrop (4 walls at x=+/-2.4, y=+/-2.4, hardwood floor at z=z_floor,
/// 3D world-space sunlit bay & side windows with dark mullions that move naturally across camera angles,
/// and the dark evergreen tree silhouette) at working resolution.
fn render_room_background(
    gt: &GroundTruth,
    cam: &SimCamera,
    w: usize,
    h: usize,
    contrast: f64,
    wall_brightness: f64,
    window_brightness: f64,
) -> RoomBackdrop {
    let mut bg = vec![0u8; w * h * 3];
    let mut surface = vec![0u8; w * h];

    let wb = wall_brightness.clamp(0.0, 1.0);
    let winb = window_brightness.clamp(0.0, 1.0);
    let amb = (1.0 - contrast).clamp(0.05, 0.92);
    let wall_r = 16.0 + 195.0 * wb;
    let wall_g = 14.0 + 186.0 * wb;
    let wall_b = 12.0 + 170.0 * wb;
    let win_l = 18.0 + 237.0 * winb;

    // Precompute tree cone silhouette bounding per scanline
    let mut tree_u_lo = vec![w as f64; h];
    let mut tree_u_hi = vec![-1.0f64; h];
    for hi in 0..80 {
        let hf = hi as f64 / 79.0;
        let z = gt.z_base + hf * (gt.z_top - gt.z_base);
        let rc = gt.base_radius * (1.0 - hf).powf(0.92) + 0.03;
        for ai in 0..24 {
            let ang = ai as f64 * std::f64::consts::TAU / 24.0;
            if let Some((u, v, _)) = cam.project(&Vector3::new(rc * ang.cos(), rc * ang.sin(), z)) {
                let vi = v.round() as i32;
                if vi >= 0 && vi < h as i32 {
                    let y = vi as usize;
                    if u < tree_u_lo[y] { tree_u_lo[y] = u; }
                    if u > tree_u_hi[y] { tree_u_hi[y] = u; }
                }
            }
        }
    }

    // Ray-cast each pixel into the 3D room box (walls at +/-2.65, floor at z_floor, ceiling at +1.85)
    let room_half = 2.65f64;
    let z_ceil = 1.85f64;
    let r_c2w = cam.r_w2c.transpose();
    let inv_f = 1.0 / cam.f_px;

    for y in 0..h {
        let dy = (y as f64 - cam.cy) * inv_f;
        for x in 0..w {
            let xf = x as f64;
            // Fast path: evergreen tree canopy occludes walls/windows behind it
            if xf >= tree_u_lo[y] && xf <= tree_u_hi[y] {
                let tex = 0.82 + 0.36 * (((x * 13 + y * 29) % 17) as f64 / 16.0);
                let tree_amb = 12.0 + 48.0 * (0.45 * wb + 0.35 * amb + 0.20 * winb);
                let p = (y * w + x) * 3;
                bg[p] = (tree_amb * 0.56 * tex).clamp(0.0, 240.0) as u8;
                bg[p + 1] = (tree_amb * 0.84 * tex).clamp(0.0, 240.0) as u8;
                bg[p + 2] = (tree_amb * 0.50 * tex).clamp(0.0, 240.0) as u8;
                surface[y * w + x] = 2u8;
                continue;
            }

            let dx = (xf - cam.cx) * inv_f;
            let ray = (r_c2w * Vector3::new(dx, dy, 1.0)).normalize();

            // Intersect ray with 6 planes of the 3D room box
            let mut t_hit = 1e9f64;
            let mut hit_face = 0u8; // 0=+Y, 1=-Y, 2=+X, 3=-X, 4=floor, 5=ceil
            if ray.y > 1e-5 {
                let t = (room_half - cam.pos.y) / ray.y;
                if t > 0.05 && t < t_hit { t_hit = t; hit_face = 0; }
            } else if ray.y < -1e-5 {
                let t = (-room_half - cam.pos.y) / ray.y;
                if t > 0.05 && t < t_hit { t_hit = t; hit_face = 1; }
            }
            if ray.x > 1e-5 {
                let t = (room_half - cam.pos.x) / ray.x;
                if t > 0.05 && t < t_hit { t_hit = t; hit_face = 2; }
            } else if ray.x < -1e-5 {
                let t = (-room_half - cam.pos.x) / ray.x;
                if t > 0.05 && t < t_hit { t_hit = t; hit_face = 3; }
            }
            if ray.z < -1e-5 {
                let t = (gt.z_floor - cam.pos.z) / ray.z;
                if t > 0.05 && t < t_hit { t_hit = t; hit_face = 4; }
            } else if ray.z > 1e-5 {
                let t = (z_ceil - cam.pos.z) / ray.z;
                if t > 0.05 && t < t_hit { t_hit = t; hit_face = 5; }
            }

            let hp = cam.pos + ray * t_hit;
            let mut surf = 0u8;
            let (mut r, mut g, mut b);

            if hit_face == 4 {
                // Hardwood floor planks in 3D world space
                surf = 1u8;
                let px = (hp.x * 4.5).floor() as i32;
                let py = (hp.y * 1.4).floor() as i32;
                let plank = if ((px + py) & 1) == 0 { 1.0 } else { 0.89 };
                let fl_scale = 0.68 + 0.14 * winb;
                r = wall_r * fl_scale * plank;
                g = wall_g * fl_scale * 0.78 * plank;
                b = wall_b * fl_scale * 0.56 * plank;
            } else if hit_face == 5 {
                // Ceiling
                r = wall_r * 1.05;
                g = wall_g * 1.05;
                b = wall_b * 1.04;
            } else {
                // Wall with gentle height shading
                let shade = match hit_face {
                    0 => 1.02,
                    1 => 0.90,
                    2 => 0.96,
                    _ => 0.86,
                } * (0.86 + 0.22 * ((hp.z - gt.z_floor) / (z_ceil - gt.z_floor)).clamp(0.0, 1.0));
                r = wall_r * shade;
                g = wall_g * shade;
                b = wall_b * shade;

                // 3D Bay Window on +Y wall (behind tree from az=0!) & Side Window on +X wall
                let in_bay_win = hit_face == 0 && hp.x.abs() <= 1.25 && hp.z >= -0.45 && hp.z <= 1.10;
                let in_side_win = hit_face == 2 && hp.y.abs() <= 0.90 && hp.z >= -0.40 && hp.z <= 1.05;
                if in_bay_win || in_side_win {
                    let u_win = if in_bay_win { hp.x } else { hp.y };
                    let u_lim = if in_bay_win { 1.25 } else { 0.90 };
                    let on_mullion = (u_win.abs() < 0.045)
                        || ((u_win.abs() - u_lim).abs() < 0.06)
                        || ((hp.z - 0.32).abs() < 0.045)
                        || ((hp.z - (-0.42)).abs() < 0.05)
                        || ((hp.z - 1.06).abs() < 0.05);
                    if on_mullion {
                        // Dark wooden window trim creates brutal high-contrast edges next to 255 daylight!
                        r = 14.0 + 30.0 * wb;
                        g = 11.0 + 24.0 * wb;
                        b = 9.0 + 18.0 * wb;
                    } else {
                        r = win_l * 0.97;
                        g = win_l * 0.99;
                        b = (win_l * 1.03).min(255.0);
                    }
                }
            }

            surface[y * w + x] = surf;
            let p = (y * w + x) * 3;
            bg[p] = r.clamp(0.0, 255.0) as u8;
            bg[p + 1] = g.clamp(0.0, 255.0) as u8;
            bg[p + 2] = b.clamp(0.0, 255.0) as u8;
        }
    }
    RoomBackdrop { rgb: bg, surface }
}

/// Add a Gaussian light splat (in-place additive saturating) to an RGBA frame buffer,
/// optionally masked to a specific room surface (e.g. wall=0 or floor=1) so reflections
/// behind the tree cannot shine straight through solid foliage.
fn add_gaussian_splat(
    rgba: &mut [u8],
    w: usize,
    h: usize,
    cx: f64,
    cy: f64,
    sigma: f64,
    r_amp: f64,
    g_amp: f64,
    b_amp: f64,
    surface_mask: Option<(&[u8], u8, i32, i32)>,
) {
    let rad = (sigma * 3.2).ceil() as i32;
    let x0 = (cx.floor() as i32 - rad).max(0) as usize;
    let x1 = (cx.ceil() as i32 + rad).min(w as i32 - 1).max(0) as usize;
    let y0 = (cy.floor() as i32 - rad).max(0) as usize;
    let y1 = (cy.ceil() as i32 + rad).min(h as i32 - 1).max(0) as usize;
    if x0 > x1 || y0 > y1 {
        return;
    }
    let inv2s2 = 1.0 / (2.0 * sigma * sigma);
    for y in y0..=y1 {
        let dy = y as f64 - cy;
        let dy2 = dy * dy;
        for x in x0..=x1 {
            if let Some((surf, allowed, isx, isy)) = surface_mask {
                let sy = (y as i32 - isy).clamp(0, h as i32 - 1) as usize;
                let sx = (x as i32 - isx).clamp(0, w as i32 - 1) as usize;
                if surf[sy * w + sx] != allowed {
                    continue;
                }
            }
            let dx = x as f64 - cx;
            let k = (-(dx * dx + dy2) * inv2s2).exp();
            if k < 0.015 {
                continue;
            }
            let p = (y * w + x) * 4;
            rgba[p] = (rgba[p] as f64 + r_amp * k).min(255.0) as u8;
            rgba[p + 1] = (rgba[p + 1] as f64 + g_amp * k).min(255.0) as u8;
            rgba[p + 2] = (rgba[p + 2] as f64 + b_amp * k).min(255.0) as u8;
        }
    }
}

/// Render a full synthetic calibration video for one camera, optionally streaming every frame
/// to a callback (for MP4 encoding) while also feeding `ViewExtractorCore` directly.
pub fn render_and_extract_view<F>(
    gt: &GroundTruth,
    cfg: &SimConfig,
    cam_idx: usize,
    mut on_frame: Option<F>,
) -> ViewDetections
where
    F: FnMut(usize, f64, &[u8]),
{
    let spec = &cfg.cameras[cam_idx];
    let w = cfg.width;
    let h = cfg.height;
    let cam = SimCamera::from_spec(spec, w, h);
    let backdrop = render_room_background(
        gt,
        &cam,
        w,
        h,
        cfg.contrast,
        cfg.wall_brightness,
        cfg.window_brightness,
    );
    let bg_rgb = &backdrop.rgb;
    let bg_surf = &backdrop.surface;

    // Precompute per-LED projection, volumetric tree transmission, floor mirror reflection, and wall bounce
    let n_real = gt.leds.len();
    let mut led_proj: Vec<Option<(f64, f64, f64)>> = Vec::with_capacity(n_real);
    let mut led_trans: Vec<f64> = Vec::with_capacity(n_real);
    let mut led_floor_refl: Vec<Option<(f64, f64, f64)>> = Vec::with_capacity(n_real);
    let mut led_wall_refl: Vec<Option<(f64, f64, f64)>> = Vec::with_capacity(n_real);

    // Back wall plane sits behind the tree relative to this camera
    let cam_fwd = (Vector3::new(0.0, 0.0, 0.0) - cam.pos).normalize();
    let wall_dist_behind = 1.15;

    for i in 0..n_real {
        let p = gt.leds[i];
        let proj = cam.project(&p);
        let trans = if gt.dead[i] {
            0.0
        } else {
            compute_tree_transmission(gt, &cam.pos, &p, cfg.tree_density)
        };
        led_proj.push(proj);
        led_trans.push(trans);

        // Floor specular mirror reflection across z = z_floor (stronger for lower branches!)
        let height_above_floor = (p.z - gt.z_floor).max(0.05);
        let floor_p = Vector3::new(p.x, p.y, 2.0 * gt.z_floor - p.z);
        let floor_atten = (0.38 / (height_above_floor + 0.25)).min(1.0);
        led_floor_refl.push(
            cam.project(&floor_p)
                .map(|(u, v, _)| (u, v, floor_atten)),
        );

        // Soft back/side wall reflection projected outward from tree onto nearby room walls
        let radial = Vector3::new(p.x, p.y, 0.0);
        let radial_dir = if radial.norm() > 1e-4 {
            radial.normalize()
        } else {
            cam_fwd
        };
        let wall_p = p + radial_dir * 0.95 + cam_fwd * wall_dist_behind;
        let wall_atten = 0.55;
        led_wall_refl.push(cam.project(&wall_p).map(|(u, v, _)| (u, v, wall_atten)));
    }

    // Build exact frame timestamps for the full calibration timeline:
    // 0.8s pre-dark -> 0.8s GREEN -> 0.515s dark -> sweep -> 0.515s dark -> 0.8s BLUE -> 0.6s post-dark
    let slots = match cfg.pattern {
        PatternMode::SequentialWhite => cfg.sweep_num_leds,
        PatternMode::RgbMultiplex => (cfg.sweep_num_leds + 2) / 3,
    };
    let t_step = cfg.step_ms / 1000.0;
    let t_green_on = 0.80;
    let t_green_off = 1.60;
    let t_sweep_start = t_green_off + 0.515;
    let t_sweep_end = t_sweep_start + slots as f64 * t_step;
    let t_blue_on = t_sweep_end + 0.515;
    let t_blue_off = t_blue_on + 0.80;
    let t_total = t_blue_off + 0.60;

    let mut rng = SimRng::new(cfg.seed ^ ((cam_idx as u64 + 1).wrapping_mul(0x517CC1B727220A95)));
    let mut ts = Vec::new();
    let mut t = 0.0f64;
    let dt_nom = 1.0 / spec.fps;
    while t <= t_total {
        ts.push(t);
        let jitter = if spec.vfr_jitter > 0.0 {
            1.0 + rng.range(-spec.vfr_jitter, spec.vfr_jitter)
        } else {
            1.0
        };
        t += dt_nom * jitter;
    }

    // Helper to synthesize RGBA frame `fi` at time `t_sec` into `rgba`
    let led_base_amp = 155.0 + 135.0 * cfg.contrast;
    let led_sigma = (w as f64 / 150.0).clamp(1.6, 2.8);
    let floor_sigma = led_sigma * 2.1;
    let wall_sigma = led_sigma * 5.0;

    let render_frame = |fi: usize, t_sec: f64, rgba: &mut [u8]| {
        // Handheld micro camera tremor (smooth low-freq sway + small high-freq jitter)
        let sx = cfg.shake_px
            * (0.65 * (t_sec * 2.3 + cam_idx as f64).sin() + 0.35 * (t_sec * 7.1 + fi as f64 * 0.7).cos());
        let sy = cfg.shake_px
            * (0.65 * (t_sec * 1.9 + cam_idx as f64 * 2.0).cos() + 0.35 * (t_sec * 6.3 + fi as f64 * 0.5).sin());
        let isx = sx.round() as i32;
        let isy = sy.round() as i32;

        // Slow cloud / auto-exposure brightness drift across clip
        let ae_mult = 1.0 + cfg.ae_drift * (t_sec * 0.28 + cam_idx as f64).sin();

        // Fast deterministic per-frame noise state
        let mut frng = SimRng::new(cfg.seed ^ ((cam_idx as u64) << 32) ^ (fi as u64 + 17));

        for y in 0..h {
            let src_y = (y as i32 - isy).clamp(0, h as i32 - 1) as usize;
            for x in 0..w {
                let src_x = (x as i32 - isx).clamp(0, w as i32 - 1) as usize;
                let sp = (src_y * w + src_x) * 3;
                let dp = (y * w + x) * 4;
                let n = if cfg.noise_sigma > 0.0 {
                    // Fast cheap triangular noise approx
                    (frng.f01() + frng.f01() - 1.0) * cfg.noise_sigma * 1.7
                } else {
                    0.0
                };
                rgba[dp] = (bg_rgb[sp] as f64 * ae_mult + n).clamp(0.0, 255.0) as u8;
                rgba[dp + 1] = (bg_rgb[sp + 1] as f64 * ae_mult + n).clamp(0.0, 255.0) as u8;
                rgba[dp + 2] = (bg_rgb[sp + 2] as f64 * ae_mult + n).clamp(0.0, 255.0) as u8;
                rgba[dp + 3] = 255;
            }
        }

        // Determine active LEDs at t_sec
        if t_sec >= t_green_on && t_sec <= t_green_off {
            // GREEN sync flash: all visible LEDs green + soft ambient green room bounce
            let room_g = 12.0 * (cfg.floor_reflectivity + cfg.wall_reflectivity);
            for p in rgba.chunks_exact_mut(4) {
                p[1] = (p[1] as f64 + room_g).min(255.0) as u8;
            }
            for i in 0..n_real {
                let tr = led_trans[i];
                if tr < 0.04 {
                    continue;
                }
                if let Some((u, v, _)) = led_proj[i] {
                    add_gaussian_splat(rgba, w, h, u + sx, v + sy, led_sigma, 0.0, 145.0 * tr, 0.0, None);
                }
            }
        } else if t_sec >= t_blue_on && t_sec <= t_blue_off {
            // BLUE sync flash: all visible LEDs blue + soft ambient blue room bounce
            let room_b = 14.0 * (cfg.floor_reflectivity + cfg.wall_reflectivity);
            for p in rgba.chunks_exact_mut(4) {
                p[2] = (p[2] as f64 + room_b).min(255.0) as u8;
            }
            for i in 0..n_real {
                let tr = led_trans[i];
                if tr < 0.04 {
                    continue;
                }
                if let Some((u, v, _)) = led_proj[i] {
                    add_gaussian_splat(rgba, w, h, u + sx, v + sy, led_sigma, 0.0, 0.0, 165.0 * tr, None);
                }
            }
        } else if t_sec >= t_sweep_start && t_sec < t_sweep_end {
            let slot = ((t_sec - t_sweep_start) / t_step).floor() as usize;
            let mut active: Vec<(usize, (f64, f64, f64))> = Vec::with_capacity(3);
            match cfg.pattern {
                PatternMode::SequentialWhite => {
                    if slot < n_real {
                        active.push((slot, (1.0, 1.0, 1.0)));
                    }
                }
                PatternMode::RgbMultiplex => {
                    if slot < n_real {
                        active.push((slot, (1.0, 0.06, 0.04)));
                    }
                    if slot + slots < n_real {
                        active.push((slot + slots, (0.05, 1.0, 0.06)));
                    }
                    if slot + 2 * slots < n_real {
                        active.push((slot + 2 * slots, (0.04, 0.07, 1.0)));
                    }
                }
            }

            for (led_i, (cr, cg, cb)) in active {
                if gt.dead[led_i] {
                    continue;
                }
                let tr = led_trans[led_i];
                // Direct LED glow (if not fully blocked by tree)
                if tr > 0.02 {
                    if let Some((u, v, _)) = led_proj[led_i] {
                        let a = led_base_amp * tr;
                        add_gaussian_splat(rgba, w, h, u + sx, v + sy, led_sigma, a * cr, a * cg, a * cb, None);
                    }
                }
                // Softly reflective hardwood floor mirror reflection (masked strictly to exposed floor pixels!)
                if cfg.floor_reflectivity > 0.01 {
                    if let Some((fu, fv, atten)) = led_floor_refl[led_i] {
                        let fa = led_base_amp * cfg.floor_reflectivity * atten;
                        add_gaussian_splat(
                            rgba,
                            w,
                            h,
                            fu + sx,
                            fv + sy,
                            floor_sigma,
                            fa * cr,
                            fa * cg,
                            fa * cb,
                            Some((bg_surf, 1u8, isx, isy)),
                        );
                    }
                }
                // Soft diffuse wall reflection (masked strictly to exposed wall pixels — never shines through tree!)
                if cfg.wall_reflectivity > 0.01 {
                    if let Some((wu, wv, atten)) = led_wall_refl[led_i] {
                        let wa = led_base_amp * cfg.wall_reflectivity * atten;
                        add_gaussian_splat(
                            rgba,
                            w,
                            h,
                            wu + sx,
                            wv + sy,
                            wall_sigma,
                            wa * cr,
                            wa * cg,
                            wa * cb,
                            Some((bg_surf, 0u8, isx, isy)),
                        );
                    }
                }
            }
        }
    };

    let ext_cfg = ExtractConfig {
        name: format!("synth_cam_{}", cam_idx),
        width: w,
        height: h,
        num_leds: cfg.sweep_num_leds,
        pattern: cfg.pattern,
        nominal_step_ms: cfg.step_ms,
    };
    let mut extractor = ViewExtractorCore::new(ext_cfg);
    let mut frame_buf = vec![0u8; w * h * 4];

    // Pass 1: Fast sync telemetry. When no video-export callback is attached, downsample to 1/3
    // stride (~6-8 fps) on coarse frames and full FPS near sync edges (matches browser Pass 1)
    // while keeping 100% accuracy and making Monte Carlo sweeps 3x faster!
    let coarse_stride = if on_frame.is_some() {
        1usize
    } else {
        (spec.fps / 8.0).round().max(1.0) as usize
    };
    let mut last_sync_frame = vec![0u8; w * h * 4];
    for (fi, &t_sec) in ts.iter().enumerate() {
        let near_edge = (t_sec >= t_green_on - 0.35 && t_sec <= t_green_off + 0.35)
            || (t_sec >= t_blue_on - 0.35 && t_sec <= t_blue_off + 0.35);
        if on_frame.is_some() || near_edge || fi % coarse_stride == 0 || fi == 0 {
            render_frame(fi, t_sec, &mut frame_buf);
            if on_frame.is_none() {
                last_sync_frame.copy_from_slice(&frame_buf);
            }
            extractor.push_sync_frame(t_sec, &frame_buf);
            if let Some(ref mut cb) = on_frame {
                cb(fi, t_sec, &frame_buf);
            }
        } else {
            extractor.push_sync_frame(t_sec, &last_sync_frame);
        }
    }

    let sync = extractor.finalize_sync();
    assert!(
        sync.ok,
        "Synthetic cam {} failed sync lock: {:?}",
        cam_idx, sync.error
    );

    // Build ROI from exact sync frames
    let mut pre_g = vec![0u8; w * h * 4];
    let mut mid_g = vec![0u8; w * h * 4];
    let mut pre_b = vec![0u8; w * h * 4];
    let mut mid_b = vec![0u8; w * h * 4];
    if let (Some(ga), Some(gb)) = (sync.green_start_idx, sync.green_end_idx) {
        let pg = ga.saturating_sub((spec.fps * 0.25).round() as usize);
        let mg = (ga + gb) / 2;
        render_frame(pg, ts[pg], &mut pre_g);
        render_frame(mg, ts[mg], &mut mid_g);
    }
    if let (Some(ba), Some(bb)) = (sync.blue_start_idx, sync.blue_end_idx) {
        let pb = ba.saturating_sub((spec.fps * 0.25).round() as usize);
        let mb = (ba + bb) / 2;
        render_frame(pb, ts[pb], &mut pre_b);
        render_frame(mb, ts[mb], &mut mid_b);
    }
    extractor.set_roi_from_sync_frames(&pre_g, &mid_g, &pre_b, &mid_b);

    // Pass 2: Stream only needed sweep frames into ViewExtractorCore
    let (slo, shi) = extractor.sweep_frame_range();
    for fi in slo..=shi.min(ts.len() - 1) {
        if !extractor.is_frame_needed(fi) {
            continue;
        }
        render_frame(fi, ts[fi], &mut frame_buf);
        extractor.push_sweep_frame(fi, &frame_buf);
    }

    extractor.finalize_view()
}

/// Umeyama Sim(3) Procrustes alignment: find (s, R, t) minimizing sum || s*R*src[i] + t - dst[i] ||^2.
fn align_sim3_umeyama(src: &[Vector3<f64>], dst: &[Vector3<f64>]) -> (f64, Matrix3<f64>, Vector3<f64>) {
    let n = src.len().min(dst.len());
    assert!(n >= 3);
    let nf = n as f64;
    let mu_s: Vector3<f64> = src[..n].iter().sum::<Vector3<f64>>() / nf;
    let mu_d: Vector3<f64> = dst[..n].iter().sum::<Vector3<f64>>() / nf;

    let mut sigma_s2 = 0.0f64;
    let mut cov = Matrix3::<f64>::zeros();
    for i in 0..n {
        let ps = src[i] - mu_s;
        let pd = dst[i] - mu_d;
        sigma_s2 += ps.norm_squared();
        cov += pd * ps.transpose();
    }
    sigma_s2 /= nf;
    cov /= nf;

    let svd = cov.svd(true, true);
    let u = svd.u.unwrap();
    let vt = svd.v_t.unwrap();
    let mut d_mat = Matrix3::<f64>::identity();
    if (u * vt).determinant() < 0.0 {
        d_mat[(2, 2)] = -1.0;
    }
    let r = u * d_mat * vt;
    let trace_ds = svd.singular_values[0] * d_mat[(0, 0)]
        + svd.singular_values[1] * d_mat[(1, 1)]
        + svd.singular_values[2] * d_mat[(2, 2)];
    let scale = if sigma_s2 > 1e-12 { trace_ds / sigma_s2 } else { 1.0 };
    let t = mu_d - scale * (r * mu_s);
    (scale, r, t)
}

fn percentile_f64(vals: &[f64], p: f64) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut v = vals.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let idx = ((p / 100.0) * (v.len() - 1) as f64).round() as usize;
    v[idx.min(v.len() - 1)]
}

/// Run the entire synthetic pipeline (generate actuals -> render videos -> extract 2D -> solve 3D -> score).
pub fn run_synthetic_benchmark(cfg: &SimConfig) -> (GroundTruth, SolveResult, EvalMetrics) {
    let gt = generate_ground_truth(cfg);
    let mut views = Vec::with_capacity(cfg.cameras.len());
    for ci in 0..cfg.cameras.len() {
        let v = render_and_extract_view::<fn(usize, f64, &[u8])>(&gt, cfg, ci, None);
        views.push(v);
    }
    let view_found: Vec<usize> = views.iter().map(|v| v.found_count).collect();
    let solve_cfg = SolveConfig {
        auto_trim: true,
        override_num_leds: None,
    };
    let res = solve_multiview_3d(&views, &solve_cfg);

    let tree_height = gt.z_top - gt.z_base;
    let n_cmp = res.leds.len().min(gt.leds.len());
    let mut src_pts = Vec::with_capacity(n_cmp);
    let mut dst_pts = Vec::with_capacity(n_cmp);
    for i in 0..n_cmp {
        let l = &res.leds[i];
        src_pts.push(Vector3::new(l.x, l.y, l.z));
        dst_pts.push(gt.leds[i]);
    }

    let mut tri_src = Vec::new();
    let mut tri_dst = Vec::new();
    for i in 0..n_cmp {
        if res.leds[i].source.starts_with("triangulated") {
            tri_src.push(src_pts[i]);
            tri_dst.push(dst_pts[i]);
        }
    }

    let (scale, rot, trans) = if tri_src.len() >= 10 {
        align_sim3_umeyama(&tri_src, &tri_dst)
    } else if n_cmp >= 3 {
        align_sim3_umeyama(&src_pts, &dst_pts)
    } else {
        (1.0, Matrix3::identity(), Vector3::zeros())
    };

    let mut all_errs_pct = Vec::with_capacity(n_cmp);
    let mut tri_errs_pct = Vec::new();
    for i in 0..n_cmp {
        let pred = scale * (rot * src_pts[i]) + trans;
        let err_pct = (pred - dst_pts[i]).norm() / tree_height * 100.0;
        all_errs_pct.push(err_pct);
        if res.leds[i].source.starts_with("triangulated") {
            tri_errs_pct.push(err_pct);
        }
    }

    // Measure relative camera azimuth error (comparing solved delta-azimuths against ground truth)
    let mut az_errs = Vec::new();
    if res.cameras.len() == cfg.cameras.len() && res.cameras.len() >= 2 {
        let gt_az0 = cfg.cameras[0].azimuth_deg;
        let sol_az0 = res.cameras[0].azimuth_deg;
        for c in 1..res.cameras.len() {
            if !res.cameras[c].active {
                continue;
            }
            let d_gt = wrap_deg(cfg.cameras[c].azimuth_deg - gt_az0);
            let d_sol = wrap_deg(res.cameras[c].azimuth_deg - sol_az0);
            // Allow global mirror-azimuth sign flip if handedness differed (check both signs)
            let e1 = wrap_deg(d_sol - d_gt).abs();
            let e2 = wrap_deg(-d_sol - d_gt).abs();
            az_errs.push(e1.min(e2));
        }
    }
    let cam_az_err_deg = if az_errs.is_empty() {
        0.0
    } else {
        az_errs.iter().sum::<f64>() / az_errs.len() as f64
    };

    let med_pct = percentile_f64(&all_errs_pct, 50.0);
    let p95_pct = percentile_f64(&all_errs_pct, 95.0);
    let max_pct = all_errs_pct.iter().copied().fold(0.0f64, f64::max);
    let tri_med_pct = percentile_f64(&tri_errs_pct, 50.0);

    let metrics = EvalMetrics {
        tier: res.fallback_tier.clone(),
        expected_leds: cfg.num_real_leds,
        solved_leds: res.num_leds,
        triangulated: res.counts.triangulated,
        single_view_ray: res.counts.single_view_ray,
        interpolated: res.counts.interpolated,
        reproj_median_px: res.reproj_median_px,
        err_3d_median_pct: med_pct,
        err_3d_p95_pct: p95_pct,
        err_tri_median_pct: tri_med_pct,
        err_3d_max_pct: max_pct,
        err_3d_median_mm: med_pct / 100.0 * 2130.0,
        cam_az_err_deg,
        view_found,
    };

    let _ = Vector2::<f64>::zeros();
    (gt, res, metrics)
}

/// Generate a randomized stress-test configuration (3 or 4 views, uneven/clustered angles
/// such as 20/45/45/70 deg gaps, varied heights/distances/FPS, density, contrast, reflections, shake).
pub fn random_sim_config(seed: u64, pattern: PatternMode) -> SimConfig {
    let mut rng = SimRng::new(seed ^ 0xA5A5_5A5A_1234_5678);
    let n_cams = if rng.f01() < 0.45 { 3 } else { 4 };
    let num_real = (120 + (rng.next_u64() % 61) as usize) / 3 * 3; // 120..180 divisible by 3
    let tail = if rng.f01() < 0.4 {
        ((rng.next_u64() % 18) as usize / 3) * 3 + 3
    } else {
        0
    };

    // Build uneven camera angles: mix of corner-tree arcs (total span 110..200 deg with 20..75 deg gaps)
    // and full-room uneven arcs (total span 210..310 deg)
    let corner_mode = rng.f01() < 0.5;
    let mut azs = vec![0.0f64];
    let mut cur_az = 0.0f64;
    for k in 1..n_cams {
        let gap = if corner_mode {
            // Significant angle deviation: e.g. 20°, 45°, 70°
            if k == 1 && n_cams == 4 && rng.f01() < 0.5 {
                rng.range(20.0, 38.0)
            } else {
                rng.range(38.0, 78.0)
            }
        } else {
            rng.range(45.0, 125.0)
        };
        cur_az += gap;
        // Wrap cleanly to [-180, 180]
        let mut a = cur_az % 360.0;
        if a > 180.0 {
            a -= 360.0;
        }
        azs.push(a);
    }

    let fps_choices = [20.0, 24.0, 25.0, 30.0, 48.0];
    let shared_f = rng.range(0.56, 0.74);
    let mut cameras = Vec::with_capacity(n_cams);
    for &az in &azs {
        let fps = fps_choices[(rng.next_u64() as usize) % fps_choices.len()];
        cameras.push(CameraSpec {
            azimuth_deg: az,
            height_z: rng.range(-0.35, 0.45),
            distance: rng.range(1.90, 2.95),
            focal_rel_h: shared_f * rng.range(0.96, 1.04),
            roll_deg: rng.range(-3.0, 3.0),
            fps,
            vfr_jitter: rng.range(0.0, 0.03),
        });
    }

    let drape = match rng.next_u64() % 3 {
        0 => DrapeStyle::SpiralUp,
        1 => DrapeStyle::SpiralDown,
        _ => DrapeStyle::VerticalZigZag,
    };

    SimConfig {
        seed,
        num_real_leds: num_real,
        sweep_num_leds: num_real + tail,
        pattern,
        drape,
        tree_base_radius: rng.range(0.36, 0.68),
        step_ms: rng.range(95.0, 135.0),
        width: 216,
        height: 384,
        contrast: rng.range(0.28, 0.90),
        wall_brightness: rng.range(0.05, 0.85),
        window_brightness: rng.range(0.05, 1.00),
        tree_density: rng.range(0.25, 0.84),
        floor_reflectivity: rng.range(0.05, 0.44),
        wall_reflectivity: rng.range(0.05, 0.24),
        shake_px: if rng.f01() < 0.30 { 0.0 } else { rng.range(0.4, 2.2) },
        ae_drift: rng.range(0.0, 0.14),
        noise_sigma: rng.range(1.0, 3.2),
        dead_fraction: if rng.f01() < 0.5 { rng.range(0.01, 0.05) } else { 0.0 },
        floor_lead_in: rng.f01() < 0.35,
        cameras,
    }
}

fn wrap_deg(mut d: f64) -> f64 {
    while d > 180.0 {
        d -= 360.0;
    }
    while d < -180.0 {
        d += 360.0;
    }
    d
}
