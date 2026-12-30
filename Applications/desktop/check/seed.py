#!/usr/bin/env python3
"""Write settings with watched repositories. Usage: seed.py <settings.json> <count>."""

import json
import sys
from pathlib import Path

names = ["project"] + [f"project-{number}" for number in range(2, int(sys.argv[2]) + 1)]
document = {
    "observedRepositories": [{"owner": "fixture", "name": name} for name in names],
    "repositoryNotificationSettings": [
        {"repositoryID": f"fixture/{name}", "enabled": True, "enabledTriggers": ["approval"]}
        for name in names
    ],
}
Path(sys.argv[1]).write_text(json.dumps(document), encoding="utf-8")
