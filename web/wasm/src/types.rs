use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatternMode {
    SequentialWhite,
    RgbMultiplex,
}

impl Default for PatternMode {
    fn default() -> Self {
        PatternMode::SequentialWhite
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractConfig {
    pub name: String,
    pub width: usize,
    pub height: usize,
    pub num_leds: usize,
    #[serde(default)]
    pub pattern: PatternMode,
    #[serde(default = "default_step_ms")]
    pub nominal_step_ms: f64,
}

fn default_step_ms() -> f64 {
    120.3
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncResult {
    pub ok: bool,
    pub error: Option<String>,
    pub warnings: Vec<String>,
    pub sync_mode: String,
    pub green_start_idx: Option<usize>,
    pub green_end_idx: Option<usize>,
    pub blue_start_idx: Option<usize>,
    pub blue_end_idx: Option<usize>,
    pub t_sweep_start: f64,
    pub t_sweep_end: f64,
    pub t_step: f64,
    pub green_peak: f64,
    pub blue_peak: f64,
    pub frame_count: usize,
    pub duration_sec: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Detection2D {
    pub led: usize,
    pub u: f64,
    pub v: f64,
    pub peak: f64,
    pub second: f64,
    pub snr: f64,
    pub spread: f64,
    pub n_frames: usize,
    pub valid: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewDetections {
    pub name: String,
    pub width: usize,
    pub height: usize,
    pub t_sweep_start: f64,
    pub t_sweep_end: f64,
    pub t_step: f64,
    pub found_count: usize,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub detections: Vec<Detection2D>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SolveConfig {
    #[serde(default = "default_true")]
    pub auto_trim: bool,
    pub override_num_leds: Option<usize>,
}

fn default_true() -> bool {
    true
}

impl Default for SolveConfig {
    fn default() -> Self {
        Self {
            auto_trim: true,
            override_num_leds: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Led3D {
    pub i: usize,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub ix: i8,
    pub iy: i8,
    pub iz: i8,
    pub angle: u8,
    pub height: u8,
    pub radius: u8,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Camera3D {
    pub index: usize,
    pub name: String,
    pub pos: [f64; 3],
    pub azimuth_deg: f64,
    pub used_leds: usize,
    pub median_err_px: f64,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverageCounts {
    pub triangulated: usize,
    pub single_view_ray: usize,
    pub interpolated: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SolveResult {
    pub ok: bool,
    pub error: Option<String>,
    pub warnings: Vec<String>,
    pub fallback_tier: String,
    pub num_leds: usize,
    pub focal_length_px: f64,
    pub equiv_35mm_mm: f64,
    pub reproj_median_px: f64,
    pub reproj_p95_px: f64,
    pub counts: CoverageCounts,
    pub cameras: Vec<Camera3D>,
    pub leds: Vec<Led3D>,
}
