import * as THREE from 'three';
import { RoomEnvironment } from 'three/addons/environments/RoomEnvironment.js';

export type PieceKey = 'gomoku' | 'xiangqi' | 'chess' | 'doudizhu' | 'junqi';

export const PIECE_NODE_NAMES: Record<PieceKey, string> = {
  gomoku: 'Piece_Gomoku',
  xiangqi: 'Piece_Xiangqi',
  chess: 'Piece_Chess',
  doudizhu: 'Piece_Doudizhu',
  junqi: 'Piece_Junqi',
};

export const PIECE_HIGHLIGHT_COLORS: Record<PieceKey, number> = {
  gomoku: 0x3b6e5c,
  xiangqi: 0xb5342a,
  chess: 0xb8893a,
  doudizhu: 0xc28a2e,
  junqi: 0xc43c2f,
};

/**
 * Normalize UI gameType identifiers into one of the five 3D piece keys.
 */
export function resolvePieceKey(gameType: string | null | undefined): PieceKey | null {
  if (!gameType) return null;
  const normalized = gameType.toLowerCase().trim();
  if (normalized === 'gomoku') return 'gomoku';
  if (normalized === 'xiangqi') return 'xiangqi';
  if (normalized === 'chess') return 'chess';
  if (normalized.startsWith('doudizhu')) return 'doudizhu';
  if (normalized === 'junqi' || normalized === 'junqi2') return 'junqi';
  return null;
}

export function prefersReducedMotion(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return false;
  }
  return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/**
 * Create a clean PMREM studio environment render target for realistic PBR reflections
 * on brushed brass, obsidian Go stones, rosewood lacquer, and soapstone.
 */
export function createStudioEnvironment(renderer: THREE.WebGLRenderer): THREE.WebGLRenderTarget {
  const pmrem = new THREE.PMREMGenerator(renderer);
  const room = new RoomEnvironment();
  const envTarget = pmrem.fromScene(room, 0.045);
  room.dispose();
  pmrem.dispose();
  return envTarget;
}

/**
 * Configure warm Xuan-paper sky/fog and studio three-point lighting.
 */
export function setupXuanLighting(scene: THREE.Scene, withBackground = true): void {
  const paperColor = 0xf4efe6;
  if (withBackground) {
    scene.background = new THREE.Color(paperColor);
    scene.fog = new THREE.FogExp2(paperColor, 0.046);
  }

  // Soft warm daylight sky + parchment bounce hemisphere
  const hemi = new THREE.HemisphereLight(0xfdfaf3, 0xd8cbb6, 0.88);
  hemi.position.set(0, 6, 0);
  scene.add(hemi);

  // Soft directional key light (warm studio daylight from front-right)
  const key = new THREE.DirectionalLight(0xfff5e4, 2.05);
  key.position.set(4.2, 6.4, 4.6);
  key.castShadow = true;
  key.shadow.mapSize.set(1024, 1024);
  key.shadow.camera.near = 1.0;
  key.shadow.camera.far = 16.0;
  key.shadow.camera.left = -3.4;
  key.shadow.camera.right = 3.4;
  key.shadow.camera.top = 3.0;
  key.shadow.camera.bottom = -3.0;
  key.shadow.bias = -0.00025;
  key.shadow.normalBias = 0.025;
  key.shadow.radius = 3.5;
  scene.add(key);

  // Subtle cool-paper fill light from opposite left
  const fill = new THREE.DirectionalLight(0xeef3f8, 0.65);
  fill.position.set(-4.8, 3.2, 3.4);
  scene.add(fill);

  // Warm rim light from behind-left to kiss brass caps, obsidian & vermilion soapstone
  const rim = new THREE.DirectionalLight(0xffe1b8, 1.15);
  rim.position.set(-2.6, 3.8, -5.0);
  scene.add(rim);
}

/**
 * Recursively dispose geometries, materials, and all attached textures in an Object3D subtree.
 */
export function disposeObject3D(root: THREE.Object3D): void {
  const disposedGeometries = new Set<THREE.BufferGeometry>();
  const disposedMaterials = new Set<THREE.Material>();
  const disposedTextures = new Set<THREE.Texture>();

  root.traverse((obj) => {
    const maybeRenderable = obj as THREE.Mesh;
    if (maybeRenderable.geometry && !disposedGeometries.has(maybeRenderable.geometry)) {
      disposedGeometries.add(maybeRenderable.geometry);
      maybeRenderable.geometry.dispose();
    }

    const matProp = maybeRenderable.material;
    if (matProp) {
      const mats = Array.isArray(matProp) ? matProp : [matProp];
      for (const mat of mats) {
        if (!mat || disposedMaterials.has(mat)) continue;
        disposedMaterials.add(mat);
        for (const val of Object.values(mat)) {
          if (val && typeof val === 'object' && (val as THREE.Texture).isTexture) {
            const tex = val as THREE.Texture;
            if (!disposedTextures.has(tex)) {
              disposedTextures.add(tex);
              tex.dispose();
            }
          }
        }
        mat.dispose();
      }
    }
  });
}

/**
 * Ensure every mesh in a loaded GLB hierarchy casts/receives soft shadows and has
 * cloned Standard/Physical materials so individual piece emissive highlights never bleed.
 */
export function prepareLoadedModel(root: THREE.Object3D, cloneMaterialsForHighlight = false): void {
  root.traverse((child) => {
    if ((child as THREE.Mesh).isMesh) {
      const mesh = child as THREE.Mesh;
      mesh.castShadow = true;
      mesh.receiveShadow = true;
      if (cloneMaterialsForHighlight && mesh.material) {
        if (Array.isArray(mesh.material)) {
          mesh.material = mesh.material.map((m) => m.clone());
        } else {
          mesh.material = mesh.material.clone();
        }
      }
    }
  });
}
