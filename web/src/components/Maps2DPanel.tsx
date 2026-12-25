import { useEffect, useRef, useState } from 'react';
import { Image, ImageOff } from 'lucide-react';
import { useMapperStore } from '../store/useMapperStore';
import { Tooltip } from './Tooltip';
import type { SyncSample, VideoItem } from '../types';

/**
 * Large, single-clip 2D LED mapping scatter plot with optional dimmed live
 * video frame backdrop underneath, crisp strand wire, strict/weak dots,
 * scan reticle, and full per-clip telemetry stats.
 */
function Map2DPlot({
  video,
  maxLeds,
  showVideo,
}: {
  video: VideoItem;
  maxLeds: number;
  showVideo: boolean;
}) {
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [box, setBox] = useState<{ w: number; h: number }>({ w: 420, h: 560 });

  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      setBox({ w: Math.max(120, el.clientWidth), h: Math.max(120, el.clientHeight) });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    const { w, h } = box;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

    // Dark CAD canvas background
    ctx.fillStyle = '#090a0d';
    ctx.fillRect(0, 0, w, h);

    // Fit aspect-correct [0..1] x [0..1] camera frame cleanly inside the pane
    const pad = 18;
    const availW = Math.max(40, w - pad * 2);
    const availH = Math.max(40, h - pad * 2);
    const aspect = video.aspect || 9 / 16;
    let plotW = availW;
    let plotH = plotW / aspect;
    if (plotH > availH) {
      plotH = availH;
      plotW = plotH * aspect;
    }
    const ox = (w - plotW) / 2;
    const oy = (h - plotH) / 2;

    // Plot box + optional dimmed live video frame + 8x8 subtle grid
    ctx.fillStyle = '#0d0f14';
    ctx.fillRect(ox, oy, plotW, plotH);

    if (showVideo && video.previewFrame) {
      ctx.save();
      ctx.globalAlpha = 0.45;
      ctx.drawImage(video.previewFrame, ox, oy, plotW, plotH);
      ctx.restore();
    }

    ctx.strokeStyle = showVideo && video.previewFrame ? 'rgba(255, 255, 255, 0.08)' : '#171b24';
    ctx.lineWidth = 1;
    ctx.beginPath();
    for (let g = 1; g < 8; g++) {
      const gx = ox + (plotW * g) / 8;
      ctx.moveTo(gx, oy);
      ctx.lineTo(gx, oy + plotH);
      const gy = oy + (plotH * g) / 8;
      ctx.moveTo(ox, gy);
      ctx.lineTo(ox + plotW, gy);
    }
    ctx.stroke();

    // Center crosshair
    ctx.strokeStyle = showVideo && video.previewFrame ? 'rgba(255, 255, 255, 0.14)' : '#222836';
    ctx.beginPath();
    ctx.moveTo(ox + plotW / 2, oy);
    ctx.lineTo(ox + plotW / 2, oy + plotH);
    ctx.moveTo(ox, oy + plotH / 2);
    ctx.lineTo(ox + plotW, oy + plotH / 2);
    ctx.stroke();

    ctx.strokeStyle = '#2a303e';
    ctx.strokeRect(ox + 0.5, oy + 0.5, plotW - 1, plotH - 1);

    const pts = video.livePoints;
    if (pts.length === 0) {
      const syncPct = Math.max(0, Math.min(100, Math.round(((video.progress - 0.05) / 0.35) * 100)));
      const msg =
        video.status === 'syncing'
          ? `SCANNING SYNC FLASHES • ${syncPct}%`
          : video.status === 'extracting'
            ? `EXTRACTING LEDS • ${Math.round(video.progress * 100)}%`
            : video.status === 'error'
              ? 'DECODE / SYNC FAILED'
              : video.status === 'queued'
                ? 'QUEUED'
                : 'NO DETECTIONS';
      ctx.font = '12px ui-monospace, SFMono-Regular, Menlo, monospace';
      ctx.textAlign = 'center';
      if (showVideo && video.previewFrame) {
        const tw = ctx.measureText(msg).width;
        ctx.fillStyle = 'rgba(9, 10, 13, 0.72)';
        ctx.fillRect(w / 2 - tw / 2 - 10, oy + plotH - 34, tw + 20, 22);
        ctx.fillStyle = '#d4d8e2';
        ctx.fillText(msg, w / 2, oy + plotH - 19);
      } else {
        ctx.fillStyle = '#5c6478';
        ctx.fillText(msg, w / 2, h / 2);
      }
      return;
    }

    // Connecting strand wire between consecutive detected LEDs
    ctx.strokeStyle = showVideo && video.previewFrame ? 'rgba(255, 255, 255, 0.36)' : 'rgba(255, 255, 255, 0.22)';
    ctx.lineWidth = 1.1;
    ctx.beginPath();
    let prevLed = -10;
    for (let i = 0; i < pts.length; i++) {
      const p = pts[i]!;
      const x = ox + p[1] * plotW;
      const y = oy + p[2] * plotH;
      if (p[0] === prevLed + 1) {
        ctx.lineTo(x, y);
      } else {
        ctx.moveTo(x, y);
      }
      prevLed = p[0];
    }
    ctx.stroke();

    const rStrict = Math.max(2.6, Math.min(4.6, plotH / 135));
    const rWeak = rStrict * 0.68;

    for (let i = 0; i < pts.length; i++) {
      const p = pts[i]!;
      const x = ox + p[1] * plotW;
      const y = oy + p[2] * plotH;
      const strict = p[3] === 2;
      ctx.fillStyle = strict ? '#38c976' : 'rgba(229, 169, 60, 0.72)';
      ctx.beginPath();
      ctx.arc(x, y, strict ? rStrict : rWeak, 0, Math.PI * 2);
      ctx.fill();
    }

    // Active live scan reticle on latest LED
    if (video.status === 'extracting' && pts.length > 0) {
      const last = pts[pts.length - 1]!;
      const lx = ox + last[1] * plotW;
      const ly = oy + last[2] * plotH;
      ctx.strokeStyle = '#ffffff';
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.arc(lx, ly, rStrict * 3.2, 0, Math.PI * 2);
      ctx.stroke();
      ctx.fillStyle = '#ffffff';
      ctx.beginPath();
      ctx.arc(lx, ly, rStrict * 1.15, 0, Math.PI * 2);
      ctx.fill();
    }

    // Corner telemetry pill inside plot frame
    const pct = Math.round(((video.foundCount ?? 0) / Math.max(1, maxLeds)) * 100);
    const label = `strict ${video.foundCount ?? 0} (${pct}%)  weak ${video.weakCount}`;
    ctx.font = '10.5px ui-monospace, SFMono-Regular, Menlo, monospace';
    ctx.textAlign = 'left';
    if (showVideo && video.previewFrame) {
      const tw = ctx.measureText(label).width;
      ctx.fillStyle = 'rgba(9, 10, 13, 0.68)';
      ctx.fillRect(ox + 4, oy + plotH - 22, tw + 10, 18);
      ctx.fillStyle = '#d4d8e2';
      ctx.fillText(label, ox + 9, oy + plotH - 9);
    } else {
      ctx.fillStyle = 'rgba(139, 145, 160, 0.85)';
      ctx.fillText(label, ox + 8, oy + plotH - 8);
    }
  }, [
    box,
    video.livePoints,
    video.previewFrame,
    video.status,
    video.progress,
    video.aspect,
    video.foundCount,
    video.weakCount,
    maxLeds,
    showVideo,
  ]);

  return (
    <div ref={wrapRef} className="map2d-canvas-wrap">
      <canvas ref={canvasRef} className="map2d-canvas" />
    </div>
  );
}

function SyncTraceStrip({
  samples,
  syncWindow,
}: {
  samples: SyncSample[];
  syncWindow: [number, number] | null;
}) {
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [w, setW] = useState(360);
  const h = 44;

  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setW(Math.max(100, el.clientWidth)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);

    if (samples.length < 2) return;
    const tMin = samples[0]![0];
    const tSpan = Math.max(1, samples[samples.length - 1]![0] - tMin);

    if (syncWindow) {
      const x0 = Math.max(0, ((syncWindow[0] - tMin) / tSpan) * w);
      const x1 = Math.min(w, ((syncWindow[1] - tMin) / tSpan) * w);
      ctx.fillStyle = 'rgba(56, 201, 118, 0.14)';
      ctx.fillRect(x0, 0, Math.max(2, x1 - x0), h);
      ctx.strokeStyle = 'rgba(56, 201, 118, 0.5)';
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(x0, 0);
      ctx.lineTo(x0, h);
      ctx.moveTo(x1, 0);
      ctx.lineTo(x1, h);
      ctx.stroke();
    }

    const gs = samples.map((s) => s[1]);
    const bs = samples.map((s) => s[2]);
    const gMed = [...gs].sort((a, b) => a - b)[Math.floor(gs.length / 2)] ?? 0;
    const bMed = [...bs].sort((a, b) => a - b)[Math.floor(bs.length / 2)] ?? 0;
    let peak = 4;
    for (let i = 0; i < samples.length; i++) {
      peak = Math.max(peak, gs[i]! - gMed, bs[i]! - bMed);
    }

    const draw = (vals: number[], med: number, color: string) => {
      ctx.strokeStyle = color;
      ctx.lineWidth = 1.4;
      ctx.beginPath();
      for (let i = 0; i < samples.length; i++) {
        const x = ((samples[i]![0] - tMin) / tSpan) * w;
        const v = Math.max(0, (vals[i]! - med) / peak);
        const y = h - 4 - v * (h - 10);
        if (i === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
      }
      ctx.stroke();
    };
    draw(gs, gMed, '#38c976');
    draw(bs, bMed, '#4da3ff');
  }, [samples, syncWindow, w]);

  return (
    <div ref={wrapRef} className="sync-strip tall">
      <canvas ref={canvasRef} style={{ width: w, height: h, display: 'block' }} />
    </div>
  );
}

/**
 * Single LARGE 2D mapping view for the currently importing (or selected) clip,
 * with full live telemetry stats and green/blue sync trace.
 */
export function Maps2DPanel() {
  const videos = useMapperStore((s) => s.videos);
  const numLeds = useMapperStore((s) => s.numLeds);
  const activeVideoId = useMapperStore((s) => s.activeVideoId);
  const result = useMapperStore((s) => s.result);
  const show2DVideo = useMapperStore((s) => s.show2DVideo);
  const toggle2DVideo = useMapperStore((s) => s.toggle2DVideo);

  if (videos.length === 0) {
    return (
      <div className="maps2d-empty">
        <span>2D strand map appears here during import</span>
      </div>
    );
  }

  const activeIdx = Math.max(
    0,
    videos.findIndex((v) => v.id === activeVideoId),
  );
  const v = videos[activeIdx] ?? videos[0]!;
  const cam = result?.cameras.find((c) => c.index === activeIdx);

  const syncPct = Math.max(0, Math.min(100, Math.round(((v.progress - 0.05) / 0.35) * 100)));
  const statusLabel =
    v.status === 'syncing'
      ? `SYNC ${syncPct}%`
      : v.status === 'extracting'
        ? `SWEEP • LED ${v.currentLed ?? 0}/${numLeds}`
        : v.status === 'done'
          ? 'DONE'
          : v.status === 'warning'
            ? 'WARN'
            : v.status === 'error'
              ? 'ERROR'
              : 'QUEUED';

  return (
    <div className={`map2d-single status-${v.status}`}>
      <div className="map2d-header">
        <span className="status-led" />
        <span className="map2d-name" title={v.name}>
          {v.name}
        </span>
        <span className="map2d-idx">
          {activeIdx + 1}/{videos.length}
        </span>
        <span className="map2d-phase">{statusLabel}</span>
        <button
          className={`icon-btn tiny ${show2DVideo ? 'active' : ''}`}
          title={show2DVideo ? 'Hide video frame backdrop' : 'Show video frame backdrop'}
          onClick={toggle2DVideo}
        >
          {show2DVideo ? <Image size={12} /> : <ImageOff size={12} />}
        </button>
      </div>

      <Map2DPlot video={v} maxLeds={numLeds} showVideo={show2DVideo} />

      <div className="map2d-stats-grid">
        <Tooltip
          className="stat-cell-tip"
          title="Strict Detections"
          body="High-confidence LED hits passing adaptive pulse brightness, SNR, point compactness, frame stability, and single-string continuity checks."
        >
          <div className="stat-cell">
            <span className="stat-k">Strict</span>
            <span className="stat-v ok">{v.foundCount ?? 0}</span>
          </div>
        </Tooltip>
        <Tooltip
          className="stat-cell-tip"
          title="Weak Candidates"
          body="Lower-confidence detections (dim or partially behind needles) held in reserve for multi-view epipolar rescue if another camera confirms them."
        >
          <div className="stat-cell">
            <span className="stat-k">Weak</span>
            <span className="stat-v warn">{v.weakCount}</span>
          </div>
        </Tooltip>
        <Tooltip
          className="stat-cell-tip"
          title="Measured Step Interval"
          body="Actual milliseconds per LED slot measured from this clip's Green-to-Blue sync flash duration (auto-corrects clock drift)."
        >
          <div className="stat-cell">
            <span className="stat-k">Step</span>
            <span className="stat-v">{v.syncStepMs ? `${v.syncStepMs.toFixed(1)}ms` : '—'}</span>
          </div>
        </Tooltip>
        <Tooltip
          className="stat-cell-tip"
          title="Sync Sweep Window"
          body="Video timestamp range (seconds) locked between the Green start sync flash and Blue end sync flash."
        >
          <div className="stat-cell">
            <span className="stat-k">Sync</span>
            <span className="stat-v">
              {v.syncWindow
                ? `${v.syncWindow[0].toFixed(1)}–${v.syncWindow[1].toFixed(1)}s`
                : v.syncMode ?? '—'}
            </span>
          </div>
        </Tooltip>
        {cam && cam.active && (
          <>
            <Tooltip
              className="stat-cell-tip"
              title="Solved Camera Azimuth"
              body="Estimated horizontal camera angle around the tree relative to camera 0 (solved automatically from LED geometry)."
            >
              <div className="stat-cell">
                <span className="stat-k">Azimuth</span>
                <span className="stat-v">
                  {cam.azimuth_deg > 0 ? `+${cam.azimuth_deg}` : cam.azimuth_deg}°
                </span>
              </div>
            </Tooltip>
            <Tooltip
              className="stat-cell-tip"
              title="View Reprojection Error"
              body={`Median 2D pixel distance between this clip's observed LEDs and the projected 3D solution (${cam.used_leds} LEDs used).`}
            >
              <div className="stat-cell">
                <span className="stat-k">Reproj</span>
                <span className="stat-v ok">{cam.median_err_px.toFixed(2)}px</span>
              </div>
            </Tooltip>
          </>
        )}
      </div>

      <Tooltip
        className="sync-strip-tip"
        title="Green / Blue Sync Flash Signal"
        body="Full-frame Green (start) and Blue (end) chromatic excess across the video timeline. The shaded green band marks the locked LED sweep window."
      >
        <div className="sync-strip-box">
          <div className="sync-strip-legend">
            <span className="leg-g">G {v.greenPeak !== null ? v.greenPeak.toFixed(1) : ''}</span>
            <span className="leg-b">B {v.bluePeak !== null ? v.bluePeak.toFixed(1) : ''}</span>
            <span className="leg-note">
              {v.syncWindow ? 'sync locked' : v.status === 'syncing' ? 'scanning flashes...' : ''}
            </span>
          </div>
          <SyncTraceStrip samples={v.syncTrace} syncWindow={v.syncWindow} />
        </div>
      </Tooltip>

      {(v.status === 'syncing' || v.status === 'extracting') && (
        <div className="preview-progress">
          <div className="preview-progress-bar" style={{ width: `${Math.round(v.progress * 100)}%` }} />
        </div>
      )}
    </div>
  );
}
