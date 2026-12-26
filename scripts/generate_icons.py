#!/usr/bin/env python3
"""Generate Arcus app icons matching the D-Pad Nexus logo in src/components/ArcusLogo.tsx.

Renders at 4x supersampling (2048x2048) on a 100% transparent RGBA canvas with
exact 4-way rotated faceted polygons and quadratic Bezier 4-point star geometry,
then downsamples with Lanczos filtering to:
  - icon.png (512x512)
  - 128x128@2x.png (256x256)
  - 128x128.png (128x128)
  - 32x32.png (32x32)
  - icon.ico (16, 24, 32, 48, 64, 128, 256)
"""

from __future__ import annotations

import math
import pathlib
from PIL import Image, ImageDraw, ImageFilter

# Exact palette matching src/components/ArcusLogo.tsx
AQUA_BRIGHT = (0x5C, 0xFF, 0xF8, 255)   # #5CFFF8
CYAN_MID = (0x26, 0xF0, 0xEA, 255)      # #26F0EA
CYAN_BASE = (0x06, 0xC8, 0xC8, 255)     # #06C8C8
TEAL_MID = (0x0D, 0x9A, 0xA8, 255)      # #0D9AA8
TEAL_DEEP = (0x0B, 0x7E, 0x8C, 255)     # #0B7E8C

# Exact viewBox="0 0 64 64" coordinates from src/components/ArcusLogo.tsx (top arm, 0 deg)
CX, CY = 32.0, 32.0

CHEVRON_OUTER = [
    (19.2, 3.0), (32.0, 14.0), (44.8, 3.0), (44.8, 8.6),
    (39.3, 13.7), (39.3, 16.8), (32.0, 23.2),
    (24.7, 16.8), (24.7, 13.7), (19.2, 8.6),
]

CHEVRON_LEFT_FACE = [
    (20.4, 5.4), (32.0, 15.3), (32.0, 21.0),
    (26.0, 15.9), (26.0, 12.9), (20.4, 7.9),
]

CHEVRON_RIGHT_FACE = [
    (43.6, 5.4), (32.0, 15.3), (32.0, 21.0),
    (38.0, 15.9), (38.0, 12.9), (43.6, 7.9),
]

CHEVRON_HIGHLIGHT_BEVEL = [
    (19.2, 3.0), (32.0, 14.0), (44.8, 3.0),
    (44.8, 4.5), (32.0, 15.5), (19.2, 4.5),
]
CHEVRON_INNER_BEVEL = [
    (24.7, 16.8), (26.0, 15.9), (32.0, 21.0),
    (38.0, 15.9), (39.3, 16.8), (32.0, 23.2),
]
CHEVRON_CREASE = [
    (31.7, 14.8), (32.3, 14.8), (32.3, 21.0), (31.7, 21.0),
]

WING_LEFT_OUTER = [
    (20.7, 11.7), (23.4, 14.3), (23.4, 17.2),
    (29.0, 22.7), (29.0, 26.2), (20.7, 18.0),
]
WING_LEFT_INNER = [
    (21.4, 13.1), (22.8, 14.5), (22.8, 17.4),
    (28.4, 22.9), (28.4, 24.8), (21.4, 17.8),
]
WING_LEFT_HIGHLIGHT = [
    (20.7, 11.7), (23.4, 14.3), (23.4, 17.2), (29.0, 22.7),
    (29.0, 23.7), (22.6, 17.5), (22.6, 14.6), (20.7, 12.8),
]

WING_RIGHT_OUTER = [
    (43.3, 11.7), (40.6, 14.3), (40.6, 17.2),
    (35.0, 22.7), (35.0, 26.2), (43.3, 18.0),
]
WING_RIGHT_INNER = [
    (42.6, 13.1), (41.2, 14.5), (41.2, 17.4),
    (35.6, 22.9), (35.6, 24.8), (42.6, 17.8),
]
WING_RIGHT_HIGHLIGHT = [
    (43.3, 11.7), (40.6, 14.3), (40.6, 17.2), (35.0, 22.7),
    (35.0, 23.7), (41.4, 17.5), (41.4, 14.6), (43.3, 12.8),
]

# Central 4-point star quadratic Bezier segments
STAR_CURVES = [
    ((32.0, 26.8), (33.3, 30.7), (37.2, 32.0)),
    ((37.2, 32.0), (33.3, 33.3), (32.0, 37.2)),
    ((32.0, 37.2), (30.7, 33.3), (26.8, 32.0)),
    ((26.8, 32.0), (30.7, 30.7), (32.0, 26.8)),
]


def rotate_pt(pt: tuple[float, float], angle_deg: float) -> tuple[float, float]:
    rad = math.radians(angle_deg)
    cos_a = math.cos(rad)
    sin_a = math.sin(rad)
    dx = pt[0] - CX
    dy = pt[1] - CY
    return (CX + dx * cos_a - dy * sin_a, CY + dx * sin_a + dy * cos_a)


def sample_quad_bezier(
    p0: tuple[float, float],
    p1: tuple[float, float],
    p2: tuple[float, float],
    steps: int = 80,
) -> list[tuple[float, float]]:
    pts: list[tuple[float, float]] = []
    for i in range(steps + 1):
        t = i / steps
        u = 1.0 - t
        x = (u**2) * p0[0] + 2 * u * t * p1[0] + (t**2) * p2[0]
        y = (u**2) * p0[1] + 2 * u * t * p1[1] + (t**2) * p2[1]
        pts.append((x, y))
    return pts


def render_master_icon(size: int = 512, supersample: int = 4) -> Image.Image:
    s = size * supersample
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)

    # Exact 64x64 viewBox mapped onto the full transparent canvas
    scale = s / 64.0

    def to_px(pt: tuple[float, float], angle_deg: float = 0.0) -> tuple[float, float]:
        rx, ry = rotate_pt(pt, angle_deg) if angle_deg else pt
        return (rx * scale, ry * scale)

    # 1. Draw the 4 identical symmetrical arms (0, 90, 180, 270 deg)
    for angle in (0, 90, 180, 270):
        # Main faceted chevron
        draw.polygon([to_px(p, angle) for p in CHEVRON_OUTER], fill=TEAL_MID)
        draw.polygon([to_px(p, angle) for p in CHEVRON_LEFT_FACE], fill=CYAN_MID)
        draw.polygon([to_px(p, angle) for p in CHEVRON_RIGHT_FACE], fill=CYAN_BASE)
        draw.polygon([to_px(p, angle) for p in CHEVRON_HIGHLIGHT_BEVEL], fill=AQUA_BRIGHT)
        draw.polygon([to_px(p, angle) for p in CHEVRON_INNER_BEVEL], fill=TEAL_DEEP)
        draw.polygon([to_px(p, angle) for p in CHEVRON_CREASE], fill=(0x5C, 0xFF, 0xF8, 140))

        # Left flanking tech-wing bar
        draw.polygon([to_px(p, angle) for p in WING_LEFT_OUTER], fill=TEAL_DEEP)
        draw.polygon([to_px(p, angle) for p in WING_LEFT_INNER], fill=CYAN_BASE)
        draw.polygon([to_px(p, angle) for p in WING_LEFT_HIGHLIGHT], fill=CYAN_MID)

        # Right flanking tech-wing bar
        draw.polygon([to_px(p, angle) for p in WING_RIGHT_OUTER], fill=TEAL_DEEP)
        draw.polygon([to_px(p, angle) for p in WING_RIGHT_INNER], fill=CYAN_BASE)
        draw.polygon([to_px(p, angle) for p in WING_RIGHT_HIGHLIGHT], fill=CYAN_MID)

    # 2. Pure-aqua radial glow behind central 4-point star (blur alpha only to avoid dark fringe)
    glow_mask = Image.new("L", (s, s), 0)
    glow_draw = ImageDraw.Draw(glow_mask)
    r_glow = 4.6 * scale
    cx_px, cy_px = CX * scale, CY * scale
    glow_draw.ellipse(
        (cx_px - r_glow, cy_px - r_glow, cx_px + r_glow, cy_px + r_glow),
        fill=125,
    )
    glow_mask = glow_mask.filter(ImageFilter.GaussianBlur(radius=2.2 * scale))
    glow_layer = Image.new("RGBA", (s, s), (0x26, 0xF0, 0xEA, 0))
    glow_layer.putalpha(glow_mask)
    img = Image.alpha_composite(img, glow_layer)
    draw = ImageDraw.Draw(img)

    # 3. Central 4-point turquoise star with bright aqua core
    star_pts: list[tuple[float, float]] = []
    for p0, p1, p2 in STAR_CURVES:
        star_pts.extend(to_px(pt) for pt in sample_quad_bezier(p0, p1, p2, steps=80))
    draw.polygon(star_pts, fill=CYAN_MID)

    inner_star_pts: list[tuple[float, float]] = []
    for p0, p1, p2 in STAR_CURVES:
        for pt in sample_quad_bezier(p0, p1, p2, steps=40):
            ix = CX + (pt[0] - CX) * 0.62
            iy = CY + (pt[1] - CY) * 0.62
            inner_star_pts.append((ix * scale, iy * scale))
    draw.polygon(inner_star_pts, fill=AQUA_BRIGHT)

    return img.resize((size, size), resample=Image.Resampling.LANCZOS)


def main() -> None:
    repo_root = pathlib.Path(__file__).resolve().parent.parent
    out_dir = repo_root / "src-tauri" / "icons"
    out_dir.mkdir(parents=True, exist_ok=True)

    master = render_master_icon(size=512, supersample=4)
    master.save(out_dir / "icon.png", format="PNG")
    master.resize((256, 256), Image.Resampling.LANCZOS).save(out_dir / "128x128@2x.png", format="PNG")
    master.resize((128, 128), Image.Resampling.LANCZOS).save(out_dir / "128x128.png", format="PNG")
    master.resize((32, 32), Image.Resampling.LANCZOS).save(out_dir / "32x32.png", format="PNG")

    ico_sizes = [(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
    master.save(out_dir / "icon.ico", format="ICO", sizes=ico_sizes)

    # Verify transparency at all 4 corners
    corners = [
        master.getpixel((0, 0)),
        master.getpixel((511, 0)),
        master.getpixel((0, 511)),
        master.getpixel((511, 511)),
    ]
    print(f"Generated icons in {out_dir}")
    print(f"Corner pixels (RGBA): {corners}")


if __name__ == "__main__":
    main()
