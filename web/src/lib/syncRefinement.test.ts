import assert from 'node:assert/strict';
import test from 'node:test';
import {
  findNearestIdx,
  findUnrefinedEdgeWindows,
  planSyncRefinementWindows,
} from './syncRefinement.ts';

test('planSyncRefinementWindows covers BOTH start green flash and brighter repeat green flash (IMG_6359 regression)', () => {
  const fps = 24;
  const totalSec = 74;
  const n = totalSec * fps;
  const coarseStride = 4;

  const sortedPts: number[] = [];
  const rArr: number[] = [];
  const gArr: number[] = [];
  const bArr: number[] = [];
  const gHiArr: number[] = [];
  const bHiArr: number[] = [];

  // Simulate exact coarseStride=4 forward-hold smearing from Pass 1:
  // - real start green flash at 2.835..3.34s (+8.0, dimmer)
  // - real end blue flash at 64.53..65.53s (+28.0)
  // - repeat cycle green flash at 68.7..69.7s (+13.0, BRIGHTER than start flash!)
  let last: [number, number, number, number, number] = [140, 132, 110, 0, 0];
  for (let i = 0; i < n; i++) {
    const t = i / fps;
    sortedPts.push(t);
    if (i % coarseStride === 0) {
      let r = 140;
      let g = 132;
      let b = 110;
      let gh = 0;
      let bh = 0;
      if (t >= 2.835 && t <= 3.34) {
        g += 8.0;
        gh = 2.5;
      } else if (t >= 64.53 && t <= 65.53) {
        b += 28.0;
        bh = 10.0;
      } else if (t >= 68.7 && t <= 69.7) {
        g += 13.0; // brighter than the real start flash!
        gh = 5.0;
      }
      last = [r, g, b, gh, bh];
    }
    rArr.push(last[0]);
    gArr.push(last[1]);
    bArr.push(last[2]);
    gHiArr.push(last[3]);
    bHiArr.push(last[4]);
  }

  const wins = planSyncRefinementWindows({ sortedPts, rArr, gArr, bArr, gHiArr, bHiArr });
  const covers = (t: number) => wins.some(([lo, hi]) => t >= lo && t <= hi);

  assert.ok(covers(3.34), `Expected refinement windows ${JSON.stringify(wins)} to cover real green_end at 3.34s`);
  assert.ok(covers(64.53), `Expected refinement windows ${JSON.stringify(wins)} to cover real blue_start at 64.53s`);
  assert.ok(covers(69.0), `Expected refinement windows ${JSON.stringify(wins)} to also cover repeat green flash at 69.0s`);

  // Simulate refining every planned window and verify exactMask invariant reports 0 missing edges
  const exactMask = new Uint8Array(n);
  for (let i = 0; i < n; i += coarseStride) exactMask[i] = 1;
  for (const [lo, hi] of wins) {
    const fiLo = findNearestIdx(sortedPts, lo);
    const fiHi = findNearestIdx(sortedPts, hi);
    for (let i = fiLo; i <= fiHi; i++) exactMask[i] = 1;
  }

  const greenEndIdx = findNearestIdx(sortedPts, 3.34);
  const blueStartIdx = findNearestIdx(sortedPts, 64.53);
  const missing = findUnrefinedEdgeWindows(sortedPts, exactMask, greenEndIdx, blueStartIdx);
  assert.equal(missing.length, 0, `Expected 0 unrefined edges, got ${JSON.stringify(missing)}`);
});

test('findUnrefinedEdgeWindows catches any unrefined sync edge even if 5+ brighter distractors existed', () => {
  const fps = 24;
  const n = 80 * fps;
  const sortedPts = Array.from({ length: n }, (_, i) => i / fps);
  const exactMask = new Uint8Array(n);
  for (let i = 0; i < n; i += 4) exactMask[i] = 1; // coarse-only everywhere

  const greenEndIdx = findNearestIdx(sortedPts, 3.34);
  const blueStartIdx = findNearestIdx(sortedPts, 64.53);
  const missing = findUnrefinedEdgeWindows(sortedPts, exactMask, greenEndIdx, blueStartIdx);

  assert.equal(missing.length, 2, 'Both green_end and blue_start must be flagged for exact 1-frame refinement');
  assert.ok(missing[0]![0] < 3.34 && missing[0]![1] > 3.34);
  assert.ok(missing[1]![0] < 64.53 && missing[1]![1] > 64.53);
});
