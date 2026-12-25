import { useEffect, useRef } from 'react';
import * as THREE from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import { useMapperStore } from '../store/useMapperStore';
import { buildTreeBulbs, evaluateDiagnosticColors, evaluateShowColors, type BulbCenter } from '../lib/showPreview';

function createGlowTexture(): THREE.CanvasTexture {
  const size = 64;
  const c = document.createElement('canvas');
  c.width = size;
  c.height = size;
  const ctx = c.getContext('2d')!;
  const grad = ctx.createRadialGradient(size / 2, size / 2, 0, size / 2, size / 2, size / 2);
  grad.addColorStop(0.0, 'rgba(255,255,255,1.0)');
  grad.addColorStop(0.28, 'rgba(255,255,255,0.92)');
  grad.addColorStop(0.55, 'rgba(255,255,255,0.32)');
  grad.addColorStop(1.0, 'rgba(255,255,255,0.0)');
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, size, size);
  const tex = new THREE.CanvasTexture(c);
  tex.needsUpdate = true;
  return tex;
}

export function TreeViewport() {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const result = useMapperStore((s) => s.result);
  const showWire = useMapperStore((s) => s.showWire);
  const showCameras = useMapperStore((s) => s.showCameras);
  const colorMode = useMapperStore((s) => s.colorMode);
  const activeScene = useMapperStore((s) => s.activeScene);
  const playing = useMapperStore((s) => s.playing);
  const floorCutoff = useMapperStore((s) => s.floorCutoff);
  const cameraPreset = useMapperStore((s) => s.cameraPreset);
  const cameraPresetSeq = useMapperStore((s) => s.cameraPresetSeq);

  // Refs for imperative Three.js scene objects
  const sceneRef = useRef<THREE.Scene | null>(null);
  const cameraRef = useRef<THREE.PerspectiveCamera | null>(null);
  const controlsRef = useRef<OrbitControls | null>(null);
  const pointsRef = useRef<THREE.Points | null>(null);
  const wireRef = useRef<THREE.Line | null>(null);
  const camGroupRef = useRef<THREE.Group | null>(null);
  const floorPlaneRef = useRef<THREE.Mesh | null>(null);
  const bulbsRef = useRef<BulbCenter[]>([]);
  const stateRef = useRef({ colorMode, activeScene, playing, floorCutoff, result });
  stateRef.current = { colorMode, activeScene, playing, floorCutoff, result };

  // One-time Three.js renderer + camera + grid setup
  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;

    const scene = new THREE.Scene();
    scene.background = new THREE.Color(0x0b0c0f);
    sceneRef.current = scene;

    const camera = new THREE.PerspectiveCamera(42, host.clientWidth / Math.max(1, host.clientHeight), 0.05, 50);
    camera.up.set(0, 0, 1);
    camera.position.set(1.9, -2.2, 0.75);
    cameraRef.current = camera;

    const renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: 'high-performance' });
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    renderer.setSize(host.clientWidth, host.clientHeight);
    host.appendChild(renderer.domElement);

    const controls = new OrbitControls(camera, renderer.domElement);
    controls.enableDamping = true;
    controls.dampingFactor = 0.07;
    controls.target.set(0, 0, 0.05);
    controls.minDistance = 0.7;
    controls.maxDistance = 9.0;
    controlsRef.current = controls;

    // Subtle ground reference grid in XY plane (Z-up)
    const grid = new THREE.GridHelper(3.2, 16, 0x262a34, 0x171a21);
    grid.rotation.x = Math.PI / 2;
    grid.position.z = -1.0;
    scene.add(grid);

    // Translucent floor-cutoff ring disc
    const ringGeo = new THREE.RingGeometry(0.02, 0.92, 48);
    const ringMat = new THREE.MeshBasicMaterial({
      color: 0x3b4252,
      transparent: true,
      opacity: 0.14,
      side: THREE.DoubleSide,
      depthWrite: false,
    });
    const floorPlane = new THREE.Mesh(ringGeo, ringMat);
    floorPlane.position.z = floorCutoff;
    scene.add(floorPlane);
    floorPlaneRef.current = floorPlane;

    const camGroup = new THREE.Group();
    scene.add(camGroup);
    camGroupRef.current = camGroup;

    const ro = new ResizeObserver(() => {
      const w = host.clientWidth;
      const h = Math.max(1, host.clientHeight);
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
      renderer.setSize(w, h);
    });
    ro.observe(host);

    let rafId = 0;
    let simTime = 0;
    let lastTs = performance.now();

    const animate = (now: number) => {
      rafId = requestAnimationFrame(animate);
      const dt = Math.min(0.1, (now - lastTs) / 1000);
      lastTs = now;

      const st = stateRef.current;
      if (st.playing) {
        simTime += dt;
      }

      const pts = pointsRef.current;
      if (pts && st.result && st.result.leds.length > 0) {
        const colAttr = pts.geometry.getAttribute('color') as THREE.BufferAttribute;
        const arr = colAttr.array as Float32Array;
        if (st.colorMode === 'show') {
          evaluateShowColors(st.result.leds, bulbsRef.current, st.activeScene, simTime, st.floorCutoff, arr);
        } else {
          evaluateDiagnosticColors(st.result.leds, st.colorMode, st.floorCutoff, arr);
        }
        colAttr.needsUpdate = true;
      }

      controls.update();
      renderer.render(scene, camera);
    };
    rafId = requestAnimationFrame(animate);

    return () => {
      cancelAnimationFrame(rafId);
      ro.disconnect();
      controls.dispose();
      renderer.dispose();
      if (renderer.domElement.parentNode === host) {
        host.removeChild(renderer.domElement);
      }
    };
  }, []);

  // Rebuild LED cloud, wire, and camera gizmos whenever SolveResult changes
  useEffect(() => {
    const scene = sceneRef.current;
    const camGroup = camGroupRef.current;
    if (!scene || !camGroup) return;

    if (pointsRef.current) {
      scene.remove(pointsRef.current);
      pointsRef.current.geometry.dispose();
      (pointsRef.current.material as THREE.PointsMaterial).map?.dispose();
      (pointsRef.current.material as THREE.PointsMaterial).dispose();
      pointsRef.current = null;
    }
    if (wireRef.current) {
      scene.remove(wireRef.current);
      wireRef.current.geometry.dispose();
      (wireRef.current.material as THREE.LineBasicMaterial).dispose();
      wireRef.current = null;
    }
    while (camGroup.children.length > 0) {
      const ch = camGroup.children[0]!;
      camGroup.remove(ch);
    }

    if (!result || !result.ok || result.leds.length === 0) return;

    const n = result.leds.length;
    const pos = new Float32Array(n * 3);
    const col = new Float32Array(n * 3);
    for (let i = 0; i < n; i++) {
      const l = result.leds[i]!;
      pos[3 * i] = l.x;
      pos[3 * i + 1] = l.y;
      pos[3 * i + 2] = l.z;
      col[3 * i] = 1;
      col[3 * i + 1] = 1;
      col[3 * i + 2] = 1;
    }

    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.BufferAttribute(pos, 3));
    geo.setAttribute('color', new THREE.BufferAttribute(col, 3));

    const mat = new THREE.PointsMaterial({
      size: 0.088,
      map: createGlowTexture(),
      vertexColors: true,
      transparent: true,
      depthWrite: false,
      blending: THREE.AdditiveBlending,
      sizeAttenuation: true,
    });
    const points = new THREE.Points(geo, mat);
    scene.add(points);
    pointsRef.current = points;

    // Connecting strand wire
    const wireGeo = new THREE.BufferGeometry();
    wireGeo.setAttribute('position', new THREE.BufferAttribute(pos.slice(), 3));
    const wireMat = new THREE.LineBasicMaterial({
      color: 0xffffff,
      transparent: true,
      opacity: 0.14,
    });
    const wire = new THREE.Line(wireGeo, wireMat);
    wire.visible = showWire;
    scene.add(wire);
    wireRef.current = wire;

    // Solved camera markers
    for (const c of result.cameras) {
      if (!c.active) continue;
      const g = new THREE.Group();
      const cone = new THREE.Mesh(
        new THREE.ConeGeometry(0.06, 0.14, 4),
        new THREE.MeshBasicMaterial({ color: 0xe5a93c, wireframe: true }),
      );
      cone.rotation.x = Math.PI / 2;
      g.add(cone);

      const cp = new THREE.Vector3(c.pos[0], c.pos[1], c.pos[2]);
      // Clamp visual distance so distant cameras stay nicely inside the viewport
      if (cp.length() > 2.2) {
        cp.setLength(2.2);
      }
      g.position.copy(cp);
      g.lookAt(0, 0, 0);
      camGroup.add(g);
    }
    camGroup.visible = showCameras;

    bulbsRef.current = buildTreeBulbs(result.leds, floorCutoff, 32);
  }, [result]);

  // Recompute bulb clusters & move floor ring when floorCutoff changes
  useEffect(() => {
    if (floorPlaneRef.current) {
      floorPlaneRef.current.position.z = floorCutoff;
    }
    if (result && result.ok) {
      bulbsRef.current = buildTreeBulbs(result.leds, floorCutoff, 32);
    }
  }, [floorCutoff, result]);

  useEffect(() => {
    if (wireRef.current) wireRef.current.visible = showWire;
  }, [showWire]);

  useEffect(() => {
    if (camGroupRef.current) camGroupRef.current.visible = showCameras;
  }, [showCameras]);

  // Camera presets
  useEffect(() => {
    const cam = cameraRef.current;
    const ctrl = controlsRef.current;
    if (!cam || !ctrl) return;
    ctrl.target.set(0, 0, 0.05);
    switch (cameraPreset) {
      case 'front':
        cam.position.set(0, -2.7, 0.1);
        break;
      case 'side':
        cam.position.set(2.7, 0, 0.1);
        break;
      case 'top':
        cam.position.set(0, -0.01, 2.9);
        break;
      case 'iso':
      default:
        cam.position.set(1.9, -2.2, 0.75);
        break;
    }
    ctrl.update();
  }, [cameraPreset, cameraPresetSeq]);

  return <div ref={hostRef} className="viewport-canvas" />;
}
