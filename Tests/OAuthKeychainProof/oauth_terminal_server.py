#!/usr/bin/env python3
"""Control terminal responses and held replies from the signed OAuth fixture."""

import argparse
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "script"))
from rust_backend_fixture_server import FixtureServer, Gate, Handler


TERMINALS = {"denied": "access_denied", "expired": "expired_token"}


class TerminalHandler(Handler):
    def do_GET(self):
        prefix = "/oauth/terminal/"
        terminal = self.path.removeprefix(prefix)
        if self.path.startswith(prefix) and terminal in (*TERMINALS, "normal"):
            with self.server.lock:
                self.server.oauth_terminal = terminal if terminal in TERMINALS else None
                self.server.oauth_trace.clear()
            self.reply(204)
            return
        prefix = "/oauth/gate/"
        action = self.path.removeprefix(prefix)
        if self.path.startswith(prefix):
            with self.server.lock:
                if action in ("device-code", "token", "account"):
                    self.server.bridge_gate = (action, Gate())
                hold = self.server.bridge_gate
            if action in ("device-code", "token", "account"):
                self.reply(204)
                return
            if hold is not None and action in ("arrived", "release"):
                _, gate = hold
                if action == "release":
                    gate.released.set()
                event = gate.arrived if action == "arrived" else gate.finished
                self.reply(204 if event.wait(10) else 408)
                return
        super().do_GET()

    def oauth_reply(self, status, phase, payload):
        with self.server.lock:
            terminal = self.server.oauth_terminal
            hold = self.server.bridge_gate
            gate = None
            if hold is not None and phase == hold[0] and not hold[1].claimed:
                gate = hold[1]
                gate.claimed = True
        if phase == "pending" and terminal is not None:
            phase, payload = terminal, {"error": TERMINALS[terminal]}
        if gate is not None:
            gate.arrived.set()
            gate.released.wait(10)
        try:
            super().oauth_reply(status, phase, payload)
        finally:
            if gate is not None:
                gate.finished.set()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--integrated-oauth", action="store_true", help="Issue the loopback feature credential")
    with FixtureServer(integrated_oauth=parser.parse_args().integrated_oauth) as server:
        server.RequestHandlerClass = TerminalHandler
        server.oauth_terminal = "denied"
        server.bridge_gate = None
        print(f"http://127.0.0.1:{server.server_port}", flush=True)
        server.serve_forever()
