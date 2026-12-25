//! CLI to generate playable synthetic .mp4 calibration videos + ground_truth.json
//! for uploading straight into the TreeMap 3D browser app.
//!
//! Usage:
//!   cargo run --release --bin synth_videos -- --out /tmp/synth_tree --contrast 0.45 --density 0.65 --shake 1.8 --floor 0.35

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tree_mapper_wasm::synth::{generate_ground_truth, render_and_extract_view, SimConfig};
use tree_mapper_wasm::types::PatternMode;

fn parse_arg(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].clone())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out_dir = PathBuf::from(parse_arg(&args, "--out").unwrap_or_else(|| "/tmp/treemap_synth".into()));
    fs::create_dir_all(&out_dir).expect("failed to create output directory");

    let mut cfg = SimConfig {
        width: 360,
        height: 640,
        num_real_leds: parse_arg(&args, "--leds").and_then(|s| s.parse().ok()).unwrap_or(200),
        sweep_num_leds: parse_arg(&args, "--sweep").and_then(|s| s.parse().ok()).unwrap_or(200),
        contrast: parse_arg(&args, "--contrast").and_then(|s| s.parse().ok()).unwrap_or(0.55),
        wall_brightness: parse_arg(&args, "--wall-bright").and_then(|s| s.parse().ok()).unwrap_or(0.32),
        window_brightness: parse_arg(&args, "--window-bright").and_then(|s| s.parse().ok()).unwrap_or(0.95),
        tree_density: parse_arg(&args, "--density").and_then(|s| s.parse().ok()).unwrap_or(0.65),
        floor_reflectivity: parse_arg(&args, "--floor").and_then(|s| s.parse().ok()).unwrap_or(0.32),
        wall_reflectivity: parse_arg(&args, "--wall").and_then(|s| s.parse().ok()).unwrap_or(0.15),
        shake_px: parse_arg(&args, "--shake").and_then(|s| s.parse().ok()).unwrap_or(1.6),
        ae_drift: parse_arg(&args, "--drift").and_then(|s| s.parse().ok()).unwrap_or(0.08),
        dead_fraction: parse_arg(&args, "--dead").and_then(|s| s.parse().ok()).unwrap_or(0.02),
        pattern: match parse_arg(&args, "--pattern").as_deref() {
            Some("rgb") | Some("rgb_multiplex") => PatternMode::RgbMultiplex,
            _ => PatternMode::SequentialWhite,
        },
        ..SimConfig::default()
    };
    if cfg.sweep_num_leds < cfg.num_real_leds {
        cfg.sweep_num_leds = cfg.num_real_leds;
    }

    let gt = generate_ground_truth(&cfg);
    let gt_json = serde_json::json!({
        "config": {
            "num_real_leds": cfg.num_real_leds,
            "sweep_num_leds": cfg.sweep_num_leds,
            "contrast": cfg.contrast,
            "tree_density": cfg.tree_density,
            "floor_reflectivity": cfg.floor_reflectivity,
            "wall_reflectivity": cfg.wall_reflectivity,
            "shake_px": cfg.shake_px,
        },
        "leds": gt.leds.iter().enumerate().map(|(i, p)| serde_json::json!({
            "i": i, "x": p.x, "y": p.y, "z": p.z, "dead": gt.dead[i],
        })).collect::<Vec<_>>(),
    });
    fs::write(out_dir.join("ground_truth.json"), serde_json::to_string_pretty(&gt_json).unwrap()).unwrap();

    for ci in 0..cfg.cameras.len() {
        let mp4_path = out_dir.join(format!("synth_cam_{}.mp4", ci));
        let fps = cfg.cameras[ci].fps;
        let mut child = Command::new("ffmpeg")
            .args([
                "-y", "-v", "error",
                "-f", "rawvideo", "-pix_fmt", "rgba",
                "-s", &format!("{}x{}", cfg.width, cfg.height),
                "-r", &format!("{:.2}", fps),
                "-i", "-",
                "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "18",
                "-movflags", "+faststart",
                mp4_path.to_str().unwrap(),
            ])
            .stdin(Stdio::piped())
            .spawn()
            .expect("ffmpeg failed to start");

        let mut stdin = child.stdin.take().unwrap();
        let view = render_and_extract_view(&gt, &cfg, ci, Some(|_fi: usize, _t: f64, rgba: &[u8]| {
            let _ = stdin.write_all(rgba);
        }));
        drop(stdin);
        let status = child.wait().unwrap();
        assert!(status.success(), "ffmpeg failed on cam {}", ci);
        println!(
            "Wrote {} ({}x{} @ {:.0}fps, {} strict detections)",
            mp4_path.display(), cfg.width, cfg.height, fps, view.found_count
        );
    }
    println!("Saved ground truth to {}", out_dir.join("ground_truth.json").display());
}
