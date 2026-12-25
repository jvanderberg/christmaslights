pub mod extract;
pub mod solve;
#[cfg(not(target_arch = "wasm32"))]
pub mod synth;
pub mod types;

use wasm_bindgen::prelude::*;
use crate::extract::ViewExtractorCore;
use crate::solve::solve_multiview_3d;
use crate::types::{ExtractConfig, SolveConfig, ViewDetections};

#[wasm_bindgen]
pub struct WasmViewExtractor {
    inner: ViewExtractorCore,
}

#[wasm_bindgen]
impl WasmViewExtractor {
    #[wasm_bindgen(constructor)]
    pub fn new(config_json: &str) -> Result<WasmViewExtractor, JsValue> {
        let cfg: ExtractConfig = serde_json::from_str(config_json)
            .map_err(|e| JsValue::from_str(&format!("Invalid ExtractConfig: {}", e)))?;
        Ok(Self {
            inner: ViewExtractorCore::new(cfg),
        })
    }

    pub fn push_sync_frame(&mut self, t_sec: f64, rgba: &[u8]) {
        self.inner.push_sync_frame(t_sec, rgba);
    }

    pub fn set_sync_series(
        &mut self,
        ts: &[f64],
        r: &[f64],
        g: &[f64],
        b: &[f64],
        g_hi: &[f64],
        b_hi: &[f64],
    ) {
        self.inner.set_sync_series(ts, r, g, b, g_hi, b_hi);
    }

    pub fn is_frame_needed(&self, fi: usize) -> bool {
        self.inner.is_frame_needed(fi)
    }

    pub fn finalize_sync(&mut self) -> String {
        let res = self.inner.finalize_sync();
        serde_json::to_string(&res).unwrap_or_else(|e| format!("{{\"ok\":false,\"error\":\"{}\"}}", e))
    }

    pub fn sweep_frame_start(&self) -> usize {
        self.inner.sweep_frame_range().0
    }

    pub fn sweep_frame_end(&self) -> usize {
        self.inner.sweep_frame_range().1
    }

    pub fn set_roi_from_sync_frames(
        &mut self,
        pre_g: &[u8],
        mid_g: &[u8],
        pre_b: &[u8],
        mid_b: &[u8],
    ) {
        self.inner.set_roi_from_sync_frames(pre_g, mid_g, pre_b, mid_b);
    }

    pub fn push_sweep_frame(&mut self, frame_idx: usize, rgba: &[u8]) {
        self.inner.push_sweep_frame(frame_idx, rgba);
    }

    pub fn drain_recent_points(&mut self) -> String {
        let pts = self.inner.drain_recent_points();
        serde_json::to_string(&pts).unwrap_or_else(|_| "[]".into())
    }

    pub fn snapshot_view(&self) -> String {
        let res = self.inner.snapshot_view();
        serde_json::to_string(&res).unwrap_or_else(|e| format!("{{\"error\":\"{}\"}}", e))
    }

    pub fn finalize_view(&mut self) -> String {
        let res = self.inner.finalize_view();
        serde_json::to_string(&res).unwrap_or_else(|e| format!("{{\"error\":\"{}\"}}", e))
    }
}

#[wasm_bindgen]
pub fn solve_3d_json(views_json: &str, config_json: &str) -> String {
    let views: Vec<ViewDetections> = match serde_json::from_str(views_json) {
        Ok(v) => v,
        Err(e) => return format!("{{\"ok\":false,\"error\":\"Invalid views JSON: {}\"}}", e),
    };
    let cfg: SolveConfig = serde_json::from_str(config_json).unwrap_or_default();
    let res = solve_multiview_3d(&views, &cfg);
    serde_json::to_string(&res).unwrap_or_else(|e| format!("{{\"ok\":false,\"error\":\"{}\"}}", e))
}
