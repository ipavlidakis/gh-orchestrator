#!/usr/bin/env python3
"""Fail when the badges of a capture have no text.

Usage: badges.py <capture.png>. The badges of the fixture write white on #3a3.
"""

import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parents[3] / "Proofs/PortableWindow"))
from check_window import pixels  # noqa: E402

data = Path(sys.argv[1]).read_bytes()
width = struct.unpack(">I", data[16:20])[0]
image = list(pixels(data))


def green(row):
    return any(g > 140 and r < 90 and b < 90 for r, g, b in row)


# A light pixel with badge green close on both sides is a stroke of a letter.
letters = 0
for start in range(0, len(image), width):
    row = image[start : start + width]
    letters += sum(
        r > 180 and b > 180 and green(row[max(x - 8, 0) : x]) and green(row[x + 1 : x + 9])
        for x, (r, _, b) in enumerate(row)
    )
if letters < 30:
    sys.exit(f"the badges have no text: {letters} light pixels on green")
