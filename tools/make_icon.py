#!/usr/bin/env python3
"""Generate the app icon (PNG + ICO) using only the Python standard library.

The icon is intentionally literal: a photo frame with landscape, a scan line,
and an orange "OCR" badge, so it reads as "an image viewer with OCR" at a glance.

Usage:  python tools/make_icon.py
Output: assets/icon.png, assets/app.ico
"""

import os
import struct
import zlib

SIZE = 256
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ASSETS = os.path.join(ROOT, "assets")

# 5x7 bitmap font for the letters we need.
FONT = {
    "O": ["01110", "10001", "10001", "10001", "10001", "10001", "01110"],
    "C": ["01110", "10001", "10000", "10000", "10000", "10001", "01110"],
    "R": ["11110", "10001", "10001", "11110", "10100", "10010", "10001"],
}


def blend(dst, src):
    """Alpha-composite src (RGBA tuple) onto dst (RGBA list) in place."""
    dr, dg, db, da = dst
    sr, sg, sb, sa = src
    if sa == 255:
        return [sr, sg, sb, 255]
    if sa == 0:
        return dst
    out_a = sa + da * (255 - sa) // 255
    if out_a == 0:
        return [0, 0, 0, 0]
    out_r = (sr * sa + dr * da * (255 - sa) // 255) // out_a
    out_g = (sg * sa + dg * da * (255 - sa) // 255) // out_a
    out_b = (sb * sa + db * da * (255 - sa) // 255) // out_a
    return [out_r, out_g, out_b, out_a]


class Canvas:
    def __init__(self, size):
        self.size = size
        self.px = [[0, 0, 0, 0] for _ in range(size * size)]

    def set(self, x, y, color):
        if 0 <= x < self.size and 0 <= y < self.size:
            self.px[y * self.size + x] = list(color)

    def rect(self, x0, y0, x1, y1, color):
        for y in range(max(0, y0), min(self.size, y1)):
            for x in range(max(0, x0), min(self.size, x1)):
                self.set(x, y, color)

    def rounded_rect(self, x0, y0, x1, y1, radius, color):
        for y in range(max(0, y0), min(self.size, y1)):
            for x in range(max(0, x0), min(self.size, x1)):
                dx = max(x0 + radius - x, 0, x - (x1 - radius - 1))
                dy = max(y0 + radius - y, 0, y - (y1 - radius - 1))
                if dx * dx + dy * dy <= radius * radius:
                    self.set(x, y, color)

    def circle(self, cx, cy, r, color):
        for y in range(max(0, cy - r), min(self.size, cy + r + 1)):
            for x in range(max(0, cx - r), min(self.size, cx + r + 1)):
                if (x - cx) ** 2 + (y - cy) ** 2 <= r * r:
                    self.set(x, y, color)

    def text(self, x, y, word, color, scale=1):
        cursor = x
        for ch in word:
            rows = FONT[ch]
            for row_index, row in enumerate(rows):
                for col_index, bit in enumerate(row):
                    if bit == "1":
                        self.rect(
                            cursor + col_index * scale,
                            y + row_index * scale,
                            cursor + (col_index + 1) * scale,
                            y + (row_index + 1) * scale,
                            color,
                        )
            cursor += (5 + 1) * scale

    def gradient_round(self, x0, y0, x1, y1, radius, top, bottom):
        for y in range(max(0, y0), min(self.size, y1)):
            for x in range(max(0, x0), min(self.size, x1)):
                dx = max(x0 + radius - x, 0, x - (x1 - radius - 1))
                dy = max(y0 + radius - y, 0, y - (y1 - radius - 1))
                if dx * dx + dy * dy <= radius * radius:
                    t = (y - y0) / max(1, y1 - y0 - 1)
                    color = tuple(int(top[i] + (bottom[i] - top[i]) * t) for i in range(3)) + (255,)
                    self.set(x, y, color)

    def scanline(self, y0, y1, color_fn):
        for y in range(y0, y1):
            for x in range(42, 214):
                self.px[y * self.size + x] = blend(self.px[y * self.size + x], color_fn(y - y0))


def draw_icon():
    c = Canvas(SIZE)

    # Background rounded square with subtle vertical gradient.
    c.gradient_round(2, 2, 254, 254, 48, (23, 37, 64, 255), (13, 21, 40, 255))

    # Photo frame (white border).
    c.rounded_rect(30, 34, 226, 178, 14, (241, 245, 249, 255))
    # Sky.
    c.gradient_round(38, 42, 218, 170, 8, (96, 165, 250, 255), (56, 189, 248, 255))
    # Sun.
    c.circle(184, 72, 18, (253, 224, 71, 255))
    # Mountains (two overlapping triangles).
    for y in range(92, 170):
        t = (y - 92) / 78
        left = int(118 - 70 * t)
        right = int(118 + 70 * t)
        c.rect(left, y, right, y + 1, (30, 64, 105, 255))
    for y in range(112, 170):
        t = (y - 112) / 58
        left = int(72 - 34 * t)
        right = int(72 + 34 * t)
        c.rect(left, y, right, y + 1, (22, 101, 52, 255))

    # Scan line across the photo (semi-transparent cyan glow).
    def glow(dy):
        alpha = 210 if dy == 4 else 120 if dy in (3, 5) else 45
        return (34, 211, 238, alpha)

    c.scanline(98, 110, glow)
    # Scan bracket corners.
    corner = (249, 115, 22, 255)
    for x in (40, 216):
        for y in (44, 168):
            for i in range(10):
                c.set(x + (i if x == 40 else -i), y, corner)
                c.set(x, y + (i if y == 44 else -i), corner)

    # OCR badge at the bottom.
    c.rounded_rect(56, 190, 200, 236, 16, (249, 115, 22, 255))
    c.text(80, 201, "OCR", (255, 255, 255, 255), scale=5)

    return c


def downscale(canvas, target):
    """Box-filter downscale from 256 to target size."""
    src, dst = canvas.size, target
    out = Canvas(dst)
    ratio = src / dst
    for y in range(dst):
        for x in range(dst):
            r = g = b = a = 0
            count = 0
            sy0, sy1 = int(y * ratio), int((y + 1) * ratio)
            sx0, sx1 = int(x * ratio), int((x + 1) * ratio)
            for sy in range(sy0, sy1):
                for sx in range(sx0, sx1):
                    pr, pg, pb, pa = canvas.px[sy * src + sx]
                    r += pr * pa
                    g += pg * pa
                    b += pb * pa
                    a += pa
                    count += 1
            if a:
                out.set(x, y, (r // a, g // a, b // a, a // max(1, count)))
            else:
                out.set(x, y, (0, 0, 0, 0))
    return out


def png_bytes(canvas):
    raw = bytearray()
    for y in range(canvas.size):
        raw.append(0)
        for x in range(canvas.size):
            raw.extend(canvas.px[y * canvas.size + x])
    def chunk(kind, data):
        return (
            struct.pack(">I", len(data))
            + kind
            + data
            + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
        )
    ihdr = struct.pack(">IIBBBBB", canvas.size, canvas.size, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b"")


def ico_bytes(entries):
    header = struct.pack("<HHH", 0, 1, len(entries))
    offset = 6 + 16 * len(entries)
    directory = bytearray()
    data = bytearray()
    for size, png in entries:
        byte_size = 0 if size >= 256 else size
        directory.extend(struct.pack("<BBBBHHII", byte_size, byte_size, 0, 0, 1, 32, len(png), offset))
        data.extend(png)
        offset += len(png)
    return bytes(header) + bytes(directory) + bytes(data)


def main():
    os.makedirs(ASSETS, exist_ok=True)
    base = draw_icon()

    with open(os.path.join(ASSETS, "icon.png"), "wb") as f:
        f.write(png_bytes(base))

    entries = []
    for size in (16, 32, 48, 64, 128, 256):
        entries.append((size, png_bytes(downscale(base, size))))
    with open(os.path.join(ASSETS, "app.ico"), "wb") as f:
        f.write(ico_bytes(entries))

    print("Generated assets/icon.png and assets/app.ico")


if __name__ == "__main__":
    main()
