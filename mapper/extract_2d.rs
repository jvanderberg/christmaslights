// Zero-dependency Rust streaming 2D LED extractor for 3D tree calibration.
// Strictly sequential (1 video at a time), fixed 30-frame u8 ring buffer (~35 MB peak RAM).

use std::env;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

const NUM_LEDS: usize = 500;
const SYNC_W: usize = 180;
const SYNC_H: usize = 320;
const W: usize = 720;
const H: usize = 1280;
const RING_CAP: usize = 32;

struct Detection {
    led: usize,
    u: f64,
    v: f64,
    peak: f64,
    second: f64,
    snr: f64,
    spread: f64,
    n_frames: usize,
    valid: bool,
}

struct ViewResult {
    name: String,
    video: String,
    t_start: f64,
    t_end: f64,
    t_step: f64,
    found_count: usize,
    detections: Vec<Detection>,
}

fn get_packet_timestamps(video: &str) -> Vec<f64> {
    let out = Command::new("ffprobe")
        .args([
            "-v", "error",
            "-select_streams", "v:0",
            "-show_entries", "packet=pts_time",
            "-of", "csv=p=0",
            video,
        ])
        .output()
        .expect("ffprobe failed");
    let s = String::from_utf8_lossy(&out.stdout);
    let mut ts: Vec<f64> = s
        .lines()
        .filter_map(|line| {
            let tok = line.trim().split(',').next()?;
            if tok.is_empty() || tok == "N/A" {
                None
            } else {
                tok.parse::<f64>().ok()
            }
        })
        .collect();
    ts.sort_by(|a, b| a.partial_cmp(b).unwrap());
    ts
}

fn read_exact_or_eof<R: Read>(r: &mut R, buf: &mut [u8]) -> bool {
    let mut off = 0;
    while off < buf.len() {
        match r.read(&mut buf[off..]) {
            Ok(0) => return false,
            Ok(n) => off += n,
            Err(e) => panic!("read error: {}", e),
        }
    }
    true
}

fn median_f64(vals: &[f64]) -> f64 {
    let mut v = vals.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn find_runs(mask: &[bool], min_len: usize) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut in_run = false;
    let mut start = 0;
    for (i, &val) in mask.iter().enumerate() {
        if val && !in_run {
            start = i;
            in_run = true;
        } else if !val && in_run {
            if i - start >= min_len {
                runs.push((start, i - 1));
            }
            in_run = false;
        }
    }
    if in_run && mask.len() - start >= min_len {
        runs.push((start, mask.len() - 1));
    }
    runs
}

fn detect_sync(video: &str, ts_in: &[f64], name: &str) -> (Vec<f64>, usize, usize, usize, usize, f64, f64) {
    let mut child = Command::new("ffmpeg")
        .args([
            "-v", "error",
            "-hwaccel", "videotoolbox",
            "-i", video,
            "-vf", &format!("scale={}:{}", SYNC_W, SYNC_H),
            "-fps_mode", "passthrough",
            "-f", "rawvideo",
            "-pix_fmt", "rgb24",
            "-",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .expect("ffmpeg sync pass failed");

    let mut stdout = child.stdout.take().unwrap();
    let mut buf = vec![0u8; SYNC_W * SYNC_H * 3];
    let npix = (SYNC_W * SYNC_H) as f64;
    let mut r_list = Vec::with_capacity(ts_in.len());
    let mut g_list = Vec::with_capacity(ts_in.len());
    let mut b_list = Vec::with_capacity(ts_in.len());

    while read_exact_or_eof(&mut stdout, &mut buf) {
        let mut rs: u64 = 0;
        let mut gs: u64 = 0;
        let mut bs: u64 = 0;
        for px in buf.chunks_exact(3) {
            rs += px[0] as u64;
            gs += px[1] as u64;
            bs += px[2] as u64;
        }
        r_list.push(rs as f64 / npix);
        g_list.push(gs as f64 / npix);
        b_list.push(bs as f64 / npix);
    }
    drop(stdout);
    let _ = child.wait();

    let n = ts_in.len().min(r_list.len());
    let ts = ts_in[..n].to_vec();
    let r_med = median_f64(&r_list[..n]);
    let g_med = median_f64(&g_list[..n]);
    let b_med = median_f64(&b_list[..n]);

    let mut g_score = vec![0.0f64; n];
    let mut b_score = vec![0.0f64; n];
    let mut g_max = 0.0f64;
    let mut b_max = 0.0f64;
    for i in 0..n {
        let dr = r_list[i] - r_med;
        let dg = g_list[i] - g_med;
        let db = b_list[i] - b_med;
        g_score[i] = dg - dr.max(db);
        b_score[i] = db - dr.max(dg);
        if g_score[i] > g_max { g_max = g_score[i]; }
        if b_score[i] > b_max { b_max = b_score[i]; }
    }

    let g_thr = (0.35 * g_max).max(1.5);
    let b_thr = (0.35 * b_max).max(1.5);
    let g_mask: Vec<bool> = g_score.iter().map(|&v| v > g_thr).collect();
    let b_mask: Vec<bool> = b_score.iter().map(|&v| v > b_thr).collect();
    let g_runs = find_runs(&g_mask, 4);
    let b_runs = find_runs(&b_mask, 4);

    println!("[{}] {} frames | green max={:.2} runs={:?} | blue max={:.2} runs={:?}",
             name, n, g_max, g_runs, b_max, b_runs);

    let mut best: Option<(usize, usize, usize, usize, f64, f64)> = None;
    let mut best_err = 1e9f64;
    for &(ga, gb) in &g_runs {
        for &(ba, bb) in &b_runs {
            let t_g_off = 0.5 * (ts[gb] + ts[(gb + 1).min(n - 1)]);
            let t_b_on = 0.5 * (ts[ba.saturating_sub(1)] + ts[ba]);
            let dt = t_b_on - t_g_off;
            if dt > 50.0 && dt < 75.0 {
                let err = (dt - 61.05).abs();
                if err < best_err {
                    best_err = err;
                    best = Some((ga, gb, ba, bb, t_g_off, t_b_on));
                }
            }
        }
    }

    let (ga, gb, ba, bb, t_g_off, t_b_on) = best.expect("No valid GREEN->BLUE sync pair found");
    let t_start = t_g_off + 0.515;
    let t_end = t_b_on - 0.515;
    let t_step = (t_end - t_start) / NUM_LEDS as f64;
    println!("[{}] Sync locked: sweep=[{:.3}s, {:.3}s] dt={:.3}s step={:.2}ms/LED",
             name, t_start, t_end, t_end - t_start, t_step * 1000.0);
    (ts, ga, gb, ba, bb, t_start, t_end)
}

fn grab_rgb_frame(video: &str, t_sec: f64) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .args([
            "-v", "error",
            "-ss", &format!("{:.3}", t_sec.max(0.0)),
            "-i", video,
            "-frames:v", "1",
            "-vf", &format!("scale={}:{}", W, H),
            "-f", "rawvideo",
            "-pix_fmt", "rgb24",
            "-",
        ])
        .output()
        .expect("ffmpeg single frame grab failed");
    let mut data = out.stdout;
    data.resize(W * H * 3, 0);
    data
}

/// Fast O(W*H) separable box dilation of a binary mask by radius r.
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

fn build_tree_roi(video: &str, ts: &[f64], ga: usize, gb: usize, ba: usize, bb: usize) -> Vec<u8> {
    let pre_g = grab_rgb_frame(video, ts[ga.saturating_sub(5)]);
    let mid_g = grab_rgb_frame(video, ts[(ga + gb) / 2]);
    let pre_b = grab_rgb_frame(video, ts[ba.saturating_sub(5)]);
    let mid_b = grab_rgb_frame(video, ts[(ba + bb) / 2]);

    let mut sync_map = vec![0.0f32; W * H];
    let mut max_val = 0.0f32;
    for i in 0..(W * H) {
        let g_exc = (mid_g[3 * i + 1] as f32 - pre_g[3 * i + 1] as f32).max(0.0);
        let b_exc = (mid_b[3 * i + 2] as f32 - pre_b[3 * i + 2] as f32).max(0.0);
        let v = g_exc.max(b_exc);
        sync_map[i] = v;
        if v > max_val { max_val = v; }
    }
    let thr = (0.08 * max_val).max(8.0);
    let raw_mask: Vec<u8> = sync_map.iter().map(|&v| if v > thr { 1 } else { 0 }).collect();
    let dilated = dilate_box(&raw_mask, W, H, 55);
    let cov: usize = dilated.iter().map(|&v| v as usize).sum();
    if cov * 100 < W * H * 3 {
        vec![1u8; W * H]
    } else {
        dilated
    }
}

/// Fast separable 5-tap Gaussian blur [1, 4, 6, 4, 1] / 16 into reusable scratch buffers.
fn blur5(src: &[f32], tmp: &mut [f32], dst: &mut [f32]) {
    // Horizontal
    for y in 0..H {
        let r = y * W;
        tmp[r] = src[r];
        tmp[r + 1] = src[r + 1];
        for x in 2..(W - 2) {
            tmp[r + x] = (src[r + x - 2] + 4.0 * src[r + x - 1] + 6.0 * src[r + x]
                + 4.0 * src[r + x + 1] + src[r + x + 2]) * 0.0625;
        }
        tmp[r + W - 2] = src[r + W - 2];
        tmp[r + W - 1] = src[r + W - 1];
    }
    // Vertical
    for x in 0..W {
        dst[x] = tmp[x];
        dst[W + x] = tmp[W + x];
        dst[(H - 2) * W + x] = tmp[(H - 2) * W + x];
        dst[(H - 1) * W + x] = tmp[(H - 1) * W + x];
    }
    for y in 2..(H - 2) {
        let r_m2 = (y - 2) * W;
        let r_m1 = (y - 1) * W;
        let r0 = y * W;
        let r_p1 = (y + 1) * W;
        let r_p2 = (y + 2) * W;
        for x in 0..W {
            dst[r0 + x] = (tmp[r_m2 + x] + 4.0 * tmp[r_m1 + x] + 6.0 * tmp[r0 + x]
                + 4.0 * tmp[r_p1 + x] + tmp[r_p2 + x]) * 0.0625;
        }
    }
}

fn find_peak(img: &[f32]) -> (usize, usize, f32) {
    let mut best_val = -1.0f32;
    let mut best_idx = 0usize;
    for (i, &v) in img.iter().enumerate() {
        if v > best_val {
            best_val = v;
            best_idx = i;
        }
    }
    (best_idx % W, best_idx / W, best_val)
}

fn find_second_peak(img: &[f32], px: usize, py: usize, excl_r: i32) -> f32 {
    let r2 = excl_r * excl_r;
    let pxi = px as i32;
    let pyi = py as i32;
    let mut best = 0.0f32;
    for y in 0..H {
        let dy = y as i32 - pyi;
        let dy2 = dy * dy;
        let row = &img[y * W..(y + 1) * W];
        if dy2 >= r2 {
            for &v in row {
                if v > best { best = v; }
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

fn extract_view(video: &str) -> ViewResult {
    let name = Path::new(video).file_stem().unwrap().to_string_lossy().to_string();
    println!("\n=== Processing {} ===", name);
    let ts_all = get_packet_timestamps(video);
    let (ts, ga, gb, ba, bb, t_start, t_end) = detect_sync(video, &ts_all, &name);
    let t_step = (t_end - t_start) / NUM_LEDS as f64;
    let roi = build_tree_roi(video, &ts, ga, gb, ba, bb);

    // Precompute frame windows per LED
    let mut targets: Vec<(usize, Vec<usize>, usize, usize)> = Vec::with_capacity(NUM_LEDS);
    for led in 0..NUM_LEDS {
        let t0 = t_start + (led as f64 + 0.22) * t_step;
        let t1 = t_start + (led as f64 + 0.78) * t_step;
        let mut idxs: Vec<usize> = ts
            .iter()
            .enumerate()
            .filter_map(|(i, &t)| if t >= t0 && t <= t1 { Some(i) } else { None })
            .collect();
        if idxs.is_empty() {
            let tc = t_start + (led as f64 + 0.50) * t_step;
            let best_i = ts
                .iter()
                .enumerate()
                .min_by(|a, b| (a.1 - tc).abs().partial_cmp(&(b.1 - tc).abs()).unwrap())
                .unwrap()
                .0;
            idxs.push(best_i);
        }
        let mid_fi = idxs[idxs.len() / 2];
        let bg_prev = mid_fi.saturating_sub(8);
        let bg_next = (mid_fi + 8).min(ts.len() - 1);
        targets.push((led, idxs, bg_prev, bg_next));
    }

    let first_needed = targets[0].2.saturating_sub(2);
    let last_needed = targets.iter().map(|t| t.3).max().unwrap();

    // Fixed ring buffer: 32 slots * 921,600 bytes = 28.1 MB total!
    let mut ring_data: Vec<Vec<u8>> = (0..RING_CAP).map(|_| vec![0u8; W * H]).collect();
    let mut ring_fi: Vec<Option<usize>> = vec![None; RING_CAP];

    // Reusable scratch buffers (~11 MB total)
    let mut diff = vec![0.0f32; W * H];
    let mut tmp_blur = vec![0.0f32; W * H];
    let mut blur = vec![0.0f32; W * H];
    let mut f_diff = vec![0.0f32; W * H];
    let mut f_blur = vec![0.0f32; W * H];
    let mut discard_buf = vec![0u8; W * H];

    let mut child = Command::new("ffmpeg")
        .args([
            "-v", "error",
            "-hwaccel", "videotoolbox",
            "-i", video,
            "-vf", &format!("scale={}:{}", W, H),
            "-fps_mode", "passthrough",
            "-f", "rawvideo",
            "-pix_fmt", "gray",
            "-",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .expect("ffmpeg gray stream failed");

    let mut stdout = child.stdout.take().unwrap();
    let mut detections: Vec<Detection> = Vec::with_capacity(NUM_LEDS);
    let mut next_ptr = 0usize;
    let mut found_count = 0usize;

    let mut fi = 0usize;
    while fi <= last_needed {
        if fi >= first_needed {
            let slot = fi % RING_CAP;
            if !read_exact_or_eof(&mut stdout, &mut ring_data[slot]) {
                break;
            }
            ring_fi[slot] = Some(fi);
        } else {
            if !read_exact_or_eof(&mut stdout, &mut discard_buf) {
                break;
            }
        }

        while next_ptr < NUM_LEDS && fi >= targets[next_ptr].3 {
            let (led, ref idxs, bg_prev, bg_next) = targets[next_ptr];
            next_ptr += 1;

            let p_slot = bg_prev % RING_CAP;
            let n_slot = bg_next % RING_CAP;
            if ring_fi[p_slot] != Some(bg_prev) || ring_fi[n_slot] != Some(bg_next) {
                detections.push(Detection {
                    led, u: 0.0, v: 0.0, peak: 0.0, second: 0.0, snr: 0.0,
                    spread: 99.0, n_frames: 0, valid: false,
                });
                continue;
            }
            let avail: Vec<usize> = idxs
                .iter()
                .copied()
                .filter(|&x| ring_fi[x % RING_CAP] == Some(x))
                .collect();
            if avail.is_empty() {
                detections.push(Detection {
                    led, u: 0.0, v: 0.0, peak: 0.0, second: 0.0, snr: 0.0,
                    spread: 99.0, n_frames: 0, valid: false,
                });
                continue;
            }

            let prev_fr = &ring_data[p_slot];
            let next_fr = &ring_data[n_slot];
            let inv_n = 1.0f32 / avail.len() as f32;

            // Compute masked local-background-subtracted average frame
            for i in 0..(W * H) {
                if roi[i] == 0 {
                    diff[i] = 0.0;
                    continue;
                }
                let bg = prev_fr[i].min(next_fr[i]) as f32;
                let mut sum = 0.0f32;
                for &x in &avail {
                    sum += ring_data[x % RING_CAP][i] as f32;
                }
                let d = sum * inv_n - bg;
                diff[i] = if d > 0.0 { d } else { 0.0 };
            }

            blur5(&diff, &mut tmp_blur, &mut blur);
            let (px, py, peak_val) = find_peak(&blur);
            let second_val = find_second_peak(&blur, px, py, 25);
            let snr = peak_val as f64 / (second_val as f64).max(2.0);

            // Frame-to-frame peak consistency
            let mut spread = 0.0f64;
            if avail.len() >= 2 && peak_val >= 8.0 {
                let mut pts: Vec<(f64, f64)> = Vec::with_capacity(avail.len());
                for &x in &avail {
                    let cur = &ring_data[x % RING_CAP];
                    for i in 0..(W * H) {
                        if roi[i] == 0 {
                            f_diff[i] = 0.0;
                        } else {
                            let bg = prev_fr[i].min(next_fr[i]) as f32;
                            let d = cur[i] as f32 - bg;
                            f_diff[i] = if d > 0.0 { d } else { 0.0 };
                        }
                    }
                    blur5(&f_diff, &mut tmp_blur, &mut f_blur);
                    let (fx, fy, _) = find_peak(&f_blur);
                    pts.push((fx as f64, fy as f64));
                }
                let mx: f64 = pts.iter().map(|p| p.0).sum::<f64>() / pts.len() as f64;
                let my: f64 = pts.iter().map(|p| p.1).sum::<f64>() / pts.len() as f64;
                for p in pts {
                    let d = ((p.0 - mx).powi(2) + (p.1 - my).powi(2)).sqrt();
                    if d > spread { spread = d; }
                }
            }

            // Sub-pixel intensity-weighted centroid in +/-10px patch above 45% local peak
            let r = 10usize;
            let x0 = px.saturating_sub(r);
            let x1 = (px + r + 1).min(W);
            let y0 = py.saturating_sub(r);
            let y1 = (py + r + 1).min(H);
            let mut pmax = 0.0f32;
            for y in y0..y1 {
                for x in x0..x1 {
                    let v = diff[y * W + x];
                    if v > pmax { pmax = v; }
                }
            }
            let cut = 0.45 * pmax;
            let mut wsum = 0.0f64;
            let mut xsum = 0.0f64;
            let mut ysum = 0.0f64;
            for y in y0..y1 {
                for x in x0..x1 {
                    let w = (diff[y * W + x] - cut).max(0.0) as f64;
                    if w > 0.0 {
                        wsum += w;
                        xsum += (x as f64) * w;
                        ysum += (y as f64) * w;
                    }
                }
            }
            let (cx, cy) = if wsum > 1e-6 {
                (xsum / wsum, ysum / wsum)
            } else {
                (px as f64, py as f64)
            };

            let valid = (peak_val >= 10.0) && (snr >= 1.8) && (spread <= 15.0);
            if valid { found_count += 1; }
            detections.push(Detection {
                led,
                u: cx,
                v: cy,
                peak: peak_val as f64,
                second: second_val as f64,
                snr,
                spread,
                n_frames: avail.len(),
                valid,
            });
        }
        fi += 1;
    }

    drop(stdout);
    let _ = child.kill();
    let _ = child.wait();

    // Fill any remaining if video ended early
    while detections.len() < NUM_LEDS {
        let led = detections.len();
        detections.push(Detection {
            led, u: 0.0, v: 0.0, peak: 0.0, second: 0.0, snr: 0.0,
            spread: 99.0, n_frames: 0, valid: false,
        });
    }

    println!("[{}] Detected {}/{} LEDs cleanly", name, found_count, NUM_LEDS);
    ViewResult { name, video: video.to_string(), t_start, t_end, t_step, found_count, detections }
}

fn write_json(path: &Path, views: &[ViewResult]) {
    let f = File::create(path).expect("failed to create detections_2d.json");
    let mut w = BufWriter::new(f);
    writeln!(w, "[").unwrap();
    for (vi, v) in views.iter().enumerate() {
        writeln!(w, "  {{").unwrap();
        writeln!(w, "    \"name\": \"{}\",", v.name).unwrap();
        writeln!(w, "    \"video\": \"{}\",", v.video).unwrap();
        writeln!(w, "    \"width\": {},", W).unwrap();
        writeln!(w, "    \"height\": {},", H).unwrap();
        writeln!(w, "    \"t_sweep_start\": {:.6},", v.t_start).unwrap();
        writeln!(w, "    \"t_sweep_end\": {:.6},", v.t_end).unwrap();
        writeln!(w, "    \"t_step\": {:.6},", v.t_step).unwrap();
        writeln!(w, "    \"found_count\": {},", v.found_count).unwrap();
        writeln!(w, "    \"detections\": [").unwrap();
        for (di, d) in v.detections.iter().enumerate() {
            let comma = if di + 1 < v.detections.len() { "," } else { "" };
            writeln!(
                w,
                "      {{\"led\": {}, \"u\": {:.3}, \"v\": {:.3}, \"peak\": {:.2}, \"second\": {:.2}, \"snr\": {:.2}, \"spread\": {:.2}, \"n_frames\": {}, \"valid\": {}}}{}",
                d.led, d.u, d.v, d.peak, d.second, d.snr, d.spread, d.n_frames, d.valid, comma
            ).unwrap();
        }
        writeln!(w, "    ]").unwrap();
        let vcomma = if vi + 1 < views.len() { "," } else { "" };
        writeln!(w, "  }}{}", vcomma).unwrap();
    }
    writeln!(w, "]").unwrap();
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        eprintln!("Usage: extract_2d <out_dir> <video1> [video2 ...]");
        std::process::exit(1);
    }
    let out_dir = Path::new(&args[1]);
    fs::create_dir_all(out_dir).expect("mkdir failed");

    let mut views = Vec::new();
    for vp in &args[2..] {
        views.push(extract_view(vp));
    }

    let mut counts = vec![0usize; NUM_LEDS];
    for v in &views {
        for d in &v.detections {
            if d.valid {
                counts[d.led] += 1;
            }
        }
    }
    println!("\n=== Multi-view coverage ===");
    for k in 0..=views.len() {
        let c = counts.iter().filter(|&&x| x == k).count();
        println!("  Visible in {} views: {} LEDs", k, c);
    }
    let ge2 = counts.iter().filter(|&&x| x >= 2).count();
    println!("  Visible in >=2 views: {}/{} LEDs", ge2, NUM_LEDS);

    let out_json = out_dir.join("detections_2d.json");
    write_json(&out_json, &views);
    println!("Saved {}", out_json.display());
}
