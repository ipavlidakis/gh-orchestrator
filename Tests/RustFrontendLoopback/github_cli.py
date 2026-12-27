"""The GitHub CLI account journey in the signed loopback app, with a fake `gh`."""

import json
import shutil
import subprocess
import time

import rust_backend_fixture_server as fixture

TOKEN = "fixture-token"
FAKE_GH = r"""#!/bin/sh
here=$(/usr/bin/dirname "$0")
echo "$* | $(/usr/bin/env | /usr/bin/sort | /usr/bin/tr '\n' ' ')" >> "$here/calls"
case $(/bin/cat "$here/mode") in
    ok) echo fixture-token ;;
    logged-out) echo "no oauth token found for github.com" >&2; exit 1 ;;
    outdated) echo 'unknown command "token" for "gh auth"' >&2; exit 1 ;;
    hang) exec /bin/sleep 30 ;;
    flood) exec /usr/bin/head -c 200000 /dev/zero ;;
    malformed) echo "two words" ;;
esac
"""


class Rejection:
    """Make GitHub reject the shared fixture token for a while: `nothing`, `dashboard`, `once` or `identity`."""

    def __init__(self):
        self.scope = "nothing"
        for name in ("do_GET", "do_POST"):
            original = getattr(fixture.Handler, name)
            setattr(fixture.Handler, name, self.wrap(original))

    def wrap(self, original):
        def handle(handler):
            scopes = {"/graphql": ("dashboard", "once"), "/user": ("identity",)}.get(handler.path, ())
            if handler.headers.get("Authorization") and self.scope in scopes:
                if self.scope == "once":
                    self.scope = "nothing"
                handler.headers.replace_header("Authorization", "Bearer revoked")
            original(handler)
        return handle


class Journey:
    def __init__(self, path, launch, check, identifier, dark):
        self.dark = dark
        self.path, self.launch, self.check, self.identifier = path, launch, check, identifier
        self.tool = path / "tool"
        self.tool.mkdir()
        self.gh = self.tool / "gh"
        self.install()
        self.mode("ok")
        self.rejection = Rejection()

    def install(self):
        self.gh.write_text(FAKE_GH)
        self.gh.chmod(0o755)

    def mode(self, value):
        (self.tool / "mode").write_text(value)

    def calls(self):
        log = self.tool / "calls"
        return log.read_text().splitlines() if log.exists() else []

    def shot(self, app, name):
        mark = app.mark()
        time.sleep(0.4)
        app.send("capture")
        app.find("frame captured ", mark)
        time.sleep(0.4)
        shutil.copy(app.path / "settings.png", self.path / f"{name}.png")

    def session(self, name, auth):
        app = self.launch(name, auth, str(self.gh))
        if not app.state()["visible"]:
            app.send("status")
        app.state(visible=True)
        app.send("settings-shortcut")
        app.state(settingsVisible=True)
        app.send("account-pane")
        if self.dark:
            app.send("dark")
        return app

    def run(self):
        app = self.session("connect", "sign-in")
        try:
            self.choose_and_connect(app)
        finally:
            app.close()
        app = self.session("relaunch", "relaunch")
        try:
            self.relaunch(app)
        finally:
            app.close()
        app = self.session("oauth", "restore")
        try:
            self.keep_oauth(app)
        finally:
            app.close()
        # The choice survives a launch without a login. The saved OAuth session must stay unused.
        self.mode("logged-out")
        app = self.session("relaunch-logged-out", "relaunch")
        try:
            app.state(backend="signed-out", source="github-cli", cli="Failed(LoggedOut)", account=None)
        finally:
            app.close()
        self.audit()

    def choose_and_connect(self, app):
        app.state(backend="signed-out", source="oauth", cli="Available", account=None)
        self.shot(app, "1-recommended")
        for mode, failure in (
            ("logged-out", "LoggedOut"), ("outdated", "Outdated"), ("hang", "TimedOut"),
            ("flood", "Unusable"), ("malformed", "Unusable"),
        ):
            self.mode(mode)
            app.send("account-check-cli")
            app.state(backend="signed-out", source="oauth", cli=f"Failed({failure})")
        self.gh.unlink()
        app.send("account-check-cli")
        app.state(backend="signed-out", cli="Failed(Missing)")
        self.shot(app, "2-missing")
        self.install()
        self.mode("ok")
        app.send("account-check-cli")
        app.state(cli="Available")
        app.send("account-use-cli")
        app.state(backend="ready", source="github-cli", account="signed-rust-fixture", cli=None)
        self.shot(app, "3-connected")

    def relaunch(self, app):
        check = self.check
        ready = app.state(backend="ready", source="github-cli", account="signed-rust-fixture")

        # One rejected request: one new read, and the account that gh now has.
        before = len(self.calls())
        fixture.USER = b'{"login":"second-account"}'
        self.rejection.scope = "once"
        app.send("refresh")
        moved = app.state(backend="ready", source="github-cli", account="second-account")
        check(moved["authority"] != ready["authority"], "A new account kept the old authority")
        check(len(self.calls()) == before + 1, "A rejected request must read gh exactly once")

        # GitHub keeps rejecting this session: stop after the one read, and do not use the saved OAuth session.
        app.state(backend="ready", listing="partial")
        before = len(self.calls())
        self.rejection.scope = "dashboard"
        app.send("refresh")
        app.state(backend="signed-out", source="github-cli", cli="Failed(Rejected)", account=None)
        time.sleep(3)
        app.state(backend="signed-out", source="github-cli", cli="Failed(Rejected)")
        check(len(self.calls()) == before + 1, "Repeated rejection must not loop")
        self.shot(app, "4-rejected")

        # An explicit reconnect starts again. A logged-out gh ends the session and keeps the choice.
        self.rejection.scope = "nothing"
        app.send("account-reconnect")
        app.state(backend="ready", source="github-cli", account="second-account")
        self.mode("logged-out")
        app.send("account-reconnect")
        app.state(backend="signed-out", source="github-cli", cli="Failed(LoggedOut)")

        before = len(self.calls())
        app.send("account-disconnect")
        app.state(backend="ready", source="oauth", account="fixture")
        check(len(self.calls()) <= before + 1, "Disconnect must not call gh, apart from the check in the Account pane")
        fixture.USER = b'{"login":"signed-rust-fixture"}'

    def keep_oauth(self, app):
        self.mode("ok")
        app.state(backend="ready", source="oauth", account="fixture")
        app.send("account-check-cli")
        app.state(backend="ready", source="oauth", account="fixture", cli="Available")
        self.shot(app, "5-oauth-connected")
        # A rejected switch leaves OAuth selected and working.
        self.rejection.scope = "identity"
        app.send("account-use-cli")
        app.state(backend="ready", source="oauth", account="fixture", cli="Failed(Rejected)")
        self.rejection.scope = "nothing"
        app.send("account-use-cli")
        app.state(backend="ready", source="github-cli", account="signed-rust-fixture")

    def audit(self):
        check = self.check
        for call in self.calls():
            arguments, environment = call.split(" | ")
            check(arguments == "auth token --hostname github.com", f"Unexpected gh command: {arguments}")
            check("GH_TOKEN" not in environment and "GITHUB_TOKEN" not in environment, "A token variable reached gh")
            check("GH_DEBUG= " in environment and "GH_PROMPT_DISABLED=1" in environment, "Missing gh safeguards")
        for file in self.path.rglob("*"):
            if file.is_file() and not file.is_relative_to(self.tool) and file.suffix != ".png":
                check(TOKEN.encode() not in file.read_bytes(), f"The token reached {file.name}")
        saved = subprocess.run(["/usr/bin/defaults", "read", self.identifier], capture_output=True, text=True).stdout
        check(TOKEN not in saved, "The token reached the preferences")
        (self.path / "summary.json").write_text(json.dumps({"ghCalls": len(self.calls())}))
        print("PASS github-cli: failure states, connect, relaunch, one re-read, no loop, account change, "
              "reconnect, disconnect, OAuth kept, failed switch, logged-out launch, and no token in output")
