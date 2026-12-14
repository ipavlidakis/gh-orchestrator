import os
from pathlib import Path
import plistlib
import shlex
import subprocess
import sys
import tempfile
import unittest


SCRIPT_DIR = Path(__file__).resolve().parent


@unittest.skipUnless(sys.platform == "darwin", "Requires the macOS hosted-arm tools")
class BenchmarkNativeArmTests(unittest.TestCase):
    def test_timeout_reaps_stubborn_xcode_and_preserves_partial_log(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            spec = root / "fixture.xctestrun"
            host = "Release/GHOrchestrator.app"
            spec.write_bytes(plistlib.dumps({"GHOrchestratorTests": {"TestHostPath": f"__TESTROOT__/{host}"}}))
            info = root / host / "Contents/Info.plist"
            info.parent.mkdir(parents=True)
            info.write_bytes(plistlib.dumps({"GitHubOAuthClientID": ""}))

            mock = root / "xcodebuild"
            mock.write_text('''#!/usr/bin/env python3
import os
from pathlib import Path
import signal
import time

def interrupt(*_):
    print("Mock Xcode received SIGINT", flush=True)

signal.signal(signal.SIGINT, interrupt)
root = Path(__file__).parent
(root / "xcode.pid").write_text(str(os.getpid()))
print("Partial fixture output", flush=True)
while not (root / "stop-mock").exists():
    time.sleep(0.05)
''', encoding="utf-8")
            mock.chmod(0o700)

            env = dict(os.environ, PATH=f"{root}:{os.environ['PATH']}", AGENT_RESULTS_DIR=str(root))
            arm = shlex.join(["bash", str(SCRIPT_DIR / "benchmark_native_arm.sh"), str(spec), str(root)])
            output = root / "attempt"
            with subprocess.Popen(["/bin/sleep", "30"]) as unrelated:
                try:
                    result = subprocess.run(
                        [sys.executable, str(SCRIPT_DIR / "benchmark_backends.py"),
                         "--a", arm, "--b", arm, "--arm-timeout", "2", "--output", str(output)],
                        env=env, capture_output=True, text=True, timeout=12,
                    )
                    self.assertIsNone(unrelated.poll(), "Unrelated process was signaled")
                    self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                    self.assertIn("timed out", result.stderr)
                    arm_log = (output / "001-a.log").read_text()
                    self.assertIn("Force-stopped the Xcode test command.", arm_log)
                    self.assertIn("Interrupted hosted fixture. Partial Xcode output:", arm_log)
                    xcode_log, = root.glob("backend-native.*/xcodebuild.log")
                    log = xcode_log.read_text()
                    self.assertIn("Partial fixture output", log)
                    self.assertIn("Mock Xcode received SIGINT", log)
                    with self.assertRaises(ProcessLookupError):
                        os.kill(int((root / "xcode.pid").read_text()), 0)
                finally:
                    (root / "stop-mock").touch()
                    unrelated.terminate()


if __name__ == "__main__":
    unittest.main()
