/**
 * Pure, testable sync-flash refinement planners shared by the WebCodecs worker.
 *
 * Ensures that even when a clip records across multiple calibration cycles
 * (e.g., a second brighter green flash after the blue end flash), EVERY candidate
 * flash window AND the final locked green_end / blue_start edges are refined to
 * exact single-frame resolution (never coarse-stride smeared).
 */

export interface SyncSeriesInput {
  sortedPts: number[];
  rArr: number[];
  gArr: number[];
  bArr: number[];
  gHiArr: number[];
  bHiArr: number[];
}

export function findNearestIdx(sortedPts: number[], targetPts: number): number {
  let lo = 0;
  let hi = Math.max(0, sortedPts.length - 1);
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if ((sortedPts[mid] ?? 0) < targetPts) lo = mid + 1;
    else hi = mid;
  }
  if (
    lo > 0 &&
    Math.abs((sortedPts[lo - 1] ?? 0) - targetPts) < Math.abs((sortedPts[lo] ?? 0) - targetPts)
  ) {
    return lo - 1;
  }
  return lo;
}

function medianOf(arr: number[]): number {
  if (arr.length === 0) return 0;
  const s = [...arr].sort((a, b) => a - b);
  return s[s.length >> 1] ?? 0;
}

/**
 * Given a coarse-pass RGB series, find up to `maxPeaksPerColor` distinct candidate peaks
 * (>= 2.5s apart) for BOTH green and blue (plus distinct g_hi / b_hi peaks for bright rooms),
 * and return merged [tLo, tHi] refinement intervals (+/-1.6s around each peak).
 */
export function planSyncRefinementWindows(
  input: SyncSeriesInput,
  maxPeaksPerColor = 4,
): Array<[number, number]> {
  const { sortedPts, rArr, gArr, bArr, gHiArr, bHiArr } = input;
  const n = sortedPts.length;
  if (n < 20) return [];

  const rMed = medianOf(rArr);
  const gMed = medianOf(gArr);
  const bMed = medianOf(bArr);
  const gScores = new Float64Array(n);
  const bScores = new Float64Array(n);
  for (let i = 0; i < n; i++) {
    const dr = (rArr[i] ?? 0) - rMed;
    const dg = (gArr[i] ?? 0) - gMed;
    const db = (bArr[i] ?? 0) - bMed;
    gScores[i] = dg - Math.max(dr, db);
    bScores[i] = db - Math.max(dr, dg);
  }

  const findDistinctPeaks = (scores: Float64Array, hiArr: number[]): number[] => {
    const hiMed = medianOf(hiArr);
    const chosen: number[] = [];
    const minSepSec = 2.5;
    for (let pass = 0; pass < maxPeaksPerColor; pass++) {
      let bestIdx = -1;
      let bestVal = 1.0;
      for (let i = 0; i < n; i++) {
        const ti = sortedPts[i] ?? 0;
        if (chosen.some((ci) => Math.abs((sortedPts[ci] ?? 0) - ti) < minSepSec)) continue;
        const v = scores[i] ?? 0;
        if (v > bestVal) {
          bestVal = v;
          bestIdx = i;
        }
      }
      if (bestIdx >= 0) chosen.push(bestIdx);
      else break;
    }
    let hiBestIdx = -1;
    let hiBestVal = 0.25;
    for (let i = 0; i < n; i++) {
      const ti = sortedPts[i] ?? 0;
      if (chosen.some((ci) => Math.abs((sortedPts[ci] ?? 0) - ti) < minSepSec)) continue;
      const v = (hiArr[i] ?? 0) - hiMed;
      if (v > hiBestVal) {
        hiBestVal = v;
        hiBestIdx = i;
      }
    }
    if (hiBestIdx >= 0) chosen.push(hiBestIdx);
    return chosen;
  };

  const gPeaks = findDistinctPeaks(gScores, gHiArr);
  const bPeaks = findDistinctPeaks(bScores, bHiArr);

  const rawWins: Array<[number, number]> = [];
  for (const ci of [...gPeaks, ...bPeaks]) {
    const tc = sortedPts[ci] ?? 0;
    rawWins.push([tc - 1.6, tc + 1.6]);
  }
  rawWins.sort((a, b) => a[0] - b[0]);

  const merged: Array<[number, number]> = [];
  for (const [lo, hi] of rawWins) {
    const last = merged[merged.length - 1];
    if (last && lo <= last[1] + 0.3) {
      last[1] = Math.max(last[1], hi);
    } else {
      merged.push([lo, hi]);
    }
  }
  return merged;
}

/**
 * Post-lock invariant checker: returns any [tLo, tHi] edge intervals around the locked
 * green_end / blue_start indices that still contain unrefined (coarse-smeared) frames.
 */
export function findUnrefinedEdgeWindows(
  sortedPts: number[],
  exactMask: Uint8Array,
  greenEndIdx: number | null,
  blueStartIdx: number | null,
  checkHalfSec = 0.5,
  refineHalfSec = 0.8,
): Array<[number, number]> {
  const out: Array<[number, number]> = [];
  const checkEdge = (idx: number | null) => {
    if (idx === null || idx < 0 || idx >= sortedPts.length) return;
    const tc = sortedPts[idx] ?? 0;
    const lo = findNearestIdx(sortedPts, tc - checkHalfSec);
    const hi = findNearestIdx(sortedPts, tc + checkHalfSec);
    for (let i = lo; i <= hi; i++) {
      if (exactMask[i] === 0) {
        out.push([tc - refineHalfSec, tc + refineHalfSec]);
        return;
      }
    }
  };
  checkEdge(greenEndIdx);
  checkEdge(blueStartIdx);
  return out;
}
