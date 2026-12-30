#!/usr/bin/env python3
"""Fail when a capture of the proof window is blank or lacks its content.

Usage: check_window.py capture.png [text-minimum|dark] | check_window.py --self-test
A window with one short message needs a lower minimum for its text. A dark window
has other colours, so only its darkness and that it is filled are checked.
Reads 8-bit RGB or RGBA PNG files with the standard library only.
"""

import struct
import sys
import zlib
from collections import Counter

# Colours that the proof draws, and the smallest pixel count for each.
EXPECTED = {
    "window background": ((0xF7, 0xF7, 0xF8), 2000),
    "card": ((0xFF, 0xFF, 0xFF), 2000),
    "primary button": ((0x3B, 0x2F, 0x88), 300),
    "text": ((0x20, 0x20, 0x26), 50),
}
# Allows rounding, and keeps the window background (F7F7F8) apart from a card (FFFFFF).
TOLERANCE = 3


def pixels(data):
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG file")
    offset, idat, header = 8, b"", None
    while offset < len(data):
        length, kind = struct.unpack(">I4s", data[offset : offset + 8])
        body = data[offset + 8 : offset + 8 + length]
        if kind == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            idat += body
        offset += 12 + length
    width, height, depth, colour, _, _, interlace = header
    if depth != 8 or colour not in (2, 6) or interlace:
        raise ValueError(f"unsupported PNG: depth {depth}, colour type {colour}")
    step = 3 if colour == 2 else 4
    stride = width * step
    raw = zlib.decompress(idat)
    previous = bytearray(stride)
    for y in range(height):
        start = y * (stride + 1)
        method = raw[start]
        line = bytearray(raw[start + 1 : start + 1 + stride])
        for i in range(stride):
            left = line[i - step] if i >= step else 0
            up = previous[i]
            corner = previous[i - step] if i >= step else 0
            if method == 1:
                line[i] = (line[i] + left) & 255
            elif method == 2:
                line[i] = (line[i] + up) & 255
            elif method == 3:
                line[i] = (line[i] + (left + up) // 2) & 255
            elif method == 4:
                estimate = left + up - corner
                nearest = min((left, up, corner), key=lambda v: abs(estimate - v))
                line[i] = (line[i] + nearest) & 255
        previous = line
        for x in range(0, stride, step):
            yield (line[x], line[x + 1], line[x + 2])


def problems(data, text_minimum=None, dark=False):
    counts = Counter(pixels(data))
    found = []
    # Anti-aliased text and corners give many shades. A blank window gives one.
    if len(counts) < 32:
        found.append(f"only {len(counts)} distinct colours")
    # A part of the window that the app does not draw stays black.
    if counts[(0, 0, 0)] > 5000:
        found.append(f"{counts[(0, 0, 0)]} black pixels: the window is not filled")
    if dark:
        common = counts.most_common(1)[0][0]
        if max(common) > 80:
            found.append(f"the window is not dark: {common}")
        return found
    for name, (wanted, minimum) in EXPECTED.items():
        if name == "text" and text_minimum is not None:
            minimum = text_minimum
        total = sum(
            n
            for colour, n in counts.items()
            if all(abs(a - b) <= TOLERANCE for a, b in zip(colour, wanted))
        )
        if total < minimum:
            found.append(f"{name}: {total} pixels, expected at least {minimum}")
    return found


def png(width, height, colour_at):
    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    raw = b"".join(
        b"\0" + b"".join(bytes(colour_at(x, y)) for x in range(width)) for y in range(height)
    )
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(raw))
        + chunk(b"IEND", b"")
    )


def self_test():
    for blank in ((0, 0, 0), (255, 255, 255), (0xF7, 0xF7, 0xF8)):
        assert problems(png(64, 64, lambda x, y: blank)), blank

    def drawn(x, y):
        if y < 20:
            return (0xF7, 0xF7, 0xF8)
        if y < 60:
            return (255, 255, 255)
        if y < 70:
            return (0x3B, 0x2F, 0x88)
        if y < 72:
            return (0x20, 0x20, 0x26)
        return (x, x, x)

    assert problems(png(100, 100, drawn)) == [], problems(png(100, 100, drawn))
    def without_cards(x, y):
        return (0xF7, 0xF7, 0xF8) if 20 <= y < 60 else drawn(x, y)

    found = problems(png(100, 100, without_cards))
    assert [problem.split(":")[0] for problem in found] == ["card"], found
    print("self-test passed")


if __name__ == "__main__":
    if sys.argv[1:] == ["--self-test"]:
        self_test()
    else:
        with open(sys.argv[1], "rb") as file:
            option = sys.argv[2:3]
            if option == ["dark"]:
                found = problems(file.read(), dark=True)
            else:
                found = problems(file.read(), *map(int, option))
        print("\n".join(found) or "capture shows the proof window")
        sys.exit(bool(found))
