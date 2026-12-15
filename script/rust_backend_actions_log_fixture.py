"""Synthetic signed log routes. Observations never include URLs, queries or credentials."""

import json
import sys

API = "/repos/fixture/project/actions/jobs/"
STORAGE = "/rust-log-storage/"
CONTROL = "/actions-log-fixture/"
SIGNED_PREFIX = "https://results-receiver.actions.githubusercontent.com/rust-log/"
QUERY = "?sig=fixture%2Bexact%3D"
MODES = {"plain", "large", "lines", "denied", "expired", "invalid", "redirect", "reject", "hold"}


def handles(target):
    return (
        target.startswith((CONTROL, STORAGE))
        or target.startswith(API) and target.endswith("/logs")
    )


def configure(server):
    server.log_mode = "plain"
    server.log_gate = None
    server.log_trace = []


def get(handler, gate_type):
    target = handler.path
    server = handler.server
    if not target.startswith(CONTROL):
        respond(handler)
        return
    action = target.removeprefix(CONTROL)
    if action == "trace":
        with server.lock:
            data = json.dumps(server.log_trace).encode()
        handler.reply(200, data)
    elif action in MODES:
        with server.lock:
            server.log_mode = action
        handler.reply(204)
    elif action in ("hold-api", "hold-storage"):
        with server.lock:
            server.log_mode = "hold"
            server.log_gate = (action.removeprefix("hold-"), gate_type())
        handler.reply(204)
    elif action in ("arrived", "release") and server.log_gate is not None:
        _, gate = server.log_gate
        if action == "release":
            gate.released.set()
        event = gate.arrived if action == "arrived" else gate.finished
        handler.reply(204 if event.wait(10) else 408)
    else:
        handler.reply(404)


def respond(handler):
    server = handler.server
    api = handler.path.startswith(API)
    leg = "api" if api else "storage"
    with server.lock:
        mode = server.log_mode
        gate = None
        if server.log_gate is not None:
            gated_leg, candidate = server.log_gate
            if leg == gated_leg and not candidate.claimed:
                candidate.claimed = True
                gate = candidate

    no_cookie = handler.headers.get("Cookie") is None
    no_auth = handler.headers.get("Authorization") is None
    media = "text/plain"
    body = b""
    location = None
    if api:
        valid = (
            handler.path == f"{API}50/logs"
            and handler.headers.get("Authorization") == "Bearer fixture-token"
            and handler.headers.get("Accept") == "application/vnd.github+json"
            and handler.headers.get("X-GitHub-Api-Version") == "2022-11-28"
            and no_cookie
        )
        status = 400 if not valid else 403 if mode == "denied" else 302
        if status == 302:
            location = SIGNED_PREFIX + mode + QUERY
            if mode == "reject":
                # A redirect the delegate could follow locally if egress fencing regresses.
                location = STORAGE + "unexpected" + QUERY
            body = bytes(70 * 1024)
    else:
        valid = (
            handler.path == STORAGE + mode + QUERY
            and no_auth and no_cookie
            and handler.headers.get("X-GitHub-Api-Version") is None
            and handler.headers.get("Accept-Encoding") == "identity"
        )
        status = 200 if valid else 400
        if valid:
            if mode == "expired":
                status = 410
            elif mode == "redirect":
                status = 302
                location = STORAGE + "unexpected" + QUERY
            elif mode == "invalid":
                body = b"log\x00binary"
            elif mode == "large":
                body = b"first\n" + b"x" * (64 * 1024) + b"END"
            elif mode == "lines":
                body = "".join(f"line {line:03}\n" for line in range(1, 406)).encode()
            else:
                body = b"first line\nlast line\n"

    record = {
        "leg": leg, "method": handler.command, "mode": mode, "status": status, "bytes": len(body),
        "valid": valid, "anonymous": no_auth, "cookieFree": no_cookie, "originalJob": api and valid,
    }
    with server.lock:
        server.log_trace.append(record)
    print(json.dumps(record), file=sys.stderr, flush=True)
    if gate is not None:
        gate.arrived.set()
        gate.released.wait(10)
    try:
        handler.send_response(status)
        handler.send_header("Content-Type", media)
        handler.send_header("Content-Length", str(len(body)))
        if location is not None:
            handler.send_header("Location", location)
        if api:
            handler.send_header("Set-Cookie", "fixture-log-cookie=must-not-cross; Path=/")
        handler.end_headers()
        handler.wfile.write(body)
    except (BrokenPipeError, ConnectionResetError):
        pass
    finally:
        if gate is not None:
            gate.finished.set()
