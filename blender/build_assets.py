"""
Procedural Blender 5.3 asset pipeline for "墨韵棋社" (Ink-Wash Xuan-Paper style).

Generates two lightweight, PBR-textured glTF/GLB assets for the Three.js lobby:
  1. web/public/models/ink_scroll_board.glb
     - Floating unfurled Xuan-paper scroll with brocade silk mount, graceful wave
       curvature, turned rosewood rollers, brushed brass endcaps, ebony inlay trim,
       and a carved Duanxi inkstone with liquid ink pool & calligraphy brush accent.
  2. web/public/models/scholar_pieces.glb
     - Named child groups: Piece_Gomoku, Piece_Xiangqi, Piece_Chess, Piece_Doudizhu, Piece_Junqi
       for individual hover, orbit, and card-focus elevation in Three.js.

Also renders a studio Cycles hero preview PNG for visual QA.

Usage:
  /Applications/Blender.app/Contents/MacOS/Blender --background --python blender/build_assets.py
"""

from __future__ import annotations

import math
import os
import sys
from pathlib import Path
from typing import Iterable

import bmesh
import bpy
import numpy as np
from mathutils import Euler, Matrix, Vector


ROOT_DIR = Path(__file__).resolve().parent.parent
MODELS_DIR = ROOT_DIR / "web" / "public" / "models"
DEFAULT_PREVIEW_PATH = Path(
    os.environ.get(
        "BLENDER_PREVIEW_OUT",
        str(ROOT_DIR / "blender" / "renders" / "blender_hero_preview.png"),
    )
)


# ---------------------------------------------------------------------------
# Procedural texture generation (pure NumPy -> packed Blender Image)
# ---------------------------------------------------------------------------

def _hash2d(ix: np.ndarray, iy: np.ndarray, seed: int) -> np.ndarray:
    with np.errstate(over="ignore"):
        x = ix.astype(np.uint32)
        y = iy.astype(np.uint32)
        s = np.uint32(seed & 0xFFFFFFFF)
        n = (x * np.uint32(374761393)) + (y * np.uint32(668265263)) + (s * np.uint32(1442695041))
        n = (n ^ (n >> np.uint32(13))) * np.uint32(1274126177)
        n = n ^ (n >> np.uint32(16))
        return (n & np.uint32(0xFFFF)).astype(np.float32) / 65535.0


def _value_noise(u: np.ndarray, v: np.ndarray, freq_x: float, freq_y: float, seed: int) -> np.ndarray:
    x = u * freq_x
    y = v * freq_y
    ix = np.floor(x).astype(np.int32)
    iy = np.floor(y).astype(np.int32)
    fx = x - ix
    fy = y - iy
    sx = fx * fx * (3.0 - 2.0 * fx)
    sy = fy * fy * (3.0 - 2.0 * fy)

    n00 = _hash2d(ix, iy, seed)
    n10 = _hash2d(ix + 1, iy, seed)
    n01 = _hash2d(ix, iy + 1, seed)
    n11 = _hash2d(ix + 1, iy + 1, seed)

    nx0 = n00 * (1.0 - sx) + n10 * sx
    nx1 = n01 * (1.0 - sx) + n11 * sx
    return nx0 * (1.0 - sy) + nx1 * sy


def _fbm(u: np.ndarray, v: np.ndarray, base_fx: float, base_fy: float, octaves: int, seed: int) -> np.ndarray:
    total = np.zeros_like(u, dtype=np.float32)
    amp = 0.5
    norm = 0.0
    fx, fy = base_fx, base_fy
    for i in range(octaves):
        total += _value_noise(u, v, fx, fy, seed + i * 31) * amp
        norm += amp
        amp *= 0.5
        fx *= 2.0
        fy *= 2.0
    return total / max(norm, 1e-6)


def _rgba_to_blender_image(name: str, rgba_srgb: np.ndarray) -> bpy.types.Image:
    """Create a packed sRGB Blender Image from an (H, W, 4) float32 array in [0, 1]."""
    h, w, _ = rgba_srgb.shape
    img = bpy.data.images.new(name=name, width=w, height=h, alpha=False)
    img.colorspace_settings.name = "sRGB"
    clipped = np.clip(rgba_srgb, 0.0, 1.0).astype(np.float32)
    img.pixels.foreach_set(clipped.ravel())
    img.pack()
    return img


def _draw_segment(canvas: np.ndarray, u: np.ndarray, v: np.ndarray,
                  p0: tuple[float, float], p1: tuple[float, float],
                  thickness: float, color: tuple[float, float, float], alpha: float = 1.0) -> None:
    """Anti-aliased line segment in normalized UV coordinates [0, 1]."""
    dx = p1[0] - p0[0]
    dy = p1[1] - p0[1]
    len_sq = dx * dx + dy * dy + 1e-12
    t = np.clip(((u - p0[0]) * dx + (v - p0[1]) * dy) / len_sq, 0.0, 1.0)
    px = p0[0] + t * dx
    py = p0[1] + t * dy
    dist = np.sqrt((u - px) ** 2 + (v - py) ** 2)
    mask = np.clip(1.0 - (dist - thickness * 0.45) / max(thickness * 0.55, 1e-4), 0.0, 1.0) * alpha
    for c in range(3):
        canvas[..., c] = canvas[..., c] * (1.0 - mask) + color[c] * mask


def _draw_circle(canvas: np.ndarray, u: np.ndarray, v: np.ndarray,
                 center: tuple[float, float], radius: float,
                 color: tuple[float, float, float], alpha: float = 1.0,
                 ring_thickness: float | None = None, aspect: float = 1.0) -> None:
    du = (u - center[0]) * aspect
    dv = v - center[1]
    dist = np.sqrt(du * du + dv * dv)
    if ring_thickness is None:
        mask = np.clip(1.0 - (dist - radius) / 0.004, 0.0, 1.0) * alpha
    else:
        band = np.abs(dist - radius)
        mask = np.clip(1.0 - (band - ring_thickness * 0.45) / max(ring_thickness * 0.55, 1e-4), 0.0, 1.0) * alpha
    for c in range(3):
        canvas[..., c] = canvas[..., c] * (1.0 - mask) + color[c] * mask


def make_xuan_scroll_texture() -> bpy.types.Image:
    """Generate warm Xuan-paper parchment with distant ink mountains, grid, and red seal."""
    w, h = 768, 512
    u = np.linspace(0.0, 1.0, w, dtype=np.float32)[None, :]
    v = np.linspace(0.0, 1.0, h, dtype=np.float32)[:, None]
    uu = np.broadcast_to(u, (h, w))
    vv = np.broadcast_to(v, (h, w))

    # Base warm Xuan paper tone (#f8f3e8 -> #efe6d5)
    paper_cloud = _fbm(uu, vv, 5.0, 4.0, 4, seed=11)
    fiber_h = _value_noise(uu, vv, 95.0, 16.0, seed=23)
    fiber_v = _value_noise(uu, vv, 22.0, 88.0, seed=37)
    fleck = (_value_noise(uu, vv, 140.0, 110.0, seed=53) > 0.965).astype(np.float32)

    tone = 0.965 - 0.055 * paper_cloud - 0.018 * (fiber_h * 0.6 + fiber_v * 0.4) - 0.045 * fleck
    canvas = np.ones((h, w, 4), dtype=np.float32)
    canvas[..., 0] = np.clip(tone * 0.995, 0.0, 1.0)
    canvas[..., 1] = np.clip(tone * 0.968, 0.0, 1.0)
    canvas[..., 2] = np.clip(tone * 0.905, 0.0, 1.0)

    # Subtle edge aging vignette along scroll perimeter
    edge_x = np.minimum(uu, 1.0 - uu)
    edge_y = np.minimum(vv, 1.0 - vv)
    edge_fade = np.clip(1.0 - np.minimum(edge_x / 0.09, 1.0), 0.0, 1.0) * 0.5 + \
                np.clip(1.0 - np.minimum(edge_y / 0.10, 1.0), 0.0, 1.0) * 0.5
    for c, col in enumerate((0.84, 0.78, 0.68)):
        canvas[..., c] = canvas[..., c] * (1.0 - edge_fade * 0.28) + col * (edge_fade * 0.28)

    # Poetic distant Song-dynasty ink-wash mountains (upper-left & upper-right horizon mist)
    m_noise = _fbm(uu, vv, 7.0, 7.0, 4, seed=71)
    ridge1 = 0.78 + 0.11 * np.sin(uu * 5.2 + 0.5) + 0.055 * np.cos(uu * 11.4) + (m_noise - 0.5) * 0.055
    ridge2 = 0.69 + 0.08 * np.sin(uu * 4.3 - 1.1) + 0.04 * np.sin(uu * 9.3 + 1.8) + (m_noise - 0.5) * 0.042

    # Softly wash upper-left and upper-right margins so center board stays clean
    mountain_area = np.exp(-((uu - 0.24) / 0.34) ** 2) * 0.95 + np.exp(-((uu - 0.80) / 0.26) ** 2) * 0.75
    mask_m1 = np.clip((ridge1 - vv) / 0.016, 0.0, 1.0) * np.clip((vv - 0.48) / 0.24, 0.0, 1.0) * mountain_area
    mask_m2 = np.clip((ridge2 - vv) / 0.014, 0.0, 1.0) * np.clip((vv - 0.42) / 0.20, 0.0, 1.0) * mountain_area
    wash = np.clip(mask_m1 * 0.22 + mask_m2 * 0.17, 0.0, 0.34) * (0.70 + 0.30 * m_noise)
    ink_mist = (0.24, 0.27, 0.28)
    for c in range(3):
        canvas[..., c] = canvas[..., c] * (1.0 - wash) + ink_mist[c] * wash

    # Subtle bottom-right water/mist ink bloom
    bloom = np.exp(-((uu - 0.80) ** 2 / 0.040 + (vv - 0.20) ** 2 / 0.028)) * (0.65 + 0.35 * m_noise) * 0.18
    for c in range(3):
        canvas[..., c] = canvas[..., c] * (1.0 - bloom) + ink_mist[c] * bloom

    # Crisp double outer border frame (墨线框)
    ink_dark = (0.14, 0.13, 0.12)
    ink_mid = (0.26, 0.24, 0.21)
    bx0, bx1, by0, by1 = 0.075, 0.925, 0.095, 0.905
    for pad, lw, al in ((0.0, 0.0026, 0.58), (0.012, 0.0014, 0.36)):
        x0, x1, y0, y1 = bx0 + pad, bx1 - pad, by0 + pad, by1 - pad
        _draw_segment(canvas, uu, vv, (x0, y0), (x1, y0), lw, ink_dark, al)
        _draw_segment(canvas, uu, vv, (x0, y1), (x1, y1), lw, ink_dark, al)
        _draw_segment(canvas, uu, vv, (x0, y0), (x0, y1), lw, ink_dark, al)
        _draw_segment(canvas, uu, vv, (x1, y0), (x1, y1), lw, ink_dark, al)

    # Inlaid 13x9 scholar board grid in the central stage
    gx0, gx1 = 0.15, 0.85
    gy0, gy1 = 0.16, 0.84
    cols, rows = 13, 9
    for i in range(cols):
        t = i / (cols - 1)
        x = gx0 + t * (gx1 - gx0)
        is_edge = i == 0 or i == cols - 1
        _draw_segment(canvas, uu, vv, (x, gy0), (x, gy1),
                      0.0018 if is_edge else 0.0011, ink_mid, 0.52 if is_edge else 0.36)
    for j in range(rows):
        t = j / (rows - 1)
        y = gy0 + t * (gy1 - gy0)
        is_edge = j == 0 or j == rows - 1
        _draw_segment(canvas, uu, vv, (gx0, y), (gx1, y),
                      0.0020 if is_edge else 0.0012, ink_mid, 0.52 if is_edge else 0.36)

    # Classic Go star points (星位 & 天元)
    aspect = w / h
    star_coords = [(6, 4), (3, 2), (9, 2), (3, 6), (9, 6)]
    for si, sj in star_coords:
        sx = gx0 + (si / (cols - 1)) * (gx1 - gx0)
        sy = gy0 + (sj / (rows - 1)) * (gy1 - gy0)
        _draw_circle(canvas, uu, vv, (sx, sy), 0.0062, ink_dark, 0.68, aspect=aspect)

    # Vermilion collector seal stamp (朱红印章) in lower-right margin
    seal_x0, seal_x1 = 0.866, 0.904
    seal_y0, seal_y1 = 0.135, 0.195
    in_seal = (uu >= seal_x0) & (uu <= seal_x1) & (vv >= seal_y0) & (vv <= seal_y1)
    seal_tex = 0.85 + 0.15 * _value_noise(uu, vv, 120.0, 120.0, seed=91)
    seal_col = (0.71, 0.20, 0.16)
    seal_mask = in_seal.astype(np.float32) * 0.88 * seal_tex
    for c in range(3):
        canvas[..., c] = canvas[..., c] * (1.0 - seal_mask) + seal_col[c] * seal_mask
    # Fine white seal-script strokes inside stamp
    paper_hi = (0.96, 0.93, 0.87)
    _draw_segment(canvas, uu, vv, (0.873, 0.184), (0.897, 0.184), 0.0022, paper_hi, 0.85)
    _draw_segment(canvas, uu, vv, (0.873, 0.165), (0.897, 0.165), 0.0022, paper_hi, 0.85)
    _draw_segment(canvas, uu, vv, (0.885, 0.145), (0.885, 0.186), 0.0022, paper_hi, 0.85)
    _draw_segment(canvas, uu, vv, (0.874, 0.147), (0.896, 0.147), 0.0020, paper_hi, 0.85)

    return _rgba_to_blender_image("Tex_Xuan_Scroll", canvas)


def make_brocade_texture() -> bpy.types.Image:
    """Warm woven silk brocade mounting border."""
    s = 256
    u = np.linspace(0.0, 1.0, s, dtype=np.float32)[None, :]
    v = np.linspace(0.0, 1.0, s, dtype=np.float32)[:, None]
    uu = np.broadcast_to(u, (s, s))
    vv = np.broadcast_to(v, (s, s))

    weave = (np.sin(uu * math.pi * 64.0) * 0.5 + 0.5) * 0.5 + (np.sin(vv * math.pi * 64.0) * 0.5 + 0.5) * 0.5
    cloud = _fbm(uu, vv, 6.0, 6.0, 3, seed=101)
    # Subtle traditional key-fret diamond shimmer
    diag = np.abs(np.sin((uu + vv) * math.pi * 10.0) * np.sin((uu - vv) * math.pi * 10.0))

    canvas = np.ones((s, s, 4), dtype=np.float32)
    base = 0.835 - 0.045 * cloud + 0.024 * weave + 0.022 * diag
    canvas[..., 0] = np.clip(base * 0.99, 0.0, 1.0)
    canvas[..., 1] = np.clip(base * 0.94, 0.0, 1.0)
    canvas[..., 2] = np.clip(base * 0.84, 0.0, 1.0)
    return _rgba_to_blender_image("Tex_Brocade_Silk", canvas)


def make_rosewood_texture() -> bpy.types.Image:
    """Rich Chinese rosewood / walnut grain for scroll rollers and Xiangqi rims."""
    s = 256
    u = np.linspace(0.0, 1.0, s, dtype=np.float32)[None, :]
    v = np.linspace(0.0, 1.0, s, dtype=np.float32)[:, None]
    uu = np.broadcast_to(u, (s, s))
    vv = np.broadcast_to(v, (s, s))

    warp = _fbm(uu, vv, 3.0, 10.0, 4, seed=131)
    rings = np.sin((uu * 14.0 + warp * 2.6) * math.pi) * 0.5 + 0.5
    pores = _value_noise(uu, vv, 14.0, 96.0, seed=149)

    canvas = np.ones((s, s, 4), dtype=np.float32)
    t = rings * 0.72 + pores * 0.28
    # Deep mahogany/rosewood (#26120a -> #5c2e19)
    canvas[..., 0] = 0.16 + 0.23 * t
    canvas[..., 1] = 0.075 + 0.115 * t
    canvas[..., 2] = 0.042 + 0.060 * t
    return _rgba_to_blender_image("Tex_Rosewood", canvas)


def make_soapstone_texture() -> bpy.types.Image:
    """Deep imperial cinnabar-vermilion Shoushan soapstone with restrained amber mineral veins."""
    s = 256
    u = np.linspace(0.0, 1.0, s, dtype=np.float32)[None, :]
    v = np.linspace(0.0, 1.0, s, dtype=np.float32)[:, None]
    uu = np.broadcast_to(u, (s, s))
    vv = np.broadcast_to(v, (s, s))

    f1 = _fbm(uu, vv, 4.0, 4.0, 4, seed=181)
    vein = np.exp(-((np.sin((uu * 3.0 + vv * 2.2 + f1 * 2.5) * math.pi)) ** 2) * 28.0)

    canvas = np.ones((s, s, 4), dtype=np.float32)
    # Rich authentic vermilion #b5342a with subtle warm ochre-cinnabar mineral wisps
    canvas[..., 0] = np.clip(0.50 + 0.14 * f1 + 0.09 * vein, 0.0, 1.0)
    canvas[..., 1] = np.clip(0.10 + 0.05 * f1 + 0.07 * vein, 0.0, 1.0)
    canvas[..., 2] = np.clip(0.08 + 0.03 * f1 + 0.03 * vein, 0.0, 1.0)
    return _rgba_to_blender_image("Tex_Soapstone", canvas)


def make_xiangqi_face_texture(is_red: bool) -> bpy.types.Image:
    """Sculpted Xiangqi medallion top texture with double ring and carved calligraphic glyph."""
    s = 256
    u = np.linspace(0.0, 1.0, s, dtype=np.float32)[None, :]
    v = np.linspace(0.0, 1.0, s, dtype=np.float32)[:, None]
    uu = np.broadcast_to(u, (s, s))
    vv = np.broadcast_to(v, (s, s))

    grain = _fbm(uu, vv, 4.0, 12.0, 3, seed=211 if is_red else 223)
    rings = np.sin((uu * 10.0 + grain * 2.0) * math.pi) * 0.5 + 0.5
    canvas = np.ones((s, s, 4), dtype=np.float32)

    if is_red:
        # Warm turned boxwood/rosewood face (#e2cba5 -> #cfa97a)
        canvas[..., 0] = 0.80 + 0.09 * rings
        canvas[..., 1] = 0.68 + 0.08 * rings
        canvas[..., 2] = 0.50 + 0.06 * rings
        glyph_col = (0.69, 0.18, 0.14)  # Vermilion lacquer
    else:
        # Dark lacquered ebony-walnut face (#27211c -> #382f27)
        canvas[..., 0] = 0.16 + 0.07 * rings
        canvas[..., 1] = 0.13 + 0.06 * rings
        canvas[..., 2] = 0.11 + 0.05 * rings
        glyph_col = (0.82, 0.65, 0.34)  # Antique ochre-gold lacquer

    # Concentric recessed double border rings
    _draw_circle(canvas, uu, vv, (0.5, 0.5), 0.425, glyph_col, 0.92, ring_thickness=0.022)
    _draw_circle(canvas, uu, vv, (0.5, 0.5), 0.378, glyph_col, 0.68, ring_thickness=0.010)

    # Crisp calligraphic strokes: Red = "帥" (General), Black = "將" (Marshal)
    lw = 0.032
    if is_red:
        # Left radical of 帥 (simplified-traditional brush strokes)
        strokes = [
            ((0.35, 0.72), (0.29, 0.63)),
            ((0.29, 0.64), (0.29, 0.32)),
            ((0.29, 0.62), (0.43, 0.62)),
            ((0.43, 0.62), (0.43, 0.48)),
            ((0.29, 0.50), (0.43, 0.50)),
            ((0.29, 0.40), (0.42, 0.37)),
            # Right radical 巾
            ((0.52, 0.63), (0.72, 0.63)),
            ((0.52, 0.63), (0.52, 0.39)),
            ((0.72, 0.63), (0.72, 0.39)),
            ((0.62, 0.74), (0.62, 0.25)),
        ]
    else:
        # Calligraphic "将" (clear traditional-inspired brush strokes)
        strokes = [
            # Left 丬
            ((0.36, 0.73), (0.36, 0.27)),
            ((0.27, 0.64), (0.32, 0.56)),
            ((0.26, 0.43), (0.36, 0.49)),
            # Top right 夕
            ((0.56, 0.74), (0.45, 0.57)),
            ((0.53, 0.69), (0.69, 0.69)),
            ((0.69, 0.69), (0.52, 0.51)),
            ((0.51, 0.61), (0.58, 0.57)),
            # Bottom right 寸
            ((0.44, 0.43), (0.74, 0.43)),
            ((0.65, 0.51), (0.65, 0.27)),
            ((0.65, 0.27), (0.58, 0.29)),
            ((0.49, 0.37), (0.55, 0.32)),
        ]

    for p0, p1 in strokes:
        _draw_segment(canvas, uu, vv, p0, p1, lw, glyph_col, 0.96)

    return _rgba_to_blender_image("Tex_Xiangqi_Red" if is_red else "Tex_Xiangqi_Black", canvas)


def make_card_atlas_texture() -> bpy.types.Image:
    """5-card horizontal atlas (640x256): Xuan-ivory fronts + celadon-ink brocade card back."""
    # Columns 0..4: 5 distinct card faces; we'll map front faces to tiles 0..4 and back to tile 5 (6 tiles total)
    tiles = 6
    tw, th = 128, 200
    w, h = tw * tiles, th
    canvas = np.ones((h, w, 4), dtype=np.float32)

    ivory = (0.972, 0.953, 0.910)
    gold = (0.68, 0.50, 0.21)
    vermilion = (0.71, 0.20, 0.16)
    ink = (0.12, 0.11, 0.10)
    jade = (0.18, 0.43, 0.34)

    for idx in range(tiles):
        x0 = idx * tw
        sub = canvas[:, x0:x0 + tw, :]
        u = np.linspace(0.0, 1.0, tw, dtype=np.float32)[None, :]
        v = np.linspace(0.0, 1.0, th, dtype=np.float32)[:, None]
        uu = np.broadcast_to(u, (th, tw))
        vv = np.broadcast_to(v, (th, tw))

        paper = _fbm(uu, vv, 4.0, 6.0, 3, seed=300 + idx * 17)
        if idx < 5:
            # Card face
            for c in range(3):
                sub[..., c] = ivory[c] - 0.03 * paper
            # Delicate gold inner border
            for p0, p1 in [((0.08, 0.06), (0.92, 0.06)), ((0.08, 0.94), (0.92, 0.94)),
                           ((0.08, 0.06), (0.08, 0.94)), ((0.92, 0.06), (0.92, 0.94))]:
                _draw_segment(sub, uu, vv, p0, p1, 0.014, gold, 0.72)

            aspect = tw / th
            if idx == 0:
                # Vermilion Diamond (方片)
                pts = [(0.5, 0.67), (0.72, 0.50), (0.5, 0.33), (0.28, 0.50)]
                for a, b in zip(pts, pts[1:] + pts[:1]):
                    _draw_segment(sub, uu, vv, a, b, 0.032, vermilion, 0.95)
                _draw_circle(sub, uu, vv, (0.5, 0.50), 0.10, vermilion, 0.92, aspect=aspect)
                _draw_circle(sub, uu, vv, (0.22, 0.84), 0.045, vermilion, 0.92, aspect=aspect)
                _draw_circle(sub, uu, vv, (0.78, 0.16), 0.045, vermilion, 0.92, aspect=aspect)
            elif idx == 1:
                # Ink Spade (黑桃)
                _draw_circle(sub, uu, vv, (0.42, 0.47), 0.095, ink, 0.95, aspect=aspect)
                _draw_circle(sub, uu, vv, (0.58, 0.47), 0.095, ink, 0.95, aspect=aspect)
                _draw_segment(sub, uu, vv, (0.31, 0.50), (0.50, 0.68), 0.065, ink, 0.95)
                _draw_segment(sub, uu, vv, (0.69, 0.50), (0.50, 0.68), 0.065, ink, 0.95)
                _draw_segment(sub, uu, vv, (0.50, 0.44), (0.50, 0.33), 0.045, ink, 0.95)
                _draw_segment(sub, uu, vv, (0.40, 0.34), (0.60, 0.34), 0.032, ink, 0.95)
                _draw_circle(sub, uu, vv, (0.22, 0.84), 0.042, ink, 0.92, aspect=aspect)
            elif idx == 2:
                # Center Hero Card: Grand Vermilion Joker Seal (大王 · 朱砂冠印)
                _draw_circle(sub, uu, vv, (0.5, 0.52), 0.22, vermilion, 0.95, ring_thickness=0.025, aspect=aspect)
                _draw_circle(sub, uu, vv, (0.5, 0.52), 0.17, gold, 0.85, ring_thickness=0.015, aspect=aspect)
                # Stylized "王" crown strokes in center
                _draw_segment(sub, uu, vv, (0.36, 0.60), (0.64, 0.60), 0.032, vermilion, 0.96)
                _draw_segment(sub, uu, vv, (0.39, 0.52), (0.61, 0.52), 0.030, vermilion, 0.96)
                _draw_segment(sub, uu, vv, (0.34, 0.44), (0.66, 0.44), 0.034, vermilion, 0.96)
                _draw_segment(sub, uu, vv, (0.50, 0.60), (0.50, 0.44), 0.034, vermilion, 0.96)
                _draw_segment(sub, uu, vv, (0.19, 0.86), (0.28, 0.86), 0.024, vermilion, 0.92)
                _draw_segment(sub, uu, vv, (0.235, 0.86), (0.235, 0.78), 0.024, vermilion, 0.92)
            elif idx == 3:
                # Vermilion Heart (红桃)
                _draw_circle(sub, uu, vv, (0.41, 0.57), 0.105, vermilion, 0.95, aspect=aspect)
                _draw_circle(sub, uu, vv, (0.59, 0.57), 0.105, vermilion, 0.95, aspect=aspect)
                _draw_segment(sub, uu, vv, (0.31, 0.53), (0.50, 0.35), 0.070, vermilion, 0.95)
                _draw_segment(sub, uu, vv, (0.69, 0.53), (0.50, 0.35), 0.070, vermilion, 0.95)
                _draw_circle(sub, uu, vv, (0.22, 0.84), 0.045, vermilion, 0.92, aspect=aspect)
            else:
                # Ink Club (梅花)
                _draw_circle(sub, uu, vv, (0.50, 0.60), 0.095, ink, 0.95, aspect=aspect)
                _draw_circle(sub, uu, vv, (0.39, 0.48), 0.095, ink, 0.95, aspect=aspect)
                _draw_circle(sub, uu, vv, (0.61, 0.48), 0.095, ink, 0.95, aspect=aspect)
                _draw_segment(sub, uu, vv, (0.50, 0.48), (0.50, 0.34), 0.045, ink, 0.95)
                _draw_segment(sub, uu, vv, (0.40, 0.34), (0.60, 0.34), 0.030, ink, 0.95)
                _draw_circle(sub, uu, vv, (0.22, 0.84), 0.042, ink, 0.92, aspect=aspect)
        else:
            # Tile 5: Card Back — celadon-jade brocade lattice with gold border
            lattice = np.abs(np.sin((uu + vv) * math.pi * 12.0) * np.sin((uu - vv) * math.pi * 12.0))
            for c in range(3):
                sub[..., c] = jade[c] * (0.85 + 0.25 * lattice) - 0.02 * paper
            for p0, p1 in [((0.09, 0.07), (0.91, 0.07)), ((0.09, 0.93), (0.91, 0.93)),
                           ((0.09, 0.07), (0.09, 0.93)), ((0.91, 0.07), (0.91, 0.93))]:
                _draw_segment(sub, uu, vv, p0, p1, 0.020, gold, 0.88)
            _draw_circle(sub, uu, vv, (0.5, 0.5), 0.16, gold, 0.85, ring_thickness=0.02, aspect=tw / th)

    return _rgba_to_blender_image("Tex_Card_Atlas", canvas)


# ---------------------------------------------------------------------------
# PBR Material Helpers (glTF 2.0 friendly Principled BSDF)
# ---------------------------------------------------------------------------

def _set_input(node: bpy.types.Node, names: Iterable[str], value) -> None:
    for n in names:
        if n in node.inputs:
            node.inputs[n].default_value = value
            return


def make_pbr_material(
    name: str,
    base_color: tuple[float, float, float, float] = (0.8, 0.8, 0.8, 1.0),
    metallic: float = 0.0,
    roughness: float = 0.5,
    coat_weight: float = 0.0,
    coat_roughness: float = 0.1,
    image: bpy.types.Image | None = None,
    double_sided: bool = False,
) -> bpy.types.Material:
    mat = bpy.data.materials.new(name=name)
    if mat.node_tree is None:
        mat.use_nodes = True
    mat.use_backface_culling = not double_sided
    nt = mat.node_tree
    nt.nodes.clear()

    out = nt.nodes.new("ShaderNodeOutputMaterial")
    out.location = (300, 0)
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.location = (0, 0)
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    _set_input(bsdf, ("Base Color",), base_color)
    _set_input(bsdf, ("Metallic",), metallic)
    _set_input(bsdf, ("Roughness",), roughness)
    if coat_weight > 0.0:
        _set_input(bsdf, ("Coat Weight", "Clearcoat"), coat_weight)
        _set_input(bsdf, ("Coat Roughness", "Clearcoat Roughness"), coat_roughness)

    if image is not None:
        tex = nt.nodes.new("ShaderNodeTexImage")
        tex.location = (-320, 0)
        tex.image = image
        nt.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])

    return mat


def _link_obj(obj: bpy.types.Object, parent: bpy.types.Object | None = None) -> bpy.types.Object:
    bpy.context.scene.collection.objects.link(obj)
    if parent is not None:
        obj.parent = parent
    return obj


def _set_smooth(mesh: bpy.types.Mesh) -> None:
    mesh.polygons.foreach_set("use_smooth", [True] * len(mesh.polygons))
    mesh.update()


def _create_lathe_object(
    name: str,
    profile_rz: list[tuple[float, float]],
    segments: int,
    material: bpy.types.Material,
    parent: bpy.types.Object | None = None,
    axis: str = "Z",
    planar_top_uv: bool = False,
    planar_uv_radius: float = 1.0,
) -> bpy.types.Object:
    """Create a clean, manifold lathed mesh from (radius, height) pairs."""
    bm = bmesh.new()
    rings: list[list[bmesh.types.BMVert]] = []

    for _idx, (r, h) in enumerate(profile_rz):
        if r <= 1e-6:
            co = Vector((0.0, 0.0, h)) if axis == "Z" else Vector((h, 0.0, 0.0))
            v = bm.verts.new(co)
            rings.append([v])
            continue

        ring = []
        for s in range(segments):
            ang = (2.0 * math.pi * s) / segments
            ca, sa = math.cos(ang), math.sin(ang)
            if axis == "Z":
                co = Vector((r * ca, r * sa, h))
            else:
                co = Vector((h, r * ca, r * sa))
            ring.append(bm.verts.new(co))
        rings.append(ring)

    bm.verts.ensure_lookup_table()
    uv_layer = bm.loops.layers.uv.new("UVMap")

    for ri in range(len(rings) - 1):
        r0 = rings[ri]
        r1 = rings[ri + 1]
        if len(r0) == 1 and len(r1) > 1:
            p = r0[0]
            for s in range(segments):
                v1 = r1[s]
                v2 = r1[(s + 1) % segments]
                try:
                    bm.faces.new((p, v2, v1))
                except ValueError:
                    pass
        elif len(r0) > 1 and len(r1) == 1:
            p = r1[0]
            for s in range(segments):
                v1 = r0[s]
                v2 = r0[(s + 1) % segments]
                try:
                    bm.faces.new((v1, v2, p))
                except ValueError:
                    pass
        elif len(r0) > 1 and len(r1) > 1:
            for s in range(segments):
                sn = (s + 1) % segments
                try:
                    bm.faces.new((r0[s], r0[sn], r1[sn], r1[s]))
                except ValueError:
                    pass

    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)

    # Assign clean UVs
    for f in bm.faces:
        for loop in f.loops:
            co = loop.vert.co
            if planar_top_uv and axis == "Z":
                u = 0.5 + (co.x / (2.0 * planar_uv_radius))
                v = 0.5 + (co.y / (2.0 * planar_uv_radius))
                loop[uv_layer].uv = (u, v)
            else:
                if axis == "Z":
                    u = (math.atan2(co.y, co.x) / (2.0 * math.pi)) % 1.0
                    v = co.z * 0.5 + 0.5
                else:
                    u = (math.atan2(co.z, co.y) / (2.0 * math.pi)) % 1.0
                    v = co.x * 0.35 + 0.5
                loop[uv_layer].uv = (u, v)

    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    _set_smooth(mesh)
    mesh.materials.append(material)

    obj = bpy.data.objects.new(name, mesh)
    return _link_obj(obj, parent=parent)


# ---------------------------------------------------------------------------
# Asset 1: Floating Ink-Wash Xuan-Paper Scroll & Carved Inkstone
# ---------------------------------------------------------------------------

def scroll_wave_z(x: float, y: float) -> float:
    """Graceful architectural wave curvature of the floating unfurled scroll."""
    # Gentle rhythmic wave along X + subtle organic lift toward back edge
    w_x = 0.042 * math.sin(x * 1.42) + 0.022 * math.cos(x * 2.55)
    # Softly curl downward right near the left/right roller edges so paper hugs rollers
    edge_t = max(0.0, (abs(x) - 1.48) / 0.30)
    edge_curl = -0.048 * (edge_t * edge_t)
    w_y = 0.018 * math.cos(y * 1.85) + 0.012 * (y * 0.4)
    return w_x + edge_curl + w_y


def _build_curved_sheet(
    name: str,
    width: float,
    depth: float,
    thickness: float,
    nx: int,
    ny: int,
    z_offset: float,
    material: bpy.types.Material,
    parent: bpy.types.Object,
    y_offset: float = 0.0,
) -> bpy.types.Object:
    """Build a solid curved parchment/brocade sheet with clean top/bottom/edge geometry and UVs."""
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.new("UVMap")

    top_grid: list[list[bmesh.types.BMVert]] = []
    bot_grid: list[list[bmesh.types.BMVert]] = []

    for j in range(ny + 1):
        v = j / ny
        y = (v - 0.5) * depth + y_offset
        row_t = []
        row_b = []
        for i in range(nx + 1):
            u = i / nx
            x = (u - 0.5) * width
            z = scroll_wave_z(x, y) + z_offset
            row_t.append(bm.verts.new(Vector((x, y, z + thickness * 0.5))))
            row_b.append(bm.verts.new(Vector((x, y, z - thickness * 0.5))))
        top_grid.append(row_t)
        bot_grid.append(row_b)

    # Top and bottom faces
    for j in range(ny):
        for i in range(nx):
            f_top = bm.faces.new((top_grid[j][i], top_grid[j][i + 1], top_grid[j + 1][i + 1], top_grid[j + 1][i]))
            uvs = [
                (i / nx, j / ny),
                ((i + 1) / nx, j / ny),
                ((i + 1) / nx, (j + 1) / ny),
                (i / nx, (j + 1) / ny),
            ]
            for loop, uv in zip(f_top.loops, uvs):
                loop[uv_layer].uv = uv

            f_bot = bm.faces.new((bot_grid[j][i], bot_grid[j + 1][i], bot_grid[j + 1][i + 1], bot_grid[j][i + 1]))
            for loop, uv in zip(f_bot.loops, [uvs[0], uvs[3], uvs[2], uvs[1]]):
                loop[uv_layer].uv = uv

    # Side perimeter walls with matched boundary UVs
    for i in range(nx):
        u0, u1 = i / nx, (i + 1) / nx
        f_front = bm.faces.new((bot_grid[0][i], bot_grid[0][i + 1], top_grid[0][i + 1], top_grid[0][i]))
        for loop, uv in zip(f_front.loops, [(u0, 0.0), (u1, 0.0), (u1, 0.0), (u0, 0.0)]):
            loop[uv_layer].uv = uv
        f_back = bm.faces.new((top_grid[ny][i], top_grid[ny][i + 1], bot_grid[ny][i + 1], bot_grid[ny][i]))
        for loop, uv in zip(f_back.loops, [(u0, 1.0), (u1, 1.0), (u1, 1.0), (u0, 1.0)]):
            loop[uv_layer].uv = uv
    for j in range(ny):
        v0, v1 = j / ny, (j + 1) / ny
        f_left = bm.faces.new((top_grid[j][0], top_grid[j + 1][0], bot_grid[j + 1][0], bot_grid[j][0]))
        for loop, uv in zip(f_left.loops, [(0.0, v0), (0.0, v1), (0.0, v1), (0.0, v0)]):
            loop[uv_layer].uv = uv
        f_right = bm.faces.new((bot_grid[j][nx], bot_grid[j + 1][nx], top_grid[j + 1][nx], top_grid[j][nx]))
        for loop, uv in zip(f_right.loops, [(1.0, v0), (1.0, v1), (1.0, v1), (1.0, v0)]):
            loop[uv_layer].uv = uv

    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    _set_smooth(mesh)
    mesh.materials.append(material)

    obj = bpy.data.objects.new(name, mesh)
    return _link_obj(obj, parent=parent)


def _build_scroll_roller(
    side_sign: float,
    mat_rosewood: bpy.types.Material,
    mat_brass: bpy.types.Material,
    mat_paper_wrap: bpy.types.Material,
    mat_jade_tip: bpy.types.Material,
    parent: bpy.types.Object,
) -> None:
    """Turned rosewood scroll roller with rolled paper collar and stately brushed brass endcaps."""
    tag = "Right" if side_sign > 0 else "Left"
    x_pos = side_sign * 1.80
    z_pos = scroll_wave_z(x_pos, 0.0) - 0.015

    roller_root = bpy.data.objects.new(f"Scroll_Roller_{tag}", None)
    roller_root.location = (x_pos, 0.0, z_pos)
    _link_obj(roller_root, parent=parent)

    # Rotate lathed Z-axis cylinder to align along Y-axis (scroll depth)
    y_rot = Euler((math.radians(90.0), 0.0, 0.0), "XYZ")

    # 1. Rolled brocade/paper collar hugging the roller bar
    wrap_profile = [
        (0.056, -1.07),
        (0.080, -1.05),
        (0.084, -1.01),
        (0.084, 1.01),
        (0.080, 1.05),
        (0.056, 1.07),
    ]
    wrap = _create_lathe_object(f"Scroll_Wrap_{tag}", wrap_profile, 24, mat_paper_wrap, parent=roller_root)
    wrap.rotation_euler = y_rot

    # 2. Turned rosewood shaft extending cleanly past the brocade border
    wood_profile = [
        (0.0, -1.32),
        (0.058, -1.32),
        (0.068, -1.28),
        (0.068, -1.06),
        (0.058, -1.06),
        (0.058, 1.06),
        (0.068, 1.06),
        (0.068, 1.28),
        (0.058, 1.32),
        (0.0, 1.32),
    ]
    wood = _create_lathe_object(f"Scroll_WoodShaft_{tag}", wood_profile, 24, mat_rosewood, parent=roller_root)
    wood.rotation_euler = y_rot

    # 3. Brushed antique brass endcaps (front & back of each roller)
    for end_sign, end_tag in ((-1.0, "Front"), (1.0, "Back")):
        cap_profile = [
            (0.060, 1.26),
            (0.078, 1.275),
            (0.078, 1.34),
            (0.058, 1.37),
            (0.074, 1.40),
            (0.070, 1.50),
            (0.052, 1.54),
            (0.0, 1.555),
        ]
        if end_sign < 0:
            cap_profile = [(r, -h) for r, h in reversed(cap_profile)]
        cap = _create_lathe_object(f"Scroll_BrassCap_{tag}_{end_tag}", cap_profile, 24, mat_brass, parent=roller_root)
        cap.rotation_euler = y_rot

        # Celadon-jade finial cabochon tip
        tip_profile = [
            (0.0, 1.545),
            (0.044, 1.55),
            (0.038, 1.585),
            (0.022, 1.61),
            (0.0, 1.62),
        ]
        if end_sign < 0:
            tip_profile = [(r, -h) for r, h in reversed(tip_profile)]
        tip = _create_lathe_object(f"Scroll_JadeTip_{tag}_{end_tag}", tip_profile, 18, mat_jade_tip, parent=roller_root)
        tip.rotation_euler = y_rot


def _build_inkstone_accent(
    mat_slate: bpy.types.Material,
    mat_ink_pool: bpy.types.Material,
    mat_brass: bpy.types.Material,
    mat_rosewood: bpy.types.Material,
    parent: bpy.types.Object,
) -> bpy.types.Object:
    """Carved Duanxi slate inkstone (端溪砚台) with glossy ink well & calligraphy brush."""
    inkstone_root = bpy.data.objects.new("Scroll_Inkstone", None)
    ix, iy = -1.26, 0.62
    iz = scroll_wave_z(ix, iy) + 0.016
    inkstone_root.location = (ix, iy, iz)
    inkstone_root.rotation_euler = Euler((0.0, -0.02, math.radians(-16.0)), "XYZ")
    _link_obj(inkstone_root, parent=parent)

    # Sculpted bevelled rectangular-oval Duanxi inkstone slab with recessed grinding well
    bm = bmesh.new()
    # Create outer slab via beveled cube
    bmesh.ops.create_cube(bm, size=1.0)
    bmesh.ops.scale(bm, vec=(0.46, 0.30, 0.072), verts=bm.verts)
    bmesh.ops.translate(bm, vec=(0.0, 0.0, 0.036), verts=bm.verts)
    bmesh.ops.bevel(bm, geom=list(bm.edges), offset=0.022, segments=3, affect="EDGES", clamp_overlap=True)

    # Inset top face slightly to carve the recessed ink well
    top_faces = [f for f in bm.faces if f.normal.z > 0.85]
    if top_faces:
        res = bmesh.ops.inset_region(bm, faces=top_faces, thickness=0.035, depth=-0.022, use_even_offset=True)
        for f in res.get("faces", []):
            # Slightly slant the floor into the deep ink well toward +X
            for v in f.verts:
                if v.co.x > 0.02:
                    v.co.z -= 0.008

    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new("Inkstone_Body")
    bm.to_mesh(mesh)
    bm.free()
    _set_smooth(mesh)
    mesh.materials.append(mat_slate)
    body = bpy.data.objects.new("Inkstone_Body", mesh)
    _link_obj(body, parent=inkstone_root)

    # Glossy black liquid ink pool nestled inside the recessed well
    pool_profile = [
        (0.0, 0.044),
        (0.11, 0.046),
        (0.145, 0.049),
        (0.0, 0.050),
    ]
    pool = _create_lathe_object("Inkstone_LiquidPool", pool_profile, 22, mat_ink_pool, parent=inkstone_root)
    pool.scale = (1.15, 0.72, 1.0)
    pool.location = (0.04, 0.0, 0.004)

    # Miniature bamboo/rosewood calligraphy brush resting diagonally across the inkstone rim
    brush_root = bpy.data.objects.new("Inkstone_Brush", None)
    brush_root.location = (0.02, -0.02, 0.088)
    brush_root.rotation_euler = Euler((math.radians(84.0), math.radians(10.0), math.radians(52.0)), "XYZ")
    _link_obj(brush_root, parent=inkstone_root)

    shaft_prof = [
        (0.0, -0.24),
        (0.014, -0.23),
        (0.017, 0.14),
        (0.019, 0.16),
        (0.0, 0.16),
    ]
    _create_lathe_object("Brush_Shaft", shaft_prof, 16, mat_rosewood, parent=brush_root)

    ferrule_prof = [
        (0.017, 0.14),
        (0.021, 0.145),
        (0.021, 0.195),
        (0.017, 0.20),
    ]
    _create_lathe_object("Brush_Ferrule", ferrule_prof, 16, mat_brass, parent=brush_root)

    tip_prof = [
        (0.016, 0.195),
        (0.018, 0.225),
        (0.012, 0.265),
        (0.004, 0.295),
        (0.0, 0.308),
    ]
    _create_lathe_object("Brush_InkTip", tip_prof, 16, mat_ink_pool, parent=brush_root)

    return inkstone_root


def build_ink_scroll_board(mats: dict[str, bpy.types.Material]) -> bpy.types.Object:
    """Assemble the complete floating unfurled Xuan-paper scroll board."""
    root = bpy.data.objects.new("Ink_Scroll_Board", None)
    _link_obj(root)

    # 1. Silk brocade backing mount
    _build_curved_sheet(
        name="Scroll_Brocade_Mount",
        width=3.56,
        depth=2.14,
        thickness=0.016,
        nx=36,
        ny=14,
        z_offset=0.0,
        material=mats["brocade"],
        parent=root,
    )

    # 2. Central Xuan-paper painting/board heart
    _build_curved_sheet(
        name="Scroll_Xuan_Paper",
        width=3.26,
        depth=1.86,
        thickness=0.010,
        nx=36,
        ny=14,
        z_offset=0.010,
        material=mats["xuan_paper"],
        parent=root,
    )

    # 3. Ebony top/bottom inlaid trim moldings following the scroll curvature
    for y_sign, label in ((-1.0, "Front"), (1.0, "Back")):
        _build_curved_sheet(
            name=f"Scroll_Inlay_Trim_{label}",
            width=3.54,
            depth=0.036,
            thickness=0.022,
            nx=28,
            ny=2,
            z_offset=0.004,
            material=mats["ebony"],
            parent=root,
            y_offset=y_sign * 1.072,
        )

    # 4. Left & right rosewood rollers with brushed brass endcaps
    _build_scroll_roller(-1.0, mats["rosewood"], mats["brass"], mats["brocade"], mats["celadon_jade"], root)
    _build_scroll_roller(1.0, mats["rosewood"], mats["brass"], mats["brocade"], mats["celadon_jade"], root)

    # 5. Carved Duanxi slate inkstone + resting brush on upper-left corner
    _build_inkstone_accent(mats["inkstone"], mats["ink_pool"], mats["brass"], mats["rosewood"], root)

    return root


# ---------------------------------------------------------------------------
# Asset 2: Sculpted Scholar Game Pieces (5 Named Groups)
# ---------------------------------------------------------------------------

def _build_go_stone(name: str, radius: float, height: float, mat: bpy.types.Material, parent: bpy.types.Object) -> bpy.types.Object:
    """Smooth bi-convex Yunzi Go stone profile."""
    profile: list[tuple[float, float]] = []
    steps = 12
    for k in range(steps + 1):
        theta = -math.pi * 0.5 + math.pi * (k / steps)
        # Slightly flattened lenticular bi-convex shape
        r = radius * math.cos(theta)
        z = (height * 0.5) * math.sin(theta) * (1.0 - 0.14 * (math.cos(theta) ** 2))
        if k == 0 or k == steps:
            r = 0.0
        profile.append((r, z))
    return _create_lathe_object(name, profile, 26, mat, parent=parent)


def build_piece_gomoku(mats: dict[str, bpy.types.Material], root: bpy.types.Object) -> bpy.types.Object:
    """Piece_Gomoku: Carved obsidian & celadon-jade bi-convex Go stones with walnut saucer."""
    group = bpy.data.objects.new("Piece_Gomoku", None)
    group.location = (-0.98, -0.26, 0.24)
    _link_obj(group, parent=root)

    # Turned dark rosewood stone saucer dish with matte interior
    saucer_prof = [
        (0.0, -0.105),
        (0.19, -0.102),
        (0.27, -0.074),
        (0.305, -0.030),
        (0.285, -0.022),
        (0.245, -0.055),
        (0.16, -0.076),
        (0.0, -0.080),
    ]
    _create_lathe_object("Gomoku_Saucer", saucer_prof, 28, mats["walnut_matte"], parent=group)

    # Hero Obsidian Black Stone
    s1 = _build_go_stone("Gomoku_Stone_Obsidian_Hero", 0.162, 0.084, mats["obsidian"], group)
    s1.location = (-0.095, -0.01, 0.018)
    s1.rotation_euler = Euler((math.radians(12.0), math.radians(-14.0), math.radians(10.0)), "XYZ")

    # Hero Celadon-Jade Stone (cleanly separated from obsidian stones)
    s2 = _build_go_stone("Gomoku_Stone_Jade_Hero", 0.158, 0.082, mats["celadon_jade"], group)
    s2.location = (0.125, -0.065, 0.088)
    s2.rotation_euler = Euler((math.radians(-16.0), math.radians(20.0), math.radians(-14.0)), "XYZ")

    # Floating companion Black Stone above & back
    s3 = _build_go_stone("Gomoku_Stone_Obsidian_Accent", 0.130, 0.068, mats["obsidian"], group)
    s3.location = (0.010, 0.145, 0.165)
    s3.rotation_euler = Euler((math.radians(22.0), math.radians(10.0), math.radians(26.0)), "XYZ")

    return group


def _build_xiangqi_disc(
    name: str,
    radius: float,
    height: float,
    mat_body: bpy.types.Material,
    mat_face: bpy.types.Material,
    parent: bpy.types.Object,
) -> bpy.types.Object:
    """Turned wooden Xiangqi medallion with beveled rim & recessed carved top face."""
    disc_root = bpy.data.objects.new(name, None)
    _link_obj(disc_root, parent=parent)

    r = radius
    h = height
    # Body with waist groove, beveled rim, and recessed top dish
    body_prof = [
        (0.0, -h * 0.50),
        (r * 0.86, -h * 0.50),
        (r * 0.96, -h * 0.40),
        (r * 1.00, -h * 0.18),
        (r * 0.965, 0.0),
        (r * 1.00, h * 0.18),
        (r * 0.96, h * 0.42),
        (r * 0.88, h * 0.50),
        (r * 0.81, h * 0.50),
        (r * 0.77, h * 0.37),
        (0.0, h * 0.37),
    ]
    _create_lathe_object(f"{name}_Rim", body_prof, 32, mat_body, parent=disc_root)

    # Recessed top medallion cap with clean planar UV mapping for carved calligraphy
    face_prof = [
        (0.0, h * 0.375),
        (r * 0.765, h * 0.375),
        (r * 0.785, h * 0.415),
        (0.0, h * 0.418),
    ]
    _create_lathe_object(
        f"{name}_Face",
        face_prof,
        32,
        mat_face,
        parent=disc_root,
        planar_top_uv=True,
        planar_uv_radius=r * 0.80,
    )
    return disc_root


def build_piece_xiangqi(mats: dict[str, bpy.types.Material], root: bpy.types.Object) -> bpy.types.Object:
    """Piece_Xiangqi: Sculpted rosewood '帥' & dark ebony '將' Xiangqi medallions."""
    group = bpy.data.objects.new("Piece_Xiangqi", None)
    group.location = (-0.34, 0.44, 0.28)
    _link_obj(group, parent=root)

    # Hero Red Rosewood General ("帥") leaning heroically toward viewer
    red_disc = _build_xiangqi_disc("Xiangqi_Red_General", 0.255, 0.105, mats["rosewood"], mats["xiangqi_red"], group)
    red_disc.location = (-0.06, -0.04, 0.05)
    red_disc.rotation_euler = Euler((math.radians(38.0), math.radians(-14.0), math.radians(-12.0)), "XYZ")

    # Companion Black Ebony Marshal ("將") nestled beside & slightly behind
    blk_disc = _build_xiangqi_disc("Xiangqi_Black_Marshal", 0.235, 0.098, mats["ebony"], mats["xiangqi_black"], group)
    blk_disc.location = (0.19, 0.12, -0.02)
    blk_disc.rotation_euler = Euler((math.radians(16.0), math.radians(18.0), math.radians(24.0)), "XYZ")

    return group


def _build_bowed_card(
    name: str,
    tile_index: int,
    mat_cards: bpy.types.Material,
    parent: bpy.types.Object,
) -> bpy.types.Object:
    """Single gently arched playing card with thickness, rounded bevels, and atlas UVs."""
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.new("UVMap")

    w, h, t = 0.25, 0.37, 0.008
    nx, ny = 4, 6
    tiles = 6.0

    # Front and back grids with gentle longitudinal bow + corner rounding
    f_grid: list[list[bmesh.types.BMVert]] = []
    b_grid: list[list[bmesh.types.BMVert]] = []
    for j in range(ny + 1):
        v = j / ny
        y = (v - 0.5) * h
        bow = -0.016 * ((v - 0.5) * 2.0) ** 2
        f_row = []
        b_row = []
        for i in range(nx + 1):
            u = i / nx
            x = (u - 0.5) * w
            # Softly pinch extreme corner vertices inward for rounded card silhouette
            if (i in (0, nx)) and (j in (0, ny)):
                x *= 0.89
                y_adj = y * 0.92
            else:
                y_adj = y
            f_row.append(bm.verts.new(Vector((x, y_adj, bow + t * 0.5))))
            b_row.append(bm.verts.new(Vector((x, y_adj, bow - t * 0.5))))
        f_grid.append(f_row)
        b_grid.append(b_row)

    u_f0 = tile_index / tiles
    u_f1 = (tile_index + 1.0) / tiles
    u_b0 = 5.0 / tiles
    u_b1 = 1.0

    for j in range(ny):
        for i in range(nx):
            # Front face (+Z)
            ff = bm.faces.new((f_grid[j][i], f_grid[j][i + 1], f_grid[j + 1][i + 1], f_grid[j + 1][i]))
            f_uvs = [
                (u_f0 + (i / nx) * (u_f1 - u_f0), j / ny),
                (u_f0 + ((i + 1) / nx) * (u_f1 - u_f0), j / ny),
                (u_f0 + ((i + 1) / nx) * (u_f1 - u_f0), (j + 1) / ny),
                (u_f0 + (i / nx) * (u_f1 - u_f0), (j + 1) / ny),
            ]
            for loop, uv in zip(ff.loops, f_uvs):
                loop[uv_layer].uv = uv

            # Back face (-Z)
            bf = bm.faces.new((b_grid[j][i], b_grid[j + 1][i], b_grid[j + 1][i + 1], b_grid[j][i + 1]))
            b_uvs = [
                (u_b0 + (i / nx) * (u_b1 - u_b0), j / ny),
                (u_b0 + (i / nx) * (u_b1 - u_b0), (j + 1) / ny),
                (u_b0 + ((i + 1) / nx) * (u_b1 - u_b0), (j + 1) / ny),
                (u_b0 + ((i + 1) / nx) * (u_b1 - u_b0), j / ny),
            ]
            for loop, uv in zip(bf.loops, b_uvs):
                loop[uv_layer].uv = uv

    # Card edges
    edge_uv = (u_f0 + 0.01, 0.5)
    for i in range(nx):
        for f in (
            bm.faces.new((b_grid[0][i], b_grid[0][i + 1], f_grid[0][i + 1], f_grid[0][i])),
            bm.faces.new((f_grid[ny][i], f_grid[ny][i + 1], b_grid[ny][i + 1], b_grid[ny][i])),
        ):
            for loop in f.loops:
                loop[uv_layer].uv = edge_uv
    for j in range(ny):
        for f in (
            bm.faces.new((f_grid[j][0], f_grid[j + 1][0], b_grid[j + 1][0], b_grid[j][0])),
            bm.faces.new((b_grid[j][nx], b_grid[j + 1][nx], f_grid[j + 1][nx], f_grid[j][nx])),
        ):
            for loop in f.loops:
                loop[uv_layer].uv = edge_uv

    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    _set_smooth(mesh)
    mesh.materials.append(mat_cards)

    obj = bpy.data.objects.new(name, mesh)
    return _link_obj(obj, parent=parent)


def build_piece_doudizhu(mats: dict[str, bpy.types.Material], root: bpy.types.Object) -> bpy.types.Object:
    """Piece_Doudizhu: Tactile arched playing-card fan of 5 ink-wash cards, Joker front-and-center."""
    group = bpy.data.objects.new("Piece_Doudizhu", None)
    group.location = (1.10, -0.34, 0.32)
    _link_obj(group, parent=root)

    # Pivot cards gracefully in an overlapping fan facing toward the viewer
    fan_tilt = bpy.data.objects.new("Doudizhu_FanPivot", None)
    fan_tilt.rotation_euler = Euler((math.radians(64.0), math.radians(-5.0), math.radians(-16.0)), "XYZ")
    _link_obj(fan_tilt, parent=group)

    # Center card (index 2 = Grand Vermilion Joker Seal) arches forward as the focal card!
    angles_deg = [-28.0, -14.0, 0.0, 14.0, 28.0]
    z_offsets = [-0.022, -0.010, 0.018, -0.008, -0.020]
    for idx, (ang_deg, z_off) in enumerate(zip(angles_deg, z_offsets)):
        ang = math.radians(ang_deg)
        card = _build_bowed_card(f"Doudizhu_Card_{idx}", idx, mats["cards"], fan_tilt)
        pivot_r = 0.25
        card.location = (
            math.sin(ang) * pivot_r,
            (math.cos(ang) - 1.0) * pivot_r + 0.055,
            z_off,
        )
        card.rotation_euler = Euler((0.0, math.radians(-ang_deg * 0.20), -ang), "XYZ")

    return group


def build_piece_junqi(mats: dict[str, bpy.types.Material], root: bpy.types.Object) -> bpy.types.Object:
    """Piece_Junqi: Vermilion Shoushan soapstone scholar seal stamp (印章) with carved cloud finial."""
    group = bpy.data.objects.new("Piece_Junqi", None)
    group.location = (0.86, 0.50, 0.24)
    _link_obj(group, parent=root)

    # 1. Square carved soapstone seal pillar with chamfered waist collar & beveled vertical edges
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    bmesh.ops.scale(bm, vec=(0.25, 0.25, 0.38), verts=bm.verts)
    bmesh.ops.translate(bm, vec=(0.0, 0.0, 0.19), verts=bm.verts)
    # Taper top slightly like a museum scholar seal
    for v in bm.verts:
        if v.co.z > 0.2:
            v.co.x *= 0.94
            v.co.y *= 0.94
    bmesh.ops.bevel(bm, geom=list(bm.edges), offset=0.018, segments=3, affect="EDGES", clamp_overlap=True)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)

    # Box-project clean UVs onto pillar
    uv_layer = bm.loops.layers.uv.new("UVMap")
    for f in bm.faces:
        n = f.normal
        for loop in f.loops:
            co = loop.vert.co
            if abs(n.z) > 0.7:
                loop[uv_layer].uv = (co.x * 2.5 + 0.5, co.y * 2.5 + 0.5)
            elif abs(n.x) > abs(n.y):
                loop[uv_layer].uv = (co.y * 2.5 + 0.5, co.z * 2.2)
            else:
                loop[uv_layer].uv = (co.x * 2.5 + 0.5, co.z * 2.2)

    mesh_body = bpy.data.meshes.new("Junqi_Seal_Body")
    bm.to_mesh(mesh_body)
    bm.free()
    _set_smooth(mesh_body)
    mesh_body.materials.append(mats["soapstone"])
    seal_body = bpy.data.objects.new("Junqi_Seal_Body", mesh_body)
    seal_body.rotation_euler = Euler((math.radians(8.0), math.radians(-10.0), math.radians(24.0)), "XYZ")
    _link_obj(seal_body, parent=group)

    # 2. Stepped brass shoulder collar fitted snugly around upper neck of the seal
    bm_c = bmesh.new()
    bmesh.ops.create_cube(bm_c, size=1.0)
    bmesh.ops.scale(bm_c, vec=(0.242, 0.242, 0.022), verts=bm_c.verts)
    bmesh.ops.translate(bm_c, vec=(0.0, 0.0, 0.362), verts=bm_c.verts)
    bmesh.ops.bevel(bm_c, geom=list(bm_c.edges), offset=0.012, segments=3, affect="EDGES", clamp_overlap=True)
    bmesh.ops.recalc_face_normals(bm_c, faces=bm_c.faces)
    mesh_c = bpy.data.meshes.new("Junqi_Seal_Collar")
    bm_c.to_mesh(mesh_c)
    bm_c.free()
    _set_smooth(mesh_c)
    mesh_c.materials.append(mats["brass"])
    _link_obj(bpy.data.objects.new("Junqi_Seal_Collar", mesh_c), parent=seal_body)

    # 3. Sculpted Cloud-Scroll Finial (祥云印钮) — arch + twin curling cloud volutes
    bm_f = bmesh.new()
    # Central arched cloud bridge built as a swept tube along an auspicious cloud curve
    curve_pts = []
    n_arc = 18
    for i in range(n_arc + 1):
        t = i / n_arc
        ang = math.pi * t
        px = -0.095 * math.cos(ang)
        pz = 0.375 + 0.115 * math.sin(ang) + 0.018 * math.sin(ang * 3.0)
        r_tube = 0.024 + 0.012 * math.sin(ang)
        curve_pts.append((Vector((px, 0.0, pz)), r_tube))

    n_seg = 12
    tube_rings: list[list[bmesh.types.BMVert]] = []
    for idx, (pt, rad) in enumerate(curve_pts):
        if idx == 0:
            tang = (curve_pts[1][0] - pt).normalized()
        elif idx == len(curve_pts) - 1:
            tang = (pt - curve_pts[idx - 1][0]).normalized()
        else:
            tang = (curve_pts[idx + 1][0] - curve_pts[idx - 1][0]).normalized()
        side = Vector((0.0, 1.0, 0.0))
        norm = tang.cross(side).normalized()
        ring = []
        for s in range(n_seg):
            a = 2.0 * math.pi * s / n_seg
            co = pt + side * (math.cos(a) * rad * 0.92) + norm * (math.sin(a) * rad * 1.12)
            ring.append(bm_f.verts.new(co))
        tube_rings.append(ring)

    for ri in range(len(tube_rings) - 1):
        for s in range(n_seg):
            sn = (s + 1) % n_seg
            bm_f.faces.new((tube_rings[ri][s], tube_rings[ri][sn], tube_rings[ri + 1][sn], tube_rings[ri + 1][s]))
    bm_f.faces.new(list(reversed(tube_rings[0])))
    bm_f.faces.new(tube_rings[-1])

    # Add twin carved cloud volute spheres at the shoulders + central pearl crest
    for cx, cy, cz, cr in (
        (-0.088, 0.0, 0.415, 0.032),
        (0.088, 0.0, 0.415, 0.032),
        (0.0, 0.0, 0.502, 0.030),
    ):
        mat_xform = Matrix.Translation((cx, cy, cz)) @ Matrix.Diagonal((cr * 1.15, cr * 0.85, cr, 1.0))
        bmesh.ops.create_icosphere(bm_f, subdivisions=2, radius=1.0, matrix=mat_xform)

    bmesh.ops.recalc_face_normals(bm_f, faces=bm_f.faces)
    uv_f = bm_f.loops.layers.uv.new("UVMap")
    for f in bm_f.faces:
        for loop in f.loops:
            co = loop.vert.co
            loop[uv_f].uv = (co.x * 3.0 + 0.5, co.z * 3.0)

    mesh_f = bpy.data.meshes.new("Junqi_Cloud_Finial")
    bm_f.to_mesh(mesh_f)
    bm_f.free()
    _set_smooth(mesh_f)
    mesh_f.materials.append(mats["soapstone"])
    _link_obj(bpy.data.objects.new("Junqi_Cloud_Finial", mesh_f), parent=seal_body)

    # 4. Companion recessed brass-trimmed jade Junqi Command Tile (军棋令) resting at seal's foot
    bm_t = bmesh.new()
    bmesh.ops.create_cube(bm_t, size=1.0)
    bmesh.ops.scale(bm_t, vec=(0.24, 0.145, 0.048), verts=bm_t.verts)
    bmesh.ops.bevel(bm_t, geom=list(bm_t.edges), offset=0.010, segments=2, affect="EDGES", clamp_overlap=True)
    bmesh.ops.recalc_face_normals(bm_t, faces=bm_t.faces)
    mesh_t = bpy.data.meshes.new("Junqi_Command_Tile")
    bm_t.to_mesh(mesh_t)
    bm_t.free()
    _set_smooth(mesh_t)
    mesh_t.materials.append(mats["jade_deep"])
    tile = bpy.data.objects.new("Junqi_Command_Tile", mesh_t)
    tile.location = (-0.20, -0.14, 0.025)
    tile.rotation_euler = Euler((math.radians(6.0), math.radians(4.0), math.radians(-22.0)), "XYZ")
    _link_obj(tile, parent=group)

    # Raised brass insignia bar on the Junqi tile
    bm_b = bmesh.new()
    bmesh.ops.create_cube(bm_b, size=1.0)
    bmesh.ops.scale(bm_b, vec=(0.17, 0.09, 0.012), verts=bm_b.verts)
    bmesh.ops.translate(bm_b, vec=(0.0, 0.0, 0.026), verts=bm_b.verts)
    bmesh.ops.bevel(bm_b, geom=list(bm_b.edges), offset=0.003, segments=2, affect="EDGES", clamp_overlap=True)
    bmesh.ops.recalc_face_normals(bm_b, faces=bm_b.faces)
    mesh_b = bpy.data.meshes.new("Junqi_Tile_Insignia")
    bm_b.to_mesh(mesh_b)
    bm_b.free()
    _set_smooth(mesh_b)
    mesh_b.materials.append(mats["brass"])
    _link_obj(bpy.data.objects.new("Junqi_Tile_Insignia", mesh_b), parent=tile)

    return group


def _build_chess_king(
    mats: dict[str, bpy.types.Material],
    parent: bpy.types.Object,
) -> bpy.types.Object:
    """Turned Staunton White King in warm ivory-porcelain with brushed brass collar & cross finial."""
    king_root = bpy.data.objects.new("Chess_White_King", None)
    _link_obj(king_root, parent=parent)

    # Classic Staunton King silhouette: stepped weighted base -> tapered stem -> flared crown -> dome
    king_prof = [
        (0.0, 0.0),
        (0.112, 0.0),
        (0.115, 0.014),
        (0.104, 0.032),
        (0.090, 0.044),
        (0.096, 0.056),
        (0.082, 0.072),
        (0.058, 0.115),
        (0.048, 0.185),
        (0.052, 0.228),
        (0.078, 0.242),
        (0.082, 0.252),
        (0.064, 0.264),
        (0.076, 0.305),
        (0.086, 0.335),
        (0.078, 0.352),
        (0.052, 0.366),
        (0.024, 0.374),
        (0.0, 0.376),
    ]
    _create_lathe_object("Chess_King_Body", king_prof, 28, mats["chess_ivory"], parent=king_root)

    # Brushed brass neck collar ring
    collar_prof = [
        (0.050, 0.236),
        (0.086, 0.244),
        (0.086, 0.254),
        (0.050, 0.260),
    ]
    _create_lathe_object("Chess_King_Collar", collar_prof, 28, mats["brass"], parent=king_root)

    # Brushed brass Staunton Cross finial (+) atop the crown dome
    bm = bmesh.new()
    # Vertical post of the cross
    m_v = Matrix.Translation((0.0, 0.0, 0.422)) @ Matrix.Diagonal((0.025, 0.022, 0.102, 1.0))
    bmesh.ops.create_cube(bm, size=1.0, matrix=m_v)
    # Horizontal crossbar
    m_h = Matrix.Translation((0.0, 0.0, 0.436)) @ Matrix.Diagonal((0.080, 0.022, 0.025, 1.0))
    bmesh.ops.create_cube(bm, size=1.0, matrix=m_h)
    bmesh.ops.bevel(bm, geom=list(bm.edges), offset=0.0035, segments=2, affect="EDGES", clamp_overlap=True)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh_cross = bpy.data.meshes.new("Chess_King_Cross")
    bm.to_mesh(mesh_cross)
    bm.free()
    _set_smooth(mesh_cross)
    mesh_cross.materials.append(mats["brass"])
    _link_obj(bpy.data.objects.new("Chess_King_Cross", mesh_cross), parent=king_root)

    return king_root


def _build_chess_knight(
    mats: dict[str, bpy.types.Material],
    parent: bpy.types.Object,
) -> bpy.types.Object:
    """Turned Staunton pedestal + sculpted obsidian-ebony Knight head with arched mane & twin ears."""
    knight_root = bpy.data.objects.new("Chess_Black_Knight", None)
    _link_obj(knight_root, parent=parent)

    # 1. Weighted Staunton pedestal base
    base_prof = [
        (0.0, 0.0),
        (0.104, 0.0),
        (0.107, 0.014),
        (0.096, 0.032),
        (0.082, 0.044),
        (0.088, 0.056),
        (0.074, 0.072),
        (0.064, 0.096),
        (0.0, 0.098),
    ]
    _create_lathe_object("Chess_Knight_Base", base_prof, 26, mats["ebony"], parent=knight_root)

    # Brushed brass collar ring separating pedestal from sculpted horse neck
    collar_prof = [
        (0.062, 0.088),
        (0.078, 0.094),
        (0.078, 0.104),
        (0.062, 0.109),
    ]
    _create_lathe_object("Chess_Knight_Collar", collar_prof, 26, mats["brass"], parent=knight_root)

    # 2. Sculpted Staunton horse-head profile in XZ, thickened symmetrically along Y with tapered cheeks
    # Facing -X (toward the King), counter-clockwise loop in XZ plane
    profile_xz = [
        (-0.056, 0.100),  # front chest base
        (-0.068, 0.145),  # puffed chest curve
        (-0.044, 0.194),  # deep throat recess (carved Staunton undercut)
        (-0.072, 0.214),  # sharp jawline / chin
        (-0.118, 0.208),  # lower muzzle tip
        (-0.132, 0.232),  # blunt nose front
        (-0.104, 0.262),  # nasal bridge
        (-0.062, 0.292),  # forehead / brow
        (-0.036, 0.330),  # crown / front of ears
        (-0.006, 0.344),  # ear crest peak
        (0.026, 0.322),   # upper mane crest
        (0.062, 0.284),   # upper arched mane
        (0.080, 0.232),   # mid mane swell
        (0.076, 0.172),   # lower mane curve
        (0.060, 0.126),   # back neck taper
        (0.054, 0.100),   # rear neck base
    ]

    # Taper half-thickness along Y: fuller at neck/cheeks, leaner at muzzle and mane ridge
    def half_width(x: float, z: float) -> float:
        t_muzzle = max(0.0, (-x - 0.055) / 0.07)
        t_mane = max(0.0, (x - 0.025) / 0.06)
        t_top = max(0.0, (z - 0.29) / 0.06)
        return max(0.014, 0.044 - 0.017 * t_muzzle - 0.016 * t_mane - 0.012 * t_top)

    bm = bmesh.new()
    n = len(profile_xz)
    # 3-layer loft across Y (left flank, center slightly puffed spine, right flank) for sculptural volume
    left_ring = [bm.verts.new(Vector((x, -half_width(x, z), z))) for x, z in profile_xz]
    right_ring = [bm.verts.new(Vector((x, half_width(x, z), z))) for x, z in profile_xz]

    # Side perimeter quads
    for i in range(n):
        j = (i + 1) % n
        bm.faces.new((left_ring[i], left_ring[j], right_ring[j], right_ring[i]))

    # Sculpted cheek caps using a raised central interior vertex on each flank for natural 3D curvature
    cx, cz = -0.008, 0.205
    v_left_hub = bm.verts.new(Vector((cx, -0.054, cz)))
    v_right_hub = bm.verts.new(Vector((cx, 0.054, cz)))
    for i in range(n):
        j = (i + 1) % n
        bm.faces.new((left_ring[j], left_ring[i], v_left_hub))
        bm.faces.new((right_ring[i], right_ring[j], v_right_hub))

    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    # Softly bevel the silhouette edges so specular light glides cleanly across the ebony carving
    silhouette_edges = [
        e for e in bm.edges
        if (e.verts[0] not in (v_left_hub, v_right_hub)) and (e.verts[1] not in (v_left_hub, v_right_hub))
    ]
    bmesh.ops.bevel(bm, geom=silhouette_edges, offset=0.007, segments=2, affect="EDGES", clamp_overlap=True)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)

    mesh_head = bpy.data.meshes.new("Chess_Knight_Head")
    bm.to_mesh(mesh_head)
    bm.free()
    _set_smooth(mesh_head)
    mesh_head.materials.append(mats["obsidian"])
    _link_obj(bpy.data.objects.new("Chess_Knight_Head", mesh_head), parent=knight_root)

    # 3. Twin sculpted pointed ears perched left & right of the crown
    bm_e = bmesh.new()
    for y_sign in (-1.0, 1.0):
        m_ear = (
            Matrix.Translation((-0.016, y_sign * 0.018, 0.342))
            @ Euler((y_sign * math.radians(12.0), math.radians(-16.0), 0.0), "XYZ").to_matrix().to_4x4()
            @ Matrix.Diagonal((0.018, 0.011, 0.036, 1.0))
        )
        bmesh.ops.create_cone(
            bm_e,
            cap_ends=True,
            cap_tris=False,
            segments=10,
            radius1=1.0,
            radius2=0.18,
            depth=1.0,
            matrix=m_ear,
        )
    bmesh.ops.recalc_face_normals(bm_e, faces=bm_e.faces)
    mesh_ears = bpy.data.meshes.new("Chess_Knight_Ears")
    bm_e.to_mesh(mesh_ears)
    bm_e.free()
    _set_smooth(mesh_ears)
    mesh_ears.materials.append(mats["obsidian"])
    _link_obj(bpy.data.objects.new("Chess_Knight_Ears", mesh_ears), parent=knight_root)

    return knight_root


def build_piece_chess(mats: dict[str, bpy.types.Material], root: bpy.types.Object) -> bpy.types.Object:
    """Piece_Chess: Miniature 2x2 ebony/ivory inlaid plinth with Ivory Staunton King & Ebony Knight."""
    group = bpy.data.objects.new("Piece_Chess", None)
    group.location = (0.28, -0.50, 0.17)
    _link_obj(group, parent=root)

    # 1. Rosewood-framed miniature 2x2 inlaid chessboard plinth
    plinth = bpy.data.objects.new("Chess_Mini_Plinth", None)
    plinth.rotation_euler = Euler((math.radians(4.0), math.radians(-2.0), math.radians(-10.0)), "XYZ")
    _link_obj(plinth, parent=group)

    bm_frame = bmesh.new()
    bmesh.ops.create_cube(bm_frame, size=1.0)
    bmesh.ops.scale(bm_frame, vec=(0.52, 0.42, 0.034), verts=bm_frame.verts)
    bmesh.ops.translate(bm_frame, vec=(0.0, 0.0, 0.017), verts=bm_frame.verts)
    bmesh.ops.bevel(bm_frame, geom=list(bm_frame.edges), offset=0.008, segments=2, affect="EDGES", clamp_overlap=True)
    bmesh.ops.recalc_face_normals(bm_frame, faces=bm_frame.faces)
    mesh_frame = bpy.data.meshes.new("Chess_Plinth_Frame")
    bm_frame.to_mesh(mesh_frame)
    bm_frame.free()
    _set_smooth(mesh_frame)
    mesh_frame.materials.append(mats["rosewood"])
    _link_obj(bpy.data.objects.new("Chess_Plinth_Frame", mesh_frame), parent=plinth)

    # 4 crisp inlaid ebony & warm-ivory checkerboard tiles
    tile_w, tile_d, tile_h = 0.224, 0.174, 0.010
    for ix, x_off in enumerate((-tile_w * 0.505, tile_w * 0.505)):
        for iy, y_off in enumerate((-tile_d * 0.505, tile_d * 0.505)):
            is_light = (ix + iy) % 2 == 0
            bm_sq = bmesh.new()
            bmesh.ops.create_cube(bm_sq, size=1.0)
            bmesh.ops.scale(bm_sq, vec=(tile_w, tile_d, tile_h), verts=bm_sq.verts)
            bmesh.ops.translate(bm_sq, vec=(x_off, y_off, 0.036), verts=bm_sq.verts)
            bmesh.ops.bevel(bm_sq, geom=list(bm_sq.edges), offset=0.002, segments=2, affect="EDGES", clamp_overlap=True)
            bmesh.ops.recalc_face_normals(bm_sq, faces=bm_sq.faces)
            sq_name = f"Chess_Plinth_Tile_{ix}_{iy}"
            mesh_sq = bpy.data.meshes.new(sq_name)
            bm_sq.to_mesh(mesh_sq)
            bm_sq.free()
            _set_smooth(mesh_sq)
            mesh_sq.materials.append(mats["chess_ivory"] if is_light else mats["ebony"])
            _link_obj(bpy.data.objects.new(sq_name, mesh_sq), parent=plinth)

    # 2. Hero White Ivory Staunton King standing cleanly on the left-front dark square
    king = _build_chess_king(mats, plinth)
    king.location = (-0.125, -0.055, 0.040)
    king.rotation_euler = Euler((math.radians(-3.0), math.radians(4.0), math.radians(16.0)), "XYZ")

    # 3. Companion Black Obsidian-Ebony Staunton Knight standing on the right-back light square, clear profile
    knight = _build_chess_knight(mats, plinth)
    knight.location = (0.140, 0.055, 0.040)
    knight.rotation_euler = Euler((math.radians(3.0), math.radians(-3.0), math.radians(-8.0)), "XYZ")

    return group


def build_scholar_pieces(mats: dict[str, bpy.types.Material]) -> bpy.types.Object:
    """Assemble the 5 individually addressable game piece clusters."""
    root = bpy.data.objects.new("Scholar_Pieces", None)
    _link_obj(root)
    build_piece_gomoku(mats, root)
    build_piece_xiangqi(mats, root)
    build_piece_chess(mats, root)
    build_piece_doudizhu(mats, root)
    build_piece_junqi(mats, root)
    return root


# ---------------------------------------------------------------------------
# Export & Triangle Counting Helpers
# ---------------------------------------------------------------------------

def _iter_hierarchy(root: bpy.types.Object) -> list[bpy.types.Object]:
    result = [root]
    for child in root.children:
        result.extend(_iter_hierarchy(child))
    return result


def count_triangles(objects: Iterable[bpy.types.Object]) -> int:
    tris = 0
    for obj in objects:
        if obj.type == "MESH" and obj.data is not None:
            obj.data.calc_loop_triangles()
            tris += len(obj.data.loop_triangles)
    return tris


def export_hierarchy_glb(root: bpy.types.Object, filepath: Path) -> int:
    filepath.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.object.select_all(action="DESELECT")
    objs = _iter_hierarchy(root)
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = root

    bpy.ops.export_scene.gltf(
        filepath=str(filepath),
        export_format="GLB",
        use_selection=True,
        export_yup=True,
        export_materials="EXPORT",
        export_image_format="JPEG",
        export_image_quality=88,
        export_unused_images=False,
        export_normals=True,
        export_texcoords=True,
    )
    return count_triangles(objs)


# ---------------------------------------------------------------------------
# Studio Lighting & Cycles Preview Render
# ---------------------------------------------------------------------------

def aim_at(obj: bpy.types.Object, target: Vector) -> None:
    direction = (target - obj.location).normalized()
    obj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()


def setup_studio_and_render(preview_path: Path) -> None:
    """Set up warm Xuan-paper studio lighting, seamless sweep, camera, and render Cycles preview."""
    scene = bpy.context.scene

    # 1. Warm Xuan-paper studio World environment
    world = bpy.data.worlds.new("Studio_Xuan_World")
    scene.world = world
    if world.node_tree is None:
        world.use_nodes = True
    wnodes = world.node_tree.nodes
    wlinks = world.node_tree.links
    wnodes.clear()
    w_out = wnodes.new("ShaderNodeOutputWorld")
    w_bg = wnodes.new("ShaderNodeBackground")
    w_bg.inputs["Color"].default_value = (0.945, 0.915, 0.855, 1.0)
    w_bg.inputs["Strength"].default_value = 0.65
    wlinks.new(w_bg.outputs["Background"], w_out.inputs["Surface"])

    # 2. Seamless warm parchment studio floor sweep
    bm = bmesh.new()
    bmesh.ops.create_grid(bm, x_segments=2, y_segments=16, size=14.0)
    for v in bm.verts:
        if v.co.y > 2.2:
            t = (v.co.y - 2.2) / 11.8
            v.co.z = (t ** 1.65) * 6.5
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh_bg = bpy.data.meshes.new("Studio_Backdrop")
    bm.to_mesh(mesh_bg)
    bm.free()
    _set_smooth(mesh_bg)
    mat_bg = make_pbr_material("Mat_Studio_Backdrop", base_color=(0.955, 0.925, 0.865, 1.0), roughness=0.92)
    mesh_bg.materials.append(mat_bg)
    backdrop = bpy.data.objects.new("Studio_Backdrop", mesh_bg)
    backdrop.location = (0.0, 0.0, -0.34)
    _link_obj(backdrop)

    # 3. Subject-aware three-point warm Xuan-paper lighting (wood/product profile)
    target = Vector((0.05, 0.04, 0.14))

    # Key light: warm soft Area light from front-right above
    key_data = bpy.data.lights.new("LGT-key", type="AREA")
    key_data.energy = 320.0
    key_data.size = 3.2
    key_data.color = (1.0, 0.94, 0.84)
    key = bpy.data.objects.new("LGT-key", key_data)
    key.location = (3.4, -3.2, 3.6)
    _link_obj(key)
    aim_at(key, target)

    # Fill light: soft cool-daylight Area light from front-left
    fill_data = bpy.data.lights.new("LGT-fill", type="AREA")
    fill_data.energy = 95.0
    fill_data.size = 4.5
    fill_data.color = (0.90, 0.94, 1.0)
    fill = bpy.data.objects.new("LGT-fill", fill_data)
    fill.location = (-3.8, -2.4, 2.4)
    _link_obj(fill)
    aim_at(fill, target)

    # Rim light: crisp warm-gold kicker from behind-left to highlight brass caps, obsidian & soapstone
    rim_data = bpy.data.lights.new("LGT-rim", type="AREA")
    rim_data.energy = 210.0
    rim_data.size = 2.2
    rim_data.color = (1.0, 0.91, 0.76)
    rim = bpy.data.objects.new("LGT-rim", rim_data)
    rim.location = (-1.6, 3.8, 2.3)
    _link_obj(rim)
    aim_at(rim, target)

    # 4. Hero studio camera framing all 4 brass endcaps & piece clusters with gallery breathing room
    cam_data = bpy.data.cameras.new("CAM-hero")
    cam_data.lens = 46.0
    cam_data.dof.use_dof = True
    cam_data.dof.focus_distance = 6.0
    cam_data.dof.aperture_fstop = 7.1
    cam = bpy.data.objects.new("CAM-hero", cam_data)
    cam.location = (0.14, -5.65, 2.98)
    _link_obj(cam)
    aim_at(cam, Vector((0.0, 0.02, 0.08)))
    scene.camera = cam

    # 5. Cycles CPU renderer with AgX color management + OpenImageDenoise (fast & reliable headless)
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 48
    scene.cycles.use_adaptive_sampling = True
    scene.cycles.adaptive_threshold = 0.03
    scene.cycles.use_denoising = True
    scene.cycles.denoiser = "OPENIMAGEDENOISE"
    scene.cycles.max_bounces = 6
    scene.cycles.diffuse_bounces = 3
    scene.cycles.glossy_bounces = 3

    scene.view_settings.view_transform = "AgX"
    try:
        scene.view_settings.look = "AgX - Medium High Contrast"
    except Exception:
        pass
    scene.view_settings.exposure = 0.15
    scene.view_settings.gamma = 1.0

    scene.render.resolution_x = 1280
    scene.render.resolution_y = 720
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGB"
    preview_path.parent.mkdir(parents=True, exist_ok=True)
    scene.render.filepath = str(preview_path)

    bpy.ops.render.render(write_still=True)
    print(f"[blender] Rendered studio preview -> {preview_path} (device={scene.cycles.device})")


# ---------------------------------------------------------------------------
# Main Pipeline
# ---------------------------------------------------------------------------

def main() -> None:
    bpy.ops.wm.read_factory_settings(use_empty=True)

    # Generate bespoke procedural textures
    tex_xuan = make_xuan_scroll_texture()
    tex_brocade = make_brocade_texture()
    tex_rosewood = make_rosewood_texture()
    tex_soapstone = make_soapstone_texture()
    tex_xq_red = make_xiangqi_face_texture(is_red=True)
    tex_xq_blk = make_xiangqi_face_texture(is_red=False)
    tex_cards = make_card_atlas_texture()

    # Build PBR materials aligned with "水墨宣纸" design tokens
    mats = {
        "xuan_paper": make_pbr_material("Mat_Xuan_Paper", base_color=(1, 1, 1, 1), roughness=0.84, image=tex_xuan),
        "brocade": make_pbr_material("Mat_Brocade_Silk", base_color=(1, 1, 1, 1), roughness=0.68, coat_weight=0.08, image=tex_brocade),
        "rosewood": make_pbr_material("Mat_Rosewood", base_color=(1, 1, 1, 1), roughness=0.34, coat_weight=0.32, coat_roughness=0.14, image=tex_rosewood),
        "walnut_matte": make_pbr_material("Mat_Walnut_Saucer", base_color=(0.14, 0.085, 0.055, 1.0), roughness=0.58, coat_weight=0.0),
        "ebony": make_pbr_material("Mat_Ebony_Ink", base_color=(0.045, 0.040, 0.036, 1.0), roughness=0.28, coat_weight=0.35, coat_roughness=0.12),
        "brass": make_pbr_material("Mat_Brushed_Brass", base_color=(0.78, 0.61, 0.30, 1.0), metallic=0.88, roughness=0.27),
        "obsidian": make_pbr_material("Mat_Obsidian_Go", base_color=(0.022, 0.024, 0.028, 1.0), roughness=0.15, coat_weight=0.72, coat_roughness=0.07),
        "celadon_jade": make_pbr_material("Mat_Celadon_Jade", base_color=(0.76, 0.83, 0.78, 1.0), roughness=0.22, coat_weight=0.55, coat_roughness=0.10),
        "jade_deep": make_pbr_material("Mat_Pine_Jade", base_color=(0.14, 0.33, 0.26, 1.0), roughness=0.26, coat_weight=0.45, coat_roughness=0.12),
        "soapstone": make_pbr_material("Mat_Vermilion_Soapstone", base_color=(1, 1, 1, 1), roughness=0.30, coat_weight=0.34, coat_roughness=0.16, image=tex_soapstone),
        "inkstone": make_pbr_material("Mat_Duanxi_Inkstone", base_color=(0.065, 0.070, 0.078, 1.0), roughness=0.46, coat_weight=0.12, coat_roughness=0.25),
        "ink_pool": make_pbr_material("Mat_Liquid_Ink", base_color=(0.012, 0.013, 0.015, 1.0), roughness=0.04, coat_weight=0.95, coat_roughness=0.02),
        "xiangqi_red": make_pbr_material("Mat_Xiangqi_RedFace", base_color=(1, 1, 1, 1), roughness=0.36, coat_weight=0.28, coat_roughness=0.14, image=tex_xq_red),
        "xiangqi_black": make_pbr_material("Mat_Xiangqi_BlackFace", base_color=(1, 1, 1, 1), roughness=0.32, coat_weight=0.32, coat_roughness=0.12, image=tex_xq_blk),
        "chess_ivory": make_pbr_material("Mat_Chess_Ivory", base_color=(0.94, 0.90, 0.80, 1.0), roughness=0.24, coat_weight=0.45, coat_roughness=0.10),
        "cards": make_pbr_material("Mat_Playing_Cards", base_color=(1, 1, 1, 1), roughness=0.42, coat_weight=0.16, coat_roughness=0.18, image=tex_cards),
    }

    scroll_root = build_ink_scroll_board(mats)
    pieces_root = build_scholar_pieces(mats)

    scroll_path = MODELS_DIR / "ink_scroll_board.glb"
    pieces_path = MODELS_DIR / "scholar_pieces.glb"

    scroll_tris = export_hierarchy_glb(scroll_root, scroll_path)
    pieces_tris = export_hierarchy_glb(pieces_root, pieces_path)

    scroll_kb = scroll_path.stat().st_size / 1024.0
    pieces_kb = pieces_path.stat().st_size / 1024.0
    total_tris = scroll_tris + pieces_tris
    total_kb = scroll_kb + pieces_kb

    print(
        f"[blender] Exported ink_scroll_board.glb: {scroll_tris} tris, {scroll_kb:.1f} KB\n"
        f"[blender] Exported scholar_pieces.glb:   {pieces_tris} tris, {pieces_kb:.1f} KB\n"
        f"[blender] Total: {total_tris} tris, {total_kb:.1f} KB"
    )

    if "--skip-preview" not in sys.argv:
        setup_studio_and_render(DEFAULT_PREVIEW_PATH)


if __name__ == "__main__":
    main()
