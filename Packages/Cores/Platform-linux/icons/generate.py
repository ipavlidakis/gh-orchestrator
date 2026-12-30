#!/usr/bin/env python3
"""Writes the tray icon pixmaps from the PNGs of the app icon.

StatusNotifierItem takes raw ARGB pixels, and the crate has no PNG decoder.
"""
import struct
import zlib
from pathlib import Path

HERE = Path(__file__).parent
ICONS = HERE / "../../../../App/Resources/Assets.xcassets/AppIcon.appiconset"
SOURCES = {16: "icon_16x16.png", 32: "icon_32x32.png", 64: "icon_32x32@2x.png"}


def rgba(path):
    """The rows of an 8-bit RGBA PNG without interlace."""
    data, offset, packed = path.read_bytes(), 8, b""
    while offset < len(data):
        length, kind = struct.unpack(">I4s", data[offset : offset + 8])
        chunk = data[offset + 8 : offset + 8 + length]
        if kind == b"IHDR":
            width, height, depth, color, _, _, interlace = struct.unpack(">IIBBBBB", chunk)
            assert (depth, color, interlace) == (8, 6, 0), path
        elif kind == b"IDAT":
            packed += chunk
        offset += length + 12
    raw, stride = zlib.decompress(packed), width * 4
    above, pixels = bytearray(stride), bytearray()
    for y in range(height):
        start = y * (stride + 1)
        filter_type, row = raw[start], bytearray(raw[start + 1 : start + 1 + stride])
        for x in range(stride):
            left = row[x - 4] if x >= 4 else 0
            up = above[x]
            corner = above[x - 4] if x >= 4 else 0
            guess = left + up - corner
            paeth = min((left, up, corner), key=lambda v: abs(guess - v))
            row[x] = (row[x] + (0, left, up, (left + up) // 2, paeth)[filter_type]) & 0xFF
        pixels += row
        above = row
    return width, pixels


for size, name in SOURCES.items():
    width, pixels = rgba(ICONS / name)
    assert width == size, name
    argb = b"".join(bytes((a, r, g, b)) for r, g, b, a in zip(*[iter(pixels)] * 4))
    (HERE / f"icon-{size}.argb").write_bytes(argb)
