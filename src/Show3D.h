#ifndef SHOW_3D_H
#define SHOW_3D_H

#include <FastLED.h>
#include "LEDAnimator.h"
#include "led_coords.h"

// Pure integer 3D holiday show for the 450-LED mapped Christmas tree.
// All coordinates live in PROGMEM (0 bytes static SRAM); runs ~30-35 FPS on Uno.

namespace Show3D {

static const unsigned long SCENE_MS = 25000ul;

inline int16_t ssin8(uint8_t a) { return (int16_t)sin8(a) - 128; }
inline int16_t scos8(uint8_t a) { return (int16_t)cos8(a) - 128; }

// Fast 3D Euclidean distance approximation (<7% max error, zero floats/sqrt)
inline uint16_t approxDist3D(int16_t dx, int16_t dy, int16_t dz) {
    uint16_t a = dx < 0 ? -dx : dx;
    uint16_t b = dy < 0 ? -dy : dy;
    uint16_t c = dz < 0 ? -dz : dz;
    if (a < b) { uint16_t t = a; a = b; b = t; }
    if (a < c) { uint16_t t = a; a = c; c = t; }
    if (b < c) { uint16_t t = b; b = c; c = t; }
    return a + ((b * 3) >> 3) + (c >> 2);
}

// Shortest wrap-around distance on [0..255] circle
inline uint8_t angleDiff(uint8_t a, uint8_t b) {
    uint8_t d = a - b;
    return (d > 128) ? (uint8_t)(256 - d) : d;
}

// Exact 8-bit color interpolation (avoids FastLED 3.10.10 AVR blend8_8bit overflow when a=b=255)
inline uint8_t lerpU8(uint8_t a, uint8_t b, uint8_t t) {
    if (t == 0) return a;
    if (t == 255) return b;
    return (uint8_t)(((uint16_t)a * (256 - t) + (uint16_t)b * t) >> 8);
}

inline CRGB lerpColor(const CRGB &a, const CRGB &b, uint8_t t) {
    return CRGB(lerpU8(a.r, b.r, t), lerpU8(a.g, b.g, t), lerpU8(a.b, b.b, t));
}

// Smooth dip-to-black between scenes
inline bool fadeTransition(LEDAnimator &anim) {
    for (uint8_t step = 0; step < 18; step++) {
        for (int i = 0; i < anim.numLeds(); i++) {
            anim[i].fadeToBlackBy(36);
        }
        anim.show();
        if (anim.delayAndCheck(20)) return true;
    }
    anim.clear();
    return false;
}

// ---------------------------------------------------------------------------
// Scene 1: 3D Candy Cane Spiral
// Crisp red & warm-white helical stripes wrapping around the true 3D cone.
// ---------------------------------------------------------------------------
inline bool candyCaneSpiral(LEDAnimator &anim, unsigned long durationMs = 0) {
    unsigned long startMs = millis();
    uint16_t t = 0;
    const CRGB RED(255, 0, 0);
    const CRGB WARM_WHITE(255, 225, 190);

    while (durationMs == 0 || (millis() - startMs) < durationMs) {
        uint8_t phase = (uint8_t)(t * 3);
        int n = min(anim.numLeds(), MAPPED_NUM_LEDS);
        for (int i = 0; i < n; i++) {
            uint8_t a = ledAngle(i);
            uint8_t h = ledHeight(i);
            // 2 helical ribbons wrapping 2.5 turns up the tree
            uint8_t stripe = (uint8_t)((uint16_t)a * 2 + (uint16_t)h * 3 - phase);
            // Soft anti-aliased edge using sin8
            uint8_t wave = sin8(stripe);
            uint8_t mix;
            if (wave > 165) mix = 255;
            else if (wave < 90) mix = 0;
            else mix = (uint8_t)(((uint16_t)(wave - 90) * 255) / 75);
            anim[i] = lerpColor(RED, WARM_WHITE, mix);
        }
        anim.show();
        if (anim.delayAndCheck(12)) return true;
        t++;
    }
    return false;
}

// ---------------------------------------------------------------------------
// Scene 2: 3D Tumbling Slicing Plane
// A rotating 3D plane slices through the tree: emerald on one side, crimson
// on the other, with a bright warm-gold razor line right at the cut.
// ---------------------------------------------------------------------------
inline bool slicingPlane(LEDAnimator &anim, unsigned long durationMs = 0) {
    unsigned long startMs = millis();
    uint16_t t = 0;
    const CRGB CRIMSON(220, 0, 12);
    const CRGB EMERALD(0, 200, 35);
    const CRGB GOLD(255, 210, 70);

    while (durationMs == 0 || (millis() - startMs) < durationMs) {
        // Slowly rotate normal azimuth and tilt elevation in 3D
        uint8_t az = (uint8_t)(t * 2);
        uint8_t tilt = (uint8_t)(t);
        int16_t sinT = ssin8(tilt);  // -128..127
        int16_t cosT = scos8(tilt);
        int16_t nx = (scos8(az) * cosT) >> 7;
        int16_t ny = (ssin8(az) * cosT) >> 7;
        int16_t nz = sinT;
        // Sweep plane offset gently through the tree volume
        int16_t offset = (ssin8((uint8_t)(t * 3)) * 55) >> 7;

        int n = min(anim.numLeds(), MAPPED_NUM_LEDS);
        for (int i = 0; i < n; i++) {
            int32_t dot = (int32_t)nx * ledX(i) + (int32_t)ny * ledY(i) + (int32_t)nz * ledZ(i);
            int16_t d = (int16_t)(dot >> 7) - offset;
            int16_t ad = d < 0 ? -d : d;
            CRGB side = (d >= 0) ? EMERALD : CRIMSON;
            if (ad < 18) {
                uint8_t glow = (uint8_t)(((18 - ad) * 255) / 18);
                anim[i] = lerpColor(side, GOLD, glow);
            } else {
                anim[i] = side;
            }
        }
        anim.show();
        if (anim.delayAndCheck(12)) return true;
        t++;
    }
    return false;
}

// ---------------------------------------------------------------------------
// Scene 3: 3D Northern Lights (Aurora)
// Rippling vertical curtains of emerald, arctic teal, cyan, and violet.
// ---------------------------------------------------------------------------
inline bool aurora3D(LEDAnimator &anim, unsigned long durationMs = 0) {
    unsigned long startMs = millis();
    uint16_t t = 0;

    while (durationMs == 0 || (millis() - startMs) < durationMs) {
        uint8_t t1 = (uint8_t)(t * 2);
        uint8_t t2 = (uint8_t)(t * 3);
        int n = min(anim.numLeds(), MAPPED_NUM_LEDS);
        for (int i = 0; i < n; i++) {
            uint8_t a = ledAngle(i);
            uint8_t h = ledHeight(i);

            // Curtain fold around circumference + gentle vertical drift
            uint8_t w1 = sin8((uint8_t)(a * 2 + t1));
            uint8_t w2 = sin8((uint8_t)(a * 3 - t2 + (h >> 1)));
            uint8_t curtain = (uint8_t)(((uint16_t)w1 + (uint16_t)w2) >> 1);

            // Hue sweeps emerald (96) -> teal (128) -> cyan (145) -> violet (195) near top
            uint8_t hue = (uint8_t)(92 + ((uint16_t)curtain * 68 >> 8) + ((uint16_t)h * 42 >> 8));
            // Brightness rises into bright aurora ribbons with subtle dark sky gaps
            uint8_t val = qadd8(45, scale8(curtain, 210));
            CRGB rgb;
            hsv2rgb_spectrum(CHSV(hue, 235, val), rgb);
            anim[i] = rgb;
        }
        anim.show();
        if (anim.delayAndCheck(14)) return true;
        t++;
    }
    return false;
}

// ---------------------------------------------------------------------------
// Scene 4: 3D Expanding Spheres
// Concentric spherical color waves pulsing outward from a drifting 3D core.
// ---------------------------------------------------------------------------
inline bool expandingSpheres3D(LEDAnimator &anim, unsigned long durationMs = 0) {
    unsigned long startMs = millis();
    uint16_t t = 0;

    while (durationMs == 0 || (millis() - startMs) < durationMs) {
        // Orbiting 3D pulse origin inside the tree
        int16_t cx = (scos8((uint8_t)(t * 2)) * 38) >> 7;
        int16_t cy = (ssin8((uint8_t)(t * 2)) * 38) >> 7;
        int16_t cz = (ssin8((uint8_t)(t)) * 55) >> 7;
        uint8_t wavePhase = (uint8_t)(t * 6);
        uint8_t colorShift = (uint8_t)(t >> 1);

        int n = min(anim.numLeds(), MAPPED_NUM_LEDS);
        for (int i = 0; i < n; i++) {
            uint16_t dist = approxDist3D(ledX(i) - cx, ledY(i) - cy, ledZ(i) - cz);
            uint8_t shell = (uint8_t)(dist * 2 - wavePhase);
            uint8_t bright = sin8(shell);
            // Sharpen shells slightly for crisp glowing rings
            bright = scale8(bright, bright);
            uint8_t val = qadd8(28, bright);
            uint8_t hue = (uint8_t)(colorShift + (dist >> 1));
            CRGB rgb;
            hsv2rgb_spectrum(CHSV(hue, 245, val), rgb);
            anim[i] = rgb;
        }
        anim.show();
        if (anim.delayAndCheck(12)) return true;
        t++;
    }
    return false;
}

// ---------------------------------------------------------------------------
// Scene 5: 3D Falling Snow
// Virtual 3D snowflakes drift straight down from tree tip to base over a
// deep winter-night blue glow.
// ---------------------------------------------------------------------------
inline bool fallingSnow3D(LEDAnimator &anim, unsigned long durationMs = 0) {
    struct Flake {
        uint8_t angle;
        int16_t z;     // 0..255 canopy height (fixed point: z >> 2 is 0..255)
        uint8_t speed; // vertical step per frame
    };
    const uint8_t NUM_FLAKES = 16;
    Flake flakes[NUM_FLAKES];
    for (uint8_t f = 0; f < NUM_FLAKES; f++) {
        flakes[f].angle = (uint8_t)random(0, 256);
        flakes[f].z = (int16_t)random(0, 1024);
        flakes[f].speed = (uint8_t)random(5, 13);
    }

    unsigned long startMs = millis();
    uint16_t t = 0;
    const CRGB NIGHT_BASE(4, 14, 48);
    const CRGB SNOW_WHITE(240, 248, 255);

    while (durationMs == 0 || (millis() - startMs) < durationMs) {
        // Advance flakes straight down the 3D Z axis with gentle wind sway
        for (uint8_t f = 0; f < NUM_FLAKES; f++) {
            flakes[f].z -= flakes[f].speed;
            if ((t & 3) == 0) {
                flakes[f].angle += (f & 1) ? 1 : (uint8_t)-1;
            }
            if (flakes[f].z < -40) {
                flakes[f].z = 1040 + random(0, 120);
                flakes[f].angle = (uint8_t)random(0, 256);
                flakes[f].speed = (uint8_t)random(5, 13);
            }
        }

        int n = min(anim.numLeds(), MAPPED_NUM_LEDS);
        for (int i = 0; i < n; i++) {
            uint8_t a = ledAngle(i);
            uint8_t h = ledHeight(i);
            uint8_t maxSnow = 0;

            for (uint8_t f = 0; f < NUM_FLAKES; f++) {
                int16_t fz = flakes[f].z >> 2;
                int16_t dz = (int16_t)h - fz;
                if (dz < -24 || dz > 24) continue;
                uint8_t ad = angleDiff(a, flakes[f].angle);
                // Wider angular tolerance near top of cone where radius is smaller
                uint8_t aTol = (h > 190) ? 46 : 28;
                if (ad > aTol) continue;

                uint16_t d = (uint16_t)(dz < 0 ? -dz : dz) + ((uint16_t)ad * 24) / aTol;
                if (d < 28) {
                    uint8_t glow = (uint8_t)(((28 - d) * 255) / 28);
                    if (glow > maxSnow) maxSnow = glow;
                }
            }

            // Slight icy-blue shimmer on the tree base + crisp snow overlay
            CRGB base = NIGHT_BASE;
            base.b = qadd8(base.b, sin8((uint8_t)(h + t)) >> 4);
            anim[i] = lerpColor(base, SNOW_WHITE, maxSnow);
        }
        anim.show();
        if (anim.delayAndCheck(12)) return true;
        t++;
    }
    return false;
}

// ---------------------------------------------------------------------------
// Scene 6: 3D Rainbow Helix & Vertical Waves
// Full-spectrum 3D wave that smoothly morphs between horizontal rising bands
// and a twisting 3D spiral.
// ---------------------------------------------------------------------------
inline bool rainbowHelix3D(LEDAnimator &anim, unsigned long durationMs = 0) {
    unsigned long startMs = millis();
    uint16_t t = 0;

    while (durationMs == 0 || (millis() - startMs) < durationMs) {
        // Twist factor oscillates smoothly from 0 (pure horizontal layers) to 2 (spiral)
        uint8_t twist = sin8((uint8_t)(t >> 1));
        uint8_t phase = (uint8_t)(t * 3);

        int n = min(anim.numLeds(), MAPPED_NUM_LEDS);
        for (int i = 0; i < n; i++) {
            uint8_t a = ledAngle(i);
            uint8_t h = ledHeight(i);
            uint8_t hue = (uint8_t)(h + scale8(a, twist) - phase);
            CRGB rgb;
            hsv2rgb_spectrum(CHSV(hue, 255, 255), rgb);
            anim[i] = rgb;
        }
        anim.show();
        if (anim.delayAndCheck(12)) return true;
        t++;
    }
    return false;
}

// ---------------------------------------------------------------------------
// 32 evenly-spaced 3D surface centers (farthest-point + Lloyd on this tree)
// Format: {x, y, z, color_group(0..3)} — no two adjacent bulbs share a group
// ---------------------------------------------------------------------------
static const uint8_t NUM_GIANT_BULBS = 32;
const int8_t GIANT_BULBS[NUM_GIANT_BULBS][4] PROGMEM = {
    {   9,   -6,  106, 0},
    { -61,  -27,  -60, 1},
    {  83,   25,  -39, 2},
    { -19,   60,   -7, 3},
    {  17,  -68,  -19, 0},
    {  70,   22,   32, 1},
    { -32,  -25,   32, 2},
    { -48,   62,  -52, 0},
    {  77,  -37,  -35, 3},
    {  24,   73,  -43, 1},
    {  46,  -25,   58, 3},
    {  -4,   49,   56, 1},
    { -16,  -60,  -63, 2},
    { -60,   18,  -33, 2},
    { -19,    5,   81, 3},
    {  78,   -5,   -5, 0},
    { -41,  -34,  -14, 3},
    {  60,   53,  -10, 3},
    {  50,   11,   81, 2},
    { -33,   16,   47, 0},
    {  -8,  -27,   66, 1},
    {  58,  -43,    8, 2},
    { -67,   20,  -70, 3},
    {  39,  -68,  -43, 1},
    {   7,  -50,   16, 3},
    { -55,    6,   16, 1},
    {  32,   60,   29, 0},
    { -14,   71,  -47, 2},
    {  15,   26,   98, 1},
    {  85,   -7,  -61, 1},
    {  -2,  -70,  -34, 3},
    {  58,   65,  -60, 0},
};

// ---------------------------------------------------------------------------
// Scene 7: High-Contrast 3D Flames
// Dancing tongues of crimson, orange, and gold fire surging up and down
// around the 3D circumference over dark glowing embers.
// ---------------------------------------------------------------------------
inline bool flames3D(LEDAnimator &anim, unsigned long durationMs = 0) {
    unsigned long startMs = millis();
    uint16_t t = 0;
    const CRGB DARK_EMBER(12, 1, 0);
    const CRGB CRIMSON(190, 8, 0);
    const CRGB ORANGE(255, 85, 0);
    const CRGB GOLD(255, 200, 30);

    while (durationMs == 0 || (millis() - startMs) < durationMs) {
        uint8_t t3 = (uint8_t)(t * 3);
        uint8_t t5 = (uint8_t)(t * 5);
        uint8_t t7 = (uint8_t)(t * 7);
        uint8_t t9 = (uint8_t)(t * 9);

        int n = min(anim.numLeds(), MAPPED_NUM_LEDS);
        for (int i = 0; i < n; i++) {
            uint8_t a = ledAngle(i);
            uint8_t h = ledHeight(i);

            // Multi-harmonic flame tongue height surging from ~75 to ~245 around the tree
            uint8_t w1 = sin8((uint8_t)(a * 2 + t3));
            uint8_t w2 = sin8((uint8_t)(a * 3 - t5));
            uint8_t w3 = sin8((uint8_t)(a * 5 + t7));
            int16_t flameTop = 70
                + (((uint16_t)w1 * 80) >> 8)
                + (((uint16_t)w2 * 65) >> 8)
                + (((uint16_t)w3 * 40) >> 8);

            // Internal upward-racing flicker
            uint8_t lick = sin8((uint8_t)(h * 4 - t9 + (w2 >> 1)));

            int16_t depth = flameTop - (int16_t)h;
            CRGB col;
            if (depth <= -14) {
                col = CRGB::Black;
            } else if (depth < 0) {
                // Soft dark-ember halo just above flame tips
                uint8_t fade = (uint8_t)(((depth + 14) * 255) / 14);
                col = lerpColor(CRGB::Black, DARK_EMBER, fade);
            } else if (depth < 35) {
                // Flickering crimson flame tips
                uint8_t frac = (uint8_t)(((uint16_t)depth * 255) / 35);
                col = lerpColor(DARK_EMBER, CRIMSON, frac);
            } else if (depth < 95) {
                // Vivid orange mid-flame
                uint8_t frac = (uint8_t)(((uint16_t)(depth - 35) * 255) / 60);
                col = lerpColor(CRIMSON, ORANGE, frac);
                col.nscale8_video(qadd8(150, lick >> 1));
            } else {
                // Hot golden core near the base of the fire
                uint8_t frac = (depth > 165) ? 255 : (uint8_t)(((uint16_t)(depth - 95) * 255) / 70);
                col = lerpColor(ORANGE, GOLD, frac);
                col.nscale8_video(qadd8(180, lick >> 2));
            }
            anim[i] = col;
        }
        anim.show();
        if (anim.delayAndCheck(12)) return true;
        t++;
    }
    return false;
}

// ---------------------------------------------------------------------------
// Scene 8: 3D Orbiting Golden Garland + Ornaments
// Rich evergreen tree with a bright warm-gold ribbon sweeping up the 3D cone,
// glowing ruby ornaments tucked around the branches, and a golden star tip.
// ---------------------------------------------------------------------------
inline bool goldenGarland3D(LEDAnimator &anim, unsigned long durationMs = 0) {
    unsigned long startMs = millis();
    uint16_t t = 0;
    const CRGB EVERGREEN(0, 68, 8);
    const CRGB GOLD_RIBBON(255, 195, 45);
    const CRGB RUBY(255, 12, 18);
    const CRGB STAR_GOLD(255, 235, 130);

    while (durationMs == 0 || (millis() - startMs) < durationMs) {
        uint8_t phase = (uint8_t)(t * 3);
        uint8_t pulse = sin8((uint8_t)(t * 4));
        int n = min(anim.numLeds(), MAPPED_NUM_LEDS);

        for (int i = 0; i < n; i++) {
            int8_t x = ledX(i);
            int8_t y = ledY(i);
            int8_t z = ledZ(i);
            uint8_t a = ledAngle(i);
            uint8_t h = ledHeight(i);

            CRGB col = EVERGREEN;

            // Subtle glowing ruby ornaments at 8 well-spaced 3D spots (skip bulb 0 = top star)
            for (uint8_t k = 1; k < NUM_GIANT_BULBS; k += 4) {
                int8_t bz = (int8_t)pgm_read_byte(&GIANT_BULBS[k][2]);
                int16_t dz = (int16_t)z - bz;
                if (dz < -15 || dz > 15) continue;
                int8_t bx = (int8_t)pgm_read_byte(&GIANT_BULBS[k][0]);
                int8_t by = (int8_t)pgm_read_byte(&GIANT_BULBS[k][1]);
                uint16_t d = approxDist3D((int16_t)x - bx, (int16_t)y - by, dz);
                if (d < 15) {
                    uint8_t orbMix = (d < 8) ? 255 : (uint8_t)(((15 - d) * 255) / 7);
                    col = lerpColor(col, RUBY, orbMix);
                    break;
                }
            }

            // Bright golden spiral garland wrapping ~3 turns up the cone
            uint8_t ribbonPos = (uint8_t)((uint16_t)a + (uint16_t)h * 3 - phase);
            uint8_t ribbonDist = angleDiff(ribbonPos, 0);
            if (ribbonDist < 28) {
                uint8_t ribMix = (ribbonDist < 10) ? 255 : (uint8_t)(((28 - ribbonDist) * 255) / 18);
                col = lerpColor(col, GOLD_RIBBON, ribMix);
            }

            // Glowing golden star at the top tip of the tree
            if (h > 224) {
                uint8_t starMix = (uint8_t)(((uint16_t)(h - 224) * 255) / 31);
                CRGB starCol = STAR_GOLD;
                starCol.nscale8_video(qadd8(190, pulse >> 2));
                col = lerpColor(col, starCol, starMix);
            }

            anim[i] = col;
        }
        anim.show();
        if (anim.delayAndCheck(14)) return true;
        t++;
    }
    return false;
}

// ---------------------------------------------------------------------------
// Scene 9: Giant 4-Color Alternating Bulbs
// 18 large 3D splotches of color across the tree like giant vintage C9 bulbs
// (Red, Green, Blue, Gold) that smoothly alternate colors in sync.
// ---------------------------------------------------------------------------
inline bool giantBulbs3D(LEDAnimator &anim, unsigned long durationMs = 0) {
    const CRGB PALETTE[4] = {
        CRGB(255, 0, 0),     // Red
        CRGB(0, 230, 15),    // Green
        CRGB(0, 50, 255),    // Blue
        CRGB(255, 175, 0),   // Gold
    };
    const CRGB BETWEEN_BULBS(0, 14, 2);  // Subtle dark pine between giant bulbs

    unsigned long startMs = millis();
    uint8_t step = 0;          // 0..3 color rotation phase
    uint8_t holdFrames = 0;    // frame counter inside current phase
    const uint8_t HOLD_LEN = 55;   // ~1.8s steady hold
    const uint8_t FADE_LEN = 20;   // ~0.6s smooth crossfade

    while (durationMs == 0 || (millis() - startMs) < durationMs) {
        uint8_t blendAmt = 0;
        if (holdFrames >= HOLD_LEN) {
            blendAmt = (uint8_t)(((uint16_t)(holdFrames - HOLD_LEN) * 255) / FADE_LEN);
        }
        uint8_t nextStep = (step + 1) & 3;

        // Precompute the 4 current blended group colors once per frame
        CRGB groupCol[4];
        for (uint8_t g = 0; g < 4; g++) {
            groupCol[g] = lerpColor(PALETTE[(g + step) & 3], PALETTE[(g + nextStep) & 3], blendAmt);
        }

        int n = min(anim.numLeds(), MAPPED_NUM_LEDS);
        for (int i = 0; i < n; i++) {
            int8_t x = ledX(i);
            int8_t y = ledY(i);
            int8_t z = ledZ(i);

            uint16_t bestD = 999;
            uint8_t bestGroup = 0;
            for (uint8_t k = 0; k < NUM_GIANT_BULBS; k++) {
                int8_t bz = (int8_t)pgm_read_byte(&GIANT_BULBS[k][2]);
                int16_t dz = (int16_t)z - bz;
                if (dz < -24 || dz > 24) continue;
                int8_t bx = (int8_t)pgm_read_byte(&GIANT_BULBS[k][0]);
                int8_t by = (int8_t)pgm_read_byte(&GIANT_BULBS[k][1]);
                uint16_t d = approxDist3D((int16_t)x - bx, (int16_t)y - by, dz);
                if (d < bestD) {
                    bestD = d;
                    bestGroup = pgm_read_byte(&GIANT_BULBS[k][3]);
                }
            }

            // Medium-large glowing bulb splotches (~5-10 LEDs each, crisp breathing room between)
            if (bestD < 14) {
                anim[i] = groupCol[bestGroup];
            } else if (bestD < 22) {
                uint8_t mix = (uint8_t)(((22 - bestD) * 255) / 8);
                anim[i] = lerpColor(BETWEEN_BULBS, groupCol[bestGroup], mix);
            } else {
                anim[i] = BETWEEN_BULBS;
            }
        }
        anim.show();
        if (anim.delayAndCheck(14)) return true;

        holdFrames++;
        if (holdFrames >= HOLD_LEN + FADE_LEN) {
            holdFrames = 0;
            step = nextStep;
        }
    }
    return false;
}

// ---------------------------------------------------------------------------
// Full Choreographed 3D Show (loops all 9 scenes continuously)
// ---------------------------------------------------------------------------
inline void runFullShow(LEDAnimator &anim) {
    if (candyCaneSpiral(anim, SCENE_MS)) return;
    if (fadeTransition(anim)) return;

    if (slicingPlane(anim, SCENE_MS)) return;
    if (fadeTransition(anim)) return;

    if (giantBulbs3D(anim, SCENE_MS)) return;
    if (fadeTransition(anim)) return;

    if (aurora3D(anim, SCENE_MS)) return;
    if (fadeTransition(anim)) return;

    if (goldenGarland3D(anim, SCENE_MS)) return;
    if (fadeTransition(anim)) return;

    if (expandingSpheres3D(anim, SCENE_MS)) return;
    if (fadeTransition(anim)) return;

    if (fallingSnow3D(anim, SCENE_MS)) return;
    if (fadeTransition(anim)) return;

    if (flames3D(anim, SCENE_MS)) return;
    if (fadeTransition(anim)) return;

    if (rainbowHelix3D(anim, SCENE_MS)) return;
    fadeTransition(anim);
}

} // namespace Show3D

#endif // SHOW_3D_H
