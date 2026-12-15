#!/usr/bin/env python3
"""Launch one signed native probe on a fresh loopback fixture server."""

import argparse
import json
import os
from pathlib import Path
import plistlib
import selectors
import signal
import subprocess
import sys
import time
from urllib.parse import urlsplit


def probe_executable(app, runtime="swift"):
    contents = app.resolve(strict=True) / "Contents"
    with (contents / "Info.plist").open("rb") as stream:
        info = plistlib.load(stream)
    if info.get("BackendNativeProbe") is not True:
        raise ValueError("The app must carry the signed BackendNativeProbe marker")
    if runtime == "rust" and info.get("BackendRustNativeProbe") is not True:
        raise ValueError("The app must carry the signed BackendRustNativeProbe marker")
    executable_dir = contents / "MacOS"
    executable = (executable_dir / info["CFBundleExecutable"]).resolve(strict=True)
    if executable.parent != executable_dir or not executable.is_file():
        raise ValueError("Invalid fixture app executable")
    subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", "-R=anchor apple generic",
                    str(contents.parent)], check=True)
    return executable


def fixture_url(process):
    with selectors.DefaultSelector() as selector:
        selector.register(process.stdout, selectors.EVENT_READ)
        if not selector.select(timeout=10):
            raise ValueError("Fixture server did not announce readiness")
    line = process.stdout.readline().strip()
    prefix = "GH_BACKEND_FIXTURE_READY "
    if not line.startswith(prefix):
        raise ValueError("Missing fixture server readiness marker")
    url = line[len(prefix):]
    address = urlsplit(url)
    if address.scheme != "http" or not address.port or address.netloc != f"127.0.0.1:{address.port}":
        raise ValueError("Fixture server must use an IPv4 loopback endpoint")
    if address.path or address.query or address.fragment:
        raise ValueError("Fixture server must announce a base URL")
    return url


def launch(children, command, **options):
    # Register ownership before handling interruption during process creation.
    pending = []

    def remember(number, _):
        pending.append(number)

    previous_term = signal.signal(signal.SIGTERM, remember)
    previous_int = signal.signal(signal.SIGINT, remember)
    try:
        child = subprocess.Popen(command, **options)
        children.append(child)
    finally:
        signal.signal(signal.SIGTERM, previous_term)
        signal.signal(signal.SIGINT, previous_int)
    if pending:
        raise KeyboardInterrupt
    return child


def stop(children):
    for child in reversed(children):
        child.terminate()
    deadline = time.monotonic() + 2
    for child in reversed(children):
        try:
            child.wait(timeout=max(0, deadline - time.monotonic()))
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()
        if child.stdout is not None:
            child.stdout.close()


def run(args):
    executable = probe_executable(args.app, args.runtime)
    output = args.output.resolve()
    output.mkdir(mode=0o700)
    home = output / "home"
    (home / "Library" / "Preferences").mkdir(mode=0o700, parents=True)
    events = output / "events.jsonl"
    events.touch(mode=0o600, exist_ok=False)
    children = []
    try:
        with (output / "fixture.log").open("w") as fixture_log, (output / "app.log").open("w") as app_log:
            fixture = launch(children, [str(args.server.resolve(strict=True))],
                             stdout=subprocess.PIPE, stderr=fixture_log, text=True)
            url = fixture_url(fixture)
            environment = dict(os.environ, GH_ORCHESTRATOR_BACKEND=args.mode,
                               GH_BACKEND_FIXTURE_URL=url, GH_BACKEND_FIXTURE_EVENTS=str(events),
                               GH_BACKEND_PROBE_RUNTIME=args.runtime, CFFIXED_USER_HOME=str(home))
            environment.pop("GH_ORCHESTRATOR_GITHUB_CLIENT_ID", None)
            # Use Darwin uptime to match the probe's DispatchTime across processes.
            started = time.clock_gettime_ns(time.CLOCK_UPTIME_RAW)
            application = launch(children, [str(executable)], env=environment,
                                 stdin=sys.stdin, stdout=app_log, stderr=subprocess.STDOUT)
            ready = {"mode": args.mode, "runtime": args.runtime, "appPID": application.pid, "fixturePID": fixture.pid,
                     "fixtureURL": url, "events": str(events), "launchMonotonicNs": started,
                     "clock": "CLOCK_UPTIME_RAW"}
            (output / "launch.json").write_text(json.dumps(ready, indent=2) + "\n", encoding="utf-8")
            print(f"GH_BACKEND_PROBE_LAUNCH {json.dumps(ready)}", flush=True)
            return application.wait()
    finally:
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        signal.signal(signal.SIGINT, signal.SIG_IGN)
        stop(children)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--server", type=Path, required=True, help="prebuilt BackendFixtureServer")
    parser.add_argument("--app", type=Path, required=True, help="signed app with the BackendNativeProbe marker")
    parser.add_argument("--mode", choices=("in-process", "xpc"), required=True)
    parser.add_argument("--runtime", choices=("swift", "rust"), default="swift")
    parser.add_argument("--output", type=Path, required=True, help="new directory inside the artifact run")
    args = parser.parse_args()
    if args.runtime == "rust" and args.mode != "xpc":
        parser.error("The Rust runtime requires XPC mode")

    def interrupt(*_):
        raise KeyboardInterrupt

    os.umask(0o077)
    signal.signal(signal.SIGTERM, interrupt)
    try:
        returncode = run(args)
    except KeyboardInterrupt:
        parser.exit(143, "Native fixture arm interrupted\n")
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Native fixture arm failed: {error}\n")
    return returncode if returncode >= 0 else 128 - returncode


if __name__ == "__main__":
    sys.exit(main())
