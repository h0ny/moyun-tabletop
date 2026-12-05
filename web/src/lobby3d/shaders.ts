import * as THREE from 'three';

export interface InkParticlesOptions {
  count: number;
  spreadX: number;
  spreadY: number;
  spreadZ: number;
  mode?: 'lobby' | 'victory-win' | 'victory-calm';
}

export interface InkParticlesHandle {
  points: THREE.Points<THREE.BufferGeometry, THREE.ShaderMaterial>;
  update(elapsed: number, pointerX: number, pointerY: number, burst?: number): void;
  dispose(): void;
}

const VERTEX_SHADER = /* glsl */ `
  uniform float uTime;
  uniform float uPixelRatio;
  uniform vec2 uPointer;
  uniform float uBurst;

  attribute float aScale;
  attribute float aPhase;
  attribute float aKind;
  attribute float aSpeed;

  varying float vKind;
  varying float vPhase;
  varying float vAlpha;

  void main() {
    vKind = aKind;
    vPhase = aPhase;

    vec3 pos = position;
    float t = uTime * aSpeed + aPhase;

    // Gentle ink-in-water laminar drift
    pos.x += sin(t * 0.55 + pos.y * 0.7) * 0.24;
    pos.y += cos(t * 0.42 + pos.x * 0.5) * 0.18 + sin(t * 0.25) * 0.10;
    pos.z += sin(t * 0.38 + aPhase * 2.0) * 0.18;

    // Subtle pointer breeze parallax
    pos.x += uPointer.x * (0.14 + 0.08 * aKind);
    pos.y += uPointer.y * (0.10 + 0.06 * aKind);

    // Gentle outward bloom during room entry / victory burst
    pos.xy *= (1.0 + uBurst * 0.45);
    pos.z += uBurst * 0.85;

    vec4 mvPosition = modelViewMatrix * vec4(pos, 1.0);
    float depth = max(-mvPosition.z, 1.2);

    // Perspective point size with soft breathing pulse
    float pulse = 0.88 + 0.12 * sin(t * 1.15);
    gl_PointSize = clamp(aScale * pulse * uPixelRatio * (190.0 / depth), 4.0, 96.0);

    // Distance fade so particles never pop harsh against camera or far fog
    float nearFade = smoothstep(1.2, 2.8, depth);
    float farFade = 1.0 - smoothstep(8.5, 13.5, depth);
    vAlpha = nearFade * farFade * (0.75 + 0.25 * sin(t * 0.8 + aPhase));

    gl_Position = projectionMatrix * mvPosition;
  }
`;

const FRAGMENT_SHADER = /* glsl */ `
  uniform float uTime;
  uniform vec3 uInkColor;
  uniform vec3 uMistColor;
  uniform vec3 uAccentColor;
  uniform float uOpacityScale;

  varying float vKind;
  varying float vPhase;
  varying float vAlpha;

  void main() {
    vec2 p = gl_PointCoord - vec2(0.5);
    float r = length(p);
    if (r > 0.5) discard;

    // Painterly ink-diffusion organic edge perturbation
    float angle = atan(p.y, p.x);
    float wobble =
      0.048 * sin(angle * 3.0 + vPhase + uTime * 0.35) +
      0.032 * cos(angle * 5.0 - vPhase * 1.7 + uTime * 0.22);
    float dist = r + wobble;

    // Ink wisps have a soft watercolor diffusion halo; sparks have a tighter warm core
    float isAccent = step(0.72, vKind);
    float wispEdge = 1.0 - smoothstep(0.14, 0.46, dist);
    float wispRing = smoothstep(0.12, 0.28, dist) * (1.0 - smoothstep(0.28, 0.48, dist)) * 0.32;
    float wispShape = clamp(wispEdge * 0.65 + wispRing, 0.0, 1.0);

    float sparkShape = pow(clamp(1.0 - r * 2.0, 0.0, 1.0), 2.1);
    float shape = mix(wispShape, sparkShape, isAccent);

    // Color blend: charcoal ink -> cool slate mist -> vermilion / ochre-gold accent
    vec3 col = mix(uInkColor, uMistColor, smoothstep(0.0, 0.62, vKind));
    col = mix(col, uAccentColor, isAccent);

    float baseOpacity = mix(0.19, 0.52, isAccent);
    float alpha = shape * vAlpha * baseOpacity * uOpacityScale;
    if (alpha < 0.004) discard;

    gl_FragColor = vec4(col, alpha);
    #include <tonemapping_fragment>
    #include <colorspace_fragment>
  }
`;

function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/**
 * Create custom GLSL ink-wash diffusion wisps & vermilion/gold spark particles.
 */
export function createInkParticleSystem(
  pixelRatio: number,
  opts: InkParticlesOptions,
): InkParticlesHandle {
  const { count, spreadX, spreadY, spreadZ, mode = 'lobby' } = opts;
  const rand = mulberry32(mode === 'lobby' ? 20261205 : mode === 'victory-win' ? 884812 : 419201);

  const positions = new Float32Array(count * 3);
  const scales = new Float32Array(count);
  const phases = new Float32Array(count);
  const kinds = new Float32Array(count);
  const speeds = new Float32Array(count);

  const accentThreshold = mode === 'victory-win' ? 0.52 : mode === 'victory-calm' ? 0.85 : 0.82;

  for (let i = 0; i < count; i++) {
    // Keep the immediate scroll center slightly clearer so hero geometry shines
    const angle = rand() * Math.PI * 2;
    const radial = 0.25 + Math.pow(rand(), 0.72) * 0.95;
    positions[i * 3 + 0] = Math.cos(angle) * spreadX * radial;
    positions[i * 3 + 1] = (rand() - 0.46) * spreadY * 2.0;
    positions[i * 3 + 2] = (rand() - 0.58) * spreadZ * 2.0;

    const rKind = rand();
    const isAccent = rKind > accentThreshold;
    kinds[i] = isAccent ? 0.9 : rKind * 0.65;
    scales[i] = isAccent
      ? 0.22 + rand() * 0.28
      : 0.45 + rand() * 1.15;
    phases[i] = rand() * Math.PI * 2;
    speeds[i] = 0.35 + rand() * 0.55;
  }

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(positions, 3));
  geometry.setAttribute('aScale', new THREE.BufferAttribute(scales, 1));
  geometry.setAttribute('aPhase', new THREE.BufferAttribute(phases, 1));
  geometry.setAttribute('aKind', new THREE.BufferAttribute(kinds, 1));
  geometry.setAttribute('aSpeed', new THREE.BufferAttribute(speeds, 1));

  const accentHex =
    mode === 'victory-win' ? 0xc28a2e : mode === 'victory-calm' ? 0x2c6e58 : 0xb5342a;

  const material = new THREE.ShaderMaterial({
    transparent: true,
    depthWrite: false,
    blending: THREE.NormalBlending,
    uniforms: {
      uTime: { value: 0 },
      uPixelRatio: { value: pixelRatio },
      uPointer: { value: new THREE.Vector2(0, 0) },
      uBurst: { value: 0 },
      uInkColor: { value: new THREE.Color(0x2e2a25) },
      uMistColor: { value: new THREE.Color(0x6c655c) },
      uAccentColor: { value: new THREE.Color(accentHex) },
      uOpacityScale: { value: mode === 'lobby' ? 0.85 : 1.0 },
    },
    vertexShader: VERTEX_SHADER,
    fragmentShader: FRAGMENT_SHADER,
  });

  const points = new THREE.Points(geometry, material);
  points.name = 'Ink_Diffusion_Particles';
  points.frustumCulled = false;

  return {
    points,
    update(elapsed: number, pointerX: number, pointerY: number, burst = 0) {
      material.uniforms.uTime.value = elapsed;
      material.uniforms.uPointer.value.set(pointerX, pointerY);
      material.uniforms.uBurst.value = burst;
    },
    dispose() {
      geometry.dispose();
      material.dispose();
    },
  };
}

/**
 * Soft warm-ink radial contact shadow plane resting beneath the floating scroll.
 */
export function createSoftContactShadow(width = 5.4, depth = 3.2): {
  mesh: THREE.Mesh<THREE.PlaneGeometry, THREE.MeshBasicMaterial>;
  dispose(): void;
} {
  const size = 256;
  const canvas = document.createElement('canvas');
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext('2d');
  if (ctx) {
    const grad = ctx.createRadialGradient(
      size * 0.5,
      size * 0.5,
      size * 0.04,
      size * 0.5,
      size * 0.5,
      size * 0.5,
    );
    grad.addColorStop(0.0, 'rgba(34, 28, 22, 0.22)');
    grad.addColorStop(0.42, 'rgba(42, 35, 28, 0.11)');
    grad.addColorStop(0.75, 'rgba(54, 46, 38, 0.03)');
    grad.addColorStop(1.0, 'rgba(54, 46, 38, 0.0)');
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, size, size);
  }

  const texture = new THREE.CanvasTexture(canvas);
  texture.colorSpace = THREE.SRGBColorSpace;

  const geometry = new THREE.PlaneGeometry(width, depth);
  const material = new THREE.MeshBasicMaterial({
    map: texture,
    transparent: true,
    depthWrite: false,
    opacity: 0.9,
  });

  const mesh = new THREE.Mesh(geometry, material);
  mesh.rotation.x = -Math.PI / 2;
  mesh.position.set(0, -0.52, 0);
  mesh.name = 'Scroll_Contact_Shadow';

  return {
    mesh,
    dispose() {
      geometry.dispose();
      texture.dispose();
      material.dispose();
    },
  };
}
