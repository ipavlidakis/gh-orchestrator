#!/usr/bin/env python3
import json
import subprocess
import sys
import unittest
from pathlib import Path

GATE = Path(__file__).resolve().parent / "release_gate.py"


COMMIT = "a" * 40
OTHER = "b" * 40


def release(tag, *names, target=COMMIT, draft=False):
    return {
        "tag_name": tag,
        "target_commitish": target,
        "draft": draft,
        "assets": [{"name": name} for name in names],
    }


class ReleaseGateTests(unittest.TestCase):
    def check(self, pages, arguments, reason=None):
        result = subprocess.run(
            [sys.executable, GATE, *arguments],
            input=json.dumps(pages),
            capture_output=True,
            text=True,
        )
        with self.subTest(arguments=arguments):
            self.assertEqual(result.returncode, 1 if reason else 0, result.stderr)
            self.assertIn(reason or "", result.stderr)

    def test_only_a_release_with_its_disk_image_takes_the_files(self):
        pages = [
            [release("0.9.14", "GHOrchestrator-0.9.14.dmg", draft=True)],
            [release("0.9.13", "GHOrchestrator-0.9.12.dmg"), release("0.9.11")],
        ]
        self.check(pages, ["0.9.14", COMMIT])
        self.check(pages, ["0.9.13", COMMIT], "has no GHOrchestrator-0.9.13.dmg")
        self.check(pages, ["0.9.11", COMMIT], "has no GHOrchestrator-0.9.11.dmg")
        self.check(pages, ["0.9.99", COMMIT], "there is no release")

    def test_only_the_commit_of_the_release_is_built(self):
        dmg = "GHOrchestrator-0.9.14.dmg"
        # A published release has a tag. Its target names a branch.
        tagged = [[release("0.9.14", dmg, target="main")]]
        self.check(tagged, ["0.9.14", COMMIT, COMMIT])
        self.check(tagged, ["0.9.14", OTHER, COMMIT], f"is from {COMMIT}, not from {OTHER}")
        # A draft without a tag, made from a detached checkout.
        draft = [[release("0.9.14", dmg, draft=True)]]
        self.check(draft, ["0.9.14", COMMIT, ""])
        self.check(draft, ["0.9.14", OTHER, ""], f"is from {COMMIT}, not from {OTHER}")
        # The release script names the branch when one is checked out.
        branch = [[release("0.9.14", dmg, target="main", draft=True)]]
        self.check(branch, ["0.9.14", COMMIT, ""], "names 'main' and not a commit")


if __name__ == "__main__":
    unittest.main()
