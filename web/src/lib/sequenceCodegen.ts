import type { PatternMode, ShowSceneId, SolveResult } from '../types';
import { buildArduinoHeader } from './exporters';

export interface SequenceCodegenOptions {
  scenes: ShowSceneId[];
  dataPin: number;
  ledType: 'WS2811' | 'WS2812B' | 'WS2815';
  colorOrder: 'RGB' | 'GRB' | 'BRG';
  brightness: number;
  sceneSec: number;
  embedCoords: boolean;
  wledIp: string;
  floorCutoff: number;
}

export const SCENE_META: Array<{ id: ShowSceneId; label: string; fn: string; desc: string }> = [
  { id: 'candy_cane', label: 'Candy Cane', fn: 'sceneCandyCane', desc: 'Red & warm-white 3D helical ribbons' },
  { id: 'slicing_plane', label: 'Slicing Plane', fn: 'sceneSlicingPlane', desc: 'Tumbling emerald/crimson cut with gold razor edge' },
  { id: 'giant_bulbs', label: 'Giant Bulbs', fn: 'sceneGiantBulbs', desc: '4-color 3D Voronoi splotches alternating' },
  { id: 'aurora', label: 'Aurora', fn: 'sceneAurora', desc: 'Rippling emerald, cyan, and violet curtains' },
  { id: 'golden_garland', label: 'Golden Garland', fn: 'sceneGoldenGarland', desc: 'Spiral gold ribbons over deep pine + sparkles' },
  { id: 'spheres', label: 'Spheres', fn: 'sceneSpheres', desc: 'Expanding & contracting 3D holiday shells' },
  { id: 'snow', label: 'Snow', fn: 'sceneSnow', desc: 'Falling 3D snowflakes with bottom accumulation' },
  { id: 'flames', label: 'Flames', fn: 'sceneFlames', desc: 'Warm hearth embers rising through the cone' },
  { id: 'rainbow_helix', label: 'Rainbow Helix', fn: 'sceneRainbowHelix', desc: '3D helical rainbow bands climbing the tree' },
];

export function buildCalibrationFastLed(pattern: PatternMode, numLeds: number, stepMs: number): string {
  const ms = Math.round(stepMs);
  if (pattern === 'rgb_multiplex') {
    const slots = Math.ceil(numLeds / 3);
    return `#include <FastLED.h>

#define DATA_PIN   6
#define NUM_LEDS   ${numLeds}
#define SLOTS      ${slots}
#define STEP_MS    ${ms}

CRGB leds[NUM_LEDS];

void setup() {
  FastLED.addLeds<WS2811, DATA_PIN, RGB>(leds, NUM_LEDS);
  FastLED.setBrightness(255);
  FastLED.setDither(DISABLE_DITHER);
}

void loop() {
  // 1. GREEN start sync flash (1.0s) + 0.5s dark gap
  fill_solid(leds, NUM_LEDS, CRGB(0, 180, 0));
  FastLED.show(); delay(1000);
  FastLED.clear(true); delay(500);

  // 2. RGB 3x multiplex sweep (3 LEDs per ${ms}ms slot)
  for (int s = 0; s < SLOTS; s++) {
    FastLED.clear();
    leds[s] = CRGB(255, 0, 0);
    if (s + SLOTS < NUM_LEDS)     leds[s + SLOTS]     = CRGB(0, 255, 0);
    if (s + 2 * SLOTS < NUM_LEDS) leds[s + 2 * SLOTS] = CRGB(0, 0, 255);
    FastLED.show();
    delay(STEP_MS);
  }

  // 3. 0.5s dark gap + BLUE end sync flash (1.0s) + 2.0s pause
  FastLED.clear(true); delay(500);
  fill_solid(leds, NUM_LEDS, CRGB(0, 0, 200));
  FastLED.show(); delay(1000);
  FastLED.clear(true); delay(2000);
}
`;
  }

  return `#include <FastLED.h>

#define DATA_PIN   6
#define NUM_LEDS   ${numLeds}
#define STEP_MS    ${ms}

CRGB leds[NUM_LEDS];

void setup() {
  FastLED.addLeds<WS2811, DATA_PIN, RGB>(leds, NUM_LEDS);
  FastLED.setBrightness(255);
  FastLED.setDither(DISABLE_DITHER);
}

void loop() {
  // 1. GREEN start sync flash (1.0s) + 0.5s dark gap
  fill_solid(leds, NUM_LEDS, CRGB(0, 180, 0));
  FastLED.show(); delay(1000);
  FastLED.clear(true); delay(500);

  // 2. Sequential white sweep (1 LED at a time, ${ms}ms each)
  for (int i = 0; i < NUM_LEDS; i++) {
    FastLED.clear();
    leds[i] = CRGB::White;
    FastLED.show();
    delay(STEP_MS);
  }

  // 3. 0.5s dark gap + BLUE end sync flash (1.0s) + 2.0s pause
  FastLED.clear(true); delay(500);
  fill_solid(leds, NUM_LEDS, CRGB(0, 0, 200));
  FastLED.show(); delay(1000);
  FastLED.clear(true); delay(2000);
}
`;
}

export function buildCalibrationWledDdp(pattern: PatternMode, numLeds: number, stepMs: number): string {
  const sec = (stepMs / 1000).toFixed(3);
  const sweepBlock =
    pattern === 'rgb_multiplex'
      ? `slots = (NUM_LEDS + 2) // 3
for s in range(slots):
    buf = bytearray(NUM_LEDS * 3)
    buf[s * 3] = 255
    if s + slots < NUM_LEDS:     buf[(s + slots) * 3 + 1] = 255
    if s + 2 * slots < NUM_LEDS: buf[(s + 2 * slots) * 3 + 2] = 255
    send_ddp(buf); time.sleep(${sec})`
      : `for i in range(NUM_LEDS):
    buf = bytearray(NUM_LEDS * 3)
    buf[i*3 : i*3+3] = b"\\xff\\xff\\xff"
    send_ddp(buf); time.sleep(${sec})`;

  return `# Drive unmodified WLED / MoonModules over Wi-Fi (UDP DDP, port 4048)
import socket, struct, time

WLED_IP  = "192.168.1.50"   # <-- your WLED IP
NUM_LEDS = ${numLeds}
sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)

def send_ddp(rgb: bytes):
    max_chunk = 480 * 3
    for off in range(0, len(rgb), max_chunk):
        chunk = rgb[off : off + max_chunk]
        flags = 0x41 if off + len(chunk) >= len(rgb) else 0x40
        hdr = struct.pack("!BBBLH", flags, 0, 1, off, len(chunk))
        sock.sendto(hdr + chunk, (WLED_IP, 4048))

def solid(r, g, b):
    send_ddp(bytes([r, g, b]) * NUM_LEDS)

while True:
    solid(0, 180, 0); time.sleep(1.0)   # GREEN start sync
    solid(0, 0, 0);   time.sleep(0.5)   # dark gap
    ${sweepBlock}
    solid(0, 0, 0);   time.sleep(0.5)   # dark gap
    solid(0, 0, 200); time.sleep(1.0)   # BLUE end sync
    solid(0, 0, 0);   time.sleep(2.0)   # pause between clips
`;
}

const FASTLED_SCENE_BODIES: Record<ShowSceneId, string> = {
  candy_cane: `void sceneCandyCane(unsigned long durMs) {
  unsigned long t0 = millis();
  uint16_t t = 0;
  const CRGB RED(255, 0, 0), WHITE(255, 225, 190);
  while (millis() - t0 < durMs) {
    uint8_t phase = (uint8_t)(t * 3);
    for (int i = 0; i < MAPPED_NUM_LEDS; i++) {
      uint8_t wave = sin8((uint8_t)((uint16_t)ledAngle(i) * 2 + (uint16_t)ledHeight(i) * 3 - phase));
      uint8_t mix = (wave > 165) ? 255 : (wave < 90) ? 0 : (uint8_t)(((uint16_t)(wave - 90) * 255) / 75);
      leds[i] = lerpColor(RED, WHITE, mix);
    }
    FastLED.show(); delay(12); t++;
  }
}`,
  slicing_plane: `void sceneSlicingPlane(unsigned long durMs) {
  unsigned long t0 = millis();
  uint16_t t = 0;
  const CRGB CRIMSON(220, 0, 12), EMERALD(0, 200, 35), GOLD(255, 210, 70);
  while (millis() - t0 < durMs) {
    uint8_t az = (uint8_t)(t * 2), tilt = (uint8_t)t;
    int16_t sinT = ssin8(tilt), cosT = scos8(tilt);
    int16_t nx = (scos8(az) * cosT) >> 7, ny = (ssin8(az) * cosT) >> 7, nz = sinT;
    int16_t off = (ssin8((uint8_t)(t * 3)) * 55) >> 7;
    for (int i = 0; i < MAPPED_NUM_LEDS; i++) {
      int16_t d = (int16_t)(((int32_t)nx * ledX(i) + (int32_t)ny * ledY(i) + (int32_t)nz * ledZ(i)) >> 7) - off;
      int16_t ad = d < 0 ? -d : d;
      CRGB side = (d >= 0) ? EMERALD : CRIMSON;
      leds[i] = (ad < 18) ? lerpColor(side, GOLD, (uint8_t)(((18 - ad) * 255) / 18)) : side;
    }
    FastLED.show(); delay(12); t++;
  }
}`,
  giant_bulbs: `void sceneGiantBulbs(unsigned long durMs) {
  static const int8_t CENTERS[12][3] = {
    { 36,  0,-56},{-18, 32,-54},{-18,-32,-52},{  0, 34,-24},
    { 30,-20,-22},{-32,-12,-20},{ 24, 18, 12},{-24, 18, 14},
    {  0,-28, 16},{ 16,  0, 48},{-14, 10, 50},{  0, -8, 86}
  };
  static const CRGB PAL[4] = { CRGB(255,10,0), CRGB(0,220,30), CRGB(0,75,255), CRGB(255,175,0) };
  unsigned long t0 = millis();
  uint16_t t = 0;
  while (millis() - t0 < durMs) {
    uint8_t step = (uint8_t)(t / 44);
    uint8_t frac = (uint8_t)(((uint16_t)(t % 44) * 255) / 44);
    uint8_t mix = (frac < 190) ? 0 : (uint8_t)(((uint16_t)(frac - 190) * 255) / 65);
    for (int i = 0; i < MAPPED_NUM_LEDS; i++) {
      int8_t x = ledX(i), y = ledY(i), z = ledZ(i);
      uint8_t best = 0; uint16_t d1 = 65535, d2 = 65535;
      for (uint8_t c = 0; c < 12; c++) {
        uint16_t d = approxDist3D(x - CENTERS[c][0], y - CENTERS[c][1], z - CENTERS[c][2]);
        if (d < d1) { d2 = d1; d1 = d; best = c; } else if (d < d2) { d2 = d; }
      }
      CRGB col = lerpColor(PAL[(best + step) & 3], PAL[(best + step + 1) & 3], mix);
      uint8_t edge = (d2 - d1 < 10) ? (uint8_t)(90 + ((d2 - d1) * 16)) : 255;
      leds[i] = col.nscale8_video(edge);
    }
    FastLED.show(); delay(14); t++;
  }
}`,
  aurora: `void sceneAurora(unsigned long durMs) {
  unsigned long t0 = millis();
  uint16_t t = 0;
  while (millis() - t0 < durMs) {
    uint8_t t1 = (uint8_t)(t * 2), t2 = (uint8_t)(t * 3);
    for (int i = 0; i < MAPPED_NUM_LEDS; i++) {
      uint8_t a = ledAngle(i), h = ledHeight(i);
      uint8_t curtain = (uint8_t)(((uint16_t)sin8(a * 2 + t1) + sin8(a * 3 - t2 + (h >> 1))) >> 1);
      uint8_t hue = (uint8_t)(92 + (((uint16_t)curtain * 68) >> 8) + (((uint16_t)h * 42) >> 8));
      uint8_t val = qadd8(45, scale8(curtain, 210));
      leds[i] = CHSV(hue, 235, val);
    }
    FastLED.show(); delay(14); t++;
  }
}`,
  golden_garland: `void sceneGoldenGarland(unsigned long durMs) {
  unsigned long t0 = millis();
  uint16_t t = 0;
  const CRGB PINE(4, 34, 8), GOLD(255, 195, 45);
  while (millis() - t0 < durMs) {
    uint8_t phase = (uint8_t)(t * 2);
    for (int i = 0; i < MAPPED_NUM_LEDS; i++) {
      uint8_t g1 = (uint8_t)(ledHeight(i) * 4 + ledAngle(i) - phase);
      uint8_t g2 = (uint8_t)(ledHeight(i) * 4 + ledAngle(i) + 128 - phase);
      uint8_t d = min(angleDiff(g1, 0), angleDiff(g2, 0));
      leds[i] = (d < 28) ? lerpColor(PINE, GOLD, (uint8_t)(((28 - d) * 255) / 28)) : PINE;
    }
    for (uint8_t s = 0; s < 10; s++) leds[random16(MAPPED_NUM_LEDS)] = CRGB(255, 240, 180);
    FastLED.show(); delay(16); t++;
  }
}`,
  spheres: `void sceneSpheres(unsigned long durMs) {
  static const CRGB PAL[4] = { CRGB(255,15,0), CRGB(0,220,40), CRGB(255,195,30), CRGB(180,235,255) };
  unsigned long t0 = millis();
  uint16_t t = 0;
  while (millis() - t0 < durMs) {
    int16_t cz = (ssin8((uint8_t)(t * 2)) * 55) >> 7;
    uint16_t rad = (t * 4) % 160;
    CRGB col = PAL[((t * 4) / 160) & 3];
    for (int i = 0; i < MAPPED_NUM_LEDS; i++) {
      uint16_t d = approxDist3D(ledX(i), ledY(i), ledZ(i) - cz);
      uint16_t ad = (d > rad) ? (d - rad) : (rad - d);
      leds[i] = (ad < 24) ? col.nscale8_video((uint8_t)(((24 - ad) * 255) / 24)) : CRGB(4, 14, 24);
    }
    FastLED.show(); delay(12); t++;
  }
}`,
  snow: `void sceneSnow(unsigned long durMs) {
  unsigned long t0 = millis();
  uint16_t t = 0;
  const CRGB SKY(6, 18, 52), SNOW(215, 238, 255);
  while (millis() - t0 < durMs) {
    for (int i = 0; i < MAPPED_NUM_LEDS; i++) {
      uint8_t h = ledHeight(i), a = ledAngle(i);
      uint8_t drift = (uint8_t)((uint16_t)h * 3 + t * 4 + (a * 7));
      uint8_t flake = sin8(drift);
      uint8_t base = (h < 34) ? (uint8_t)(((34 - h) * 180) / 34) : 0;
      uint8_t mix = (flake > 235) ? 255 : base;
      leds[i] = lerpColor(SKY, SNOW, mix);
    }
    FastLED.show(); delay(16); t++;
  }
}`,
  flames: `void sceneFlames(unsigned long durMs) {
  unsigned long t0 = millis();
  uint16_t t = 0;
  while (millis() - t0 < durMs) {
    for (int i = 0; i < MAPPED_NUM_LEDS; i++) {
      uint8_t h = ledHeight(i), a = ledAngle(i);
      uint8_t n = inoise8((uint16_t)a * 3, (uint16_t)h * 3 - t * 14);
      uint8_t heat = qsub8(qadd8(scale8(255 - h, 185), scale8(n, 145)), 55);
      leds[i] = HeatColor(heat);
    }
    FastLED.show(); delay(14); t++;
  }
}`,
  rainbow_helix: `void sceneRainbowHelix(unsigned long durMs) {
  unsigned long t0 = millis();
  uint16_t t = 0;
  while (millis() - t0 < durMs) {
    uint8_t phase = (uint8_t)(t * 3);
    for (int i = 0; i < MAPPED_NUM_LEDS; i++) {
      uint8_t hue = (uint8_t)(ledAngle(i) + (uint16_t)ledHeight(i) * 2 - phase);
      leds[i] = CHSV(hue, 240, 235);
    }
    FastLED.show(); delay(14); t++;
  }
}`,
};

export function buildFastLedShowSketch(
  result: SolveResult | null,
  opts: SequenceCodegenOptions,
): string {
  const numLeds = result?.num_leds ?? 450;
  const activeScenes = opts.scenes.length > 0 ? opts.scenes : (['candy_cane'] as ShowSceneId[]);
  const coordsBlock =
    opts.embedCoords && result
      ? buildArduinoHeader(result)
      : `// Place exported led_coords.h in the same sketch folder\n#include "led_coords.h"\n`;

  const sceneDefs = activeScenes.map((id) => FASTLED_SCENE_BODIES[id]).join('\n\n');
  const loopCalls = activeScenes
    .map((id) => {
      const meta = SCENE_META.find((m) => m.id === id)!;
      return `  ${meta.fn}(SCENE_MS); fadeOut();`;
    })
    .join('\n');

  return `// TreeMap 3D — Generated Standalone 3D Holiday Show
// Scenes: ${activeScenes.map((id) => SCENE_META.find((m) => m.id === id)?.label ?? id).join(', ')}
// LEDs: ${numLeds} | Pin: ${opts.dataPin} | ${opts.ledType} (${opts.colorOrder})

#include <FastLED.h>

${coordsBlock}
#define DATA_PIN   ${opts.dataPin}
#define BRIGHTNESS ${opts.brightness}
#define SCENE_MS   ${opts.sceneSec}000ul

CRGB leds[MAPPED_NUM_LEDS];

inline int16_t ssin8(uint8_t a) { return (int16_t)sin8(a) - 128; }
inline int16_t scos8(uint8_t a) { return (int16_t)cos8(a) - 128; }

inline uint16_t approxDist3D(int16_t dx, int16_t dy, int16_t dz) {
  uint16_t a = dx < 0 ? -dx : dx, b = dy < 0 ? -dy : dy, c = dz < 0 ? -dz : dz;
  if (a < b) { uint16_t t = a; a = b; b = t; }
  if (a < c) { uint16_t t = a; a = c; c = t; }
  if (b < c) { uint16_t t = b; b = c; c = t; }
  return a + ((b * 3) >> 3) + (c >> 2);
}

inline uint8_t angleDiff(uint8_t a, uint8_t b) {
  uint8_t d = a - b;
  return (d > 128) ? (uint8_t)(256 - d) : d;
}

inline uint8_t lerpU8(uint8_t a, uint8_t b, uint8_t t) {
  if (t == 0) return a;
  if (t == 255) return b;
  return (uint8_t)(((uint16_t)a * (256 - t) + (uint16_t)b * t) >> 8);
}

inline CRGB lerpColor(const CRGB &a, const CRGB &b, uint8_t t) {
  return CRGB(lerpU8(a.r, b.r, t), lerpU8(a.g, b.g, t), lerpU8(a.b, b.b, t));
}

void fadeOut() {
  for (uint8_t s = 0; s < 16; s++) {
    for (int i = 0; i < MAPPED_NUM_LEDS; i++) leds[i].fadeToBlackBy(40);
    FastLED.show(); delay(18);
  }
  FastLED.clear(true);
}

${sceneDefs}

void setup() {
  FastLED.addLeds<${opts.ledType}, DATA_PIN, ${opts.colorOrder}>(leds, MAPPED_NUM_LEDS);
  FastLED.setBrightness(BRIGHTNESS);
  FastLED.setDither(DISABLE_DITHER);
  FastLED.clear(true);
}

void loop() {
${loopCalls}
}
`;
}

export function buildWledDdpShowScript(
  result: SolveResult | null,
  opts: SequenceCodegenOptions,
): string {
  const activeScenes = opts.scenes.length > 0 ? opts.scenes : (['candy_cane'] as ShowSceneId[]);
  const scale = (opts.brightness / 255).toFixed(2);
  const coordLoader =
    opts.embedCoords && result
      ? `LEDS = [\n${result.leds
          .map(
            (l) =>
              `    (${l.x.toFixed(4)}, ${l.y.toFixed(4)}, ${l.z.toFixed(4)}, ${l.angle}, ${l.height}),`,
          )
          .join('\n')}\n]`
      : `# Load the JSON exported from TreeMap 3D ("JSON" button in sidebar)\nwith open("led_coords_3d.json") as f:\n    _data = json.load(f)\nLEDS = [(l["x"], l["y"], l["z"], l["angle"], l["height"]) for l in _data["leds"]]`;

  return `#!/usr/bin/env python3
"""
TreeMap 3D — Live 3D Show Streamer for WLED / MoonModules (UDP DDP, port 4048)
Scenes: ${activeScenes.map((id) => SCENE_META.find((m) => m.id === id)?.label ?? id).join(', ')}
Run: python3 wled_show_3d.py
"""
import colorsys, json, math, socket, struct, time

WLED_IP      = "${opts.wledIp}"
SCENE_SEC    = ${opts.sceneSec}
BRIGHTNESS   = ${scale}
FLOOR_CUTOFF = ${opts.floorCutoff.toFixed(2)}
SCENES       = ${JSON.stringify(activeScenes)}

${coordLoader}

sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)

def send_ddp(rgb: bytes):
    max_chunk = 480 * 3
    for off in range(0, len(rgb), max_chunk):
        chunk = rgb[off : off + max_chunk]
        flags = 0x41 if off + len(chunk) >= len(rgb) else 0x40
        hdr = struct.pack("!BBBLH", flags, 0, 1, off, len(chunk))
        sock.sendto(hdr + chunk, (WLED_IP, 4048))

def lerp(a, b, t):
    t = max(0.0, min(1.0, t))
    return (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t)

BULB_CENTERS = [
    (0.28, 0.0, -0.44), (-0.14, 0.25, -0.42), (-0.14, -0.25, -0.41),
    (0.0, 0.27, -0.19), (0.24, -0.16, -0.17), (-0.25, -0.09, -0.16),
    (0.19, 0.14, 0.09), (-0.19, 0.14, 0.11), (0.0, -0.22, 0.12),
    (0.13, 0.0, 0.38), (-0.11, 0.08, 0.39), (0.0, -0.06, 0.68),
]
BULB_PAL = [(1.0, 0.04, 0.0), (0.0, 0.86, 0.12), (0.0, 0.30, 1.0), (1.0, 0.69, 0.0)]

def eval_led(scene: str, x: float, y: float, z: float, ang: int, h: int, t: float):
    if z < FLOOR_CUTOFF:
        return (0.0, 0.0, 0.0)
    a = ang / 255.0
    hn = h / 255.0
    if scene == "candy_cane":
        w = 0.5 + 0.5 * math.sin((a * 2.0 + hn * 3.0 - t * 0.45) * math.tau)
        mix = 1.0 if w > 0.65 else 0.0 if w < 0.35 else (w - 0.35) / 0.30
        return lerp((1.0, 0.0, 0.0), (1.0, 0.88, 0.74), mix)
    if scene == "slicing_plane":
        az, tilt = t * 0.9, t * 0.45
        nx, ny, nz = math.cos(az) * math.cos(tilt), math.sin(az) * math.cos(tilt), math.sin(tilt)
        d = (x * nx + y * ny + z * nz) - 0.35 * math.sin(t * 1.1)
        side = (0.0, 0.78, 0.14) if d >= 0 else (0.86, 0.0, 0.05)
        return lerp(side, (1.0, 0.82, 0.27), max(0.0, 1.0 - abs(d) / 0.14))
    if scene == "giant_bulbs":
        step = int(t / 1.8)
        frac = (t / 1.8) % 1.0
        mix = 0.0 if frac < 0.75 else (frac - 0.75) / 0.25
        ds = sorted(((math.dist((x, y, z), c), idx) for idx, c in enumerate(BULB_CENTERS)))
        c0 = BULB_PAL[(ds[0][1] + step) % 4]
        c1 = BULB_PAL[(ds[0][1] + step + 1) % 4]
        edge = min(1.0, 0.35 + (ds[1][0] - ds[0][0]) / 0.09)
        r, g, b = lerp(c0, c1, mix)
        return (r * edge, g * edge, b * edge)
    if scene == "aurora":
        curt = 0.5 + 0.25 * math.sin((a * 2.0 + t * 0.32) * math.tau) + 0.25 * math.sin((a * 3.0 - t * 0.45 + hn * 0.5) * math.tau)
        return colorsys.hsv_to_rgb((0.36 + curt * 0.26 + hn * 0.16) % 1.0, 0.92, 0.18 + 0.82 * curt)
    if scene == "golden_garland":
        g1 = (hn * 4.0 + a - t * 0.25) % 1.0
        g2 = (g1 + 0.5) % 1.0
        d = min(g1, 1.0 - g1, g2, 1.0 - g2)
        return lerp((0.02, 0.14, 0.03), (1.0, 0.76, 0.18), max(0.0, 1.0 - d / 0.11))
    if scene == "spheres":
        cz = 0.4 * math.sin(t * 0.8)
        rad = (t * 0.65) % 1.25
        col = [(1.0, 0.06, 0.0), (0.0, 0.86, 0.16), (1.0, 0.76, 0.12), (0.70, 0.92, 1.0)][int(t * 0.65 / 1.25) % 4]
        k = max(0.0, 1.0 - abs(math.dist((x, y, z), (0.0, 0.0, cz)) - rad) / 0.18)
        return (col[0] * k, col[1] * k, col[2] * k) if k > 0 else (0.02, 0.06, 0.10)
    if scene == "snow":
        flake = 0.5 + 0.5 * math.sin((hn * 3.0 + t * 0.85 + a * 7.0) * math.tau)
        base = max(0.0, (0.14 - hn) / 0.14) * 0.7
        return lerp((0.02, 0.07, 0.20), (0.85, 0.94, 1.0), 1.0 if flake > 0.92 else base)
    if scene == "flames":
        flick = 0.5 + 0.5 * math.sin((a * 5.0 + hn * 3.0 - t * 2.4) * math.tau)
        heat = max(0.0, min(1.0, (1.0 - hn) * 0.8 + flick * 0.45 - 0.15))
        return (min(1.0, heat * 1.8), max(0.0, min(1.0, (heat - 0.35) * 1.6)), max(0.0, (heat - 0.75) * 2.5))
    # rainbow_helix
    return colorsys.hsv_to_rgb((a + hn * 2.0 - t * 0.35) % 1.0, 0.95, 0.92)

def main():
    t0 = time.monotonic()
    buf = bytearray(len(LEDS) * 3)
    while True:
        t = time.monotonic() - t0
        scene = SCENES[int(t // SCENE_SEC) % len(SCENES)]
        for i, (x, y, z, ang, h) in enumerate(LEDS):
            r, g, b = eval_led(scene, x, y, z, ang, h, t)
            buf[3 * i]     = int(max(0.0, min(1.0, r)) * 255 * BRIGHTNESS)
            buf[3 * i + 1] = int(max(0.0, min(1.0, g)) * 255 * BRIGHTNESS)
            buf[3 * i + 2] = int(max(0.0, min(1.0, b)) * 255 * BRIGHTNESS)
        send_ddp(buf)
        time.sleep(1.0 / 30.0)

if __name__ == "__main__":
    main()
`;
}
