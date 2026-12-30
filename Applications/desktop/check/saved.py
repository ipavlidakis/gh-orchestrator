#!/usr/bin/env python3
"""Check the settings file that the app wrote. Usage: saved.py <settings.json>."""

import json
import sys
from pathlib import Path

document = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
assert document.get("startAtLogin") is True, document
repository = {"owner": "fixture", "name": "tools"}
assert repository in document.get("observedRepositories", []), document
