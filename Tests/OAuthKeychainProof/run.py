#!/usr/bin/env python3
import argparse
import os
from pathlib import Path
import select
import signal
import subprocess
import tempfile
import uuid


def run_worker(executable, directory, env, phase):
    subprocess.run([executable, phase, directory], env=env, check=True, timeout=15)


def check_competing_owner(executable, directory, env, hold, probe, *, abandon=False):
    with subprocess.Popen(
        [executable, hold, directory],
        env=env,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
    ) as holder:
        try:
            if not select.select([holder.stdout], [], [], 15)[0] or holder.stdout.readline() != "READY\n":
                raise RuntimeError(f"{hold} did not reach readiness")
            rejected = subprocess.run(
                [executable, probe, directory], env=env, capture_output=True, text=True, timeout=15
            )
            if rejected.returncode != 73 or rejected.stdout.strip() != "REJECT owner busy before Keychain access":
                raise RuntimeError(f"{probe} did not reject the competing owner")
            if abandon:
                holder.terminate()
                holder.wait(timeout=15)
                if holder.returncode != -signal.SIGTERM:
                    raise RuntimeError(f"{hold} did not terminate with its stage held")
            else:
                output, _ = holder.communicate("\n", timeout=15)
                if holder.returncode or output.strip() != f"PASS {hold}":
                    raise RuntimeError(f"{hold} did not exit cleanly")
        finally:
            if holder.poll() is None:
                holder.kill()
                holder.wait(timeout=15)
    run_worker(executable, directory, env, probe)
    print(f"PASS {hold} independent rejection and exit/reopen", flush=True)


def user_keychain_preferences():
    # Read preference paths, never item contents. Do not emit paths or restore settings.
    return tuple(
        subprocess.check_output(["/usr/bin/security", key, "-d", "user"], timeout=15)
        for key in ("default-keychain", "list-keychains")
    )


def check_physical_gate(executable, directory, env):
    env = env.copy()
    env.pop("GH_OAUTH_KEYCHAIN_PROOF_PHYSICAL", None)
    rejected = subprocess.run(
        [executable, "setup", directory], env=env, capture_output=True, text=True, timeout=15
    )
    if rejected.returncode != 1 or sorted(Path(directory).iterdir()) != [Path(directory, "owner.lock")]:
        raise RuntimeError("an unapproved physical worker was not rejected before store creation")
    print("PASS physical entry requires explicit activation", flush=True)


def main():
    parser = argparse.ArgumentParser(description="Run the standalone OAuth publication proof")
    parser.add_argument("executable", type=lambda value: Path(value).resolve(strict=True))
    parser.add_argument("--physical", action="store_true", help="use two new private file-based Keychains")
    args = parser.parse_args()
    env = os.environ.copy()
    scratch = Path(env["AGENT_TMP_DIR"]).resolve(strict=True)
    env["AGENT_TMP_DIR"] = str(scratch)
    if args.physical:
        if env.get("GH_OAUTH_KEYCHAIN_PROOF_PHYSICAL") != "approved":
            parser.error("physical mode requires Mini admission and isolation preflight")
        env["GH_OAUTH_KEYCHAIN_PROOF_PASSWORD"] = str(uuid.uuid4())
        subprocess.run(["/usr/bin/codesign", "--verify", "--strict", args.executable], check=True, timeout=15)
        before = user_keychain_preferences()

    with tempfile.TemporaryDirectory(prefix="oauth-keychain-proof-", dir=scratch) as directory:
        if not args.physical:
            run_worker(args.executable, directory, env, "model")
            check_competing_owner(args.executable, directory, env, "holdOwner", "probeOwner")
            check_physical_gate(args.executable, directory, env)
            return

        try:
            run_worker(args.executable, directory, env, "setup")
            if user_keychain_preferences() != before:
                raise RuntimeError("user Keychain default or search list changed during setup")
            check_competing_owner(args.executable, directory, env, "holdEmpty", "inspectEmpty", abandon=True)
            for phase in ("publishEmpty", "legacyResave", "inspectPlain"):
                run_worker(args.executable, directory, env, phase)
            check_competing_owner(args.executable, directory, env, "holdPrior", "inspectPlain")
            for phase in ("publishPrior", "legacySignOut", "inspectEmpty"):
                run_worker(args.executable, directory, env, phase)
        finally:
            if user_keychain_preferences() != before:
                raise RuntimeError("user Keychain default or search list changed")
        print("PASS user Keychain preferences unchanged", flush=True)


if __name__ == "__main__":
    main()
