#!/usr/bin/env python3
import json
import subprocess
import sys
import unittest
from pathlib import Path

GATE = Path(__file__).resolve().parent / "release_gate.py"


def release(tag, *names, draft=False):
    return {"tag_name": tag, "draft": draft, "assets": [{"name": name} for name in names]}


class ReleaseGateTests(unittest.TestCase):
    def gate(self, pages, tag):
        return subprocess.run(
            [sys.executable, GATE, tag], input=json.dumps(pages), capture_output=True, text=True
        )

    def test_only_a_release_with_its_disk_image_takes_the_files(self):
        pages = [
            [release("0.9.14", "GHOrchestrator-0.9.14.dmg", draft=True)],
            [release("0.9.13", "GHOrchestrator-0.9.12.dmg"), release("0.9.11")],
        ]
        self.assertEqual(self.gate(pages, "0.9.14").returncode, 0)
        for tag, reason in [
            ("0.9.13", "has no GHOrchestrator-0.9.13.dmg"),
            ("0.9.11", "has no GHOrchestrator-0.9.11.dmg"),
            ("0.9.99", "there is no release"),
        ]:
            with self.subTest(tag=tag):
                result = self.gate(pages, tag)
                self.assertEqual(result.returncode, 1)
                self.assertIn(reason, result.stderr)


if __name__ == "__main__":
    unittest.main()
