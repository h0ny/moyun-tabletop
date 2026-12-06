import * as THREE from 'three';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { createFallbackScholarPieces, createFallbackScrollBoard } from './fallback';
import {
  createStudioEnvironment,
  disposeObject3D,
  PIECE_HIGHLIGHT_COLORS,
  PIECE_NODE_NAMES,
  type PieceKey,
  prefersReducedMotion,
  prepareLoadedModel,
  resolvePieceKey,
  setupXuanLighting,
} from './sceneUtils';
import { createInkParticleSystem, createSoftContactShadow } from './shaders';

export interface Lobby3DController {
  focusCard(gameType: string | null): void;
  transitionEnterRoom(): Promise<void>;
  setEnabled(enabled: boolean): void;
  dispose(): void;
}

export interface Victory3DController {
  dispose(): void;
}

interface PieceRig {
  key: PieceKey;
  root: THREE.Object3D;
  basePosition: THREE.Vector3;
  baseRotation: THREE.Euler;
  baseScale: THREE.Vector3;
  phaseOffset: number;
  highlightColor: THREE.Color;
  emissiveMaterials: THREE.MeshStandardMaterial[];
  currentLift: number;
  currentGlow: number;
  currentSpin: number;
}

const SCROLL_MODEL_URL = '/models/ink_scroll_board.glb';
const PIECES_MODEL_URL = '/models/scholar_pieces.glb';

function easeInOutCubic(t: number): number {
  return t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2;
}

async function loadModelWithFallback(
  loader: GLTFLoader,
  url: string,
  fallbackFactory: () => THREE.Group,
): Promise<THREE.Object3D> {
  try {
    const gltf = await loader.loadAsync(url);
    return gltf.scene;
  } catch (err) {
    console.warn(`[lobby3d] Failed to load model ${url}, falling back to procedural geometry`, err);
    return fallbackFactory();
  }
}

function attachResponsiveLifecycle(opts: {
  container: HTMLElement;
  renderer: THREE.WebGLRenderer;
  camera: THREE.PerspectiveCamera;
  particles: { points: THREE.Points<THREE.BufferGeometry, THREE.ShaderMaterial> };
  onVisibility: (visible: boolean) => void;
  onAfterResize?: () => void;
}): () => void {
  const handleResize = () => {
    const { width, height } = getContainerSize(opts.container);
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    opts.renderer.setPixelRatio(dpr);
    opts.camera.aspect = width / height;
    opts.camera.updateProjectionMatrix();
    opts.renderer.setSize(width, height, false);
    opts.particles.points.material.uniforms.uPixelRatio.value = dpr;
    opts.onAfterResize?.();
  };

  const onVisibilityChange = () => {
    opts.onVisibility(document.visibilityState !== 'hidden');
  };

  window.addEventListener('resize', handleResize, { passive: true });
  document.addEventListener('visibilitychange', onVisibilityChange);

  let resizeObserver: ResizeObserver | null = null;
  if (typeof ResizeObserver !== 'undefined') {
    resizeObserver = new ResizeObserver(() => handleResize());
    resizeObserver.observe(opts.container);
  }

  return () => {
    window.removeEventListener('resize', handleResize);
    document.removeEventListener('visibilitychange', onVisibilityChange);
    if (resizeObserver) {
      resizeObserver.disconnect();
      resizeObserver = null;
    }
  };
}

function getContainerSize(container: HTMLElement): { width: number; height: number } {
  const rect = container.getBoundingClientRect();
  const width = Math.max(1, Math.round(rect.width || window.innerWidth || 800));
  const height = Math.max(1, Math.round(rect.height || window.innerHeight || 600));
  return { width, height };
}

function createRenderer(container: HTMLElement, alpha: boolean): THREE.WebGLRenderer | null {
  try {
    const renderer = new THREE.WebGLRenderer({
      antialias: true,
      alpha,
      powerPreference: 'high-performance',
    });
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    renderer.setPixelRatio(dpr);
    const { width, height } = getContainerSize(container);
    renderer.setSize(width, height, false);
    renderer.toneMapping = THREE.ACESFilmicToneMapping;
    renderer.toneMappingExposure = 1.04;
    renderer.outputColorSpace = THREE.SRGBColorSpace;
    renderer.shadowMap.enabled = true;
    renderer.shadowMap.type = THREE.PCFShadowMap;

    const canvas = renderer.domElement;
    canvas.style.width = '100%';
    canvas.style.height = '100%';
    canvas.style.display = 'block';
    canvas.style.pointerEvents = 'none';
    container.appendChild(canvas);
    return renderer;
  } catch {
    return null;
  }
}

export async function mountLobby3D(container: HTMLElement): Promise<Lobby3DController> {
  const renderer = createRenderer(container, false);
  if (!renderer) {
    return {
      focusCard() {},
      async transitionEnterRoom() {},
      setEnabled() {},
      dispose() {},
    };
  }

  const reducedMotion = prefersReducedMotion();
  const scene = new THREE.Scene();
  const envTarget = createStudioEnvironment(renderer);
  scene.environment = envTarget.texture;
  scene.environmentIntensity = 0.72;
  setupXuanLighting(scene, true);

  const { width: initW, height: initH } = getContainerSize(container);
  const camera = new THREE.PerspectiveCamera(40, initW / initH, 0.1, 40);
  // Look slightly above the scroll so the scroll rests gracefully in the open middle-lower viewport
  const baseCamPos = new THREE.Vector3(0.14, 2.78, 5.45);
  const baseLookAt = new THREE.Vector3(0.0, 0.48, -0.08);
  camera.position.copy(baseCamPos);
  camera.lookAt(baseLookAt);

  // Stage group holds scroll + sculpted pieces so they breathe together
  const stageGroup = new THREE.Group();
  stageGroup.name = 'Lobby_Stage';
  scene.add(stageGroup);

  const contactShadow = createSoftContactShadow(5.4, 3.3);
  scene.add(contactShadow.mesh);

  const particles = createInkParticleSystem(renderer.getPixelRatio(), {
    count: reducedMotion ? 90 : 190,
    spreadX: 5.2,
    spreadY: 2.6,
    spreadZ: 3.4,
    mode: 'lobby',
  });
  scene.add(particles.points);

  // Load Blender GLB assets in parallel with procedural fallback
  const gltfLoader = new GLTFLoader();
  const [scrollObj, piecesObj] = await Promise.all([
    loadModelWithFallback(gltfLoader, SCROLL_MODEL_URL, createFallbackScrollBoard),
    loadModelWithFallback(gltfLoader, PIECES_MODEL_URL, createFallbackScholarPieces),
  ]);

  prepareLoadedModel(scrollObj, false);
  prepareLoadedModel(piecesObj, true);

  // Frame scroll gracefully slightly right/center-balanced behind lobby UI
  stageGroup.add(scrollObj);
  stageGroup.add(piecesObj);

  // Build interactive rigs for each of the 5 named Blender pieces
  const pieceRigs = new Map<PieceKey, PieceRig>();
  const pickableMeshes: THREE.Object3D[] = [];
  const meshToPieceKey = new Map<THREE.Object3D, PieceKey>();
  const pieceKeys: PieceKey[] = ['gomoku', 'xiangqi', 'chess', 'doudizhu', 'junqi'];

  pieceKeys.forEach((key, idx) => {
    const node = piecesObj.getObjectByName(PIECE_NODE_NAMES[key]);
    if (!node) return;

    const emissiveMaterials: THREE.MeshStandardMaterial[] = [];
    node.traverse((child) => {
      if ((child as THREE.Mesh).isMesh) {
        const mesh = child as THREE.Mesh;
        mesh.layers.enable(1);
        pickableMeshes.push(mesh);
        meshToPieceKey.set(mesh, key);

        const mats = Array.isArray(mesh.material) ? mesh.material : [mesh.material];
        for (const m of mats) {
          if (m instanceof THREE.MeshStandardMaterial) {
            emissiveMaterials.push(m);
          }
        }
      }
    });

    pieceRigs.set(key, {
      key,
      root: node,
      basePosition: node.position.clone(),
      baseRotation: node.rotation.clone(),
      baseScale: node.scale.clone(),
      phaseOffset: (idx * Math.PI * 2) / pieceKeys.length,
      highlightColor: new THREE.Color(PIECE_HIGHLIGHT_COLORS[key]),
      emissiveMaterials,
      currentLift: 0,
      currentGlow: 0,
      currentSpin: 0,
    });
  });

  // Interaction & animation state (pre-allocated vectors for zero per-frame GC)
  let disposed = false;
  let enabled = true;
  let isVisible = document.visibilityState !== 'hidden';
  let cardFocusedKey: PieceKey | null = null;
  let hoveredKey: PieceKey | null = null;

  const targetPointer = new THREE.Vector2(0, 0);
  const smoothPointer = new THREE.Vector2(0, 0);
  const raycaster = new THREE.Raycaster();
  raycaster.layers.set(1);

  const camTargetPos = new THREE.Vector3();
  const camLookTarget = new THREE.Vector3();
  const smoothLookAt = baseLookAt.clone();
  const pieceWorldPos = new THREE.Vector3();
  const zeroColor = new THREE.Color(0x000000);

  let transitionActive = false;
  let transitionStartMs = 0;
  const TRANSITION_DURATION_MS = 420;
  let transitionResolver: (() => void) | null = null;
  const transFromPos = new THREE.Vector3();
  const transFromLook = new THREE.Vector3();
  const transToPos = new THREE.Vector3(0.0, 0.72, 1.35);
  const transToLook = new THREE.Vector3(0.0, 0.08, -0.35);

  let lastFrameMs = performance.now();
  let elapsed = 0;
  let pointerDirty = false;
  let lastRaycastMs = 0;

  const renderSingleFrame = () => {
    if (disposed || !enabled) return;
    const activeKey = cardFocusedKey ?? hoveredKey;

    for (const rig of pieceRigs.values()) {
      const isFocused = rig.key === activeKey;
      rig.root.position.set(
        rig.basePosition.x,
        rig.basePosition.y + (isFocused ? 0.16 : 0),
        rig.basePosition.z,
      );
      rig.root.rotation.copy(rig.baseRotation);
      rig.root.scale.copy(rig.baseScale);
      for (const mat of rig.emissiveMaterials) {
        if (isFocused) {
          mat.emissive.copy(rig.highlightColor);
          mat.emissiveIntensity = 0.28;
        } else {
          mat.emissive.copy(zeroColor);
          mat.emissiveIntensity = 0;
        }
      }
    }
    particles.update(elapsed, 0, 0, 0);
    renderer.render(scene, camera);
  };

  const animate = (nowMs: number) => {
    if (disposed || !enabled || !isVisible) return;

    const dt = Math.min(Math.max((nowMs - lastFrameMs) / 1000, 0.001), 0.05);
    lastFrameMs = nowMs;
    elapsed += dt;

    // Smooth damped pointer parallax
    smoothPointer.x = THREE.MathUtils.damp(smoothPointer.x, targetPointer.x, 4.5, dt);
    smoothPointer.y = THREE.MathUtils.damp(smoothPointer.y, targetPointer.y, 4.5, dt);

    // Throttled raycast hover against the explicit 5-piece mesh list (~30Hz max)
    if (pointerDirty && !transitionActive && nowMs - lastRaycastMs > 32 && pickableMeshes.length > 0) {
      pointerDirty = false;
      lastRaycastMs = nowMs;
      raycaster.setFromCamera(targetPointer, camera);
      const hits = raycaster.intersectObjects(pickableMeshes, false);
      hoveredKey = hits.length > 0 ? (meshToPieceKey.get(hits[0].object) ?? null) : null;
    }

    const activeKey = cardFocusedKey ?? hoveredKey;
    const activeRig = activeKey ? pieceRigs.get(activeKey) ?? null : null;

    // Breathing scroll float + subtle directional tilt toward focused piece
    const breatheY = Math.sin(elapsed * 0.85) * 0.045;
    let targetTiltX = smoothPointer.y * 0.055;
    let targetTiltZ = -smoothPointer.x * 0.055;
    let targetRotY = smoothPointer.x * 0.10 + Math.sin(elapsed * 0.32) * 0.035;

    if (activeRig) {
      targetTiltX += THREE.MathUtils.clamp(activeRig.basePosition.z * 0.10, -0.09, 0.09);
      targetTiltZ += THREE.MathUtils.clamp(-activeRig.basePosition.x * 0.06, -0.09, 0.09);
      targetRotY += THREE.MathUtils.clamp(-activeRig.basePosition.x * 0.08, -0.14, 0.14);
    }

    stageGroup.position.y = THREE.MathUtils.damp(stageGroup.position.y, breatheY, 3.5, dt);
    stageGroup.rotation.x = THREE.MathUtils.damp(stageGroup.rotation.x, targetTiltX, 4.0, dt);
    stageGroup.rotation.z = THREE.MathUtils.damp(stageGroup.rotation.z, targetTiltZ, 4.0, dt);
    stageGroup.rotation.y = THREE.MathUtils.damp(stageGroup.rotation.y, targetRotY, 3.6, dt);

    // Contact shadow subtly breathes in sync with scroll elevation
    const shadowScale = 1.0 - breatheY * 0.42;
    contactShadow.mesh.scale.set(shadowScale, shadowScale, 1);
    contactShadow.mesh.material.opacity = 0.88 - breatheY * 0.9;

    // Animate each sculpted Blender game piece independently
    for (const rig of pieceRigs.values()) {
      const isFocused = rig.key === activeKey;
      const idleBob = Math.sin(elapsed * 1.25 + rig.phaseOffset) * 0.028;

      rig.currentLift = THREE.MathUtils.damp(rig.currentLift, isFocused ? 0.22 : 0.0, 6.0, dt);
      rig.currentGlow = THREE.MathUtils.damp(rig.currentGlow, isFocused ? 0.34 : 0.0, 6.5, dt);
      const spinTarget = isFocused ? rig.currentSpin + dt * 0.65 : 0.0;
      rig.currentSpin = isFocused
        ? spinTarget
        : THREE.MathUtils.damp(rig.currentSpin, 0.0, 4.0, dt);

      rig.root.position.set(
        rig.basePosition.x,
        rig.basePosition.y + idleBob + rig.currentLift,
        rig.basePosition.z,
      );
      rig.root.rotation.set(
        rig.baseRotation.x + Math.sin(elapsed * 0.9 + rig.phaseOffset) * 0.025,
        rig.baseRotation.y + rig.currentSpin,
        rig.baseRotation.z + Math.cos(elapsed * 0.8 + rig.phaseOffset) * 0.02,
      );

      const scaleBoost = 1.0 + rig.currentLift * 0.34;
      rig.root.scale.copy(rig.baseScale).multiplyScalar(scaleBoost);

      for (const mat of rig.emissiveMaterials) {
        if (rig.currentGlow > 0.005) {
          mat.emissive.copy(rig.highlightColor);
          mat.emissiveIntensity = rig.currentGlow;
        } else {
          mat.emissive.copy(zeroColor);
          mat.emissiveIntensity = 0;
        }
      }
    }

    // Camera motion: either smooth parallax + piece focus OR cinematic room-entry dolly
    let burstAmount = 0;
    if (transitionActive) {
      const rawT = Math.min((nowMs - transitionStartMs) / TRANSITION_DURATION_MS, 1.0);
      const eased = easeInOutCubic(rawT);
      burstAmount = eased;
      camera.position.lerpVectors(transFromPos, transToPos, eased);
      smoothLookAt.lerpVectors(transFromLook, transToLook, eased);
      camera.lookAt(smoothLookAt);
      if (rawT >= 1.0) {
        transitionActive = false;
        const resolve = transitionResolver;
        transitionResolver = null;
        if (resolve) resolve();
      }
    } else {
      camTargetPos.set(
        baseCamPos.x + smoothPointer.x * 0.42,
        baseCamPos.y + smoothPointer.y * 0.22,
        baseCamPos.z,
      );
      camLookTarget.copy(baseLookAt);
      if (activeRig) {
        activeRig.root.getWorldPosition(pieceWorldPos);
        camTargetPos.x += THREE.MathUtils.clamp(pieceWorldPos.x * 0.22, -0.35, 0.35);
        camTargetPos.z -= 0.22;
        camLookTarget.lerp(pieceWorldPos, 0.24);
      }

      camera.position.x = THREE.MathUtils.damp(camera.position.x, camTargetPos.x, 3.8, dt);
      camera.position.y = THREE.MathUtils.damp(camera.position.y, camTargetPos.y, 3.8, dt);
      camera.position.z = THREE.MathUtils.damp(camera.position.z, camTargetPos.z, 3.8, dt);
      smoothLookAt.x = THREE.MathUtils.damp(smoothLookAt.x, camLookTarget.x, 4.2, dt);
      smoothLookAt.y = THREE.MathUtils.damp(smoothLookAt.y, camLookTarget.y, 4.2, dt);
      smoothLookAt.z = THREE.MathUtils.damp(smoothLookAt.z, camLookTarget.z, 4.2, dt);
      camera.lookAt(smoothLookAt);
    }

    particles.update(elapsed, smoothPointer.x, smoothPointer.y, burstAmount);
    renderer.render(scene, camera);
  };

  const flushTransition = () => {
    transitionActive = false;
    const resolve = transitionResolver;
    transitionResolver = null;
    if (resolve) resolve();
  };

  const syncLoopState = () => {
    if (disposed) return;
    if (!enabled) {
      flushTransition();
      renderer.setAnimationLoop(null);
      renderer.domElement.style.display = 'none';
      return;
    }
    renderer.domElement.style.display = 'block';
    if (reducedMotion) {
      flushTransition();
      renderer.setAnimationLoop(null);
      renderSingleFrame();
      return;
    }
    if (!isVisible) {
      flushTransition();
      renderer.setAnimationLoop(null);
      return;
    }
    lastFrameMs = performance.now();
    renderer.setAnimationLoop(animate);
  };

  // Event listeners (kept named for deterministic cleanup)
  const onPointerMove = (ev: PointerEvent) => {
    if (disposed || !enabled || reducedMotion) return;
    const rect = renderer.domElement.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const nx = ((ev.clientX - rect.left) / rect.width) * 2 - 1;
    const ny = -((ev.clientY - rect.top) / rect.height) * 2 + 1;
    targetPointer.set(
      THREE.MathUtils.clamp(nx, -1, 1),
      THREE.MathUtils.clamp(ny, -1, 1),
    );
    pointerDirty = true;
  };

  const onPointerLeave = () => {
    targetPointer.set(0, 0);
    hoveredKey = null;
  };

  window.addEventListener('pointermove', onPointerMove, { passive: true });
  window.addEventListener('pointerleave', onPointerLeave, { passive: true });
  const detachLifecycle = attachResponsiveLifecycle({
    container,
    renderer,
    camera,
    particles,
    onVisibility: (visible) => {
      isVisible = visible;
      syncLoopState();
    },
    onAfterResize: () => {
      if (!disposed && reducedMotion && enabled) renderSingleFrame();
    },
  });

  // Start rendering
  syncLoopState();

  return {
    focusCard(gameType: string | null) {
      if (disposed) return;
      cardFocusedKey = resolvePieceKey(gameType);
      if (reducedMotion && enabled) {
        renderSingleFrame();
      }
    },

    transitionEnterRoom(): Promise<void> {
      if (disposed || !enabled || reducedMotion || !isVisible) {
        return Promise.resolve();
      }
      if (transitionResolver) {
        transitionResolver();
        transitionResolver = null;
      }
      return new Promise<void>((resolve) => {
        transitionActive = true;
        transitionStartMs = performance.now();
        transFromPos.copy(camera.position);
        transFromLook.copy(smoothLookAt);
        transitionResolver = resolve;
      });
    },

    setEnabled(nextEnabled: boolean) {
      if (disposed || enabled === nextEnabled) return;
      enabled = nextEnabled;
      syncLoopState();
    },

    dispose() {
      if (disposed) return;
      disposed = true;
      flushTransition();
      renderer.setAnimationLoop(null);
      window.removeEventListener('pointermove', onPointerMove);
      window.removeEventListener('pointerleave', onPointerLeave);
      detachLifecycle();

      particles.dispose();
      contactShadow.dispose();
      disposeObject3D(stageGroup);
      envTarget.dispose();
      scene.environment = null;
      scene.clear();

      renderer.dispose();
      if (renderer.domElement.parentNode === container) {
        container.removeChild(renderer.domElement);
      }
    },
  };
}

/**
 * Celebratory 3D floating Xuan-paper scroll + ink & gold/vermilion flourish
 * mounted behind the post-game settlement modal.
 */
export async function mountVictoryScroll(
  container: HTMLElement,
  opts: { title: string; isWin: boolean },
): Promise<Victory3DController> {
  const renderer = createRenderer(container, true);
  if (!renderer) {
    return { dispose() {} };
  }

  const reducedMotion = prefersReducedMotion();
  const scene = new THREE.Scene();
  const envTarget = createStudioEnvironment(renderer);
  scene.environment = envTarget.texture;
  scene.environmentIntensity = 0.78;
  setupXuanLighting(scene, false);

  // Celebratory warm accent light for victory win
  const accentLight = new THREE.PointLight(
    opts.isWin ? 0xf5c063 : 0x7aa394,
    opts.isWin ? 14 : 6,
    12,
    2,
  );
  accentLight.position.set(0, 1.8, 1.8);
  scene.add(accentLight);

  const { width: initW, height: initH } = getContainerSize(container);
  const camera = new THREE.PerspectiveCamera(42, initW / initH, 0.1, 30);
  camera.position.set(0, 1.85, 4.5);
  camera.lookAt(0, 0.05, 0);

  const gltfLoader = new GLTFLoader();
  const scrollObj = await loadModelWithFallback(
    gltfLoader,
    SCROLL_MODEL_URL,
    createFallbackScrollBoard,
  );
  prepareLoadedModel(scrollObj, false);

  // Hide corner inkstone in victory flourish so the scroll unfurls symmetrically
  const inkstone = scrollObj.getObjectByName('Scroll_Inkstone');
  if (inkstone) inkstone.visible = false;

  const scrollPivot = new THREE.Group();
  scrollPivot.name = 'Victory_Scroll_Pivot';
  scrollPivot.add(scrollObj);
  scrollPivot.rotation.x = 0.34;
  scene.add(scrollPivot);

  const particles = createInkParticleSystem(renderer.getPixelRatio(), {
    count: reducedMotion ? 80 : opts.isWin ? 220 : 140,
    spreadX: 4.4,
    spreadY: 2.5,
    spreadZ: 2.6,
    mode: opts.isWin ? 'victory-win' : 'victory-calm',
  });
  scene.add(particles.points);

  let disposed = false;
  let isVisible = document.visibilityState !== 'hidden';
  const startMs = performance.now();
  let lastFrameMs = startMs;
  let elapsed = 0;

  const renderFrame = (unfoldProgress: number) => {
    const scaleX = 0.25 + 0.75 * unfoldProgress;
    scrollPivot.scale.set(scaleX, 1, 1);
    scrollPivot.position.y = Math.sin(elapsed * 1.1) * 0.06;
    scrollPivot.rotation.y = Math.sin(elapsed * 0.45) * 0.14;
    scrollPivot.rotation.x = 0.34 + Math.cos(elapsed * 0.65) * 0.03;

    const burst = opts.isWin ? Math.sin(Math.min(unfoldProgress, 1) * Math.PI) * 0.55 : 0.0;
    particles.update(elapsed, 0, 0, burst);
    renderer.render(scene, camera);
  };

  const animate = (nowMs: number) => {
    if (disposed || !isVisible) return;
    const dt = Math.min(Math.max((nowMs - lastFrameMs) / 1000, 0.001), 0.05);
    lastFrameMs = nowMs;
    elapsed += dt;
    const unfoldT = easeInOutCubic(Math.min((nowMs - startMs) / 680, 1.0));
    renderFrame(unfoldT);
  };

  const syncLoop = () => {
    if (disposed) return;
    if (reducedMotion) {
      renderer.setAnimationLoop(null);
      renderFrame(1.0);
      return;
    }
    if (!isVisible) {
      renderer.setAnimationLoop(null);
      return;
    }
    lastFrameMs = performance.now();
    renderer.setAnimationLoop(animate);
  };

  const detachLifecycle = attachResponsiveLifecycle({
    container,
    renderer,
    camera,
    particles,
    onVisibility: (visible) => {
      isVisible = visible;
      syncLoop();
    },
    onAfterResize: () => {
      if (!disposed && reducedMotion) renderFrame(1.0);
    },
  });

  syncLoop();

  return {
    dispose() {
      if (disposed) return;
      disposed = true;
      renderer.setAnimationLoop(null);
      detachLifecycle();

      particles.dispose();
      disposeObject3D(scrollPivot);
      envTarget.dispose();
      scene.environment = null;
      scene.clear();

      renderer.dispose();
      if (renderer.domElement.parentNode === container) {
        container.removeChild(renderer.domElement);
      }
    },
  };
}
