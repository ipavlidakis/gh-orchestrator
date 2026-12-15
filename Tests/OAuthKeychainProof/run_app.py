#!/usr/bin/env python3
import argparse
import json
import os
from pathlib import Path
import re
import select
import shutil
import subprocess
import tempfile
import time
import urllib.request
import uuid

from run import user_keychain_preferences


ROOT = Path(__file__).resolve().parents[2]
APP_MARKER = "--oauth-keychain-fixture"
EXECUTABLE = "Contents/MacOS/GHOrchestrator"
HELPER = "Contents/XPCServices/GHOrchestratorXPC.xpc/Contents/MacOS/GHOrchestratorXPC"
AUTHORIZATION = [("POST", "device-code", 200), ("POST", "pending", 200), ("POST", "token", 200), ("GET", "account", 200)]
ROLLBACK = [("GET", "account", 200)]


class FixtureTraceRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def response(endpoint, path):
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), FixtureTraceRedirect())
    with opener.open(f"{endpoint}/{path}", timeout=5) as reply:
        return json.load(reply)


def assert_trace(endpoint, expected):
    calls = [(entry["method"], entry["phase"], entry["status"]) for entry in response(endpoint, "oauth/trace")]
    if calls != expected or response(endpoint, "trace"):
        raise RuntimeError(f"unexpected loopback request sequence {calls}")


def wait_quiescent(bundle):
    task_paths = {str(bundle / EXECUTABLE), str(bundle / HELPER)}
    deadline = time.monotonic() + 8
    while True:
        paths = subprocess.check_output(["/bin/ps", "-axo", "comm="], text=True).splitlines()
        if task_paths.isdisjoint(paths):
            return
        if time.monotonic() >= deadline:
            raise RuntimeError("the task's embedded helper did not exit")
        time.sleep(0.1)


def run_arm(bundle, scratch, env, role, log, preferences):
    executable = bundle / EXECUTABLE
    directory = Path(tempfile.mkdtemp(prefix="oauth-keychain-proof-", dir=scratch))
    try:
        env = env.copy()
        home = directory / "home"
        home.mkdir()
        env["CFFIXED_USER_HOME"] = str(home)
        env["GH_OAUTH_KEYCHAIN_PROOF_PASSWORD"] = str(uuid.uuid4())
        with subprocess.Popen(
            ["python3", "-B", ROOT / "script/rust_backend_fixture_server.py"],
            stdout=subprocess.PIPE,
            stderr=log,
            text=True,
        ) as server:
            try:
                if not select.select([server.stdout], [], [], 5)[0]:
                    raise RuntimeError("no loopback fixture endpoint")
                endpoint = server.stdout.readline().strip()
                if not re.fullmatch(r"http://127\.0\.0\.1:[1-9][0-9]{0,4}", endpoint):
                    raise RuntimeError("invalid loopback fixture endpoint")

                def command(phase):
                    return [executable, APP_MARKER, phase, directory, endpoint]

                def phase_run(phase):
                    result = subprocess.run(command(phase), env=env, capture_output=True, text=True, timeout=30)
                    print(result.stdout.strip(), flush=True)
                    if result.returncode or result.stdout.strip() != f"PASS {phase}":
                        raise RuntimeError(f"signed app phase {phase} failed")
                    wait_quiescent(bundle)

                phase_run("setup")
                if user_keychain_preferences() != preferences:
                    raise RuntimeError("user Keychain default or search list changed during setup")
                if role != "authorizeAbsent":
                    phase_run("seedPrior")
                else:
                    check_owner(command, env)
                assert_trace(endpoint, [])
                phase_run(role)
                assert_trace(endpoint, AUTHORIZATION)
                if role in ("authorizeAbsent", "replacePrior"):
                    phase_run("rollback")
                    phase_run("signedOut")
                    assert_trace(endpoint, AUTHORIZATION + ROLLBACK)
                print(f"PASS {role} exact phase traffic and quiescence", flush=True)
            finally:
                server.terminate()
                server.wait(timeout=5)
    finally:
        wait_quiescent(bundle)
        shutil.rmtree(directory)


def check_owner(command, env):
    with subprocess.Popen(command("hold"), env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as holder:
        try:
            if not select.select([holder.stdout], [], [], 5)[0] or holder.stdout.readline() != "READY\n":
                raise RuntimeError("signed app did not hold fixture ownership")
            rejected = subprocess.run(command("signedOut"), env=env, capture_output=True, text=True, timeout=5)
            if rejected.returncode != 73 or rejected.stdout.strip() != "REJECT owner busy before Keychain access":
                raise RuntimeError("competing signed app was not rejected before Keychain")
            output, _ = holder.communicate("\n", timeout=5)
            if holder.returncode or output.strip() != "PASS hold":
                raise RuntimeError("lock owner did not exit")
            print("PASS independent signed app owner rejected", flush=True)
        finally:
            if holder.poll() is None:
                holder.kill()
                holder.wait(timeout=5)


def main():
    parser = argparse.ArgumentParser(description="Run the signed app OAuth acceptance matrix")
    parser.add_argument("bundle", type=lambda arg: Path(arg).resolve(strict=True))
    args = parser.parse_args()
    env = os.environ.copy()
    artifact_root = Path(env["AGENT_ARTIFACTS_ROOT"]).resolve(strict=True)
    scratch = Path(env["AGENT_TMP_DIR"]).resolve(strict=True)
    env["AGENT_TMP_DIR"] = str(scratch)
    if (env.get("GH_OAUTH_KEYCHAIN_PROOF_PHYSICAL") != "approved"
            or not args.bundle.is_relative_to(artifact_root)
            or not scratch.is_relative_to(artifact_root)):
        parser.error("signed app matrix requires admission and task-owned app and scratch paths")
    subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", args.bundle], check=True, timeout=15)
    if APP_MARKER.encode() not in (args.bundle / EXECUTABLE).read_bytes():
        parser.error("signed task executable lacks the compile-gated OAuth fixture entry")
    wait_quiescent(args.bundle)
    before = user_keychain_preferences()
    try:
        log_path = Path(env["AGENT_LOG_DIR"], f"97-signed-app-{uuid.uuid4()}.jsonl")
        print(f"Loopback trace {log_path}", flush=True)
        with log_path.open("x") as log:
            for role in ("authorizeAbsent", "replacePrior", "losePeer", "rejectWrite", "unreadableOutcome"):
                run_arm(args.bundle, scratch, env, role, log, before)
    finally:
        if user_keychain_preferences() != before:
            raise RuntimeError("user Keychain default or search list changed")
    print("PASS user Keychain preferences unchanged", flush=True)


if __name__ == "__main__":
    main()
