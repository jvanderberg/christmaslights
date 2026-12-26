use tree_mapper_wasm::extract::ViewExtractorCore;
use tree_mapper_wasm::solve::solve_multiview_3d;
use tree_mapper_wasm::synth::{
    generate_ground_truth, random_sim_config, render_and_extract_view, run_synthetic_benchmark,
    CameraSpec, DrapeStyle, EvalMetrics, SimConfig,
};
use tree_mapper_wasm::types::{ExtractConfig, PatternMode, SolveConfig, ViewDetections};

fn print_report(name: &str, m: &EvalMetrics) {
    println!(
        "[{name}] tier={} leds={}/{} views={:?} | tri={} ray={} int={} | reproj={:.2}px | 3D err: med={:.2}% (~{:.0}mm) tri_med={:.2}% p95={:.2}% max={:.2}% | cam_az_err={:.1}°",
        m.tier,
        m.solved_leds,
        m.expected_leds,
        m.view_found,
        m.triangulated,
        m.single_view_ray,
        m.interpolated,
        m.reproj_median_px,
        m.err_3d_median_pct,
        m.err_3d_median_mm,
        m.err_tri_median_pct,
        m.err_3d_p95_pct,
        m.err_3d_max_pct,
        m.cam_az_err_deg,
    );
}

#[test]
fn synth_01_dim_room_4views_baseline() {
    let cfg = SimConfig {
        seed: 101,
        num_real_leds: 180,
        sweep_num_leds: 180,
        contrast: 0.85,
        tree_density: 0.55,
        floor_reflectivity: 0.25,
        wall_reflectivity: 0.12,
        shake_px: 0.8,
        ae_drift: 0.04,
        ..SimConfig::default()
    };
    let (_gt, res, m) = run_synthetic_benchmark(&cfg);
    print_report("01_dim_room_4views", &m);
    assert!(res.ok);
    assert_eq!(m.tier, "full_sfm");
    assert!(m.triangulated >= 130, "expected >=130 triangulated, got {}", m.triangulated);
    assert!(m.err_3d_median_pct < 1.5, "median 3D error too high: {:.2}%", m.err_3d_median_pct);
    assert!(m.err_3d_p95_pct < 4.5, "p95 3D error too high: {:.2}%", m.err_3d_p95_pct);
    assert!(m.cam_az_err_deg < 4.0, "camera azimuth error too high: {:.1}°", m.cam_az_err_deg);
}

#[test]
fn synth_02_bright_daylight_shake_glossy_floor() {
    let cfg = SimConfig {
        seed: 202,
        num_real_leds: 180,
        sweep_num_leds: 180,
        contrast: 0.30, // bright sunlit window + room
        wall_brightness: 0.25, // dark interior walls next to blown-out window (real living room!)
        window_brightness: 1.00, // clipped 255 daylight bay window right behind tree
        tree_density: 0.65,
        floor_reflectivity: 0.42, // glossy hardwood reflections
        wall_reflectivity: 0.20,
        shake_px: 2.0, // handheld camera tremor
        ae_drift: 0.12, // shifting clouds / AE drift
        noise_sigma: 3.0,
        floor_lead_in: true,
        ..SimConfig::default()
    };
    let (_gt, res, m) = run_synthetic_benchmark(&cfg);
    print_report("02_daylight_shake_floor", &m);
    assert!(res.ok);
    assert_eq!(m.tier, "full_sfm");
    assert!(m.triangulated >= 100, "expected >=100 triangulated under tough lighting, got {}", m.triangulated);
    assert!(m.err_3d_median_pct < 2.2, "median 3D error too high: {:.2}%", m.err_3d_median_pct);
    assert!(m.err_3d_p95_pct < 7.0, "p95 3D error too high: {:.2}%", m.err_3d_p95_pct);
}

#[test]
fn synth_03_dense_tree_dead_pixels_and_autotrim() {
    let cfg = SimConfig {
        seed: 303,
        num_real_leds: 160,
        sweep_num_leds: 190, // 30 silent tail slots -> must auto-trim back near 160!
        contrast: 0.65,
        tree_density: 0.85, // very dense evergreen blocking most back-side bulbs
        floor_reflectivity: 0.30,
        wall_reflectivity: 0.15,
        shake_px: 1.4,
        dead_fraction: 0.05, // 5% physically dead bulbs
        ..SimConfig::default()
    };
    let (_gt, res, m) = run_synthetic_benchmark(&cfg);
    print_report("03_dense_dead_autotrim", &m);
    assert!(res.ok);
    assert!(
        m.solved_leds >= 155 && m.solved_leds <= 165,
        "auto-trim should land near 160 real LEDs, got {}",
        m.solved_leds
    );
    assert!(m.err_3d_median_pct < 3.0, "median 3D error too high: {:.2}%", m.err_3d_median_pct);
}

#[test]
fn synth_04_rgb_3x_multiplex() {
    let cfg = SimConfig {
        seed: 404,
        num_real_leds: 180,
        sweep_num_leds: 180,
        pattern: PatternMode::RgbMultiplex,
        contrast: 0.70,
        tree_density: 0.55,
        floor_reflectivity: 0.28,
        wall_reflectivity: 0.14,
        shake_px: 1.2,
        ..SimConfig::default()
    };
    let (_gt, res, m) = run_synthetic_benchmark(&cfg);
    print_report("04_rgb_3x_multiplex", &m);
    assert!(res.ok);
    assert_eq!(m.tier, "full_sfm");
    assert!(m.triangulated >= 115, "RGB 3x triangulated too few: {}", m.triangulated);
    assert!(m.err_3d_median_pct < 2.0, "RGB 3x median 3D error too high: {:.2}%", m.err_3d_median_pct);
}

#[test]
fn synth_05_mixed_frame_rates_and_heights() {
    let cfg = SimConfig {
        seed: 505,
        num_real_leds: 150,
        sweep_num_leds: 150,
        contrast: 0.65,
        tree_density: 0.55,
        floor_reflectivity: 0.25,
        wall_reflectivity: 0.12,
        shake_px: 1.0,
        cameras: vec![
            CameraSpec { azimuth_deg: 0.0,   height_z: -0.25, distance: 2.05, focal_rel_h: 0.62, roll_deg: -1.8, fps: 24.0, vfr_jitter: 0.04 },
            CameraSpec { azimuth_deg: 82.0,  height_z:  0.38, distance: 2.85, focal_rel_h: 0.62, roll_deg:  2.2, fps: 30.0, vfr_jitter: 0.02 },
            CameraSpec { azimuth_deg: 184.0, height_z:  0.05, distance: 2.25, focal_rel_h: 0.62, roll_deg: -1.0, fps: 60.0, vfr_jitter: 0.01 },
            CameraSpec { azimuth_deg: -84.0, height_z:  0.45, distance: 2.60, focal_rel_h: 0.62, roll_deg:  1.5, fps: 25.0, vfr_jitter: 0.03 },
        ],
        ..SimConfig::default()
    };
    let (_gt, res, m) = run_synthetic_benchmark(&cfg);
    print_report("05_mixed_fps_24_30_60", &m);
    assert!(res.ok);
    assert_eq!(m.tier, "full_sfm");
    assert!(m.err_3d_median_pct < 2.0, "mixed-FPS median 3D error too high: {:.2}%", m.err_3d_median_pct);
    assert!(m.cam_az_err_deg < 4.0, "mixed-FPS camera azimuth error too high: {:.1}°", m.cam_az_err_deg);
}

#[test]
fn synth_06_two_views_only() {
    let cfg = SimConfig {
        seed: 606,
        num_real_leds: 150,
        sweep_num_leds: 150,
        contrast: 0.75,
        tree_density: 0.45,
        floor_reflectivity: 0.20,
        wall_reflectivity: 0.10,
        shake_px: 1.0,
        cameras: vec![
            CameraSpec { azimuth_deg: 0.0,  height_z: -0.15, distance: 2.10, focal_rel_h: 0.65, roll_deg: -1.5, fps: 24.0, vfr_jitter: 0.0 },
            CameraSpec { azimuth_deg: 95.0, height_z:  0.25, distance: 2.65, focal_rel_h: 0.65, roll_deg:  2.0, fps: 24.0, vfr_jitter: 0.0 },
        ],
        ..SimConfig::default()
    };
    let (_gt, res, m) = run_synthetic_benchmark(&cfg);
    print_report("06_two_views_only", &m);
    assert!(res.ok);
    assert!(m.triangulated >= 50, "2-view triangulated too few: {}", m.triangulated);
    assert!(m.err_tri_median_pct < 2.5, "2-view triangulated median 3D error too high: {:.2}%", m.err_tri_median_pct);
}

#[test]
fn synth_07_single_view_fallback() {
    let cfg = SimConfig {
        seed: 707,
        num_real_leds: 120,
        sweep_num_leds: 120,
        contrast: 0.75,
        tree_density: 0.50,
        cameras: vec![
            CameraSpec { azimuth_deg: 0.0, height_z: 0.10, distance: 2.35, focal_rel_h: 0.65, roll_deg: 0.0, fps: 24.0, vfr_jitter: 0.0 },
        ],
        ..SimConfig::default()
    };
    let (_gt, res, m) = run_synthetic_benchmark(&cfg);
    print_report("07_single_view_fallback", &m);
    assert!(res.ok);
    assert_eq!(m.tier, "single_view_2d");
    assert!(m.single_view_ray >= 40, "expected >=40 single-view detections, got {}", m.single_view_ray);
}

#[test]
fn synth_08_rgb_3x_daylight_shake_floor() {
    let cfg = SimConfig {
        seed: 808,
        num_real_leds: 210,
        sweep_num_leds: 210,
        pattern: PatternMode::RgbMultiplex,
        contrast: 0.30, // bright sunlit window + mullions
        wall_brightness: 0.78, // bright sunlit white walls + blown-out window
        window_brightness: 1.00,
        tree_density: 0.65,
        floor_reflectivity: 0.42, // glossy hardwood floor reflections
        wall_reflectivity: 0.20,
        shake_px: 2.0,
        ae_drift: 0.12,
        noise_sigma: 3.0,
        floor_lead_in: true,
        ..SimConfig::default()
    };
    let (_gt, res, m) = run_synthetic_benchmark(&cfg);
    print_report("08_rgb_3x_daylight_shake", &m);
    assert!(res.ok);
    assert_eq!(m.tier, "full_sfm");
    assert!(m.triangulated >= 130, "RGB 3x daylight triangulated too few: {}", m.triangulated);
    assert!(m.err_3d_median_pct < 2.2, "RGB 3x daylight median 3D error too high: {:.2}%", m.err_3d_median_pct);
    assert!(m.err_3d_p95_pct < 6.0, "RGB 3x daylight p95 3D error too high: {:.2}%", m.err_3d_p95_pct);
}

#[test]
fn synth_09_rgb_3x_dense_dead_autotrim() {
    let cfg = SimConfig {
        seed: 909,
        num_real_leds: 180,
        sweep_num_leds: 210, // 30 silent tail LEDs -> auto-trim should land near 180
        pattern: PatternMode::RgbMultiplex,
        contrast: 0.65,
        tree_density: 0.85, // dense evergreen foliage
        floor_reflectivity: 0.30,
        wall_reflectivity: 0.15,
        shake_px: 1.4,
        dead_fraction: 0.05,
        ..SimConfig::default()
    };
    let (_gt, res, m) = run_synthetic_benchmark(&cfg);
    print_report("09_rgb_3x_dense_dead_trim", &m);
    assert!(res.ok);
    assert_eq!(m.tier, "full_sfm");
    assert!(
        m.solved_leds >= 174 && m.solved_leds <= 185,
        "RGB 3x auto-trim should land near 180 real LEDs, got {}",
        m.solved_leds
    );
    assert!(m.err_3d_median_pct < 2.5, "RGB 3x dense median 3D error too high: {:.2}%", m.err_3d_median_pct);
}

#[test]
fn synth_10_rgb_3x_mixed_fps_and_heights() {
    let cfg = SimConfig {
        seed: 1010,
        num_real_leds: 240,
        sweep_num_leds: 240,
        pattern: PatternMode::RgbMultiplex,
        contrast: 0.60,
        tree_density: 0.58,
        floor_reflectivity: 0.28,
        wall_reflectivity: 0.14,
        shake_px: 1.2,
        cameras: vec![
            CameraSpec { azimuth_deg: 0.0,   height_z: -0.25, distance: 2.00, focal_rel_h: 0.62, roll_deg: -2.0, fps: 24.0, vfr_jitter: 0.04 },
            CameraSpec { azimuth_deg: 82.0,  height_z:  0.40, distance: 2.85, focal_rel_h: 0.62, roll_deg:  2.2, fps: 30.0, vfr_jitter: 0.02 },
            CameraSpec { azimuth_deg: 186.0, height_z:  0.06, distance: 2.30, focal_rel_h: 0.62, roll_deg: -1.4, fps: 60.0, vfr_jitter: 0.01 },
            CameraSpec { azimuth_deg: -80.0, height_z:  0.35, distance: 2.60, focal_rel_h: 0.62, roll_deg:  1.6, fps: 25.0, vfr_jitter: 0.03 },
        ],
        ..SimConfig::default()
    };
    let (_gt, res, m) = run_synthetic_benchmark(&cfg);
    print_report("10_rgb_3x_mixed_fps", &m);
    assert!(res.ok);
    assert_eq!(m.tier, "full_sfm");
    assert!(m.err_3d_median_pct < 2.0, "RGB 3x mixed-FPS median 3D error too high: {:.2}%", m.err_3d_median_pct);
    assert!(m.cam_az_err_deg < 4.0, "RGB 3x mixed-FPS camera azimuth error too high: {:.1}°", m.cam_az_err_deg);
}

#[test]
fn synth_11_uneven_corner_angles_20_45_45_70_both_algos() {
    // Explicit heavy angle deviation: gaps of 20°, 45°, 45°, 70° (total 180° corner-tree arc!)
    // Cameras at 0°, 20°, 65°, 110°, 180° -> test the 4-view 20/45/45/70 subset (0°, 20°, 65°, 135°)!
    let cams = vec![
        CameraSpec { azimuth_deg: 0.0,   height_z: -0.30, distance: 1.95, focal_rel_h: 0.64, roll_deg: -2.2, fps: 24.0, vfr_jitter: 0.02 },
        CameraSpec { azimuth_deg: 20.0,  height_z:  0.12, distance: 2.35, focal_rel_h: 0.64, roll_deg:  1.4, fps: 30.0, vfr_jitter: 0.01 },
        CameraSpec { azimuth_deg: 65.0,  height_z:  0.42, distance: 2.85, focal_rel_h: 0.64, roll_deg: -1.8, fps: 24.0, vfr_jitter: 0.02 },
        CameraSpec { azimuth_deg: 110.0, height_z: -0.10, distance: 2.20, focal_rel_h: 0.64, roll_deg:  2.5, fps: 30.0, vfr_jitter: 0.01 },
        CameraSpec { azimuth_deg: 180.0, height_z:  0.22, distance: 2.60, focal_rel_h: 0.64, roll_deg: -1.0, fps: 24.0, vfr_jitter: 0.02 },
    ];
    // Test 4-view clustered corner [0, 20, 65, 135] (gaps 20°, 45°, 70°) + 5-view [0, 20, 65, 110, 180]
    let cams_4 = vec![cams[0].clone(), cams[1].clone(), cams[2].clone(), CameraSpec { azimuth_deg: 135.0, ..cams[3].clone() }];

    for (label, pat, cam_list) in [
        ("11a_seq_gaps_20_45_70", PatternMode::SequentialWhite, cams_4.clone()),
        ("11b_rgb_gaps_20_45_70", PatternMode::RgbMultiplex, cams_4),
        ("11c_seq_gaps_20_45_45_70", PatternMode::SequentialWhite, cams.clone()),
        ("11d_rgb_gaps_20_45_45_70", PatternMode::RgbMultiplex, cams),
    ] {
        let cfg = SimConfig {
            seed: 1111,
            num_real_leds: 150,
            sweep_num_leds: 150,
            pattern: pat,
            width: 216,
            height: 384,
            contrast: 0.50,
            tree_density: 0.60,
            floor_reflectivity: 0.30,
            wall_reflectivity: 0.15,
            shake_px: 1.5,
            cameras: cam_list,
            ..SimConfig::default()
        };
        let (_gt, res, m) = run_synthetic_benchmark(&cfg);
        print_report(label, &m);
        assert!(res.ok, "{label} failed to solve");
        assert_eq!(m.tier, "full_sfm", "{label} did not lock full_sfm");
        assert!(m.err_tri_median_pct < 2.0, "{label} triangulated 3D error too high: {:.2}%", m.err_tri_median_pct);
        assert!(m.cam_az_err_deg < 4.5, "{label} cam az error too high: {:.1}°", m.cam_az_err_deg);
    }
}

#[test]
fn synth_12_three_views_uneven_both_algos() {
    let layouts: [(&str, Vec<CameraSpec>); 2] = [
        (
            "wide_3v_0_105_235",
            vec![
                CameraSpec { azimuth_deg: 0.0,    height_z: -0.20, distance: 2.10, focal_rel_h: 0.64, roll_deg: -2.0, fps: 24.0, vfr_jitter: 0.02 },
                CameraSpec { azimuth_deg: 105.0,  height_z:  0.35, distance: 2.75, focal_rel_h: 0.64, roll_deg:  1.8, fps: 30.0, vfr_jitter: 0.02 },
                CameraSpec { azimuth_deg: -125.0, height_z:  0.05, distance: 2.35, focal_rel_h: 0.64, roll_deg: -1.2, fps: 24.0, vfr_jitter: 0.02 },
            ],
        ),
        (
            "corner_3v_0_35_115",
            vec![
                CameraSpec { azimuth_deg: 0.0,   height_z:  0.25, distance: 2.25, focal_rel_h: 0.64, roll_deg:  1.5, fps: 24.0, vfr_jitter: 0.01 },
                CameraSpec { azimuth_deg: 35.0,  height_z: -0.25, distance: 2.05, focal_rel_h: 0.64, roll_deg: -2.0, fps: 30.0, vfr_jitter: 0.01 },
                CameraSpec { azimuth_deg: 115.0, height_z:  0.15, distance: 2.80, focal_rel_h: 0.64, roll_deg:  1.0, fps: 24.0, vfr_jitter: 0.01 },
            ],
        ),
    ];

    for (l_name, cams) in &layouts {
        for (p_name, pat) in [("seq", PatternMode::SequentialWhite), ("rgb", PatternMode::RgbMultiplex)] {
            let label = format!("12_{p_name}_{l_name}");
            let cfg = SimConfig {
                seed: 1212,
                num_real_leds: 150,
                sweep_num_leds: 150,
                pattern: pat,
                width: 216,
                height: 384,
                contrast: 0.50,
                tree_density: 0.60,
                floor_reflectivity: 0.30,
                wall_reflectivity: 0.14,
                shake_px: 1.4,
                cameras: cams.clone(),
                ..SimConfig::default()
            };
            let (_gt, res, m) = run_synthetic_benchmark(&cfg);
            print_report(&label, &m);
            assert!(res.ok, "{label} failed to solve");
            assert_eq!(m.tier, "full_sfm", "{label} tier={}", m.tier);
            assert!(m.err_tri_median_pct < 2.2, "{label} tri median 3D error too high: {:.2}%", m.err_tri_median_pct);
            assert!(m.cam_az_err_deg < 4.5, "{label} cam az error too high: {:.1}°", m.cam_az_err_deg);
        }
    }
}

fn run_monte_carlo(tag: &str, pattern: PatternMode, seeds: &[u64]) {
    // Run randomized scenarios in parallel across CPU cores (each uses ~4 MB RAM!)
    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(seeds.len().max(1));
    let chunk_size = (seeds.len() + n_threads - 1) / n_threads;

    let results: Vec<(u64, SimConfig, bool, EvalMetrics)> = std::thread::scope(|s| {
        let mut handles = Vec::new();
        for chunk in seeds.chunks(chunk_size) {
            handles.push(s.spawn(move || {
                chunk
                    .iter()
                    .map(|&seed| {
                        let cfg = random_sim_config(seed, pattern);
                        let (_gt, res, m) = run_synthetic_benchmark(&cfg);
                        (seed, cfg, res.ok, m)
                    })
                    .collect::<Vec<_>>()
            }));
        }
        let mut all = Vec::with_capacity(seeds.len());
        for h in handles {
            all.extend(h.join().unwrap());
        }
        all
    });

    let mut full_sfm_cnt = 0usize;
    let mut ok_cnt = 0usize;
    let mut tri_meds = Vec::new();
    let mut all_meds = Vec::new();
    let mut az_errs = Vec::new();

    for (seed, cfg, ok, m) in &results {
        let az_list: Vec<i32> = cfg.cameras.iter().map(|c| c.azimuth_deg.round() as i32).collect();
        println!(
            "[{tag} seed={seed:4}] {}v az={:?} dens={:.2} wall={:.2} win={:.2} ctr={:.2} flr={:.2} shk={:.1} => tier={} leds={}/{} tri={} tri_med={:.2}% (~{:.0}mm) az_err={:.1}°",
            cfg.cameras.len(),
            az_list,
            cfg.tree_density,
            cfg.wall_brightness,
            cfg.window_brightness,
            cfg.contrast,
            cfg.floor_reflectivity,
            cfg.shake_px,
            m.tier,
            m.solved_leds,
            m.expected_leds,
            m.triangulated,
            m.err_tri_median_pct,
            m.err_tri_median_pct / 100.0 * 2130.0,
            m.cam_az_err_deg,
        );
        if *ok {
            ok_cnt += 1;
            if m.tier == "full_sfm" {
                full_sfm_cnt += 1;
            }
            tri_meds.push(m.err_tri_median_pct);
            all_meds.push(m.err_3d_median_pct);
            az_errs.push(m.cam_az_err_deg);
        }
    }

    tri_meds.sort_by(|a, b| a.partial_cmp(b).unwrap());
    all_meds.sort_by(|a, b| a.partial_cmp(b).unwrap());
    az_errs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = seeds.len();
    let med_tri = tri_meds[tri_meds.len() / 2];
    let p90_tri = tri_meds[(tri_meds.len() * 9 / 10).min(tri_meds.len() - 1)];
    let max_tri = *tri_meds.last().unwrap_or(&99.0);
    let med_az = az_errs[az_errs.len() / 2];
    println!(
        "=== {tag} SUMMARY ({n} randomized runs): ok={ok_cnt}/{n} full_sfm={full_sfm_cnt}/{n} | tri_3D_err: med={med_tri:.2}% (~{:.0}mm) p90={p90_tri:.2}% worst={max_tri:.2}% | med_cam_az_err={med_az:.1}° ===",
        med_tri / 100.0 * 2130.0
    );
    assert_eq!(ok_cnt, n, "{tag}: some randomized scenarios failed completely!");
    assert!(full_sfm_cnt * 10 >= n * 8, "{tag}: expected >=80% full_sfm, got {full_sfm_cnt}/{n}");
    assert!(med_tri < 1.5, "{tag}: median triangulated 3D error across random runs too high: {med_tri:.2}%");
    assert!(med_az < 3.5, "{tag}: median camera azimuth error too high: {med_az:.1}°");
}

#[test]
fn synth_13_monte_carlo_sequential_30_random() {
    let seeds: Vec<u64> = (1..=30).map(|i| 5000 + i * 37).collect();
    run_monte_carlo("MC_SEQ", PatternMode::SequentialWhite, &seeds);
}

#[test]
fn synth_14_monte_carlo_rgb3x_30_random() {
    let seeds: Vec<u64> = (1..=30).map(|i| 7000 + i * 41).collect();
    run_monte_carlo("MC_RGB", PatternMode::RgbMultiplex, &seeds);
}

#[test]
fn synth_15_ab_tripod_vs_handheld_matrix() {
    // Paired A/B benchmark across 6 randomized trees/rooms per bucket comparing:
    //   Tripod (shake = 0.0 px) vs Handheld (shake = 1.8 px)
    // across Dim Room, Bright Daylight + Blown-out Window, Dense Tree, and Vertical Zig-Zag Drape.
    struct Bucket {
        name: &'static str,
        pattern: PatternMode,
        contrast: f64,
        wall: f64,
        win: f64,
        density: f64,
        floor: f64,
        drape: Option<DrapeStyle>,
    }
    let buckets = [
        Bucket { name: "Dim Room (Seq)",       pattern: PatternMode::SequentialWhite, contrast: 0.85, wall: 0.12, win: 0.10, density: 0.55, floor: 0.20, drape: None },
        Bucket { name: "Dim Room (RGB 3x)",    pattern: PatternMode::RgbMultiplex,    contrast: 0.85, wall: 0.12, win: 0.10, density: 0.55, floor: 0.20, drape: None },
        Bucket { name: "Daylight+Win (Seq)",   pattern: PatternMode::SequentialWhite, contrast: 0.32, wall: 0.40, win: 1.00, density: 0.62, floor: 0.40, drape: None },
        Bucket { name: "Daylight+Win (RGB 3x)",pattern: PatternMode::RgbMultiplex,    contrast: 0.32, wall: 0.40, win: 1.00, density: 0.62, floor: 0.40, drape: None },
        Bucket { name: "Dense 0.85 (Seq)",     pattern: PatternMode::SequentialWhite, contrast: 0.60, wall: 0.30, win: 0.60, density: 0.85, floor: 0.30, drape: None },
        Bucket { name: "Dense 0.85 (RGB 3x)",  pattern: PatternMode::RgbMultiplex,    contrast: 0.60, wall: 0.30, win: 0.60, density: 0.85, floor: 0.30, drape: None },
        Bucket { name: "ZigZag Drape (Seq)",   pattern: PatternMode::SequentialWhite, contrast: 0.60, wall: 0.35, win: 0.70, density: 0.60, floor: 0.28, drape: Some(DrapeStyle::VerticalZigZag) },
        Bucket { name: "ZigZag Drape (RGB 3x)",pattern: PatternMode::RgbMultiplex,    contrast: 0.60, wall: 0.35, win: 0.70, density: 0.60, floor: 0.28, drape: Some(DrapeStyle::VerticalZigZag) },
    ];

    let seeds: [u64; 6] = [9001, 9017, 9033, 9049, 9065, 9081];
    println!("\n=== PAIRED A/B BENCHMARK: TRIPOD (shake=0.0px) vs HANDHELD (shake=1.8px) ===");
    println!("{:<22} | {:^34} | {:^34}", "Scenario", "TRIPOD (shake=0)", "HANDHELD (shake=1.8px)");
    println!("{}", "-".repeat(96));

    for b in &buckets {
        let mut jobs = Vec::with_capacity(seeds.len() * 2);
        for &seed in &seeds {
            let mut base = random_sim_config(seed, b.pattern);
            base.contrast = b.contrast;
            base.wall_brightness = b.wall;
            base.window_brightness = b.win;
            base.tree_density = b.density;
            base.floor_reflectivity = b.floor;
            if let Some(d) = b.drape {
                base.drape = d;
            }
            let mut tripod = base.clone();
            tripod.shake_px = 0.0;
            let mut handheld = base;
            handheld.shake_px = 1.8;
            jobs.push((true, tripod));
            jobs.push((false, handheld));
        }

        let out: Vec<(bool, EvalMetrics)> = std::thread::scope(|s| {
            let handles: Vec<_> = jobs
                .into_iter()
                .map(|(is_t, cfg)| s.spawn(move || (is_t, run_synthetic_benchmark(&cfg).2)))
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });

        let summarize = |want_tripod: bool| {
            let mut errs: Vec<f64> = Vec::new();
            let mut reprojs: Vec<f64> = Vec::new();
            let mut azs: Vec<f64> = Vec::new();
            let mut tri_pcts: Vec<f64> = Vec::new();
            let mut full = 0usize;
            for (is_t, m) in &out {
                if *is_t != want_tripod {
                    continue;
                }
                if m.tier == "full_sfm" {
                    full += 1;
                }
                errs.push(m.err_tri_median_pct);
                reprojs.push(m.reproj_median_px);
                azs.push(m.cam_az_err_deg);
                tri_pcts.push(100.0 * m.triangulated as f64 / m.expected_leds.max(1) as f64);
            }
            errs.sort_by(|a, c| a.partial_cmp(c).unwrap());
            reprojs.sort_by(|a, c| a.partial_cmp(c).unwrap());
            azs.sort_by(|a, c| a.partial_cmp(c).unwrap());
            tri_pcts.sort_by(|a, c| a.partial_cmp(c).unwrap());
            let mid = errs.len() / 2;
            (full, errs.len(), errs[mid], reprojs[mid], azs[mid], tri_pcts[mid])
        };

        let t = summarize(true);
        let h = summarize(false);
        println!(
            "{:<22} | {}/{} {:4.0}%tri {:4.2}px {:4.2}%({:2.0}mm) {:3.1}° | {}/{} {:4.0}%tri {:4.2}px {:4.2}%({:2.0}mm) {:3.1}°",
            b.name,
            t.0, t.1, t.5, t.3, t.2, t.2 / 100.0 * 2130.0, t.4,
            h.0, h.1, h.5, h.3, h.2, h.2 / 100.0 * 2130.0, h.4,
        );
        assert!(t.2 < 1.0, "Tripod {} 3D err too high: {:.2}%", b.name, t.2);
        assert!(h.2 < 1.8, "Handheld {} 3D err too high: {:.2}%", b.name, h.2);
    }
}

/// Regression test for IMG_6359-style repeated calibration cycle:
/// When a recording continues past the blue end flash into a second, *brighter* green flash,
/// sync lock must still lock onto the true start green flash to exact single-frame precision
/// (zero +1 LED slip on t_sweep_start / t_step).
#[test]
fn synth_16_repeated_flash_sync_precision() {
    let fps = 24.0;
    let dt = 1.0 / fps;
    let num_leds = 500usize;
    let nominal_step_s = 0.12029;
    let true_g_start = 2.835;
    let true_g_end = 3.3575; // half-second green flash ending between frame 80 (3.3367) and 81 (3.3783)
    let true_sweep_start = true_g_end + 0.515;
    let true_sweep_end = true_sweep_start + (num_leds as f64) * nominal_step_s;
    let true_b_start = true_sweep_end + 0.515;
    let true_b_end = true_b_start + 1.0;
    // A second, BRIGHTER green flash 3.5s after blue end (mimicking IMG_6359 at t=69s!)
    let repeat_g_start = true_b_end + 3.5;
    let repeat_g_end = repeat_g_start + 1.0;
    let total_dur = repeat_g_end + 2.0;
    let n_frames = (total_dur * fps).ceil() as usize;

    let mut ts = Vec::with_capacity(n_frames);
    let mut r = Vec::with_capacity(n_frames);
    let mut g = Vec::with_capacity(n_frames);
    let mut b = Vec::with_capacity(n_frames);
    let mut g_hi = Vec::with_capacity(n_frames);
    let mut b_hi = Vec::with_capacity(n_frames);

    for i in 0..n_frames {
        let t = i as f64 * dt;
        ts.push(t);
        let rv = 140.0;
        let mut gv = 132.0;
        let mut bv = 110.0;
        let mut ghi = 0.0;
        let mut bhi = 0.0;
        if t >= true_g_start && t <= true_g_end {
            gv += 8.0; // real start flash (dimmer)
            ghi = 2.5;
        } else if t >= true_b_start && t <= true_b_end {
            bv += 28.0;
            bhi = 10.0;
        } else if t >= repeat_g_start && t <= repeat_g_end {
            gv += 13.0; // repeat flash at end of clip (brighter!)
            ghi = 5.0;
        }
        r.push(rv);
        g.push(gv);
        b.push(bv);
        g_hi.push(ghi);
        b_hi.push(bhi);
    }

    let cfg = ExtractConfig {
        name: "repeat_flash_cam".into(),
        width: 360,
        height: 640,
        num_leds,
        pattern: PatternMode::SequentialWhite,
        nominal_step_ms: 120.3,
    };
    let mut core = ViewExtractorCore::new(cfg);
    core.set_sync_series(&ts, &r, &g, &b, &g_hi, &b_hi);
    let sync = core.finalize_sync();
    assert!(sync.ok, "sync failed: {:?}", sync.error);
    assert_eq!(sync.sync_mode, "green_blue");

    let start_err_ms = (sync.t_sweep_start - true_sweep_start).abs() * 1000.0;
    let end_err_ms = (sync.t_sweep_end - true_sweep_end).abs() * 1000.0;
    let step_err_ms = (sync.t_step - nominal_step_s).abs() * 1000.0;
    println!(
        "[16_repeat_flash] start_err={:.1}ms end_err={:.1}ms step={:.3}ms (err={:.3}ms)",
        start_err_ms,
        end_err_ms,
        sync.t_step * 1000.0,
        step_err_ms
    );
    assert!(
        start_err_ms < 30.0,
        "t_sweep_start drifted by {:.1}ms (must be < 1 frame = 30ms)",
        start_err_ms
    );
    assert!(
        end_err_ms < 30.0,
        "t_sweep_end drifted by {:.1}ms (must be < 1 frame = 30ms)",
        end_err_ms
    );
    assert!(
        step_err_ms < 0.08,
        "t_step drifted by {:.3}ms (expected {:.3}ms)",
        step_err_ms,
        nominal_step_s * 1000.0
    );
}

/// Regression test for browser 360x640 WASM safety:
/// 1) Valid detections with spread in (7.0, 10.0] must never panic with key-not-found (`unreachable`).
/// 2) Mid-sweep truncated provisional snapshots (20%, 42%, 65%, 86%, 100%) across 1..4 views must never panic.
/// 3) Cross-view t_step timing mismatch (>0.15%) must emit a diagnostic warning.
#[test]
fn synth_17_high_spread_and_provisional_safety() {
    let cfg = SimConfig {
        seed: 1717,
        width: 360,
        height: 640,
        num_real_leds: 180,
        sweep_num_leds: 180,
        contrast: 0.70,
        tree_density: 0.60,
        floor_reflectivity: 0.30,
        shake_px: 1.2,
        ..SimConfig::default()
    };
    let gt = generate_ground_truth(&cfg);
    let mut views: Vec<ViewDetections> = (0..cfg.cameras.len())
        .map(|ci| render_and_extract_view(&gt, &cfg, ci, None::<fn(usize, f64, &[u8])>))
        .collect();

    // Inject high-spread valid detections (8.5..9.8 px, above 360x640 max_relaxed_spread=7.0)
    for v in &mut views {
        for (i, d) in v.detections.iter_mut().enumerate() {
            if d.valid && i % 4 == 0 {
                d.spread = 9.4;
            }
        }
    }

    // Exercise every mid-sweep provisional snapshot across 1..4 views
    for c in 0..views.len() {
        for &frac in &[0.20, 0.42, 0.65, 0.86, 1.0] {
            let mut snap = views[..=c].to_vec();
            let cutoff = ((cfg.sweep_num_leds as f64) * frac) as usize;
            for d in snap[c].detections.iter_mut().skip(cutoff) {
                d.valid = false;
                d.peak = 0.0;
                d.snr = 0.0;
                d.spread = 99.0;
            }
            let r = solve_multiview_3d(
                &snap,
                &SolveConfig {
                    auto_trim: false,
                    override_num_leds: None,
                },
            );
            assert!(r.ok, "provisional solve failed at cam={} frac={}", c, frac);
        }
    }

    let full = solve_multiview_3d(&views, &SolveConfig::default());
    assert!(full.ok);
    assert_eq!(full.fallback_tier, "full_sfm");
    assert!(
        !full.warnings.iter().any(|w| w.contains("Timing mismatch")),
        "unexpected timing warning on aligned views: {:?}",
        full.warnings
    );

    // Now simulate a 1-LED timing slip on view 2 (120.04ms vs 120.29ms = 0.21% skew)
    let mut skewed = views.clone();
    skewed[2].t_step *= 0.9979;
    let r_skew = solve_multiview_3d(&skewed, &SolveConfig::default());
    assert!(
        r_skew.warnings.iter().any(|w| w.contains("Timing mismatch")),
        "expected Timing mismatch warning when view 2 t_step is skewed by 0.21%, got: {:?}",
        r_skew.warnings
    );
}

/// Regression test for glossy-floor multi-LED reflection spikes & single-view ray envelope:
/// Verifies that glossy floor reflections on a dense tree with floor lead-in wire stay tightly
/// bounded (no 4-5 inch upper-right single-view protrusions, no floor reflection teleportation).
#[test]
fn synth_18_floor_reflections_and_ray_envelope() {
    let cfg = SimConfig {
        seed: 1818,
        width: 360,
        height: 640,
        num_real_leds: 220,
        sweep_num_leds: 220,
        contrast: 0.45,
        wall_brightness: 0.65,
        window_brightness: 0.95,
        tree_density: 0.72,
        floor_reflectivity: 0.50, // heavy glossy hardwood floor reflections
        wall_reflectivity: 0.20,
        shake_px: 1.4,
        floor_lead_in: true,
        ..SimConfig::default()
    };
    let (_gt, res, m) = run_synthetic_benchmark(&cfg);
    print_report("18_glossy_floor_ray_env", &m);
    assert!(res.ok);
    assert_eq!(m.tier, "full_sfm");
    assert!(m.err_3d_median_pct < 1.0, "median 3D err too high: {:.2}%", m.err_3d_median_pct);
    assert!(m.err_3d_p95_pct < 2.5, "p95 3D err too high: {:.2}%", m.err_3d_p95_pct);
    assert!(m.err_3d_max_pct < 25.0, "max 3D outlier too large: {:.2}%", m.err_3d_max_pct);
}
