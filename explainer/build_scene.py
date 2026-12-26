#!/usr/bin/env python3
"""
TreeMap 3D — "How It Works" Studio Explainer Generator (Blender 5.3+)

Builds a dark-studio 3D animation explaining how TreeMap 3D turns a 1D string
of 450 LEDs into a calibrated 3D volumetric display using multi-view phone video.

Usage:
  blender --background --python explainer/build_scene.py -- --keyframes
  blender --background --python explainer/build_scene.py -- --render-all
  blender --background --python explainer/build_scene.py -- --save-only
"""

from __future__ import annotations

import json
import math
import os
import random
import sys
import time
from pathlib import Path

import bpy
import bmesh
from mathutils import Euler, Matrix, Vector

# ---------------------------------------------------------------------------
# Paths & Constants
# ---------------------------------------------------------------------------
SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent
COORDS_PATH = REPO_ROOT / "mapper" / "out" / "led_coords_3d.json"
BLEND_OUT = SCRIPT_DIR / "treemap_explainer.blend"
PREVIEW_DIR = Path("/tmp/treemap_explainer_previews")
FRAMES_DIR = Path("/tmp/treemap_explainer_frames")

FPS = 30
TOTAL_FRAMES = 2100  # 70.0 seconds @ 30 fps (single continuous capture->detect sweep + leisurely callouts)

# Act boundaries (1-indexed inclusive frames)
ACT0_END = 180    #  0.0 -  6.0s: Title & unmapped twinkling tree (6.0s)
ACT1_END = 570    #  6.0 - 19.0s: Optical sync: Green -> Chase -> Blue (13.0s)
ACT2_END = 870    # 19.0 - 29.0s: 4 cameras rise & start the single capture sweep (10.0s)
ACT3_END = 1140   # 29.0 - 38.0s: Smooth zoom onto Cam 1 as the same sweep finishes (9.0s)
ACT4_END = 1680   # 38.0 - 56.0s: Hero rays (9s) + 3D point cloud solve (9s)
ACT5_END = 2100   # 56.0 - 70.0s: Volumetric 3D light shows & finale (14.0s)

# Keyframe preview list covering every visual beat
KEYFRAME_STILLS = [
    (60,   "01_act0_unmapped"),
    (225,  "02_act1_green_sync"),
    (380,  "03_act1_chase"),
    (515,  "04_act1_blue_sync"),
    (780,  "05_act2_four_cameras"),
    (1020, "06_act3_cam1_2d_plane"),
    (1270, "07_act4_hero_triangulation"),
    (1610, "08_act4_point_cloud"),
    (1750, "09_act5_rainbow_wave"),
    (1885, "10_act5_candy_cane"),
    (2030, "11_act5_aurora_finale"),
]

# ---------------------------------------------------------------------------
# Easing helpers
# ---------------------------------------------------------------------------
def clamp01(x: float) -> float:
    return 0.0 if x < 0.0 else (1.0 if x > 1.0 else x)

def smoothstep(t: float) -> float:
    t = clamp01(t)
    return t * t * (3.0 - 2.0 * t)

def smootherstep(t: float) -> float:
    t = clamp01(t)
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0)

def ease_out_cubic(t: float) -> float:
    t = clamp01(t)
    return 1.0 - (1.0 - t) ** 3

def ease_in_out_cubic(t: float) -> float:
    t = clamp01(t)
    return 4.0 * t * t * t if t < 0.5 else 1.0 - ((-2.0 * t + 2.0) ** 3) / 2.0

def lerp(a: float, b: float, t: float) -> float:
    return a + (b - a) * t

def vlerp(a: Vector, b: Vector, t: float) -> Vector:
    return a.lerp(b, t)

def hsv_to_rgb(h: float, s: float, v: float) -> tuple[float, float, float]:
    h = h % 1.0
    i = int(h * 6.0)
    f = h * 6.0 - i
    p = v * (1.0 - s)
    q = v * (1.0 - f * s)
    t = v * (1.0 - (1.0 - f) * s)
    i %= 6
    if i == 0:
        return (v, t, p)
    if i == 1:
        return (q, v, p)
    if i == 2:
        return (p, v, t)
    if i == 3:
        return (p, q, v)
    if i == 4:
        return (t, p, v)
    return (v, p, q)

# ---------------------------------------------------------------------------
# Procedural Organic Tree Profile + Wrapped 450-LED Spiral Strand
# ---------------------------------------------------------------------------
TREE_Z_BASE = 0.36
TREE_Z_TOP = 2.26


def tree_envelope_radius(u: float, az: float = 0.0) -> float:
    """Shared organic Fraser-fir radial envelope at normalized height u in [0, 1]."""
    u = clamp01(u)
    base_r = 0.78 * ((1.0 - u) ** 0.84) + 0.04 * (1.0 - u)
    # Subtle natural whorl fullness + gentle organic irregularity
    whorl_ripple = 1.0 + 0.045 * math.sin(u * math.tau * 11.0)
    ang_lobe = (
        1.0
        + 0.045 * math.sin(az * 3.0 + u * 5.0)
        + 0.030 * math.cos(az * 5.0 - u * 8.0)
    )
    return max(0.035, base_r * whorl_ripple * ang_lobe)


def load_tree_data(num_leds: int = 340, seed: int = 2026):
    """Generates a balanced, naturally hand-wrapped 340-LED strand snugly fitted to the tree."""
    rng = random.Random(seed)

    # Clean hand-draped spiral: 12.5 well-spaced turns with subtle, tasteful organic variation
    # (no bunched overlapping loops or wide vertical gaps).
    total_turns = 12.5
    samples = 4000
    arc_u = [0.0] * samples
    arc_az = [0.0] * samples
    arc_s = [0.0] * samples

    # Subtle natural drape (small vertical swag + gentle radial variation, never crossing turns)
    z_harmonics = [(rng.uniform(2.5, 6.0), rng.uniform(0, 6.28), rng.uniform(0.004, 0.010)) for _ in range(3)]
    az_harmonics = [(rng.uniform(1.5, 4.0), rng.uniform(0, 6.28), rng.uniform(0.03, 0.07)) for _ in range(2)]

    prev_pt = None
    cum_s = 0.0
    for k in range(samples):
        frac = k / float(samples - 1)
        u_base = 0.025 + 0.95 * (1.0 - (1.0 - frac) ** 1.15)
        u_wander = sum(amp * math.sin(frac * math.tau * freq + ph) for freq, ph, amp in z_harmonics)
        u_env = math.sin(frac * math.pi) ** 0.55
        u = clamp01(u_base + u_wander * u_env)

        az_base = frac * total_turns * math.tau
        az_wander = sum(amp * math.sin(frac * math.tau * freq + ph) for freq, ph, amp in az_harmonics)
        az = az_base + az_wander * u_env

        r = tree_envelope_radius(u, az) * 1.00
        z = lerp(TREE_Z_BASE, TREE_Z_TOP, u)
        pt = Vector((r * math.cos(az), r * math.sin(az), z))
        if prev_pt is not None:
            cum_s += (pt - prev_pt).length
        arc_u[k] = u
        arc_az[k] = az
        arc_s[k] = cum_s
        prev_pt = pt

    # Sample 340 LEDs with light natural spacing & gentle needle-tip variation
    leds: list[Vector] = []
    tuck_harm = [(rng.uniform(3.0, 10.0), rng.uniform(0, 6.28), rng.uniform(0.012, 0.024)) for _ in range(2)]

    raw_steps = [rng.uniform(0.92, 1.08) for _ in range(num_leds - 1)]
    tot_w = sum(raw_steps)
    s_targets = [0.0]
    acc = 0.0
    for w in raw_steps:
        acc += w
        s_targets.append((acc / tot_w) * cum_s)

    s_idx = 0
    for i, target_s in enumerate(s_targets):
        while s_idx < samples - 2 and arc_s[s_idx + 1] < target_s:
            s_idx += 1
        s0, s1 = arc_s[s_idx], arc_s[s_idx + 1]
        alpha = (target_s - s0) / max(1e-6, s1 - s0)
        u = lerp(arc_u[s_idx], arc_u[s_idx + 1], alpha)
        az = lerp(arc_az[s_idx], arc_az[s_idx + 1], alpha)
        frac = i / float(max(1, num_leds - 1))

        z_jit = rng.uniform(-0.011, 0.011) * (0.4 + 0.6 * math.sin(frac * math.pi))
        z = lerp(TREE_Z_BASE, TREE_Z_TOP, u) + z_jit
        z = max(TREE_Z_BASE + 0.03, min(TREE_Z_TOP - 0.02, z))
        u_eff = clamp01((z - TREE_Z_BASE) / (TREE_Z_TOP - TREE_Z_BASE))

        tuck = 0.99 + sum(amp * math.sin(frac * math.tau * freq + ph) for freq, ph, amp in tuck_harm)
        tuck = max(0.93, min(1.03, tuck + rng.uniform(-0.014, 0.014)))
        r = tree_envelope_radius(u_eff, az) * tuck
        az_j = az + rng.uniform(-0.02, 0.02)
        leds.append(Vector((r * math.cos(az_j), r * math.sin(az_j), z)))

    # 4 natural multi-view capture camera positions (~90° apart with varied heights & distances)
    cam_defs = [
        ("CAM 1", -90.0, 2.68, 1.22, (0.22, 0.76, 1.00)),  # Sky cyan (front)
        ("CAM 2",   6.0, 2.86, 1.38, (0.30, 0.90, 0.68)),  # Mint emerald (right)
        ("CAM 3", 124.0, 2.76, 1.14, (0.98, 0.72, 0.25)),  # Warm amber (back-left)
        ("CAM 4", -142.0, 2.72, 1.44, (0.58, 0.64, 1.00)), # Periwinkle (front-left)
    ]
    cam_specs = []
    for idx, (label, deg, rad, h, col) in enumerate(cam_defs):
        a = math.radians(deg)
        cam_specs.append({
            "index": idx,
            "label": label,
            "pos": Vector((rad * math.cos(a), rad * math.sin(a), h)),
            "target": Vector((0.0, 0.0, 1.22)),
            "color": col,
        })

    return leds, cam_specs

# ---------------------------------------------------------------------------
# Reset & Render/Compositor Setup (Blender 5.3.1 EEVEE + AgX + Bloom)
# ---------------------------------------------------------------------------
def reset_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_EEVEE"
    scene.render.resolution_x = 1920
    scene.render.resolution_y = 1080
    scene.render.resolution_percentage = 100
    scene.render.fps = FPS
    scene.frame_start = 1
    scene.frame_end = TOTAL_FRAMES
    scene.frame_current = 1
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGB"

    # EEVEE settings (ultra-crisp, noise-free 1080p master on M4 Pro)
    scene.eevee.taa_render_samples = 16
    scene.eevee.use_raytracing = False
    scene.eevee.use_shadows = True

    # Color management: AgX with clean punchy contrast
    scene.view_settings.view_transform = "AgX"
    try:
        scene.view_settings.look = "AgX - Medium High Contrast"
    except Exception:
        scene.view_settings.look = "None"
    scene.view_settings.exposure = 0.05
    scene.view_settings.gamma = 1.0

    # Dark architectural studio world
    world = bpy.data.worlds.new("StudioWorld")
    scene.world = world
    world.use_nodes = True
    wnodes = world.node_tree.nodes
    wlinks = world.node_tree.links
    wnodes.clear()
    out = wnodes.new("ShaderNodeOutputWorld")
    bg = wnodes.new("ShaderNodeBackground")
    bg.inputs["Color"].default_value = (0.008, 0.011, 0.018, 1.0)
    bg.inputs["Strength"].default_value = 0.45
    wlinks.new(bg.outputs["Background"], out.inputs["Surface"])

    # Compositor: tasteful optical Bloom via Glare node (Blender 5.3 API)
    comp_ng = bpy.data.node_groups.new("StudioComp", "CompositorNodeTree")
    scene.compositing_node_group = comp_ng
    comp_ng.interface.new_socket(
        name="Image", in_out="OUTPUT", socket_type="NodeSocketColor"
    )
    rl = comp_ng.nodes.new("CompositorNodeRLayers")
    glare = comp_ng.nodes.new("CompositorNodeGlare")
    glare.inputs["Type"].default_value = "Bloom"
    glare.inputs["Quality"].default_value = "High"
    glare.inputs["Threshold"].default_value = 1.15
    glare.inputs["Strength"].default_value = 0.42
    glare.inputs["Size"].default_value = 0.65
    comp_out = comp_ng.nodes.new("NodeGroupOutput")
    comp_ng.links.new(rl.outputs["Image"], glare.inputs["Image"])
    comp_ng.links.new(glare.outputs["Image"], comp_out.inputs["Image"])

    return scene

# ---------------------------------------------------------------------------
# Studio Floor (Dark Satin + Procedural Polar Coordinate Grid) & Lighting
# ---------------------------------------------------------------------------
def build_studio(scene):
    # Large studio disc floor
    bpy.ops.mesh.primitive_circle_add(
        vertices=96, radius=14.0, fill_type="NGON", location=(0.0, 0.0, 0.0)
    )
    floor = bpy.context.active_object
    floor.name = "StudioFloor"

    mat = bpy.data.materials.new("StudioFloorMat")
    mat.use_nodes = True
    nt = mat.node_tree
    nodes = nt.nodes
    links = nt.links
    nodes.clear()

    # Studio floor: silky matte-satin dark obsidian (no harsh rectangular softbox hotspot)
    out = nodes.new("ShaderNodeOutputMaterial")
    bsdf = nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Roughness"].default_value = 0.50
    bsdf.inputs["Metallic"].default_value = 0.05
    bsdf.inputs["Specular IOR Level"].default_value = 0.45
    bsdf.inputs["Coat Weight"].default_value = 0.05
    bsdf.inputs["Coat Roughness"].default_value = 0.42

    # Procedural subtle concentric rings + radial spokes + smooth radial fadeout
    tex_coord = nodes.new("ShaderNodeTexCoord")
    sep_xyz = nodes.new("ShaderNodeSeparateXYZ")
    links.new(tex_coord.outputs["Object"], sep_xyz.inputs["Vector"])

    # Radius r = sqrt(x^2 + y^2)
    vec_len = nodes.new("ShaderNodeVectorMath")
    vec_len.operation = "LENGTH"
    comb_xy = nodes.new("ShaderNodeCombineXYZ")
    links.new(sep_xyz.outputs["X"], comb_xy.inputs["X"])
    links.new(sep_xyz.outputs["Y"], comb_xy.inputs["Y"])
    links.new(comb_xy.outputs["Vector"], vec_len.inputs[0])

    # Concentric rings every 1.0 m
    mod_r = nodes.new("ShaderNodeMath")
    mod_r.operation = "PINGPONG"
    mod_r.inputs[1].default_value = 0.5
    links.new(vec_len.outputs["Value"], mod_r.inputs[0])

    ring_line = nodes.new("ShaderNodeMapRange")
    ring_line.inputs["From Min"].default_value = 0.0
    ring_line.inputs["From Max"].default_value = 0.012
    ring_line.inputs["To Min"].default_value = 1.0
    ring_line.inputs["To Max"].default_value = 0.0
    ring_line.clamp = True
    links.new(mod_r.outputs["Value"], ring_line.inputs["Value"])

    # Cartesian subtle grid (every 1.0 m)
    ping_x = nodes.new("ShaderNodeMath")
    ping_x.operation = "PINGPONG"
    ping_x.inputs[1].default_value = 0.5
    links.new(sep_xyz.outputs["X"], ping_x.inputs[0])
    gx = nodes.new("ShaderNodeMapRange")
    gx.inputs["From Min"].default_value = 0.0
    gx.inputs["From Max"].default_value = 0.010
    gx.inputs["To Min"].default_value = 0.55
    gx.inputs["To Max"].default_value = 0.0
    gx.clamp = True
    links.new(ping_x.outputs["Value"], gx.inputs["Value"])

    ping_y = nodes.new("ShaderNodeMath")
    ping_y.operation = "PINGPONG"
    ping_y.inputs[1].default_value = 0.5
    links.new(sep_xyz.outputs["Y"], ping_y.inputs[0])
    gy = nodes.new("ShaderNodeMapRange")
    gy.inputs["From Min"].default_value = 0.0
    gy.inputs["From Max"].default_value = 0.010
    gy.inputs["To Min"].default_value = 0.55
    gy.inputs["To Max"].default_value = 0.0
    gy.clamp = True
    links.new(ping_y.outputs["Value"], gy.inputs["Value"])

    grid_max1 = nodes.new("ShaderNodeMath")
    grid_max1.operation = "MAXIMUM"
    links.new(gx.outputs["Result"], grid_max1.inputs[0])
    links.new(gy.outputs["Result"], grid_max1.inputs[1])

    grid_all = nodes.new("ShaderNodeMath")
    grid_all.operation = "MAXIMUM"
    links.new(ring_line.outputs["Result"], grid_all.inputs[0])
    links.new(grid_max1.outputs["Value"], grid_all.inputs[1])

    # Fade grid out past r = 4.8 m
    rad_fade = nodes.new("ShaderNodeMapRange")
    rad_fade.inputs["From Min"].default_value = 1.6
    rad_fade.inputs["From Max"].default_value = 5.4
    rad_fade.inputs["To Min"].default_value = 1.0
    rad_fade.inputs["To Max"].default_value = 0.0
    rad_fade.clamp = True
    links.new(vec_len.outputs["Value"], rad_fade.inputs["Value"])

    grid_masked = nodes.new("ShaderNodeMath")
    grid_masked.operation = "MULTIPLY"
    links.new(grid_all.outputs["Value"], grid_masked.inputs[0])
    links.new(rad_fade.outputs["Result"], grid_masked.inputs[1])

    # Base dark slate color
    bsdf.inputs["Base Color"].default_value = (0.014, 0.018, 0.026, 1.0)
    # Subtle emissive grid lines
    bsdf.inputs["Emission Color"].default_value = (0.14, 0.34, 0.55, 1.0)
    emit_scale = nodes.new("ShaderNodeMath")
    emit_scale.operation = "MULTIPLY"
    emit_scale.inputs[1].default_value = 0.32
    links.new(grid_masked.outputs["Value"], emit_scale.inputs[0])
    links.new(emit_scale.outputs["Value"], bsdf.inputs["Emission Strength"])

    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    floor.data.materials.append(mat)

    # Architectural 3-point soft studio lighting
    def add_area_light(name, loc, target, energy, color, size_x, size_y):
        ldata = bpy.data.lights.new(name=name, type="AREA")
        ldata.energy = energy
        ldata.color = color
        ldata.shape = "RECTANGLE"
        ldata.size = size_x
        ldata.size_y = size_y
        lobj = bpy.data.objects.new(name=name, object_data=ldata)
        scene.collection.objects.link(lobj)
        lobj.location = Vector(loc)
        direction = Vector(target) - Vector(loc)
        lobj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
        return lobj

    # Soft cool top-front key light (sculpts pine needles cleanly without floor hotspot)
    add_area_light(
        "KeyLight", (4.2, -5.2, 6.2), (0.0, 0.0, 1.25),
        energy=165.0, color=(0.86, 0.93, 1.0), size_x=5.0, size_y=4.0,
    )
    # Crisp cyan-slate rim light from back-left to separate tree silhouette
    add_area_light(
        "RimLight", (-4.8, 4.8, 4.4), (0.0, 0.0, 1.25),
        energy=185.0, color=(0.58, 0.80, 1.0), size_x=4.5, size_y=4.5,
    )
    # Subtle warm-neutral fill from right-front so dark spruce stays legible
    add_area_light(
        "FillLight", (5.2, 2.2, 3.2), (0.0, 0.0, 1.15),
        energy=75.0, color=(0.95, 0.94, 0.90), size_x=5.0, size_y=4.0,
    )

    # 3 dynamic internal bounce lights driven by the active LED show
    bounce_lights = []
    for name, z_pos in [("BounceLow", 0.65), ("BounceMid", 1.25), ("BounceHigh", 1.82)]:
        ldata = bpy.data.lights.new(name=name, type="POINT")
        ldata.energy = 0.0
        ldata.shadow_soft_size = 0.35
        lobj = bpy.data.objects.new(name=name, object_data=ldata)
        scene.collection.objects.link(lobj)
        lobj.location = Vector((0.0, 0.0, z_pos))
        bounce_lights.append(lobj)

    return bounce_lights

# ---------------------------------------------------------------------------
# Procedural Realistic Stylized Pine Tree + Stand (Snugly fitted inside LEDs)
# ---------------------------------------------------------------------------
def build_tree_and_stand(scene, leds: list[Vector]):
    rng = random.Random(42)

    # Use the EXACT shared organic Fraser-fir envelope so every LED sits snugly on the bough tips!
    z_min_tree = TREE_Z_BASE
    z_max_tree = TREE_Z_TOP
    def tree_radius_at_z(z: float, az: float = 0.0) -> float:
        u = clamp01((z - z_min_tree) / (z_max_tree - z_min_tree))
        # Foliage core reaches ~93% of the LED wrap radius so bulbs nestle cleanly on outer needle tips
        return tree_envelope_radius(u, az) * 0.93

    # --- 1. Sleek Cast-Metal Tree Stand ---
    bm_stand = bmesh.new()
    # Center collar
    bmesh.ops.create_cone(
        bm_stand, cap_ends=True, cap_tris=False, segments=32,
        radius1=0.14, radius2=0.10, depth=0.22,
        matrix=Matrix.Translation((0.0, 0.0, 0.11)),
    )
    # Base ring
    bmesh.ops.create_cone(
        bm_stand, cap_ends=True, cap_tris=False, segments=48,
        radius1=0.34, radius2=0.31, depth=0.035,
        matrix=Matrix.Translation((0.0, 0.0, 0.0175)),
    )
    # 4 sleek angled legs
    for k in range(4):
        ang = k * (math.pi / 2.0) + math.pi / 4.0
        rot = Matrix.Rotation(ang, 4, "Z")
        leg_m = (
            rot
            @ Matrix.Translation((0.23, 0.0, 0.07))
            @ Matrix.Rotation(math.radians(18.0), 4, "Y")
            @ Matrix.Diagonal((0.30, 0.042, 0.032, 1.0))
        )
        bmesh.ops.create_cube(bm_stand, size=1.0, matrix=leg_m)

    stand_mesh = bpy.data.meshes.new("TreeStandMesh")
    bm_stand.to_mesh(stand_mesh)
    bm_stand.free()
    stand_obj = bpy.data.objects.new("TreeStand", stand_mesh)
    scene.collection.objects.link(stand_obj)

    stand_mat = bpy.data.materials.new("TreeStandMat")
    stand_mat.use_nodes = True
    sbsdf = stand_mat.node_tree.nodes["Principled BSDF"]
    sbsdf.inputs["Base Color"].default_value = (0.04, 0.045, 0.055, 1.0)
    sbsdf.inputs["Metallic"].default_value = 0.72
    sbsdf.inputs["Roughness"].default_value = 0.34
    stand_obj.data.materials.append(stand_mat)

    # --- 2. Tapered Trunk ---
    bm_trunk = bmesh.new()
    bmesh.ops.create_cone(
        bm_trunk, cap_ends=True, cap_tris=False, segments=16,
        radius1=0.065, radius2=0.012, depth=z_max_tree - 0.08,
        matrix=Matrix.Translation((0.0, 0.0, 0.08 + (z_max_tree - 0.08) * 0.5)),
    )
    trunk_mesh = bpy.data.meshes.new("TreeTrunkMesh")
    bm_trunk.to_mesh(trunk_mesh)
    bm_trunk.free()
    trunk_obj = bpy.data.objects.new("TreeTrunk", trunk_mesh)
    scene.collection.objects.link(trunk_obj)

    trunk_mat = bpy.data.materials.new("TreeTrunkMat")
    trunk_mat.use_nodes = True
    trunk_mat.surface_render_method = "DITHERED"
    tnt = trunk_mat.node_tree
    tbsdf = tnt.nodes["Principled BSDF"]
    tbsdf.inputs["Base Color"].default_value = (0.055, 0.036, 0.024, 1.0)
    tbsdf.inputs["Roughness"].default_value = 0.88
    trunk_alpha_node = tnt.nodes.new("ShaderNodeValue")
    trunk_alpha_node.name = "FoliageAlpha"
    trunk_alpha_node.outputs[0].default_value = 1.0
    tnt.links.new(trunk_alpha_node.outputs[0], tbsdf.inputs["Alpha"])
    trunk_obj.data.materials.append(trunk_mat)

    # --- 3. Organic Multi-Whorl Pine Foliage (Layered Branch Boughs + Needle Tufts) ---
    bm = bmesh.new()
    color_layer = bm.loops.layers.color.new("NeedleTint")

    def add_needle_tuft(origin: Vector, direction: Vector, length: float, width: float, tint_rgb):
        """Creates a crisp crossed-fin spruce needle cluster with organic fullness."""
        d = direction.normalized()
        up = Vector((0.0, 0.0, 1.0))
        if abs(d.dot(up)) > 0.92:
            up = Vector((1.0, 0.0, 0.0))
        side = d.cross(up).normalized()
        ortho = side.cross(d).normalized()

        # 3 intersecting tapered needle-frond blades around the twig axis
        for roll_deg in (0.0, 58.0, 118.0):
            r = math.radians(roll_deg)
            u_ax = side * math.cos(r) + ortho * math.sin(r)
            v_ax = -side * math.sin(r) + ortho * math.cos(r)

            p0 = origin - d * (length * 0.08)
            p_mid_l = origin + d * (length * 0.42) + u_ax * (width * 0.55) + v_ax * (width * 0.10)
            p_mid_r = origin + d * (length * 0.42) - u_ax * (width * 0.55) + v_ax * (width * 0.10)
            p_tip = origin + d * length - Vector((0.0, 0.0, length * 0.06))

            verts = [
                bm.verts.new(p0),
                bm.verts.new(p_mid_l),
                bm.verts.new(p_tip),
                bm.verts.new(p_mid_r),
            ]
            try:
                face = bm.faces.new(verts)
                for loop in face.loops:
                    loop[color_layer] = (tint_rgb[0], tint_rgb[1], tint_rgb[2], 1.0)
            except ValueError:
                pass

    num_whorls = 36
    for w in range(num_whorls):
        u = w / (num_whorls - 1)
        z_base = lerp(z_min_tree, z_max_tree - 0.05, u)
        n_branches = max(6, int(round(lerp(16, 6, u))))
        whorl_offset = w * 2.3999632  # golden angle

        for b in range(n_branches):
            az = whorl_offset + (b / n_branches) * math.tau + rng.uniform(-0.15, 0.15)
            r_max = tree_radius_at_z(z_base, az)
            branch_len = r_max * rng.uniform(0.92, 1.04)
            # Bottom branches droop gently, upper branches sweep slightly upward
            droop = lerp(-0.18, 0.28, u) + rng.uniform(-0.07, 0.07)
            radial = Vector((math.cos(az), math.sin(az), 0.0))
            b_dir = (radial + Vector((0.0, 0.0, droop))).normalized()
            b_start = Vector((0.0, 0.0, z_base + rng.uniform(-0.025, 0.025)))

            # Place 3-5 layered needle tufts along each branch
            n_tufts = max(2, int(round(lerp(5, 2, u))))
            for k in range(n_tufts):
                frac = (k + 0.35) / n_tufts
                pos = b_start + b_dir * (branch_len * frac)
                # Slight side-spray sub-twigs
                side_vec = Vector((-math.sin(az), math.cos(az), 0.0))
                for sgn in (-1.0, 0.0, 1.0):
                    if sgn != 0.0 and k == n_tufts - 1:
                        continue
                    sub_dir = (
                        b_dir
                        + side_vec * (sgn * rng.uniform(0.28, 0.52))
                        + Vector((0.0, 0.0, rng.uniform(-0.06, 0.14)))
                    ).normalized()
                    t_len = lerp(0.18, 0.09, u) * rng.uniform(0.84, 1.15) * (1.0 - 0.22 * frac)
                    t_wid = t_len * rng.uniform(0.46, 0.64)
                    # Rich natural dark-emerald spruce variation
                    bright = lerp(0.62, 1.15, frac) * rng.uniform(0.85, 1.15)
                    tint = (0.028 * bright, 0.105 * bright, 0.052 * bright)
                    add_needle_tuft(pos, sub_dir, t_len, t_wid, tint)

    # Crown spire tuft at the very top
    for k in range(6):
        az = k * (math.tau / 6.0)
        d = Vector((0.22 * math.cos(az), 0.22 * math.sin(az), 0.96)).normalized()
        add_needle_tuft(
            Vector((0.0, 0.0, z_max_tree - 0.12)), d, 0.18, 0.09, (0.020, 0.082, 0.042)
        )

    foliage_mesh = bpy.data.meshes.new("TreeFoliageMesh")
    bm.to_mesh(foliage_mesh)
    bm.free()
    foliage_obj = bpy.data.objects.new("TreeFoliage", foliage_mesh)
    scene.collection.objects.link(foliage_obj)

    # Foliage material with smooth DITHERED dissolve + subtle sheen to catch LED glow
    fmat = bpy.data.materials.new("TreeFoliageMat")
    fmat.use_nodes = True
    fmat.surface_render_method = "DITHERED"
    fnt = fmat.node_tree
    fnodes = fnt.nodes
    flinks = fnt.links
    fbsdf = fnodes["Principled BSDF"]
    fbsdf.inputs["Roughness"].default_value = 0.62
    fbsdf.inputs["Specular IOR Level"].default_value = 0.42
    fbsdf.inputs["Subsurface Weight"].default_value = 0.08

    vcol = fnodes.new("ShaderNodeVertexColor")
    vcol.layer_name = "NeedleTint"
    flinks.new(vcol.outputs["Color"], fbsdf.inputs["Base Color"])

    foliage_alpha_node = fnodes.new("ShaderNodeValue")
    foliage_alpha_node.name = "FoliageAlpha"
    foliage_alpha_node.outputs[0].default_value = 1.0
    flinks.new(foliage_alpha_node.outputs[0], fbsdf.inputs["Alpha"])
    foliage_obj.data.materials.append(fmat)

    return foliage_obj, trunk_obj, foliage_alpha_node, trunk_alpha_node

# ---------------------------------------------------------------------------
# 450 LEDs (Geometry Nodes Instancer) + Connecting Strand Wire
# ---------------------------------------------------------------------------
def build_leds_and_strand(scene, leds: list[Vector]):
    n = len(leds)

    # --- 1. Connecting strand wire along LED 0..449 ---
    curve_data = bpy.data.curves.new("LEDStrandCurve", type="CURVE")
    curve_data.dimensions = "3D"
    curve_data.bevel_depth = 0.0026
    curve_data.bevel_resolution = 2
    spline = curve_data.splines.new("POLY")
    spline.points.add(n - 1)
    for i, p in enumerate(leds):
        spline.points[i].co = (p.x, p.y, p.z, 1.0)
    strand_obj = bpy.data.objects.new("LEDStrand", curve_data)
    scene.collection.objects.link(strand_obj)

    strand_mat = bpy.data.materials.new("LEDStrandMat")
    strand_mat.use_nodes = True
    snt = strand_mat.node_tree
    sbsdf = snt.nodes["Principled BSDF"]
    sbsdf.inputs["Base Color"].default_value = (0.025, 0.032, 0.040, 1.0)
    sbsdf.inputs["Roughness"].default_value = 0.55
    sbsdf.inputs["Emission Color"].default_value = (0.18, 0.65, 1.0, 1.0)
    strand_emit_node = snt.nodes.new("ShaderNodeValue")
    strand_emit_node.name = "StrandEmit"
    strand_emit_node.outputs[0].default_value = 0.0
    snt.links.new(strand_emit_node.outputs[0], sbsdf.inputs["Emission Strength"])
    strand_obj.data.materials.append(strand_mat)

    # --- 2. Bulb prototype mesh (hidden, instanced via GeoNodes) ---
    bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=2, radius=0.0125, location=(0, 0, -10))
    bulb_proto = bpy.context.active_object
    bulb_proto.name = "LEDBulbProto"
    bulb_proto.hide_render = True
    bulb_proto.hide_viewport = True

    led_mat = bpy.data.materials.new("LEDInstMat")
    led_mat.use_nodes = True
    lnt = led_mat.node_tree
    lnodes = lnt.nodes
    llinks = lnt.links
    lbsdf = lnodes["Principled BSDF"]
    lbsdf.inputs["Base Color"].default_value = (0.12, 0.14, 0.18, 1.0)
    lbsdf.inputs["Roughness"].default_value = 0.18
    lbsdf.inputs["Coat Weight"].default_value = 0.5

    attr_col = lnodes.new("ShaderNodeAttribute")
    attr_col.attribute_type = "INSTANCER"
    attr_col.attribute_name = "led_col"

    attr_emit = lnodes.new("ShaderNodeAttribute")
    attr_emit.attribute_type = "INSTANCER"
    attr_emit.attribute_name = "led_emit"

    llinks.new(attr_col.outputs["Color"], lbsdf.inputs["Emission Color"])
    llinks.new(attr_emit.outputs["Fac"], lbsdf.inputs["Emission Strength"])
    bulb_proto.data.materials.append(led_mat)

    # --- 3. 450-point Mesh with named attributes ---
    pts_mesh = bpy.data.meshes.new("LEDPointsMesh")
    pts_mesh.from_pydata([(v.x, v.y, v.z) for v in leds], [], [])
    pts_mesh.update()
    pts_mesh.attributes.new(name="led_col", type="FLOAT_COLOR", domain="POINT")
    pts_mesh.attributes.new(name="led_emit", type="FLOAT", domain="POINT")
    pts_mesh.attributes.new(name="led_scale", type="FLOAT", domain="POINT")

    pts_obj = bpy.data.objects.new("LEDPoints", pts_mesh)
    scene.collection.objects.link(pts_obj)

    # Geometry Nodes: Instance bulb_proto on each point, scaling by led_scale
    mod = pts_obj.modifiers.new(name="LEDInstancer", type="NODES")
    gn = bpy.data.node_groups.new("LEDInstancerGN", "GeometryNodeTree")
    mod.node_group = gn
    gn.interface.new_socket("Geometry", in_out="INPUT", socket_type="NodeSocketGeometry")
    gn.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")

    n_in = gn.nodes.new("NodeGroupInput")
    n_out = gn.nodes.new("NodeGroupOutput")
    n_obj = gn.nodes.new("GeometryNodeObjectInfo")
    n_obj.inputs["Object"].default_value = bulb_proto
    n_scale = gn.nodes.new("GeometryNodeInputNamedAttribute")
    n_scale.data_type = "FLOAT"
    n_scale.inputs["Name"].default_value = "led_scale"
    n_inst = gn.nodes.new("GeometryNodeInstanceOnPoints")
    n_setmat = gn.nodes.new("GeometryNodeSetMaterial")
    n_setmat.inputs["Material"].default_value = led_mat

    gn.links.new(n_in.outputs["Geometry"], n_inst.inputs["Points"])
    gn.links.new(n_obj.outputs["Geometry"], n_inst.inputs["Instance"])
    gn.links.new(n_scale.outputs["Attribute"], n_inst.inputs["Scale"])
    gn.links.new(n_inst.outputs["Instances"], n_setmat.inputs["Geometry"])
    gn.links.new(n_setmat.outputs["Geometry"], n_out.inputs["Geometry"])

    return pts_obj, strand_emit_node

# ---------------------------------------------------------------------------
# 4 Virtual Phone Camera Rigs + Frustums + Live 2D Projected Dot Image Planes
# ---------------------------------------------------------------------------
def build_camera_rigs(scene, cam_specs: list[dict], leds: list[Vector]):
    rigs = []
    plane_dist = 0.52       # distance from lens center to floating glass sensor plane
    plane_w = 0.34          # portrait sensor plane width (m)
    plane_h = 0.54          # portrait sensor plane height (m)

    # Shared dark anodized body material
    body_mat = bpy.data.materials.new("PhoneBodyMat")
    body_mat.use_nodes = True
    bbsdf = body_mat.node_tree.nodes["Principled BSDF"]
    bbsdf.inputs["Base Color"].default_value = (0.045, 0.052, 0.068, 1.0)
    bbsdf.inputs["Metallic"].default_value = 0.85
    bbsdf.inputs["Roughness"].default_value = 0.25

    tripod_mat = bpy.data.materials.new("TripodMat")
    tripod_mat.use_nodes = True
    tbsdf = tripod_mat.node_tree.nodes["Principled BSDF"]
    tbsdf.inputs["Base Color"].default_value = (0.03, 0.034, 0.042, 1.0)
    tbsdf.inputs["Metallic"].default_value = 0.65
    tbsdf.inputs["Roughness"].default_value = 0.38

    # Shared tiny crisp 2D dot prototype for floating sensor image planes
    bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=2, radius=0.0036, location=(0, 0, -10))
    dot_proto = bpy.context.active_object
    dot_proto.name = "Dot2DProto"
    dot_proto.hide_render = True
    dot_proto.hide_viewport = True

    dot_mat = bpy.data.materials.new("Dot2DMat")
    dot_mat.use_nodes = True
    dnt = dot_mat.node_tree
    dbsdf = dnt.nodes["Principled BSDF"]
    dbsdf.inputs["Base Color"].default_value = (0.1, 0.1, 0.1, 1.0)
    ac = dnt.nodes.new("ShaderNodeAttribute")
    ac.attribute_type = "INSTANCER"
    ac.attribute_name = "dot_col"
    ae = dnt.nodes.new("ShaderNodeAttribute")
    ae.attribute_type = "INSTANCER"
    ae.attribute_name = "dot_emit"
    dnt.links.new(ac.outputs["Color"], dbsdf.inputs["Emission Color"])
    dnt.links.new(ae.outputs["Fac"], dbsdf.inputs["Emission Strength"])
    dot_proto.data.materials.append(dot_mat)

    for spec in cam_specs:
        idx = spec["index"]
        pos: Vector = spec["pos"]
        target: Vector = spec["target"]
        col = spec["color"]

        # Parent empty at camera lens center, oriented so local +Z points BACK (away from tree),
        # local -Z points TOWARD the tree (standard Blender camera convention!)
        root = bpy.data.objects.new(f"CamRig_{idx}", None)
        scene.collection.objects.link(root)
        root.location = pos.copy()
        forward = (target - pos).normalized()
        rot_quat = forward.to_track_quat("-Z", "Y")
        root.rotation_euler = rot_quat.to_euler()

        # World-space camera basis vectors for exact perspective projection
        cam_rot = rot_quat.to_matrix()
        right = cam_rot @ Vector((1.0, 0.0, 0.0))
        up = cam_rot @ Vector((0.0, 1.0, 0.0))
        fwd = cam_rot @ Vector((0.0, 0.0, -1.0))

        # --- Phone body (sleek rounded slab behind lens center) ---
        bpy.ops.mesh.primitive_cube_add(size=1.0)
        phone = bpy.context.active_object
        phone.name = f"PhoneBody_{idx}"
        phone.scale = (0.095, 0.185, 0.014)
        phone.location = (0.0, 0.0, 0.025)
        bpy.ops.object.transform_apply(scale=True)
        bev = phone.modifiers.new("Bevel", "BEVEL")
        bev.width = 0.008
        bev.segments = 3
        phone.data.materials.append(body_mat)
        phone.parent = root

        # Lens barrel + glowing ring
        bpy.ops.mesh.primitive_cylinder_add(vertices=28, radius=0.024, depth=0.018)
        lens = bpy.context.active_object
        lens.name = f"PhoneLens_{idx}"
        lens.location = (0.0, 0.0, 0.010)
        lens.data.materials.append(body_mat)
        lens.parent = root

        accent_mat = bpy.data.materials.new(f"CamAccentMat_{idx}")
        accent_mat.use_nodes = True
        ant = accent_mat.node_tree
        absdf = ant.nodes["Principled BSDF"]
        absdf.inputs["Base Color"].default_value = (col[0], col[1], col[2], 1.0)
        absdf.inputs["Emission Color"].default_value = (col[0], col[1], col[2], 1.0)
        accent_emit = ant.nodes.new("ShaderNodeValue")
        accent_emit.name = "AccentEmit"
        accent_emit.outputs[0].default_value = 3.5
        ant.links.new(accent_emit.outputs[0], absdf.inputs["Emission Strength"])

        bpy.ops.mesh.primitive_torus_add(
            major_radius=0.025, minor_radius=0.0035, major_segments=32, minor_segments=12
        )
        ring = bpy.context.active_object
        ring.name = f"PhoneRing_{idx}"
        ring.location = (0.0, 0.0, 0.002)
        ring.data.materials.append(accent_mat)
        ring.parent = root

        # Vertical tripod pole (anchored independently in XY so it extends cleanly to z=0)
        bpy.ops.mesh.primitive_cylinder_add(vertices=16, radius=0.012, depth=pos.z)
        pole = bpy.context.active_object
        pole.name = f"TripodPole_{idx}"
        pole.location = (pos.x, pos.y, pos.z * 0.5)
        pole.data.materials.append(tripod_mat)

        # Tripod base puck
        bpy.ops.mesh.primitive_cylinder_add(vertices=32, radius=0.14, depth=0.018)
        base = bpy.context.active_object
        base.name = f"TripodBase_{idx}"
        base.location = (pos.x, pos.y, 0.009)
        base.data.materials.append(tripod_mat)

        # --- Frustum wireframe + image plane frame (in camera local coords) ---
        hw, hh = plane_w * 0.5, plane_h * 0.5
        corners = [
            Vector((-hw, -hh, -plane_dist)),
            Vector((+hw, -hh, -plane_dist)),
            Vector((+hw, +hh, -plane_dist)),
            Vector((-hw, +hh, -plane_dist)),
        ]
        frust_curve = bpy.data.curves.new(f"Frustum_{idx}", type="CURVE")
        frust_curve.dimensions = "3D"
        frust_curve.bevel_depth = 0.0028
        frust_curve.bevel_resolution = 2
        # 4 rays from origin (0,0,0) to corners + 4 rectangle edges
        segs = [
            (Vector((0, 0, 0)), corners[0]),
            (Vector((0, 0, 0)), corners[1]),
            (Vector((0, 0, 0)), corners[2]),
            (Vector((0, 0, 0)), corners[3]),
            (corners[0], corners[1]),
            (corners[1], corners[2]),
            (corners[2], corners[3]),
            (corners[3], corners[0]),
        ]
        for a, b in segs:
            sp = frust_curve.splines.new("POLY")
            sp.points.add(1)
            sp.points[0].co = (a.x, a.y, a.z, 1.0)
            sp.points[1].co = (b.x, b.y, b.z, 1.0)

        frust_obj = bpy.data.objects.new(f"Frustum_{idx}", frust_curve)
        scene.collection.objects.link(frust_obj)
        frust_obj.parent = root

        frust_mat = bpy.data.materials.new(f"FrustumMat_{idx}")
        frust_mat.use_nodes = True
        frust_mat.surface_render_method = "BLENDED"
        fnt = frust_mat.node_tree
        fbsdf = fnt.nodes["Principled BSDF"]
        fbsdf.inputs["Base Color"].default_value = (col[0], col[1], col[2], 1.0)
        fbsdf.inputs["Emission Color"].default_value = (col[0], col[1], col[2], 1.0)
        frust_emit = fnt.nodes.new("ShaderNodeValue")
        frust_emit.outputs[0].default_value = 2.6
        frust_alpha = fnt.nodes.new("ShaderNodeValue")
        frust_alpha.outputs[0].default_value = 0.0
        fnt.links.new(frust_emit.outputs[0], fbsdf.inputs["Emission Strength"])
        fnt.links.new(frust_alpha.outputs[0], fbsdf.inputs["Alpha"])
        frust_obj.data.materials.append(frust_mat)

        # Translucent tinted glass image plane
        bm_glass = bmesh.new()
        gverts = [bm_glass.verts.new(c) for c in corners]
        bm_glass.faces.new(gverts)
        glass_mesh = bpy.data.meshes.new(f"ImagePlane_{idx}")
        bm_glass.to_mesh(glass_mesh)
        bm_glass.free()
        glass_obj = bpy.data.objects.new(f"ImagePlane_{idx}", glass_mesh)
        scene.collection.objects.link(glass_obj)
        glass_obj.parent = root

        glass_mat = bpy.data.materials.new(f"ImagePlaneMat_{idx}")
        glass_mat.use_nodes = True
        glass_mat.surface_render_method = "BLENDED"
        gnt = glass_mat.node_tree
        gbsdf = gnt.nodes["Principled BSDF"]
        gbsdf.inputs["Base Color"].default_value = (0.04, 0.10, 0.16, 1.0)
        gbsdf.inputs["Roughness"].default_value = 0.08
        gbsdf.inputs["Emission Color"].default_value = (col[0] * 0.25, col[1] * 0.25, col[2] * 0.25, 1.0)
        gbsdf.inputs["Emission Strength"].default_value = 0.18
        glass_alpha = gnt.nodes.new("ShaderNodeValue")
        glass_alpha.outputs[0].default_value = 0.0
        gnt.links.new(glass_alpha.outputs[0], gbsdf.inputs["Alpha"])
        glass_obj.data.materials.append(glass_mat)

        # --- Exact perspective projection of all 450 LEDs onto this camera's image plane! ---
        proj_local: list[Vector] = []
        proj_in_frame: list[bool] = []
        for led_w in leds:
            rel = led_w - pos
            depth = rel.dot(fwd)
            if depth > 0.2:
                u = (rel.dot(right) / depth) * plane_dist
                v = (rel.dot(up) / depth) * plane_dist
                in_box = (abs(u) <= hw * 0.94) and (abs(v) <= hh * 0.94)
                u_c = max(-hw * 0.94, min(hw * 0.94, u))
                v_c = max(-hh * 0.94, min(hh * 0.94, v))
                proj_local.append(Vector((u_c, v_c, -plane_dist + 0.002)))
                proj_in_frame.append(in_box)
            else:
                proj_local.append(Vector((0.0, 0.0, -plane_dist)))
                proj_in_frame.append(False)

        dots_mesh = bpy.data.meshes.new(f"Dots2DMesh_{idx}")
        dots_mesh.from_pydata([(p.x, p.y, p.z) for p in proj_local], [], [])
        dots_mesh.update()
        dots_mesh.attributes.new(name="dot_col", type="FLOAT_COLOR", domain="POINT")
        dots_mesh.attributes.new(name="dot_emit", type="FLOAT", domain="POINT")
        dots_mesh.attributes.new(name="dot_scale", type="FLOAT", domain="POINT")

        dots_obj = bpy.data.objects.new(f"Dots2D_{idx}", dots_mesh)
        scene.collection.objects.link(dots_obj)
        dots_obj.parent = root

        dmod = dots_obj.modifiers.new(name="Dots2DInst", type="NODES")
        dgn = bpy.data.node_groups.new(f"Dots2DGN_{idx}", "GeometryNodeTree")
        dmod.node_group = dgn
        dgn.interface.new_socket("Geometry", in_out="INPUT", socket_type="NodeSocketGeometry")
        dgn.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")
        di = dgn.nodes.new("NodeGroupInput")
        do = dgn.nodes.new("NodeGroupOutput")
        dobj = dgn.nodes.new("GeometryNodeObjectInfo")
        dobj.inputs["Object"].default_value = dot_proto
        dsc = dgn.nodes.new("GeometryNodeInputNamedAttribute")
        dsc.data_type = "FLOAT"
        dsc.inputs["Name"].default_value = "dot_scale"
        dinst = dgn.nodes.new("GeometryNodeInstanceOnPoints")
        dsm = dgn.nodes.new("GeometryNodeSetMaterial")
        dsm.inputs["Material"].default_value = dot_mat
        dgn.links.new(di.outputs["Geometry"], dinst.inputs["Points"])
        dgn.links.new(dobj.outputs["Geometry"], dinst.inputs["Instance"])
        dgn.links.new(dsc.outputs["Attribute"], dinst.inputs["Scale"])
        dgn.links.new(dinst.outputs["Instances"], dsm.inputs["Geometry"])
        dgn.links.new(dsm.outputs["Geometry"], do.inputs["Geometry"])

        # For Cam 0, also add a thin 2D polyline trail on its image plane (grows strictly to active LED via exact 2D arc-length!)
        trail_obj = None
        trail_alpha = None
        trail_cum_frac = None
        if idx == 0:
            tcurve = bpy.data.curves.new("Cam0Trail2D", type="CURVE")
            tcurve.dimensions = "3D"
            tcurve.bevel_depth = 0.00075
            tcurve.bevel_resolution = 1
            tcurve.bevel_factor_mapping_end = "SPLINE"
            tcurve.bevel_factor_end = 0.0
            tsp = tcurve.splines.new("POLY")
            tsp.points.add(len(proj_local) - 1)
            cum_lens = [0.0]
            for k, p in enumerate(proj_local):
                tsp.points[k].co = (p.x, p.y, p.z - 0.001, 1.0)
                if k > 0:
                    cum_lens.append(cum_lens[-1] + (p - proj_local[k - 1]).length)
            tot_2d = max(1e-6, cum_lens[-1])
            trail_cum_frac = [c / tot_2d for c in cum_lens]
            trail_obj = bpy.data.objects.new("Cam0Trail2D", tcurve)
            scene.collection.objects.link(trail_obj)
            trail_obj.parent = root

            tmat = bpy.data.materials.new("Cam0TrailMat")
            tmat.use_nodes = True
            tmat.surface_render_method = "BLENDED"
            tnt2 = tmat.node_tree
            tbs2 = tnt2.nodes["Principled BSDF"]
            tbs2.inputs["Base Color"].default_value = (0.35, 0.85, 1.0, 1.0)
            tbs2.inputs["Emission Color"].default_value = (0.35, 0.85, 1.0, 1.0)
            tbs2.inputs["Emission Strength"].default_value = 2.2
            trail_alpha = tnt2.nodes.new("ShaderNodeValue")
            trail_alpha.outputs[0].default_value = 0.0
            tnt2.links.new(trail_alpha.outputs[0], tbs2.inputs["Alpha"])
            trail_obj.data.materials.append(tmat)

        children = [phone, lens, ring, frust_obj, glass_obj, dots_obj]
        if trail_obj is not None:
            children.append(trail_obj)

        rigs.append({
            "index": idx,
            "root": root,
            "children": children,
            "pole": pole,
            "base": base,
            "base_pos": pos.copy(),
            "target": target.copy(),
            "color": col,
            "frust_alpha": frust_alpha,
            "glass_alpha": glass_alpha,
            "accent_emit": accent_emit,
            "dots_obj": dots_obj,
            "proj_in_frame": proj_in_frame,
            "trail_obj": trail_obj,
            "trail_alpha": trail_alpha,
            "trail_cum_frac": trail_cum_frac,
            "fwd": fwd,
            "right": right,
            "up": up,
        })

    return rigs

# ---------------------------------------------------------------------------
# Multi-View Triangulation Rays & Lock-On Target Reticles
# ---------------------------------------------------------------------------
def build_rays_and_reticles(scene, num_rays: int = 24):
    rays = []
    # Unit cylinder along +Z from z=0 to z=1 so scaling Z = length places it cleanly from A to B
    for i in range(num_rays):
        bm = bmesh.new()
        bmesh.ops.create_cone(
            bm, cap_ends=False, cap_tris=False, segments=10,
            radius1=0.0045, radius2=0.0032, depth=1.0,
            matrix=Matrix.Translation((0.0, 0.0, 0.5)),
        )
        mesh = bpy.data.meshes.new(f"RayMesh_{i}")
        bm.to_mesh(mesh)
        bm.free()
        obj = bpy.data.objects.new(f"TriRay_{i}", mesh)
        scene.collection.objects.link(obj)

        mat = bpy.data.materials.new(f"RayMat_{i}")
        mat.use_nodes = True
        mat.surface_render_method = "BLENDED"
        nt = mat.node_tree
        bsdf = nt.nodes["Principled BSDF"]
        bsdf.inputs["Base Color"].default_value = (0.25, 0.85, 1.0, 1.0)
        col_node = nt.nodes.new("ShaderNodeRGB")
        col_node.outputs[0].default_value = (0.25, 0.85, 1.0, 1.0)
        emit_node = nt.nodes.new("ShaderNodeValue")
        emit_node.outputs[0].default_value = 6.0
        alpha_node = nt.nodes.new("ShaderNodeValue")
        alpha_node.outputs[0].default_value = 0.0
        nt.links.new(col_node.outputs[0], bsdf.inputs["Emission Color"])
        nt.links.new(emit_node.outputs[0], bsdf.inputs["Emission Strength"])
        nt.links.new(alpha_node.outputs[0], bsdf.inputs["Alpha"])
        obj.data.materials.append(mat)
        obj.hide_render = True
        obj.hide_viewport = True
        rays.append({
            "obj": obj,
            "col": col_node,
            "emit": emit_node,
            "alpha": alpha_node,
        })

    # 3 nested-feel glowing target lock-on rings at the triangulated intersection point
    reticles = []
    for i in range(3):
        bpy.ops.mesh.primitive_torus_add(
            major_radius=0.075, minor_radius=0.0055, major_segments=40, minor_segments=12
        )
        ring = bpy.context.active_object
        ring.name = f"LockReticle_{i}"
        mat = bpy.data.materials.new(f"ReticleMat_{i}")
        mat.use_nodes = True
        mat.surface_render_method = "BLENDED"
        nt = mat.node_tree
        bsdf = nt.nodes["Principled BSDF"]
        bsdf.inputs["Base Color"].default_value = (1.0, 0.84, 0.30, 1.0)
        bsdf.inputs["Emission Color"].default_value = (1.0, 0.84, 0.30, 1.0)
        bsdf.inputs["Emission Strength"].default_value = 8.5
        a_node = nt.nodes.new("ShaderNodeValue")
        a_node.outputs[0].default_value = 0.0
        nt.links.new(a_node.outputs[0], bsdf.inputs["Alpha"])
        ring.data.materials.append(mat)
        ring.hide_render = True
        ring.hide_viewport = True
        reticles.append({"obj": ring, "alpha": a_node})

    return rays, reticles

def place_ray(ray_dict, p_start: Vector, p_end: Vector, color, alpha: float, emit: float = 6.5, width_scale: float = 1.0):
    obj = ray_dict["obj"]
    if alpha <= 0.01:
        obj.hide_render = True
        obj.hide_viewport = True
        return
    vec = p_end - p_start
    length = vec.length
    if length < 1e-4:
        obj.hide_render = True
        obj.hide_viewport = True
        return
    obj.hide_render = False
    obj.hide_viewport = False
    obj.location = p_start
    obj.rotation_euler = vec.to_track_quat("Z", "Y").to_euler()
    obj.scale = (width_scale, width_scale, length)
    ray_dict["col"].outputs[0].default_value = (color[0], color[1], color[2], 1.0)
    ray_dict["emit"].outputs[0].default_value = emit
    ray_dict["alpha"].outputs[0].default_value = alpha

# ---------------------------------------------------------------------------
# Hero Studio Camera Rig & Smooth Choreographed Flight Path
# ---------------------------------------------------------------------------
def build_hero_camera(scene):
    cam_data = bpy.data.cameras.new("HeroCamera")
    cam_data.lens = 36.0
    cam_data.clip_start = 0.05
    cam_data.clip_end = 100.0
    cam_data.dof.use_dof = False
    cam_obj = bpy.data.objects.new("HeroCamera", cam_data)
    scene.collection.objects.link(cam_obj)
    scene.camera = cam_obj
    return cam_obj

def compute_hero_camera(frame: int, rigs: list[dict]) -> tuple[Vector, Vector, float]:
    """Returns (camera_pos, look_target, focal_length_mm) with silky C2 continuity."""
    def cyl(r: float, deg: float, z: float) -> Vector:
        rad = math.radians(deg)
        return Vector((r * math.cos(rad), r * math.sin(rad), z))

    # Key camera waypoints (frame, pos, target, lens_mm)
    # Rig 0 sits near azimuth -90° (x~0, y~-2.65)
    c0_pos = rigs[0]["base_pos"]
    c0_fwd = rigs[0]["fwd"]
    c0_right = rigs[0]["right"]
    c0_up = rigs[0]["up"]

    # Oblique ¾ vantage just beside Cam 0 so the sleek phone sits cleanly to the right,
    # its ENTIRE floating 2D glass image plane sits unobstructed in center-right,
    # and the flashing 3D tree sits cleanly behind it in center-left!
    ots_pos_start = c0_pos - c0_fwd * 0.36 + c0_right * 0.88 + c0_up * 0.22
    ots_pos_end = c0_pos - c0_fwd * 0.24 + c0_right * 0.72 + c0_up * 0.15
    ots_tgt = c0_pos + c0_fwd * 0.92 - c0_right * 0.04 + Vector((0.0, 0.0, -0.02))

    waypoints = [
        # Act 0 (1..180): Dramatic low push-in & gentle arc
        (1,    cyl(5.20, -118.0, 1.05), Vector((0.0, 0.0, 1.15)), 38.0),
        (180,  cyl(4.78,  -98.0, 1.28), Vector((0.0, 0.0, 1.15)), 36.0),
        # Act 1 (181..570): Steady calm ¾ hero framing for Green -> Chase -> Blue sync
        (375,  cyl(4.80,  -85.0, 1.32), Vector((0.0, 0.0, 1.15)), 35.0),
        (570,  cyl(4.92,  -72.0, 1.38), Vector((0.0, 0.0, 1.15)), 35.0),
        # Act 2 (571..870): Elevated overview showing all 4 cameras rising & starting the sweep
        (680,  cyl(6.35,  -58.0, 2.52), Vector((0.0, 0.0, 1.12)), 30.0),
        (825,  cyl(6.00,  -76.0, 2.30), Vector((0.0, 0.0, 1.14)), 31.0),
        # Act 3 (871..1140): Smooth single zoom-in beside Cam 1 as the same sweep climbs to the crown!
        (900,  ots_pos_start,           ots_tgt,                  32.0),
        (1125, ots_pos_end,             ots_tgt,                  33.0),
        # Act 4 (1141..1680): Unhurried cinematic mid-height orbit for hero rays & 3D point cloud
        (1200, cyl(5.55,  -42.0, 1.95), Vector((0.0, 0.0, 1.16)), 32.0),
        (1410, cyl(5.30,    8.0, 1.86), Vector((0.0, 0.0, 1.16)), 33.0),
        (1665, cyl(4.95,   78.0, 1.72), Vector((0.0, 0.0, 1.16)), 34.0),
        # Act 5 (1681..2100): Graceful close hero orbit showcasing true 3D shows & closing end card
        (1815, cyl(4.85,  132.0, 1.48), Vector((0.0, 0.0, 1.16)), 35.0),
        (1950, cyl(4.70,  188.0, 1.36), Vector((0.0, 0.0, 1.16)), 36.0),
        (2100, cyl(5.15,  232.0, 1.44), Vector((0.0, 0.0, 1.15)), 35.0),
    ]

    if frame <= waypoints[0][0]:
        return waypoints[0][1], waypoints[0][2], waypoints[0][3]
    if frame >= waypoints[-1][0]:
        return waypoints[-1][1], waypoints[-1][2], waypoints[-1][3]

    # Catmull-Rom spline in frame-time for butter-smooth motion with zero velocity kinks
    for i in range(len(waypoints) - 1):
        f1 = waypoints[i][0]
        f2 = waypoints[i + 1][0]
        if f1 <= frame <= f2:
            t_lin = (frame - f1) / float(f2 - f1)
            # Blend slight smoothstep inside each segment for gentle ease into beats
            t = lerp(t_lin, smootherstep(t_lin), 0.35)
            p0 = waypoints[max(0, i - 1)][1]
            p1 = waypoints[i][1]
            p2 = waypoints[i + 1][1]
            p3 = waypoints[min(len(waypoints) - 1, i + 2)][1]

            t0 = waypoints[max(0, i - 1)][2]
            t1 = waypoints[i][2]
            t2 = waypoints[i + 1][2]
            t3 = waypoints[min(len(waypoints) - 1, i + 2)][2]

            def catmull(a: Vector, b: Vector, c: Vector, d: Vector, u: float) -> Vector:
                u2 = u * u
                u3 = u2 * u
                return 0.5 * (
                    (2.0 * b)
                    + (-a + c) * u
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * u2
                    + (-a + 3.0 * b - 3.0 * c + d) * u3
                )

            pos = catmull(p0, p1, p2, p3, t)
            tgt = catmull(t0, t1, t2, t3, t)
            lens = lerp(waypoints[i][3], waypoints[i + 1][3], smootherstep(t_lin))
            return pos, tgt, lens

    return waypoints[-1][1], waypoints[-1][2], waypoints[-1][3]

# ---------------------------------------------------------------------------
# Per-Frame Animation Evaluator (Drives LEDs, 2D Planes, Rays, Cameras, Tree)
# ---------------------------------------------------------------------------
class ExplainerAnimator:
    def __init__(self, scene, leds, pts_obj, strand_emit, foliage_obj, trunk_obj,
                 foliage_alpha, trunk_alpha, bounce_lights, rigs, rays, reticles, hero_cam):
        self.scene = scene
        self.leds = leds
        self.n = len(leds)
        self.pts_obj = pts_obj
        self.strand_emit = strand_emit
        self.foliage_obj = foliage_obj
        self.trunk_obj = trunk_obj
        self.foliage_alpha = foliage_alpha
        self.trunk_alpha = trunk_alpha
        self.bounce_lights = bounce_lights
        self.rigs = rigs
        self.rays = rays
        self.reticles = reticles
        self.hero_cam = hero_cam

        # Precompute LED spatial helpers
        self.zs = [v.z for v in leds]
        self.z_min = min(self.zs)
        self.z_max = max(self.zs)
        self.angles = [math.atan2(v.y, v.x) for v in leds]
        self.radii = [math.hypot(v.x, v.y) for v in leds]

        # Pick 3 crystal-clear hero LEDs (lower, middle, upper) that sit nicely on the front/side
        self.hero_leds = [
            self._pick_hero_led(z_target=0.68),
            self._pick_hero_led(z_target=1.32),
            self._pick_hero_led(z_target=1.88),
        ]

        # Reusable flat buffers for blazing-fast foreach_set
        self._col_buf = [0.0] * (self.n * 4)
        self._emit_buf = [0.0] * self.n
        self._scale_buf = [1.0] * self.n
        self._dot_col = [0.0] * (self.n * 4)
        self._dot_emit = [0.0] * self.n
        self._dot_scale = [0.0] * self.n

    def _pick_hero_led(self, z_target: float) -> int:
        best_i = 0
        best_score = 1e9
        for i, v in enumerate(self.leds):
            # Prefer front-ish (y < 0.2) outer bulbs near z_target
            score = abs(v.z - z_target) * 3.0 + max(0.0, v.y) * 0.8 - math.hypot(v.x, v.y) * 0.4
            if score < best_score:
                best_score = score
                best_i = i
        return best_i

    def update(self, frame: int):
        t_sec = (frame - 1) / float(FPS)
        n = self.n

        # 1. Hero camera position & orientation
        c_pos, c_tgt, c_lens = compute_hero_camera(frame, self.rigs)
        self.hero_cam.location = c_pos
        self.hero_cam.rotation_euler = (c_tgt - c_pos).to_track_quat("-Z", "Y").to_euler()
        self.hero_cam.data.lens = c_lens

        # 2. Tree foliage opacity & solved strand wire glow
        if frame < 1420:
            f_alpha = 1.0
            s_emit = 0.0
        elif frame < 1515:
            # Smooth dissolve during the rapid solve sweep
            u = smootherstep((frame - 1420) / 95.0)
            f_alpha = lerp(1.0, 0.0, u)
            s_emit = lerp(0.0, 1.45, u)
        elif frame < 1680:
            f_alpha = 0.0
            s_emit = 1.45
        elif frame < 1740:
            # Smooth return of the lush pine tree for Act 5 3D light shows
            u = smootherstep((frame - 1680) / 60.0)
            f_alpha = lerp(0.0, 1.0, u)
            s_emit = lerp(1.45, 0.0, u)
        else:
            f_alpha = 1.0
            s_emit = 0.0

        hide_tree = f_alpha <= 0.015
        self.foliage_obj.hide_render = hide_tree
        self.foliage_obj.hide_viewport = hide_tree
        self.trunk_obj.hide_render = hide_tree
        self.trunk_obj.hide_viewport = hide_tree
        self.foliage_alpha.outputs[0].default_value = f_alpha
        self.trunk_alpha.outputs[0].default_value = f_alpha
        self.strand_emit.outputs[0].default_value = s_emit

        # 3. Camera rig choreography (all 4 rise cleanly at start of Act 2 before the synchronized sweep begins!)
        for rig in self.rigs:
            idx = rig["index"]
            appear_start = 576 + idx * 18
            appear_end = appear_start + 30
            if frame < appear_start:
                vis = 0.0
            elif frame < appear_end:
                vis = ease_out_cubic((frame - appear_start) / float(appear_end - appear_start))
            elif frame < 1670:
                vis = 1.0
            elif frame < 1720:
                vis = 1.0 - smootherstep((frame - 1670) / 50.0)
            else:
                vis = 0.0

            base_pos = rig["base_pos"]
            hidden = vis <= 0.005
            rig["root"].hide_render = hidden
            rig["root"].hide_viewport = hidden
            rig["pole"].hide_render = hidden
            rig["pole"].hide_viewport = hidden
            rig["base"].hide_render = hidden
            rig["base"].hide_viewport = hidden
            for ch in rig["children"]:
                ch.hide_render = hidden
                ch.hide_viewport = hidden

            if not hidden:
                z_cur = lerp(-0.18, base_pos.z, vis)
                rig["root"].location = Vector((base_pos.x, base_pos.y, z_cur))
                rig["root"].scale = (vis, vis, vis)
                rig["pole"].scale = (1.0, 1.0, max(0.01, vis))
                rig["pole"].location = (base_pos.x, base_pos.y, max(0.01, z_cur) * 0.5)
                rig["base"].scale = (vis, vis, 1.0)

                f_vis = smoothstep((frame - (appear_start + 20)) / 24.0) if frame < 1670 else vis
                glass_boost = 0.24 if (idx == 0 and 865 <= frame <= 1150) else 0.10
                rig["frust_alpha"].outputs[0].default_value = f_vis * 0.72
                rig["glass_alpha"].outputs[0].default_value = f_vis * glass_boost

                # Cam 0 2D trajectory trail fades in cleanly as we zoom onto Cam 1 for Act 3
                if rig["trail_alpha"] is not None:
                    if 850 <= frame <= 1155:
                        t_a = smoothstep((frame - 850) / 40.0) * (1.0 - smoothstep((frame - 1120) / 35.0))
                    else:
                        t_a = 0.0
                    rig["trail_alpha"].outputs[0].default_value = t_a * 0.42

        # 4. Compute all 450 LED states + active chase / solve / show state
        col_buf = self._col_buf
        emit_buf = self._emit_buf
        scale_buf = self._scale_buf

        # Reset rays & reticles by default
        for r in self.rays:
            r["obj"].hide_render = True
            r["obj"].hide_viewport = True
        for ret in self.reticles:
            ret["obj"].hide_render = True
            ret["obj"].hide_viewport = True

        # Track bounce light accumulators (low, mid, high)
        b_rgb = [[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]]
        b_cnt = [0, 0, 0]

        # Active index for 2D dot tracking on camera planes
        active_chase_idx = -1
        # Mode for 2D sensor planes:
        #   "none"   -> no dots
        #   "live"   -> single live flashing pixel (+ brief 6-LED fade persistence) in exact lockstep
        #   "trail"  -> accumulates 0..active_chase_idx in exact 1:1 lockstep with active LED
        #   "full"   -> all 0..n-1 detected dots shown, active_chase_idx highlighted in gold
        plane_2d_mode = "none"
        is_green_sync = False
        is_blue_sync = False

        # --- ACT 0 (1..180): Warm-white cozy twinkling unmapped tree ---
        if frame <= ACT0_END:
            fade_in = smoothstep((frame - 1) / 32.0)
            fade_out = 1.0 - smoothstep((frame - 154) / 26.0)
            env = fade_in * fade_out
            for i in range(n):
                twinkle = 0.55 + 0.45 * math.sin(t_sec * (1.8 + (i % 7) * 0.35) + i * 1.7)
                e = env * (2.2 + 3.8 * (twinkle ** 2))
                c = (1.0, 0.78, 0.46)
                idx4 = i * 4
                col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = c[0], c[1], c[2], 1.0
                emit_buf[i] = e
                scale_buf[i] = 0.92 + 0.16 * twinkle

        # --- ACT 1 (181..570): Green Start Flash -> Sequential Chase -> Blue Stop Flash ---
        elif frame <= ACT1_END:
            # 181..194: dark beat
            # 195..265: ALL GREEN START FLASH (2.33s generous hold!)
            # 266..284: dark blanking interval (0.63s)
            # 285..475: Sequential white chase 0 -> 449 (6.33s leisurely sweep!)
            # 476..482: short pause
            # 483..553: ALL BLUE STOP FLASH (2.33s generous hold!)
            # 554..570: clean settle
            if 195 <= frame <= 265:
                is_green_sync = True
                pulse = smoothstep((frame - 195) / 9.0) * (1.0 - smoothstep((frame - 256) / 9.0))
                for i in range(n):
                    idx4 = i * 4
                    col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = 0.08, 1.0, 0.32, 1.0
                    emit_buf[i] = 9.5 * pulse
                    scale_buf[i] = 1.0 + 0.35 * pulse
            elif 285 <= frame <= 475:
                # Strictly ONE single white LED at a time (0 -> n-1), zero trail on the tree!
                prog = (frame - 285) / float(475 - 285)
                active_chase_idx = min(n - 1, int(round(prog * (n - 1))))
                for i in range(n):
                    idx4 = i * 4
                    if i == active_chase_idx:
                        col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = 1.0, 0.99, 0.96, 1.0
                        emit_buf[i] = 24.0
                        scale_buf[i] = 2.05
                    else:
                        col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = 0.06, 0.08, 0.12, 1.0
                        emit_buf[i] = 0.05
                        scale_buf[i] = 0.72
            elif 483 <= frame <= 553:
                is_blue_sync = True
                pulse = smoothstep((frame - 483) / 9.0) * (1.0 - smoothstep((frame - 544) / 9.0))
                for i in range(n):
                    idx4 = i * 4
                    col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = 0.10, 0.42, 1.0, 1.0
                    emit_buf[i] = 10.5 * pulse
                    scale_buf[i] = 1.0 + 0.35 * pulse
            else:
                for i in range(n):
                    idx4 = i * 4
                    col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = 0.05, 0.07, 0.10, 1.0
                    emit_buf[i] = 0.04
                    scale_buf[i] = 0.75

        # --- ACT 2 + ACT 3 (571..1140): ONE Continuous Single-Pixel Sweep! ---
        # Cameras rise (576..654), then ONE uninterrupted sweep (660..1100 = 14.7s) climbs
        # from LED 0 to the crown: starts wide showing all 4 cameras capturing, then zooms
        # seamlessly onto Cam 1's floating 2D plane as the upper half finishes tracking!
        elif frame <= ACT3_END:
            if frame < 660:
                active_chase_idx = -1
                plane_2d_mode = "none"
            else:
                prog = clamp01((frame - 660) / float(1100 - 660))
                active_chase_idx = min(n - 1, int(round(prog * (n - 1))))
                plane_2d_mode = "trail"
            for i in range(n):
                idx4 = i * 4
                if i == active_chase_idx:
                    col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = 1.0, 0.99, 0.96, 1.0
                    emit_buf[i] = 25.0
                    scale_buf[i] = 2.1
                else:
                    col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = 0.06, 0.08, 0.12, 1.0
                    emit_buf[i] = 0.06
                    scale_buf[i] = 0.72

        # --- ACT 4 (1141..1680): Multi-View Ray Triangulation & 3D Point Cloud Solve ---
        elif frame <= ACT4_END:
            plane_2d_mode = "full"
            # Phase 4A (1141..1410): 3 spotlight hero LEDs triangulated slowly (90 frames = 3.0s each)
            if frame <= 1410:
                slot = min(2, (frame - 1141) // 90)
                local_f = (frame - 1141) - slot * 90
                hero_i = self.hero_leds[slot]
                hero_pos = self.leds[hero_i]
                active_chase_idx = hero_i

                ray_grow = ease_out_cubic(local_f / 28.0)
                ray_fade = 1.0 - smoothstep((local_f - 74) / 16.0)
                lock_t = clamp01((local_f - 24) / 22.0)

                for c_idx, rig in enumerate(self.rigs):
                    p_cam = rig["base_pos"]
                    p_cur = vlerp(p_cam, hero_pos, ray_grow)
                    place_ray(
                        self.rays[c_idx], p_cam, p_cur,
                        color=rig["color"],
                        alpha=0.88 * ray_fade,
                        emit=8.5,
                        width_scale=1.35,
                    )

                if lock_t > 0.0:
                    ret = self.reticles[0]
                    ret["obj"].hide_render = False
                    ret["obj"].hide_viewport = False
                    ret["obj"].location = hero_pos
                    ret["obj"].rotation_euler = (c_pos - hero_pos).to_track_quat("Z", "Y").to_euler()
                    sc = lerp(2.4, 0.85, ease_out_cubic(lock_t))
                    ret["obj"].scale = (sc, sc, sc)
                    ret["alpha"].outputs[0].default_value = (1.0 - smoothstep((local_f - 72) / 16.0)) * 0.95

                locked_set = set(self.hero_leds[:slot])
                for i in range(n):
                    idx4 = i * 4
                    if i == hero_i:
                        glow = lerp(4.0, 22.0, ray_grow)
                        col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = 1.0, 0.88, 0.35, 1.0
                        emit_buf[i] = glow
                        scale_buf[i] = lerp(1.2, 2.3, ray_grow)
                    elif i in locked_set:
                        col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = 0.25, 0.95, 0.65, 1.0
                        emit_buf[i] = 7.5
                        scale_buf[i] = 1.35
                    else:
                        col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = 0.08, 0.14, 0.22, 1.0
                        emit_buf[i] = 0.22
                        scale_buf[i] = 0.78

            # Phase 4B (1411..1680): Rapid triangulation sweep (5.3s) + 3.7s pure 3D point cloud orbit
            else:
                sweep_u = clamp01((frame - 1411) / 160.0)
                solved_up_to = int(sweep_u * (n - 1))
                active_chase_idx = solved_up_to

                if frame <= 1580:
                    ray_slot = 0
                    for g in range(3):
                        target_idx = max(0, min(n - 1, solved_up_to - g * 12))
                        target_pos = self.leds[target_idx]
                        fade_g = (1.0 - g * 0.28) * (1.0 - smoothstep((frame - 1560) / 20.0))
                        for c_idx, rig in enumerate(self.rigs):
                            if ray_slot < len(self.rays):
                                place_ray(
                                    self.rays[ray_slot], rig["base_pos"], target_pos,
                                    color=rig["color"],
                                    alpha=0.58 * fade_g,
                                    emit=6.2,
                                    width_scale=0.85,
                                )
                                ray_slot += 1

                for i in range(n):
                    idx4 = i * 4
                    zn = clamp01((self.zs[i] - self.z_min) / max(0.01, self.z_max - self.z_min))
                    if i <= solved_up_to:
                        age = solved_up_to - i
                        if age < 8 and frame <= 1585:
                            col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = 1.0, 0.92, 0.55, 1.0
                            emit_buf[i] = 14.0
                            scale_buf[i] = 1.55
                        else:
                            r_c, g_c, b_c = hsv_to_rgb(lerp(0.54, 0.13, zn), 0.72, 1.0)
                            shimmer = 1.0 + 0.15 * math.sin(t_sec * 3.8 - zn * 6.0)
                            col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = r_c, g_c, b_c, 1.0
                            emit_buf[i] = 5.2 * shimmer
                            scale_buf[i] = 1.12
                    else:
                        col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = 0.08, 0.12, 0.18, 1.0
                        emit_buf[i] = 0.25
                        scale_buf[i] = 0.75

        # --- ACT 5 (1681..2100): True Volumetric 3D Light Shows! (14.0s) ---
        else:
            # 1681..1805 (4.1s): Vertical 3D Rainbow Wave
            # 1806..1930 (4.1s): Helical 3D Candy-Cane Spiral
            # 1931..2100 (5.7s): Volumetric 3D Aurora & Finale End Card
            for i in range(n):
                idx4 = i * 4
                p = self.leds[i]
                zn = clamp01((p.z - self.z_min) / max(0.01, self.z_max - self.z_min))
                ang = self.angles[i]
                rad = self.radii[i]

                w_rainbow = 1.0 - smoothstep((frame - 1793) / 24.0)
                w_candy = smoothstep((frame - 1793) / 24.0) * (1.0 - smoothstep((frame - 1918) / 24.0))
                w_aurora = smoothstep((frame - 1918) / 24.0)

                # Show A: Vertical 3D Rainbow Z-Wave (proving true Z awareness)
                hue_r = (zn * 0.95 - t_sec * 0.42) % 1.0
                c_rain = hsv_to_rgb(hue_r, 0.92, 1.0)
                e_rain = 6.2 + 2.5 * math.sin(zn * 10.0 - t_sec * 5.0)

                # Show B: 3D Candy-Cane Helix (true cylindrical theta + z!)
                phase = ang * 2.0 + zn * 11.5 - t_sec * 3.8
                stripe = math.sin(phase)
                s_mix = smoothstep((stripe + 0.22) / 0.44)
                c_candy = (
                    lerp(1.0, 0.98, s_mix),
                    lerp(0.05, 0.96, s_mix),
                    lerp(0.06, 0.92, s_mix),
                )
                e_candy = lerp(8.5, 6.8, s_mix)

                # Show C: 3D Aurora & Radial Breathing Pulse
                wave = 0.5 + 0.5 * math.sin(p.x * 3.2 + p.z * 4.2 - t_sec * 2.6 + math.cos(p.y * 2.8 + t_sec * 1.4))
                hue_a = lerp(0.46, 0.78, wave)
                c_aur = hsv_to_rgb(hue_a, 0.85, 1.0)
                radial_pulse = 0.65 + 0.35 * math.sin(rad * 7.0 - t_sec * 3.5)
                e_aur = 6.8 * (0.75 + 0.55 * radial_pulse)

                r_c = c_rain[0] * w_rainbow + c_candy[0] * w_candy + c_aur[0] * w_aurora
                g_c = c_rain[1] * w_rainbow + c_candy[1] * w_candy + c_aur[1] * w_aurora
                b_c = c_rain[2] * w_rainbow + c_candy[2] * w_candy + c_aur[2] * w_aurora
                e_tot = e_rain * w_rainbow + e_candy * w_candy + e_aur * w_aurora

                col_buf[idx4], col_buf[idx4 + 1], col_buf[idx4 + 2], col_buf[idx4 + 3] = r_c, g_c, b_c, 1.0
                emit_buf[i] = e_tot
                scale_buf[i] = 1.18 + 0.14 * clamp01(e_tot / 10.0)

        # Accumulate internal bounce light color per vertical band
        for i in range(n):
            e = emit_buf[i]
            if e > 0.3:
                zn = clamp01((self.zs[i] - self.z_min) / max(0.01, self.z_max - self.z_min))
                band = 0 if zn < 0.34 else (1 if zn < 0.68 else 2)
                idx4 = i * 4
                b_rgb[band][0] += col_buf[idx4] * e
                b_rgb[band][1] += col_buf[idx4 + 1] * e
                b_rgb[band][2] += col_buf[idx4 + 2] * e
                b_cnt[band] += 1

        for band, lobj in enumerate(self.bounce_lights):
            tot = b_rgb[band][0] + b_rgb[band][1] + b_rgb[band][2]
            if tot > 1e-3 and b_cnt[band] > 0:
                lobj.data.color = (
                    b_rgb[band][0] / tot,
                    b_rgb[band][1] / tot,
                    b_rgb[band][2] / tot,
                )
                # Scale bounce intensity tastefully so pine needles & studio floor glow naturally
                avg_e = tot / (3.0 * n)
                lobj.data.energy = min(95.0, avg_e * 38.0)
            else:
                lobj.data.energy = 0.0

        # Push LED attributes into Geometry Nodes point cloud mesh
        mesh = self.pts_obj.data
        mesh.attributes["led_col"].data.foreach_set("color", col_buf)
        mesh.attributes["led_emit"].data.foreach_set("value", emit_buf)
        mesh.attributes["led_scale"].data.foreach_set("value", scale_buf)
        mesh.update()

        # 5. Update 2D projected dots (and Cam 0's 2D trail curve) in 100% EXACT lockstep with active_chase_idx!
        for rig in self.rigs:
            if rig["root"].hide_render:
                continue
            # Keep Cam 0's 2D polyline curve strictly cropped to exact 2D arc-length of active_chase_idx!
            if rig["trail_obj"] is not None:
                if plane_2d_mode == "trail" and active_chase_idx >= 0:
                    rig["trail_obj"].data.bevel_factor_end = rig["trail_cum_frac"][active_chase_idx]
                elif plane_2d_mode == "full":
                    rig["trail_obj"].data.bevel_factor_end = 1.0
                else:
                    rig["trail_obj"].data.bevel_factor_end = 0.0

            dmesh = rig["dots_obj"].data
            in_fr = rig["proj_in_frame"]
            rc = rig["color"]
            d_col = self._dot_col
            d_emit = self._dot_emit
            d_sc = self._dot_scale
            for i in range(n):
                idx4 = i * 4
                if not in_fr[i] or plane_2d_mode == "none":
                    d_sc[i] = 0.0
                    d_emit[i] = 0.0
                    continue
                if i == active_chase_idx:
                    # Bright active projected pixel right at the exact current LED!
                    d_col[idx4], d_col[idx4 + 1], d_col[idx4 + 2], d_col[idx4 + 3] = 1.0, 0.96, 0.55, 1.0
                    d_emit[i] = 14.0
                    d_sc[i] = 2.1
                elif (plane_2d_mode == "trail" and i < active_chase_idx) or (plane_2d_mode == "full"):
                    # Clean detected 2D trail dot (strictly behind active_chase_idx during sweep)
                    d_col[idx4], d_col[idx4 + 1], d_col[idx4 + 2], d_col[idx4 + 3] = rc[0], rc[1], rc[2], 1.0
                    d_emit[i] = 3.2 if (rig["index"] == 0 and 871 <= frame <= 1140) else 2.2
                    d_sc[i] = 0.95
                else:
                    d_sc[i] = 0.0
                    d_emit[i] = 0.0

            dmesh.attributes["dot_col"].data.foreach_set("color", d_col)
            dmesh.attributes["dot_emit"].data.foreach_set("value", d_emit)
            dmesh.attributes["dot_scale"].data.foreach_set("value", d_sc)
            dmesh.update()

# ---------------------------------------------------------------------------
# Entrypoint
# ---------------------------------------------------------------------------
def parse_args():
    argv = sys.argv
    if "--" in argv:
        argv = argv[argv.index("--") + 1:]
    else:
        argv = []
    return {
        "keyframes": "--keyframes" in argv,
        "render_all": "--render-all" in argv,
        "save_only": "--save-only" in argv,
        "no_save": "--no-save" in argv,
        "proof": "--proof" in argv,
        "tiny": "--tiny" in argv,
        "step": int(argv[argv.index("--step") + 1]) if "--step" in argv else 1,
        "start": int(argv[argv.index("--start") + 1]) if "--start" in argv else 1,
        "end": int(argv[argv.index("--end") + 1]) if "--end" in argv else TOTAL_FRAMES,
    }

def main():
    args = parse_args()
    t0 = time.time()
    leds, cam_specs = load_tree_data()
    print(f"[TreeMap Explainer] Generated procedural tree with {len(leds)} wrapped LEDs and {len(cam_specs)} cameras")

    scene = reset_scene()
    bounce_lights = build_studio(scene)
    foliage_obj, trunk_obj, foliage_alpha, trunk_alpha = build_tree_and_stand(scene, leds)
    pts_obj, strand_emit = build_leds_and_strand(scene, leds)
    rigs = build_camera_rigs(scene, cam_specs, leds)
    rays, reticles = build_rays_and_reticles(scene, num_rays=24)
    hero_cam = build_hero_camera(scene)

    animator = ExplainerAnimator(
        scene, leds, pts_obj, strand_emit, foliage_obj, trunk_obj,
        foliage_alpha, trunk_alpha, bounce_lights, rigs, rays, reticles, hero_cam,
    )

    # Register frame handler so opening treemap_explainer.blend in Blender GUI plays live too!
    def _on_frame_change(scn):
        animator.update(scn.frame_current)

    bpy.app.handlers.frame_change_pre.clear()
    bpy.app.handlers.frame_change_pre.append(_on_frame_change)
    animator.update(1)

    if args["tiny"]:
        scene.render.resolution_x = 854
        scene.render.resolution_y = 480
        scene.eevee.taa_render_samples = 2
        scene.eevee.use_raytracing = False
        scene.eevee.use_shadows = False
    elif args["proof"]:
        scene.render.resolution_x = 1280
        scene.render.resolution_y = 720
        scene.eevee.taa_render_samples = 4
        scene.eevee.use_raytracing = False
        scene.eevee.use_shadows = False

    # Save .blend file for user inspection/tweaking (skip in parallel workers)
    if not args["no_save"]:
        bpy.ops.wm.save_as_mainfile(filepath=str(BLEND_OUT))
        print(f"[TreeMap Explainer] Saved {BLEND_OUT} in {time.time() - t0:.2f}s")

    if args["save_only"]:
        return

    if args["keyframes"]:
        PREVIEW_DIR.mkdir(parents=True, exist_ok=True)
        for fnum, label in KEYFRAME_STILLS:
            scene.frame_set(fnum)
            animator.update(fnum)
            out_path = PREVIEW_DIR / f"{label}_f{fnum:04d}.png"
            scene.render.filepath = str(out_path)
            ft = time.time()
            bpy.ops.render.render(write_still=True)
            print(f"  rendered {out_path.name} in {time.time() - ft:.2f}s")
        print(f"[TreeMap Explainer] All {len(KEYFRAME_STILLS)} previews done in {time.time() - t0:.1f}s")

    if args["render_all"]:
        out_dir = Path("/tmp/treemap_explainer_proof_frames") if (args["proof"] or args["tiny"]) else FRAMES_DIR
        out_dir.mkdir(parents=True, exist_ok=True)
        f_start = max(1, args["start"])
        f_end = min(TOTAL_FRAMES, args["end"])
        step = max(1, args["step"])
        frame_list = list(range(f_start, f_end + 1, step))
        print(f"[TreeMap Explainer] Rendering {len(frame_list)} frames ({f_start}..{f_end} step {step}) to {out_dir} ...")
        rt0 = time.time()
        for seq_idx, fnum in enumerate(frame_list, start=1):
            scene.frame_set(fnum)
            animator.update(fnum)
            out_idx = (fnum - 1) // step + 1
            scene.render.filepath = str(out_dir / f"frame_{out_idx:04d}.png")
            bpy.ops.render.render(write_still=True)
            if seq_idx % 60 == 0 or seq_idx == len(frame_list):
                elapsed = time.time() - rt0
                rate = seq_idx / max(0.01, elapsed)
                rem = (len(frame_list) - seq_idx) / max(0.01, rate)
                print(f"  progress: {seq_idx}/{len(frame_list)} ({100.0 * seq_idx / len(frame_list):.1f}%) | {rate:.2f} fps | ETA {rem:.0f}s", flush=True)
        print(f"[TreeMap Explainer] Render finished in {time.time() - rt0:.1f}s")

if __name__ == "__main__":
    main()
