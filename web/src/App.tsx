import { useCallback, useEffect, useRef, useState } from 'react';
import { Aperture, Box, Code2, Columns2, Film, Grid2x2, HelpCircle, Upload } from 'lucide-react';
import { Sidebar } from './components/Sidebar';
import { TreeViewport } from './components/TreeViewport';
import { Maps2DPanel } from './components/Maps2DPanel';
import { ViewportDock } from './components/ViewportDock';
import { CalibrationTab } from './components/CalibrationTab';
import { SequencesTab } from './components/SequencesTab';
import { IntroModal } from './components/IntroModal';
import { Tooltip } from './components/Tooltip';
import { useMapperStore } from './store/useMapperStore';
import type { SolveResult, ViewDetections } from './types';
import type { WorkerEvent, WorkerRequest } from './workers/mapper.worker';

const INTRO_STORAGE_KEY = 'treemap3d_intro_seen_v1';

export function App() {
  const workerRef = useRef<Worker | null>(null);
  const [dragging, setDragging] = useState(false);
  const [showIntro, setShowIntro] = useState<boolean>(() => {
    try {
      return window.localStorage.getItem(INTRO_STORAGE_KEY) !== '1';
    } catch {
      return false;
    }
  });

  const closeIntro = useCallback(() => {
    setShowIntro(false);
    try {
      window.localStorage.setItem(INTRO_STORAGE_KEY, '1');
    } catch {
      // ignore storage errors
    }
  }, []);

  const result = useMapperStore((s) => s.result);
  const isProvisional = useMapperStore((s) => s.isProvisional);
  const provisionalLabel = useMapperStore((s) => s.provisionalLabel);
  const videos = useMapperStore((s) => s.videos);
  const phase = useMapperStore((s) => s.phase);
  const layout = useMapperStore((s) => s.layout);
  const activeTab = useMapperStore((s) => s.activeTab);
  const setLayout = useMapperStore((s) => s.setLayout);
  const setActiveTab = useMapperStore((s) => s.setActiveTab);
  const addVideos = useMapperStore((s) => s.addVideos);

  const spawnWorker = useCallback((): Worker => {
    if (workerRef.current) {
      workerRef.current.terminate();
      workerRef.current = null;
    }
    const worker = new Worker(new URL('./workers/mapper.worker.ts', import.meta.url), {
      type: 'module',
    });
    worker.onerror = (err) => {
      const store = useMapperStore.getState();
      store.setPhase('error', '');
      store.setGlobalError(`Worker error: ${err.message || 'failed to load worker module'}`);
    };
    worker.onmessageerror = () => {
      const store = useMapperStore.getState();
      store.setPhase('error', '');
      store.setGlobalError('Worker message serialization error.');
    };
    worker.onmessage = (ev: MessageEvent<WorkerEvent>) => {
      const msg = ev.data;
      const store = useMapperStore.getState();
      if (msg.type === 'phase') {
        store.setPhase(msg.phase, msg.statusText);
        if (msg.activeVideoId !== undefined) {
          store.setActiveVideoId(msg.activeVideoId);
        }
      } else if (msg.type === 'video_meta') {
        store.updateVideo(msg.id, { aspect: msg.aspect });
      } else if (msg.type === 'video_frame') {
        store.setVideoFrame(msg.id, msg.bitmap);
      } else if (msg.type === 'video_sync_trace') {
        store.appendSyncSamples(msg.id, msg.samples);
      } else if (msg.type === 'video_sync_locked') {
        store.updateVideo(msg.id, {
          syncWindow: msg.window,
          syncMode: msg.syncMode,
          syncStepMs: msg.stepMs,
          greenPeak: msg.greenPeak,
          bluePeak: msg.bluePeak,
          warnings: msg.warnings,
        });
      } else if (msg.type === 'video_points') {
        store.appendVideoPoints(msg.id, msg.points, msg.foundCount, msg.weakCount);
      } else if (msg.type === 'video_update') {
        let cleanedLive:
          | { livePoints: [number, number, number, 0 | 1 | 2][]; foundCount: number; weakCount: number }
          | undefined;
        if (msg.detections) {
          const dets = msg.detections;
          const dw = Math.max(1, dets.width);
          const dh = Math.max(1, dets.height);
          const pts: [number, number, number, 0 | 1 | 2][] = [];
          let sc = 0;
          let wc = 0;
          for (const d of dets.detections) {
            if (d.valid) {
              pts.push([d.led, Math.round((d.u / dw) * 10000) / 10000, Math.round((d.v / dh) * 10000) / 10000, 2]);
              sc++;
            } else if (d.peak >= 10 && d.snr >= 1.7 && d.spread <= 10) {
              pts.push([d.led, Math.round((d.u / dw) * 10000) / 10000, Math.round((d.v / dh) * 10000) / 10000, 1]);
              wc++;
            }
          }
          cleanedLive = { livePoints: pts, foundCount: sc, weakCount: wc };
        }
        store.updateVideo(msg.id, {
          status: msg.status,
          progress: msg.progress,
          ...(msg.foundCount !== undefined ? { foundCount: msg.foundCount } : {}),
          ...(msg.weakCount !== undefined ? { weakCount: msg.weakCount } : {}),
          ...(msg.syncMode !== undefined ? { syncMode: msg.syncMode } : {}),
          ...(msg.warnings !== undefined ? { warnings: msg.warnings } : {}),
          ...(msg.error !== undefined ? { error: msg.error } : {}),
          ...(msg.detections !== undefined ? { detections: msg.detections } : {}),
          ...(cleanedLive ?? {}),
        });
      } else if (msg.type === 'provisional') {
        if (msg.result.ok) {
          store.setResult(msg.result, true, msg.label);
        }
      } else if (msg.type === 'complete') {
        if (msg.result.ok) {
          store.setResult(msg.result, false, null);
          store.setPhase('ready', `${msg.result.num_leds} LEDs`);
          store.setGlobalError(null);
        } else {
          store.setPhase('error', '');
          store.setGlobalError(msg.result.error ?? '3D reconstruction failed.');
        }
      } else if (msg.type === 'fatal') {
        store.setPhase('error', '');
        store.setGlobalError(msg.error);
      }
    };
    workerRef.current = worker;
    return worker;
  }, []);

  useEffect(() => {
    return () => {
      workerRef.current?.terminate();
      workerRef.current = null;
    };
  }, []);

  const handleCancel = useCallback(() => {
    if (workerRef.current) {
      workerRef.current.terminate();
      workerRef.current = null;
    }
    const st = useMapperStore.getState();
    for (const v of st.videos) {
      if (v.status === 'syncing' || v.status === 'extracting') {
        st.updateVideo(v.id, { status: 'queued', progress: 0 });
      }
    }
    st.setPhase(st.result ? 'ready' : 'idle', 'Cancelled');
  }, []);

  const runPipeline = useCallback(
    (forceRescan: boolean) => {
      const st = useMapperStore.getState();
      if (st.videos.length === 0) return;
      const worker = spawnWorker();
      st.setGlobalError(null);

      // Only clear clips that need extraction (or all clips on Refresh)
      const firstPending = forceRescan
        ? st.videos[0]
        : (st.videos.find((v) => v.detections === null) ?? st.videos[0]);

      if (forceRescan) {
        st.setResult(null, false, null);
      }
      st.setActiveVideoId(firstPending?.id ?? null);
      st.setActiveTab('mapper');
      st.setLayout('split');
      st.setPhase('processing', forceRescan ? 'Re-scanning all clips...' : 'Starting...');

      for (const v of st.videos) {
        const reuse = !forceRescan && v.detections !== null;
        if (!reuse) {
          st.setVideoFrame(v.id, null);
          st.updateVideo(v.id, {
            status: 'queued',
            progress: 0,
            foundCount: null,
            weakCount: 0,
            syncStepMs: null,
            greenPeak: null,
            bluePeak: null,
            error: null,
            warnings: [],
            detections: null,
            livePoints: [],
            currentLed: null,
            syncTrace: [],
            syncWindow: null,
          });
        }
      }

      const fresh = useMapperStore.getState();
      const req: WorkerRequest = {
        type: 'run',
        videos: fresh.videos.map((v) => ({
          id: v.id,
          file: v.file,
          name: v.name,
          cached: forceRescan ? null : v.detections,
        })),
        pattern: fresh.pattern,
        numLeds: fresh.numLeds,
        autoTrim: fresh.autoTrim,
        nominalStepMs: fresh.nominalStepMs,
      };
      worker.postMessage(req);
    },
    [spawnWorker],
  );

  const handleRun = useCallback(() => runPipeline(false), [runPipeline]);
  const handleRefresh = useCallback(() => runPipeline(true), [runPipeline]);

  const [loadingDemo, setLoadingDemo] = useState(false);

  const handleLoadDemo = useCallback(async () => {
    if (loadingDemo) return;
    const st = useMapperStore.getState();
    if (st.phase === 'processing' || st.phase === 'solving') return;

    setLoadingDemo(true);
    closeIntro();
    st.setActiveTab('mapper');
    st.setGlobalError(null);
    st.setPhase('processing', 'Loading 4 demo clips...');

    const demoSpecs = [
      { file: 'tree_angle_1_front.mp4', label: 'tree_angle_1_front.mp4' },
      { file: 'tree_angle_2_right.mp4', label: 'tree_angle_2_right.mp4' },
      { file: 'tree_angle_3_back.mp4', label: 'tree_angle_3_back.mp4' },
      { file: 'tree_angle_4_left.mp4', label: 'tree_angle_4_left.mp4' },
    ];
    const base = import.meta.env.BASE_URL;

    try {
      const files = await Promise.all(
        demoSpecs.map(async (spec) => {
          const resp = await fetch(`${base}demo/${spec.file}`);
          if (!resp.ok) {
            throw new Error(`Failed to fetch demo clip ${spec.label} (HTTP ${resp.status})`);
          }
          const blob = await resp.blob();
          return new File([blob], spec.label, { type: 'video/mp4' });
        }),
      );

      const store = useMapperStore.getState();
      store.clearVideos();
      store.setPattern('sequential_white');
      store.setNumLeds(500);
      store.setNominalStepMs(120);
      store.setAutoTrim(true);
      store.addVideos(files);
      setLoadingDemo(false);
      runPipeline(true);
    } catch (err) {
      setLoadingDemo(false);
      const store = useMapperStore.getState();
      store.setPhase('error', '');
      store.setGlobalError(err instanceof Error ? err.message : 'Could not load demo clips.');
    }
  }, [loadingDemo, closeIntro, runPipeline]);

  const handleImportJson = useCallback((parsed: ViewDetections[] | SolveResult) => {
    const st = useMapperStore.getState();
    st.setGlobalError(null);
    if (Array.isArray(parsed)) {
      const worker = spawnWorker();
      st.setPhase('solving', 'Solving imported 2D detections...');
      const req: WorkerRequest = {
        type: 'solve_only',
        views: parsed,
        autoTrim: st.autoTrim,
        overrideNumLeds: null,
      };
      worker.postMessage(req);
    } else if (parsed && Array.isArray(parsed.leds)) {
      const normalized: SolveResult = {
        ok: true,
        error: null,
        warnings: parsed.warnings ?? [],
        fallback_tier: parsed.fallback_tier ?? 'imported',
        num_leds: parsed.num_leds ?? parsed.leds.length,
        focal_length_px: parsed.focal_length_px ?? 0,
        equiv_35mm_mm: parsed.equiv_35mm_mm ?? 0,
        reproj_median_px: parsed.reproj_median_px ?? 0,
        reproj_p95_px: parsed.reproj_p95_px ?? 0,
        counts: parsed.counts ?? {
          triangulated: parsed.leds.filter((l) => l.source?.startsWith('triangulated')).length,
          single_view_ray: parsed.leds.filter((l) => l.source === 'single_view_ray').length,
          interpolated: parsed.leds.filter((l) => l.source === 'interpolated').length,
        },
        cameras: (parsed.cameras ?? []).map((c, idx) => ({
          index: c.index ?? idx,
          name: c.name ?? `Cam ${idx}`,
          pos: c.pos,
          azimuth_deg: c.azimuth_deg ?? 0,
          used_leds: c.used_leds ?? 0,
          median_err_px: c.median_err_px ?? 0,
          active: c.active ?? true,
        })),
        leds: parsed.leds.map((l, idx) => {
          const ang = Math.atan2(l.y, l.x);
          const a8 = Math.round(((ang + Math.PI) / (2 * Math.PI)) * 255) & 0xff;
          const h8 = Math.max(0, Math.min(255, Math.round(((l.z + 0.65) / 1.6) * 255)));
          const r8 = Math.max(0, Math.min(255, Math.round(Math.hypot(l.x, l.y) * 255)));
          return {
            ...l,
            i: l.i ?? idx,
            angle: l.angle ?? a8,
            height: l.height ?? h8,
            radius: l.radius ?? r8,
            source: l.source ?? 'triangulated_2v',
          };
        }),
      };
      st.setLayout('3d');
      st.setResult(normalized, false, null);
      st.setPhase('ready', `${normalized.num_leds} LEDs`);
    } else {
      st.setGlobalError('Unrecognized JSON format. Expected detections_2d.json or led_coords_3d.json.');
    }
  }, [spawnWorker]);

  const handleDrop = (e: React.DragEvent) => {
    e.preventDefault();
    setDragging(false);
    const files = Array.from(e.dataTransfer.files);
    const jsonFile = files.find((f) => f.name.toLowerCase().endsWith('.json'));
    if (jsonFile) {
      void jsonFile.text().then((t) => {
        try {
          handleImportJson(JSON.parse(t) as ViewDetections[] | SolveResult);
        } catch {
          useMapperStore.getState().setGlobalError(`Invalid JSON: ${jsonFile.name}`);
        }
      });
      return;
    }
    const videoFiles = files.filter(
      (f) => f.type.startsWith('video/') || /\.(mov|mp4|m4v)$/i.test(f.name),
    );
    if (videoFiles.length > 0) {
      addVideos(videoFiles);
    }
  };

  const show2D = layout === '2d' || (layout === 'split' && videos.length > 0);
  const show3D = layout === '3d' || layout === 'split';

  return (
    <div
      className={`app-shell ${dragging ? 'is-dragging' : ''}`}
      onDragOver={(e) => {
        e.preventDefault();
        setDragging(true);
      }}
      onDragLeave={(e) => {
        if (e.currentTarget === e.target) setDragging(false);
      }}
      onDrop={handleDrop}
    >
      <Sidebar
        onRun={handleRun}
        onRefresh={handleRefresh}
        onCancel={handleCancel}
        onImportJson={handleImportJson}
        onLoadDemo={() => {
          void handleLoadDemo();
        }}
        loadingDemo={loadingDemo}
      />

      <main className="workspace-shell">
        <header className="workspace-tabs">
          <div className="tab-strip" role="tablist">
            <button
              role="tab"
              aria-selected={activeTab === 'calibration'}
              className={`ws-tab ${activeTab === 'calibration' ? 'active' : ''}`}
              onClick={() => setActiveTab('calibration')}
            >
              <Aperture size={13} />
              <span>Calibration</span>
            </button>
            <button
              role="tab"
              aria-selected={activeTab === 'mapper'}
              className={`ws-tab ${activeTab === 'mapper' ? 'active' : ''}`}
              onClick={() => setActiveTab('mapper')}
            >
              <Box size={13} />
              <span>Mapper</span>
            </button>
            <button
              role="tab"
              aria-selected={activeTab === 'sequences'}
              className={`ws-tab ${activeTab === 'sequences' ? 'active' : ''}`}
              onClick={() => setActiveTab('sequences')}
            >
              <Code2 size={13} />
              <span>Sequences</span>
            </button>
          </div>

          <div className="workspace-tabs-right">
            {phase !== 'processing' && phase !== 'solving' && (
              <button
                className="header-demo-btn"
                disabled={loadingDemo}
                title="Load 4 real demo clips and run the 3D mapper"
                onClick={() => {
                  void handleLoadDemo();
                }}
              >
                <Film size={13} />
                <span>{loadingDemo ? 'Loading...' : 'Try the Demo'}</span>
              </button>
            )}
            {activeTab === 'mapper' && (videos.length > 0 || result) && (
              <div className="layout-switcher-inline">
                <button
                  className={`icon-btn ${layout === '2d' ? 'active' : ''}`}
                  title="2D Mappings only"
                  disabled={videos.length === 0}
                  onClick={() => setLayout('2d')}
                >
                  <Grid2x2 size={14} />
                </button>
                <button
                  className={`icon-btn ${layout === 'split' ? 'active' : ''}`}
                  title="Split: 2D Mappings + 3D View"
                  disabled={videos.length === 0}
                  onClick={() => setLayout('split')}
                >
                  <Columns2 size={14} />
                </button>
                <button
                  className={`icon-btn ${layout === '3d' ? 'active' : ''}`}
                  title="3D View only"
                  onClick={() => setLayout('3d')}
                >
                  <Box size={14} />
                </button>
              </div>
            )}
            <button
              className={`icon-btn ${showIntro ? 'active' : ''}`}
              title="How TreeMap 3D works"
              aria-label="How TreeMap 3D works"
              onClick={() => setShowIntro(true)}
            >
              <HelpCircle size={15} />
            </button>
          </div>
        </header>

        {activeTab === 'calibration' ? (
          <CalibrationTab
            onLoadDemo={() => {
              void handleLoadDemo();
            }}
            loadingDemo={loadingDemo}
          />
        ) : activeTab === 'sequences' ? (
          <SequencesTab />
        ) : (
          <div className={`workspace ${show2D && show3D ? 'is-split' : 'is-single'}`}>
            {show2D && (
              <section className="pane-2d">
                <Maps2DPanel />
              </section>
            )}

            {show3D && (
              <section className="pane-3d">
                <TreeViewport />
                {result && result.ok && (
                  <div className={`solve-hud ${isProvisional ? 'provisional' : 'locked'}`}>
                    <Tooltip
                      title={isProvisional ? 'Provisional 3D Solve' : 'Locked 3D Solve'}
                      body={
                        isProvisional
                          ? 'Live intermediate 3D estimate updated mid-scan as pixels lock in. Final global bundle adjustment runs once all clips finish.'
                          : `Final multi-view bundle adjustment locked via ${result.fallback_tier} across ${result.cameras.filter((c) => c.active).length} active camera view(s).`
                      }
                    >
                      <span className="hud-status-wrap">
                        <span className="hud-dot" />
                        <span className="hud-main">
                          {isProvisional ? (provisionalLabel ?? 'PROVISIONAL') : 'LOCKED'}
                        </span>
                      </span>
                    </Tooltip>
                    <span className="hud-sep">•</span>
                    <Tooltip
                      title="Triangulated (2+ views)"
                      body="LEDs seen cleanly from 2 or more camera angles and triangulated in true 3D space with sub-pixel bundle adjustment."
                    >
                      <span className="hud-stat ok-txt">{result.counts.triangulated} tri</span>
                    </Tooltip>
                    <Tooltip
                      title="Single-View Ray"
                      body="LEDs seen from only 1 camera angle — placed along that camera's exact 3D ray at the depth interpolated from neighboring LEDs on the string."
                    >
                      <span className="hud-stat warn-txt">{result.counts.single_view_ray} ray</span>
                    </Tooltip>
                    <Tooltip
                      title="Interpolated"
                      body="LEDs hidden behind branches in all views (or dead bulbs) — linearly interpolated along the physical strand between nearest known neighbors."
                    >
                      <span className="hud-stat muted">{result.counts.interpolated} int</span>
                    </Tooltip>
                    {result.reproj_median_px > 0 && (
                      <>
                        <span className="hud-sep">•</span>
                        <Tooltip
                          title="Reprojection Error"
                          body={`Median 2D reprojection error (${result.reproj_median_px.toFixed(2)} px, p95 ${result.reproj_p95_px.toFixed(2)} px) across all views at solved ~${result.equiv_35mm_mm.toFixed(1)} mm equiv. focal length. Under 2 px is a tight 3D lock.`}
                        >
                          <span className="hud-stat">{result.reproj_median_px.toFixed(2)}px</span>
                        </Tooltip>
                      </>
                    )}
                  </div>
                )}
                {!result && (
                  <div className="viewport-empty">
                    {phase === 'processing' || phase === 'solving' ? (
                      <span className="mono-waiting">Awaiting provisional 3D solve...</span>
                    ) : (
                      <>
                        <Upload size={22} strokeWidth={1.6} />
                        <span>{videos.length > 0 ? 'Click Map 3D' : 'Drop 2–4 calibration videos'}</span>
                        {videos.length === 0 && (
                          <button
                            className="demo-pill-btn"
                            disabled={loadingDemo}
                            onClick={() => {
                              void handleLoadDemo();
                            }}
                          >
                            <Film size={13} />
                            <span>{loadingDemo ? 'Loading demo...' : 'Try the Demo'}</span>
                          </button>
                        )}
                      </>
                    )}
                  </div>
                )}
                <ViewportDock />
              </section>
            )}
          </div>
        )}
      </main>

      <IntroModal
        open={showIntro}
        onClose={closeIntro}
        onJumpTab={(tab) => setActiveTab(tab)}
        onLoadDemo={() => {
          void handleLoadDemo();
        }}
      />
    </div>
  );
}
