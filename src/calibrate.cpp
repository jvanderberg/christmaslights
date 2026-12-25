#include <FastLED.h>

// Hardware configuration (matches main.cpp)
#define NUM_LEDS 500
#define DATA_PIN 2
#define BUTTON_PIN 4

// Calibration timing
// 500 WS2811 LEDs take ~15ms to transmit in FastLED.show(), so 105ms delay ≈ 120ms/LED (~60s/pass).
// Both START (green) and END (blue) sync flashes let the mapper lock exact frame timing
// directly from the video, compensating for any clock/FPS drift.
#define PRE_SYNC_DARK_MS   1500
#define SYNC_FLASH_MS       500
#define POST_SYNC_DARK_MS   500
#define LED_HOLD_DELAY_MS   105
#define INTER_PASS_DARK_MS 2000

// Low-power full-strip sync colors so all 500 LEDs won't brown out the PSU or blow out exposure
const CRGB SYNC_START_COLOR(0, 80, 0);   // Green = start of pass
const CRGB SYNC_END_COLOR(0, 0, 80);     // Blue  = end of pass
const CRGB PIXEL_COLOR(255, 255, 255);   // Bright white for single-LED visibility

CRGB leds[NUM_LEDS];
int lastButton = HIGH;

bool buttonPressed() {
    int val = digitalRead(BUTTON_PIN);
    bool toggled = (val != lastButton);
    lastButton = val;
    return toggled;
}

bool waitOrRestart(unsigned long ms) {
    unsigned long start = millis();
    while (millis() - start < ms) {
        if (buttonPressed()) return true;
        delay(10);
    }
    return false;
}

void fillAndShow(CRGB color) {
    fill_solid(leds, NUM_LEDS, color);
    FastLED.show();
}

void setup() {
    FastLED.addLeds<WS2811, DATA_PIN, RGB>(leds, NUM_LEDS);
    FastLED.setBrightness(255);
    pinMode(BUTTON_PIN, INPUT_PULLUP);
    lastButton = digitalRead(BUTTON_PIN);

    Serial.begin(115200);
    Serial.println(F("3D calibration mode ready (500 LEDs)"));

    fillAndShow(CRGB::Black);
}

void loop() {
    // 1. Dark reference before start
    fillAndShow(CRGB::Black);
    if (waitOrRestart(PRE_SYNC_DARK_MS)) return;

    // 2. START sync flash (all GREEN)
    Serial.println(F("SYNC START (GREEN)"));
    fillAndShow(SYNC_START_COLOR);
    if (waitOrRestart(SYNC_FLASH_MS)) return;

    // 3. Dark gap before LED 0
    fillAndShow(CRGB::Black);
    if (waitOrRestart(POST_SYNC_DARK_MS)) return;

    // 4. Sequential sweep: LED 0 .. NUM_LEDS-1
    Serial.println(F("SWEEP 0..499"));
    for (int i = 0; i < NUM_LEDS; i++) {
        if (i > 0) leds[i - 1] = CRGB::Black;
        leds[i] = PIXEL_COLOR;
        FastLED.show();  // ~15ms transmit for 500 WS2811 LEDs

        // Hold for ~105ms -> ~120ms total per LED (~60s full sweep)
        delay(LED_HOLD_DELAY_MS);
        if (buttonPressed()) return;
    }

    // 5. Dark gap after LED 499
    leds[NUM_LEDS - 1] = CRGB::Black;
    FastLED.show();
    if (waitOrRestart(POST_SYNC_DARK_MS)) return;

    // 6. END sync flash (all BLUE)
    Serial.println(F("SYNC END (BLUE)"));
    fillAndShow(SYNC_END_COLOR);
    if (waitOrRestart(SYNC_FLASH_MS)) return;

    // 7. Pause before looping automatically for the next camera angle
    fillAndShow(CRGB::Black);
    waitOrRestart(INTER_PASS_DARK_MS);
}
