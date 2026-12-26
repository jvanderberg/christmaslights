# TreeMap 3D (Christmas Lights 3D LED Mapper)

Reconstruct the true 3D `(x, y, z)` coordinates of every LED on a randomly draped Christmas tree string from 3 to 4 ordinary phone videos, preview 3D light shows live, and export ready-to-run models and code for **xLights**, **Arduino / ESP32 (FastLED)**, **MoonModules / MoonLight**, and **WLED**.

**Live App:** [https://jvanderberg.github.io/christmaslights/](https://jvanderberg.github.io/christmaslights/) (includes a built-in **Try Demo Clips** button with 4 lightweight real-tree videos so you can test the full 2D-to-3D pipeline immediately).

Everything runs locally in your browser (hardware video decoding, 2D detection, multi-view triangulation, and bundle adjustment) with zero video uploads.

## How It Works

1. **Run the calibration sequence:** Open the **Calibration** tab in the live app for copy-paste FastLED (`.ino`) or WLED Wi-Fi DDP (`.py`) calibration code. It flashes all-Green (start sync), sweeps through every LED (1x sequential white or 3x RGB multiplex), then flashes all-Blue (end sync).
2. **Record 3 to 4 angles:** Film one full Green-to-Blue sweep from 3 or 4 different locations around the tree. Any phone camera, frame rate (15 to 240 fps, VFR), and focal length works, with no markers required.
3. **Extract 2D & solve 3D:** Drop the clips into the **Mapper** tab and click **Map 3D**. The app locks onto each bulb in 2D, solves camera poses and focal lengths via structure-from-motion and Schur-complement bundle adjustment, and fills occluded bulbs using single-view ray projection and wire continuity.
4. **Preview & export:** Preview 9 real-time 3D light shows in the viewport, then open the **Sequences** tab to download:
   - Native **xLights 3D** custom model (`.xmodel`) with isotropic 3D voxel coordinates
   - Standalone **Arduino / ESP32 FastLED** sketch + `led_coords.h`
   - **MoonModules / MoonLight** native 3D layout header (`TreeMap3DLayout.h`)
   - **WLED Live 3D DDP** Python streamer (full 3D volumetric effects over Wi-Fi)
   - Official **WLED 2D** cylindrical `ledmap.json`
   - Raw **3D JSON** coordinates

## Repository Structure

- [`web/`](web/) - Browser app (React + TypeScript + Three.js + WebCodecs + Rust engine in [`web/wasm/`](web/wasm/)) deployed automatically to GitHub Pages via [`.github/workflows/pages.yml`](.github/workflows/pages.yml).
- [`src/`](src/) & [`platformio.ini`](platformio.ini) - PlatformIO Arduino Uno firmware (`calibrate`, `show3d`, and `uno` environments) using FastLED, `Show3D.h`, and `led_coords.h`.
- [`mapper/`](mapper/) - Earlier desktop/CLI prototype (`extract_2d.rs` and `solve_3d.py`) used during initial development.
- [`explainer/`](explainer/) - Blender 5.x procedural scene (`build_scene.py`) and HUD compositing (`composite_hud.py`) scripts used to generate the startup explainer video (`web/public/how-it-works.mp4`).

## Local Development & Tests

### Web App

```bash
cd web
pnpm install
pnpm run build:wasm   # requires Rust + wasm-pack
pnpm dev              # http://localhost:5173
```

### Test Suites

```bash
# Rust solver + 18-scenario synthetic benchmark & regression suite
cd web/wasm
cargo test --release --lib
cargo test --release --test synthetic_suite -- --test-threads=2

# Browser worker sync-refinement unit tests
cd web
pnpm run test:sync
```

### Arduino Firmware (PlatformIO)

```bash
pio run -e calibrate -t upload   # calibration sweep firmware
pio run -e show3d -t upload      # 9-scene 3D show using src/led_coords.h
```

## Credits

- Explainer video music: *"Mesmerizing Galaxy"* by Kevin MacLeod ([incompetech.com](https://incompetech.com)), licensed under [Creative Commons: By Attribution 4.0](https://creativecommons.org/licenses/by/4.0/).
