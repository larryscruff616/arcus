#!/usr/bin/env python3
"""Generate Arcus app icons matching the exact "A" logo in src/components/ArcusLogo.tsx.

Renders at 4x supersampling (2048x2048) with exact cubic Bezier curve sampling and
round-capped strokes, then downsamples with Lanczos filtering to:
  - icon.png (512x512)
  - 128x128@2x.png (256x256)
  - 128x128.png (128x128)
  - 32x32.png (32x32)
  - icon.ico (16, 24, 32, 48, 64, 128, 256)
"""

from __future__ import annotations

import pathlib
from PIL import Image, ImageDraw

# Exact colors and geometry from src/components/ArcusLogo.tsx (viewBox="0 0 36 36")
BG_COLOR = (0x0E, 0x10, 0x15, 255)       # #0E1015
BORDER_COLOR = (0x1A, 0x22, 0x33, 255)   # #1A2233
LOGO_MAIN = (0x06, 0xC8, 0xC8, 255)      # #06C8C8
LOGO_CUTOUT = (0x0E, 0x10, 0x15, 255)    # #0E1015
LOGO_ARC = (0x2D, 0xD4, 0xBF, 255)       # #2DD4BF

# M18 4L5.5 29.5H10.8L18 14.2L25.2 29.5H30.5L18 4Z
CHEVRON_POLY = [
    (18.0, 4.0),
    (5.5, 29.5),
    (10.8, 29.5),
    (18.0, 14.2),
    (25.2, 29.5),
    (30.5, 29.5),
]

# M8.5 24.5C13.8 19.6 22.2 19.6 27.5 24.5 (strokeWidth="2.4", strokeLinecap="round")
CUTOUT_BEZIER = ((8.5, 24.5), (13.8, 19.6), (22.2, 19.6), (27.5, 24.5))
CUTOUT_STROKE = 2.4

# M7.5 24.5C13.2 19.2 22.8 19.2 28.5 24.5 (strokeWidth="1.6", strokeLinecap="round")
ARC_BEZIER = ((7.5, 24.5), (13.2, 19.2), (22.8, 19.2), (28.5, 24.5))
ARC_STROKE = 1.6


def sample_cubic_bezier(
    p0: tuple[float, float],
    p1: tuple[float, float],
    p2: tuple[float, float],
    p3: tuple[float, float],
    steps: int = 400,
) -> list[tuple[float, float]]:
    pts: list[tuple[float, float]] = []
    for i in range(steps + 1):
        t = i / steps
        u = 1.0 - t
        x = (u**3) * p0[0] + 3 * (u**2) * t * p1[0] + 3 * u * (t**2) * p2[0] + (t**3) * p3[0]
        y = (u**3) * p0[1] + 3 * (u**2) * t * p1[1] + 3 * u * (t**2) * p2[1] + (t**3) * p3[1]
        pts.append((x, y))
    return pts


def draw_round_stroke(
    draw: ImageDraw.ImageDraw,
    pts: list[tuple[float, float]],
    width: float,
    color: tuple[int, int, int, int],
) -> None:
    """Render an exact round-capped, round-joined stroke via dense disk stamping."""
    r = width / 2.0
    for x, y in pts:
        draw.ellipse((x - r, y - r, x + r, y + r), fill=color)


def render_master_icon(size: int = 512, supersample: int = 4) -> Image.Image:
    s = size * supersample
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)

    # Dark obsidian rounded-square background with subtle #1A2233 border
    pad = max(1, round(size * 0.01)) * supersample
    radius = round(s * 0.22)
    border_w = max(supersample, round(1.5 * supersample))
    draw.rounded_rectangle(
        (pad, pad, s - 1 - pad, s - 1 - pad),
        radius=radius,
        fill=BG_COLOR,
        outline=BORDER_COLOR,
        width=border_w,
    )

    # Map the 36x36 viewBox centered optically inside the rounded square with crisp padding
    vb_scale = (s * 0.78) / 36.0
    center_x = s / 2.0
    center_y = s / 2.0
    vb_cx = 18.0
    vb_cy = 16.95  # optical vertical center of the A chevron (y: 4..29.5)

    def to_px(pt: tuple[float, float]) -> tuple[float, float]:
        return (
            center_x + (pt[0] - vb_cx) * vb_scale,
            center_y + (pt[1] - vb_cy) * vb_scale,
        )

    # 1. Main turquoise "A" chevron
    draw.polygon([to_px(p) for p in CHEVRON_POLY], fill=LOGO_MAIN)

    # 2. Dark obsidian arc cutout
    cutout_pts = [to_px(p) for p in sample_cubic_bezier(*CUTOUT_BEZIER, steps=500)]
    draw_round_stroke(draw, cutout_pts, CUTOUT_STROKE * vb_scale, LOGO_CUTOUT)

    # 3. Bright turquoise inner arc
    arc_pts = [to_px(p) for p in sample_cubic_bezier(*ARC_BEZIER, steps=500)]
    draw_round_stroke(draw, arc_pts, ARC_STROKE * vb_scale, LOGO_ARC)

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

    print(f"Generated icons in {out_dir}")


if __name__ == "__main__":
    main()
