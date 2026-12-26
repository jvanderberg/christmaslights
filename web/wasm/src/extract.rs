use crate::types::{Detection2D, ExtractConfig, PatternMode, SyncResult, ViewDetections};

struct SlotTarget {
    slot: usize,
    frame_idxs: Vec<usize>,
    bg_prev: usize,
    bg_next: usize,
}

pub struct ViewExtractorCore {
    cfg: ExtractConfig,
    // Pass 1: tiny sync telemetry per frame
    sync_ts: Vec<f64>,
    r_mean: Vec<f64>,
    g_mean: Vec<f64>,
    b_mean: Vec<f64>,
    g_hi: Vec<f64>,
    b_hi: Vec<f64>,
    sync_result: Option<SyncResult>,

    // ROI mask at working resolution (W x H)
    roi: Vec<u8>,

    // Pass 2: dynamic FPS-independent ring buffer & reusable scratch buffers
    channels: usize, // 1 for SequentialWhite, 3 for RgbMultiplex
    ring_cap: usize,
    targets: Vec<SlotTarget>,
    needed_frames: Vec<u8>,
    next_ptr: usize,
    ring_data: Vec<Vec<u8>>,
    ring_fi: Vec<Option<usize>>,
    diff: Vec<f32>,
    bg_scratch: Vec<u8>,
    bg_tmp: Vec<u8>,
    bg_max: Vec<u8>,
    tmp_blur: Vec<f32>,
    blur: Vec<f32>,
    f_diff: Vec<f32>,
    f_blur: Vec<f32>,
    detections: Vec<Option<Detection2D>>,
    recent_leds: Vec<usize>,
    emitted_up_to: usize,
    clean_peaks: Vec<f32>,
    found_count: usize,
    warnings: Vec<String>,
}

impl ViewExtractorCore {
    pub fn new(cfg: ExtractConfig) -> Self {
        let channels = match cfg.pattern {
            PatternMode::SequentialWhite => 1,
            PatternMode::RgbMultiplex => 3,
        };
        let npix = cfg.width * cfg.height;
        Self {
            cfg,
            sync_ts: Vec::with_capacity(2400),
            r_mean: Vec::with_capacity(2400),
            g_mean: Vec::with_capacity(2400),
            b_mean: Vec::with_capacity(2400),
            g_hi: Vec::with_capacity(2400),
            b_hi: Vec::with_capacity(2400),
            sync_result: None,
            roi: vec![1u8; npix],
            channels,
            ring_cap: 32,
            targets: Vec::new(),
            needed_frames: Vec::new(),
            next_ptr: 0,
            ring_data: Vec::new(),
            ring_fi: vec![None; 32],
            diff: Vec::new(),
            bg_scratch: Vec::new(),
            bg_tmp: Vec::new(),
            bg_max: Vec::new(),
            tmp_blur: Vec::new(),
            blur: Vec::new(),
            f_diff: Vec::new(),
            f_blur: Vec::new(),
            detections: Vec::new(),
            recent_leds: Vec::new(),
            emitted_up_to: 0,
            clean_peaks: Vec::with_capacity(256),
            found_count: 0,
            warnings: Vec::new(),
        }
    }

    pub fn num_slots(&self) -> usize {
        match self.cfg.pattern {
            PatternMode::SequentialWhite => self.cfg.num_leds,
            PatternMode::RgbMultiplex => (self.cfg.num_leds + 2) / 3,
        }
    }

    /// Pass 1 fast path: directly load precomputed per-frame sync telemetry series
    /// (avoids copying thousands of RGBA buffers across JS <-> WASM).
    pub fn set_sync_series(
        &mut self,
        ts: &[f64],
        r: &[f64],
        g: &[f64],
        b: &[f64],
        g_hi: &[f64],
        b_hi: &[f64],
    ) {
        let n = ts
            .len()
            .min(r.len())
            .min(g.len())
            .min(b.len())
            .min(g_hi.len())
            .min(b_hi.len());
        self.sync_ts.clear();
        self.r_mean.clear();
        self.g_mean.clear();
        self.b_mean.clear();
        self.g_hi.clear();
        self.b_hi.clear();
        self.sync_ts.extend_from_slice(&ts[..n]);
        self.r_mean.extend_from_slice(&r[..n]);
        self.g_mean.extend_from_slice(&g[..n]);
        self.b_mean.extend_from_slice(&b[..n]);
        self.g_hi.extend_from_slice(&g_hi[..n]);
        self.b_hi.extend_from_slice(&b_hi[..n]);
    }

    pub fn is_frame_needed(&self, fi: usize) -> bool {
        self.needed_frames.get(fi).copied().unwrap_or(0) != 0
    }

    /// Pass 1: feed a tiny downscaled RGBA frame (e.g. 160x284) to measure green/blue sync signals.
    pub fn push_sync_frame(&mut self, t_sec: f64, rgba: &[u8]) {
        let npix = rgba.len() / 4;
        if npix == 0 {
            return;
        }
        let mut rs: u64 = 0;
        let mut gs: u64 = 0;
        let mut bs: u64 = 0;
        let mut g_exc_hi: u64 = 0;
        let mut b_exc_hi: u64 = 0;

        for px in rgba.chunks_exact(4) {
            let r = px[0] as i32;
            let g = px[1] as i32;
            let b = px[2] as i32;
            rs += r as u64;
            gs += g as u64;
            bs += b as u64;
            let ge = g - r.max(b);
            if ge > 18 {
                g_exc_hi += (ge - 18) as u64;
            }
            let be = b - r.max(g);
            if be > 18 {
                b_exc_hi += (be - 18) as u64;
            }
        }
        let f = npix as f64;
        self.sync_ts.push(t_sec);
        self.r_mean.push(rs as f64 / f);
        self.g_mean.push(gs as f64 / f);
        self.b_mean.push(bs as f64 / f);
        self.g_hi.push(g_exc_hi as f64 / f);
        self.b_hi.push(b_exc_hi as f64 / f);
    }

    pub fn finalize_sync(&mut self) -> SyncResult {
        let n = self.sync_ts.len();
        if n < 20 {
            let res = SyncResult {
                ok: false,
                error: Some(format!(
                    "{}: video too short ({} frames). Record the full green-to-blue calibration sweep.",
                    self.cfg.name, n
                )),
                warnings: vec![],
                sync_mode: "failed".into(),
                green_start_idx: None,
                green_end_idx: None,
                blue_start_idx: None,
                blue_end_idx: None,
                t_sweep_start: 0.0,
                t_sweep_end: 0.0,
                t_step: 0.0,
                green_peak: 0.0,
                blue_peak: 0.0,
                frame_count: n,
                duration_sec: 0.0,
            };
            self.sync_result = Some(res.clone());
            return res;
        }

        let duration = self.sync_ts[n - 1] - self.sync_ts[0];
        let r_med = median_f64(&self.r_mean);
        let g_med = median_f64(&self.g_mean);
        let b_med = median_f64(&self.b_mean);
        let g_hi_med = median_f64(&self.g_hi);
        let b_hi_med = median_f64(&self.b_hi);

        let mut g_score = vec![0.0f64; n];
        let mut b_score = vec![0.0f64; n];
        let mut g_hi_score = vec![0.0f64; n];
        let mut b_hi_score = vec![0.0f64; n];
        let mut g_max = 0.0f64;
        let mut b_max = 0.0f64;
        let mut g_hi_max = 0.0f64;
        let mut b_hi_max = 0.0f64;

        for i in 0..n {
            let dr = self.r_mean[i] - r_med;
            let dg = self.g_mean[i] - g_med;
            let db = self.b_mean[i] - b_med;
            g_score[i] = dg - dr.max(db);
            b_score[i] = db - dr.max(dg);
            g_hi_score[i] = (self.g_hi[i] - g_hi_med).max(0.0);
            b_hi_score[i] = (self.b_hi[i] - b_hi_med).max(0.0);
            g_max = g_max.max(g_score[i]);
            b_max = b_max.max(b_score[i]);
            g_hi_max = g_hi_max.max(g_hi_score[i]);
            b_hi_max = b_hi_max.max(b_hi_score[i]);
        }

        // Combine mean-channel excess runs with spatial-highlight excess runs (helps in bright sunlit rooms)
        // Require at least 2 frames AND >= 0.12s duration so sync locking works across 10–240 fps & VFR.
        let mut g_runs = find_runs_timed(&g_score, &self.sync_ts, (0.35 * g_max).max(1.2), 2, 0.12);
        if g_runs.is_empty() && g_hi_max > 0.15 {
            g_runs = find_runs_timed(&g_hi_score, &self.sync_ts, (0.35 * g_hi_max).max(0.08), 2, 0.12);
        }
        let mut b_runs = find_runs_timed(&b_score, &self.sync_ts, (0.35 * b_max).max(1.2), 2, 0.12);
        if b_runs.is_empty() && b_hi_max > 0.15 {
            b_runs = find_runs_timed(&b_hi_score, &self.sync_ts, (0.35 * b_hi_max).max(0.08), 2, 0.12);
        }

        let slots = self.num_slots();
        let expected_sweep = slots as f64 * (self.cfg.nominal_step_ms / 1000.0);
        let expected_gap = expected_sweep + 1.03; // 0.515s dark gap on each side

        // Primary: matched GREEN -> BLUE pair within generous tolerance of expected sweep length
        let mut best: Option<(usize, usize, usize, usize, f64, f64)> = None;
        let mut best_err = 1e9f64;
        for &(ga, gb) in &g_runs {
            for &(ba, bb) in &b_runs {
                if ba <= gb {
                    continue;
                }
                let t_g_off = 0.5 * (self.sync_ts[gb] + self.sync_ts[(gb + 1).min(n - 1)]);
                let t_b_on = 0.5 * (self.sync_ts[ba.saturating_sub(1)] + self.sync_ts[ba]);
                let dt = t_b_on - t_g_off;
                if dt > expected_gap * 0.65 && dt < expected_gap * 1.45 {
                    let err = (dt - expected_gap).abs();
                    if err < best_err {
                        best_err = err;
                        best = Some((ga, gb, ba, bb, t_g_off, t_b_on));
                    }
                }
            }
        }

        // Auto-infer fallback: if a clear GREEN -> BLUE pair exists with a different sweep length
        // (e.g. user left Max LEDs = 500 while filming a 200-LED tree), lock onto it and infer LED count!
        let mut inferred_pair: Option<(usize, usize, usize, usize, f64, f64, usize)> = None;
        if best.is_none() && !g_runs.is_empty() && !b_runs.is_empty() {
            let step_s = (self.cfg.nominal_step_ms / 1000.0).max(0.02);
            let mut best_dt = 0.0f64;
            for &(ga, gb) in &g_runs {
                for &(ba, bb) in &b_runs {
                    if ba <= gb {
                        continue;
                    }
                    let t_g_off = 0.5 * (self.sync_ts[gb] + self.sync_ts[(gb + 1).min(n - 1)]);
                    let t_b_on = 0.5 * (self.sync_ts[ba.saturating_sub(1)] + self.sync_ts[ba]);
                    let dt = t_b_on - t_g_off;
                    if dt >= 2.5 && dt > best_dt {
                        let sweep_dur = (dt - 1.03).max(0.5);
                        let est_slots = (sweep_dur / step_s).round().clamp(10.0, 2000.0) as usize;
                        best_dt = dt;
                        inferred_pair = Some((ga, gb, ba, bb, t_g_off, t_b_on, est_slots));
                    }
                }
            }
        }

        let res = if let Some((ga, gb, ba, bb, t_g_off, t_b_on)) = best {
            let t_start = t_g_off + 0.515;
            let t_end = t_b_on - 0.515;
            let t_step = (t_end - t_start) / slots as f64;
            SyncResult {
                ok: true,
                error: None,
                warnings: vec![],
                sync_mode: "green_blue".into(),
                green_start_idx: Some(ga),
                green_end_idx: Some(gb),
                blue_start_idx: Some(ba),
                blue_end_idx: Some(bb),
                t_sweep_start: t_start,
                t_sweep_end: t_end,
                t_step,
                green_peak: g_max,
                blue_peak: b_max,
                frame_count: n,
                duration_sec: duration,
            }
        } else if let Some((ga, gb, ba, bb, t_g_off, t_b_on, est_slots)) = inferred_pair {
            let prev_leds = self.cfg.num_leds;
            let inferred_leds = match self.cfg.pattern {
                PatternMode::SequentialWhite => est_slots,
                PatternMode::RgbMultiplex => est_slots * 3,
            };
            self.cfg.num_leds = inferred_leds;
            let t_start = t_g_off + 0.515;
            let t_end = t_b_on - 0.515;
            let t_step = (t_end - t_start) / est_slots as f64;
            let w = format!(
                "{}: sweep duration {:.1}s implies ~{} LEDs (configured Max LEDs was {}) — auto-adjusted.",
                self.cfg.name,
                t_end - t_start,
                inferred_leds,
                prev_leds
            );
            self.warnings.push(w.clone());
            SyncResult {
                ok: true,
                error: None,
                warnings: vec![w],
                sync_mode: "green_blue_auto".into(),
                green_start_idx: Some(ga),
                green_end_idx: Some(gb),
                blue_start_idx: Some(ba),
                blue_end_idx: Some(bb),
                t_sweep_start: t_start,
                t_sweep_end: t_end,
                t_step,
                green_peak: g_max,
                blue_peak: b_max,
                frame_count: n,
                duration_sec: duration,
            }
        } else if let Some(&(ga, gb)) = g_runs.iter().find(|&&(_, gb)| {
            let t_g_off = self.sync_ts[gb];
            (self.sync_ts[n - 1] - t_g_off) > expected_sweep * 0.5
        }) {
            // Fallback A: GREEN only (clip cut off before blue end flash)
            let t_g_off = 0.5 * (self.sync_ts[gb] + self.sync_ts[(gb + 1).min(n - 1)]);
            let t_start = t_g_off + 0.515;
            let t_step = self.cfg.nominal_step_ms / 1000.0;
            let t_end = t_start + slots as f64 * t_step;
            let w = format!(
                "{}: found GREEN start flash at {:.1}s but no matching BLUE end flash — estimating timing at {:.1}ms/step.",
                self.cfg.name, self.sync_ts[ga], self.cfg.nominal_step_ms
            );
            self.warnings.push(w.clone());
            SyncResult {
                ok: true,
                error: None,
                warnings: vec![w],
                sync_mode: "green_only_fallback".into(),
                green_start_idx: Some(ga),
                green_end_idx: Some(gb),
                blue_start_idx: None,
                blue_end_idx: None,
                t_sweep_start: t_start,
                t_sweep_end: t_end,
                t_step,
                green_peak: g_max,
                blue_peak: b_max,
                frame_count: n,
                duration_sec: duration,
            }
        } else if let Some(&(ba, bb)) = b_runs.iter().find(|&&(ba, _)| {
            (self.sync_ts[ba] - self.sync_ts[0]) > expected_sweep * 0.5
        }) {
            // Fallback B: BLUE only (recording started slightly after green flash)
            let t_b_on = 0.5 * (self.sync_ts[ba.saturating_sub(1)] + self.sync_ts[ba]);
            let t_end = t_b_on - 0.515;
            let t_step = self.cfg.nominal_step_ms / 1000.0;
            let t_start = t_end - slots as f64 * t_step;
            let w = format!(
                "{}: found BLUE end flash at {:.1}s but no GREEN start flash — back-calculating start at {:.1}ms/step.",
                self.cfg.name, self.sync_ts[ba], self.cfg.nominal_step_ms
            );
            self.warnings.push(w.clone());
            SyncResult {
                ok: true,
                error: None,
                warnings: vec![w],
                sync_mode: "blue_only_fallback".into(),
                green_start_idx: None,
                green_end_idx: None,
                blue_start_idx: Some(ba),
                blue_end_idx: Some(bb),
                t_sweep_start: t_start,
                t_sweep_end: t_end,
                t_step,
                green_peak: g_max,
                blue_peak: b_max,
                frame_count: n,
                duration_sec: duration,
            }
        } else {
            SyncResult {
                ok: false,
                error: Some(format!(
                    "{}: could not detect green start or blue end sync flashes (duration {:.1}s, green peak {:.1}, blue peak {:.1}). Check that the calibration firmware was running and both flashes are in frame.",
                    self.cfg.name, duration, g_max, b_max
                )),
                warnings: vec![],
                sync_mode: "failed".into(),
                green_start_idx: None,
                green_end_idx: None,
                blue_start_idx: None,
                blue_end_idx: None,
                t_sweep_start: 0.0,
                t_sweep_end: 0.0,
                t_step: 0.0,
                green_peak: g_max,
                blue_peak: b_max,
                frame_count: n,
                duration_sec: duration,
            }
        };

        if res.ok {
            self.prepare_sweep(&res);
        }
        self.sync_result = Some(res.clone());
        res
    }

    fn prepare_sweep(&mut self, sync: &SyncResult) {
        let slots = self.num_slots();
        let n = self.sync_ts.len();
        self.targets.clear();
        self.targets.reserve(slots);

        // Timestamp-based local background offset (~2 LED steps away, clamped to 180–450 ms)
        // so background subtraction behaves identically at 15, 24, 30, 60, 120+ fps and VFR.
        let bg_dt = (2.0 * sync.t_step).clamp(0.18, 0.45);
        let mut max_span = 16usize;

        for slot in 0..slots {
            let t0 = sync.t_sweep_start + (slot as f64 + 0.22) * sync.t_step;
            let t1 = sync.t_sweep_start + (slot as f64 + 0.78) * sync.t_step;
            let mut idxs: Vec<usize> = self
                .sync_ts
                .iter()
                .enumerate()
                .filter_map(|(i, &t)| if t >= t0 && t <= t1 { Some(i) } else { None })
                .collect();
            if idxs.is_empty() {
                let tc = sync.t_sweep_start + (slot as f64 + 0.50) * sync.t_step;
                if tc >= self.sync_ts[0] - 0.1 && tc <= self.sync_ts[n - 1] + 0.1 {
                    let best_i = self
                        .sync_ts
                        .iter()
                        .enumerate()
                        .min_by(|a, b| {
                            (a.1 - tc)
                                .abs()
                                .partial_cmp(&(b.1 - tc).abs())
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                        .map(|p| p.0)
                        .unwrap_or(0);
                    idxs.push(best_i);
                }
            }
            if idxs.is_empty() {
                self.targets.push(SlotTarget {
                    slot,
                    frame_idxs: vec![],
                    bg_prev: 0,
                    bg_next: 0,
                });
                continue;
            }
            let first_fi = idxs[0];
            let last_fi = *idxs.last().unwrap();
            let mid_fi = idxs[idxs.len() / 2];
            let t_mid = self.sync_ts[mid_fi];

            let mut bg_prev = nearest_frame_idx(&self.sync_ts, t_mid - bg_dt);
            if bg_prev >= first_fi && first_fi > 0 {
                bg_prev = first_fi - 1;
            }
            let mut bg_next = nearest_frame_idx(&self.sync_ts, t_mid + bg_dt);
            if bg_next <= last_fi && last_fi + 1 < n {
                bg_next = last_fi + 1;
            }
            max_span = max_span.max(bg_next.saturating_sub(bg_prev));
            self.targets.push(SlotTarget {
                slot,
                frame_idxs: idxs,
                bg_prev,
                bg_next,
            });
        }

        let npix = self.cfg.width * self.cfg.height;
        let frame_len = npix * self.channels;
        // Mark exact frames needed by any LED slot or local background so the caller can skip
        // expensive GPU->CPU canvas readbacks on all transition / unused frames.
        self.needed_frames = vec![0u8; n];
        for t in &self.targets {
            if t.frame_idxs.is_empty() {
                continue;
            }
            if t.bg_prev < n {
                self.needed_frames[t.bg_prev] = 1;
            }
            if t.bg_next < n {
                self.needed_frames[t.bg_next] = 1;
            }
            for &fi in &t.frame_idxs {
                if fi < n {
                    self.needed_frames[fi] = 1;
                }
            }
        }
        // Dynamically size ring buffer to fit full bg_prev..bg_next span across any FPS (capped safely for RAM)
        self.ring_cap = (max_span + 6).clamp(32, 96);
        self.ring_data = (0..self.ring_cap).map(|_| vec![0u8; frame_len]).collect();
        self.ring_fi = vec![None; self.ring_cap];
        self.diff = vec![0.0f32; npix];
        self.bg_scratch = vec![0u8; frame_len];
        self.bg_tmp = vec![0u8; frame_len];
        self.bg_max = vec![0u8; frame_len];
        self.tmp_blur = vec![0.0f32; npix];
        self.blur = vec![0.0f32; npix];
        self.f_diff = vec![0.0f32; npix];
        self.f_blur = vec![0.0f32; npix];
        self.detections = vec![None; self.cfg.num_leds];
        self.recent_leds.clear();
        self.emitted_up_to = 0;
        self.clean_peaks.clear();
        self.next_ptr = 0;
        self.found_count = 0;
    }

    pub fn sweep_frame_range(&self) -> (usize, usize) {
        let mut lo = usize::MAX;
        let mut hi = 0usize;
        for t in &self.targets {
            if !t.frame_idxs.is_empty() {
                lo = lo.min(t.bg_prev);
                hi = hi.max(t.bg_next);
            }
        }
        if lo == usize::MAX {
            (0, 0)
        } else {
            (lo, hi)
        }
    }

    /// Build a dilated ROI mask from optional (pre_g, mid_g) and (pre_b, mid_b) RGBA frames at W x H.
    pub fn set_roi_from_sync_frames(
        &mut self,
        pre_g: &[u8],
        mid_g: &[u8],
        pre_b: &[u8],
        mid_b: &[u8],
    ) {
        let w = self.cfg.width;
        let h = self.cfg.height;
        let npix = w * h;
        let has_g = pre_g.len() == npix * 4 && mid_g.len() == npix * 4;
        let has_b = pre_b.len() == npix * 4 && mid_b.len() == npix * 4;
        if !has_g && !has_b {
            self.roi = vec![1u8; npix];
            return;
        }
        let mut g_map = vec![0.0f32; npix];
        let mut b_map = vec![0.0f32; npix];
        let mut g_max = 0.0f32;
        let mut b_max = 0.0f32;
        for i in 0..npix {
            let p = 4 * i;
            if has_g {
                // Chromatic green-excess delta suppresses white room motion & diffuse glare
                let pre_ge = pre_g[p + 1] as f32 - (pre_g[p].max(pre_g[p + 2])) as f32;
                let mid_ge = mid_g[p + 1] as f32 - (mid_g[p].max(mid_g[p + 2])) as f32;
                let gd = (mid_ge - pre_ge).max(0.0);
                g_map[i] = gd;
                if gd > g_max {
                    g_max = gd;
                }
            }
            if has_b {
                let pre_be = pre_b[p + 2] as f32 - (pre_b[p].max(pre_b[p + 1])) as f32;
                let mid_be = mid_b[p + 2] as f32 - (mid_b[p].max(mid_b[p + 1])) as f32;
                let bd = (mid_be - pre_be).max(0.0);
                b_map[i] = bd;
                if bd > b_max {
                    b_max = bd;
                }
            }
        }
        // Normalize each flash against its own peak at 34% so direct tree bulbs pass
        // while diffuse wall/floor/couch bounce (~10-20%) stays completely outside the ROI.
        let g_thr = (0.34 * g_max).max(20.0);
        let b_thr = (0.34 * b_max).max(24.0);
        let mut raw = vec![0u8; npix];
        for i in 0..npix {
            if (has_g && g_map[i] > g_thr) || (has_b && b_map[i] > b_thr) {
                raw[i] = 1;
            }
        }
        let rad = (w.min(h) / 22).max(18);
        let dilated = dilate_box(&raw, w, h, rad);
        let cov: usize = dilated.iter().map(|&x| x as usize).sum();
        if cov * 100 < npix * 2 {
            self.roi = vec![1u8; npix];
        } else {
            self.roi = dilated;
        }
    }

    /// Pass 2: stream a single frame (RGBA at W x H) into the fixed 32-frame ring buffer.
    /// Processes any LED slots whose lookahead background frame has arrived.
    pub fn push_sweep_frame(&mut self, fi: usize, rgba: &[u8]) {
        let npix = self.cfg.width * self.cfg.height;
        if rgba.len() < npix * 4 || self.ring_data.is_empty() {
            return;
        }
        let slot = fi % self.ring_cap;
        if self.channels == 1 {
            let dst = &mut self.ring_data[slot];
            for i in 0..npix {
                let p = 4 * i;
                // Integer luminance approximation
                dst[i] = ((rgba[p] as u16 + rgba[p + 1] as u16 + rgba[p + 2] as u16) / 3) as u8;
            }
        } else {
            let dst = &mut self.ring_data[slot];
            for i in 0..npix {
                let p = 4 * i;
                let q = 3 * i;
                dst[q] = rgba[p];
                dst[q + 1] = rgba[p + 1];
                dst[q + 2] = rgba[p + 2];
            }
        }
        self.ring_fi[slot] = Some(fi);

        while self.next_ptr < self.targets.len() {
            let ready = {
                let t = &self.targets[self.next_ptr];
                t.frame_idxs.is_empty() || fi >= t.bg_next
            };
            if !ready {
                break;
            }
            self.process_slot(self.next_ptr);
            self.next_ptr += 1;
        }
    }

    fn process_slot(&mut self, t_idx: usize) {
        let slot = self.targets[t_idx].slot;
        let bg_prev = self.targets[t_idx].bg_prev;
        let bg_next = self.targets[t_idx].bg_next;
        let idxs = self.targets[t_idx].frame_idxs.clone();

        if idxs.is_empty() {
            return;
        }
        let p_slot = bg_prev % self.ring_cap;
        let n_slot = bg_next % self.ring_cap;
        if self.ring_fi[p_slot] != Some(bg_prev) || self.ring_fi[n_slot] != Some(bg_next) {
            return;
        }
        let avail: Vec<usize> = idxs
            .into_iter()
            .filter(|&x| self.ring_fi[x % self.ring_cap] == Some(x))
            .collect();
        if avail.is_empty() {
            return;
        }

        match self.cfg.pattern {
            PatternMode::SequentialWhite => {
                let det = self.extract_single_channel(slot, &avail, p_slot, n_slot, None);
                if det.valid {
                    self.found_count += 1;
                }
                if slot < self.detections.len() {
                    self.detections[slot] = Some(det);
                    self.recent_leds.push(slot);
                }
            }
            PatternMode::RgbMultiplex => {
                let stride = self.num_slots();
                for ch in 0..3 {
                    let led = slot + ch * stride;
                    if led >= self.cfg.num_leds {
                        continue;
                    }
                    let det = self.extract_single_channel(led, &avail, p_slot, n_slot, Some(ch));
                    if det.valid {
                        self.found_count += 1;
                    }
                    self.detections[led] = Some(det);
                    self.recent_leds.push(led);
                }
            }
        }
    }

    fn extract_single_channel(
        &mut self,
        led: usize,
        avail: &[usize],
        p_slot: usize,
        n_slot: usize,
        rgb_ch: Option<usize>,
    ) -> Detection2D {
        let w = self.cfg.width;
        let h = self.cfg.height;
        let npix = w * h;
        let inv_n = 1.0f32 / avail.len() as f32;

        // Compute spatially dilated local-background-subtracted average image.
        // Taking the spatial (2r+1)x(2r+1) max of max(prev, next) makes subtraction completely immune
        // to handheld camera shake, branch sway, and high-contrast edges (window mullions,
        // white objects behind dark pine needles) while preserving 100% of real LED flash amplitude.
        let dilate_r = (w.min(h) / 180).clamp(2, 3);
        match rgb_ch {
            None => {
                let prev_fr = &self.ring_data[p_slot];
                let next_fr = &self.ring_data[n_slot];
                for i in 0..npix {
                    self.bg_max[i] = prev_fr[i].max(next_fr[i]);
                }
                dilate_max_u8_1ch(&self.bg_max, &mut self.bg_scratch, &mut self.bg_tmp, w, h, dilate_r);
                std::mem::swap(&mut self.bg_max, &mut self.bg_tmp);

                for i in 0..npix {
                    if self.roi[i] == 0 {
                        self.diff[i] = 0.0;
                        continue;
                    }
                    let bg = self.bg_max[i] as f32;
                    let mut sum = 0.0f32;
                    for &x in avail {
                        sum += self.ring_data[x % self.ring_cap][i] as f32;
                    }
                    let d = sum * inv_n - bg;
                    self.diff[i] = if d > 0.0 { d } else { 0.0 };
                }
            }
            Some(ch) => {
                let o1 = (ch + 1) % 3;
                let o2 = (ch + 2) % 3;
                let prev_fr = &self.ring_data[p_slot];
                let next_fr = &self.ring_data[n_slot];
                for i in 0..(npix * 3) {
                    self.bg_max[i] = prev_fr[i].max(next_fr[i]);
                }
                dilate_max_u8_3ch(&self.bg_max, &mut self.bg_scratch, &mut self.bg_tmp, w, h, dilate_r);
                std::mem::swap(&mut self.bg_max, &mut self.bg_tmp);

                for i in 0..npix {
                    if self.roi[i] == 0 {
                        self.diff[i] = 0.0;
                        continue;
                    }
                    let q = 3 * i;
                    let bg_c = self.bg_max[q + ch] as f32;
                    let bg_1 = self.bg_max[q + o1] as f32;
                    let bg_2 = self.bg_max[q + o2] as f32;
                    let mut sc = 0.0f32;
                    let mut s1 = 0.0f32;
                    let mut s2 = 0.0f32;
                    for &x in avail {
                        let fr = &self.ring_data[x % self.ring_cap];
                        sc += fr[q + ch] as f32;
                        s1 += fr[q + o1] as f32;
                        s2 += fr[q + o2] as f32;
                    }
                    let dc = (sc * inv_n - bg_c).max(0.0);
                    let d1 = (s1 * inv_n - bg_1).max(0.0);
                    let d2 = (s2 * inv_n - bg_2).max(0.0);
                    // Suppress crosstalk from the other 2 color channels
                    let val = dc - 0.55 * d1.max(d2);
                    self.diff[i] = if val > 0.0 { val } else { 0.0 };
                }
            }
        }

        blur5(&self.diff, &mut self.tmp_blur, &mut self.blur, w, h);
        let (px, py, peak_val) = find_peak(&self.blur, w);
        let excl_r = ((w.min(h) as i32) / 28).max(16);
        let second_val = find_second_peak(&self.blur, w, h, px, py, excl_r);
        let snr = peak_val as f64 / (second_val as f64).max(2.0);

        // Compactness check: real LED bulbs are tight point sources; diffuse wall/floor
        // reflections or broad exposure/motion shifts spread smoothly across a wide area.
        let r_ring = (w.min(h) / 34).clamp(12, 22);
        let (local_contrast, blob_area) = measure_blob_compactness(&self.blur, w, h, px, py, peak_val, r_ring);
        let max_blob_area = r_ring * r_ring * 2;
        let is_compact = local_contrast >= 2.1 && blob_area <= max_blob_area;

        // Frame-to-frame stability check when >= 2 frames (sample up to 4 frames for 60/120fps speed)
        let mut spread = 0.0f64;
        if avail.len() >= 2 && peak_val >= 8.0 && is_compact {
            let check_idxs: Vec<usize> = if avail.len() <= 4 {
                avail.to_vec()
            } else {
                (0..4)
                    .map(|k| avail[k * (avail.len() - 1) / 3])
                    .collect()
            };
            let mut pts: Vec<(f64, f64)> = Vec::with_capacity(check_idxs.len());
            for x in check_idxs {
                let cur = &self.ring_data[x % self.ring_cap];
                match rgb_ch {
                    None => {
                        for i in 0..npix {
                            if self.roi[i] == 0 {
                                self.f_diff[i] = 0.0;
                            } else {
                                let d = cur[i] as f32 - self.bg_max[i] as f32;
                                self.f_diff[i] = if d > 0.0 { d } else { 0.0 };
                            }
                        }
                    }
                    Some(ch) => {
                        let o1 = (ch + 1) % 3;
                        let o2 = (ch + 2) % 3;
                        for i in 0..npix {
                            if self.roi[i] == 0 {
                                self.f_diff[i] = 0.0;
                            } else {
                                let q = 3 * i;
                                let dc = (cur[q + ch] as f32 - self.bg_max[q + ch] as f32).max(0.0);
                                let d1 = (cur[q + o1] as f32 - self.bg_max[q + o1] as f32).max(0.0);
                                let d2 = (cur[q + o2] as f32 - self.bg_max[q + o2] as f32).max(0.0);
                                let v = dc - 0.55 * d1.max(d2);
                                self.f_diff[i] = if v > 0.0 { v } else { 0.0 };
                            }
                        }
                    }
                }
                blur5(&self.f_diff, &mut self.tmp_blur, &mut self.f_blur, w, h);
                let (fx, fy, _) = find_peak(&self.f_blur, w);
                pts.push((fx as f64, fy as f64));
            }
            let mx: f64 = pts.iter().map(|p| p.0).sum::<f64>() / pts.len() as f64;
            let my: f64 = pts.iter().map(|p| p.1).sum::<f64>() / pts.len() as f64;
            for p in pts {
                let d = ((p.0 - mx).powi(2) + (p.1 - my).powi(2)).sqrt();
                if d > spread {
                    spread = d;
                }
            }
        } else if !is_compact {
            // Mark diffuse reflections / non-point washes as unstable so downstream filters skip them
            spread = 99.0;
        }

        // Sub-pixel weighted centroid in +/-8..10px patch above 45% local peak
        let r = (w.min(h) / 72).clamp(6, 12);
        let x0 = px.saturating_sub(r);
        let x1 = (px + r + 1).min(w);
        let y0 = py.saturating_sub(r);
        let y1 = (py + r + 1).min(h);
        let mut pmax = 0.0f32;
        for y in y0..y1 {
            for x in x0..x1 {
                pmax = pmax.max(self.diff[y * w + x]);
            }
        }
        let cut = 0.45 * pmax;
        let mut wsum = 0.0f64;
        let mut xsum = 0.0f64;
        let mut ysum = 0.0f64;
        for y in y0..y1 {
            for x in x0..x1 {
                let wt = (self.diff[y * w + x] - cut).max(0.0) as f64;
                if wt > 0.0 {
                    wsum += wt;
                    xsum += (x as f64) * wt;
                    ysum += (y as f64) * wt;
                }
            }
        }
        let (cx, cy) = if wsum > 1e-6 {
            (xsum / wsum, ysum / wsum)
        } else {
            (px as f64, py as f64)
        };

        // Adaptive pulse intensity floor: learn typical LED flash brightness from clean hits
        // so weak ambient ripples/bounce default to "didn't see it".
        if is_compact && peak_val >= 14.0 && snr >= 3.0 && spread <= 6.0 {
            self.clean_peaks.push(peak_val);
        }
        let strict_peak_min = if self.clean_peaks.len() >= 10 {
            let med = median_f32(&self.clean_peaks);
            (0.20 * med).clamp(12.0, 22.0)
        } else {
            12.0
        };

        let max_spread = (w.min(h) as f64) * 0.018;
        let valid = is_compact
            && (peak_val >= strict_peak_min)
            && (snr >= 2.0)
            && (spread <= max_spread.max(10.0));
        Detection2D {
            led,
            u: cx,
            v: cy,
            peak: peak_val as f64,
            second: second_val as f64,
            snr,
            spread,
            n_frames: avail.len(),
            valid,
        }
    }

    /// Adaptive 2D pixel step per LED measured from consecutive valid pairs in this clip.
    fn estimate_step_px(&self) -> f64 {
        let h = self.cfg.height.max(1) as f64;
        let mut steps = Vec::new();
        for win in self.detections.windows(2) {
            if let (Some(a), Some(b)) = (&win[0], &win[1]) {
                if a.valid && b.valid {
                    let d = ((b.u - a.u).powi(2) + (b.v - a.v).powi(2)).sqrt();
                    if d < 0.20 * h {
                        steps.push(d);
                    }
                }
            }
        }
        if steps.len() >= 8 {
            median_f64(&steps).clamp(0.012 * h, 0.08 * h)
        } else {
            0.024 * h
        }
    }

    /// Reject physically impossible 2D jumps on a single continuous LED string
    /// (catches glossy floor mirror reflections, 2-LED false clusters, and isolated teleports).
    fn reject_if_2d_spike(&mut self, m: usize) {
        let Some(Some(cur)) = self.detections.get(m) else {
            return;
        };
        if !cur.valid && (cur.spread > 15.0 || cur.peak < 10.0) {
            return;
        }
        let (cu, cv) = (cur.u, cur.v);
        let h = self.cfg.height.max(1) as f64;
        let step_px = self.estimate_step_px();
        let max_reach = |gap: usize| -> f64 {
            (0.048 * h + (gap as f64).powf(0.85) * (step_px * 2.1)).min(0.28 * h)
        };

        let lo = m.saturating_sub(12);
        let hi = (m + 13).min(self.detections.len());

        // Gather all valid neighbors in [m-12..m+12]
        let mut nbrs: Vec<(usize, f64, f64)> = Vec::new();
        for j in lo..hi {
            if j == m {
                continue;
            }
            if let Some(Some(d)) = self.detections.get(j) {
                if d.valid {
                    nbrs.push((j, d.u, d.v));
                }
            }
        }
        if nbrs.len() < 2 {
            return;
        }

        // Count how many neighbors are wire-reachable from `m` vs mutually consistent with each other
        let mut reachable_from_m = 0usize;
        let mut unreachable_before = 0usize;
        let mut unreachable_after = 0usize;
        let mut nearest_prev: Option<(usize, f64, f64)> = None;
        let mut nearest_next: Option<(usize, f64, f64)> = None;

        for &(j, ju, jv) in &nbrs {
            let gap = m.abs_diff(j);
            let dist = ((cu - ju).powi(2) + (cv - jv).powi(2)).sqrt();
            if dist <= max_reach(gap) {
                reachable_from_m += 1;
            } else if j < m {
                unreachable_before += 1;
            } else {
                unreachable_after += 1;
            }
            if j < m {
                nearest_prev = Some((j, ju, jv));
            } else if nearest_next.is_none() {
                nearest_next = Some((j, ju, jv));
            }
        }

        // Check whether the surrounding chain (excluding `m`) bridges smoothly across `m`
        let mut chain_bridges_past_m = false;
        let prev_nbrs: Vec<(usize, f64, f64)> = nbrs.iter().copied().filter(|&(j, _, _)| j < m).collect();
        let next_nbrs: Vec<(usize, f64, f64)> = nbrs.iter().copied().filter(|&(j, _, _)| j > m).collect();
        for &(a, au, av) in prev_nbrs.iter().rev().take(5) {
            for &(b, bu, bv) in next_nbrs.iter().take(5) {
                let gap_ab = b - a;
                let dist_ab = ((au - bu).powi(2) + (av - bv).powi(2)).sqrt();
                if dist_ab <= max_reach(gap_ab) {
                    let da = ((cu - au).powi(2) + (cv - av).powi(2)).sqrt();
                    let db = ((cu - bu).powi(2) + (cv - bv).powi(2)).sqrt();
                    let ra = max_reach(m - a);
                    let rb = max_reach(b - m);
                    if da > ra && db > rb {
                        chain_bridges_past_m = true;
                        break;
                    }
                }
            }
            if chain_bridges_past_m {
                break;
            }
        }

        // One-sided teleport check: if we have an established anchor immediately before `m`
        // (gap <= 3, supported by >= 2 valid points) and `m` jumps way past max_reach(gap)
        // with zero subsequent points confirming the new location, reject `m`.
        let mut one_sided_teleport = false;
        if let Some((p_led, pu, pv)) = nearest_prev {
            let gap = m - p_led;
            let d_prev = ((cu - pu).powi(2) + (cv - pv).powi(2)).sqrt();
            if gap <= 3 && d_prev > max_reach(gap) && prev_nbrs.len() >= 2 {
                // Check if any point after `m` confirms `m`'s new location
                let confirmed_after = next_nbrs.iter().any(|&(b, bu, bv)| {
                    ((cu - bu).powi(2) + (cv - bv).powi(2)).sqrt() <= max_reach(b - m)
                });
                if !confirmed_after {
                    one_sided_teleport = true;
                }
            }
        }

        // Majority contradiction: >= 3 surrounding neighbors disagree with `m` while <= 1 agrees
        // (catches a 2-LED pair of false hits like led 14 & 15 sitting off on a glint!)
        let majority_outlier =
            (unreachable_before + unreachable_after) >= 3 && reachable_from_m <= 1;

        if chain_bridges_past_m || one_sided_teleport || majority_outlier {
            if let Some(Some(d)) = self.detections.get_mut(m) {
                if d.valid {
                    self.found_count = self.found_count.saturating_sub(1);
                }
                d.valid = false;
                d.spread = 99.0;
            }
        }
    }

    /// Drain detections extracted since the last call as compact [led, u_norm, v_norm, state] tuples
    /// where state: 2 = valid strict, 1 = relaxed candidate, 0 = missed.
    /// Holds a small 10-LED lookahead (~1.2s) during sequential sweeps so single-LED and multi-LED
    /// floor/window reflection spikes are pruned BEFORE appearing on the live 2D plot.
    pub fn drain_recent_points(&mut self) -> Vec<(usize, f64, f64, u8)> {
        let w = self.cfg.width.max(1) as f64;
        let h = self.cfg.height.max(1) as f64;
        let weak_peak_min = if self.clean_peaks.len() >= 10 {
            (0.16 * median_f32(&self.clean_peaks)).clamp(10.0, 18.0) as f64
        } else {
            10.0
        };

        let mut out = Vec::new();
        if matches!(self.cfg.pattern, PatternMode::SequentialWhite) {
            let ready_end = if self.next_ptr >= self.targets.len() {
                self.detections.len()
            } else {
                self.next_ptr.saturating_sub(10).min(self.detections.len())
            };
            while self.emitted_up_to < ready_end {
                let led = self.emitted_up_to;
                self.emitted_up_to += 1;
                self.reject_if_2d_spike(led);
                if let Some(Some(d)) = self.detections.get(led) {
                    let state = if d.valid {
                        2u8
                    } else if d.peak >= weak_peak_min && d.snr >= 1.7 && d.spread <= 10.0 {
                        1u8
                    } else {
                        0u8
                    };
                    if state > 0 {
                        out.push((
                            d.led,
                            (d.u / w * 10000.0).round() / 10000.0,
                            (d.v / h * 10000.0).round() / 10000.0,
                            state,
                        ));
                    }
                }
            }
            self.recent_leds.clear();
            return out;
        }

        for led in self.recent_leds.drain(..) {
            if let Some(Some(d)) = self.detections.get(led) {
                let state = if d.valid {
                    2u8
                } else if d.peak >= weak_peak_min && d.snr >= 1.7 && d.spread <= 10.0 {
                    1u8
                } else {
                    0u8
                };
                if state > 0 {
                    out.push((
                        d.led,
                        (d.u / w * 10000.0).round() / 10000.0,
                        (d.v / h * 10000.0).round() / 10000.0,
                        state,
                    ));
                }
            }
        }
        out
    }

    /// Non-destructive snapshot of detections extracted so far (for mid-sweep provisional 3D solves).
    pub fn snapshot_view(&self) -> ViewDetections {
        let sync = self.sync_result.as_ref();
        let mut dets = Vec::with_capacity(self.cfg.num_leds);
        for led in 0..self.cfg.num_leds {
            if let Some(Some(d)) = self.detections.get(led) {
                dets.push(d.clone());
            } else {
                dets.push(Detection2D {
                    led,
                    u: 0.0,
                    v: 0.0,
                    peak: 0.0,
                    second: 0.0,
                    snr: 0.0,
                    spread: 99.0,
                    n_frames: 0,
                    valid: false,
                });
            }
        }
        ViewDetections {
            name: self.cfg.name.clone(),
            width: self.cfg.width,
            height: self.cfg.height,
            t_sweep_start: sync.map_or(0.0, |s| s.t_sweep_start),
            t_sweep_end: sync.map_or(0.0, |s| s.t_sweep_end),
            t_step: sync.map_or(0.12, |s| s.t_step),
            found_count: self.found_count,
            warnings: self.warnings.clone(),
            detections: dets,
        }
    }

    pub fn finalize_view(&mut self) -> ViewDetections {
        // Flush any remaining slots if the video ended slightly before bg_next
        while self.next_ptr < self.targets.len() {
            self.process_slot(self.next_ptr);
            self.next_ptr += 1;
        }
        // Two-pass 2D strand-continuity spike filter across all LEDs
        for _ in 0..2 {
            for led in 0..self.detections.len() {
                self.reject_if_2d_spike(led);
            }
        }
        let sync = self.sync_result.clone().unwrap_or(SyncResult {
            ok: false,
            error: None,
            warnings: vec![],
            sync_mode: "none".into(),
            green_start_idx: None,
            green_end_idx: None,
            blue_start_idx: None,
            blue_end_idx: None,
            t_sweep_start: 0.0,
            t_sweep_end: 0.0,
            t_step: 0.12,
            green_peak: 0.0,
            blue_peak: 0.0,
            frame_count: 0,
            duration_sec: 0.0,
        });

        let mut dets = Vec::with_capacity(self.cfg.num_leds);
        for led in 0..self.cfg.num_leds {
            if let Some(d) = self.detections.get(led).and_then(|o| o.clone()) {
                dets.push(d);
            } else {
                dets.push(Detection2D {
                    led,
                    u: 0.0,
                    v: 0.0,
                    peak: 0.0,
                    second: 0.0,
                    snr: 0.0,
                    spread: 99.0,
                    n_frames: 0,
                    valid: false,
                });
            }
        }

        // Release ring buffer memory immediately
        self.ring_data.clear();
        self.diff.clear();
        self.bg_scratch.clear();
        self.bg_tmp.clear();
        self.bg_max.clear();
        self.tmp_blur.clear();
        self.blur.clear();
        self.f_diff.clear();
        self.f_blur.clear();

        ViewDetections {
            name: self.cfg.name.clone(),
            width: self.cfg.width,
            height: self.cfg.height,
            t_sweep_start: sync.t_sweep_start,
            t_sweep_end: sync.t_sweep_end,
            t_step: sync.t_step,
            found_count: self.found_count,
            warnings: self.warnings.clone(),
            detections: dets,
        }
    }
}

fn median_f64(vals: &[f64]) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut v = vals.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v[v.len() / 2]
}

fn median_f32(vals: &[f32]) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut v = vals.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v[v.len() / 2]
}

/// Measure how sharply localized a peak is vs a broad diffuse reflection or exposure wash.
/// Returns (peak / (ring_mean + 2.0), count of pixels in +/-r_ring above 50% of peak).
fn measure_blob_compactness(
    img: &[f32],
    w: usize,
    h: usize,
    px: usize,
    py: usize,
    peak_val: f32,
    r_ring: usize,
) -> (f32, usize) {
    if peak_val <= 1.0 {
        return (0.0, usize::MAX);
    }
    let mut ring_sum = 0.0f32;
    let mut ring_cnt = 0usize;
    let rf = r_ring as f32;
    for k in 0..16 {
        let ang = (k as f32) * (std::f32::consts::TAU / 16.0);
        let sx = (px as f32 + rf * ang.cos()).round() as i32;
        let sy = (py as f32 + rf * ang.sin()).round() as i32;
        if sx >= 0 && sx < w as i32 && sy >= 0 && sy < h as i32 {
            ring_sum += img[(sy as usize) * w + (sx as usize)];
            ring_cnt += 1;
        }
    }
    let ring_mean = if ring_cnt > 0 {
        ring_sum / ring_cnt as f32
    } else {
        0.0
    };
    let contrast = peak_val / (ring_mean + 2.0);

    let x0 = px.saturating_sub(r_ring);
    let x1 = (px + r_ring + 1).min(w);
    let y0 = py.saturating_sub(r_ring);
    let y1 = (py + r_ring + 1).min(h);
    let half = 0.5 * peak_val;
    let mut area = 0usize;
    for y in y0..y1 {
        let row = &img[y * w..(y + 1) * w];
        for x in x0..x1 {
            if row[x] >= half {
                area += 1;
            }
        }
    }
    (contrast, area)
}

fn nearest_frame_idx(ts: &[f64], target_t: f64) -> usize {
    if ts.is_empty() {
        return 0;
    }
    let pos = ts.partition_point(|&t| t < target_t);
    if pos == 0 {
        0
    } else if pos >= ts.len() {
        ts.len() - 1
    } else if (ts[pos] - target_t).abs() < (ts[pos - 1] - target_t).abs() {
        pos
    } else {
        pos - 1
    }
}

fn find_runs_timed(
    scores: &[f64],
    ts: &[f64],
    thr: f64,
    min_len: usize,
    min_dur_sec: f64,
) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut in_run = false;
    let mut start = 0usize;
    for (i, &val) in scores.iter().enumerate() {
        if val > thr && !in_run {
            start = i;
            in_run = true;
        } else if val <= thr && in_run {
            let end = i - 1;
            let dur = if end < ts.len() && start < ts.len() {
                ts[end] - ts[start]
            } else {
                0.0
            };
            if i - start >= min_len && dur >= min_dur_sec {
                runs.push((start, end));
            }
            in_run = false;
        }
    }
    if in_run && scores.len() - start >= min_len {
        let end = scores.len() - 1;
        let dur = if end < ts.len() && start < ts.len() {
            ts[end] - ts[start]
        } else {
            0.0
        };
        if dur >= min_dur_sec {
            runs.push((start, end));
        }
    }
    runs
}

/// Separable 2D morphological max dilation for 1-channel u8 image (zero heap allocation).
fn dilate_max_u8_1ch(src: &[u8], tmp: &mut [u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let x0 = x.saturating_sub(r);
            let x1 = (x + r + 1).min(w);
            let mut m = 0u8;
            for xi in x0..x1 {
                let v = src[row + xi];
                if v > m {
                    m = v;
                }
            }
            tmp[row + x] = m;
        }
    }
    for y in 0..h {
        let y0 = y.saturating_sub(r);
        let y1 = (y + r + 1).min(h);
        let dst_row = y * w;
        for x in 0..w {
            let mut m = 0u8;
            for yi in y0..y1 {
                let v = tmp[yi * w + x];
                if v > m {
                    m = v;
                }
            }
            dst[dst_row + x] = m;
        }
    }
}

/// Separable 2D morphological max dilation for 3-channel RGB u8 image (zero heap allocation).
fn dilate_max_u8_3ch(src: &[u8], tmp: &mut [u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let x0 = x.saturating_sub(r);
            let x1 = (x + r + 1).min(w);
            let mut m0 = 0u8;
            let mut m1 = 0u8;
            let mut m2 = 0u8;
            for xi in x0..x1 {
                let p = (row + xi) * 3;
                if src[p] > m0 { m0 = src[p]; }
                if src[p + 1] > m1 { m1 = src[p + 1]; }
                if src[p + 2] > m2 { m2 = src[p + 2]; }
            }
            let q = (row + x) * 3;
            tmp[q] = m0;
            tmp[q + 1] = m1;
            tmp[q + 2] = m2;
        }
    }
    for y in 0..h {
        let y0 = y.saturating_sub(r);
        let y1 = (y + r + 1).min(h);
        let dst_row = y * w;
        for x in 0..w {
            let mut m0 = 0u8;
            let mut m1 = 0u8;
            let mut m2 = 0u8;
            for yi in y0..y1 {
                let p = (yi * w + x) * 3;
                if tmp[p] > m0 { m0 = tmp[p]; }
                if tmp[p + 1] > m1 { m1 = tmp[p + 1]; }
                if tmp[p + 2] > m2 { m2 = tmp[p + 2]; }
            }
            let q = (dst_row + x) * 3;
            dst[q] = m0;
            dst[q + 1] = m1;
            dst[q + 2] = m2;
        }
    }
}

fn dilate_box(mask: &[u8], w: usize, h: usize, r: usize) -> Vec<u8> {
    let mut tmp = vec![0u8; w * h];
    let mut row_ps = vec![0i32; w + 1];
    for y in 0..h {
        let row = &mask[y * w..(y + 1) * w];
        row_ps[0] = 0;
        for x in 0..w {
            row_ps[x + 1] = row_ps[x] + (row[x] as i32);
        }
        for x in 0..w {
            let x0 = x.saturating_sub(r);
            let x1 = (x + r + 1).min(w);
            tmp[y * w + x] = if row_ps[x1] - row_ps[x0] > 0 { 1 } else { 0 };
        }
    }
    let mut out = vec![0u8; w * h];
    let mut col_ps = vec![0i32; h + 1];
    for x in 0..w {
        col_ps[0] = 0;
        for y in 0..h {
            col_ps[y + 1] = col_ps[y] + (tmp[y * w + x] as i32);
        }
        for y in 0..h {
            let y0 = y.saturating_sub(r);
            let y1 = (y + r + 1).min(h);
            out[y * w + x] = if col_ps[y1] - col_ps[y0] > 0 { 1 } else { 0 };
        }
    }
    out
}

fn blur5(src: &[f32], tmp: &mut [f32], dst: &mut [f32], w: usize, h: usize) {
    for y in 0..h {
        let r = y * w;
        tmp[r] = src[r];
        tmp[r + 1] = src[r + 1];
        for x in 2..(w - 2) {
            tmp[r + x] = (src[r + x - 2]
                + 4.0 * src[r + x - 1]
                + 6.0 * src[r + x]
                + 4.0 * src[r + x + 1]
                + src[r + x + 2])
                * 0.0625;
        }
        tmp[r + w - 2] = src[r + w - 2];
        tmp[r + w - 1] = src[r + w - 1];
    }
    for x in 0..w {
        dst[x] = tmp[x];
        dst[w + x] = tmp[w + x];
        dst[(h - 2) * w + x] = tmp[(h - 2) * w + x];
        dst[(h - 1) * w + x] = tmp[(h - 1) * w + x];
    }
    for y in 2..(h - 2) {
        let r_m2 = (y - 2) * w;
        let r_m1 = (y - 1) * w;
        let r0 = y * w;
        let r_p1 = (y + 1) * w;
        let r_p2 = (y + 2) * w;
        for x in 0..w {
            dst[r0 + x] = (tmp[r_m2 + x]
                + 4.0 * tmp[r_m1 + x]
                + 6.0 * tmp[r0 + x]
                + 4.0 * tmp[r_p1 + x]
                + tmp[r_p2 + x])
                * 0.0625;
        }
    }
}

fn find_peak(img: &[f32], w: usize) -> (usize, usize, f32) {
    let mut best_val = -1.0f32;
    let mut best_idx = 0usize;
    for (i, &v) in img.iter().enumerate() {
        if v > best_val {
            best_val = v;
            best_idx = i;
        }
    }
    (best_idx % w, best_idx / w, best_val)
}

fn find_second_peak(img: &[f32], w: usize, h: usize, px: usize, py: usize, excl_r: i32) -> f32 {
    let r2 = excl_r * excl_r;
    let pxi = px as i32;
    let pyi = py as i32;
    let mut best = 0.0f32;
    for y in 0..h {
        let dy = y as i32 - pyi;
        let dy2 = dy * dy;
        let row = &img[y * w..(y + 1) * w];
        if dy2 >= r2 {
            for &v in row {
                if v > best {
                    best = v;
                }
            }
        } else {
            for (x, &v) in row.iter().enumerate() {
                if v > best {
                    let dx = x as i32 - pxi;
                    if dx * dx + dy2 >= r2 {
                        best = v;
                    }
                }
            }
        }
    }
    best
}

#[cfg(test)]
mod diag_tests {
    use super::*;
    use std::io::Read;
    use std::process::{Command, Stdio};

    fn read_exact_or_eof<R: Read>(r: &mut R, buf: &mut [u8]) -> bool {
        let mut got = 0;
        while got < buf.len() {
            match r.read(&mut buf[got..]) {
                Ok(0) => return false,
                Ok(n) => got += n,
                Err(_) => return false,
            }
        }
        true
    }

    #[test]
    #[ignore]
    fn diag_real_video() {
        let video = "/Users/joshv/Downloads/IMG_6357.MOV";
        if !std::path::Path::new(video).exists() {
            return;
        }
        let w = 360usize;
        let h = 640usize;
        let sw = 120usize;
        let sh = 214usize;

        // Get packet timestamps
        let out = Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "packet=pts_time", "-of", "csv=p=0", video])
            .output()
            .unwrap();
        let mut ts: Vec<f64> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.split(',').next()?.trim().parse::<f64>().ok())
            .collect();
        ts.sort_by(|a, b| a.partial_cmp(b).unwrap());

        let cfg = ExtractConfig {
            name: "IMG_6357".into(),
            width: w,
            height: h,
            num_leds: 500,
            pattern: PatternMode::SequentialWhite,
            nominal_step_ms: 120.3,
        };
        let mut core = ViewExtractorCore::new(cfg);

        // Pass 1: tiny sync scan
        let mut c1 = Command::new("ffmpeg")
            .args(["-v", "error", "-hwaccel", "videotoolbox", "-i", video, "-vf", &format!("scale={}:{}", sw, sh), "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut s1 = c1.stdout.take().unwrap();
        let mut buf1 = vec![0u8; sw * sh * 4];
        let mut fi = 0usize;
        while fi < ts.len() && read_exact_or_eof(&mut s1, &mut buf1) {
            core.push_sync_frame(ts[fi], &buf1);
            fi += 1;
        }
        let _ = c1.wait();

        let sync = core.finalize_sync();
        println!("SYNC: ok={} mode={} start={:.2} end={:.2} step={:.2}ms g_peak={:.1} b_peak={:.1}",
            sync.ok, sync.sync_mode, sync.t_sweep_start, sync.t_sweep_end, sync.t_step * 1000.0, sync.green_peak, sync.blue_peak);
        assert!(sync.ok);

        let grab = |idx: usize| -> Vec<u8> {
            let mut ch = Command::new("ffmpeg")
                .args(["-v", "error", "-ss", &format!("{:.4}", ts[idx]), "-i", video, "-frames:v", "1", "-vf", &format!("scale={}:{}", w, h), "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut st = ch.stdout.take().unwrap();
            let mut b = vec![0u8; w * h * 4];
            let ok = read_exact_or_eof(&mut st, &mut b);
            let _ = ch.wait();
            if ok { b } else { vec![] }
        };
        let pre_g = grab(sync.green_start_idx.unwrap().saturating_sub(5));
        let mid_g = grab((sync.green_start_idx.unwrap() + sync.green_end_idx.unwrap()) / 2);
        let pre_b = grab(sync.blue_start_idx.unwrap().saturating_sub(5));
        let mid_b = grab((sync.blue_start_idx.unwrap() + sync.blue_end_idx.unwrap()) / 2);
        core.set_roi_from_sync_frames(&pre_g, &mid_g, &pre_b, &mid_b);

        let roi_cov: usize = core.roi.iter().map(|&x| x as usize).sum();
        let mut rminx = w; let mut rmaxx = 0; let mut rminy = h; let mut rmaxy = 0;
        for y in 0..h {
            for x in 0..w {
                if core.roi[y * w + x] != 0 {
                    rminx = rminx.min(x); rmaxx = rmaxx.max(x);
                    rminy = rminy.min(y); rmaxy = rmaxy.max(y);
                }
            }
        }
        println!("ROI: {:.1}% pixels, bbox x=[{}..{}] y=[{}..{}]", 100.0 * roi_cov as f64 / (w * h) as f64, rminx, rmaxx, rminy, rmaxy);

        // Pass 2: sweep
        let (slo, shi) = core.sweep_frame_range();
        let mut c2 = Command::new("ffmpeg")
            .args(["-v", "error", "-hwaccel", "videotoolbox", "-i", video, "-vf", &format!("scale={}:{}", w, h), "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut s2 = c2.stdout.take().unwrap();
        let mut buf2 = vec![0u8; w * h * 4];
        let mut fi2 = 0usize;
        while fi2 <= shi && read_exact_or_eof(&mut s2, &mut buf2) {
            if fi2 >= slo {
                core.push_sweep_frame(fi2, &buf2);
            }
            fi2 += 1;
        }
        let _ = c2.kill();
        let _ = c2.wait();

        let med_clean = median_f32(&core.clean_peaks);
        println!("clean_peaks: n={} median={:.1}", core.clean_peaks.len(), med_clean);
        let view = core.finalize_view();
        let strict: Vec<&Detection2D> = view.detections.iter().filter(|d| d.valid).collect();
        let ghost_450: Vec<&Detection2D> = strict.iter().copied().filter(|d| d.led >= 450).collect();
        println!("STRICT total: {}, ghosts (led>=450): {}", strict.len(), ghost_450.len());
        for d in &ghost_450 {
            println!("  GHOST led={:3} uv=({:5.1},{:5.1}) peak={:5.1} 2nd={:4.1} snr={:.2} spread={:.1}", d.led, d.u, d.v, d.peak, d.second, d.snr, d.spread);
        }
        // Check large jumps between consecutive strict LEDs (within 2 LED indices)
        let mut big_jumps = 0;
        for win in strict.windows(2) {
            let a = win[0];
            let b = win[1];
            if b.led - a.led <= 2 {
                let dist = ((b.u - a.u).powi(2) + (b.v - a.v).powi(2)).sqrt();
                if dist > 110.0 {
                    big_jumps += 1;
                    println!("  JUMP led {} -> {}: dist={:.0}px | a=({:.0},{:.0} pk={:.1} snr={:.1}) -> b=({:.0},{:.0} pk={:.1} snr={:.1})",
                        a.led, b.led, dist, a.u, a.v, a.peak, a.snr, b.u, b.v, b.peak, b.snr);
                }
            }
        }
        println!("Total jumps >110px (d_led<=2): {}", big_jumps);
    }
}
