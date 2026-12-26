use std::collections::BTreeMap;
use nalgebra::{DMatrix, DVector, Matrix2x3, Matrix3, Matrix3x4, Matrix4, Matrix6, Vector2, Vector3, Vector6};
use crate::types::{Camera3D, CoverageCounts, Led3D, SolveConfig, SolveResult, ViewDetections};

type ObsMap = BTreeMap<usize, Vector2<f64>>;

#[derive(Clone, Copy)]
struct CamPose {
    r: Matrix3<f64>,
    t: Vector3<f64>,
}

impl CamPose {
    fn identity() -> Self {
        Self {
            r: Matrix3::identity(),
            t: Vector3::zeros(),
        }
    }
    fn center(&self) -> Vector3<f64> {
        -(self.r.transpose() * self.t)
    }
    fn proj_matrix(&self, f: f64, cx: f64, cy: f64) -> Matrix3x4<f64> {
        let k = Matrix3::new(f, 0.0, cx, 0.0, f, cy, 0.0, 0.0, 1.0);
        let mut rt = Matrix3x4::zeros();
        rt.fixed_view_mut::<3, 3>(0, 0).copy_from(&self.r);
        rt.fixed_view_mut::<3, 1>(0, 3).copy_from(&self.t);
        k * rt
    }
    fn project(&self, x: &Vector3<f64>, f: f64, cx: f64, cy: f64) -> Option<Vector2<f64>> {
        let xc = self.r * x + self.t;
        if xc.z <= 1e-4 {
            return None;
        }
        Some(Vector2::new(f * (xc.x / xc.z) + cx, f * (xc.y / xc.z) + cy))
    }
}

struct Rng(u64);
impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn sample_distinct(&mut self, n: usize, k: usize) -> Vec<usize> {
        let mut out = Vec::with_capacity(k);
        while out.len() < k {
            let v = (self.next_u64() as usize) % n;
            if !out.contains(&v) {
                out.push(v);
            }
        }
        out
    }
}

fn rodrigues_to_mat(w: &Vector3<f64>) -> Matrix3<f64> {
    let theta = w.norm();
    if theta < 1e-10 {
        return Matrix3::new(
            1.0, -w.z, w.y,
            w.z, 1.0, -w.x,
            -w.y, w.x, 1.0,
        );
    }
    let u = w / theta;
    let k = Matrix3::new(
        0.0, -u.z, u.y,
        u.z, 0.0, -u.x,
        -u.y, u.x, 0.0,
    );
    Matrix3::identity() + k * theta.sin() + (k * k) * (1.0 - theta.cos())
}

fn skew(v: &Vector3<f64>) -> Matrix3<f64> {
    Matrix3::new(
        0.0, -v.z, v.y,
        v.z, 0.0, -v.x,
        -v.y, v.x, 0.0,
    )
}

fn median_val(vals: &[f64]) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut v = vals.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v[v.len() / 2]
}

fn percentile_val(vals: &[f64], p: f64) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut v = vals.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let idx = ((p / 100.0) * (v.len() - 1) as f64).round() as usize;
    v[idx.min(v.len() - 1)]
}

/// DLT triangulation of one 3D point from >= 2 views via 4x4 A^T A eigen-decomposition.
fn triangulate_dlt(obs: &[(Vector2<f64>, Matrix3x4<f64>)]) -> Option<Vector3<f64>> {
    if obs.len() < 2 {
        return None;
    }
    let mut ata = Matrix4::<f64>::zeros();
    for (uv, p) in obs {
        let r0 = p.row(0);
        let r1 = p.row(1);
        let r2 = p.row(2);
        let row_u = (uv.x * r2 - r0).transpose();
        let row_v = (uv.y * r2 - r1).transpose();
        ata += row_u * row_u.transpose() + row_v * row_v.transpose();
    }
    let eig = ata.symmetric_eigen();
    let mut min_idx = 0usize;
    let mut min_val = eig.eigenvalues[0];
    for i in 1..4 {
        if eig.eigenvalues[i] < min_val {
            min_val = eig.eigenvalues[i];
            min_idx = i;
        }
    }
    let v = eig.eigenvectors.column(min_idx);
    if v[3].abs() < 1e-10 {
        return None;
    }
    Some(Vector3::new(v[0] / v[3], v[1] / v[3], v[2] / v[3]))
}

/// Normalized 8-point Essential matrix from 8+ calibrated normalized point pairs.
fn essential_from_points(p0: &[Vector2<f64>], p1: &[Vector2<f64>]) -> Option<Matrix3<f64>> {
    let n = p0.len();
    if n < 8 {
        return None;
    }
    let mut ata = DMatrix::<f64>::zeros(9, 9);
    for i in 0..n {
        let (x0, y0) = (p0[i].x, p0[i].y);
        let (x1, y1) = (p1[i].x, p1[i].y);
        let r = [
            x1 * x0, x1 * y0, x1,
            y1 * x0, y1 * y0, y1,
            x0, y0, 1.0,
        ];
        for a in 0..9 {
            for b in a..9 {
                let v = r[a] * r[b];
                ata[(a, b)] += v;
                if a != b {
                    ata[(b, a)] += v;
                }
            }
        }
    }
    let eig = ata.symmetric_eigen();
    let mut min_idx = 0usize;
    let mut min_val = eig.eigenvalues[0];
    for i in 1..9 {
        if eig.eigenvalues[i] < min_val {
            min_val = eig.eigenvalues[i];
            min_idx = i;
        }
    }
    let h = eig.eigenvectors.column(min_idx);
    let e_raw = Matrix3::new(
        h[0], h[1], h[2],
        h[3], h[4], h[5],
        h[6], h[7], h[8],
    );
    // Project onto Essential manifold: singular values (1, 1, 0)
    let esvd = e_raw.svd(true, true);
    let u = esvd.u?;
    let v_t = esvd.v_t?;
    let mut e = u * Matrix3::from_diagonal(&Vector3::new(1.0, 1.0, 0.0)) * v_t;
    let nrm = e.norm();
    if nrm < 1e-12 {
        return None;
    }
    e /= nrm;
    Some(e)
}

fn sampson_error_px(e: &Matrix3<f64>, p0: &Vector2<f64>, p1: &Vector2<f64>, f: f64) -> f64 {
    let x0 = Vector3::new(p0.x, p0.y, 1.0);
    let x1 = Vector3::new(p1.x, p1.y, 1.0);
    let ex0 = e * x0;
    let etx1 = e.transpose() * x1;
    let num = x1.dot(&ex0);
    let den = ex0.x * ex0.x + ex0.y * ex0.y + etx1.x * etx1.x + etx1.y * etx1.y;
    if den < 1e-12 {
        return 1e9;
    }
    (num.abs() / den.sqrt()) * f
}

/// Decompose Essential matrix E into the unique (R, t) passing chirality check.
fn recover_pose_from_essential(
    e: &Matrix3<f64>,
    pts0_px: &[Vector2<f64>],
    pts1_px: &[Vector2<f64>],
    f: f64,
    cx: f64,
    cy: f64,
) -> Option<(CamPose, usize, f64)> {
    let svd = e.svd(true, true);
    let mut u = svd.u?;
    let mut vt = svd.v_t?;
    if u.determinant() < 0.0 {
        u = -u;
    }
    if vt.determinant() < 0.0 {
        vt = -vt;
    }
    let w = Matrix3::new(0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0);
    let r1 = u * w * vt;
    let r2 = u * w.transpose() * vt;
    let t_dir = u.column(2).into_owned();

    let cands = [
        CamPose { r: r1, t: t_dir },
        CamPose { r: r1, t: -t_dir },
        CamPose { r: r2, t: t_dir },
        CamPose { r: r2, t: -t_dir },
    ];
    let pose0 = CamPose::identity();
    let p0_mat = pose0.proj_matrix(f, cx, cy);

    let mut best: Option<(CamPose, usize, f64)> = None;
    for cand in &cands {
        if cand.r.determinant() < 0.0 {
            continue;
        }
        let p1_mat = cand.proj_matrix(f, cx, cy);
        let c1 = cand.center();
        let mut good = 0usize;
        let mut angles = Vec::new();
        for i in 0..pts0_px.len() {
            if let Some(x) = triangulate_dlt(&[(pts0_px[i], p0_mat), (pts1_px[i], p1_mat)]) {
                let z0 = x.z;
                let z1 = (cand.r * x + cand.t).z;
                if z0 > 0.05 && z1 > 0.05 && z0 < 200.0 && z1 < 200.0 {
                    good += 1;
                    let v0 = x.normalize();
                    let v1 = (x - c1).normalize();
                    let ang = v0.dot(&v1).clamp(-1.0, 1.0).acos().to_degrees();
                    angles.push(ang);
                }
            }
        }
        let med_ang = median_val(&angles);
        if best.as_ref().map_or(true, |b| good > b.1) {
            best = Some((*cand, good, med_ang));
        }
    }
    best
}

fn find_essential_ransac(
    pts0_px: &[Vector2<f64>],
    pts1_px: &[Vector2<f64>],
    f: f64,
    cx: f64,
    cy: f64,
    px_scale: f64,
) -> Option<(CamPose, Vec<bool>, usize, f64)> {
    let n = pts0_px.len();
    if n < 12 {
        return None;
    }
    let norm0: Vec<Vector2<f64>> = pts0_px
        .iter()
        .map(|p| Vector2::new((p.x - cx) / f, (p.y - cy) / f))
        .collect();
    let norm1: Vec<Vector2<f64>> = pts1_px
        .iter()
        .map(|p| Vector2::new((p.x - cx) / f, (p.y - cy) / f))
        .collect();

    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (n as u64));
    let mut best_e: Option<Matrix3<f64>> = None;
    let mut best_inliers = vec![false; n];
    let mut best_count = 0usize;
    let thr_px = (5.0 * px_scale).max(3.5);

    let iters = 900;
    let mut s0 = Vec::with_capacity(8);
    let mut s1 = Vec::with_capacity(8);
    for _ in 0..iters {
        let idxs = rng.sample_distinct(n, 8);
        s0.clear();
        s1.clear();
        for &k in &idxs {
            s0.push(norm0[k]);
            s1.push(norm1[k]);
        }
        let Some(e) = essential_from_points(&s0, &s1) else {
            continue;
        };
        let mut cnt = 0usize;
        for i in 0..n {
            if sampson_error_px(&e, &norm0[i], &norm1[i], f) < thr_px {
                cnt += 1;
            }
        }
        if cnt > best_count {
            best_count = cnt;
            best_e = Some(e);
            for i in 0..n {
                best_inliers[i] = sampson_error_px(&e, &norm0[i], &norm1[i], f) < thr_px;
            }
        }
    }

    if best_count < 10 {
        return None;
    }
    // Refit E on all inliers
    let in0: Vec<Vector2<f64>> = (0..n).filter(|&i| best_inliers[i]).map(|i| norm0[i]).collect();
    let in1: Vec<Vector2<f64>> = (0..n).filter(|&i| best_inliers[i]).map(|i| norm1[i]).collect();
    let e_ref = essential_from_points(&in0, &in1).or(best_e)?;

    let in0_px: Vec<Vector2<f64>> = (0..n).filter(|&i| best_inliers[i]).map(|i| pts0_px[i]).collect();
    let in1_px: Vec<Vector2<f64>> = (0..n).filter(|&i| best_inliers[i]).map(|i| pts1_px[i]).collect();
    let (pose, n_cheir, med_ang) = recover_pose_from_essential(&e_ref, &in0_px, &in1_px, f, cx, cy)?;
    Some((pose, best_inliers, n_cheir, med_ang))
}

/// DLT PnP from >= 6 3D-2D correspondences (returns an initial pose).
fn pnp_dlt(obj: &[Vector3<f64>], img: &[Vector2<f64>], f: f64, cx: f64, cy: f64) -> Option<CamPose> {
    let n = obj.len();
    if n < 6 {
        return None;
    }
    let mut ata = DMatrix::<f64>::zeros(12, 12);
    for i in 0..n {
        let x = obj[i];
        let u = (img[i].x - cx) / f;
        let v = (img[i].y - cy) / f;
        let ru = [x.x, x.y, x.z, 1.0, 0.0, 0.0, 0.0, 0.0, -u * x.x, -u * x.y, -u * x.z, -u];
        let rv = [0.0, 0.0, 0.0, 0.0, x.x, x.y, x.z, 1.0, -v * x.x, -v * x.y, -v * x.z, -v];
        for a in 0..12 {
            for b in a..12 {
                let val = ru[a] * ru[b] + rv[a] * rv[b];
                ata[(a, b)] += val;
                if a != b {
                    ata[(b, a)] += val;
                }
            }
        }
    }
    let eig = ata.symmetric_eigen();
    let mut min_idx = 0usize;
    let mut min_val = eig.eigenvalues[0];
    for i in 1..12 {
        if eig.eigenvalues[i] < min_val {
            min_val = eig.eigenvalues[i];
            min_idx = i;
        }
    }
    let p = eig.eigenvectors.column(min_idx);
    let m = Matrix3::new(
        p[0], p[1], p[2],
        p[4], p[5], p[6],
        p[8], p[9], p[10],
    );
    let mut t = Vector3::new(p[3], p[7], p[11]);
    let msvd = m.svd(true, true);
    let u = msvd.u?;
    let v_t = msvd.v_t?;
    let scale = (msvd.singular_values[0] + msvd.singular_values[1] + msvd.singular_values[2]) / 3.0;
    if scale < 1e-9 {
        return None;
    }
    let mut r = u * v_t;
    if r.determinant() < 0.0 {
        r = -r;
        t = -t;
    }
    t /= scale;

    // Ensure majority of points have positive Z
    let pos_z = obj.iter().filter(|x| (r * (*x) + t).z > 0.0).count();
    if pos_z < n / 2 {
        t = -t;
        // Flip 180 deg around Z? Actually negating P flips sign of both R and t:
        // Since det(-R) = -1, instead reject if flipped.
        let pos_z2 = obj.iter().filter(|x| (r * (*x) + t).z > 0.0).count();
        if pos_z2 < n / 2 {
            return None;
        }
    }
    Some(CamPose { r, t })
}

/// Refine a 6-DOF camera pose via Levenberg-Marquardt with Huber robust loss.
fn refine_pnp_lm(
    mut pose: CamPose,
    obj: &[Vector3<f64>],
    img: &[Vector2<f64>],
    f: f64,
    cx: f64,
    cy: f64,
    px_scale: f64,
) -> CamPose {
    let mut lambda = 1e-3;
    let huber = (4.0 * px_scale).max(1.8);
    for _ in 0..25 {
        let mut h = Matrix6::<f64>::zeros();
        let mut g = Vector6::<f64>::zeros();
        let mut cost = 0.0;
        for i in 0..obj.len() {
            let xc = pose.r * obj[i] + pose.t;
            if xc.z <= 1e-4 {
                continue;
            }
            let inv_z = 1.0 / xc.z;
            let inv_z2 = inv_z * inv_z;
            let res = Vector2::new(f * xc.x * inv_z + cx - img[i].x, f * xc.y * inv_z + cy - img[i].y);
            let e = res.norm();
            let w = if e > huber { huber / e } else { 1.0 };
            cost += w * res.norm_squared();

            // d(u,v)/d(xc)
            let j_proj = Matrix2x3::new(
                f * inv_z, 0.0, -f * xc.x * inv_z2,
                0.0, f * inv_z, -f * xc.y * inv_z2,
            );
            // Left perturbation: xc' = (I + [dw]x) R X + t + dt -> d(xc)/d(dw) = -[R X]x, d(xc)/d(dt) = I
            let rx = pose.r * obj[i];
            let j_rot = -j_proj * skew(&rx);
            let j_t = j_proj;
            let mut j = nalgebra::Matrix2x6::<f64>::zeros();
            j.fixed_view_mut::<2, 3>(0, 0).copy_from(&j_rot);
            j.fixed_view_mut::<2, 3>(0, 3).copy_from(&j_t);

            h += (j.transpose() * j) * w;
            g += (j.transpose() * res) * w;
        }
        let mut h_damp = h;
        for d in 0..6 {
            h_damp[(d, d)] += lambda * (h[(d, d)].max(1.0));
        }
        let Some(delta) = h_damp.lu().solve(&(-g)) else {
            lambda *= 10.0;
            continue;
        };
        if delta.norm() < 1e-7 {
            break;
        }
        let dw = Vector3::new(delta[0], delta[1], delta[2]);
        let dt = Vector3::new(delta[3], delta[4], delta[5]);
        let cand = CamPose {
            r: rodrigues_to_mat(&dw) * pose.r,
            t: pose.t + dt,
        };
        let mut cand_cost = 0.0;
        for i in 0..obj.len() {
            let xc = cand.r * obj[i] + cand.t;
            if xc.z <= 1e-4 {
                cand_cost += 1e6;
                continue;
            }
            let res = Vector2::new(f * xc.x / xc.z + cx - img[i].x, f * xc.y / xc.z + cy - img[i].y);
            let e = res.norm();
            let w = if e > huber { huber / e } else { 1.0 };
            cand_cost += w * res.norm_squared();
        }
        if cand_cost < cost {
            pose = cand;
            lambda = (lambda * 0.3).max(1e-7);
        } else {
            lambda *= 5.0;
        }
    }
    pose
}

fn solve_pnp_ransac(
    obj: &[Vector3<f64>],
    img: &[Vector2<f64>],
    f: f64,
    cx: f64,
    cy: f64,
    px_scale: f64,
) -> Option<(CamPose, usize)> {
    let n = obj.len();
    if n < 6 {
        return None;
    }
    let mut rng = Rng(0xD1B5_4A32_D192_ED03 ^ (n as u64));
    let mut best_pose: Option<CamPose> = None;
    let mut best_inl: Vec<usize> = Vec::new();
    let thr = (12.0 * px_scale).max(7.0);

    let iters = 600;
    for _ in 0..iters {
        let sample = rng.sample_distinct(n, 6);
        let so: Vec<Vector3<f64>> = sample.iter().map(|&k| obj[k]).collect();
        let si: Vec<Vector2<f64>> = sample.iter().map(|&k| img[k]).collect();
        let Some(p) = pnp_dlt(&so, &si, f, cx, cy) else {
            continue;
        };
        let mut inl = Vec::new();
        for i in 0..n {
            if let Some(uv) = p.project(&obj[i], f, cx, cy) {
                if (uv - img[i]).norm() < thr {
                    inl.push(i);
                }
            }
        }
        if inl.len() > best_inl.len() {
            best_inl = inl;
            best_pose = Some(p);
        }
    }
    if best_inl.len() < 6 {
        return None;
    }
    let in_obj: Vec<Vector3<f64>> = best_inl.iter().map(|&k| obj[k]).collect();
    let in_img: Vec<Vector2<f64>> = best_inl.iter().map(|&k| img[k]).collect();
    let init = pnp_dlt(&in_obj, &in_img, f, cx, cy).or(best_pose)?;
    let refined = refine_pnp_lm(init, &in_obj, &in_img, f, cx, cy, px_scale);
    // Final inlier count on refined pose
    let final_inl = (0..n)
        .filter(|&i| {
            refined
                .project(&obj[i], f, cx, cy)
                .map_or(false, |uv| (uv - img[i]).norm() < thr)
        })
        .count();
    Some((refined, final_inl))
}

/// Fast Schur-Complement Levenberg-Marquardt Global Bundle Adjustment.
/// Supports either shared focal length (per_cam_f = false) or per-camera focal lengths
/// (per_cam_f = true, essential when users switch between 0.5x ultrawide & 1x lenses!).
fn bundle_adjust_schur(
    cams_in: &BTreeMap<usize, CamPose>,
    pts_in: &BTreeMap<usize, Vector3<f64>>,
    obs: &[ObsMap],
    w_img: f64,
    h_img: f64,
    f_init: f64,
    anchor_c0: usize,
    anchor_c1: usize,
    optimize_f: bool,
    per_cam_f: bool,
    max_iters: usize,
) -> (
    BTreeMap<usize, f64>,
    BTreeMap<usize, CamPose>,
    BTreeMap<usize, Vector3<f64>>,
    BTreeMap<(usize, usize), f64>,
) {
    let cx = w_img / 2.0;
    let cy = h_img / 2.0;

    let cam_ids: Vec<usize> = cams_in.keys().copied().collect();
    let cam_to_fslot: BTreeMap<usize, usize> = cam_ids.iter().enumerate().map(|(i, &c)| (c, i)).collect();
    let free_cams: Vec<usize> = cam_ids.iter().copied().filter(|&c| c != anchor_c0).collect();
    let cam_to_slot: BTreeMap<usize, usize> = free_cams.iter().enumerate().map(|(i, &c)| (c, i)).collect();

    let led_ids: Vec<usize> = pts_in.keys().copied().collect();
    let led_to_idx: BTreeMap<usize, usize> = led_ids.iter().enumerate().map(|(i, &l)| (l, i)).collect();

    // Build flat observation table
    let mut ob_cam: Vec<usize> = Vec::new();
    let mut ob_pt: Vec<usize> = Vec::new();
    let mut ob_uv: Vec<Vector2<f64>> = Vec::new();
    for &c in &cam_ids {
        for &led in &led_ids {
            if let Some(&uv) = obs[c].get(&led) {
                ob_cam.push(c);
                ob_pt.push(led_to_idx[&led]);
                ob_uv.push(uv);
            }
        }
    }

    let n_pts = led_ids.len();
    let use_per_cam = optimize_f && per_cam_f && cam_ids.len() >= 3;
    let f_dim = if use_per_cam {
        cam_ids.len()
    } else if optimize_f {
        1
    } else {
        0
    };
    let a_dim = f_dim + 6 * free_cams.len();
    let mut f_map: BTreeMap<usize, f64> = cam_ids.iter().map(|&c| (c, f_init)).collect();
    if a_dim == 0 || n_pts == 0 || ob_cam.is_empty() {
        return (f_map, cams_in.clone(), pts_in.clone(), BTreeMap::new());
    }

    let mut cams = cams_in.clone();
    let mut pts: Vec<Vector3<f64>> = led_ids.iter().map(|l| pts_in[l]).collect();

    let px_scale = (h_img / 1280.0).clamp(0.35, 1.5);
    let huber = (2.5 * px_scale).max(1.1);
    let mut lambda = 1e-2;

    let eval_cost = |fm: &BTreeMap<usize, f64>, c_map: &BTreeMap<usize, CamPose>, p_vec: &[Vector3<f64>]| -> f64 {
        let mut cost = 0.0;
        for k in 0..ob_cam.len() {
            let c = ob_cam[k];
            let f_val = fm[&c];
            let pose = &c_map[&c];
            let xc = pose.r * p_vec[ob_pt[k]] + pose.t;
            if xc.z <= 1e-4 {
                cost += 1e5;
                continue;
            }
            let rx = f_val * (xc.x / xc.z) + cx - ob_uv[k].x;
            let ry = f_val * (xc.y / xc.z) + cy - ob_uv[k].y;
            let r2 = rx * rx + ry * ry;
            let e = r2.sqrt();
            // Huber loss
            cost += if e <= huber {
                0.5 * r2
            } else {
                huber * (e - 0.5 * huber)
            };
        }
        // Soft scale anchor on ||t_anchor_c1|| == 1.0
        if let Some(p1) = c_map.get(&anchor_c1) {
            let s_err = p1.t.norm() - 1.0;
            cost += 5000.0 * s_err * s_err;
        }
        cost
    };

    let mut cur_cost = eval_cost(&f_map, &cams, &pts);

    for _ in 0..max_iters {
        let mut u_mat = DMatrix::<f64>::zeros(a_dim, a_dim);
        let mut ga = DVector::<f64>::zeros(a_dim);
        let mut v_blocks = vec![Matrix3::<f64>::zeros(); n_pts];
        let mut gb = vec![Vector3::<f64>::zeros(); n_pts];
        let mut w_blocks = vec![DMatrix::<f64>::zeros(a_dim, 3); n_pts];

        for k in 0..ob_cam.len() {
            let c = ob_cam[k];
            let pi = ob_pt[k];
            let f_val = f_map[&c];
            let pose = &cams[&c];
            let x = pts[pi];
            let xc = pose.r * x + pose.t;
            if xc.z <= 1e-4 {
                continue;
            }
            let inv_z = 1.0 / xc.z;
            let inv_z2 = inv_z * inv_z;
            let u_pred = f_val * xc.x * inv_z + cx;
            let v_pred = f_val * xc.y * inv_z + cy;
            let res = Vector2::new(u_pred - ob_uv[k].x, v_pred - ob_uv[k].y);
            let e = res.norm();
            let wt = if e > huber { huber / e } else { 1.0 };

            let j_proj = Matrix2x3::new(
                f_val * inv_z, 0.0, -f_val * xc.x * inv_z2,
                0.0, f_val * inv_z, -f_val * xc.y * inv_z2,
            );
            let jb = j_proj * pose.r;
            v_blocks[pi] += (jb.transpose() * jb) * wt;
            gb[pi] += (jb.transpose() * res) * wt;

            let mut cols: [(usize, Vector2<f64>); 7] = [(0, Vector2::zeros()); 7];
            let mut ncols = 0usize;
            if use_per_cam {
                cols[ncols] = (cam_to_fslot[&c], Vector2::new(xc.x * inv_z, xc.y * inv_z));
                ncols += 1;
            } else if optimize_f {
                cols[ncols] = (0, Vector2::new(xc.x * inv_z, xc.y * inv_z));
                ncols += 1;
            }
            if let Some(&slot) = cam_to_slot.get(&c) {
                let base = f_dim + 6 * slot;
                let rx = pose.r * x;
                let j_rot = -j_proj * skew(&rx);
                for j in 0..3 {
                    cols[ncols] = (base + j, Vector2::new(j_rot[(0, j)], j_rot[(1, j)]));
                    ncols += 1;
                }
                for j in 0..3 {
                    cols[ncols] = (base + 3 + j, Vector2::new(j_proj[(0, j)], j_proj[(1, j)]));
                    ncols += 1;
                }
            }

            for a_i in 0..ncols {
                let (ci, ji) = cols[a_i];
                ga[ci] += ji.dot(&res) * wt;
                for a_j in a_i..ncols {
                    let (cj, jj) = cols[a_j];
                    let val = ji.dot(&jj) * wt;
                    u_mat[(ci, cj)] += val;
                    if ci != cj {
                        u_mat[(cj, ci)] += val;
                    }
                }
                for b_j in 0..3 {
                    let jb_col = Vector2::new(jb[(0, b_j)], jb[(1, b_j)]);
                    w_blocks[pi][(ci, b_j)] += ji.dot(&jb_col) * wt;
                }
            }
        }

        // Scale anchor residual on anchor_c1 translation norm
        if let Some(&slot1) = cam_to_slot.get(&anchor_c1) {
            let t1 = cams[&anchor_c1].t;
            let nrm = t1.norm().max(1e-6);
            let s_err = nrm - 1.0;
            let base = f_dim + 6 * slot1 + 3;
            let w_scale = 10000.0;
            let dir = t1 / nrm;
            for i in 0..3 {
                ga[base + i] += w_scale * s_err * dir[i];
                for j in 0..3 {
                    u_mat[(base + i, base + j)] += w_scale * dir[i] * dir[j];
                }
            }
        }

        let mut s_mat = u_mat.clone();
        for d in 0..a_dim {
            s_mat[(d, d)] += lambda * (u_mat[(d, d)].max(1.0));
        }
        let mut rhs = -ga.clone();
        let mut v_inv_list = vec![Matrix3::<f64>::zeros(); n_pts];

        for pi in 0..n_pts {
            let mut vd = v_blocks[pi];
            for d in 0..3 {
                vd[(d, d)] += lambda * (v_blocks[pi][(d, d)].max(1.0));
            }
            if let Some(vi) = vd.try_inverse() {
                v_inv_list[pi] = vi;
                let wi = &w_blocks[pi];
                let wvi = wi * vi;
                s_mat -= &wvi * wi.transpose();
                rhs += &wvi * gb[pi];
            }
        }

        let Some(da) = s_mat.lu().solve(&rhs) else {
            lambda *= 10.0;
            continue;
        };

        let mut pts_cand = pts.clone();
        for pi in 0..n_pts {
            let wt_da = w_blocks[pi].transpose() * &da;
            let db = -(v_inv_list[pi] * (gb[pi] + Vector3::new(wt_da[0], wt_da[1], wt_da[2])));
            pts_cand[pi] += db;
        }

        let mut f_cand = f_map.clone();
        if use_per_cam {
            for &c in &cam_ids {
                let fs = cam_to_fslot[&c];
                f_cand.insert(c, (f_map[&c] + da[fs]).clamp(0.28 * h_img, 2.5 * h_img));
            }
        } else if optimize_f {
            let nf = (f_map[&cam_ids[0]] + da[0]).clamp(0.28 * h_img, 2.5 * h_img);
            for &c in &cam_ids {
                f_cand.insert(c, nf);
            }
        }

        let mut cams_cand = cams.clone();
        for &c in &free_cams {
            let slot = cam_to_slot[&c];
            let base = f_dim + 6 * slot;
            let dw = Vector3::new(da[base], da[base + 1], da[base + 2]);
            let dt = Vector3::new(da[base + 3], da[base + 4], da[base + 5]);
            let old = cams[&c];
            cams_cand.insert(
                c,
                CamPose {
                    r: rodrigues_to_mat(&dw) * old.r,
                    t: old.t + dt,
                },
            );
        }

        let cand_cost = eval_cost(&f_cand, &cams_cand, &pts_cand);
        if cand_cost < cur_cost {
            let rel = (cur_cost - cand_cost) / cur_cost.max(1e-9);
            f_map = f_cand;
            cams = cams_cand;
            pts = pts_cand;
            cur_cost = cand_cost;
            lambda = (lambda * 0.35).max(1e-7);
            if rel < 1e-6 && da.norm() < 1e-5 {
                break;
            }
        } else {
            lambda *= 5.0;
            if lambda > 1e8 {
                break;
            }
        }
    }

    let pts_out: BTreeMap<usize, Vector3<f64>> = led_ids
        .iter()
        .enumerate()
        .map(|(i, &l)| (l, pts[i]))
        .collect();
    let mut obs_err = BTreeMap::new();
    for k in 0..ob_cam.len() {
        let c = ob_cam[k];
        let led = led_ids[ob_pt[k]];
        if let Some(uv) = cams[&c].project(&pts[ob_pt[k]], f_map[&c], cx, cy) {
            obs_err.insert((c, led), (uv - ob_uv[k]).norm());
        } else {
            obs_err.insert((c, led), 999.0);
        }
    }
    (f_map, cams, pts_out, obs_err)
}

fn init_sfm_for_focal(
    obs: &[ObsMap],
    w_img: f64,
    h_img: f64,
    f_init: f64,
    num_leds: usize,
) -> Option<(BTreeMap<usize, CamPose>, BTreeMap<usize, Vector3<f64>>, usize, usize)> {
    let n_cams = obs.len();
    let cx = w_img / 2.0;
    let cy = h_img / 2.0;
    let px_scale = (h_img / 1280.0).clamp(0.35, 1.5);
    let tri_init_thr = (14.0 * px_scale).max(5.5);
    let tri_add_thr = (16.0 * px_scale).max(6.0);

    // Pick best initial camera pair (strong inliers + strong parallax)
    let mut best_pair: Option<(usize, usize, CamPose, Vec<usize>, f64)> = None;
    let mut best_score = -1.0;

    for i in 0..n_cams {
        for j in (i + 1)..n_cams {
            let shared: Vec<usize> = obs[i]
                .keys()
                .copied()
                .filter(|k| obs[j].contains_key(k))
                .collect();
            if shared.len() < 15 {
                continue;
            }
            let p0: Vec<Vector2<f64>> = shared.iter().map(|k| obs[i][k]).collect();
            let p1: Vec<Vector2<f64>> = shared.iter().map(|k| obs[j][k]).collect();
            let Some((pose1, _inl, n_cheir, med_ang)) = find_essential_ransac(&p0, &p1, f_init, cx, cy, px_scale) else {
                continue;
            };
            let parallax_w = med_ang.clamp(5.0, 175.0).to_radians().sin();
            let score = (n_cheir as f64) * parallax_w;
            if score > best_score {
                best_score = score;
                best_pair = Some((i, j, pose1, shared, med_ang));
            }
        }
    }

    let (c0, c1, pose1, shared, _ang) = best_pair?;
    let mut cams = BTreeMap::new();
    cams.insert(c0, CamPose::identity());
    cams.insert(c1, pose1);

    let mut p_mats = BTreeMap::new();
    p_mats.insert(c0, cams[&c0].proj_matrix(f_init, cx, cy));
    p_mats.insert(c1, cams[&c1].proj_matrix(f_init, cx, cy));

    let mut pts_3d: BTreeMap<usize, Vector3<f64>> = BTreeMap::new();
    for &led in &shared {
        let Some(x) = triangulate_dlt(&[(obs[c0][&led], p_mats[&c0]), (obs[c1][&led], p_mats[&c1])]) else {
            continue;
        };
        if let (Some(u0), Some(u1)) = (
            cams[&c0].project(&x, f_init, cx, cy),
            cams[&c1].project(&x, f_init, cx, cy),
        ) {
            if (u0 - obs[c0][&led]).norm() < tri_init_thr && (u1 - obs[c1][&led]).norm() < tri_init_thr {
                pts_3d.insert(led, x);
            }
        }
    }

    // Incrementally register remaining cameras via PnP RANSAC
    let mut failed_cams: Vec<usize> = Vec::new();
    while cams.len() + failed_cams.len() < n_cams {
        let mut best_c = None;
        let mut best_sh: Vec<usize> = Vec::new();
        for c in 0..n_cams {
            if cams.contains_key(&c) || failed_cams.contains(&c) {
                continue;
            }
            let sh: Vec<usize> = obs[c]
                .keys()
                .copied()
                .filter(|k| pts_3d.contains_key(k))
                .collect();
            if sh.len() > best_sh.len() {
                best_sh = sh;
                best_c = Some(c);
            }
        }
        let Some(c) = best_c else { break };
        if best_sh.len() < 6 {
            failed_cams.push(c);
            continue;
        }
        let obj: Vec<Vector3<f64>> = best_sh.iter().map(|k| pts_3d[k]).collect();
        let img: Vec<Vector2<f64>> = best_sh.iter().map(|k| obs[c][k]).collect();
        let Some((pose_c, n_inl)) = solve_pnp_ransac(&obj, &img, f_init, cx, cy, px_scale) else {
            failed_cams.push(c);
            continue;
        };
        if n_inl < 6 {
            failed_cams.push(c);
            continue;
        }
        cams.insert(c, pose_c);
        p_mats.insert(c, pose_c.proj_matrix(f_init, cx, cy));

        // Triangulate newly multi-view LEDs
        for led in 0..num_leds {
            if pts_3d.contains_key(&led) {
                continue;
            }
            let seen: Vec<usize> = cams.keys().copied().filter(|&ci| obs[ci].contains_key(&led)).collect();
            if seen.len() < 2 {
                continue;
            }
            let dlt_in: Vec<(Vector2<f64>, Matrix3x4<f64>)> =
                seen.iter().map(|&ci| (obs[ci][&led], p_mats[&ci])).collect();
            let Some(x) = triangulate_dlt(&dlt_in) else {
                continue;
            };
            let good = seen
                .iter()
                .filter(|&&ci| {
                    cams[&ci]
                        .project(&x, f_init, cx, cy)
                        .map_or(false, |uv| (uv - obs[ci][&led]).norm() < tri_add_thr)
                })
                .count();
            if good >= 2 {
                pts_3d.insert(led, x);
            }
        }
    }

    if pts_3d.len() < 12 {
        return None;
    }
    Some((cams, pts_3d, c0, c1))
}

/// Turntable ring fallback: place cameras evenly spaced on a circle looking at the origin.
fn init_ring_fallback(
    obs: &[ObsMap],
    w_img: f64,
    h_img: f64,
    f_init: f64,
    num_leds: usize,
) -> Option<(BTreeMap<usize, CamPose>, BTreeMap<usize, Vector3<f64>>, usize, usize)> {
    let n_cams = obs.len();
    if n_cams < 2 {
        return None;
    }
    let cx = w_img / 2.0;
    let cy = h_img / 2.0;
    let mut cams = BTreeMap::new();
    let mut p_mats = BTreeMap::new();
    let radius = 1.6;

    for c in 0..n_cams {
        let ang = (c as f64) * (2.0 * std::f64::consts::PI / n_cams as f64);
        let cam_pos = Vector3::new(radius * ang.sin(), -radius * ang.cos(), 0.0);
        let z_dir = (-cam_pos).normalize(); // camera +Z looks toward tree center
        let up = Vector3::new(0.0, 0.0, 1.0);
        let x_dir = z_dir.cross(&up).normalize(); // camera +X = right
        let y_dir = z_dir.cross(&x_dir).normalize(); // camera +Y = down
        let r = Matrix3::from_rows(&[x_dir.transpose(), y_dir.transpose(), z_dir.transpose()]);
        let t = -(r * cam_pos);
        let pose = CamPose { r, t };
        cams.insert(c, pose);
        p_mats.insert(c, pose.proj_matrix(f_init, cx, cy));
    }

    let mut pts_3d = BTreeMap::new();
    for led in 0..num_leds {
        let seen: Vec<usize> = (0..n_cams).filter(|&c| obs[c].contains_key(&led)).collect();
        if seen.len() < 2 {
            continue;
        }
        let dlt_in: Vec<(Vector2<f64>, Matrix3x4<f64>)> =
            seen.iter().map(|&c| (obs[c][&led], p_mats[&c])).collect();
        if let Some(x) = triangulate_dlt(&dlt_in) {
            if x.norm() < 5.0 {
                pts_3d.insert(led, x);
            }
        }
    }
    if pts_3d.len() < 10 {
        return None;
    }
    Some((cams, pts_3d, 0, 1))
}

fn align_tree_frame(
    pts_world: &[Vector3<f64>],
    cams: &BTreeMap<usize, CamPose>,
    n_cams: usize,
) -> (Vec<Vector3<f64>>, Vec<Option<Vector3<f64>>>) {
    // Average portrait camera up-vector in world frame: image -Y is UP -> R^T @ [0, -1, 0]
    let mut up_sum = Vector3::zeros();
    for pose in cams.values() {
        up_sum += pose.r.transpose() * Vector3::new(0.0, -1.0, 0.0);
    }
    let z_axis = if up_sum.norm() > 1e-6 {
        up_sum.normalize()
    } else {
        Vector3::new(0.0, 0.0, 1.0)
    };

    let mut xs: Vec<f64> = pts_world.iter().map(|p| p.x).collect();
    let mut ys: Vec<f64> = pts_world.iter().map(|p| p.y).collect();
    let mut zs: Vec<f64> = pts_world.iter().map(|p| p.z).collect();
    let tree_center = Vector3::new(median_val(&xs), median_val(&ys), median_val(&zs));

    // Anchor front axis toward the lowest-index active camera
    let c0_pos = cams
        .values()
        .next()
        .map(|p| p.center())
        .unwrap_or_else(|| tree_center + Vector3::new(0.0, -1.0, 0.0));
    let mut front = c0_pos - tree_center;
    front -= z_axis * front.dot(&z_axis);
    if front.norm() < 1e-6 {
        front = Vector3::new(0.0, -1.0, 0.0);
    } else {
        front = front.normalize();
    }

    let y_axis0 = -front;
    let x_axis = y_axis0.cross(&z_axis).normalize();
    let y_axis = z_axis.cross(&x_axis).normalize();
    let r_align = Matrix3::from_rows(&[x_axis.transpose(), y_axis.transpose(), z_axis.transpose()]);

    let pts_rot: Vec<Vector3<f64>> = pts_world
        .iter()
        .map(|p| r_align * (p - tree_center))
        .collect();

    xs = pts_rot.iter().map(|p| p.x).collect();
    ys = pts_rot.iter().map(|p| p.y).collect();
    zs = pts_rot.iter().map(|p| p.z).collect();

    let cx = median_val(&xs);
    let cy = median_val(&ys);
    let cz = 0.5 * (percentile_val(&zs, 1.0) + percentile_val(&zs, 99.0));
    let shift = Vector3::new(cx, cy, cz);

    let pts_c: Vec<Vector3<f64>> = pts_rot.iter().map(|p| p - shift).collect();
    let max_abs = pts_c
        .iter()
        .fold(1e-6f64, |m, p| m.max(p.x.abs()).max(p.y.abs()).max(p.z.abs()));
    let scale = 1.0 / max_abs;

    let pts_out = pts_c.iter().map(|p| p * scale).collect();
    let mut cams_out = vec![None; n_cams];
    for (&c, pose) in cams {
        let cp = r_align * (pose.center() - tree_center) - shift;
        cams_out[c] = Some(cp * scale);
    }
    (pts_out, cams_out)
}

fn build_leds_export(pts_tree: &[Vector3<f64>], sources: &[String]) -> Vec<Led3D> {
    let n = pts_tree.len();
    let zs: Vec<f64> = pts_tree.iter().map(|p| p.z).collect();
    let z_lo = percentile_val(&zs, 2.5);
    let z_hi = zs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let r_max = pts_tree
        .iter()
        .map(|p| p.x.hypot(p.y))
        .fold(1e-6f64, f64::max);

    (0..n)
        .map(|i| {
            let p = pts_tree[i];
            let ix = (p.x * 127.0).round().clamp(-127.0, 127.0) as i8;
            let iy = (p.y * 127.0).round().clamp(-127.0, 127.0) as i8;
            let iz = (p.z * 127.0).round().clamp(-127.0, 127.0) as i8;
            let ang = p.y.atan2(p.x);
            let a8 = (((ang + std::f64::consts::PI) / (2.0 * std::f64::consts::PI)) * 255.0)
                .round() as i32
                & 0xFF;
            let h_norm = (p.z - z_lo) / (z_hi - z_lo).max(1e-6);
            let h8 = (h_norm * 255.0).round().clamp(0.0, 255.0) as u8;
            let r8 = ((p.x.hypot(p.y) / r_max) * 255.0).round().clamp(0.0, 255.0) as u8;
            Led3D {
                i,
                x: (p.x * 1e5).round() / 1e5,
                y: (p.y * 1e5).round() / 1e5,
                z: (p.z * 1e5).round() / 1e5,
                ix,
                iy,
                iz,
                angle: a8 as u8,
                height: h8,
                radius: r8,
                source: sources[i].clone(),
            }
        })
        .collect()
}

/// Single-view fallback: map 2D (u, v) cleanly onto a shallow 3D conical front surface so dad still gets a usable map.
fn solve_single_view_fallback(view: &ViewDetections, cfg: &SolveConfig, mut warnings: Vec<String>) -> SolveResult {
    let num_leds = view.detections.len();
    let w = view.width as f64;
    let h = view.height as f64;
    let mut known: BTreeMap<usize, Vector3<f64>> = BTreeMap::new();
    for d in &view.detections {
        if d.valid {
            let x = (d.u - w / 2.0) / (h / 2.0);
            let z = -(d.v - h / 2.0) / (h / 2.0);
            known.insert(d.led, Vector3::new(x, 0.0, z));
        }
    }
    if known.len() < 12 {
        for d in &view.detections {
            if !known.contains_key(&d.led) && d.peak >= 12.0 && d.snr >= 1.65 && d.spread <= 10.0 {
                let x = (d.u - w / 2.0) / (h / 2.0);
                let z = -(d.v - h / 2.0) / (h / 2.0);
                known.insert(d.led, Vector3::new(x, 0.0, z));
            }
        }
    }
    if known.len() < 5 {
        return SolveResult {
            ok: false,
            error: Some(format!(
                "Only {} LEDs detected in {} — not enough to map the tree. Check lighting and make sure the green/blue sync flashes are visible.",
                known.len(),
                view.name
            )),
            warnings,
            fallback_tier: "failed".into(),
            num_leds: 0,
            focal_length_px: 0.0,
            equiv_35mm_mm: 0.0,
            reproj_median_px: 0.0,
            reproj_p95_px: 0.0,
            counts: CoverageCounts { triangulated: 0, single_view_ray: 0, interpolated: 0 },
            cameras: vec![],
            leds: vec![],
        };
    }

    // Prune isolated spatial jump outliers (e.g., stray reflection/motion on a single view)
    let init_ids: Vec<usize> = known.keys().copied().collect();
    let steps: Vec<f64> = init_ids
        .windows(2)
        .filter_map(|win| {
            if win[1] == win[0] + 1 {
                Some((known[&win[1]] - known[&win[0]]).norm())
            } else {
                None
            }
        })
        .collect();
    if steps.len() >= 5 {
        let med_step = median_val(&steps).max(0.015);
        let mut to_drop = Vec::new();
        for (pos, &led) in init_ids.iter().enumerate() {
            let lo = pos.saturating_sub(4);
            let hi = (pos + 5).min(init_ids.len());
            let mut nx = Vec::new();
            let mut nz = Vec::new();
            for j in lo..hi {
                if j == pos {
                    continue;
                }
                let p = known[&init_ids[j]];
                nx.push(p.x);
                nz.push(p.z);
            }
            if nx.len() < 3 {
                continue;
            }
            let med_nbr = Vector3::new(median_val(&nx), 0.0, median_val(&nz));
            if (known[&led] - med_nbr).norm() > (5.0 * med_step).max(0.28) {
                to_drop.push(led);
            }
        }
        for led in to_drop {
            known.remove(&led);
        }
    }

    let last_k = *known.keys().next_back().unwrap_or(&(num_leds - 1));
    let active_count = if let Some(ov) = cfg.override_num_leds {
        ov.clamp(1, num_leds)
    } else if cfg.auto_trim && last_k + 10 < num_leds {
        last_k + 1
    } else {
        num_leds
    };

    let known_ids: Vec<usize> = known.keys().copied().collect();
    let mut pts = Vec::with_capacity(active_count);
    let mut sources = Vec::with_capacity(active_count);
    for led in 0..active_count {
        if let Some(&p) = known.get(&led) {
            pts.push(p);
            sources.push("single_view_ray".to_string());
        } else {
            let prev = known_ids.iter().rev().find(|&&k| k < led).copied();
            let next = known_ids.iter().find(|&&k| k > led).copied();
            let p = match (prev, next) {
                (Some(a), Some(b)) => {
                    let al = (led - a) as f64 / (b - a) as f64;
                    known[&a] * (1.0 - al) + known[&b] * al
                }
                (Some(a), None) => known[&a],
                (None, Some(b)) => known[&b],
                _ => Vector3::zeros(),
            };
            pts.push(p);
            sources.push("interpolated".to_string());
        }
    }

    // Center & normalize
    let xs: Vec<f64> = pts.iter().map(|p| p.x).collect();
    let zs: Vec<f64> = pts.iter().map(|p| p.z).collect();
    let cx = median_val(&xs);
    let cz = 0.5 * (percentile_val(&zs, 1.0) + percentile_val(&zs, 99.0));
    let mut max_abs = 1e-6f64;
    for p in &mut pts {
        p.x -= cx;
        p.z -= cz;
        max_abs = max_abs.max(p.x.abs()).max(p.z.abs());
    }
    for p in &mut pts {
        *p /= max_abs;
    }

    warnings.push(
        "Only 1 usable camera angle — generated a 2D front-projection map. Add 2-3 more angles for full 3D depth.".into()
    );
    let leds = build_leds_export(&pts, &sources);
    let n_ray = sources.iter().filter(|s| *s == "single_view_ray").count();
    let n_int = sources.len() - n_ray;
    SolveResult {
        ok: true,
        error: None,
        warnings,
        fallback_tier: "single_view_2d".into(),
        num_leds: active_count,
        focal_length_px: h * 0.7,
        equiv_35mm_mm: 25.0,
        reproj_median_px: 0.0,
        reproj_p95_px: 0.0,
        counts: CoverageCounts {
            triangulated: 0,
            single_view_ray: n_ray,
            interpolated: n_int,
        },
        cameras: vec![Camera3D {
            index: 0,
            name: view.name.clone(),
            pos: [0.0, -1.6, 0.0],
            azimuth_deg: 0.0,
            used_leds: n_ray,
            median_err_px: 0.0,
            active: true,
        }],
        leds,
    }
}

pub fn solve_multiview_3d(views: &[ViewDetections], cfg: &SolveConfig) -> SolveResult {
    let mut warnings: Vec<String> = Vec::new();
    for v in views {
        warnings.extend(v.warnings.iter().cloned());
    }
    if views.is_empty() {
        return SolveResult {
            ok: false,
            error: Some("No videos provided.".into()),
            warnings,
            fallback_tier: "failed".into(),
            num_leds: 0,
            focal_length_px: 0.0,
            equiv_35mm_mm: 0.0,
            reproj_median_px: 0.0,
            reproj_p95_px: 0.0,
            counts: CoverageCounts { triangulated: 0, single_view_ray: 0, interpolated: 0 },
            cameras: vec![],
            leds: vec![],
        };
    }
    if views.len() == 1 {
        return solve_single_view_fallback(&views[0], cfg, warnings);
    }

    let n_cams = views.len();
    let num_leds = views.iter().map(|v| v.detections.len()).max().unwrap_or(0);

    // Cross-view step timing sanity check: all views from the same controller run must agree
    // closely on per-LED step timing; flag any clip whose sync edge drifted by > 0.15%.
    let valid_steps: Vec<f64> = views
        .iter()
        .filter_map(|v| if v.t_step > 0.01 && v.t_step.is_finite() { Some(v.t_step) } else { None })
        .collect();
    if valid_steps.len() >= 2 {
        let med_t_step = median_val(&valid_steps);
        for v in views {
            if v.t_step > 0.01 && v.t_step.is_finite() {
                let rel_diff = (v.t_step - med_t_step).abs() / med_t_step;
                if rel_diff > 0.0015 {
                    warnings.push(format!(
                        "Timing mismatch on {} ({:.2}ms/step vs median {:.2}ms/step) — verify green/blue sync flashes.",
                        v.name,
                        v.t_step * 1000.0,
                        med_t_step * 1000.0
                    ));
                }
            }
        }
    }

    // Normalize all view observations into view[0]'s pixel scale if resolutions differ
    let w0 = views[0].width as f64;
    let h0 = views[0].height as f64;
    let cx = w0 / 2.0;
    let cy = h0 / 2.0;
    let px_scale = (h0 / 1280.0).clamp(0.35, 1.5);
    let max_relaxed_spread = (14.0 * px_scale).max(5.5);

    let mut obs_strict: Vec<ObsMap> = vec![BTreeMap::new(); n_cams];
    let mut obs_relaxed: Vec<ObsMap> = vec![BTreeMap::new(); n_cams];
    for (c, v) in views.iter().enumerate() {
        let sx = w0 / (v.width.max(1) as f64);
        let sy = h0 / (v.height.max(1) as f64);
        for d in &v.detections {
            let uv = Vector2::new(d.u * sx, d.v * sy);
            if d.valid {
                obs_strict[c].insert(d.led, uv);
                obs_relaxed[c].insert(d.led, uv);
            } else if d.peak >= 10.0 && d.snr >= 1.5 && d.spread <= max_relaxed_spread {
                obs_relaxed[c].insert(d.led, uv);
            }
        }
    }

    // Try SfM across a grid of focal lengths (0.5x ultrawide -> 1x main -> 1.5x)
    let f_grid: &[f64] = if n_cams <= 2 {
        &[0.58 * h0, 0.68 * h0, 0.80 * h0]
    } else {
        &[0.44 * h0, 0.56 * h0, 0.74 * h0, 0.94 * h0]
    };
    let mut best_ba: Option<(
        f64,
        usize,
        BTreeMap<usize, f64>,
        BTreeMap<usize, CamPose>,
        BTreeMap<usize, Vector3<f64>>,
        BTreeMap<(usize, usize), f64>,
        usize,
        usize,
        String,
    )> = None;

    for &f_try in f_grid {
        let Some((cams, pts_3d, c0, c1)) = init_sfm_for_focal(&obs_strict, w0, h0, f_try, num_leds) else {
            continue;
        };
        let opt_f = cams.len() >= 3;
        let (f_opt, cams_opt, pts_opt, obs_err) = bundle_adjust_schur(
            &cams, &pts_3d, &obs_strict, w0, h0, f_try, c0, c1, opt_f, true, 35,
        );
        let errs: Vec<f64> = obs_err.values().copied().collect();
        let med = median_val(&errs);
        let n_reg = cams_opt.len();
        let tier = if n_reg == n_cams { "full_sfm" } else { "partial_sfm" };
        let better = match &best_ba {
            None => true,
            Some((b_med, b_reg, ..)) => {
                (n_reg > *b_reg && med < 8.0) || (n_reg == *b_reg && med < *b_med)
            }
        };
        if better {
            best_ba = Some((med, n_reg, f_opt, cams_opt, pts_opt, obs_err, c0, c1, tier.into()));
        }
    }

    // Fallback Tier 2: retry SfM using relaxed observations if strict failed
    if best_ba.is_none() {
        for &f_try in &[0.50 * h0, 0.75 * h0] {
            if let Some((cams, pts_3d, c0, c1)) = init_sfm_for_focal(&obs_relaxed, w0, h0, f_try, num_leds) {
                let (f_opt, cams_opt, pts_opt, obs_err) = bundle_adjust_schur(
                    &cams, &pts_3d, &obs_relaxed, w0, h0, f_try, c0, c1, true, true, 35,
                );
                let errs: Vec<f64> = obs_err.values().copied().collect();
                let med = median_val(&errs);
                let n_reg = cams_opt.len();
                warnings.push("Used relaxed LED detection threshold to initialize camera poses under tough lighting.".into());
                best_ba = Some((med, n_reg, f_opt, cams_opt, pts_opt, obs_err, c0, c1, "relaxed_sfm".into()));
                break;
            }
        }
    }

    // Fallback Tier 3: turntable ring initialization + direct BA
    if best_ba.is_none() {
        if let Some((cams, pts_3d, c0, c1)) = init_ring_fallback(&obs_relaxed, w0, h0, 0.56 * h0, num_leds) {
            let (f_opt, cams_opt, pts_opt, obs_err) = bundle_adjust_schur(
                &cams, &pts_3d, &obs_relaxed, w0, h0, 0.56 * h0, c0, c1, true, true, 45,
            );
            let errs: Vec<f64> = obs_err.values().copied().collect();
            let med = median_val(&errs);
            warnings.push("Initialized cameras using circular ring prior (low view overlap) and refined via bundle adjustment.".into());
            best_ba = Some((med, cams_opt.len(), f_opt, cams_opt, pts_opt, obs_err, c0, c1, "ring_ba".into()));
        }
    }

    // Fallback Tier 4: best single view
    let Some((_med, _n_reg, f_opt, cams_opt, pts_opt, obs_err, c0, c1, fallback_tier)) = best_ba else {
        let best_v = views.iter().max_by_key(|v| v.found_count).unwrap();
        warnings.push("Could not lock multi-view camera poses — falling back to best single view.".into());
        return solve_single_view_fallback(best_v, cfg, warnings);
    };

    for c in 0..n_cams {
        if !cams_opt.contains_key(&c) {
            warnings.push(format!(
                "Excluded {} from 3D solve (insufficient overlap or camera movement); mapped using the other {} views.",
                views[c].name,
                cams_opt.len()
            ));
        }
    }

    // Pass 2: Prune bad observations (resolution-scaled) and rescue relaxed observations
    // that tightly agree with epipolar geometry AND have healthy triangulation parallax!
    let active_cams: Vec<usize> = cams_opt.keys().copied().collect();
    let mut p_opt: BTreeMap<usize, Matrix3x4<f64>> = BTreeMap::new();
    let mut c_centers: BTreeMap<usize, Vector3<f64>> = BTreeMap::new();
    for &c in &active_cams {
        p_opt.insert(c, cams_opt[&c].proj_matrix(f_opt[&c], cx, cy));
        c_centers.insert(c, cams_opt[&c].center());
    }

    let err_clean_thr = (8.0 * px_scale).max(3.5);
    let err_rescue_3v = (8.0 * px_scale).max(3.5);
    let err_rescue_2v = (6.5 * px_scale).max(2.8);

    // Estimate rough tree center & scale from initial BA points to reject wild depth blowups
    let init_xs: Vec<f64> = pts_opt.values().map(|p| p.x).collect();
    let init_ys: Vec<f64> = pts_opt.values().map(|p| p.y).collect();
    let init_zs: Vec<f64> = pts_opt.values().map(|p| p.z).collect();
    let init_center = Vector3::new(median_val(&init_xs), median_val(&init_ys), median_val(&init_zs));
    let init_dists: Vec<f64> = pts_opt.values().map(|p| (p - init_center).norm()).collect();
    let max_reasonable_rad = (percentile_val(&init_dists, 95.0) * 1.9).max(0.5);

    let mut obs_clean: Vec<ObsMap> = vec![BTreeMap::new(); n_cams];
    for (&(c, led), &err) in &obs_err {
        if err <= err_clean_thr {
            if let Some(&uv) = obs_strict[c].get(&led).or_else(|| obs_relaxed[c].get(&led)) {
                obs_clean[c].insert(led, uv);
            }
        }
    }

    let mut pts_rescued = pts_opt.clone();
    for led in 0..num_leds {
        let cands: Vec<usize> = active_cams
            .iter()
            .copied()
            .filter(|&c| obs_relaxed[c].contains_key(&led))
            .collect();
        if cands.len() < 2 {
            continue;
        }
        let mut best_inliers: Vec<usize> = Vec::new();
        let mut best_err_sum = 1e9;
        for a_i in 0..cands.len() {
            for b_i in (a_i + 1)..cands.len() {
                let ca = cands[a_i];
                let cb = cands[b_i];
                let Some(x) = triangulate_dlt(&[
                    (obs_relaxed[ca][&led], p_opt[&ca]),
                    (obs_relaxed[cb][&led], p_opt[&cb]),
                ]) else {
                    continue;
                };
                if (x - init_center).norm() > max_reasonable_rad {
                    continue;
                }
                // Check positive depth & healthy triangulation parallax angle (prevents shallow-ray depth spikes!)
                let za = (cams_opt[&ca].r * x + cams_opt[&ca].t).z;
                let zb = (cams_opt[&cb].r * x + cams_opt[&cb].t).z;
                if za <= 0.1 || zb <= 0.1 {
                    continue;
                }
                let va = (x - c_centers[&ca]).normalize();
                let vb = (x - c_centers[&cb]).normalize();
                let sin_ang = va.cross(&vb).norm();
                if sin_ang < 0.22 {
                    continue;
                }

                let mut inl = Vec::new();
                let mut esum = 0.0;
                for &c in &cands {
                    if let Some(uv) = cams_opt[&c].project(&x, f_opt[&c], cx, cy) {
                        let e = (uv - obs_relaxed[c][&led]).norm();
                        if e <= err_rescue_3v {
                            inl.push(c);
                            esum += e;
                        }
                    }
                }
                // 2-view relaxed rescues must pass a tighter reprojection gate
                if inl.len() == 2 {
                    let both_strict = obs_strict[inl[0]].contains_key(&led)
                        && obs_strict[inl[1]].contains_key(&led);
                    let gate = if both_strict { err_rescue_3v } else { err_rescue_2v };
                    if esum * 0.5 > gate {
                        continue;
                    }
                }
                if inl.len() > best_inliers.len() || (inl.len() == best_inliers.len() && esum < best_err_sum) {
                    best_inliers = inl;
                    best_err_sum = esum;
                }
            }
        }
        if best_inliers.len() >= 2 {
            let dlt_in: Vec<(Vector2<f64>, Matrix3x4<f64>)> = best_inliers
                .iter()
                .map(|&c| (obs_relaxed[c][&led], p_opt[&c]))
                .collect();
            if let Some(x_ref) = triangulate_dlt(&dlt_in) {
                if (x_ref - init_center).norm() <= max_reasonable_rad {
                    pts_rescued.insert(led, x_ref);
                    for &c in &best_inliers {
                        obs_clean[c].insert(led, obs_relaxed[c][&led]);
                    }
                }
            }
        }
    }

    let pts_for_ba: BTreeMap<usize, Vector3<f64>> = pts_rescued
        .into_iter()
        .filter(|(led, _)| active_cams.iter().filter(|&&c| obs_clean[c].contains_key(led)).count() >= 2)
        .collect();

    // Final Global Bundle Adjustment (per-camera focal lengths when >= 3 views constrain them)
    let opt_f_final = cams_opt.len() >= 3;
    let f_seed_vals: Vec<f64> = f_opt.values().copied().collect();
    let f_seed_med = median_val(&f_seed_vals).max(0.35 * h0);
    let (f_final_map, cams_final, pts_final, obs_err_final) = bundle_adjust_schur(
        &cams_opt, &pts_for_ba, &obs_clean, w0, h0, f_seed_med, c0, c1, opt_f_final, true, 45,
    );
    let f_final_vals: Vec<f64> = f_final_map.values().copied().collect();
    let f_final = median_val(&f_final_vals);

    let final_err_3v = (6.5 * px_scale).max(3.0);
    let final_err_2v = (6.5 * px_scale).max(2.8);
    let mut final_centers: BTreeMap<usize, Vector3<f64>> = BTreeMap::new();
    for (&c, pose) in &cams_final {
        final_centers.insert(c, pose.center());
    }

    let mut good_pts: BTreeMap<usize, Vector3<f64>> = BTreeMap::new();
    let mut views_per_led = vec![0usize; num_leds];
    let mut all_final_errs = Vec::new();
    for (&led, &x) in &pts_final {
        let seen_c: Vec<(usize, f64)> = active_cams
            .iter()
            .filter_map(|&c| obs_err_final.get(&(c, led)).copied().map(|e| (c, e)))
            .collect();
        if seen_c.len() < 2 {
            continue;
        }
        let errs: Vec<f64> = seen_c.iter().map(|p| p.1).collect();
        let max_err = errs.iter().copied().fold(0.0f64, f64::max);
        let med_err = median_val(&errs);
        // For 2-view points, also verify healthy viewing parallax (reject near-collinear rays)
        if seen_c.len() == 2 {
            let va = (x - final_centers[&seen_c[0].0]).normalize();
            let vb = (x - final_centers[&seen_c[1].0]).normalize();
            if va.cross(&vb).norm() < 0.20 || max_err > final_err_2v {
                continue;
            }
        } else if med_err > final_err_3v {
            continue;
        }
        good_pts.insert(led, x);
        views_per_led[led] = errs.len();
        all_final_errs.extend(errs);
    }

    // Wire-continuity & physical wire-length outlier pruning
    // Catches both isolated spikes (+/-5 median) AND contiguous 2-view cluster bulges
    // (via physical wire-tautness bounds from surrounding 3+ view anchors and +/-12 median).
    let known_ids: Vec<usize> = good_pts.keys().copied().collect();
    let steps: Vec<f64> = known_ids
        .windows(2)
        .filter_map(|w| if w[1] == w[0] + 1 { Some((good_pts[&w[1]] - good_pts[&w[0]]).norm()) } else { None })
        .collect();
    let med_step = median_val(&steps).max(1e-4);
    let p90_step = percentile_val(&steps, 90.0).max(med_step * 1.3);
    let max_wire_step = (p90_step * 1.75).max(med_step * 2.4);

    let anchors_3v: Vec<usize> = known_ids
        .iter()
        .copied()
        .filter(|&led| views_per_led[led] >= 3)
        .collect();

    let mut dropped = Vec::new();
    for (idx_pos, &led) in known_ids.iter().enumerate() {
        let lo = idx_pos.saturating_sub(5);
        let hi = (idx_pos + 6).min(known_ids.len());
        let mut nx = Vec::new();
        let mut ny = Vec::new();
        let mut nz = Vec::new();
        for j in lo..hi {
            if j == idx_pos {
                continue;
            }
            let p = good_pts[&known_ids[j]];
            nx.push(p.x);
            ny.push(p.y);
            nz.push(p.z);
        }
        let mut is_bad = false;
        if nx.len() >= 3 {
            let med_nbr = Vector3::new(median_val(&nx), median_val(&ny), median_val(&nz));
            let dist_med = (good_pts[&led] - med_nbr).norm();
            let limit = (if views_per_led[led] >= 3 { 7.5 } else { 4.8 }) * med_step;
            if dist_med > limit {
                is_bad = true;
            }
        }

        // Physical wire-tautness check for 2-view LEDs (catches multi-LED reflection/ray loops!)
        if !is_bad && views_per_led[led] == 2 && anchors_3v.len() >= 6 {
            let p = good_pts[&led];
            let prev_a = anchors_3v.iter().rev().find(|&&k| k < led).copied();
            let next_b = anchors_3v.iter().find(|&&k| k > led).copied();
            if let (Some(a), Some(b)) = (prev_a, next_b) {
                let span = b - a;
                if span <= 24 {
                    let da = (p - good_pts[&a]).norm();
                    let db = (p - good_pts[&b]).norm();
                    let max_da = ((led - a) as f64) * max_wire_step;
                    let max_db = ((b - led) as f64) * max_wire_step;
                    if da > max_da || db > max_db {
                        is_bad = true;
                    } else if span <= 14 {
                        let alpha = (led - a) as f64 / (span as f64);
                        let chord_pt = good_pts[&a] * (1.0 - alpha) + good_pts[&b] * alpha;
                        if (p - chord_pt).norm() > 4.8 * med_step
                            && (da + db) > 1.85 * (span as f64) * med_step
                        {
                            is_bad = true;
                        }
                    }
                }
            }
            // Broader +/-12 window check for 2-view clusters
            if !is_bad {
                let lo12 = idx_pos.saturating_sub(12);
                let hi12 = (idx_pos + 13).min(known_ids.len());
                let mut bx = Vec::new();
                let mut by = Vec::new();
                let mut bz = Vec::new();
                for j in lo12..hi12 {
                    if j == idx_pos {
                        continue;
                    }
                    let q = good_pts[&known_ids[j]];
                    bx.push(q.x);
                    by.push(q.y);
                    bz.push(q.z);
                }
                if bx.len() >= 8 {
                    let med12 = Vector3::new(median_val(&bx), median_val(&by), median_val(&bz));
                    if (p - med12).norm() > 7.5 * med_step {
                        is_bad = true;
                    }
                }
            }
        }

        if is_bad {
            dropped.push(led);
        }
    }
    for led in &dropped {
        good_pts.remove(led);
        views_per_led[*led] = 0;
    }

    // Determine physical active strand length
    let last_tri = good_pts.keys().next_back().copied().unwrap_or(num_leds.saturating_sub(1));
    let active_count = if let Some(ov) = cfg.override_num_leds {
        ov.clamp(1, num_leds)
    } else if cfg.auto_trim && last_tri + 10 < num_leds {
        warnings.push(format!(
            "Auto-trimmed strand to {} LEDs (no signal detected past LED {}).",
            last_tri + 1,
            last_tri
        ));
        last_tri + 1
    } else {
        num_leds
    };

    // Precompute robust tree up-axis & radial envelope from multi-view triangulated points
    // so single-view rays that climb onto a narrower upper branch don't float out in front of the cone.
    let mut ray_up = Vector3::zeros();
    for pose in cams_final.values() {
        ray_up += pose.r.transpose() * Vector3::new(0.0, -1.0, 0.0);
    }
    let ray_up = if ray_up.norm() > 1e-6 {
        ray_up.normalize()
    } else {
        Vector3::new(0.0, 0.0, 1.0)
    };
    let gp_xs: Vec<f64> = good_pts.values().map(|p| p.x).collect();
    let gp_ys: Vec<f64> = good_pts.values().map(|p| p.y).collect();
    let gp_zs: Vec<f64> = good_pts.values().map(|p| p.z).collect();
    let gp_center = Vector3::new(median_val(&gp_xs), median_val(&gp_ys), median_val(&gp_zs));
    let gp_hr: Vec<(f64, f64)> = good_pts
        .values()
        .map(|p| {
            let d = p - gp_center;
            let h = d.dot(&ray_up);
            let perp = d - ray_up * h;
            (h, perp.norm())
        })
        .collect();
    let gp_hs: Vec<f64> = gp_hr.iter().map(|v| v.0).collect();
    let gp_h_span = (percentile_val(&gp_hs, 98.0) - percentile_val(&gp_hs, 2.0)).max(0.2);

    // Fill missing / dead / occluded LEDs via single-view ray projection + wire interpolation
    let known_sorted: Vec<usize> = good_pts.keys().copied().collect();
    let mut coords_world = vec![Vector3::zeros(); active_count];
    let mut sources = vec!["interpolated".to_string(); active_count];

    for led in 0..active_count {
        if let Some(&p) = good_pts.get(&led) {
            coords_world[led] = p;
            sources[led] = format!("triangulated_{}v", views_per_led[led]);
            continue;
        }
        let prev = known_sorted.iter().rev().find(|&&k| k < led).copied();
        let next = known_sorted.iter().find(|&&k| k > led).copied();
        let x_prior = match (prev, next) {
            (Some(a), Some(b)) => {
                let alpha = (led - a) as f64 / (b - a) as f64;
                good_pts[&a] * (1.0 - alpha) + good_pts[&b] * alpha
            }
            (Some(a), None) => good_pts[&a],
            (None, Some(b)) => good_pts[&b],
            _ => Vector3::zeros(),
        };

        // Try single-view ray projection
        let mut ray_cands: Vec<usize> = active_cams
            .iter()
            .copied()
            .filter(|&c| obs_strict[c].contains_key(&led))
            .collect();
        if ray_cands.is_empty() {
            ray_cands = active_cams
                .iter()
                .copied()
                .filter(|&c| obs_relaxed[c].contains_key(&led))
                .collect();
        }
        let mut best_ray_pt: Option<Vector3<f64>> = None;
        let mut best_ray_dist = 1e9;
        for c in ray_cands {
            let Some(&pose) = cams_final.get(&c) else { continue };
            let f_c = f_final_map.get(&c).copied().unwrap_or(f_final);
            let origin = pose.center();
            let Some(&uv) = obs_strict[c].get(&led).or_else(|| obs_relaxed[c].get(&led)) else { continue };
            let ray_cam = Vector3::new((uv.x - cx) / f_c, (uv.y - cy) / f_c, 1.0);
            let ray_dir = (pose.r.transpose() * ray_cam).normalize();
            let t_proj = (x_prior - origin).dot(&ray_dir);
            if t_proj <= 0.1 {
                continue;
            }
            let mut x_ray = origin + ray_dir * t_proj;

            // If the ray point protrudes beyond the local multi-view 3D surface envelope at its height
            // (e.g., a single-view LED higher up a tapered branch whose lower prior sits at a wider radius),
            // slide along the exact same viewing ray onto the local surface envelope (keeps 0px camera error!).
            let d_ray = x_ray - gp_center;
            let h_ray = d_ray.dot(&ray_up);
            let r_ray = (d_ray - ray_up * h_ray).norm();
            let band_half = 0.09 * gp_h_span;
            let band_rs: Vec<f64> = gp_hr
                .iter()
                .filter_map(|&(hj, rj)| if (hj - h_ray).abs() <= band_half { Some(rj) } else { None })
                .collect();
            if band_rs.len() >= 10 {
                let r_env = percentile_val(&band_rs, 90.0) * 1.05;
                if r_ray > r_env {
                    let o_rel = origin - gp_center;
                    let o_perp = o_rel - ray_up * o_rel.dot(&ray_up);
                    let d_perp = ray_dir - ray_up * ray_dir.dot(&ray_up);
                    let a_q = d_perp.norm_squared();
                    if a_q > 1e-8 {
                        let b_q = 2.0 * o_perp.dot(&d_perp);
                        let c_q = o_perp.norm_squared() - r_env * r_env;
                        let disc = b_q * b_q - 4.0 * a_q * c_q;
                        let t_adj = if disc >= 0.0 {
                            let sq = disc.sqrt();
                            let t1 = (-b_q - sq) / (2.0 * a_q);
                            let t2 = (-b_q + sq) / (2.0 * a_q);
                            if (t1 - t_proj).abs() <= (t2 - t_proj).abs() { t1 } else { t2 }
                        } else {
                            -b_q / (2.0 * a_q)
                        };
                        if t_adj > 0.1 {
                            let cand = origin + ray_dir * t_adj;
                            if (cand - x_prior).norm() < 4.0 * med_step {
                                x_ray = cand;
                            }
                        }
                    }
                }
            }

            let dist = (x_ray - x_prior).norm();
            if dist < best_ray_dist && dist < 4.0 * med_step {
                best_ray_dist = dist;
                best_ray_pt = Some(x_ray);
            }
        }
        if let Some(p_ray) = best_ray_pt {
            coords_world[led] = p_ray;
            sources[led] = "single_view_ray".into();
        } else {
            coords_world[led] = x_prior;
            sources[led] = "interpolated".into();
        }
    }

    let (coords_tree, cams_tree) = align_tree_frame(&coords_world, &cams_final, n_cams);
    let leds_export = build_leds_export(&coords_tree, &sources);

    let mut cameras_out = Vec::with_capacity(n_cams);
    for c in 0..n_cams {
        let errs_c: Vec<f64> = obs_err_final
            .iter()
            .filter_map(|(&(ci, led), &e)| if ci == c && led < active_count { Some(e) } else { None })
            .collect();
        let (pos, az, active) = if let Some(cp) = cams_tree[c] {
            let az = cp.x.atan2(-cp.y).to_degrees();
            ([
                (cp.x * 1e4).round() / 1e4,
                (cp.y * 1e4).round() / 1e4,
                (cp.z * 1e4).round() / 1e4,
            ], (az * 10.0).round() / 10.0, true)
        } else {
            ([0.0, 0.0, 0.0], 0.0, false)
        };
        cameras_out.push(Camera3D {
            index: c,
            name: views[c].name.clone(),
            pos,
            azimuth_deg: az,
            used_leds: errs_c.len(),
            median_err_px: (median_val(&errs_c) * 100.0).round() / 100.0,
            active,
        });
    }

    let n_tri = sources.iter().filter(|s| s.starts_with("triangulated")).count();
    let n_ray = sources.iter().filter(|s| *s == "single_view_ray").count();
    let n_int = sources.iter().filter(|s| *s == "interpolated").count();

    SolveResult {
        ok: true,
        error: None,
        warnings,
        fallback_tier,
        num_leds: active_count,
        focal_length_px: (f_final * 10.0).round() / 10.0,
        equiv_35mm_mm: ((f_final * 36.0 / h0) * 10.0).round() / 10.0,
        reproj_median_px: (median_val(&all_final_errs) * 100.0).round() / 100.0,
        reproj_p95_px: (percentile_val(&all_final_errs, 95.0) * 100.0).round() / 100.0,
        counts: CoverageCounts {
            triangulated: n_tri,
            single_view_ray: n_ray,
            interpolated: n_int,
        },
        cameras: cameras_out,
        leds: leds_export,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solve_real_tree_detections() {
        let path = std::path::Path::new("../../mapper/out/detections_2d.json");
        if !path.exists() {
            return;
        }
        let raw = std::fs::read_to_string(path).unwrap();
        let views: Vec<ViewDetections> = serde_json::from_str(&raw).unwrap();
        let res = solve_multiview_3d(&views, &SolveConfig::default());
        println!(
            "Rust solver: tier={} leds={} f={:.1}px (~{:.1}mm) med={:.2}px p95={:.2}px tri={} ray={} interp={}",
            res.fallback_tier,
            res.num_leds,
            res.focal_length_px,
            res.equiv_35mm_mm,
            res.reproj_median_px,
            res.reproj_p95_px,
            res.counts.triangulated,
            res.counts.single_view_ray,
            res.counts.interpolated,
        );
        for c in &res.cameras {
            println!("  Cam {} ({}): az={:+.1}deg err={:.2}px leds={}", c.index, c.name, c.azimuth_deg, c.median_err_px, c.used_leds);
        }
        assert!(res.ok);
        assert_eq!(res.num_leds, 450);
        assert!(res.reproj_median_px < 2.2, "median error too high: {}", res.reproj_median_px);
        assert!(res.counts.triangulated >= 340, "too few triangulated: {}", res.counts.triangulated);
    }
}
