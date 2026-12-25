#include "LEDAnimator.h"
#include "Show3D.h"
#include <EEPROM.h>

// Hardware configuration (same box wiring as main.cpp, no potentiometers used)
#define NUM_LEDS   MAPPED_NUM_LEDS  // 450 mapped LEDs
#define DATA_PIN   2
#define BUTTON_PIN 4
#define OFF_PIN    5

#define SHOW_BRIGHTNESS 220

// Separate EEPROM magic + address so 3D mode doesn't collide with main.cpp's saved pattern
#define EEPROM_MAGIC_ADDR 16
#define EEPROM_MODE_ADDR  17
#define EEPROM_MAGIC_VAL  0x3D

Color leds[NUM_LEDS];

uint8_t mode = 0;
uint8_t lastMode = 255;
int buttonState = -1;
int lastBrightness = -1;

const uint8_t NUM_MODES = 10;

bool checkInput();
LEDAnimator animator(leds, NUM_LEDS, checkInput);

void applyPowerSwitch() {
    int off = digitalRead(OFF_PIN);
    uint8_t target = (off == 1) ? 0 : SHOW_BRIGHTNESS;
    if (target != lastBrightness) {
        lastBrightness = target;
        animator.setBrightness(target);
        animator.show();
    }
}

bool checkInput() {
    applyPowerSwitch();

    int val = digitalRead(BUTTON_PIN);
    if (buttonState > -1 && val != buttonState) {
        buttonState = val;
        mode = (mode + 1) % NUM_MODES;
        Serial.print(F("3D Mode: "));
        Serial.println(mode);
        return true;
    }
    buttonState = val;
    return false;
}

void setup() {
    animator.begin<WS2811, DATA_PIN, RGB>();
    FastLED.setDither(DISABLE_DITHER);  // Disable temporal dithering (causes visible sparkle at ~30 FPS)
    Serial.begin(115200);

    pinMode(BUTTON_PIN, INPUT_PULLUP);
    pinMode(OFF_PIN, INPUT_PULLUP);
    buttonState = digitalRead(BUTTON_PIN);

    // Load saved 3D mode (defaults cleanly to 0 = Full 3D Show on first boot)
    if (EEPROM.read(EEPROM_MAGIC_ADDR) == EEPROM_MAGIC_VAL) {
        mode = EEPROM.read(EEPROM_MODE_ADDR);
        if (mode >= NUM_MODES) mode = 0;
    } else {
        mode = 0;
        EEPROM.write(EEPROM_MAGIC_ADDR, EEPROM_MAGIC_VAL);
        EEPROM.write(EEPROM_MODE_ADDR, mode);
    }

    randomSeed(analogRead(A5));
    applyPowerSwitch();
    Serial.println(F("3D Christmas Tree Show ready (450 LEDs)"));
}

void loop() {
    applyPowerSwitch();

    if (lastMode != mode) {
        animator.clear();
        EEPROM.update(EEPROM_MODE_ADDR, mode);
        lastMode = mode;
    }

    switch (mode) {
        case 0: Show3D::runFullShow(animator);        break;
        case 1: Show3D::candyCaneSpiral(animator);    break;
        case 2: Show3D::slicingPlane(animator);       break;
        case 3: Show3D::giantBulbs3D(animator);       break;
        case 4: Show3D::aurora3D(animator);           break;
        case 5: Show3D::goldenGarland3D(animator);    break;
        case 6: Show3D::expandingSpheres3D(animator); break;
        case 7: Show3D::fallingSnow3D(animator);      break;
        case 8: Show3D::flames3D(animator);           break;
        case 9: Show3D::rainbowHelix3D(animator);     break;
        default: mode = 0;                            break;
    }
}
