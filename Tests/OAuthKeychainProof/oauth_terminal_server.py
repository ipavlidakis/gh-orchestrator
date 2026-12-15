#!/usr/bin/env python3
"""Inject terminal responses after the shared fixture validates a real token poll."""

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "script"))
from rust_backend_fixture_server import FixtureServer, Handler


TERMINALS = {"denied": "access_denied", "expired": "expired_token"}


class TerminalHandler(Handler):
    def do_GET(self):
        prefix = "/oauth/terminal/"
        terminal = self.path.removeprefix(prefix)
        if self.path.startswith(prefix) and terminal in TERMINALS:
            with self.server.lock:
                self.server.oauth_terminal = terminal
                self.server.oauth_trace.clear()
            self.reply(204)
            return
        super().do_GET()

    def oauth_reply(self, status, phase, payload):
        if phase == "pending":
            with self.server.lock:
                terminal = self.server.oauth_terminal
            return super().oauth_reply(status, terminal, {"error": TERMINALS[terminal]})
        return super().oauth_reply(status, phase, payload)


if __name__ == "__main__":
    with FixtureServer() as server:
        server.RequestHandlerClass = TerminalHandler
        server.oauth_terminal = "denied"
        print(f"http://127.0.0.1:{server.server_port}", flush=True)
        server.serve_forever()
