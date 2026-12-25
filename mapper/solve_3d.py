#!/usr/bin/env python3
"""
Stage 2: Multi-view camera pose estimation, global bundle adjustment,
3D triangulation, outlier rejection, wire-aware interpolation, and export
(JSON + Arduino PROGMEM header + 3D verification plots).
"""
import json
import math
import sys
from pathlib import Path
import numpy as np
import cv2
from scipy.optimize import least_squares
from scipy.sparse import lil_matrix
import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt

NUM_LEDS = 500


def rodrigues_to_mat(rvec: np.ndarray) -> np.ndarray:
    R, _ = cv2.Rodrigues(rvec.astype(np.float64))
    return R


def mat_to_rodrigues(R: np.ndarray) -> np.ndarray:
    rvec, _ = cv2.Rodrigues(R.astype(np.float64))
    return rvec.ravel()


def project_points(X: np.ndarray, rvec: np.ndarray, tvec: np.ndarray, f: float, cx: float, cy: float) -> np.ndarray:
    R = rodrigues_to_mat(rvec)
    Xc = (R @ X.T).T + tvec.reshape(1, 3)
    z = np.where(np.abs(Xc[:, 2]) < 1e-6, 1e-6, Xc[:, 2])
    u = f * (Xc[:, 0] / z) + cx
    v = f * (Xc[:, 1] / z) + cy
    return np.stack([u, v], axis=1)


def triangulate_two_views(pts0, pts1, K, R0, t0, R1, t1):
    P0 = K @ np.hstack([R0, t0.reshape(3, 1)])
    P1 = K @ np.hstack([R1, t1.reshape(3, 1)])
    Xh = cv2.triangulatePoints(P0, P1, pts0.T.astype(np.float64), pts1.T.astype(np.float64))
    X = (Xh[:3] / Xh[3:]).T
    return X


def triangulate_multiview_dlt(obs_uv, cams_P):
    """Linear DLT triangulation of a single 3D point from >=2 views."""
    A = []
    for (u, v), P in zip(obs_uv, cams_P):
        A.append(u * P[2] - P[0])
        A.append(v * P[2] - P[1])
    A = np.array(A, dtype=np.float64)
    _, _, Vt = np.linalg.svd(A)
    Xh = Vt[-1]
    if abs(Xh[3]) < 1e-9:
        return None
    return Xh[:3] / Xh[3]


def init_cameras_and_points(obs, W, H, f_init):
    """Incremental SfM initialization from exact LED correspondences."""
    n_cams = len(obs)
    cx, cy = W / 2.0, H / 2.0
    K = np.array([[f_init, 0, cx], [0, f_init, cy], [0, 0, 1]], dtype=np.float64)

    # Find best initial camera pair: many shared points + good parallax
    best_pair = None
    best_score = -1.0
    for i in range(n_cams):
        for j in range(i + 1, n_cams):
            shared = sorted(set(obs[i].keys()) & set(obs[j].keys()))
            if len(shared) < 25:
                continue
            pts_i = np.array([obs[i][k] for k in shared], dtype=np.float64)
            pts_j = np.array([obs[j][k] for k in shared], dtype=np.float64)
            E, mask = cv2.findEssentialMat(pts_i, pts_j, K, method=cv2.RANSAC, prob=0.999, threshold=4.0)
            if E is None or mask is None:
                continue
            inl = mask.ravel().astype(bool)
            if inl.sum() < 20:
                continue
            n_cheir, R, t, mask_pose = cv2.recoverPose(E, pts_i[inl], pts_j[inl], K)
            # Measure parallax angle via median triangulation angle
            X = triangulate_two_views(pts_i[inl], pts_j[inl], K, np.eye(3), np.zeros(3), R, t.ravel())
            c1 = -R.T @ t.ravel()
            v0 = X / (np.linalg.norm(X, axis=1, keepdims=True) + 1e-9)
            v1 = (X - c1) / (np.linalg.norm(X - c1, axis=1, keepdims=True) + 1e-9)
            angles = np.degrees(np.arccos(np.clip(np.sum(v0 * v1, axis=1), -1.0, 1.0)))
            med_angle = float(np.median(angles))
            # Prefer pairs with strong parallax (30-120 deg) and high inlier count
            parallax_weight = math.sin(math.radians(min(max(med_angle, 5.0), 175.0)))
            score = n_cheir * parallax_weight
            if score > best_score:
                best_score = score
                best_pair = (i, j, R, t.ravel(), shared, inl, med_angle, n_cheir)

    if best_pair is None:
        return None

    c0, c1, R1, t1, shared, inl, med_angle, n_cheir = best_pair
    cams = {
        c0: (np.eye(3), np.zeros(3)),
        c1: (R1, t1),
    }

    # Initial 3D points from best pair
    pts_3d = {}
    P_map = {c: K @ np.hstack([cams[c][0], cams[c][1].reshape(3, 1)]) for c in cams}
    for k in shared:
        X = triangulate_multiview_dlt([obs[c0][k], obs[c1][k]], [P_map[c0], P_map[c1]])
        if X is None:
            continue
        # Check positive depth in both cameras and reasonable reprojection error
        z0 = X[2]
        z1 = (R1 @ X + t1)[2]
        if z0 <= 0.1 or z1 <= 0.1:
            continue
        uv0 = project_points(X[None], np.zeros(3), np.zeros(3), f_init, cx, cy)[0]
        uv1 = project_points(X[None], mat_to_rodrigues(R1), t1, f_init, cx, cy)[0]
        e0 = np.linalg.norm(uv0 - obs[c0][k])
        e1 = np.linalg.norm(uv1 - obs[c1][k])
        if e0 < 12.0 and e1 < 12.0:
            pts_3d[k] = X

    # Register remaining cameras via PnP
    while len(cams) < n_cams:
        best_c = None
        best_shared = []
        for c in range(n_cams):
            if c in cams:
                continue
            sh = sorted(set(obs[c].keys()) & set(pts_3d.keys()))
            if len(sh) > len(best_shared):
                best_shared = sh
                best_c = c
        if best_c is None or len(best_shared) < 6:
            return None

        obj_pts = np.array([pts_3d[k] for k in best_shared], dtype=np.float64)
        img_pts = np.array([obs[best_c][k] for k in best_shared], dtype=np.float64)
        ok, rvec, tvec, inliers = cv2.solvePnPRansac(
            obj_pts, img_pts, K, None,
            iterationsCount=2000, reprojectionError=10.0, confidence=0.999,
            flags=cv2.SOLVEPNP_EPNP,
        )
        if not ok or inliers is None or len(inliers) < 6:
            return None
        # Refine PnP on inliers
        inl_idx = inliers.ravel()
        ok2, rvec, tvec = cv2.solvePnP(
            obj_pts[inl_idx], img_pts[inl_idx], K, None,
            rvec=rvec, tvec=tvec, useExtrinsicGuess=True, flags=cv2.SOLVEPNP_ITERATIVE,
        )
        R_c = rodrigues_to_mat(rvec)
        cams[best_c] = (R_c, tvec.ravel())
        P_map[best_c] = K @ np.hstack([R_c, tvec.reshape(3, 1)])

        # Triangulate any LEDs now seen by >=2 registered cameras
        for led in range(NUM_LEDS):
            if led in pts_3d:
                continue
            seen = [c for c in cams if led in obs[c]]
            if len(seen) < 2:
                continue
            X = triangulate_multiview_dlt([obs[c][led] for c in seen], [P_map[c] for c in seen])
            if X is None:
                continue
            # Check positive depth and reprojection in at least 2 views
            good = 0
            for c in seen:
                Rc, tc = cams[c]
                Xc = Rc @ X + tc
                if Xc[2] <= 0.1:
                    continue
                uv = np.array([f_init * Xc[0] / Xc[2] + cx, f_init * Xc[1] / Xc[2] + cy])
                if np.linalg.norm(uv - obs[c][led]) < 15.0:
                    good += 1
            if good >= 2:
                pts_3d[led] = X

    return cams, pts_3d, (c0, c1, med_angle)


def bundle_adjust(cams, pts_3d, obs, W, H, f_init, anchor_c0, anchor_c1, optimize_f=True):
    """Global bundle adjustment with Huber/soft_l1 loss and sparse Jacobian."""
    cx, cy = W / 2.0, H / 2.0
    n_cams = len(cams)
    led_ids = sorted(pts_3d.keys())
    led_to_idx = {led: idx for idx, led in enumerate(led_ids)}

    # Build observation list (cam_idx, pt_idx, u, v)
    obs_cam = []
    obs_pt = []
    obs_uv = []
    for c in range(n_cams):
        for led in led_ids:
            if led in obs[c]:
                obs_cam.append(c)
                obs_pt.append(led_to_idx[led])
                obs_uv.append(obs[c][led])
    obs_cam = np.array(obs_cam, dtype=int)
    obs_pt = np.array(obs_pt, dtype=int)
    obs_uv = np.array(obs_uv, dtype=np.float64)

    # Free cameras = all except anchor_c0 (fixed at I, 0)
    free_cams = [c for c in range(n_cams) if c != anchor_c0]
    cam_to_slot = {c: idx for idx, c in enumerate(free_cams)}

    # Parameter vector: [f (if optimize_f), free_cam rvec/tvec (6 each), pts_3d (3 each)]
    f_offset = 1 if optimize_f else 0
    cam_offset = f_offset
    pt_offset = cam_offset + 6 * len(free_cams)

    x0 = np.zeros(pt_offset + 3 * len(led_ids), dtype=np.float64)
    if optimize_f:
        x0[0] = f_init
    for c in free_cams:
        s = cam_offset + 6 * cam_to_slot[c]
        x0[s:s + 3] = mat_to_rodrigues(cams[c][0])
        x0[s + 3:s + 6] = cams[c][1]
    for idx, led in enumerate(led_ids):
        p = pt_offset + 3 * idx
        x0[p:p + 3] = pts_3d[led]

    # Sparsity matrix for residuals (2 per obs + 1 scale anchor on t of anchor_c1)
    n_res = 2 * len(obs_cam) + 1
    A = lil_matrix((n_res, len(x0)), dtype=int)
    for k in range(len(obs_cam)):
        r0 = 2 * k
        if optimize_f:
            A[r0:r0 + 2, 0] = 1
        c = obs_cam[k]
        if c in cam_to_slot:
            s = cam_offset + 6 * cam_to_slot[c]
            A[r0:r0 + 2, s:s + 6] = 1
        p = pt_offset + 3 * obs_pt[k]
        A[r0:r0 + 2, p:p + 3] = 1
    # Scale constraint on anchor_c1 translation norm == 1.0
    s1 = cam_offset + 6 * cam_to_slot[anchor_c1]
    A[n_res - 1, s1 + 3:s1 + 6] = 1

    def unpack(params):
        f = params[0] if optimize_f else f_init
        R_list = [None] * n_cams
        t_list = [None] * n_cams
        R_list[anchor_c0] = cams[anchor_c0][0]
        t_list[anchor_c0] = cams[anchor_c0][1]
        for c in free_cams:
            s = cam_offset + 6 * cam_to_slot[c]
            R_list[c] = rodrigues_to_mat(params[s:s + 3])
            t_list[c] = params[s + 3:s + 6]
        X = params[pt_offset:].reshape((-1, 3))
        return f, R_list, t_list, X

    def residuals(params):
        f, R_list, t_list, X = unpack(params)
        res = np.empty(n_res, dtype=np.float64)
        for c in range(n_cams):
            m = obs_cam == c
            if not np.any(m):
                continue
            Xc = (R_list[c] @ X[obs_pt[m]].T).T + t_list[c].reshape(1, 3)
            z = np.where(np.abs(Xc[:, 2]) < 1e-5, 1e-5, Xc[:, 2])
            u = f * (Xc[:, 0] / z) + cx
            v = f * (Xc[:, 1] / z) + cy
            idx = np.where(m)[0]
            res[2 * idx] = u - obs_uv[m, 0]
            res[2 * idx + 1] = v - obs_uv[m, 1]
        res[n_res - 1] = 100.0 * (np.linalg.norm(t_list[anchor_c1]) - 1.0)
        return res

    # Bounds on f to prevent degeneracy
    lb = np.full(len(x0), -np.inf)
    ub = np.full(len(x0), np.inf)
    if optimize_f:
        lb[0] = 300.0
        ub[0] = 3000.0

    sol = least_squares(
        residuals, x0, jac_sparsity=A, bounds=(lb, ub),
        loss="soft_l1", f_scale=2.5, xtol=1e-6, ftol=1e-6, max_nfev=150,
    )
    f_opt, R_list, t_list, X_opt = unpack(sol.x)
    cams_opt = {c: (R_list[c], t_list[c]) for c in range(n_cams)}
    pts_opt = {led: X_opt[idx] for idx, led in enumerate(led_ids)}

    # Per-observation pixel errors
    raw_res = residuals(sol.x)[:-1].reshape((-1, 2))
    err_px = np.linalg.norm(raw_res, axis=1)
    obs_errors = {}
    for k in range(len(obs_cam)):
        obs_errors[(int(obs_cam[k]), int(led_ids[obs_pt[k]]))] = float(err_px[k])

    return f_opt, cams_opt, pts_opt, err_px, obs_errors


def align_tree_frame(pts_3d_all, cams):
    """
    Rotate and translate 3D points so:
      - +Z points UP (from average camera portrait up-vector)
      - Tree center is at (x=0, y=0)
      - +X faces camera 0
      - Coordinates are isotropically scaled so max(|x|,|y|,|z|) <= 1.0
        (with z centered in [-1, 1] or [0, 1] in JSON)
    """
    # Average camera up vector in world coords: image -y is UP -> R^T @ [0, -1, 0]
    ups = np.array([R.T @ np.array([0.0, -1.0, 0.0]) for R, _ in cams.values()])
    z_axis = ups.mean(axis=0)
    z_axis /= np.linalg.norm(z_axis)

    # Camera 0 center in world coords -> defines front (+Y or +X)
    c0_pos = -cams[0][0].T @ cams[0][1]
    c_positions = np.array([-R.T @ t for R, t in cams.values()])
    tree_center = np.median(pts_3d_all, axis=0)

    # Forward axis pointing from tree center toward camera 0 (projected horizontal)
    front = c0_pos - tree_center
    front = front - np.dot(front, z_axis) * z_axis
    front /= np.linalg.norm(front)

    # Right-handed frame: X = right (when facing tree from cam 0), Y = front (toward cam 0), Z = up
    # Check: right x front = up -> x = cross(front, z_axis)? No: front x z = right! Let's check:
    # If front = -Y (cam 0 at -Y looking +Y), then right = +X, up = +Z -> X x Y = Z!
    y_axis = -front  # +Y goes away from cam 0 (into tree), cam 0 is at -Y
    x_axis = np.cross(y_axis, z_axis)
    x_axis /= np.linalg.norm(x_axis)
    y_axis = np.cross(z_axis, x_axis)
    y_axis /= np.linalg.norm(y_axis)

    R_align = np.vstack([x_axis, y_axis, z_axis])  # 3x3: p_tree = R_align @ (p_world - origin)

    pts_rot = (R_align @ (pts_3d_all - tree_center).T).T
    cams_rot = (R_align @ (c_positions - tree_center).T).T

    # Refine horizontal center using median of upper/lower rings (robust to asymmetric branches)
    cx = float(np.median(pts_rot[:, 0]))
    cy = float(np.median(pts_rot[:, 1]))
    z_min = float(np.percentile(pts_rot[:, 2], 1))
    z_max = float(np.percentile(pts_rot[:, 2], 99))
    cz = 0.5 * (z_min + z_max)
    shift = np.array([cx, cy, cz])
    pts_centered = pts_rot - shift
    cams_centered = cams_rot - shift

    # Isotropic scale so all points fit cleanly inside [-1, 1] cube (with z roughly [-1, 1])
    max_abs = float(np.max(np.abs(pts_centered)))
    scale = 1.0 / max_abs
    return pts_centered * scale, cams_centered * scale, R_align, tree_center, shift, scale


def main():
    out_dir = Path(sys.argv[1])
    with open(out_dir / "detections_2d.json") as f:
        views = json.load(f)

    n_cams = len(views)
    W = views[0]["width"]
    H = views[0]["height"]

    # Build strict observation dict for initial pose & triangulation, plus relaxed dict for rescue
    obs_strict = [{} for _ in range(n_cams)]
    obs_relaxed = [{} for _ in range(n_cams)]
    for c, v in enumerate(views):
        for d in v["detections"]:
            led = d["led"]
            if d["valid"]:
                obs_strict[c][led] = np.array([d["u"], d["v"]], dtype=np.float64)
            if d["peak"] >= 8.0 and d["snr"] >= 1.4 and d["spread"] <= 20.0:
                obs_relaxed[c][led] = np.array([d["u"], d["v"]], dtype=np.float64)

    print(f"Strict 2D observations per view: {[len(o) for o in obs_strict]}")
    print(f"Relaxed 2D observations per view: {[len(o) for o in obs_relaxed]}")

    # Try candidate initial focal lengths to find the best global model
    best_ba = None
    for f_try in [700.0, 950.0, 1200.0]:
        init = init_cameras_and_points(obs_strict, W, H, f_try)
        if init is None:
            print(f"  f_init={f_try}: init failed")
            continue
        cams, pts_3d, (c0, c1, med_ang) = init
        f_opt, cams_opt, pts_opt, err_px, obs_err = bundle_adjust(
            cams, pts_3d, obs_strict, W, H, f_try, c0, c1, optimize_f=True
        )
        med_err = float(np.median(err_px))
        print(f"  f_init={f_try:.0f} -> f_opt={f_opt:.1f}, pair=({c0},{c1}, {med_ang:.1f}deg), "
              f"pts={len(pts_opt)}, med_err={med_err:.2f}px, p95={np.percentile(err_px, 95):.2f}px")
        if best_ba is None or med_err < best_ba[0]:
            best_ba = (med_err, f_opt, cams_opt, pts_opt, obs_err, c0, c1)

    if best_ba is None:
        raise RuntimeError("SfM initialization failed across all focal lengths!")

    _, f_opt, cams_opt, pts_opt, obs_err, c0, c1 = best_ba
    cx, cy = W / 2.0, H / 2.0
    K_opt = np.array([[f_opt, 0, cx], [0, f_opt, cy], [0, 0, 1]], dtype=np.float64)
    P_opt = {c: K_opt @ np.hstack([cams_opt[c][0], cams_opt[c][1].reshape(3, 1)]) for c in range(n_cams)}

    # Pass 2: Prune bad observations (> 8px error) & rescue relaxed observations that agree with epipolar geometry (< 8px)!
    obs_clean = [{} for _ in range(n_cams)]
    for (c, led), err in obs_err.items():
        if err <= 8.0:
            obs_clean[c][led] = obs_strict[c][led]

    # Try triangulating every LED using relaxed observations + checking reprojection consistency
    pts_rescued = dict(pts_opt)
    for led in range(NUM_LEDS):
        # Gather all relaxed observations for this LED
        cand_cams = [c for c in range(n_cams) if led in obs_relaxed[c]]
        if len(cand_cams) < 2:
            continue
        # Try all pairs if >2 cams to find best consistent subset (RANSAC over views)
        best_X = None
        best_inliers = []
        best_err_sum = 1e9
        for a_idx in range(len(cand_cams)):
            for b_idx in range(a_idx + 1, len(cand_cams)):
                ca, cb = cand_cams[a_idx], cand_cams[b_idx]
                X = triangulate_multiview_dlt([obs_relaxed[ca][led], obs_relaxed[cb][led]], [P_opt[ca], P_opt[cb]])
                if X is None:
                    continue
                inliers = []
                err_sum = 0.0
                for c in cand_cams:
                    Rc, tc = cams_opt[c]
                    Xc = Rc @ X + tc
                    if Xc[2] <= 0.1:
                        continue
                    uv = np.array([f_opt * Xc[0] / Xc[2] + cx, f_opt * Xc[1] / Xc[2] + cy])
                    e = float(np.linalg.norm(uv - obs_relaxed[c][led]))
                    if e <= 8.0:
                        inliers.append(c)
                        err_sum += e
                if len(inliers) > len(best_inliers) or (len(inliers) == len(best_inliers) and err_sum < best_err_sum):
                    best_inliers = inliers
                    best_err_sum = err_sum
                    best_X = X
        if len(best_inliers) >= 2:
            X_ref = triangulate_multiview_dlt(
                [obs_relaxed[c][led] for c in best_inliers],
                [P_opt[c] for c in best_inliers],
            )
            if X_ref is not None:
                pts_rescued[led] = X_ref
                for c in best_inliers:
                    obs_clean[c][led] = obs_relaxed[c][led]

    # Keep only LEDs with >=2 clean observations for final bundle adjustment
    pts_for_ba = {}
    for led, X in pts_rescued.items():
        if sum(1 for c in range(n_cams) if led in obs_clean[c]) >= 2:
            pts_for_ba[led] = X

    # Final Bundle Adjustment
    f_final, cams_final, pts_final, err_final, obs_err_final = bundle_adjust(
        cams_opt, pts_for_ba, obs_clean, W, H, f_opt, c0, c1, optimize_f=True
    )

    # Drop any remaining points whose max reprojection error > 8px
    good_pts = {}
    views_per_led = np.zeros(NUM_LEDS, dtype=int)
    for led, X in pts_final.items():
        errs = [obs_err_final[(c, led)] for c in range(n_cams) if (c, led) in obs_err_final]
        if len(errs) >= 2 and np.median(errs) <= 6.0:
            good_pts[led] = X
            views_per_led[led] = len(errs)

    print(f"\n=== Final Bundle Adjustment ===")
    print(f"  Focal length: {f_final:.1f} px (on {W}x{H}, equiv 35mm ~ {f_final * 36.0 / H:.1f}mm)")
    print(f"  Triangulated LEDs (>=2 views): {len(good_pts)}/{NUM_LEDS}")
    print(f"  Reprojection error: median={np.median(err_final):.2f}px, p95={np.percentile(err_final, 95):.2f}px, max={np.max(err_final):.2f}px")

    # Wire-continuity outlier check: catch any wild 3D jump relative to local wire neighborhood
    known_ids = sorted(good_pts.keys())
    steps = [np.linalg.norm(good_pts[b] - good_pts[a]) for a, b in zip(known_ids[:-1], known_ids[1:]) if b == a + 1]
    med_step = float(np.median(steps))
    p95_step = float(np.percentile(steps, 95))
    print(f"  Consecutive LED spacing (world units): median={med_step:.4f}, p95={p95_step:.4f}")

    # Prune any triangulated point far from its local +/-5 wire neighborhood median
    dropped_jump = []
    for idx_pos, led in enumerate(known_ids):
        lo = max(0, idx_pos - 5)
        hi = min(len(known_ids), idx_pos + 6)
        nbr_pts = np.array([good_pts[known_ids[j]] for j in range(lo, hi) if j != idx_pos])
        if len(nbr_pts) < 3:
            continue
        med_nbr = np.median(nbr_pts, axis=0)
        dist_med = float(np.linalg.norm(good_pts[led] - med_nbr))
        # Allow slightly larger distance only for 3+ view points; 2-view false matches get pruned tightly
        limit = (7.5 if views_per_led[led] >= 3 else 5.0) * med_step
        if dist_med > limit:
            dropped_jump.append(led)
    for led in dropped_jump:
        del good_pts[led]
        views_per_led[led] = 0
    if dropped_jump:
        print(f"  Pruned {len(dropped_jump)} wire-jump outliers: {dropped_jump}")

    # Fill missing LEDs:
    # 1) First interpolate along the wire to get a smooth prior X_interp
    # 2) If LED has a clean single-view detection, project X_interp onto that camera's 3D ray!
    coords_world = np.zeros((NUM_LEDS, 3), dtype=np.float64)
    source = ["missing"] * NUM_LEDS
    known_sorted = sorted(good_pts.keys())
    for led in known_sorted:
        coords_world[led] = good_pts[led]
        source[led] = f"triangulated_{views_per_led[led]}v"

    # Linear interpolation for missing LEDs (with endpoint extrapolation clamped)
    for led in range(NUM_LEDS):
        if led in good_pts:
            continue
        prevs = [k for k in known_sorted if k < led]
        nexts = [k for k in known_sorted if k > led]
        if prevs and nexts:
            a, b = prevs[-1], nexts[0]
            alpha = (led - a) / float(b - a)
            X_prior = (1.0 - alpha) * good_pts[a] + alpha * good_pts[b]
        elif prevs:
            X_prior = good_pts[prevs[-1]].copy()
        else:
            X_prior = good_pts[nexts[0]].copy()

        # Check if we have a single-view observation that lies close to X_prior's projection
        ray_candidates = [c for c in range(n_cams) if led in obs_strict[c]]
        if not ray_candidates:
            ray_candidates = [c for c in range(n_cams) if led in obs_relaxed[c]]

        best_ray_pt = None
        best_ray_dist = 1e9
        for c in ray_candidates:
            Rc, tc = cams_final[c]
            cam_origin = -Rc.T @ tc
            u, v = obs_relaxed[c][led]
            ray_cam = np.array([(u - cx) / f_final, (v - cy) / f_final, 1.0])
            ray_dir = Rc.T @ ray_cam
            ray_dir /= np.linalg.norm(ray_dir)
            # Closest point on ray to X_prior
            t_proj = float(np.dot(X_prior - cam_origin, ray_dir))
            if t_proj <= 0.1:
                continue
            X_ray = cam_origin + t_proj * ray_dir
            dist = float(np.linalg.norm(X_ray - X_prior))
            if dist < best_ray_dist and dist < 4.0 * med_step:
                best_ray_dist = dist
                best_ray_pt = X_ray

        if best_ray_pt is not None:
            coords_world[led] = best_ray_pt
            source[led] = "single_view_ray"
        else:
            coords_world[led] = X_prior
            source[led] = "interpolated"

    # Auto-trim trailing non-existent LEDs if the physical string is shorter than 500
    active_count = NUM_LEDS
    if len(sys.argv) >= 3:
        active_count = int(sys.argv[2])
    else:
        # Detect clean end of physical strand (last LED triangulated in >=2 views, rounded up to multiple of 10 if within 5)
        last_tri = max(good_pts.keys())
        if last_tri < NUM_LEDS - 10:
            active_count = last_tri + 1
            print(f"  Physical strand ends at LED {last_tri} -> trimming active map to {active_count} LEDs")

    coords_world = coords_world[:active_count]
    source = source[:active_count]

    n_tri = sum(1 for s in source if s.startswith("triangulated"))
    n_ray = sum(1 for s in source if s == "single_view_ray")
    n_int = sum(1 for s in source if s == "interpolated")
    print(f"\n=== Final {active_count}-LED Coverage ===")
    print(f"  Triangulated (2-4 views): {n_tri}")
    print(f"  Single-view ray-projected: {n_ray}")
    print(f"  Wire-interpolated:         {n_int}")

    # Align to canonical upright tree frame
    coords_tree, cams_tree, R_align, tree_center, shift, scale = align_tree_frame(coords_world, cams_final)

    print("\n=== Solved Camera Positions (Tree Frame) ===")
    for c in range(n_cams):
        p = cams_tree[c]
        az = math.degrees(math.atan2(p[0], -p[1]))
        dist = float(np.linalg.norm(p[:2]))
        print(f"  Cam {c} ({views[c]['name']}): pos=({p[0]:+.2f}, {p[1]:+.2f}, {p[2]:+.2f}) "
              f"dist={dist:.2f} azimuth={az:+.1f} deg")

    # Quantize to int8_t [-127, 127] preserving isotropic geometry
    coords_i8 = np.clip(np.round(coords_tree * 127.0), -127, 127).astype(np.int8)

    # Save JSON
    out_json = out_dir / "led_coords_3d.json"
    export = {
        "num_leds": active_count,
        "focal_length_px": round(float(f_final), 2),
        "equiv_35mm_mm": round(float(f_final * 36.0 / H), 1),
        "reproj_median_px": round(float(np.median(err_final)), 3),
        "reproj_p95_px": round(float(np.percentile(err_final, 95)), 3),
        "counts": {"triangulated": n_tri, "single_view_ray": n_ray, "interpolated": n_int},
        "cameras": [
            {
                "index": c,
                "name": views[c]["name"],
                "pos": [round(float(v), 4) for v in cams_tree[c]],
                "azimuth_deg": round(math.degrees(math.atan2(cams_tree[c][0], -cams_tree[c][1])), 1),
            }
            for c in range(n_cams)
        ],
        "leds": [
            {
                "i": i,
                "x": round(float(coords_tree[i, 0]), 5),
                "y": round(float(coords_tree[i, 1]), 5),
                "z": round(float(coords_tree[i, 2]), 5),
                "ix": int(coords_i8[i, 0]),
                "iy": int(coords_i8[i, 1]),
                "iz": int(coords_i8[i, 2]),
                "source": source[i],
            }
            for i in range(active_count)
        ],
    }
    with open(out_json, "w") as f:
        json.dump(export, f, indent=2)
    print(f"\nSaved {out_json}")

    # Precompute cylindrical coordinates (angle8, height8, radius8) in [0..255] for fast AVR integer math
    z_tree_lo = float(np.percentile(coords_tree[:, 2], 2.5))  # bottom of canopy (ignores floor lead-in)
    z_tree_hi = float(np.max(coords_tree[:, 2]))
    r_max = float(np.max(np.hypot(coords_tree[:, 0], coords_tree[:, 1])))
    cyl_u8 = np.zeros((active_count, 3), dtype=np.uint8)
    for i in range(active_count):
        x, y, z = coords_tree[i]
        ang = math.atan2(y, x)  # [-pi, pi]
        a8 = int(round(((ang + math.pi) / (2.0 * math.pi)) * 255.0)) & 0xFF
        h_norm = (z - z_tree_lo) / max(1e-6, z_tree_hi - z_tree_lo)
        h8 = int(np.clip(round(h_norm * 255.0), 0, 255))
        r8 = int(np.clip(round((math.hypot(x, y) / max(1e-6, r_max)) * 255.0), 0, 255))
        cyl_u8[i] = (a8, h8, r8)

    # Save Arduino PROGMEM header in src/led_coords.h
    header_path = out_dir.parent.parent / "src" / "led_coords.h"
    with open(header_path, "w") as f:
        f.write("#ifndef LED_COORDS_H\n#define LED_COORDS_H\n\n")
        f.write("#include <avr/pgmspace.h>\n#include <stdint.h>\n\n")
        f.write(f"// Auto-generated 3D Christmas tree LED map ({active_count} LEDs)\n")
        f.write(f"// Triangulated: {n_tri}, Single-view ray: {n_ray}, Interpolated: {n_int}\n")
        f.write(f"// Median reprojection error: {np.median(err_final):.2f} px across 4 camera views\n")
        f.write("// Cartesian: isotropic int8_t in [-127, 127]: X=right, Y=depth, Z=up\n")
        f.write("// Cylindrical: uint8_t in [0, 255]: A=azimuth (0..255=360deg), H=canopy height, R=radius\n")
        f.write(f"#define MAPPED_NUM_LEDS {active_count}\n\n")
        f.write(f"const int8_t LED_COORDS[{active_count}][3] PROGMEM = {{\n")
        for i in range(active_count):
            ix, iy, iz = int(coords_i8[i, 0]), int(coords_i8[i, 1]), int(coords_i8[i, 2])
            f.write(f"    {{{ix:4d}, {iy:4d}, {iz:4d}}}, // {i:3d} ({source[i]})\n")
        f.write("};\n\n")
        f.write(f"const uint8_t LED_CYL[{active_count}][3] PROGMEM = {{\n")
        for i in range(active_count):
            a8, h8, r8 = int(cyl_u8[i, 0]), int(cyl_u8[i, 1]), int(cyl_u8[i, 2])
            f.write(f"    {{{a8:3d}, {h8:3d}, {r8:3d}}}, // {i:3d}\n")
        f.write("};\n\n")
        f.write("inline int8_t  ledX(int i) { return (int8_t)pgm_read_byte(&LED_COORDS[i][0]); }\n")
        f.write("inline int8_t  ledY(int i) { return (int8_t)pgm_read_byte(&LED_COORDS[i][1]); }\n")
        f.write("inline int8_t  ledZ(int i) { return (int8_t)pgm_read_byte(&LED_COORDS[i][2]); }\n")
        f.write("inline uint8_t ledAngle(int i)  { return pgm_read_byte(&LED_CYL[i][0]); }\n")
        f.write("inline uint8_t ledHeight(int i) { return pgm_read_byte(&LED_CYL[i][1]); }\n")
        f.write("inline uint8_t ledRadius(int i) { return pgm_read_byte(&LED_CYL[i][2]); }\n\n")
        f.write("#endif // LED_COORDS_H\n")
    print(f"Saved {header_path}")

    # Generate verification preview PNG
    fig = plt.figure(figsize=(15, 10), facecolor="#111318")
    colors = plt.cm.turbo(np.linspace(0, 1, active_count))
    xs, ys, zs = coords_tree[:, 0], coords_tree[:, 1], coords_tree[:, 2]

    def style_ax(ax, title, xlabel, ylabel):
        ax.set_facecolor("#181b22")
        ax.set_title(title, color="white", fontsize=12, pad=8)
        ax.set_xlabel(xlabel, color="#aaa")
        ax.set_ylabel(ylabel, color="#aaa")
        ax.tick_params(colors="#aaa")
        for spine in ax.spines.values():
            spine.set_color("#333")
        ax.grid(True, color="#262a34", linewidth=0.6)
        ax.set_aspect("equal")

    # 1. Front view (X vs Z)
    ax1 = fig.add_subplot(2, 2, 1)
    ax1.plot(xs, zs, color="#ffffff", alpha=0.18, linewidth=0.7)
    ax1.scatter(xs, zs, c=colors, s=14, edgecolors="none")
    style_ax(ax1, "Front View (X vs Z)", "X (left / right)", "Z (height)")

    # 2. Side view (Y vs Z)
    ax2 = fig.add_subplot(2, 2, 2)
    ax2.plot(ys, zs, color="#ffffff", alpha=0.18, linewidth=0.7)
    ax2.scatter(ys, zs, c=colors, s=14, edgecolors="none")
    style_ax(ax2, "Side View (Y vs Z)", "Y (front / back)", "Z (height)")

    # 3. Top-down view (X vs Y) + Camera positions
    ax3 = fig.add_subplot(2, 2, 3)
    ax3.plot(xs, ys, color="#ffffff", alpha=0.18, linewidth=0.7)
    ax3.scatter(xs, ys, c=colors, s=14, edgecolors="none")
    for c in range(n_cams):
        cp = cams_tree[c]
        # Scale camera radius down if far so tree stays readable
        r = np.linalg.norm(cp[:2])
        cp_plot = cp[:2] * (min(r, 1.35) / r)
        ax3.scatter([cp_plot[0]], [cp_plot[1]], c="#ff4d6d", s=90, marker="^", zorder=5)
        ax3.text(cp_plot[0] * 1.08, cp_plot[1] * 1.08, f"Cam {c}", color="#ff8fa3", fontsize=9, ha="center")
    style_ax(ax3, "Top-Down View (X vs Y) + Camera Angles", "X", "Y")

    # 4. 3D Isometric view
    ax4 = fig.add_subplot(2, 2, 4, projection="3d", facecolor="#181b22")
    ax4.plot(xs, ys, zs, color="#ffffff", alpha=0.18, linewidth=0.6)
    ax4.scatter(xs, ys, zs, c=colors, s=12, depthshade=True)
    ax4.set_title(f"3D Reconstruction ({n_tri} tri / {n_ray} ray / {n_int} interp | med err {np.median(err_final):.2f}px)",
                  color="white", fontsize=11)
    ax4.set_xlabel("X", color="#aaa")
    ax4.set_ylabel("Y", color="#aaa")
    ax4.set_zlabel("Z", color="#aaa")
    ax4.tick_params(colors="#aaa")
    ax4.xaxis.pane.fill = False
    ax4.yaxis.pane.fill = False
    ax4.zaxis.pane.fill = False
    ax4.set_box_aspect([np.ptp(xs), np.ptp(ys), np.ptp(zs)])

    plt.tight_layout()
    png_path = out_dir / "tree_3d_preview.png"
    plt.savefig(png_path, dpi=150, facecolor=fig.get_facecolor())
    plt.close(fig)
    print(f"Saved {png_path}")


if __name__ == "__main__":
    main()
