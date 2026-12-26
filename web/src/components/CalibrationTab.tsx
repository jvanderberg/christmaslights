import { useState } from 'react';
import { Check, Copy, Download, Film } from 'lucide-react';
import { useMapperStore } from '../store/useMapperStore';
import { buildCalibrationFastLed, buildCalibrationWledDdp } from '../lib/sequenceCodegen';
import { downloadTextFile } from '../lib/exporters';
import type { PatternMode } from '../types';

type CalibTarget = 'fastled' | 'wled_ddp';

interface CalibrationTabProps {
  onLoadDemo: () => void;
  loadingDemo: boolean;
}

export function CalibrationTab({ onLoadDemo, loadingDemo }: CalibrationTabProps) {
  const pattern = useMapperStore((s) => s.pattern);
  const numLeds = useMapperStore((s) => s.numLeds);
  const nominalStepMs = useMapperStore((s) => s.nominalStepMs);
  const phase = useMapperStore((s) => s.phase);
  const setPattern = useMapperStore((s) => s.setPattern);
  const setNumLeds = useMapperStore((s) => s.setNumLeds);
  const setNominalStepMs = useMapperStore((s) => s.setNominalStepMs);

  const [target, setTarget] = useState<CalibTarget>('fastled');
  const [copied, setCopied] = useState(false);

  const busy = phase === 'processing' || phase === 'solving';
  const slots = pattern === 'rgb_multiplex' ? Math.ceil(numLeds / 3) : numLeds;
  const sweepSec = ((slots * nominalStepMs) / 1000).toFixed(1);

  const code =
    target === 'fastled'
      ? buildCalibrationFastLed(pattern, numLeds, nominalStepMs)
      : buildCalibrationWledDdp(pattern, numLeds, nominalStepMs);

  const handleCopy = () => {
    void navigator.clipboard.writeText(code).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    });
  };

  const handleDownload = () => {
    if (target === 'fastled') {
      downloadTextFile('calibrate_tree.ino', code, 'text/plain');
    } else {
      downloadTextFile('calibrate_wled_ddp.py', code, 'text/x-python');
    }
  };

  return (
    <div className="tab-page">
      <div className="demo-banner">
        <div className="demo-banner-copy">
          <strong>No tree filmed yet?</strong> Try the full 2D-to-3D pipeline right now with 4 real demo clips of a
          450-LED tree (11 MB, runs locally in your browser).
        </div>
        <button
          className="demo-pill-btn"
          disabled={busy || loadingDemo}
          onClick={onLoadDemo}
        >
          <Film size={13} />
          <span>{loadingDemo ? 'Loading demo...' : 'Try the Demo'}</span>
        </button>
      </div>

      <div className="tab-grid">
        <section className="tab-card">
          <div className="tab-card-head">
            <span className="guide-label">SYNC TIMELINE</span>
            <div className="inline-fields">
              <select
                className="compact-select"
                value={pattern}
                disabled={busy}
                onChange={(e) => setPattern(e.target.value as PatternMode)}
              >
                <option value="sequential_white">Sequential White (1×)</option>
                <option value="rgb_multiplex">RGB 3× Multiplex</option>
              </select>
              <label className="inline-num">
                <span>LEDs</span>
                <input
                  type="number"
                  min={10}
                  max={2000}
                  value={numLeds}
                  disabled={busy}
                  onChange={(e) => setNumLeds(Number(e.target.value))}
                />
              </label>
              <label className="inline-num">
                <span>Step ms</span>
                <input
                  type="number"
                  step={0.1}
                  min={20}
                  max={500}
                  value={nominalStepMs}
                  disabled={busy}
                  onChange={(e) => setNominalStepMs(Number(e.target.value))}
                />
              </label>
            </div>
          </div>

          <div className="timeline-bar">
            <div className="tl-seg tl-g">
              <span>GREEN</span>
              <small>1.0s</small>
            </div>
            <div className="tl-seg tl-dark">
              <span>DARK</span>
              <small>0.5s</small>
            </div>
            <div className="tl-seg tl-sweep">
              <span>
                SWEEP • {slots} slots × {nominalStepMs.toFixed(0)}ms
              </span>
              <small>{sweepSec}s</small>
            </div>
            <div className="tl-seg tl-dark">
              <span>DARK</span>
              <small>0.5s</small>
            </div>
            <div className="tl-seg tl-b">
              <span>BLUE</span>
              <small>1.0s</small>
            </div>
          </div>

          <ul className="guide-list">
            <li>
              Record <strong>3–4 stationary clips</strong> spaced roughly 90° apart around the tree. Any frame rate
              (15–240 fps or VFR phone video) works automatically.
            </li>
            <li>
              Prop or tripod the camera so it stays still during each sweep, keeping the full tree and both{' '}
              <strong>Green</strong> (start) and <strong>Blue</strong> (end) sync flashes in frame.
            </li>
            <li>
              Set <code>Max LEDs</code> equal to or slightly above your physical count — <strong>Auto-trim</strong>{' '}
              automatically trims silent tail slots.
            </li>
            <li>
              Dim room light gives the highest triangulation rate, though bright windows, auto-exposure drift, and floor
              reflections are handled automatically.
            </li>
          </ul>
        </section>

        <section className="tab-card code-card">
          <div className="guide-code-bar">
            <div className="guide-tabs">
              <button
                className={`guide-tab ${target === 'fastled' ? 'active' : ''}`}
                onClick={() => setTarget('fastled')}
              >
                Arduino / ESP32 (FastLED)
              </button>
              <button
                className={`guide-tab ${target === 'wled_ddp' ? 'active' : ''}`}
                onClick={() => setTarget('wled_ddp')}
              >
                WLED / MoonModules (Wi-Fi DDP)
              </button>
            </div>
            <div className="icon-row">
              <button className="icon-btn" title="Copy code" onClick={handleCopy}>
                {copied ? <Check size={14} /> : <Copy size={14} />}
              </button>
              <button className="icon-btn" title="Download file" onClick={handleDownload}>
                <Download size={14} />
              </button>
            </div>
          </div>

          <pre className="guide-code full">
            <code>{code}</code>
          </pre>
        </section>
      </div>
    </div>
  );
}
