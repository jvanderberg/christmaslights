import type { Led3D, ShowSceneId } from '../types';

export interface BulbCenter {
  x: number;
  y: number;
  z: number;
  group: number;
}

/**
 * Compute K evenly-spaced 3D surface centers + 4-coloring directly on the user's reconstructed tree
 * so Giant 4-Color Bulbs and Golden Garland ornaments adapt automatically to ANY tree shape.
 */
export function buildTreeBulbs(leds: Led3D[], floorCutoff: number, k = 32): BulbCenter[] {
  const canopy = leds.filter((l) => l.z >= floorCutoff);
  if (canopy.length === 0) return [];
  const count = Math.min(k, canopy.length);

  // Seed at highest LED
  let top = canopy[0]!;
  for (const l of canopy) {
    if (l.z > top.z) top = l;
  }
  const centers: Array<[number, number, number]> = [[top.x, top.y, top.z]];

  for (let i = 1; i < count; i++) {
    let farLed = canopy[0]!;
    let farD = -1;
    for (const l of canopy) {
      let minD = 1e9;
      for (const c of centers) {
        const d = (l.x - c[0]) ** 2 + (l.y - c[1]) ** 2 + (l.z - c[2]) ** 2;
        if (d < minD) minD = d;
      }
      if (minD > farD) {
        farD = minD;
        farLed = l;
      }
    }
    centers.push([farLed.x, farLed.y, farLed.z]);
  }

  // 4 Lloyd iterations
  for (let iter = 0; iter < 4; iter++) {
    const sums = Array.from({ length: count }, () => [0, 0, 0, 0]);
    for (const l of canopy) {
      let best = 0;
      let bestD = 1e9;
      for (let c = 0; c < count; c++) {
        const ctr = centers[c]!;
        const d = (l.x - ctr[0]) ** 2 + (l.y - ctr[1]) ** 2 + (l.z - ctr[2]) ** 2;
        if (d < bestD) {
          bestD = d;
          best = c;
        }
      }
      const s = sums[best]!;
      s[0]! += l.x;
      s[1]! += l.y;
      s[2]! += l.z;
      s[3]! += 1;
    }
    for (let c = 0; c < count; c++) {
      const s = sums[c]!;
      if (s[3]! > 0) {
        centers[c] = [s[0]! / s[3]!, s[1]! / s[3]!, s[2]! / s[3]!];
      }
    }
  }

  // Greedy 4-coloring maximizing distance between same-color bulbs
  const groups = new Array<number>(count).fill(-1);
  for (let i = 0; i < count; i++) {
    let bestG = 0;
    let bestMinD = -1;
    const ci = centers[i]!;
    for (let g = 0; g < 4; g++) {
      let minD = 999;
      for (let j = 0; j < i; j++) {
        if (groups[j] === g) {
          const cj = centers[j]!;
          const d = Math.hypot(ci[0] - cj[0], ci[1] - cj[1], ci[2] - cj[2]);
          if (d < minD) minD = d;
        }
      }
      if (minD > bestMinD) {
        bestMinD = minD;
        bestG = g;
      }
    }
    groups[i] = bestG;
  }

  return centers.map((c, idx) => ({ x: c[0], y: c[1], z: c[2], group: groups[idx] ?? 0 }));
}

function hsvToRgb(h: number, s: number, v: number): [number, number, number] {
  const hh = (((h % 1) + 1) % 1) * 6;
  const i = Math.floor(hh);
  const f = hh - i;
  const p = v * (1 - s);
  const q = v * (1 - f * s);
  const t = v * (1 - (1 - f) * s);
  switch (i % 6) {
    case 0: return [v, t, p];
    case 1: return [q, v, p];
    case 2: return [p, v, t];
    case 3: return [p, q, v];
    case 4: return [t, p, v];
    default: return [v, p, q];
  }
}

function lerp3(
  a: [number, number, number],
  b: [number, number, number],
  t: number,
): [number, number, number] {
  const u = Math.max(0, Math.min(1, t));
  return [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u, a[2] + (b[2] - a[2]) * u];
}

const BULB_PALETTE: Array<[number, number, number]> = [
  [1.0, 0.05, 0.05],
  [0.05, 0.9, 0.12],
  [0.08, 0.28, 1.0],
  [1.0, 0.72, 0.05],
];

/**
 * Evaluate RGB [0..1] for every LED in the active 3D show scene at time `tSec`.
 */
export function evaluateShowColors(
  leds: Led3D[],
  bulbs: BulbCenter[],
  scene: ShowSceneId,
  tSec: number,
  floorCutoff: number,
  outRgb: Float32Array,
) {
  const n = leds.length;
  for (let i = 0; i < n; i++) {
    const l = leds[i]!;
    let rgb: [number, number, number] = [0.05, 0.05, 0.06];

    if (l.z < floorCutoff) {
      outRgb[3 * i] = 0.06;
      outRgb[3 * i + 1] = 0.06;
      outRgb[3 * i + 2] = 0.08;
      continue;
    }

    const aRad = (l.angle / 255) * Math.PI * 2;
    const h = l.height / 255;

    switch (scene) {
      case 'candy_cane': {
        const wave = 0.5 + 0.5 * Math.sin(aRad * 2 + h * Math.PI * 6 - tSec * 3.0);
        const mix = Math.max(0, Math.min(1, (wave - 0.35) / 0.3));
        rgb = lerp3([1.0, 0.05, 0.05], [1.0, 0.9, 0.78], mix);
        break;
      }
      case 'slicing_plane': {
        const az = tSec * 1.1;
        const tilt = tSec * 0.55;
        const nx = Math.cos(az) * Math.cos(tilt);
        const ny = Math.sin(az) * Math.cos(tilt);
        const nz = Math.sin(tilt);
        const offset = Math.sin(tSec * 1.6) * 0.42;
        const d = nx * l.x + ny * l.y + nz * l.z - offset;
        const side: [number, number, number] = d >= 0 ? [0.05, 0.85, 0.2] : [0.9, 0.05, 0.08];
        const ad = Math.abs(d);
        rgb = ad < 0.14 ? lerp3(side, [1.0, 0.86, 0.28], 1 - ad / 0.14) : side;
        break;
      }
      case 'giant_bulbs': {
        const cycle = tSec / 2.4;
        const step = Math.floor(cycle) & 3;
        const frac = cycle - Math.floor(cycle);
        const blend = frac > 0.72 ? (frac - 0.72) / 0.28 : 0;
        const nextStep = (step + 1) & 3;

        let bestD = 999;
        let bestG = 0;
        for (let k = 0; k < bulbs.length; k++) {
          const b = bulbs[k]!;
          const d = Math.hypot(l.x - b.x, l.y - b.y, l.z - b.z);
          if (d < bestD) {
            bestD = d;
            bestG = b.group;
          }
        }
        const col = lerp3(
          BULB_PALETTE[(bestG + step) & 3]!,
          BULB_PALETTE[(bestG + nextStep) & 3]!,
          blend,
        );
        const bg: [number, number, number] = [0.02, 0.09, 0.03];
        if (bestD < 0.12) rgb = col;
        else if (bestD < 0.19) rgb = lerp3(bg, col, (0.19 - bestD) / 0.07);
        else rgb = bg;
        break;
      }
      case 'aurora': {
        const w1 = 0.5 + 0.5 * Math.sin(aRad * 2 + tSec * 1.4);
        const w2 = 0.5 + 0.5 * Math.sin(aRad * 3 - tSec * 2.0 + h * Math.PI);
        const curtain = 0.5 * (w1 + w2);
        const hue = (92 + curtain * 68 + h * 42) / 255;
        rgb = hsvToRgb(hue, 0.92, 0.2 + curtain * 0.8);
        break;
      }
      case 'golden_garland': {
        rgb = [0.03, 0.34, 0.07];
        for (let k = 1; k < bulbs.length; k += 4) {
          const b = bulbs[k]!;
          const d = Math.hypot(l.x - b.x, l.y - b.y, l.z - b.z);
          if (d < 0.13) {
            rgb = lerp3(rgb, [1.0, 0.07, 0.1], Math.min(1, (0.13 - d) / 0.06));
            break;
          }
        }
        const rib = ((aRad + h * Math.PI * 6 - tSec * 2.2) % (Math.PI * 2) + Math.PI * 2) % (Math.PI * 2);
        const rd = Math.min(rib, Math.PI * 2 - rib);
        if (rd < 0.65) {
          rgb = lerp3(rgb, [1.0, 0.78, 0.2], Math.min(1, (0.65 - rd) / 0.42));
        }
        if (h > 0.88) {
          rgb = lerp3(rgb, [1.0, 0.94, 0.55], (h - 0.88) / 0.12);
        }
        break;
      }
      case 'spheres': {
        const cx = Math.cos(tSec * 1.2) * 0.3;
        const cy = Math.sin(tSec * 1.2) * 0.3;
        const cz = Math.sin(tSec * 0.6) * 0.4;
        const dist = Math.hypot(l.x - cx, l.y - cy, l.z - cz);
        const wave = 0.5 + 0.5 * Math.sin(dist * 10 - tSec * 4.5);
        rgb = hsvToRgb((tSec * 0.12 + dist * 0.4) % 1, 0.95, 0.14 + wave * wave * 0.86);
        break;
      }
      case 'snow': {
        const bg: [number, number, number] = [0.04, 0.11, 0.32];
        let maxSnow = 0;
        for (let f = 0; f < 18; f++) {
          const fz = 1.08 - ((tSec * (0.22 + (f % 5) * 0.04) + f * 0.37) % 1.2);
          const fa = ((f * 2.39996 + Math.sin(tSec * 0.6 + f) * 0.25) % (Math.PI * 2) + Math.PI * 2) % (Math.PI * 2);
          const dz = Math.abs(h - fz);
          if (dz > 0.11) continue;
          const ad = Math.min(Math.abs(aRad - fa), Math.PI * 2 - Math.abs(aRad - fa));
          const tol = h > 0.75 ? 1.0 : 0.6;
          if (ad > tol) continue;
          const d = dz / 0.11 + ad / tol;
          if (d < 1) maxSnow = Math.max(maxSnow, 1 - d);
        }
        rgb = lerp3(bg, [0.96, 0.98, 1.0], maxSnow);
        break;
      }
      case 'flames': {
        const w1 = 0.5 + 0.5 * Math.sin(aRad * 2 + tSec * 2.8);
        const w2 = 0.5 + 0.5 * Math.sin(aRad * 3 - tSec * 4.2);
        const w3 = 0.5 + 0.5 * Math.sin(aRad * 5 + tSec * 5.8);
        const top = 0.28 + w1 * 0.32 + w2 * 0.24 + w3 * 0.16;
        const depth = top - h;
        if (depth <= -0.05) rgb = [0.02, 0.02, 0.02];
        else if (depth < 0) rgb = lerp3([0.02, 0.02, 0.02], [0.18, 0.02, 0.0], (depth + 0.05) / 0.05);
        else if (depth < 0.14) rgb = lerp3([0.18, 0.02, 0.0], [0.85, 0.05, 0.0], depth / 0.14);
        else if (depth < 0.38) rgb = lerp3([0.85, 0.05, 0.0], [1.0, 0.38, 0.02], (depth - 0.14) / 0.24);
        else rgb = lerp3([1.0, 0.38, 0.02], [1.0, 0.82, 0.14], Math.min(1, (depth - 0.38) / 0.3));
        break;
      }
      case 'rainbow_helix': {
        const twist = 0.5 + 0.5 * Math.sin(tSec * 0.5);
        const hue = h + (l.angle / 255) * twist - tSec * 0.35;
        rgb = hsvToRgb(hue, 0.98, 1.0);
        break;
      }
    }

    outRgb[3 * i] = rgb[0];
    outRgb[3 * i + 1] = rgb[1];
    outRgb[3 * i + 2] = rgb[2];
  }
}

export function evaluateDiagnosticColors(
  leds: Led3D[],
  mode: 'index' | 'source',
  floorCutoff: number,
  outRgb: Float32Array,
) {
  const n = leds.length;
  for (let i = 0; i < n; i++) {
    const l = leds[i]!;
    if (l.z < floorCutoff) {
      outRgb[3 * i] = 0.16;
      outRgb[3 * i + 1] = 0.17;
      outRgb[3 * i + 2] = 0.21;
      continue;
    }
    let rgb: [number, number, number];
    if (mode === 'index') {
      rgb = hsvToRgb((i / Math.max(1, n - 1)) * 0.82, 0.88, 0.98);
    } else {
      if (l.source.startsWith('triangulated')) rgb = [0.22, 0.88, 0.52];
      else if (l.source === 'single_view_ray') rgb = [0.95, 0.72, 0.2];
      else rgb = [0.95, 0.32, 0.32];
    }
    outRgb[3 * i] = rgb[0];
    outRgb[3 * i + 1] = rgb[1];
    outRgb[3 * i + 2] = rgb[2];
  }
}
