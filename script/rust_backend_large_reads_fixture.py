"""Synthetic replies above the 256 KiB bound of ordinary reads, and above the bound of their own class."""

import json

CONTROL = "/large-reads/"
MODES = ("normal", "large", "oversized")
ORDINARY = 256 * 1024
LARGE = 4 * 1024 * 1024
PATCH = 8 * 1024 * 1024
API = "https://github.com/elsewhere/library/actions/runs"


def encode(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()


def configure(server):
    server.large_reads = "normal"


def control(handler):
    mode = handler.path.removeprefix(CONTROL)
    if not handler.path.startswith(CONTROL) or mode not in MODES:
        return False
    with handler.server.lock:
        handler.server.large_reads = mode
    handler.reply(204)
    return True


def reply(mode, operation, body):
    """Return the body that `mode` serves in place of a normal successful reply."""
    if mode == "normal" or operation not in OPERATIONS:
        return body
    if mode == "oversized":
        return body.ljust((PATCH if operation == "patch" else LARGE) + 1)
    return OPERATIONS[operation](body).ljust(ORDINARY + 1)


def patches(body):
    rows = json.loads(body)
    for row in rows:
        lines = "".join(
            f"-let value{line} = previous(\"{row['filename']}\", {line})\n"
            f"+let value{line} = current(\"{row['filename']}\", {line})\n" for line in range(1, 141)
        )
        row["patch"] = f"@@ -1,140 +1,140 @@\n{lines}"
    return encode(rows)


def checks(body):
    # The viewer compares this head with the lowercase head of the summary.
    return body.replace(b"A" * 40, b"a" * 40)


def threads(body):
    value = json.loads(body)
    for thread in filter(None, value["data"]["repository"]["pullRequest"]["reviewThreads"]["nodes"]):
        for comment in filter(None, thread["comments"]["nodes"]):
            comment["body"] += "\n\n" + "A long synthetic review comment. " * 1800
    return encode(value)


def workflow_runs(body):
    value = json.loads(body)
    first, = value["workflow_runs"]
    # GitHub embeds two repository objects in each run, about 14 KB in all.
    value["workflow_runs"] = [
        {**first, "id": number, "html_url": f"{API}/{number}", "repository": {"description": "x" * 13_000}}
        for number in range(99, 199)
    ]
    return encode(value)


def jobs(body):
    value = json.loads(body)
    first, = value["jobs"]
    steps = [{**first["steps"][0], "number": number, "name": f"Step {number}"} for number in range(1, 101)]
    value["jobs"] = [
        {**first, "id": number, "name": f"Build {number}", "html_url": f"{API}/99/job/{number}", "steps": steps}
        for number in range(50, 80)
    ]
    value["total_count"] = len(value["jobs"])
    return encode(value)


OPERATIONS = {
    "patch": patches, "catalog": bytes, "catalog-next": bytes, "checks-first": checks, "summary": bytes,
    "activity-first": bytes, "threads-first": threads,
    "dashboardWorkflowRuns": workflow_runs, "listWorkflowRunJobs": jobs,
}
