import {
  ArrowUpFromLine,
  Box,
  Crosshair,
  GitCommitHorizontal,
  Layers,
  Pause,
  Play,
  Sparkles,
  Video,
} from 'lucide-react';
import { useMapperStore } from '../store/useMapperStore';
import { Tooltip } from './Tooltip';
import type { ShowSceneId } from '../types';

const SCENES: Array<{ id: ShowSceneId; label: string }> = [
  { id: 'candy_cane', label: 'Candy Cane' },
  { id: 'slicing_plane', label: 'Slicing Plane' },
  { id: 'giant_bulbs', label: 'Giant Bulbs' },
  { id: 'aurora', label: 'Aurora' },
  { id: 'golden_garland', label: 'Garland' },
  { id: 'spheres', label: 'Spheres' },
  { id: 'snow', label: 'Snowfall' },
  { id: 'flames', label: 'Flames' },
  { id: 'rainbow_helix', label: 'Rainbow Helix' },
];

export function ViewportDock() {
  const result = useMapperStore((s) => s.result);
  const showWire = useMapperStore((s) => s.showWire);
  const showCameras = useMapperStore((s) => s.showCameras);
  const colorMode = useMapperStore((s) => s.colorMode);
  const activeScene = useMapperStore((s) => s.activeScene);
  const playing = useMapperStore((s) => s.playing);
  const floorCutoff = useMapperStore((s) => s.floorCutoff);

  const toggleWire = useMapperStore((s) => s.toggleWire);
  const toggleCameras = useMapperStore((s) => s.toggleCameras);
  const setColorMode = useMapperStore((s) => s.setColorMode);
  const setActiveScene = useMapperStore((s) => s.setActiveScene);
  const togglePlaying = useMapperStore((s) => s.togglePlaying);
  const setFloorCutoff = useMapperStore((s) => s.setFloorCutoff);
  const triggerCameraPreset = useMapperStore((s) => s.triggerCameraPreset);

  if (!result || !result.ok) return null;

  return (
    <div className="viewport-dock">
      <div className="dock-group">
        <button
          className={`icon-btn ${colorMode === 'show' ? 'active' : ''}`}
          title="3D Show preview"
          onClick={() => setColorMode('show')}
        >
          <Sparkles size={15} />
        </button>
        <button
          className={`icon-btn ${colorMode === 'index' ? 'active' : ''}`}
          title="Color by strand index"
          onClick={() => setColorMode('index')}
        >
          <Layers size={15} />
        </button>
        <button
          className={`icon-btn ${colorMode === 'source' ? 'active' : ''}`}
          title="Color by coverage (green=triangulated, amber=ray, red=interpolated)"
          onClick={() => setColorMode('source')}
        >
          <Crosshair size={15} />
        </button>
      </div>

      {colorMode === 'show' && (
        <div className="dock-group">
          <button
            className="icon-btn"
            title={playing ? 'Pause animation' : 'Play animation'}
            onClick={togglePlaying}
          >
            {playing ? <Pause size={15} /> : <Play size={15} />}
          </button>
          <select
            className="dock-select"
            aria-label="Preview scene"
            value={activeScene}
            onChange={(e) => setActiveScene(e.target.value as ShowSceneId)}
          >
            {SCENES.map((sc) => (
              <option key={sc.id} value={sc.id}>
                {sc.label}
              </option>
            ))}
          </select>
        </div>
      )}

      <div className="dock-group">
        <button
          className={`icon-btn ${showWire ? 'active' : ''}`}
          title="Toggle strand wire"
          onClick={toggleWire}
        >
          <GitCommitHorizontal size={15} />
        </button>
        <button
          className={`icon-btn ${showCameras ? 'active' : ''}`}
          title="Toggle solved camera positions"
          onClick={toggleCameras}
        >
          <Video size={15} />
        </button>
      </div>

      <Tooltip
        title="Floor Lead-In Mask (Z)"
        body="Optionally masks out lead-in LEDs lying on the floor below height Z (-1.0 = bottom, +1.0 = top). Defaults to off (all LEDs included)."
      >
        <div className="dock-group floor-group">
          <ArrowUpFromLine size={13} className="muted-ico" />
          <input
            type="range"
            min={-1.05}
            max={-0.1}
            step={0.05}
            value={floorCutoff}
            onChange={(e) => setFloorCutoff(Number(e.target.value))}
          />
          <span className="mono-xs">{floorCutoff <= -1.01 ? 'off' : floorCutoff.toFixed(2)}</span>
        </div>
      </Tooltip>

      <div className="dock-group">
        <button className="preset-btn" title="Isometric view" onClick={() => triggerCameraPreset('iso')}>
          <Box size={13} />
        </button>
        <button className="preset-btn" title="Front (X-Z)" onClick={() => triggerCameraPreset('front')}>
          F
        </button>
        <button className="preset-btn" title="Side (Y-Z)" onClick={() => triggerCameraPreset('side')}>
          S
        </button>
        <button className="preset-btn" title="Top (X-Y)" onClick={() => triggerCameraPreset('top')}>
          T
        </button>
      </div>
    </div>
  );
}
