#!/usr/bin/env python3
"""
Vector SVG HUD overlay generator + FFmpeg compositor for TreeMap 3D explainer.

Renders crisp, large, high-legibility 1920x1080 transparent PNG callout overlays
via rsvg-convert (using macOS SF Pro / Helvetica Neue / Menlo) and composites them
with smooth alpha fades over the rendered Blender frames into the final H.264 MP4.
"""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
FRAMES_DIR = Path("/tmp/treemap_explainer_frames")
OVERLAY_DIR = Path("/tmp/treemap_explainer_overlays")
OUT_MP4 = SCRIPT_DIR / "treemap_how_it_works.mp4"

W, H = 1920, 1080
FPS = 30
DURATION_SEC = 70.0

FONT_SANS = "SF Pro Display, Helvetica Neue, Helvetica, Arial, sans-serif"
FONT_MONO = "Menlo, PT Mono, monospace"

STEPS = [
    ("01", "CALIBRATE"),
    ("02", "CAPTURE"),
    ("03", "DETECT"),
    ("04", "SOLVE 3D"),
    ("05", "PLAY 3D"),
]


def esc(s: str) -> str:
    return (
        s.replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
        .replace('"', "&quot;")
    )


def svg_wrap(body: str) -> str:
    return f"""<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}">
  <defs>
    <linearGradient id="topScrim" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#04070d" stop-opacity="0.68"/>
      <stop offset="100%" stop-color="#04070d" stop-opacity="0.0"/>
    </linearGradient>
    <linearGradient id="botScrim" x1="0" y1="1" x2="0" y2="0">
      <stop offset="0%" stop-color="#04070d" stop-opacity="0.74"/>
      <stop offset="100%" stop-color="#04070d" stop-opacity="0.0"/>
    </linearGradient>
  </defs>
  {body}
</svg>
"""


def progress_bar_svg(active_idx: int) -> str:
    """Clean, readable 5-step progress indicator anchored along the bottom margin."""
    total_w = 1040
    x0 = (W - total_w) // 2
    y_bar = H - 42
    seg_gap = 16
    seg_w = (total_w - seg_gap * 4) / 5.0
    parts = [f'<rect x="0" y="{H - 135}" width="{W}" height="135" fill="url(#botScrim)"/>']
    for i, (num, label) in enumerate(STEPS):
        sx = x0 + i * (seg_w + seg_gap)
        is_active = i == active_idx
        is_done = i < active_idx
        bar_col = "#38bdf8" if is_active else ("#334155" if not is_done else "#0ea5e9")
        bar_op = "0.96" if is_active else ("0.48" if not is_done else "0.58")
        txt_col = "#f8fafc" if is_active else ("#64748b" if not is_done else "#94a3b8")
        parts.append(
            f'<rect x="{sx:.1f}" y="{y_bar}" width="{seg_w:.1f}" height="4" rx="2" '
            f'fill="{bar_col}" fill-opacity="{bar_op}"/>'
        )
        parts.append(
            f'<text x="{sx + seg_w * 0.5:.1f}" y="{y_bar - 13}" text-anchor="middle" '
            f'font-family="{FONT_MONO}" font-size="15.5" font-weight="{"700" if is_active else "500"}" '
            f'letter-spacing="1.4" fill="{txt_col}">{num} {esc(label)}</text>'
        )
    return "\n".join(parts)


def step_header_svg(accent: str, eyebrow: str, title: str, line1: str, line2: str = "") -> str:
    """Large, effortlessly readable dark-glass step card in top-left."""
    card_x, card_y = 60, 48
    card_w = 780
    card_h = 192 if line2 else 158
    line2_svg = ""
    if line2:
        line2_svg = (
            f'<text x="{card_x + 32}" y="{card_y + 166}" '
            f'font-family="{FONT_SANS}" font-size="25" font-weight="400" '
            f'fill="#cbd5e1">{esc(line2)}</text>'
        )
    body = f"""
  <rect x="0" y="0" width="{W}" height="280" fill="url(#topScrim)"/>
  <g>
    <rect x="{card_x}" y="{card_y}" width="{card_w}" height="{card_h}" rx="20"
          fill="#0a0f1a" fill-opacity="0.80" stroke="#94a3b8" stroke-opacity="0.24" stroke-width="1.4"/>
    <circle cx="{card_x + 34}" cy="{card_y + 36}" r="6.5" fill="{accent}"/>
    <text x="{card_x + 54}" y="{card_y + 42}"
          font-family="{FONT_MONO}" font-size="16" font-weight="700" letter-spacing="2.2"
          fill="{accent}">{esc(eyebrow)}</text>
    <text x="{card_x + 32}" y="{card_y + 92}"
          font-family="{FONT_SANS}" font-size="42" font-weight="700" letter-spacing="-0.6"
          fill="#f8fafc">{esc(title)}</text>
    <text x="{card_x + 32}" y="{card_y + 132}"
          font-family="{FONT_SANS}" font-size="25" font-weight="400"
          fill="#cbd5e1">{esc(line1)}</text>
    {line2_svg}
  </g>
"""
    return svg_wrap(body)


def sync_waveform_badge(phase: str) -> str:
    """Large, clear optical sync signal card in bottom-right during Step 01."""
    bx, by, bw, bh = W - 490, H - 252, 430, 146
    g_op = "1.0" if phase == "green" else "0.38"
    c_op = "1.0" if phase == "chase" else "0.38"
    b_op = "1.0" if phase == "blue" else "0.38"
    status = {
        "green": ("GREEN START FLASH", "#4ade80"),
        "chase": ("ONE LED AT A TIME", "#f1f5f9"),
        "blue":  ("BLUE END FLASH", "#60a5fa"),
    }[phase]
    return f"""
  <g>
    <rect x="{bx}" y="{by}" width="{bw}" height="{bh}" rx="18"
          fill="#0a0f1a" fill-opacity="0.82" stroke="#94a3b8" stroke-opacity="0.24" stroke-width="1.4"/>
    <text x="{bx + 26}" y="{by + 36}" font-family="{FONT_MONO}" font-size="15.5" font-weight="700"
          letter-spacing="1.6" fill="{status[1]}">{esc(status[0])}</text>
    <line x1="{bx + 26}" y1="{by + 108}" x2="{bx + bw - 26}" y2="{by + 108}"
          stroke="#334155" stroke-width="2"/>
    <polyline points="{bx+30},{by+108} {bx+46},{by+108} {bx+52},{by+58} {bx+88},{by+58} {bx+94},{by+108}"
              fill="none" stroke="#4ade80" stroke-width="3.6" stroke-opacity="{g_op}" stroke-linejoin="round"/>
    <polyline points="{bx+110},{by+108} {bx+122},{by+80} {bx+134},{by+108} {bx+152},{by+78} {bx+164},{by+108} {bx+182},{by+80} {bx+194},{by+108} {bx+212},{by+78} {bx+224},{by+108} {bx+242},{by+80} {bx+254},{by+108} {bx+272},{by+78} {bx+284},{by+108} {bx+302},{by+80} {bx+314},{by+108}"
              fill="none" stroke="#e2e8f0" stroke-width="2.4" stroke-opacity="{c_op}" stroke-linejoin="round"/>
    <polyline points="{bx+330},{by+108} {bx+338},{by+108} {bx+344},{by+58} {bx+380},{by+58} {bx+386},{by+108} {bx+404},{by+108}"
              fill="none" stroke="#60a5fa" stroke-width="3.6" stroke-opacity="{b_op}" stroke-linejoin="round"/>
    <text x="{bx + 70}" y="{by + 130}" text-anchor="middle" font-family="{FONT_MONO}" font-size="13" font-weight="600" fill="#4ade80" fill-opacity="{g_op}">START</text>
    <text x="{bx + 212}" y="{by + 130}" text-anchor="middle" font-family="{FONT_MONO}" font-size="13" font-weight="600" fill="#cbd5e1" fill-opacity="{c_op}">SEQUENTIAL</text>
    <text x="{bx + 362}" y="{by + 130}" text-anchor="middle" font-family="{FONT_MONO}" font-size="13" font-weight="600" fill="#60a5fa" fill-opacity="{b_op}">STOP</text>
  </g>
"""


def pill_badge_br(label: str, value: str, accent: str) -> str:
    """Clean, large bottom-right context badge."""
    bx, by, bw, bh = W - 510, H - 196, 450, 94
    return f"""
  <g>
    <rect x="{bx}" y="{by}" width="{bw}" height="{bh}" rx="18"
          fill="#0a0f1a" fill-opacity="0.82" stroke="#94a3b8" stroke-opacity="0.24" stroke-width="1.4"/>
    <circle cx="{bx + 30}" cy="{by + 33}" r="5.5" fill="{accent}"/>
    <text x="{bx + 48}" y="{by + 39}" font-family="{FONT_MONO}" font-size="14.5" font-weight="700"
          letter-spacing="1.6" fill="{accent}">{esc(label)}</text>
    <text x="{bx + 26}" y="{by + 74}" font-family="{FONT_SANS}" font-size="22" font-weight="600"
          fill="#f1f5f9">{esc(value)}</text>
  </g>
"""


def build_overlays(out_w: int = W, out_h: int = H) -> list[dict]:
    """Generates all transparent PNG overlays at (out_w, out_h) and returns timed layer specs."""
    OVERLAY_DIR.mkdir(parents=True, exist_ok=True)

    specs: list[tuple[str, float, float, float, float, str]] = [
        # (name, t_start, t_end, fade_in, fade_out, svg_content)
        #
        # Persistent bottom progress bar (crossfades smoothly per step, zero flicker)
        ("bar_step0", 6.00, 19.05, 0.45, 0.25, svg_wrap(progress_bar_svg(0))),
        ("bar_step1", 18.95, 29.05, 0.25, 0.25, svg_wrap(progress_bar_svg(1))),
        ("bar_step2", 28.95, 38.05, 0.25, 0.25, svg_wrap(progress_bar_svg(2))),
        ("bar_step3", 37.95, 56.05, 0.25, 0.25, svg_wrap(progress_bar_svg(3))),
        ("bar_step4", 55.95, 64.20, 0.25, 0.55, svg_wrap(progress_bar_svg(4))),

        # Act 0 (0.0 - 6.0s): Clean opening title card (no sub-subtitle)
        (
            "00_intro_title",
            0.50, 4.70, 0.60, 0.60,
            svg_wrap(f"""
  <rect x="0" y="{H - 300}" width="{W}" height="300" fill="url(#botScrim)"/>
  <g>
    <rect x="60" y="{H - 242}" width="790" height="178" rx="22"
          fill="#090d16" fill-opacity="0.78" stroke="#94a3b8" stroke-opacity="0.22" stroke-width="1.4"/>
    <rect x="94" y="{H - 206}" width="54" height="5" rx="2.5" fill="#38bdf8"/>
    <text x="94" y="{H - 138}" font-family="{FONT_SANS}" font-size="66" font-weight="700"
          letter-spacing="-1.6" fill="#f8fafc">TreeMap 3D</text>
    <text x="94" y="{H - 92}" font-family="{FONT_SANS}" font-size="27" font-weight="400"
          fill="#cbd5e1">Turn any wrapped LED string into a 3D display</text>
  </g>
"""),
        ),

        # Act 1 (6.0 - 19.0s): ONE steady callout card (11.0s dwell -> 1.8s clean gap)
        (
            "01_calibrate_header",
            6.50, 17.50, 0.55, 0.55,
            step_header_svg(
                "#38bdf8", "STEP 01 · CALIBRATE",
                "Flash a Calibration Pattern",
                "Green start, one LED at a time, then blue stop.",
                "Optical timing works without any Wi-Fi sync.",
            ),
        ),
        (
            "01a_wave_green",
            6.50, 9.25, 0.30, 0.30,
            svg_wrap(sync_waveform_badge("green")),
        ),
        (
            "01b_wave_chase",
            9.20, 15.85, 0.30, 0.30,
            svg_wrap(sync_waveform_badge("chase")),
        ),
        (
            "01c_wave_blue",
            15.80, 18.20, 0.30, 0.45,
            svg_wrap(sync_waveform_badge("blue")),
        ),

        # Act 2 (19.0 - 29.0s): Capture 3-4 angles, wide view as the single sweep starts (8.1s dwell -> 1.9s zoom-in gap)
        (
            "02_record_angles",
            19.30, 27.40, 0.55, 0.55,
            step_header_svg(
                "#38bdf8", "STEP 02 · CAPTURE",
                "Record 3 or 4 Angles",
                "Record the tree from 3 or 4 locations around it.",
                "Any phone camera works. No markers needed.",
            ),
        ),
        (
            "02_badge",
            20.10, 27.40, 0.45, 0.55,
            svg_wrap(pill_badge_br("MULTI-VIEW VIDEO", "3 to 4 angles, any frame rate", "#38bdf8")),
        ),

        # Act 3 (29.0 - 38.0s): Zoomed onto Cam 1 as the exact same sweep finishes (7.1s dwell -> 1.9s clean gap)
        (
            "03_detect_2d",
            29.30, 36.40, 0.55, 0.55,
            step_header_svg(
                "#34d399", "STEP 03 · DETECT IN 2D",
                "Track Every Bulb in 2D",
                "Background subtraction isolates each flash",
                "and rejects room glare right in your browser.",
            ),
        ),
        (
            "03_badge",
            29.90, 36.40, 0.45, 0.55,
            svg_wrap(pill_badge_br("2D IMAGE PLANE", "Every bulb tracked per view", "#34d399")),
        ),

        # Act 4A (38.0 - 47.0s): Hero ray triangulation (7.2s dwell -> 1.8s clean gap)
        (
            "04a_triangulate_rays",
            38.30, 45.50, 0.55, 0.55,
            step_header_svg(
                "#fbbf24", "STEP 04 · SOLVE 3D",
                "Intersect Rays in 3D",
                "Rays from each camera pass through the 2D dot",
                "and meet at the bulb's true 3D position.",
            ),
        ),
        (
            "04a_badge",
            39.00, 45.50, 0.45, 0.55,
            svg_wrap(pill_badge_br("TRIANGULATION", "Multi-view ray intersection", "#fbbf24")),
        ),

        # Act 4B (47.0 - 56.0s): Full 3D solve (7.1s dwell -> 1.9s clean gap)
        (
            "04b_point_cloud_solved",
            47.30, 54.40, 0.55, 0.55,
            step_header_svg(
                "#38bdf8", "STEP 04 · SOLVE 3D",
                "Solve Camera Poses & Every LED",
                "Bundle adjustment refines every camera angle",
                "and locks in all (X, Y, Z) coordinates.",
            ),
        ),
        (
            "04b_badge",
            49.50, 54.40, 0.45, 0.55,
            svg_wrap(pill_badge_br("3D MAP SOLVED", "100% local in your browser", "#4ade80")),
        ),

        # Act 5 (56.0 - 64.2s): ONE steady header card (7.1s dwell -> 1.6s clean gap before outro)
        (
            "05_play3d_header",
            56.30, 63.40, 0.55, 0.55,
            step_header_svg(
                "#a78bfa", "STEP 05 · VOLUMETRIC 3D",
                "Run True 3D Light Shows",
                "Every bulb now knows its real 3D position.",
                "Export straight to FastLED, MoonModules, or WLED.",
            ),
        ),
        (
            "05a_tag_rainbow",
            56.60, 59.90, 0.40, 0.40,
            svg_wrap(pill_badge_br("3D EFFECT", "Vertical rainbow wave", "#a78bfa")),
        ),
        (
            "05b_tag_candycane",
            60.40, 63.40, 0.40, 0.45,
            svg_wrap(pill_badge_br("3D EFFECT", "Helical candy-cane spiral", "#f87171")),
        ),

        # Act 5c (65.0 - 70.0s): Clean breathing space, then leisurely 5.0s closing end card
        (
            "05c_outro_card",
            65.00, 70.00, 0.70, 0.01,
            svg_wrap(f"""
  <rect x="0" y="{H - 330}" width="{W}" height="330" fill="url(#botScrim)"/>
  <g>
    <rect x="{(W - 880)//2}" y="{H - 266}" width="880" height="202" rx="22"
          fill="#090d16" fill-opacity="0.82" stroke="#94a3b8" stroke-opacity="0.24" stroke-width="1.4"/>
    <text x="{W//2}" y="{H - 190}" text-anchor="middle" font-family="{FONT_SANS}"
          font-size="54" font-weight="700" letter-spacing="-1.2" fill="#f8fafc">TreeMap 3D</text>
    <text x="{W//2}" y="{H - 144}" text-anchor="middle" font-family="{FONT_SANS}"
          font-size="24" font-weight="400" fill="#cbd5e1">Export to FastLED, MoonModules, or WLED. Runs 100% in your browser.</text>
    <rect x="{W//2 - 255}" y="{H - 122}" width="510" height="38" rx="19"
          fill="#38bdf8" fill-opacity="0.16" stroke="#38bdf8" stroke-opacity="0.48" stroke-width="1.2"/>
    <text x="{W//2}" y="{H - 97}" text-anchor="middle" font-family="{FONT_MONO}"
          font-size="17" font-weight="600" letter-spacing="0.6" fill="#7dd3fc">jvanderberg.github.io/christmaslights</text>
  </g>
"""),
        ),
    ]

    layers = []
    for name, t0, t1, fin, fout, svg_text in specs:
        svg_path = OVERLAY_DIR / f"{name}.svg"
        png_path = OVERLAY_DIR / f"{name}_{out_w}x{out_h}.png"
        svg_path.write_text(svg_text, encoding="utf-8")
        subprocess.run(
            ["rsvg-convert", "-w", str(out_w), "-h", str(out_h), str(svg_path), "-o", str(png_path)],
            check=True,
        )
        layers.append({
            "name": name,
            "png": png_path,
            "t0": t0,
            "t1": t1,
            "fin": fin,
            "fout": fout,
        })
    return layers


def compose_mp4(layers: list[dict], proof: bool = False, fps: int = FPS):
    """Composites all timed SVG-rendered PNGs with smooth fades onto the Blender frames."""
    frames_dir = Path("/tmp/treemap_explainer_proof_frames") if proof else FRAMES_DIR
    out_mp4 = (SCRIPT_DIR / "treemap_how_it_works_proof.mp4") if proof else OUT_MP4
    cmd = [
        "ffmpeg", "-y",
        "-framerate", str(fps),
        "-i", str(frames_dir / "frame_%04d.png"),
    ]
    for lay in layers:
        cmd += ["-loop", "1", "-t", f"{DURATION_SEC:.1f}", "-i", str(lay["png"])]

    filter_parts = []
    prev_stream = "[0:v]"
    for idx, lay in enumerate(layers, start=1):
        t0, t1, fin, fout = lay["t0"], lay["t1"], lay["fin"], lay["fout"]
        fade_out_start = max(t0 + fin, t1 - fout)
        ov_label = f"[ov{idx}]"
        out_label = f"[v{idx}]"
        filter_parts.append(
            f"[{idx}:v]format=rgba,"
            f"fade=t=in:st={t0:.3f}:d={fin:.3f}:alpha=1,"
            f"fade=t=out:st={fade_out_start:.3f}:d={fout:.3f}:alpha=1{ov_label}"
        )
        filter_parts.append(
            f"{prev_stream}{ov_label}overlay=0:0:enable='between(t,{t0:.3f},{t1:.3f})'{out_label}"
        )
        prev_stream = out_label

    final_label = "[vfinal]"
    filter_parts.append(f"{prev_stream}fade=t=in:st=0:d=0.45,format=yuv420p{final_label}")

    cmd += [
        "-filter_complex", ";".join(filter_parts),
        "-map", final_label,
        "-c:v", "libx264",
        "-preset", "veryfast" if proof else "slow",
        "-crf", "22" if proof else "17",
        "-pix_fmt", "yuv420p",
        "-movflags", "+faststart",
        str(out_mp4),
    ]
    print(f"[HUD Compositor] Encoding {'proof' if proof else '1080p30 master'} MP4 -> {out_mp4} ...")
    subprocess.run(cmd, check=True)
    size_mb = out_mp4.stat().st_size / (1024 * 1024)
    print(f"[HUD Compositor] Done! {out_mp4} ({size_mb:.2f} MB)")


def preview_single(layers: list[dict]):
    """Composites updated HUD cards onto existing preview PNGs for instant typography inspection."""
    by_name = {l["name"]: l["png"] for l in layers}
    combos = [
        ("/tmp/treemap_explainer_previews/01_act0_unmapped_f0060.png", ["00_intro_title"], "/tmp/treemap_hud_v2_01.png"),
        ("/tmp/treemap_explainer_previews/02_act1_green_sync_f0225.png", ["bar_step0", "01_calibrate_header", "01a_wave_green"], "/tmp/treemap_hud_v2_02.png"),
        ("/tmp/treemap_explainer_previews/08_act4_point_cloud_f1750.png", ["bar_step3", "04b_point_cloud_solved", "04b_badge"], "/tmp/treemap_hud_v2_03.png"),
        ("/tmp/treemap_explainer_previews/11_act5_aurora_finale_f2200.png", ["05c_outro_card"], "/tmp/treemap_hud_v2_04.png"),
    ]
    for bg, names, outp in combos:
        if not Path(bg).exists():
            continue
        cmd = ["ffmpeg", "-y", "-loglevel", "error", "-i", bg]
        for nm in names:
            cmd += ["-i", str(by_name[nm])]
        flt = []
        prev = "[0:v]"
        for k in range(1, len(names) + 1):
            nxt = f"[v{k}]"
            flt.append(f"{prev}[{k}:v]overlay=0:0{nxt}")
            prev = nxt
        cmd += ["-filter_complex", ";".join(flt), "-map", prev, outp]
        subprocess.run(cmd, check=True)
        print(f"  previewed {outp}")


if __name__ == "__main__":
    is_tiny = "--tiny" in sys.argv
    is_proof = "--proof" in sys.argv or is_tiny
    fps_arg = int(sys.argv[sys.argv.index("--fps") + 1]) if "--fps" in sys.argv else (10 if is_tiny else (15 if is_proof else FPS))
    ow, oh = (854, 480) if is_tiny else ((1280, 720) if is_proof else (W, H))
    layers = build_overlays(ow, oh)
    if "--preview-hud" in sys.argv:
        preview_single(layers)
    else:
        compose_mp4(layers, proof=is_proof, fps=fps_arg)
