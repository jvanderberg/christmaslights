import { create } from 'zustand';
import type {
  CameraPreset,
  LivePoint2D,
  PatternMode,
  ShowSceneId,
  SolveResult,
  SyncSample,
  VideoItem,
  VideoStatus,
  ViewportColorMode,
  WorkspaceLayout,
  WorkspaceTab,
} from '../types';

export type AppPhase = 'idle' | 'processing' | 'solving' | 'ready' | 'error';

interface MapperState {
  videos: VideoItem[];
  pattern: PatternMode;
  numLeds: number;
  autoTrim: boolean;
  nominalStepMs: number;
  phase: AppPhase;
  statusText: string;
  globalError: string | null;
  result: SolveResult | null;
  isProvisional: boolean;
  provisionalLabel: string | null;
  layout: WorkspaceLayout;
  activeTab: WorkspaceTab;
  activeVideoId: string | null;

  // Viewport controls
  show2DVideo: boolean;
  showWire: boolean;
  showCameras: boolean;
  colorMode: ViewportColorMode;
  activeScene: ShowSceneId;
  playing: boolean;
  floorCutoff: number;
  cameraPreset: CameraPreset;
  cameraPresetSeq: number;

  // Actions
  addVideos: (files: File[]) => void;
  removeVideo: (id: string) => void;
  clearVideos: () => void;
  setPattern: (pattern: PatternMode) => void;
  setNumLeds: (n: number) => void;
  setAutoTrim: (v: boolean) => void;
  setNominalStepMs: (ms: number) => void;

  setPhase: (phase: AppPhase, statusText?: string) => void;
  setGlobalError: (err: string | null) => void;
  updateVideo: (
    id: string,
    patch: Partial<
      Pick<
        VideoItem,
        | 'status'
        | 'progress'
        | 'foundCount'
        | 'weakCount'
        | 'syncMode'
        | 'syncStepMs'
        | 'greenPeak'
        | 'bluePeak'
        | 'warnings'
        | 'error'
        | 'detections'
        | 'aspect'
        | 'livePoints'
        | 'currentLed'
        | 'syncTrace'
        | 'syncWindow'
      >
    >,
  ) => void;
  appendVideoPoints: (id: string, pts: LivePoint2D[], foundCount: number, weakCount: number) => void;
  appendSyncSamples: (id: string, samples: SyncSample[]) => void;
  setVideoFrame: (id: string, bitmap: ImageBitmap | null) => void;
  setActiveVideoId: (id: string | null) => void;
  setLayout: (layout: WorkspaceLayout) => void;
  setActiveTab: (tab: WorkspaceTab) => void;
  setResult: (result: SolveResult | null, provisional?: boolean, provisionalLabel?: string | null) => void;

  toggle2DVideo: () => void;
  toggleWire: () => void;
  toggleCameras: () => void;
  setColorMode: (mode: ViewportColorMode) => void;
  setActiveScene: (scene: ShowSceneId) => void;
  togglePlaying: () => void;
  setFloorCutoff: (z: number) => void;
  triggerCameraPreset: (preset: CameraPreset) => void;
}

let nextId = 1;

export const useMapperStore = create<MapperState>((set) => ({
  videos: [],
  pattern: 'sequential_white',
  numLeds: 500,
  autoTrim: true,
  nominalStepMs: 120,
  phase: 'idle',
  statusText: '',
  globalError: null,
  result: null,
  isProvisional: false,
  provisionalLabel: null,
  layout: 'split',
  activeTab: 'mapper',
  activeVideoId: null,

  show2DVideo: true,
  showWire: true,
  showCameras: true,
  colorMode: 'show',
  activeScene: 'candy_cane',
  playing: true,
  floorCutoff: -1.05,
  cameraPreset: 'iso',
  cameraPresetSeq: 0,

  addVideos: (files) =>
    set((state) => {
      const added: VideoItem[] = files.map((file) => ({
        id: `vid_${nextId++}`,
        file,
        name: file.name,
        sizeBytes: file.size,
        status: 'queued' as VideoStatus,
        progress: 0,
        foundCount: null,
        weakCount: 0,
        syncMode: null,
        syncStepMs: null,
        greenPeak: null,
        bluePeak: null,
        warnings: [],
        error: null,
        detections: null,
        aspect: 9 / 16,
        previewFrame: null,
        livePoints: [],
        currentLed: null,
        syncTrace: [],
        syncWindow: null,
      }));
      return {
        videos: [...state.videos, ...added],
        globalError: null,
      };
    }),

  removeVideo: (id) =>
    set((state) => {
      const target = state.videos.find((v) => v.id === id);
      target?.previewFrame?.close();
      return {
        videos: state.videos.filter((v) => v.id !== id),
      };
    }),

  clearVideos: () =>
    set((state) => {
      for (const v of state.videos) v.previewFrame?.close();
      return {
        videos: [],
        result: null,
        isProvisional: false,
        provisionalLabel: null,
        activeVideoId: null,
        phase: 'idle',
        statusText: '',
        globalError: null,
      };
    }),

  setPattern: (pattern) =>
    set((state) => ({
      pattern,
      videos: state.videos.map((v) => ({ ...v, status: 'queued' as VideoStatus, detections: null, progress: 0 })),
    })),
  setNumLeds: (numLeds) =>
    set((state) => ({
      numLeds: Math.max(10, Math.min(2000, Math.round(numLeds))),
      videos: state.videos.map((v) => ({ ...v, status: 'queued' as VideoStatus, detections: null, progress: 0 })),
    })),
  setAutoTrim: (autoTrim) => set({ autoTrim }),
  setNominalStepMs: (nominalStepMs) =>
    set((state) => ({
      nominalStepMs: Math.max(20, Math.min(500, nominalStepMs)),
      videos: state.videos.map((v) => ({ ...v, status: 'queued' as VideoStatus, detections: null, progress: 0 })),
    })),

  setPhase: (phase, statusText) =>
    set((state) => ({
      phase,
      statusText: statusText !== undefined ? statusText : state.statusText,
    })),

  setGlobalError: (globalError) => set({ globalError }),

  updateVideo: (id, patch) =>
    set((state) => ({
      videos: state.videos.map((v) => (v.id === id ? { ...v, ...patch } : v)),
    })),

  appendVideoPoints: (id, pts, foundCount, weakCount) =>
    set((state) => ({
      videos: state.videos.map((v) => {
        if (v.id !== id) return v;
        const lastLed = pts.length > 0 ? (pts[pts.length - 1]?.[0] ?? v.currentLed) : v.currentLed;
        return {
          ...v,
          livePoints: pts.length > 0 ? [...v.livePoints, ...pts] : v.livePoints,
          foundCount,
          weakCount,
          currentLed: lastLed,
        };
      }),
    })),

  appendSyncSamples: (id, samples) =>
    set((state) => ({
      videos: state.videos.map((v) =>
        v.id === id ? { ...v, syncTrace: [...v.syncTrace, ...samples] } : v,
      ),
    })),

  setVideoFrame: (id, bitmap) =>
    set((state) => ({
      videos: state.videos.map((v) => {
        if (v.id !== id) return v;
        if (v.previewFrame && v.previewFrame !== bitmap) {
          v.previewFrame.close();
        }
        return { ...v, previewFrame: bitmap };
      }),
    })),

  setActiveVideoId: (activeVideoId) => set({ activeVideoId }),
  setLayout: (layout) => set({ layout }),
  setActiveTab: (activeTab) => set({ activeTab }),

  setResult: (result, provisional = false, provisionalLabel = null) =>
    set((state) => ({
      result,
      isProvisional: provisional,
      provisionalLabel,
      colorMode: provisional
        ? 'source'
        : state.isProvisional && result?.ok
          ? 'show'
          : state.colorMode,
    })),

  toggle2DVideo: () => set((s) => ({ show2DVideo: !s.show2DVideo })),
  toggleWire: () => set((s) => ({ showWire: !s.showWire })),
  toggleCameras: () => set((s) => ({ showCameras: !s.showCameras })),
  setColorMode: (colorMode) => set({ colorMode }),
  setActiveScene: (activeScene) => set({ activeScene, colorMode: 'show' }),
  togglePlaying: () => set((s) => ({ playing: !s.playing })),
  setFloorCutoff: (floorCutoff) => set({ floorCutoff }),
  triggerCameraPreset: (preset) =>
    set((s) => ({ cameraPreset: preset, cameraPresetSeq: s.cameraPresetSeq + 1 })),
}));
