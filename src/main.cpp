#include "LEDAnimator.h"
#include <EEPROM.h>

// Hardware configuration
#define NUM_LEDS 450
#define DATA_PIN 2
#define BUTTON_PIN 4
#define OFF_PIN 5
#define POT_BRIGHTNESS A0
#define POT_COLOR1 A1
#define POT_COLOR2 A2
#define XMAS_PHASE_MS 30000ul

//#define DEBUG 1

// LED array (using abstracted Color type)
Color leds[NUM_LEDS];

// Application state
int pattern = 0;
int lastPattern = 0;
int buttonState = -1;
int off = 0;
uint8_t pot1 = 255;
uint8_t pot2 = 255;
uint8_t pot3 = 255;
uint8_t lastPot2 = 255;
uint8_t lastPot3 = 255;
int lastBrightness = -1;
boolean color_changed = false;

// Color palette for random patterns
Color randomPalette[] = {Color(255, 0, 0), Color(200, 150, 0), Color(0, 255, 0), Color(255, 0, 255), Color(0, 255, 255)};

// Forward declarations
void debug(const char *s);
void debug(long l);
void debug(int i);
void debug(double d);
void debug(boolean b);
void read_pots();
void setBrightness();

// === Input Checking ===
// This is called by LEDAnimator to check if animation should abort
bool checkInput() {
    int value = digitalRead(BUTTON_PIN);
    off = digitalRead(OFF_PIN);

    debug("Off");
    debug(off);
    debug(value);
    debug(buttonState);
    debug("-----");
    debug("Pattern:");
    debug(pattern);

    read_pots();

    // Detect pot changes
    if (abs((int)pot2 - (int)lastPot2) > 10 || abs((int)pot3 - (int)lastPot3) > 10) {
        color_changed = true;
    }

    debug("Pot0:");
    debug(pot1);
    debug("Pot1:");
    debug(pot2);

    setBrightness();

    // Detect button toggle
    if (buttonState > -1 && value != buttonState) {
        buttonState = value;
        pattern = ((pattern + 1) % 22);
        Serial.println(F("Command:"));
        Serial.println(pattern);
        lastPot2 = pot2;
        lastPot3 = pot3;
        color_changed = false;
        return true;  // Abort current animation
    } else {
        buttonState = value;
    }

    return false;
}

// Create the animator with our abort callback
LEDAnimator animator(leds, NUM_LEDS, checkInput);

// === Setup ===
void setup() {
    animator.begin<WS2811, DATA_PIN, RGB>();
    Serial.begin(115200);

    EEPROM.get(0, pattern);
    debug("EEPROM Pattern:");
    debug(pattern);
    lastPattern = pattern;

    pinMode(BUTTON_PIN, INPUT_PULLUP);
    pinMode(OFF_PIN, INPUT_PULLUP);

    // Stabilize potentiometer readings
    for (int i = 0; i < 100; i++) {
        read_pots();
    }
    lastPot2 = pot2;
    lastPot3 = pot3;
}

// === Pot Reading ===
uint8_t smoothPot(uint8_t current, uint8_t target) {
    int diff = (int)target - (int)current;
    if (diff > 0) return current + ((diff + 3) >> 2);
    if (diff < 0) return current - (((-diff) + 3) >> 2);
    return current;
}

void read_pots() {
    pot1 = smoothPot(pot1, analogRead(POT_BRIGHTNESS) >> 2);
    pot2 = smoothPot(pot2, analogRead(POT_COLOR1) >> 2);
    pot3 = smoothPot(pot3, analogRead(POT_COLOR2) >> 2);
}

// === Brightness Control ===
void setBrightness() {
    debug(off);
    uint8_t target = (off == 1) ? 0 : pot1;
    if (target != lastBrightness) {
        lastBrightness = target;
        animator.setBrightness(target);
        animator.show();
    }
}

// === Application-Specific Pattern Functions ===
// These use LEDAnimator but add application logic (pot reading, color_changed)

void showFixedHSV(ColorHSV hsv) {
    for (int i = 0; i < NUM_LEDS; i++) {
        leds[i] = hsvToRgb(hsv);
    }
    animator.show();
}

void showhue() {
    ColorHSV hsv(pot2, pot3, 255);
    showFixedHSV(hsv);
    delay(100);
    checkInput();
}

void show_color_adjustable(ColorHSV color) {
    if (!color_changed) {
        showFixedHSV(color);
    } else {
        showFixedHSV(ColorHSV(pot2, pot3, 255));
    }
    setBrightness();
    delay(100);
    checkInput();
}

void every_other_adjustable(ColorHSV one, ColorHSV two) {
    for (int i = 1; i < 20; i++) {
        if (color_changed) {
            one = ColorHSV(pot2, 255, 255);
            two = ColorHSV(pot3, 255, 255);
        }
        animator.everyOtherHSV(one, two);
        animator.show();
        if (animator.delayAndCheck(100)) return;
    }
}

void flashing_every_other_adjustable(ColorHSV one, ColorHSV two) {
    for (int i = 1; i < 20; i++) {
        if (color_changed) {
            one = ColorHSV(pot2, 255, 255);
            two = ColorHSV(pot3, 255, 255);
        }
        animator.everyOtherHSV(one, two);
        animator.show();
        if (animator.delayAndCheck(100)) return;
    }
    for (int i = 1; i < 20; i++) {
        if (color_changed) {
            one = ColorHSV(pot2, 255, 255);
            two = ColorHSV(pot3, 255, 255);
        }
        animator.everyOtherHSV(two, one);
        animator.show();
        if (animator.delayAndCheck(100)) return;
    }
}

// Chase with pot-controlled colors
void chaseUserSet() {
    int offset = 0;
    while (true) {
        ColorHSV one(pot3, 255, 255);
        ColorHSV two(pot2, 255, 255);
        offset = (offset + 1) % 20;
        for (int i = 0; i < NUM_LEDS; i++) {
            int mod = (i + offset) % 20;  // segment length 10
            leds[i] = hsvToRgb((mod < 10) ? one : two);
        }
        animator.show();
        if (animator.delayAndCheck(50)) return;
    }
}

// Sparkle with pot-controlled color
void sparkle_decay_adjustable(ColorHSV color, ColorHSV bgcolor) {
    Color bgcolor_rgb = hsvToRgb(bgcolor);
    animator.fill(bgcolor_rgb);

    while (true) {
        if (color_changed) {
            color = ColorHSV(pot2, pot3, 255);
        }
        leds[random(0, NUM_LEDS)] = hsvToRgb(color);
        for (int i = 0; i < NUM_LEDS; i++) {
            leds[i] = blendColors(leds[i], bgcolor_rgb, 13);
        }
        animator.show();
        if (animator.delayAndCheck(20)) return;
    }
}

// Running light with pot-controlled color
void running_color_adjustable() {
    animator.clear();
    while (true) {
        ColorHSV color(pot2, pot3, 255);
        for (int i = NUM_LEDS - 1; i > 0; i--) {
            leds[i] = leds[i - 1];
        }
        leds[0] = hsvToRgb(color);
        animator.show();
        if (animator.delayAndCheck(5)) return;
    }
}

// Running chase with oscillating saturation
void running_chase_adjustable(ColorHSV baseColor) {
    animator.clear();
    long index = 0;
    while (true) {
        if (color_changed) {
            baseColor = ColorHSV(pot2, pot3, 255);
        }
        ColorHSV color(baseColor.h, 2 * abs(127 - (index * 5) % 255), 255);
        for (int i = NUM_LEDS - 1; i > 0; i--) {
            leds[i] = leds[i - 1];
        }
        leds[0] = hsvToRgb(color);
        index++;
        animator.show();
        if (animator.delayAndCheck(5)) return;
    }
}

// === Composite Patterns ===

void xmas() {
    // Red/Green chase
    if (animator.chase(10, Color(255, 0, 0), Color(0, 255, 0), XMAS_PHASE_MS, 100)) return;
    // Red/White chase
    if (animator.chase(10, Color(255, 0, 0), Color(200, 200, 200), XMAS_PHASE_MS, 100)) return;
    // Blue/White alternating
    if (animator.alternate(Color(0, 0, 255), Color(200, 200, 200), XMAS_PHASE_MS, 1000)) return;
    // Random colors
    animator.randomFill(randomPalette, 5);
    animator.delayAndCheck(XMAS_PHASE_MS);
}

// === Debug Functions ===
void debug(const char *s) {
#ifdef DEBUG
    Serial.println(s);
#endif
}

void debug(long l) {
#ifdef DEBUG
    Serial.println(l);
#endif
}

void debug(int i) {
#ifdef DEBUG
    Serial.println(i);
#endif
}

void debug(double d) {
#ifdef DEBUG
    Serial.println(d);
#endif
}

void debug(boolean b) {
#ifdef DEBUG
    Serial.println(b);
#endif
}

// === Main Loop ===
void loop() {
    debug("Pattern:");
    debug(pattern);
    checkInput();
    setBrightness();

    if (lastPattern != pattern) {
        animator.clear();
    }

    switch (pattern) {
    case 0:
        debug("XMas");
        xmas();
        break;
    case 1:
        debug("Red/White");
        every_other_adjustable(ColorHSV(255, 0, 255), ColorHSV(255, 255, 255));
        break;
    case 2:
        debug("White/Blue");
        every_other_adjustable(ColorHSV(255, 0, 255), ColorHSV(160, 255, 255));
        break;
    case 3:
        debug("Red/Green");
        every_other_adjustable(ColorHSV(255, 255, 255), ColorHSV(100, 255, 255));
        break;
    case 4:
        debug("Pink");
        show_color_adjustable(ColorHSV(255, 150, 255));
        break;
    case 5:
        debug("Red");
        show_color_adjustable(ColorHSV(255, 255, 255));
        break;
    case 6:
        debug("White");
        show_color_adjustable(ColorHSV(255, 0, 255));
        break;
    case 7:
        debug("Blue");
        show_color_adjustable(ColorHSV(160, 255, 255));
        break;
    case 8:
        debug("Green");
        show_color_adjustable(ColorHSV(100, 255, 255));
        break;
    case 9:
        debug("Light Blue");
        show_color_adjustable(ColorHSV(160, 150, 255));
        break;
    case 10:
        debug("Random Cycle");
        animator.randomFill(randomPalette, 5);
        animator.delayAndCheck(2000);
        break;
    case 11:
        debug("Yellow White");
        show_color_adjustable(ColorHSV(34, 178, 255));
        break;
    case 12:
        debug("White/Blue alternate");
        flashing_every_other_adjustable(ColorHSV(255, 0, 255), ColorHSV(160, 255, 255));
        break;
    case 13:
        debug("Red/White alternate");
        flashing_every_other_adjustable(ColorHSV(255, 0, 255), ColorHSV(255, 255, 255));
        break;
    case 14:
        debug("Blue White");
        show_color_adjustable(ColorHSV(160, 80, 255));
        break;
    case 15:
        debug("Sparkle Decay");
        sparkle_decay_adjustable(ColorHSV(255, 0, 255), ColorHSV(0, 0, 0));
        break;
    case 16:
        debug("Sparkle Decay Gold");
        sparkle_decay_adjustable(ColorHSV(25, 0, 255), ColorHSV(25, 175, 200));
        break;
    case 17:
        debug("User Hue");
        showhue();
        break;
    case 18:
        debug("User Chase");
        chaseUserSet();
        break;
    case 19:
        debug("Random Sparkle");
        animator.randomSparkleDecay(10);
        break;
    case 20:
        debug("Running Color");
        running_color_adjustable();
        break;
    case 21:
        debug("Running Chase");
        running_chase_adjustable(ColorHSV(255, 255, 255));
        break;
    default:
        pattern = 0;
    }

    if (lastPattern != pattern) {
        debug("Saving pattern");
        EEPROM.put(0, pattern);
    }
    lastPattern = pattern;
}
