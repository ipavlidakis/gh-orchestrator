#!/usr/bin/env python3
"""Fail when a capture is blank or has an unpainted black area.

Usage: painted.py <capture.png>. The app draws no black in the light appearance.
"""

import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parents[3] / "Proofs/PortableWindow"))
from check_window import pixels  # noqa: E402

counts = Counter(pixels(Path(sys.argv[1]).read_bytes()))
black = counts[(0, 0, 0)] / sum(counts.values())
if len(counts) < 32 or black > 0.02:
    sys.exit(f"{len(counts)} distinct colours, {black:.0%} black")
