import { useEffect } from 'react';
import { X } from 'lucide-react';
import type { WorkspaceTab } from '../types';

interface IntroModalProps {
  open: boolean;
  onClose: () => void;
  onJumpTab: (tab: WorkspaceTab) => void;
}

export function IntroModal({ open, onClose, onJumpTab }: IntroModalProps) {
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  if (!open) return null;

  return (
    <div className="guide-backdrop" onClick={onClose}>
      <div className="intro-modal" onClick={(e) => e.stopPropagation()}>
        <div className="guide-header">
          <div className="brand">
            <span className="brand-dot" />
            <span className="guide-title">TreeMap 3D — How It Works</span>
          </div>
          <button className="icon-btn" title="Close" onClick={onClose}>
            <X size={15} />
          </button>
        </div>

        <div className="intro-body">
          <p className="intro-lead">
            Reconstruct the true 3D <code>(x, y, z)</code> position of every LED on a randomly draped string from
            ordinary phone videos. All video decoding and 3D bundle adjustment run locally in your browser via WebCodecs
            + Rust/WASM — zero uploads.
          </p>

          <div className="intro-steps">
            <div className="intro-step">
              <span className="step-num">1</span>
              <div className="step-copy">
                <div className="step-title">Run the calibration sequence</div>
                <div className="step-desc">
                  Open the <strong>Calibration</strong> tab for ready-to-run Arduino/ESP32 (FastLED) or WLED Wi-Fi DDP
                  code. It flashes all-Green (start sync), lights each LED in order, then flashes all-Blue (end sync).
                </div>
              </div>
            </div>

            <div className="intro-step">
              <span className="step-num">2</span>
              <div className="step-copy">
                <div className="step-title">Film 3–4 stationary angles</div>
                <div className="step-desc">
                  Prop or tripod a phone roughly 90° apart around the tree and record one full Green-to-Blue sweep per
                  angle. Any frame rate (15–240 fps, VFR) works; tough room lighting and occluded bulbs are handled
                  automatically.
                </div>
              </div>
            </div>

            <div className="intro-step">
              <span className="step-num">3</span>
              <div className="step-copy">
                <div className="step-title">Extract 2D &amp; solve 3D</div>
                <div className="step-desc">
                  Drop the clips into <strong>Mapper</strong> and click <strong>Map 3D</strong>. Watch each view lock
                  onto individual LEDs in 2D while multi-view triangulation and bundle adjustment solve camera poses and
                  3D bulb coordinates side-by-side.
                </div>
              </div>
            </div>

            <div className="intro-step">
              <span className="step-num">4</span>
              <div className="step-copy">
                <div className="step-title">Generate show code or maps</div>
                <div className="step-desc">
                  Preview 3D effects live, then open <strong>Sequences</strong> to export standalone{' '}
                  <strong>FastLED (.ino + led_coords.h)</strong>, a <strong>WLED Live 3D DDP (.py)</strong> streamer,
                  or an official <strong>WLED 2D cylindrical ledmap.json</strong>.
                </div>
              </div>
            </div>
          </div>

          <div className="intro-footer">
            <button
              className="mini-text-btn"
              onClick={() => {
                onClose();
                onJumpTab('calibration');
              }}
            >
              Open Calibration
            </button>
            <button className="run-btn" onClick={onClose}>
              Start
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
