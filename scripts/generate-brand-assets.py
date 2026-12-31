#!/usr/bin/env python3
"""Deterministic brand, Android launcher, and web favicon rasterizer for Anyset.

Generates all PNG and ICO assets from the exact Barbell "A" Field Instrument
vector geometry in `assets/brand/anyset-app-icon.svg` and `assets/web/favicon.svg`.

Usage:
    python3 scripts/generate-brand-assets.py
"""

from __future__ import annotations

import io
import struct
from pathlib import Path
from PIL import Image, ImageDraw

REPO_ROOT = Path(__file__).resolve().parent.parent

# Locked Field Instrument palette (DESIGN.md §3)
BG_CANVAS = (0x12, 0x15, 0x14, 255)      # #121514
BG_SLAB = (0x1B, 0x20, 0x1E, 255)        # #1B201E
BORDER_HAIRLINE = (0x2F, 0x37, 0x33, 255)  # #2F3733
TEXT_PRIMARY = (0xF0, 0xED, 0xE6, 255)   # #F0EDE6 (Warm Bone)
SAFETY_ORANGE = (0xFF, 0x5A, 0x1F, 255)  # #FF5A1F
ORANGE_LIP = (0x8F, 0x2C, 0x08, 255)     # #8F2C08
ORANGE_RIM = (0xFF, 0x8A, 0x5C, 90)      # #FF8A5C @ 35% alpha (subtle matte bevel)
TRANSPARENT = (0, 0, 0, 0)


def _scale_pt(x: float, y: float, ox: float, oy: float, s: float) -> tuple[float, float]:
    return ((x - ox) * s, (y - oy) * s)


def _scale_box(
    x: float, y: float, w: float, h: float, ox: float, oy: float, s: float
) -> tuple[float, float, float, float]:
    return ((x - ox) * s, (y - oy) * s, (x + w - ox) * s, (y + h - oy) * s)


def _draw_capsule_line(
    draw: ImageDraw.ImageDraw,
    x1: float,
    y1: float,
    x2: float,
    y2: float,
    width: float,
    color: tuple[int, int, int, int],
) -> None:
    r = width / 2.0
    draw.rounded_rectangle(
        (min(x1, x2) - r, min(y1, y2) - r, max(x1, x2) + r, max(y1, y2) + r),
        radius=r,
        fill=color,
    )


def render_app_icon(
    size: int,
    crop: tuple[float, float, float, float] = (12.0, 12.0, 84.0, 84.0),
    mask: str | None = None,
) -> Image.Image:
    """Render the master 108x108 Barbell A icon with supersampling."""
    ss = 4 if size >= 512 else 8
    w_hi = size * ss
    ox, oy, cw, _ch = crop
    s = w_hi / cw

    img = Image.new("RGBA", (w_hi, w_hi), BG_CANVAS)
    draw = ImageDraw.Draw(img, "RGBA")

    # Elevated matte slab (#1B201E) + hairline border (#2F3733)
    draw.rounded_rectangle(
        _scale_box(16.0, 16.0, 76.0, 76.0, ox, oy, s),
        radius=14.0 * s,
        fill=BG_SLAB,
        outline=BORDER_HAIRLINE,
        width=max(1, round(1.1 * s)),
    )

    # Corner precision ticks
    for tx1, ty, tx2 in (
        (25.0, 22.5, 31.0),
        (77.0, 22.5, 83.0),
        (25.0, 85.5, 31.0),
        (77.0, 85.5, 83.0),
    ):
        p1 = _scale_pt(tx1, ty, ox, oy, s)
        p2 = _scale_pt(tx2, ty, ox, oy, s)
        _draw_capsule_line(draw, p1[0], p1[1], p2[0], p2[1], 1.2 * s, BORDER_HAIRLINE)

    # Upper A chevron (Warm Bone)
    chevron = [
        _scale_pt(x, y, ox, oy, s)
        for x, y in (
            (47.0, 26.0),
            (61.0, 26.0),
            (67.92, 54.2),
            (57.72, 54.2),
            (54.0, 39.05),
            (50.28, 54.2),
            (40.08, 54.2),
        )
    ]
    draw.polygon(chevron, fill=TEXT_PRIMARY)

    # Lower stance feet
    left_foot = [
        _scale_pt(x, y, ox, oy, s)
        for x, y in ((37.24, 65.8), (47.44, 65.8), (44.2, 79.0), (34.0, 79.0))
    ]
    right_foot = [
        _scale_pt(x, y, ox, oy, s)
        for x, y in ((60.56, 65.8), (70.76, 65.8), (74.0, 79.0), (63.8, 79.0))
    ]
    draw.polygon(left_foot, fill=TEXT_PRIMARY)
    draw.polygon(right_foot, fill=TEXT_PRIMARY)

    # Loaded Olympic barbell crossbar (tactile bottom lip + Safety Orange body)
    barbell_parts = [
        # Shaft
        (35.3, 58.4, 37.4, 5.4, 1.4, ORANGE_LIP),
        (35.3, 57.0, 37.4, 5.4, 1.4, SAFETY_ORANGE),
        # Left plates
        (29.0, 52.7, 5.3, 17.2, 1.5, ORANGE_LIP),
        (29.0, 51.1, 5.3, 17.2, 1.5, SAFETY_ORANGE),
        (23.8, 55.2, 3.6, 12.2, 1.2, ORANGE_LIP),
        (23.8, 53.6, 3.6, 12.2, 1.2, SAFETY_ORANGE),
        # Right plates
        (73.7, 52.7, 5.3, 17.2, 1.5, ORANGE_LIP),
        (73.7, 51.1, 5.3, 17.2, 1.5, SAFETY_ORANGE),
        (80.6, 55.2, 3.6, 12.2, 1.2, ORANGE_LIP),
        (80.6, 53.6, 3.6, 12.2, 1.2, SAFETY_ORANGE),
    ]
    for bx, by, bw, bh, br, col in barbell_parts:
        draw.rounded_rectangle(
            _scale_box(bx, by, bw, bh, ox, oy, s),
            radius=br * s,
            fill=col,
        )

    # Subtle matte top shaft bevel
    r1 = _scale_pt(36.7, 57.55, ox, oy, s)
    r2 = _scale_pt(71.3, 57.55, ox, oy, s)
    _draw_capsule_line(draw, r1[0], r1[1], r2[0], r2[1], 0.45 * s, ORANGE_RIM)

    if mask == "circle":
        m = Image.new("L", (w_hi, w_hi), 0)
        md = ImageDraw.Draw(m)
        pad = w_hi * 0.02
        md.ellipse((pad, pad, w_hi - pad, w_hi - pad), fill=255)
        out = Image.new("RGBA", (w_hi, w_hi), TRANSPARENT)
        out.paste(img, (0, 0), m)
        img = out
    elif mask == "rounded":
        m = Image.new("L", (w_hi, w_hi), 0)
        md = ImageDraw.Draw(m)
        pad = w_hi * 0.04
        md.rounded_rectangle((pad, pad, w_hi - pad, w_hi - pad), radius=w_hi * 0.21, fill=255)
        out = Image.new("RGBA", (w_hi, w_hi), TRANSPARENT)
        out.paste(img, (0, 0), m)
        img = out

    return img.resize((size, size), Image.Resampling.LANCZOS)


def render_favicon(size: int) -> Image.Image:
    """Render the optical 32x32 Barbell A favicon with 16x supersampling."""
    ss = 16
    w_hi = size * ss
    s = w_hi / 32.0

    img = Image.new("RGBA", (w_hi, w_hi), TRANSPARENT)
    draw = ImageDraw.Draw(img, "RGBA")

    # Rounded dark tile + hairline rim
    draw.rounded_rectangle(
        (0, 0, w_hi, w_hi),
        radius=7.0 * s,
        fill=BG_CANVAS,
    )
    draw.rounded_rectangle(
        (0.75 * s, 0.75 * s, 31.25 * s, 31.25 * s),
        radius=6.25 * s,
        outline=BORDER_HAIRLINE,
        width=max(1, round(1.5 * s)),
    )

    # Upper A chevron
    draw.polygon(
        [
            (13.0 * s, 4.8 * s),
            (19.0 * s, 4.8 * s),
            (21.8 * s, 16.2 * s),
            (17.5 * s, 16.2 * s),
            (16.0 * s, 10.1 * s),
            (14.5 * s, 16.2 * s),
            (10.2 * s, 16.2 * s),
        ],
        fill=TEXT_PRIMARY,
    )

    # Lower stance feet
    draw.polygon(
        [(8.8 * s, 22.8 * s), (13.1 * s, 22.8 * s), (11.8 * s, 27.2 * s), (7.5 * s, 27.2 * s)],
        fill=TEXT_PRIMARY,
    )
    draw.polygon(
        [(18.9 * s, 22.8 * s), (23.2 * s, 22.8 * s), (24.5 * s, 27.2 * s), (20.2 * s, 27.2 * s)],
        fill=TEXT_PRIMARY,
    )

    # Loaded Safety Orange barbell
    for bx, by, bw, bh, br in (
        (8.6, 17.8, 14.8, 3.4, 0.8),
        (5.3, 14.5, 2.8, 10.0, 0.8),
        (2.6, 16.3, 1.9, 6.4, 0.6),
        (23.9, 14.5, 2.8, 10.0, 0.8),
        (27.5, 16.3, 1.9, 6.4, 0.6),
    ):
        draw.rounded_rectangle(
            (bx * s, by * s, (bx + bw) * s, (by + bh) * s),
            radius=br * s,
            fill=SAFETY_ORANGE,
        )

    return img.resize((size, size), Image.Resampling.LANCZOS)


def write_multi_ico(path: Path, frames: list[Image.Image]) -> None:
    """Write a multi-resolution ICO file embedding crisp RGBA PNG payloads."""
    png_blobs: list[bytes] = []
    for frame in frames:
        buf = io.BytesIO()
        frame.save(buf, format="PNG", optimize=True)
        png_blobs.append(buf.getvalue())

    header = struct.pack("<HHH", 0, 1, len(frames))
    offset = 6 + 16 * len(frames)
    entries = []
    for frame, blob in zip(frames, png_blobs):
        w = 0 if frame.width >= 256 else frame.width
        h = 0 if frame.height >= 256 else frame.height
        entries.append(
            struct.pack("<BBBBHHII", w, h, 0, 0, 1, 32, len(blob), offset)
        )
        offset += len(blob)

    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(header + b"".join(entries) + b"".join(png_blobs))


def save_png(img: Image.Image, path: Path) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    img.save(path, format="PNG", optimize=True)


def main() -> None:
    brand_dir = REPO_ROOT / "assets" / "brand"
    web_dir = REPO_ROOT / "assets" / "web"
    android_res = REPO_ROOT / "crates" / "app" / "android" / "res"

    # 1. Master brand & store icons (full-bleed square + maskable)
    save_png(render_app_icon(1024, crop=(12, 12, 84, 84)), brand_dir / "anyset-app-icon-1024.png")
    save_png(render_app_icon(512, crop=(12, 12, 84, 84)), brand_dir / "anyset-app-icon-512.png")
    save_png(render_app_icon(512, crop=(0, 0, 108, 108)), brand_dir / "anyset-maskable-512.png")

    # 2. Website favicons & PWA icons
    fav16 = render_favicon(16)
    fav32 = render_favicon(32)
    fav48 = render_favicon(48)
    save_png(fav16, web_dir / "favicon-16x16.png")
    save_png(fav32, web_dir / "favicon-32x32.png")
    write_multi_ico(web_dir / "favicon.ico", [fav16, fav32, fav48])

    # Apple touch icon must be full-bleed opaque square (iOS applies its own mask)
    save_png(render_app_icon(180, crop=(12, 12, 84, 84)), web_dir / "apple-touch-icon.png")
    save_png(render_app_icon(192, crop=(12, 12, 84, 84)), web_dir / "icon-192.png")
    save_png(render_app_icon(512, crop=(12, 12, 84, 84)), web_dir / "icon-512.png")
    save_png(render_app_icon(512, crop=(0, 0, 108, 108)), web_dir / "icon-512-maskable.png")

    # 3. Android legacy mipmap fallbacks (adaptive XMLs handle API 26+ automatically)
    android_densities = {
        "mdpi": 48,
        "hdpi": 72,
        "xhdpi": 96,
        "xxhdpi": 144,
        "xxxhdpi": 192,
    }
    for density, px in android_densities.items():
        mipmap_dir = android_res / f"mipmap-{density}"
        save_png(
            render_app_icon(px, crop=(15, 15, 78, 78), mask="rounded"),
            mipmap_dir / "ic_launcher.png",
        )
        save_png(
            render_app_icon(px, crop=(15, 15, 78, 78), mask="circle"),
            mipmap_dir / "ic_launcher_round.png",
        )

    print("Generated all Anyset brand, web favicon, and Android mipmap assets.")


if __name__ == "__main__":
    main()
