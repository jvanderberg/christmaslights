import { useRef, useState } from 'react';
import {
  AlertTriangle,
  Box,
  Braces,
  Check,
  Cpu,
  Download,
  FileCode2,
  FileJson,
  Film,
  Play,
  Plus,
  RotateCw,
  SlidersHorizontal,
  Square,
  Trash2,
  X,
} from 'lucide-react';
import { useMapperStore } from '../store/useMapperStore';
import {
  buildArduinoHeader,
  buildRawJson,
  buildWled2DCylindricalLedmap,
  buildXLights3DModel,
  downloadTextFile,
} from '../lib/exporters';
import { Tooltip } from './Tooltip';
import type { PatternMode, SolveResult, ViewDetections } from '../types';

interface SidebarProps {
  onRun: () => void;
  onRefresh: () => void;
  onCancel: () => void;
  onImportJson: (views: ViewDetections[] | SolveResult) => void;
  onLoadDemo: () => void;
  loadingDemo: boolean;
}

function formatBytes(n: number): string {
  if (n >= 1024 * 1024 * 1024) return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  if (n >= 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(0)} MB`;
  return `${Math.round(n / 1024)} KB`;
}

export function Sidebar({
  onRun,
  onRefresh,
  onCancel,
  onImportJson,
  onLoadDemo,
  loadingDemo,
}: SidebarProps) {
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const jsonInputRef = useRef<HTMLInputElement | null>(null);
  const [showSettings, setShowSettings] = useState(false);

  const videos = useMapperStore((s) => s.videos);
  const activeVideoId = useMapperStore((s) => s.activeVideoId);
  const setActiveVideoId = useMapperStore((s) => s.setActiveVideoId);
  const pattern = useMapperStore((s) => s.pattern);
  const numLeds = useMapperStore((s) => s.numLeds);
  const autoTrim = useMapperStore((s) => s.autoTrim);
  const nominalStepMs = useMapperStore((s) => s.nominalStepMs);
  const phase = useMapperStore((s) => s.phase);
  const statusText = useMapperStore((s) => s.statusText);
  const globalError = useMapperStore((s) => s.globalError);
  const result = useMapperStore((s) => s.result);
  const floorCutoff = useMapperStore((s) => s.floorCutoff);

  const addVideos = useMapperStore((s) => s.addVideos);
  const removeVideo = useMapperStore((s) => s.removeVideo);
  const clearVideos = useMapperStore((s) => s.clearVideos);
  const setPattern = useMapperStore((s) => s.setPattern);
  const setNumLeds = useMapperStore((s) => s.setNumLeds);
  const setAutoTrim = useMapperStore((s) => s.setAutoTrim);
  const setNominalStepMs = useMapperStore((s) => s.setNominalStepMs);

  const busy = phase === 'processing' || phase === 'solving';
  const hasCached = videos.some((v) => v.detections !== null);
  const pendingCount = videos.filter((v) => v.detections === null).length;

  const handleVideoFiles = (list: FileList | null) => {
    if (!list || list.length === 0) return;
    addVideos(Array.from(list));
  };

  const handleJsonFile = async (list: FileList | null) => {
    const file = list?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      const parsed = JSON.parse(text) as ViewDetections[] | SolveResult;
      onImportJson(parsed);
    } catch {
      useMapperStore.getState().setGlobalError(`Invalid JSON file: ${file.name}`);
    }
  };

  return (
    <aside className="sidebar">
      <div className="sidebar-header">
        <div className="brand">
          <span className="brand-dot" />
          <span className="brand-name">TreeMap 3D</span>
        </div>
        <div className="icon-row">
          <button
            className="icon-btn"
            title="Add calibration videos"
            disabled={busy}
            onClick={() => fileInputRef.current?.click()}
          >
            <Plus size={15} />
          </button>
          <button
            className="icon-btn"
            title="Import 2D detections or 3D map JSON"
            disabled={busy}
            onClick={() => jsonInputRef.current?.click()}
          >
            <FileJson size={15} />
          </button>
          <button
            className={`icon-btn ${showSettings ? 'active' : ''}`}
            title="Scan settings"
            onClick={() => setShowSettings((v) => !v)}
          >
            <SlidersHorizontal size={15} />
          </button>
          <button
            className="icon-btn danger"
            title="Clear all"
            disabled={busy || (videos.length === 0 && !result)}
            onClick={clearVideos}
          >
            <Trash2 size={15} />
          </button>
        </div>
        <input
          ref={fileInputRef}
          type="file"
          accept="video/*,.mov,.mp4,.m4v"
          multiple
          hidden
          onChange={(e) => {
            handleVideoFiles(e.target.files);
            e.target.value = '';
          }}
        />
        <input
          ref={jsonInputRef}
          type="file"
          accept=".json,application/json"
          hidden
          onChange={(e) => {
            void handleJsonFile(e.target.files);
            e.target.value = '';
          }}
        />
      </div>

      {showSettings && (
        <div className="settings-panel">
          <div className="field">
            <label htmlFor="pattern-select">Pattern</label>
            <select
              id="pattern-select"
              value={pattern}
              disabled={busy}
              onChange={(e) => setPattern(e.target.value as PatternMode)}
            >
              <option value="sequential_white">Sequential White (1 LED/step)</option>
              <option value="rgb_multiplex">RGB 3x Multiplex (3 LEDs/step)</option>
            </select>
          </div>
          <div className="field-row">
            <div className="field">
              <label htmlFor="led-count">Max LEDs</label>
              <input
                id="led-count"
                type="number"
                min={10}
                max={2000}
                value={numLeds}
                disabled={busy}
                onChange={(e) => setNumLeds(Number(e.target.value))}
              />
            </div>
            <div className="field">
              <label htmlFor="step-ms">Step (ms)</label>
              <input
                id="step-ms"
                type="number"
                step={0.1}
                min={20}
                max={500}
                value={nominalStepMs}
                disabled={busy}
                onChange={(e) => setNominalStepMs(Number(e.target.value))}
              />
            </div>
          </div>
          <label className="checkbox-row">
            <input
              type="checkbox"
              checked={autoTrim}
              disabled={busy}
              onChange={(e) => setAutoTrim(e.target.checked)}
            />
            <span>Auto-trim inactive tail LEDs</span>
          </label>
        </div>
      )}

      <div className="video-section">
        <div className="section-bar">
          <span className="section-label">CLIPS ({videos.length})</span>
          <div className="run-controls">
            {!busy && videos.length > 0 && (
              <Tooltip
                title="Re-run all clips"
                body="Clear cached 2D detections and re-scan every clip from scratch."
              >
                <button
                  className="icon-btn"
                  aria-label="Re-run all clips"
                  onClick={onRefresh}
                >
                  <RotateCw size={13} />
                </button>
              </Tooltip>
            )}
            {busy ? (
              <button className="cancel-btn" title="Cancel processing" onClick={onCancel}>
                <Square size={11} fill="currentColor" />
                <span>Stop</span>
              </button>
            ) : (
              <button
                className="run-btn"
                title={
                  hasCached && pendingCount > 0
                    ? `Process ${pendingCount} new clip(s) and update 3D solve`
                    : hasCached
                      ? 'Re-solve 3D geometry from cached clips'
                      : 'Extract & solve 3D map'
                }
                disabled={videos.length === 0}
                onClick={onRun}
              >
                <Play size={13} />
                <span>
                  {hasCached && pendingCount > 0
                    ? `Add (${pendingCount})`
                    : hasCached
                      ? 'Solve 3D'
                      : 'Map 3D'}
                </span>
              </button>
            )}
          </div>
        </div>

        {busy && statusText && <div className="status-strip">{statusText}</div>}

        <div className="video-list">
          {videos.length === 0 ? (
            <div className="empty-queue-stack">
              <button
                className="empty-queue"
                disabled={busy || loadingDemo}
                onClick={() => fileInputRef.current?.click()}
              >
                <Plus size={16} />
                <span>Add 2–4 videos</span>
              </button>
              <button
                className="demo-queue-btn"
                disabled={busy || loadingDemo}
                onClick={onLoadDemo}
                title="Load 4 real 360p demo clips of a 450-LED tree and run 3D mapping"
              >
                <Film size={14} />
                <span>{loadingDemo ? 'Loading demo...' : 'Try the Demo (4 clips)'}</span>
              </button>
            </div>
          ) : (
            videos.map((v) => (
              <div
                key={v.id}
                className={`video-row status-${v.status} ${v.id === activeVideoId ? 'selected' : ''}`}
                onClick={() => setActiveVideoId(v.id)}
              >
                <div className="video-row-top">
                  <span className="status-led" title={v.status} />
                  <span className="video-name" title={v.name}>
                    {v.name}
                  </span>
                  <span className="video-meta">
                    {v.foundCount !== null ? `${v.foundCount}px` : formatBytes(v.sizeBytes)}
                  </span>
                  <button
                    className="mini-x"
                    title="Remove clip"
                    disabled={busy}
                    onClick={(e) => {
                      e.stopPropagation();
                      removeVideo(v.id);
                    }}
                  >
                    <X size={12} />
                  </button>
                </div>
                {(v.status === 'syncing' || v.status === 'extracting') && (
                  <div className="progress-track">
                    <div className="progress-fill" style={{ width: `${Math.round(v.progress * 100)}%` }} />
                  </div>
                )}
                {v.error && <div className="row-msg err">{v.error}</div>}
                {v.warnings.length > 0 && !v.error && (
                  <div className="row-msg warn">{v.warnings[0]}</div>
                )}
              </div>
            ))
          )}
        </div>
      </div>

      {globalError && (
        <div className="alert-box err">
          <AlertTriangle size={14} />
          <span>{globalError}</span>
        </div>
      )}

      {result && result.ok && (
        <div className="telemetry">
          <div className="section-bar">
            <span className="section-label">SOLVE</span>
            <Tooltip
              title="Solver Tier"
              body={
                result.fallback_tier === 'full_sfm'
                  ? 'Full Structure-from-Motion + global Schur bundle adjustment locked across all camera views.'
                  : result.fallback_tier === 'partial_sfm'
                    ? 'Multi-view 3D bundle adjustment locked on a subset of overlapping views.'
                    : result.fallback_tier === 'relaxed_sfm'
                      ? 'Multi-view 3D solve initialized using relaxed detection thresholds for tough lighting.'
                      : result.fallback_tier === 'ring_ba'
                        ? 'Circular ring camera prior refined with global bundle adjustment.'
                        : 'Single-view 2D front-projection fallback (add 2+ angles for full 3D depth).'
              }
            >
              <span className="tier-pill">
                <Check size={11} />
                {result.fallback_tier}
              </span>
            </Tooltip>
          </div>
          <div className="metrics-grid">
            <Tooltip
              className="metric-tip"
              title="Active LED Count"
              body="Total physical LEDs mapped. When Auto-trim is enabled, silent tail slots past the last detected bulb are trimmed automatically."
            >
              <div className="metric">
                <span className="metric-k">LEDs</span>
                <span className="metric-v">{result.num_leds}</span>
              </div>
            </Tooltip>
            <Tooltip
              className="metric-tip"
              title="Median Reprojection Error"
              body={`Median 2D pixel error (${result.reproj_median_px.toFixed(2)} px, p95 ${result.reproj_p95_px.toFixed(2)} px) across all views. Solved lens: ~${result.equiv_35mm_mm.toFixed(1)} mm equiv.`}
            >
              <div className="metric">
                <span className="metric-k">Reproj</span>
                <span className="metric-v">{result.reproj_median_px.toFixed(2)}px</span>
              </div>
            </Tooltip>
            <Tooltip
              className="metric-tip"
              title="Triangulated LEDs"
              body="LEDs seen from 2 or more camera angles and solved directly in full 3D space."
            >
              <div className="metric">
                <span className="metric-k">Triang</span>
                <span className="metric-v ok">{result.counts.triangulated}</span>
              </div>
            </Tooltip>
            <Tooltip
              className="metric-tip"
              title="Ray-Projected / Interpolated"
              body="Ray: seen from 1 angle and placed along that camera's 3D ray. Int: occluded in all views (or dead) and interpolated along the strand."
            >
              <div className="metric">
                <span className="metric-k">Ray / Int</span>
                <span className="metric-v">
                  {result.counts.single_view_ray} / {result.counts.interpolated}
                </span>
              </div>
            </Tooltip>
          </div>

          {result.warnings.length > 0 && (
            <div className="warnings-list">
              {result.warnings.map((w, idx) => (
                <div key={idx} className="alert-box warn">
                  <AlertTriangle size={13} />
                  <span>{w}</span>
                </div>
              ))}
            </div>
          )}

          <div className="export-bar">
            <button
              className="export-btn"
              title="Download native xLights 3D custom model (.xmodel)"
              onClick={() =>
                downloadTextFile(
                  'treemap_3d.xmodel',
                  buildXLights3DModel(result, { floorCutoff }),
                  'application/xml',
                )
              }
            >
              <Box size={14} />
              <span>xLights</span>
            </button>
            <button
              className="export-btn"
              title="Download official WLED 2D cylindrical ledmap.json"
              onClick={() =>
                downloadTextFile('ledmap.json', buildWled2DCylindricalLedmap(result, floorCutoff))
              }
            >
              <Cpu size={14} />
              <span>WLED 2D</span>
            </button>
            <button
              className="export-btn"
              title="Download Arduino / ESP32 PROGMEM led_coords.h (-127..127 3D)"
              onClick={() => downloadTextFile('led_coords.h', buildArduinoHeader(result), 'text/plain')}
            >
              <FileCode2 size={14} />
              <span>FastLED .h</span>
            </button>
            <button
              className="export-btn"
              title="Download full-precision float 3D coordinates JSON"
              onClick={() => downloadTextFile('led_coords_3d.json', buildRawJson(result))}
            >
              <Braces size={14} />
              <span>3D JSON</span>
            </button>
          </div>
        </div>
      )}

      {!result && (
        <div className="sidebar-footer">
          <Download size={12} />
          <span>Local WASM • zero upload</span>
        </div>
      )}
    </aside>
  );
}
