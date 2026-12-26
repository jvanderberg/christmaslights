/// <reference lib="webworker" />
import * as MP4Box from 'mp4box';
import initWasm, { WasmViewExtractor, solve_3d_json } from '../wasm/tree_mapper_wasm';
import {
  findNearestIdx,
  findUnrefinedEdgeWindows,
  planSyncRefinementWindows,
} from '../lib/syncRefinement';
import type {
  ExtractConfig,
  LivePoint2D,
  PatternMode,
  SolveConfig,
  SolveResult,
  SyncResult,
  SyncSample,
  ViewDetections,
} from '../types';

export interface RunJobMessage {
  type: 'run';
  videos: Array<{ id: string; file: File; name: string; cached?: ViewDetections | null }>;
  pattern: PatternMode;
  numLeds: number;
  autoTrim: boolean;
  nominalStepMs: number;
}

export interface SolveOnlyMessage {
  type: 'solve_only';
  views: ViewDetections[];
  autoTrim: boolean;
  overrideNumLeds: number | null;
}

export type WorkerRequest = RunJobMessage | SolveOnlyMessage;

export type WorkerEvent =
  | { type: 'phase'; phase: 'processing' | 'solving'; statusText: string; activeVideoId?: string | null }
  | { type: 'video_meta'; id: string; aspect: number }
  | { type: 'video_frame'; id: string; bitmap: ImageBitmap }
  | { type: 'video_sync_trace'; id: string; samples: SyncSample[] }
  | {
      type: 'video_sync_locked';
      id: string;
      window: [number, number];
      syncMode: string;
      stepMs: number;
      greenPeak: number;
      bluePeak: number;
      warnings: string[];
    }
  | { type: 'video_points'; id: string; points: LivePoint2D[]; foundCount: number; weakCount: number }
  | {
      type: 'video_update';
      id: string;
      status: 'syncing' | 'extracting' | 'done' | 'warning' | 'error';
      progress: number;
      foundCount?: number;
      weakCount?: number;
      syncMode?: string;
      warnings?: string[];
      error?: string | null;
      detections?: ViewDetections | null;
    }
  | { type: 'provisional'; result: SolveResult; label: string }
  | { type: 'complete'; result: SolveResult }
  | { type: 'fatal'; error: string };

interface DemuxedSample {
  offset: number | null;
  size: number;
  data: Uint8Array | null;
  cts: number;
  timescale: number;
  duration: number;
  is_sync: boolean;
}

interface ParsedTrack {
  codec: string;
  codedWidth: number;
  codedHeight: number;
  rotationDeg: 0 | 90 | 180 | 270;
  description: Uint8Array | undefined;
  timescale: number;
  samples: DemuxedSample[];
}

let wasmReady: Promise<unknown> | null = null;
function ensureWasm() {
  if (!wasmReady) {
    wasmReady = initWasm();
  }
  return wasmReady;
}

function post(ev: WorkerEvent, transfer?: Transferable[]) {
  if (transfer && transfer.length > 0) {
    self.postMessage(ev, transfer);
  } else {
    self.postMessage(ev);
  }
}

let frameSendBusy = false;
function sendLiveFrame(id: string, canvas: OffscreenCanvas) {
  if (frameSendBusy) return;
  frameSendBusy = true;
  void createImageBitmap(canvas)
    .then((bmp) => {
      post({ type: 'video_frame', id, bitmap: bmp }, [bmp]);
    })
    .catch(() => {
      // Non-fatal preview frame skip
    })
    .finally(() => {
      frameSendBusy = false;
    });
}

function getRotationFromMatrix(matrix?: Int32Array | number[]): 0 | 90 | 180 | 270 {
  if (!matrix || matrix.length < 6) return 0;
  const a = (matrix[0] ?? 0) / 65536;
  const b = (matrix[1] ?? 0) / 65536;
  const deg = Math.round((Math.atan2(b, a) * 180) / Math.PI);
  const norm = ((deg % 360) + 360) % 360;
  if (norm === 90) return 90;
  if (norm === 180) return 180;
  if (norm === 270) return 270;
  return 0;
}

interface Mp4BoxInternalSample {
  offset: number;
  size: number;
  cts: number;
  timescale: number;
  duration: number;
  is_sync: boolean;
}

interface Mp4BoxInternalTrack {
  samples?: Mp4BoxInternalSample[];
  mdia?: {
    minf?: {
      stbl?: {
        stsd?: {
          entries?: Array<{
            avcC?: { write: (s: unknown) => void };
            hvcC?: { write: (s: unknown) => void };
            vpcC?: { write: (s: unknown) => void };
            av1C?: { write: (s: unknown) => void };
          }>;
        };
      };
    };
  };
}

function extractCodecDescription(mp4file: MP4Box.ISOFile, trackId: number): Uint8Array | undefined {
  const trak = (mp4file as unknown as { getTrackById: (id: number) => Mp4BoxInternalTrack | undefined }).getTrackById(
    trackId,
  );
  const entry = trak?.mdia?.minf?.stbl?.stsd?.entries?.[0];
  if (!entry) return undefined;
  const box = entry.avcC ?? entry.hvcC ?? entry.vpcC ?? entry.av1C;
  if (!box) return undefined;
  const DataStreamCtor = (MP4Box as unknown as { DataStream: new (buf?: ArrayBuffer, off?: number, endian?: number) => {
    buffer: ArrayBuffer;
    position: number;
  } }).DataStream;
  const BIG_ENDIAN = (MP4Box as unknown as { DataStream: { BIG_ENDIAN: number } }).DataStream.BIG_ENDIAN;
  const stream = new DataStreamCtor(undefined, 0, BIG_ENDIAN);
  box.write(stream);
  // Skip 8-byte ISO box header (size + 4CC)
  return new Uint8Array(stream.buffer, 8, stream.position - 8);
}

/**
 * Parse only the MP4/MOV moov metadata (usually 1-2 chunks = ~60ms even for 1 GB iPhone MOVs!)
 * and read exact per-sample byte offsets directly from trak.samples (zero compressed-data buffering).
 */
async function demuxVideoTrack(file: File): Promise<ParsedTrack> {
  const mp4file = MP4Box.createFile();
  let trackInfo: MP4Box.VideoTrack | null = null;
  let description: Uint8Array | undefined;
  let samples: DemuxedSample[] = [];
  let demuxErr: string | null = null;

  mp4file.onError = (e: string) => {
    demuxErr = e;
  };

  mp4file.onReady = (info: MP4Box.Info) => {
    const v = info.videoTracks[0];
    if (!v) {
      demuxErr = `${file.name}: no video track found.`;
      return;
    }
    trackInfo = v;
    description = extractCodecDescription(mp4file, v.id);
    const trak = (mp4file as unknown as { getTrackById: (id: number) => Mp4BoxInternalTrack | undefined }).getTrackById(
      v.id,
    );
    const rawSamples = trak?.samples ?? [];
    samples = rawSamples.map((s) => ({
      offset: s.offset,
      size: s.size,
      data: null,
      cts: s.cts,
      timescale: s.timescale || v.timescale,
      duration: s.duration,
      is_sync: Boolean(s.is_sync),
    }));
  };

  const CHUNK_BYTES = 4 * 1024 * 1024; // 4 MB chunks — mp4box jumps straight to moov in 1-2 reads
  let offset = 0;
  let safetyReads = 0;
  const maxReads = Math.ceil(file.size / CHUNK_BYTES) + 8;

  while (offset < file.size && !trackInfo && safetyReads < maxReads) {
    if (demuxErr) throw new Error(demuxErr);
    const slice = await file.slice(offset, Math.min(offset + CHUNK_BYTES, file.size)).arrayBuffer();
    const buf = slice as MP4Box.MP4ArrayBuffer;
    buf.fileStart = offset;
    const nextOffset = mp4file.appendBuffer(buf);
    safetyReads++;
    if (nextOffset === undefined || nextOffset <= offset) {
      offset += slice.byteLength;
    } else {
      offset = nextOffset;
    }
  }
  mp4file.flush();
  if (demuxErr) throw new Error(demuxErr);
  if (!trackInfo) {
    throw new Error(`${file.name}: could not parse MP4/MOV moov container header.`);
  }
  const vt = trackInfo as MP4Box.VideoTrack;
  const rotationDeg = getRotationFromMatrix(vt.matrix);

  return {
    codec: vt.codec,
    codedWidth: vt.video.width,
    codedHeight: vt.video.height,
    rotationDeg,
    description,
    timescale: vt.timescale,
    samples,
  };
}

function drawRotatedToCanvas(
  frame: VideoFrame,
  ctx: OffscreenCanvasRenderingContext2D,
  outW: number,
  outH: number,
  rotationDeg: 0 | 90 | 180 | 270,
) {
  ctx.save();
  if (rotationDeg === 90) {
    ctx.translate(outW, 0);
    ctx.rotate(Math.PI / 2);
    ctx.drawImage(frame, 0, 0, outH, outW);
  } else if (rotationDeg === 270) {
    ctx.translate(0, outH);
    ctx.rotate(-Math.PI / 2);
    ctx.drawImage(frame, 0, 0, outH, outW);
  } else if (rotationDeg === 180) {
    ctx.translate(outW, outH);
    ctx.rotate(Math.PI);
    ctx.drawImage(frame, 0, 0, outW, outH);
  } else {
    ctx.drawImage(frame, 0, 0, outW, outH);
  }
  ctx.restore();
}

/**
 * Decode a range of compressed samples with WebCodecs VideoDecoder (hardware-accelerated)
 * with strict queue backpressure so at most ~6 VideoFrames ever live in GPU/RAM at once.
 */
async function decodeSampleRange(
  file: File,
  track: ParsedTrack,
  startSample: number,
  endSample: number,
  onFrame: (ptsSec: number, frame: VideoFrame) => void,
  onProgress?: (frac: number) => void,
) {
  if (typeof VideoDecoder === 'undefined') {
    throw new Error(
      'This browser does not support WebCodecs VideoDecoder. Use Chrome, Edge, or Safari 16.4+ for local video decoding.',
    );
  }

  // Rewind to nearest keyframe at or before startSample so decoder starts cleanly
  let keyStart = Math.max(0, startSample);
  while (keyStart > 0 && !track.samples[keyStart]?.is_sync) {
    keyStart--;
  }
  const stopAt = Math.min(track.samples.length - 1, endSample);

  const config: VideoDecoderConfig = {
    codec: track.codec,
    codedWidth: track.codedWidth,
    codedHeight: track.codedHeight,
    hardwareAcceleration: 'prefer-hardware',
    ...(track.description ? { description: track.description } : {}),
  };

  const support = await VideoDecoder.isConfigSupported(config);
  if (!support.supported) {
    throw new Error(
      `Browser cannot hardware-decode codec "${track.codec}". Try Safari or Chrome on macOS/Windows, or convert to H.264 MP4.`,
    );
  }

  let decoderErr: Error | null = null;
  let dequeueResolve: (() => void) | null = null;
  const decoder = new VideoDecoder({
    output: (frame: VideoFrame) => {
      try {
        const ptsSec = (frame.timestamp ?? 0) / 1e6;
        onFrame(ptsSec, frame);
      } finally {
        frame.close();
      }
    },
    error: (err: DOMException) => {
      decoderErr = new Error(`VideoDecoder error (${track.codec}): ${err.message}`);
      dequeueResolve?.();
      dequeueResolve = null;
    },
  });

  decoder.ondequeue = () => {
    if (dequeueResolve && decoder.decodeQueueSize <= 10) {
      const fn = dequeueResolve;
      dequeueResolve = null;
      fn();
    }
  };

  decoder.configure(config);

  // Batch contiguous sample disk reads into ~4 MB chunks (40x fewer file.slice IPC calls!)
  const READ_BATCH_BYTES = 4 * 1024 * 1024;
  let batchOff = -1;
  let batchEnd = -1;
  let batchBytes = new Uint8Array(0);

  const ensureSampleBytes = async (idx: number): Promise<Uint8Array> => {
    const s = track.samples[idx]!;
    if (s.data !== null) return s.data;
    const off = s.offset!;
    const end = off + s.size;
    if (off >= batchOff && end <= batchEnd) {
      return batchBytes.subarray(off - batchOff, end - batchOff);
    }
    // Look ahead to coalesce contiguous samples into one 4 MB slice
    let spanEnd = end;
    for (let j = idx + 1; j <= stopAt; j++) {
      const sj = track.samples[j];
      if (!sj || sj.offset === null) break;
      const nextEnd = sj.offset + sj.size;
      if (sj.offset < off || nextEnd - off > READ_BATCH_BYTES) break;
      if (nextEnd > spanEnd) spanEnd = nextEnd;
    }
    const ab = await file.slice(off, Math.min(file.size, spanEnd)).arrayBuffer();
    batchOff = off;
    batchEnd = off + ab.byteLength;
    batchBytes = new Uint8Array(ab);
    return batchBytes.subarray(0, s.size);
  };

  const total = Math.max(1, stopAt - keyStart + 1);
  for (let i = keyStart; i <= stopAt; i++) {
    if (decoderErr) {
      decoder.close();
      throw decoderErr;
    }
    const s = track.samples[i];
    if (!s) continue;

    // Event-driven backpressure via ondequeue (0ms wake latency, capped at ~10 frames in GPU)
    while (decoder.decodeQueueSize > 10) {
      await new Promise<void>((resolve) => {
        dequeueResolve = resolve;
      });
      if (decoderErr) {
        decoder.close();
        throw decoderErr;
      }
    }

    const sampleBytes = await ensureSampleBytes(i);

    const chunk = new EncodedVideoChunk({
      type: s.is_sync ? 'key' : 'delta',
      timestamp: Math.round((s.cts / s.timescale) * 1e6),
      duration: Math.round((s.duration / s.timescale) * 1e6),
      data: sampleBytes,
    });
    decoder.decode(chunk);

    if (onProgress && (i - keyStart) % 32 === 0) {
      onProgress((i - keyStart) / total);
    }
  }

  await decoder.flush();
  decoder.close();
  if (decoderErr) throw decoderErr;
  if (onProgress) onProgress(1);
}

function tryProvisionalSolve(views: ViewDetections[], label: string, autoTrim: boolean) {
  if (views.length === 0) return;
  try {
    const cfg: SolveConfig = { auto_trim: autoTrim, override_num_leds: null };
    const res: SolveResult = JSON.parse(
      solve_3d_json(JSON.stringify(views), JSON.stringify(cfg)),
    ) as SolveResult;
    if (res.ok && res.leds.length > 0) {
      post({ type: 'provisional', result: res, label });
    }
  } catch {
    // Provisional solves are best-effort; never interrupt extraction
  }
}

async function processSingleVideo(
  item: { id: string; file: File; name: string },
  pattern: PatternMode,
  numLeds: number,
  nominalStepMs: number,
  completedViews: ViewDetections[],
  totalVideos: number,
): Promise<ViewDetections> {
  post({ type: 'video_update', id: item.id, status: 'syncing', progress: 0.02 });
  const track = await demuxVideoTrack(item.file);
  if (track.samples.length < 20) {
    throw new Error(`${item.name}: only ${track.samples.length} frames found.`);
  }

  // Upright dimensions after rotation
  const uprightW = track.rotationDeg === 90 || track.rotationDeg === 270 ? track.codedHeight : track.codedWidth;
  const uprightH = track.rotationDeg === 90 || track.rotationDeg === 270 ? track.codedWidth : track.codedHeight;
  post({ type: 'video_meta', id: item.id, aspect: uprightW / Math.max(1, uprightH) });

  // Working resolution: short edge = 360px (360x640 for 9:16 -> 2.25x faster GPU readback & WASM, ~7 MB ring!)
  const shortEdge = Math.min(uprightW, uprightH);
  const scale = Math.min(1, 360 / shortEdge);
  const workW = Math.max(64, Math.round((uprightW * scale) / 2) * 2);
  const workH = Math.max(64, Math.round((uprightH * scale) / 2) * 2);

  // Tiny sync resolution: short edge = 120px (~100 KB RGBA buffer!)
  const syncScale = Math.min(1, 120 / shortEdge);
  const syncW = Math.max(32, Math.round((uprightW * syncScale) / 2) * 2);
  const syncH = Math.max(32, Math.round((uprightH * syncScale) / 2) * 2);

  const cfg: ExtractConfig = {
    name: item.name.replace(/\.[^.]+$/, ''),
    width: workW,
    height: workH,
    num_leds: numLeds,
    pattern,
    nominal_step_ms: nominalStepMs,
  };
  const extractor = new WasmViewExtractor(JSON.stringify(cfg));

  // Pass 1: fast 2-stage sync scan — coarse ~6 fps readback across clip, then exact frame-level
  // refinement ONLY in the tiny +/-1.2s windows around detected Green & Blue flash peaks.
  const syncCanvas = new OffscreenCanvas(syncW, syncH);
  const syncCtx = syncCanvas.getContext('2d', { willReadFrequently: true });
  if (!syncCtx) throw new Error('OffscreenCanvas 2D context unavailable.');

  // Estimate FPS from sample timestamps so high-FPS (120/240fps) slo-mo stays fast & memory-safe
  let minCts = Infinity;
  let maxCts = -Infinity;
  for (const s of track.samples) {
    const t = s.cts / s.timescale;
    if (t < minCts) minCts = t;
    if (t > maxCts) maxCts = t;
  }
  const approxDur = Math.max(0.5, maxCts - minCts);
  const approxFps = track.samples.length / approxDur;
  // Keep every frame up to ~75 fps; decimate 120/240 fps slo-mo down to ~60 fps
  const frameStride = approxFps > 75 ? Math.max(2, Math.round(approxFps / 60)) : 1;
  const effFps = approxFps / frameStride;
  // Coarse sync sampling at ~6 fps (~166ms spacing -> hits a 500ms flash 3x and 1000ms flash 6x!)
  const coarseStride = Math.max(1, Math.round(effFps / 6));
  const previewCoarseStride = Math.max(4, Math.round(6 / 1.2));

  const measureSyncStats = (d: Uint8ClampedArray): [number, number, number, number, number] => {
    const npix = d.length >> 2;
    let rs = 0;
    let gs = 0;
    let bs = 0;
    let gHi = 0;
    let bHi = 0;
    for (let k = 0; k < d.length; k += 4) {
      const r = d[k]!;
      const g = d[k + 1]!;
      const b = d[k + 2]!;
      rs += r;
      gs += g;
      bs += b;
      const ge = g - (r > b ? r : b);
      if (ge > 18) gHi += ge - 18;
      const be = b - (r > g ? r : g);
      if (be > 18) bHi += be - 18;
    }
    const inv = 1 / Math.max(1, npix);
    return [rs * inv, gs * inv, bs * inv, gHi * inv, bHi * inv];
  };

  let rawPass1Frames = 0;
  let pass1Frames = 0;
  let coarseReadbacks = 0;
  let traceBatch: SyncSample[] = [];
  const framePts: number[] = [];
  const rArr: number[] = [];
  const gArr: number[] = [];
  const bArr: number[] = [];
  const gHiArr: number[] = [];
  const bHiArr: number[] = [];
  let lastStats: [number, number, number, number, number] = [0, 0, 0, 0, 0];

  await decodeSampleRange(
    item.file,
    track,
    0,
    track.samples.length - 1,
    (ptsSec, frame) => {
      const keep = rawPass1Frames % frameStride === 0;
      rawPass1Frames++;
      if (!keep) return;

      framePts.push(ptsSec);
      const doReadback = pass1Frames % coarseStride === 0;
      if (doReadback) {
        drawRotatedToCanvas(frame, syncCtx, syncW, syncH, track.rotationDeg);
        const img = syncCtx.getImageData(0, 0, syncW, syncH);
        lastStats = measureSyncStats(img.data);
        traceBatch.push([
          ptsSec,
          lastStats[1] - Math.max(lastStats[0], lastStats[2]),
          lastStats[2] - Math.max(lastStats[0], lastStats[1]),
        ]);
        if (traceBatch.length >= 10) {
          post({ type: 'video_sync_trace', id: item.id, samples: traceBatch });
          traceBatch = [];
        }
        if (coarseReadbacks % previewCoarseStride === 0) {
          sendLiveFrame(item.id, syncCanvas);
        }
        coarseReadbacks++;
      }
      rArr.push(lastStats[0]);
      gArr.push(lastStats[1]);
      bArr.push(lastStats[2]);
      gHiArr.push(lastStats[3]);
      bHiArr.push(lastStats[4]);
      pass1Frames++;
    },
    (frac) => {
      post({ type: 'video_update', id: item.id, status: 'syncing', progress: 0.05 + frac * 0.30 });
    },
  );
  if (traceBatch.length > 0) {
    post({ type: 'video_sync_trace', id: item.id, samples: traceBatch });
  }

  // Stage 1B: Refine exact frame-level Green & Blue sync edges around all candidate peaks
  const sortedPts = [...framePts];
  const findNearestFiForPts = (targetPts: number): number => findNearestIdx(sortedPts, targetPts);

  const exactMask = new Uint8Array(framePts.length);
  if (coarseStride <= 1) {
    exactMask.fill(1);
  } else {
    for (let i = 0; i < framePts.length; i += coarseStride) {
      exactMask[i] = 1;
    }
  }

  const refineInterval = async (tLo: number, tHi: number) => {
    const fiLo = findNearestFiForPts(tLo);
    const fiHi = findNearestFiForPts(tHi);
    const margin = Math.max(12, Math.ceil(approxFps * 0.4));
    const sLo = Math.max(0, fiLo * frameStride - margin);
    const sHi = Math.min(track.samples.length - 1, fiHi * frameStride + margin);
    await decodeSampleRange(item.file, track, sLo, sHi, (ptsSec, frame) => {
      const fi = findNearestFiForPts(ptsSec);
      if (fi < fiLo || fi > fiHi || Math.abs((sortedPts[fi] ?? 0) - ptsSec) > 0.015) return;
      drawRotatedToCanvas(frame, syncCtx, syncW, syncH, track.rotationDeg);
      const st = measureSyncStats(syncCtx.getImageData(0, 0, syncW, syncH).data);
      rArr[fi] = st[0];
      gArr[fi] = st[1];
      bArr[fi] = st[2];
      gHiArr[fi] = st[3];
      bHiArr[fi] = st[4];
      exactMask[fi] = 1;
    });
  };

  if (coarseStride > 1 && framePts.length >= 20) {
    const mergedWins = planSyncRefinementWindows({
      sortedPts,
      rArr,
      gArr,
      bArr,
      gHiArr,
      bHiArr,
    });
    for (let wi = 0; wi < mergedWins.length; wi++) {
      const [tLo, tHi] = mergedWins[wi]!;
      await refineInterval(tLo, tHi);
      post({
        type: 'video_update',
        id: item.id,
        status: 'syncing',
        progress: 0.35 + ((wi + 1) / Math.max(1, mergedWins.length)) * 0.05,
      });
    }
  }

  extractor.set_sync_series(
    Float64Array.from(framePts),
    Float64Array.from(rArr),
    Float64Array.from(gArr),
    Float64Array.from(bArr),
    Float64Array.from(gHiArr),
    Float64Array.from(bHiArr),
  );

  let sync: SyncResult = JSON.parse(extractor.finalize_sync()) as SyncResult;

  // Hard invariant: guarantee every frame within +/-0.5s of the locked green_end and blue_start
  // edges was measured at exact 1-frame resolution (never coarse-smeared), regardless of clip length
  // or how many repeated flashes appear in the video.
  if (sync.ok && coarseStride > 1) {
    const missingEdges = findUnrefinedEdgeWindows(
      sortedPts,
      exactMask,
      sync.green_end_idx,
      sync.blue_start_idx,
    );
    if (missingEdges.length > 0) {
      for (const [tLo, tHi] of missingEdges) {
        await refineInterval(tLo, tHi);
      }
      extractor.set_sync_series(
        Float64Array.from(framePts),
        Float64Array.from(rArr),
        Float64Array.from(gArr),
        Float64Array.from(bArr),
        Float64Array.from(gHiArr),
        Float64Array.from(bHiArr),
      );
      sync = JSON.parse(extractor.finalize_sync()) as SyncResult;
    }
  }

  if (!sync.ok) {
    extractor.free();
    throw new Error(sync.error ?? `${item.name}: sync flash detection failed.`);
  }
  post({
    type: 'video_sync_locked',
    id: item.id,
    window: [sync.t_sweep_start, sync.t_sweep_end],
    syncMode: sync.sync_mode,
    stepMs: sync.t_step * 1000,
    greenPeak: sync.green_peak,
    bluePeak: sync.blue_peak,
    warnings: sync.warnings,
  });

  // Pass 2: decode ONLY the frames needed for ROI sync frames + sweep window!
  post({
    type: 'video_update',
    id: item.id,
    status: 'extracting',
    progress: 0.42,
    syncMode: sync.sync_mode,
    warnings: sync.warnings,
  });

  const workCanvas = new OffscreenCanvas(workW, workH);
  const workCtx = workCanvas.getContext('2d', { willReadFrequently: true });
  if (!workCtx) {
    extractor.free();
    throw new Error('OffscreenCanvas 2D context unavailable.');
  }

  // Identify 4 ROI keyframe timestamps by real time (-0.25s before flash, midpoint of flash)
  const preGIdx =
    sync.green_start_idx !== null
      ? findNearestFiForPts((sortedPts[sync.green_start_idx] ?? 0) - 0.25)
      : null;
  const midGIdx =
    sync.green_start_idx !== null && sync.green_end_idx !== null
      ? Math.floor((sync.green_start_idx + sync.green_end_idx) / 2)
      : null;
  const preBIdx =
    sync.blue_start_idx !== null
      ? findNearestFiForPts((sortedPts[sync.blue_start_idx] ?? 0) - 0.25)
      : null;
  const midBIdx =
    sync.blue_start_idx !== null && sync.blue_end_idx !== null
      ? Math.floor((sync.blue_start_idx + sync.blue_end_idx) / 2)
      : null;

  const sweepStart = extractor.sweep_frame_start();
  const sweepEnd = extractor.sweep_frame_end();

  const minFi = Math.min(
    sweepStart,
    preGIdx ?? sweepStart,
    midGIdx ?? sweepStart,
    preBIdx ?? sweepStart,
    midBIdx ?? sweepStart,
  );
  const maxFi = Math.max(
    sweepEnd,
    preGIdx ?? sweepEnd,
    midGIdx ?? sweepEnd,
    preBIdx ?? sweepEnd,
    midBIdx ?? sweepEnd,
  );

  // Grab the 4 ROI frames first (fast targeted decodes with FPS-scaled B-frame margin)
  let preGBuf: Uint8Array = new Uint8Array(0);
  let midGBuf: Uint8Array = new Uint8Array(0);
  let preBBuf: Uint8Array = new Uint8Array(0);
  let midBBuf: Uint8Array = new Uint8Array(0);
  const sampleMargin = Math.max(12, Math.ceil(approxFps * 0.5));

  const captureSingleFrame = async (targetFi: number | null): Promise<Uint8Array> => {
    if (targetFi === null || targetFi >= sortedPts.length) return new Uint8Array(0);
    const targetPts = sortedPts[targetFi] ?? 0;
    const approxSampleIdx = Math.min(track.samples.length - 1, targetFi * frameStride);
    let bestBuf: Uint8Array = new Uint8Array(0);
    let bestDt = 1e9;
    const sLo = Math.max(0, approxSampleIdx - sampleMargin);
    const sHi = Math.min(track.samples.length - 1, approxSampleIdx + sampleMargin);
    await decodeSampleRange(item.file, track, sLo, sHi, (ptsSec, frame) => {
      const dt = Math.abs(ptsSec - targetPts);
      if (dt < bestDt) {
        bestDt = dt;
        drawRotatedToCanvas(frame, workCtx, workW, workH, track.rotationDeg);
        bestBuf = new Uint8Array(workCtx.getImageData(0, 0, workW, workH).data);
      }
    });
    return bestBuf;
  };

  preGBuf = await captureSingleFrame(preGIdx);
  midGBuf = await captureSingleFrame(midGIdx);
  preBBuf = await captureSingleFrame(preBIdx);
  midBBuf = await captureSingleFrame(midBIdx);
  extractor.set_roi_from_sync_frames(preGBuf, midGBuf, preBBuf, midBBuf);
  // Release temporary ROI buffers immediately
  preGBuf = new Uint8Array(0);
  midGBuf = new Uint8Array(0);
  preBBuf = new Uint8Array(0);
  midBBuf = new Uint8Array(0);

  // Build quick PTS -> presentation frame index lookup using sweep pointer
  let ptsCursor = Math.max(0, minFi - 2);
  const findFrameIdx = (ptsSec: number): number => {
    while (ptsCursor + 1 < sortedPts.length && (sortedPts[ptsCursor + 1] ?? 0) <= ptsSec + 0.002) {
      ptsCursor++;
    }
    // Check neighbor closeness
    let best = ptsCursor;
    let bestD = Math.abs((sortedPts[ptsCursor] ?? 0) - ptsSec);
    if (ptsCursor + 1 < sortedPts.length) {
      const d1 = Math.abs((sortedPts[ptsCursor + 1] ?? 0) - ptsSec);
      if (d1 < bestD) {
        best = ptsCursor + 1;
      }
    }
    return best;
  };

  const sStart = Math.max(0, sweepStart * frameStride - sampleMargin);
  const sEnd = Math.min(track.samples.length - 1, sweepEnd * frameStride + sampleMargin);
  let lastPushedFi = -1;
  let sweepFramesSeen = 0;
  const ptsStreamStride = Math.max(4, Math.round(approxFps / (frameStride * 6)));
  const framePreviewStride = Math.max(6, Math.round(approxFps / (frameStride * 3)));
  let runningStrictCount = 0;
  let runningWeakCount = 0;
  const sweepSpan = Math.max(1, sweepEnd - sweepStart);
  const provisionalMarks = [0.20, 0.42, 0.65, 0.86];
  let nextMarkIdx = 0;

  await decodeSampleRange(
    item.file,
    track,
    sStart,
    sEnd,
    (ptsSec, frame) => {
      const fi = findFrameIdx(ptsSec);
      if (fi < sweepStart || fi > sweepEnd || fi === lastPushedFi) return;
      if (!extractor.is_frame_needed(fi)) return;
      lastPushedFi = fi;
      drawRotatedToCanvas(frame, workCtx, workW, workH, track.rotationDeg);
      const img = workCtx.getImageData(0, 0, workW, workH);
      extractor.push_sweep_frame(fi, img.data as unknown as Uint8Array);
      sweepFramesSeen++;

      // Stream live 2D points smoothly regardless of FPS
      if (sweepFramesSeen % ptsStreamStride === 0) {
        const pts: LivePoint2D[] = JSON.parse(extractor.drain_recent_points()) as LivePoint2D[];
        if (pts.length > 0) {
          for (const p of pts) {
            if (p[3] === 2) runningStrictCount++;
            else if (p[3] === 1) runningWeakCount++;
          }
          post({
            type: 'video_points',
            id: item.id,
            points: pts,
            foundCount: runningStrictCount,
            weakCount: runningWeakCount,
          });
        }
      }

      // Stream live video frame backdrop (~3x/sec) zero-copy via ImageBitmap
      if (sweepFramesSeen % framePreviewStride === 1) {
        sendLiveFrame(item.id, workCanvas);
      }

      // Mid-sweep provisional 3D solve as pixels become certain
      const frac = (fi - sweepStart) / sweepSpan;
      const mark = provisionalMarks[nextMarkIdx];
      if (mark !== undefined && frac >= mark) {
        nextMarkIdx++;
        if (runningStrictCount >= 18) {
          const snap: ViewDetections = JSON.parse(extractor.snapshot_view()) as ViewDetections;
          const label = `PROVISIONAL • ${completedViews.length + 1}/${totalVideos} (${Math.round(frac * 100)}%)`;
          tryProvisionalSolve([...completedViews, snap], label, false);
        }
      }
    },
    (frac) => {
      post({ type: 'video_update', id: item.id, status: 'extracting', progress: 0.45 + frac * 0.53 });
    },
  );

  // Flush any trailing live points
  const tailPts: LivePoint2D[] = JSON.parse(extractor.drain_recent_points()) as LivePoint2D[];
  if (tailPts.length > 0) {
    for (const p of tailPts) {
      if (p[3] === 2) runningStrictCount++;
      else if (p[3] === 1) runningWeakCount++;
    }
    post({
      type: 'video_points',
      id: item.id,
      points: tailPts,
      foundCount: runningStrictCount,
      weakCount: runningWeakCount,
    });
  }

  // Keep maxFi referenced cleanly
  void maxFi;

  const view: ViewDetections = JSON.parse(extractor.finalize_view()) as ViewDetections;
  extractor.free();
  return view;
}

self.onmessage = async (ev: MessageEvent<WorkerRequest>) => {
  try {
    await ensureWasm();
    const msg = ev.data;

    if (msg.type === 'solve_only') {
      post({ type: 'phase', phase: 'solving', statusText: 'Solving 3D geometry...' });
      const solveCfg: SolveConfig = {
        auto_trim: msg.autoTrim,
        override_num_leds: msg.overrideNumLeds,
      };
      const res: SolveResult = JSON.parse(
        solve_3d_json(JSON.stringify(msg.views), JSON.stringify(solveCfg)),
      ) as SolveResult;
      post({ type: 'complete', result: res });
      return;
    }

    // Sequential one-video-at-a-time processing (low memory!), reusing cached views when present
    const cachedList = msg.videos.filter((v) => v.cached != null).map((v) => v.cached!);
    const pendingCount = msg.videos.length - cachedList.length;
    const goodViews: ViewDetections[] = [...cachedList];
    const failedNotices: string[] = [];

    if (pendingCount > 0) {
      post({
        type: 'phase',
        phase: 'processing',
        statusText:
          cachedList.length > 0
            ? `Keeping ${cachedList.length} cached • extracting ${pendingCount} new`
            : `Extracting 0 / ${msg.videos.length}`,
      });
    }

    for (let i = 0; i < msg.videos.length; i++) {
      const item = msg.videos[i];
      if (!item || item.cached != null) continue;
      post({
        type: 'phase',
        phase: 'processing',
        statusText: `Video ${i + 1}/${msg.videos.length}: ${item.name}`,
        activeVideoId: item.id,
      });

      try {
        const view = await processSingleVideo(
          item,
          msg.pattern,
          msg.numLeds,
          msg.nominalStepMs,
          goodViews,
          msg.videos.length,
        );
        goodViews.push(view);
        post({
          type: 'video_update',
          id: item.id,
          status: view.warnings.length > 0 ? 'warning' : 'done',
          progress: 1,
          foundCount: view.found_count,
          warnings: view.warnings,
          error: null,
          detections: view,
        });
        // Emit a provisional 3D update after each clip finishes if more pending clips remain
        const remainingPending = msg.videos.slice(i + 1).some((v) => v.cached == null);
        if (remainingPending) {
          tryProvisionalSolve(
            goodViews,
            `PROVISIONAL • ${goodViews.length}/${msg.videos.length} views`,
            msg.autoTrim,
          );
        }
      } catch (err) {
        const errMsg = err instanceof Error ? err.message : String(err);
        failedNotices.push(errMsg);
        post({
          type: 'video_update',
          id: item.id,
          status: 'error',
          progress: 0,
          error: errMsg,
          detections: null,
        });
      }
    }

    if (goodViews.length === 0) {
      post({
        type: 'fatal',
        error: failedNotices[0] ?? 'None of the videos could be decoded or synced.',
      });
      return;
    }

    post({ type: 'phase', phase: 'solving', statusText: 'Bundle adjustment (WASM)...' });
    const solveCfg: SolveConfig = {
      auto_trim: msg.autoTrim,
      override_num_leds: null,
    };
    const res: SolveResult = JSON.parse(
      solve_3d_json(JSON.stringify(goodViews), JSON.stringify(solveCfg)),
    ) as SolveResult;

    if (failedNotices.length > 0) {
      res.warnings = [...failedNotices, ...res.warnings];
    }
    post({ type: 'complete', result: res });
  } catch (err) {
    post({
      type: 'fatal',
      error: err instanceof Error ? err.message : String(err),
    });
  }
};
