import assert from 'node:assert/strict';
import test from 'node:test';
import { buildXLights3DModel } from './exporters.ts';
import type { SolveResult } from '../types.ts';

function makeSampleResult(): SolveResult {
  // 5 synthetic LEDs spanning exact corners + 2 colliding points to test collision resolution
  const pts: Array<[number, number, number]> = [
    [0.0, 0.0, 1.0],    // LED 0 -> top (row = 0)
    [-0.5, -0.5, -1.0], // LED 1 -> bottom-left-front (row = H-1, col = 0, layer = 0)
    [0.5, 0.5, -1.0],   // LED 2 -> bottom-right-back (row = H-1, col = W-1, layer = D-1)
    [0.0, 0.0, 0.0],    // LED 3 -> center
    [0.0, 0.0, 0.0],    // LED 4 -> exact collision with LED 3 (must be placed in adjacent open voxel!)
  ];
  return {
    ok: true,
    error: null,
    warnings: [],
    fallback_tier: 'full_sfm',
    num_leds: pts.length,
    focal_length_px: 280,
    equiv_35mm_mm: 15.8,
    reproj_median_px: 0.65,
    reproj_p95_px: 2.1,
    counts: { triangulated: 5, single_view_ray: 0, interpolated: 0 },
    cameras: [],
    leds: pts.map(([x, y, z], i) => ({
      i,
      x,
      y,
      z,
      ix: Math.round(x * 127),
      iy: Math.round(y * 127),
      iz: Math.round(z * 127),
      angle: 0,
      height: 0,
      radius: 0,
      source: 'triangulated_4v',
    })),
  };
}

test('buildXLights3DModel emits valid xLights CustomModelCompressed with isotropic axes and zero collisions', () => {
  const res = makeSampleResult();
  const xml = buildXLights3DModel(res, {
    modelName: 'Living Room "Tree" & Lights',
    gridHeight: 100,
    stringType: 'GRB Nodes',
    floorCutoff: -0.5,
  });

  // XML header + properly escaped attribute
  assert.ok(xml.startsWith('<?xml version="1.0" encoding="UTF-8"?>'));
  assert.ok(xml.includes('name="Living Room &quot;Tree&quot; &amp; Lights"'));
  assert.ok(xml.includes('StringType="GRB Nodes"'));

  // Isotropic check: spanZ=2.0 -> height=100, spanX=1.0 -> width=51, spanY=1.0 -> depth=51
  assert.ok(xml.includes('CustomWidth="51"'));
  assert.ok(xml.includes('CustomHeight="100"'));
  assert.ok(xml.includes('parm1="51"'));
  assert.ok(xml.includes('parm2="100"'));
  assert.ok(xml.includes('Depth="51"'));

  // Parse CustomModelCompressed exactly as xLights XmlSerialize::ParseCompressed does
  const m = xml.match(/CustomModelCompressed="([^"]+)"/);
  assert.ok(m, 'Missing CustomModelCompressed attribute');
  const tuples = m[1]!.split(';').map((s) => s.split(',').map(Number));
  assert.equal(tuples.length, 5, 'All 5 physical LEDs must be present');

  const seenNodes = new Set<number>();
  const seenCells = new Set<string>();
  const byNode = new Map<number, [number, number, number]>();
  for (const t of tuples) {
    assert.equal(t.length, 4, 'Each 3D tuple must be node,row,col,layer');
    const [node, row, col, layer] = t as [number, number, number, number];
    assert.ok(!seenNodes.has(node), `Duplicate node ${node}`);
    seenNodes.add(node);
    const cellKey = `${layer},${row},${col}`;
    assert.ok(!seenCells.has(cellKey), `Duplicate 3D voxel ${cellKey}`);
    seenCells.add(cellKey);
    assert.ok(row >= 0 && row < 100);
    assert.ok(col >= 0 && col < 51);
    assert.ok(layer >= 0 && layer < 51);
    byNode.set(node, [row, col, layer]);
  }

  // Axis orientation check matching xLights CustomModel::InitCustomMatrix:
  // Node 1 (top, z=+1) -> row = 0
  assert.equal(byNode.get(1)![0], 0, 'Top LED must land on row 0 (+screenY in xLights)');
  // Node 2 (bottom-left-front) -> row = 99, col = 0, layer = 0
  assert.deepEqual(byNode.get(2), [99, 0, 0]);
  // Node 3 (bottom-right-back) -> row = 99, col = 50, layer = 50
  assert.deepEqual(byNode.get(3), [99, 50, 50]);

  // Canopy submodel excludes floor LEDs (nodes 2 and 3 at z=-1.0 < -0.5) -> keeps nodes 1, 4-5
  assert.ok(
    xml.includes('<subModel name="Canopy" layout="horizontal" type="ranges" line0="1,4-5"/>'),
    `Expected Canopy subModel in XML:\n${xml}`,
  );
});
