import { useMemo, useState } from 'react';
import { Check, Copy, Download } from 'lucide-react';
import { useMapperStore } from '../store/useMapperStore';
import {
  buildFastLedShowSketch,
  buildWledDdpShowScript,
  SCENE_META,
  type SequenceCodegenOptions,
} from '../lib/sequenceCodegen';
import {
  buildArduinoHeader,
  buildMoonLightLayoutHeader,
  buildRawJson,
  buildWled2DCylindricalLedmap,
  buildXLights3DModel,
  downloadTextFile,
  type XLightsExportOptions,
} from '../lib/exporters';
import type { ShowSceneId } from '../types';

type ShowTarget = 'fastled' | 'xlights' | 'moonlight' | 'wled_ddp' | 'wled_2d_map';

export function SequencesTab() {
  const result = useMapperStore((s) => s.result);
  const floorCutoff = useMapperStore((s) => s.floorCutoff);
  const setFloorCutoff = useMapperStore((s) => s.setFloorCutoff);

  const [target, setTarget] = useState<ShowTarget>('fastled');
  const [selectedScenes, setSelectedScenes] = useState<ShowSceneId[]>([
    'candy_cane',
    'slicing_plane',
    'giant_bulbs',
    'aurora',
    'golden_garland',
    'spheres',
    'snow',
    'flames',
    'rainbow_helix',
  ]);
  const [dataPin, setDataPin] = useState(6);
  const [ledType, setLedType] = useState<SequenceCodegenOptions['ledType']>('WS2811');
  const [colorOrder, setColorOrder] = useState<SequenceCodegenOptions['colorOrder']>('RGB');
  const [brightness, setBrightness] = useState(200);
  const [sceneSec, setSceneSec] = useState(25);
  const [embedCoords, setEmbedCoords] = useState(false);
  const [wledIp, setWledIp] = useState('192.168.1.50');
  const [mapWidth, setMapWidth] = useState(36);
  const [mapHeight, setMapHeight] = useState(24);
  const [mlExtent, setMlExtent] = useState<64 | 128 | 255>(255);
  const [xlName, setXlName] = useState('TreeMap 3D');
  const [xlHeight, setXlHeight] = useState<60 | 100 | 150>(100);
  const [xlStringType, setXlStringType] =
    useState<NonNullable<XLightsExportOptions['stringType']>>('RGB Nodes');
  const [copied, setCopied] = useState(false);

  const toggleScene = (id: ShowSceneId) => {
    setSelectedScenes((prev) =>
      prev.includes(id) ? (prev.length > 1 ? prev.filter((x) => x !== id) : prev) : [...prev, id],
    );
  };

  const opts: SequenceCodegenOptions = useMemo(
    () => ({
      scenes: selectedScenes,
      dataPin,
      ledType,
      colorOrder,
      brightness,
      sceneSec,
      embedCoords,
      wledIp,
      floorCutoff,
    }),
    [selectedScenes, dataPin, ledType, colorOrder, brightness, sceneSec, embedCoords, wledIp, floorCutoff],
  );

  const code = useMemo(() => {
    if (target === 'fastled') return buildFastLedShowSketch(result, opts);
    if (target === 'wled_ddp') return buildWledDdpShowScript(result, opts);
    if (target === 'xlights') {
      if (result && result.ok) {
        return buildXLights3DModel(result, {
          modelName: xlName,
          gridHeight: xlHeight,
          stringType: xlStringType,
          floorCutoff,
        });
      }
      return `<!-- Run Map 3D on your calibration clips first to generate an xLights 3D .xmodel file. -->`;
    }
    if (target === 'moonlight') {
      if (result && result.ok) return buildMoonLightLayoutHeader(result, floorCutoff, mlExtent);
      return `// Run Map 3D on your calibration clips first to generate a MoonModules / MoonLight 3D Layout header.`;
    }
    if (result && result.ok) return buildWled2DCylindricalLedmap(result, floorCutoff, mapWidth, mapHeight);
    return `// Run Map 3D on your calibration clips first to generate a WLED 2D cylindrical ledmap.json.`;
  }, [target, result, opts, floorCutoff, mapWidth, mapHeight, mlExtent, xlName, xlHeight, xlStringType]);

  const handleCopy = () => {
    void navigator.clipboard.writeText(code).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    });
  };

  const handleDownload = () => {
    if (target === 'fastled') {
      downloadTextFile('tree_show_3d.ino', code, 'text/plain');
    } else if (target === 'xlights') {
      const slug = (xlName.trim() || 'treemap_3d').toLowerCase().replace(/[^a-z0-9]+/g, '_');
      downloadTextFile(`${slug}.xmodel`, code, 'application/xml');
    } else if (target === 'moonlight') {
      downloadTextFile('TreeMap3DLayout.h', code, 'text/plain');
    } else if (target === 'wled_ddp') {
      downloadTextFile('wled_show_3d.py', code, 'text/x-python');
    } else {
      downloadTextFile('ledmap.json', code, 'application/json');
    }
  };

  const activeCount = result ? result.leds.filter((l) => l.z >= floorCutoff).length : 0;

  const targetHint =
    target === 'fastled'
      ? 'Standalone Arduino / ESP32 firmware — uses signed 8-bit 3D coords (-127..127, ~0.3" precision) in PROGMEM with no Wi-Fi or host computer.'
      : target === 'moonlight'
        ? 'Native on-ESP32 3D layout for MoonModules / MoonLight (github.com/MoonModules/MoonLight) — registers each LED with int16 Coord3D coordinates so built-in 3D effects run directly on the ESP32.'
        : target === 'wled_ddp'
          ? 'Streams full-precision float 3D shows over Wi-Fi (UDP DDP, port 4048) to stock WLED or WLED-MM from a Mac, PC, or Raspberry Pi.'
          : 'Official WLED / WLED-MM 2D ledmap.json ({"width","height","map"}). Empty matrix cells are -1; numbers are physical LED indices unwrapped around the tree cylinder (angle × height).';

  return (
    <div className="tab-page">
      <div className="seq-layout">
        <section className="tab-card seq-config">
          {target === 'xlights' ? (
            <>
              <div className="tab-card-head">
                <span className="guide-label">XLIGHTS 3D CUSTOM MODEL</span>
              </div>
              <p className="guide-note-inline">
                Native xLights 3D <code>.xmodel</code> using compressed <code>(node, row, col, layer)</code> voxel
                coordinates with proportional X/Y/Z scaling. Every physical LED <code>1..N</code> keeps its exact
                controller channel order.
              </p>

              <div className="param-grid">
                <label className="field wide">
                  <span>Model Name</span>
                  <input
                    type="text"
                    value={xlName}
                    onChange={(e) => setXlName(e.target.value)}
                  />
                </label>
                <label className="field">
                  <span>3D Grid Height</span>
                  <select
                    value={xlHeight}
                    onChange={(e) => setXlHeight(Number(e.target.value) as 60 | 100 | 150)}
                  >
                    <option value={60}>60 voxels (~1.4&quot;)</option>
                    <option value={100}>100 voxels (~0.8&quot;)</option>
                    <option value={150}>150 voxels (~0.5&quot;)</option>
                  </select>
                </label>
                <label className="field">
                  <span>String Type</span>
                  <select
                    value={xlStringType}
                    onChange={(e) =>
                      setXlStringType(e.target.value as NonNullable<XLightsExportOptions['stringType']>)
                    }
                  >
                    <option value="RGB Nodes">RGB Nodes</option>
                    <option value="GRB Nodes">GRB Nodes</option>
                    <option value="BRG Nodes">BRG Nodes</option>
                    <option value="RBG Nodes">RBG Nodes</option>
                  </select>
                </label>
              </div>

              <div className="map-steps">
                <div className="guide-label">IMPORT INTO XLIGHTS</div>
                <ol className="guide-list">
                  <li>
                    Download <code>.xmodel</code> below.
                  </li>
                  <li>
                    In xLights, open the <strong>Layout</strong> tab and toggle <strong>3D</strong> mode on.
                  </li>
                  <li>
                    Click the <strong>Import</strong> icon (or drag a Custom model → Import) and select your{' '}
                    <code>.xmodel</code> file.
                  </li>
                  <li>
                    Assign your controller / WLED DDP output and drop any 3D effect (Bars, Spirals, Garlands, Shaders)
                    onto the tree.
                  </li>
                </ol>
              </div>

              <button
                className="run-btn full-btn"
                disabled={!result || !result.ok}
                onClick={handleDownload}
              >
                <Download size={14} />
                <span>Download .xmodel</span>
              </button>
            </>
          ) : target === 'moonlight' ? (
            <>
              <div className="tab-card-head">
                <span className="guide-label">MOONMODULES / MOONLIGHT 3D</span>
              </div>
              <p className="guide-note">{targetHint}</p>
              <div className="param-grid">
                <label className="field">
                  <span>Scale</span>
                  <select
                    value={mlExtent}
                    onChange={(e) => setMlExtent(Number(e.target.value) as 64 | 128 | 255)}
                  >
                    <option value={64}>0..64 (~1.3")</option>
                    <option value={128}>0..128 (~0.6")</option>
                    <option value={255}>0..255 (~0.3")</option>
                  </select>
                </label>
                <label className="field wide-2">
                  <span>
                    Floor Mask ({floorCutoff <= -1.01 ? 'off' : `Z ≥ ${floorCutoff.toFixed(2)}`}) —{' '}
                    {activeCount} active
                  </span>
                  <input
                    type="range"
                    min={-1.05}
                    max={0}
                    step={0.05}
                    value={floorCutoff}
                    onChange={(e) => setFloorCutoff(Number(e.target.value))}
                  />
                </label>
              </div>
              <div className="seq-params">
                <div className="guide-label">MOONLIGHT SETUP</div>
                <ol className="guide-list">
                  <li>
                    Clone <code>github.com/MoonModules/MoonLight</code> (MoonModules' native 3D ESP32 firmware).
                  </li>
                  <li>
                    Save the downloaded <code>TreeMap3DLayout.h</code> into{' '}
                    <code>src/light/layouts/TreeMap3DLayout.h</code> and register <code>TreeMap3DLayout</code> in the
                    layout list.
                  </li>
                  <li>
                    Build &amp; flash to your ESP32 via PlatformIO, select <strong>TreeMap3DLayout</strong> in the
                    MoonLight web UI, and pick any built-in 3D effect (no host PC needed).
                  </li>
                  <li>
                    Running <strong>WLED-MM</strong> instead of MoonLight? Use either{' '}
                    <strong>WLED 2D ledmap.json</strong> (native on-ESP32 2D cylinder) or{' '}
                    <strong>WLED 3D Live DDP</strong> (true 3D over Wi-Fi).
                  </li>
                </ol>
              </div>
            </>
          ) : target === 'wled_2d_map' ? (
            <>
              <div className="tab-card-head">
                <span className="guide-label">WLED 2D CYLINDER MAP</span>
              </div>
              <p className="guide-note">{targetHint}</p>
              <div className="param-grid">
                <label className="field">
                  <span>Cols (Angle)</span>
                  <input
                    type="number"
                    min={12}
                    max={96}
                    value={mapWidth}
                    onChange={(e) => setMapWidth(Math.max(12, Math.min(96, Number(e.target.value))))}
                  />
                </label>
                <label className="field">
                  <span>Rows (Height)</span>
                  <input
                    type="number"
                    min={12}
                    max={96}
                    value={mapHeight}
                    onChange={(e) => setMapHeight(Math.max(12, Math.min(96, Number(e.target.value))))}
                  />
                </label>
                <div className="field">
                  <span>Cells</span>
                  <div className="mono-cell-val">{mapWidth * mapHeight}</div>
                </div>
                <label className="field wide">
                  <span>
                    Floor Mask ({floorCutoff <= -1.01 ? 'off' : `Z ≥ ${floorCutoff.toFixed(2)}`}) —{' '}
                    {activeCount} active LEDs
                  </span>
                  <input
                    type="range"
                    min={-1.05}
                    max={0}
                    step={0.05}
                    value={floorCutoff}
                    onChange={(e) => setFloorCutoff(Number(e.target.value))}
                  />
                </label>
              </div>
              <div className="seq-params">
                <div className="guide-label">UPLOAD TO WLED / WLED-MM</div>
                <ol className="guide-list">
                  <li>
                    Download <code>ledmap.json</code> on the right.
                  </li>
                  <li>
                    Open <code>http://&lt;wled-ip&gt;/edit</code> and upload <code>ledmap.json</code>.
                  </li>
                  <li>
                    In <strong>Config → 2D Configuration</strong>, set a 2D matrix of{' '}
                    <code>
                      {mapWidth}×{mapHeight}
                    </code>
                    , reboot, and pick any WLED 2D effect.
                  </li>
                </ol>
              </div>
            </>
          ) : (
            <>
              <div className="tab-card-head">
                <span className="guide-label">
                  SCENES ({selectedScenes.length}/{SCENE_META.length})
                </span>
                <div className="icon-row">
                  <button
                    className="mini-text-btn"
                    onClick={() => setSelectedScenes(SCENE_META.map((m) => m.id))}
                  >
                    All
                  </button>
                  <button className="mini-text-btn" onClick={() => setSelectedScenes(['candy_cane'])}>
                    One
                  </button>
                </div>
              </div>

              <div className="scene-check-list">
                {SCENE_META.map((m) => {
                  const checked = selectedScenes.includes(m.id);
                  return (
                    <div key={m.id} className={`scene-item ${checked ? 'checked' : ''}`}>
                      <label className="scene-check-label">
                        <input type="checkbox" checked={checked} onChange={() => toggleScene(m.id)} />
                        <span className="scene-item-text">
                          <span className="scene-item-name">{m.label}</span>
                          <span className="scene-item-desc">{m.desc}</span>
                        </span>
                      </label>
                    </div>
                  );
                })}
              </div>

              <div className="seq-params">
                <div className="guide-label">PARAMETERS</div>
                {target === 'fastled' ? (
                  <div className="param-grid">
                    <label className="field">
                      <span>Pin</span>
                      <input
                        type="number"
                        min={0}
                        max={48}
                        value={dataPin}
                        onChange={(e) => setDataPin(Number(e.target.value))}
                      />
                    </label>
                    <label className="field">
                      <span>Chipset</span>
                      <select
                        value={ledType}
                        onChange={(e) => setLedType(e.target.value as SequenceCodegenOptions['ledType'])}
                      >
                        <option value="WS2811">WS2811</option>
                        <option value="WS2812B">WS2812B</option>
                        <option value="WS2815">WS2815</option>
                      </select>
                    </label>
                    <label className="field">
                      <span>Order</span>
                      <select
                        value={colorOrder}
                        onChange={(e) =>
                          setColorOrder(e.target.value as SequenceCodegenOptions['colorOrder'])
                        }
                      >
                        <option value="RGB">RGB</option>
                        <option value="GRB">GRB</option>
                        <option value="BRG">BRG</option>
                      </select>
                    </label>
                    <label className="field">
                      <span>Scene (s)</span>
                      <input
                        type="number"
                        min={3}
                        max={300}
                        value={sceneSec}
                        onChange={(e) => setSceneSec(Math.max(3, Number(e.target.value)))}
                      />
                    </label>
                    <label className="field">
                      <span>Bright</span>
                      <input
                        type="number"
                        min={16}
                        max={255}
                        value={brightness}
                        onChange={(e) =>
                          setBrightness(Math.max(16, Math.min(255, Number(e.target.value))))
                        }
                      />
                    </label>
                  </div>
                ) : (
                  <div className="param-grid">
                    <label className="field wide">
                      <span>WLED IP</span>
                      <input type="text" value={wledIp} onChange={(e) => setWledIp(e.target.value)} />
                    </label>
                    <label className="field">
                      <span>Scene (s)</span>
                      <input
                        type="number"
                        min={3}
                        max={300}
                        value={sceneSec}
                        onChange={(e) => setSceneSec(Math.max(3, Number(e.target.value)))}
                      />
                    </label>
                    <label className="field">
                      <span>Bright</span>
                      <input
                        type="number"
                        min={16}
                        max={255}
                        value={brightness}
                        onChange={(e) =>
                          setBrightness(Math.max(16, Math.min(255, Number(e.target.value))))
                        }
                      />
                    </label>
                  </div>
                )}

                <label className="checkbox-row">
                  <input
                    type="checkbox"
                    checked={embedCoords}
                    disabled={!result || !result.ok}
                    onChange={(e) => setEmbedCoords(e.target.checked)}
                  />
                  <span>
                    {result && result.ok
                      ? `Embed ${result.num_leds} mapped 3D coords inline`
                      : 'Embed coords inline (solve 3D first)'}
                  </span>
                </label>
              </div>
            </>
          )}
        </section>

        <section className="tab-card code-card">
          <div className="guide-code-bar">
            <div className="guide-tabs">
              <button
                className={`guide-tab ${target === 'fastled' ? 'active' : ''}`}
                onClick={() => setTarget('fastled')}
              >
                FastLED 3D (.ino)
              </button>
              <button
                className={`guide-tab ${target === 'xlights' ? 'active' : ''}`}
                onClick={() => setTarget('xlights')}
              >
                xLights 3D (.xmodel)
              </button>
              <button
                className={`guide-tab ${target === 'moonlight' ? 'active' : ''}`}
                onClick={() => setTarget('moonlight')}
              >
                MoonModules 3D (.h)
              </button>
              <button
                className={`guide-tab ${target === 'wled_ddp' ? 'active' : ''}`}
                onClick={() => setTarget('wled_ddp')}
              >
                WLED 3D Live DDP (.py)
              </button>
              <button
                className={`guide-tab ${target === 'wled_2d_map' ? 'active' : ''}`}
                onClick={() => setTarget('wled_2d_map')}
              >
                WLED 2D ledmap.json
              </button>
            </div>
            <div className="icon-row">
              {target === 'fastled' && !embedCoords && result && result.ok && (
                <button
                  className="mini-text-btn"
                  title="Download companion led_coords.h header"
                  onClick={() =>
                    downloadTextFile('led_coords.h', buildArduinoHeader(result), 'text/plain')
                  }
                >
                  led_coords.h
                </button>
              )}
              {target === 'wled_ddp' && !embedCoords && result && result.ok && (
                <button
                  className="mini-text-btn"
                  title="Download full-precision float led_coords_3d.json for wled_show_3d.py"
                  onClick={() => downloadTextFile('led_coords_3d.json', buildRawJson(result))}
                >
                  led_coords_3d.json
                </button>
              )}
              <button className="icon-btn" title="Copy" onClick={handleCopy}>
                {copied ? <Check size={14} /> : <Copy size={14} />}
              </button>
              <button
                className="icon-btn"
                title={
                  target === 'fastled'
                    ? 'Download tree_show_3d.ino'
                    : target === 'xlights'
                      ? 'Download xLights 3D .xmodel'
                      : target === 'moonlight'
                        ? 'Download TreeMap3DLayout.h'
                        : target === 'wled_ddp'
                          ? 'Download wled_show_3d.py'
                          : 'Download WLED ledmap.json'
                }
                disabled={
                  (target === 'wled_2d_map' || target === 'moonlight' || target === 'xlights') &&
                  (!result || !result.ok)
                }
                onClick={handleDownload}
              >
                <Download size={14} />
              </button>
            </div>
          </div>

          {target !== 'wled_2d_map' && target !== 'moonlight' && target !== 'xlights' && (
            <div className="guide-note">{targetHint}</div>
          )}

          <pre className="guide-code full">
            <code>{code}</code>
          </pre>
        </section>
      </div>
    </div>
  );
}
