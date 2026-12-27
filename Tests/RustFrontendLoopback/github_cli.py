"""The GitHub CLI account journey in the signed loopback app, with a fake `gh`."""

import json
import shutil
import subprocess
import time

import rust_backend_fixture_server as fixture

TOKEN = "fixture-token"
RETIRED_TOKEN = "retired-oauth-token"
KEYCHAIN = "GHO_FRONTEND_LOOPBACK_KEYCHAIN"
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
        self.credentials = set()
        for name in ("do_GET", "do_POST"):
            original = getattr(fixture.Handler, name)
            setattr(fixture.Handler, name, self.wrap(original))

    def wrap(self, original):
        def handle(handler):
            scopes = {"/graphql": ("dashboard", "once"), "/user": ("identity",)}.get(handler.path, ())
            if handler.headers.get("Authorization"):
                self.credentials.add(handler.headers["Authorization"])
            if handler.headers.get("Authorization") and self.scope in scopes:
                if self.scope == "once":
                    self.scope = "nothing"
                handler.headers.replace_header("Authorization", "Bearer revoked")
            original(handler)
        return handle


class Journey:
    def __init__(self, path, launch, check, identifier, dark):
        self.appearance = "dark" if dark else "light"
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

    def session(self, name, steps, **extra):
        app = self.launch(name, self.gh, {"GHO_FRONTEND_FIXTURE_APPEARANCE": self.appearance, **extra})
        try:
            if not app.state()["visible"]:
                app.send("status")
            app.state(visible=True)
            app.send("settings-shortcut")
            app.state(settingsVisible=True)
            app.send("account-pane")
            steps(app)
        finally:
            app.close()

    def run(self):
        searched = self.keychains()
        self.session("first-launch", self.first_launch)
        self.session("relaunch", self.relaunch)
        self.gh.unlink()
        self.session("without-gh", self.without_gh)
        self.upgrade()
        self.check(self.keychains() == searched, "The run changed the Keychain search list")
        self.audit()

    def fails_once(self, app, failure, action=None):
        """Each attempt reads `gh` at most once, and the app does not try again by itself."""
        before = len(self.calls())
        if action:
            app.send(action)
        app.state(backend="signed-out", cli=failure, account=None)
        time.sleep(3)
        app.state(backend="signed-out", cli=failure)
        self.check(len(self.calls()) - before <= 1, f"{failure} read gh more than once")

    def first_launch(self, app):
        app.state(backend="ready", account="signed-rust-fixture", cli=None)
        self.check(len(self.calls()) == 1, "The first launch must read gh once")
        self.shot(app, "1-connected")
        for mode, failure in (
            ("logged-out", "LoggedOut"), ("outdated", "Outdated"), ("hang", "TimedOut"),
            ("flood", "Unusable"), ("malformed", "Unusable"),
        ):
            self.mode(mode)
            self.fails_once(app, failure, "account-reconnect")
            if mode == "logged-out":
                self.shot(app, "2-signed-out")
        self.mode("ok")
        app.send("account-reconnect")
        app.state(backend="ready", account="signed-rust-fixture", cli=None)

    def relaunch(self, app):
        check = self.check
        ready = app.state(backend="ready", account="signed-rust-fixture")

        # One rejected request: one new read, and the account that gh now has.
        before = len(self.calls())
        fixture.USER = b'{"login":"second-account"}'
        self.rejection.scope = "once"
        app.send("refresh")
        moved = app.state(backend="ready", account="second-account")
        check(moved["authority"] != ready["authority"], "A new account kept the old authority")
        check(len(self.calls()) == before + 1, "A rejected request must read gh exactly once")

        # GitHub keeps rejecting this session: stop after the one read.
        app.state(backend="ready", listing="partial")
        self.rejection.scope = "dashboard"
        self.fails_once(app, "Rejected", "refresh")
        self.shot(app, "3-rejected")

        # An explicit reconnect starts again, also when GitHub rejects the account request itself.
        self.rejection.scope = "nothing"
        app.send("account-reconnect")
        again = app.state(backend="ready", account="second-account")
        app.send("account-reconnect")
        app.find("loopback state ", app.mark(), lambda line: json.loads(line)["backend"] == "ready"
                 and json.loads(line)["authority"] != again["authority"], "report")
        self.rejection.scope = "identity"
        self.fails_once(app, "Rejected", "account-reconnect")
        self.rejection.scope = "nothing"
        fixture.USER = b'{"login":"signed-rust-fixture"}'

    def without_gh(self, app):
        self.fails_once(app, "Missing")
        self.shot(app, "4-missing")
        app.send("escape")
        app.send("settings-shortcut")
        app.state(settingsVisible=True)
        self.install()
        app.send("account-pane")
        app.send("account-reconnect")
        app.state(backend="ready", account="signed-rust-fixture", cli=None)
        diagnostics = app.find("loopback state ", app.mark(), lambda line: json.loads(line)["diagnostics"], "report")
        self.check("Bearer" not in diagnostics, "Diagnostics include a credential")

    def upgrade(self):
        """An earlier version saved an OAuth session and a source choice. The Keychain is a file in this run."""
        check = self.check
        keychain = self.path / "upgrade.keychain"
        subprocess.run(["/usr/bin/defaults", "write", self.identifier, "GitHubCredentialSource", "oauth"], check=True)

        def signed_out(app):
            app.state(backend="signed-out", cli="LoggedOut", account=None)
            check(self.saved(keychain), "The old session was deleted before gh connected")
            self.mode("ok")
            app.send("account-reconnect")
            app.state(backend="ready", account="signed-rust-fixture", cli=None)
            time.sleep(1)
            check(self.saved(keychain), "The fixture did not hold the failed delete")
            app.state(backend="ready", account="signed-rust-fixture")

        def deleted(app):
            app.state(backend="ready", account="signed-rust-fixture", cli=None)
            deadline = time.monotonic() + 5
            while self.saved(keychain):
                check(time.monotonic() < deadline, "The old session was not deleted at the next launch")
                time.sleep(0.2)

        self.mode("logged-out")
        self.session("upgrade", signed_out, **{
            KEYCHAIN: str(keychain), KEYCHAIN + "_CREATE": "1", KEYCHAIN + "_FAILS": "1",
        })
        self.session("upgrade-relaunch", deleted, **{KEYCHAIN: str(keychain)})
        check(self.item(keychain, "gh:github.com", "fixture"), "The item that belongs to gh is gone")

    def saved(self, keychain):
        return self.item(keychain, "GHOrchestrator.github.com", "oauth-session")

    @staticmethod
    def item(keychain, service, account):
        """Look for an item in the fixture's own file, without its secret."""
        return subprocess.run(
            ["/usr/bin/security", "find-generic-password", "-s", service, "-a", account, str(keychain)],
            capture_output=True,
        ).returncode == 0

    @staticmethod
    def keychains():
        return subprocess.run(["/usr/bin/security", "list-keychains"], capture_output=True, check=True).stdout

    def audit(self):
        check = self.check
        for call in self.calls():
            arguments, environment = call.split(" | ")
            check(arguments == "auth token --hostname github.com", f"Unexpected gh command: {arguments}")
            check("GH_TOKEN" not in environment and "GITHUB_TOKEN" not in environment, "A token variable reached gh")
            check("GH_DEBUG= " in environment and "GH_PROMPT_DISABLED=1" in environment, "Missing gh safeguards")
        check(self.rejection.credentials == {f"Bearer {TOKEN}"}, "GitHub received another credential")
        tokens = (TOKEN.encode(), RETIRED_TOKEN.encode())
        for file in self.path.rglob("*"):
            if file.is_file() and not file.is_relative_to(self.tool) and file.suffix != ".png":
                content = file.read_bytes()
                check(not any(token in content for token in tokens), f"A token reached {file.name}")
        saved = subprocess.run(["/usr/bin/defaults", "read", self.identifier], capture_output=True, text=True).stdout
        check(TOKEN not in saved and RETIRED_TOKEN not in saved, "A token reached the preferences")
        (self.path / "summary.json").write_text(json.dumps({"ghCalls": len(self.calls())}))
        print("PASS github-cli: first launch, failure states, try again, relaunch, one re-read, no loop, account change, "
              "reconnect, launch without gh, upgrade with a retried cleanup, and no token in output")
