declare module 'mp4box' {
  export interface MP4ArrayBuffer extends ArrayBuffer {
    fileStart: number;
  }

  export interface VideoTrack {
    id: number;
    codec: string;
    timescale: number;
    matrix?: Int32Array | number[];
    video: {
      width: number;
      height: number;
    };
  }

  export interface Info {
    videoTracks: VideoTrack[];
  }

  export interface Sample {
    number: number;
    data: Uint8Array;
    offset?: number;
    size: number;
    cts: number;
    dts: number;
    timescale: number;
    duration: number;
    is_sync: boolean;
  }

  export interface ISOFile {
    onError: (e: string) => void;
    onReady: (info: Info) => void;
    onSamples: (id: number, user: unknown, samples: Sample[]) => void;
    setExtractionOptions: (id: number, user: unknown, options: { nbSamples?: number }) => void;
    releaseUsedSamples: (id: number, sampleNumber: number) => void;
    start: () => void;
    flush: () => void;
    appendBuffer: (buffer: MP4ArrayBuffer) => number | undefined;
    getTrackById: (id: number) => unknown;
  }

  export class DataStream {
    static BIG_ENDIAN: number;
    buffer: ArrayBuffer;
    position: number;
    constructor(buffer?: ArrayBuffer, byteOffset?: number, endianness?: number);
  }

  export function createFile(): ISOFile;
}
