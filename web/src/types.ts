export type PatternMode = 'sequential_white' | 'rgb_multiplex';

export interface ExtractConfig {
  name: string;
  width: number;
  height: number;
  num_leds: number;
  pattern: PatternMode;
  nominal_step_ms: number;
}

export interface SyncResult {
  ok: boolean;
  error: string | null;
  warnings: string[];
  sync_mode: string;
  green_start_idx: number | null;
  green_end_idx: number | null;
  blue_start_idx: number | null;
  blue_end_idx: number | null;
  t_sweep_start: number;
  t_sweep_end: number;
  t_step: number;
  green_peak: number;
  blue_peak: number;
  frame_count: number;
  duration_sec: number;
}

export interface Detection2D {
  led: number;
  u: number;
  v: number;
  peak: number;
  second: number;
  snr: number;
  spread: number;
  n_frames: number;
  valid: boolean;
}

export interface ViewDetections {
  name: string;
  width: number;
  height: number;
  t_sweep_start: number;
  t_sweep_end: number;
  t_step: number;
  found_count: number;
  warnings: string[];
  detections: Detection2D[];
}

export interface SolveConfig {
  auto_trim: boolean;
  override_num_leds: number | null;
}

export interface Led3D {
  i: number;
  x: number;
  y: number;
  z: number;
  ix: number;
  iy: number;
  iz: number;
  angle: number;
  height: number;
  radius: number;
  source: string;
}

export interface Camera3D {
  index: number;
  name: string;
  pos: [number, number, number];
  azimuth_deg: number;
  used_leds: number;
  median_err_px: number;
  active: boolean;
}

export interface CoverageCounts {
  triangulated: number;
  single_view_ray: number;
  interpolated: number;
}

export interface SolveResult {
  ok: boolean;
  error: string | null;
  warnings: string[];
  fallback_tier: string;
  num_leds: number;
  focal_length_px: number;
  equiv_35mm_mm: number;
  reproj_median_px: number;
  reproj_p95_px: number;
  counts: CoverageCounts;
  cameras: Camera3D[];
  leds: Led3D[];
}

export type VideoStatus = 'queued' | 'syncing' | 'extracting' | 'done' | 'warning' | 'error';

/** Compact normalized 2D point streamed live during extraction: [led, uNorm(0..1), vNorm(0..1), state(1=relaxed,2=strict)] */
export type LivePoint2D = [number, number, number, number];

/** Compact sync trace sample: [tSec, greenExcess, blueExcess] */
export type SyncSample = [number, number, number];

export type WorkspaceLayout = 'split' | '2d' | '3d';

export type WorkspaceTab = 'mapper' | 'calibration' | 'sequences';

export interface VideoItem {
  id: string;
  file: File;
  name: string;
  sizeBytes: number;
  status: VideoStatus;
  progress: number;
  foundCount: number | null;
  weakCount: number;
  syncMode: string | null;
  syncStepMs: number | null;
  greenPeak: number | null;
  bluePeak: number | null;
  warnings: string[];
  error: string | null;
  detections: ViewDetections | null;
  aspect: number;
  previewFrame: ImageBitmap | null;
  livePoints: LivePoint2D[];
  currentLed: number | null;
  syncTrace: SyncSample[];
  syncWindow: [number, number] | null;
}

export type ViewportColorMode = 'show' | 'index' | 'source';

export type ShowSceneId =
  | 'candy_cane'
  | 'slicing_plane'
  | 'giant_bulbs'
  | 'aurora'
  | 'golden_garland'
  | 'spheres'
  | 'snow'
  | 'flames'
  | 'rainbow_helix';

export type CameraPreset = 'iso' | 'front' | 'side' | 'top';
