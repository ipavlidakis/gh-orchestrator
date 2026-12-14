"""Read request/response diagnostics from the matched #66 fixture server."""

from collections import Counter
import json
from urllib.parse import urlsplit


PREFIX = "GH_BACKEND_FIXTURE_HTTP "
APPROVAL = "/__fixture/approve-first-pr"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def nonnegative(value):
    return type(value) is int and value >= 0


def loopback_url(value):
    url = urlsplit(value)
    require(url.scheme == "http" and url.port and url.netloc == f"127.0.0.1:{url.port}"
            and not (url.path or url.query or url.fragment), "fixture URL is not an IPv4 loopback base URL")
    return value


def read_traffic(path, launch):
    with path.open(encoding="utf-8") as source:
        records = [json.loads(line[len(PREFIX):]) for line in source if line.startswith(PREFIX)]
    ready = [row for row in records if row["kind"] == "ready"]
    require(len(ready) == 1 and ready[0]["schemaVersion"] == 1 and ready[0]["clock"] == launch["clock"]
            and ready[0]["baseURL"] == loopback_url(launch["fixtureURL"])
            and ready[0]["monotonicNs"] <= launch["launchMonotonicNs"], "missing or mismatched fixture diagnostics")
    pending, requests, issues = {}, [], []
    by_id = {}
    for row in records:
        kind = row["kind"]
        if kind == "ready":
            continue
        request_id = row["id"]
        if kind == "start":
            require(request_id not in by_id, f"duplicate fixture request {request_id}")
            pending[request_id] = by_id[request_id] = row
            continue
        require(kind == "response" and request_id in pending, f"orphan fixture response {request_id}")
        start = pending.pop(request_id)
        status = row["statusCode"]
        size = row["decodedResponseBytes"]
        begin, end = start["monotonicNs"], row["monotonicNs"]
        require(nonnegative(begin) and nonnegative(end) and ready[0]["monotonicNs"] <= begin <= end
                and nonnegative(size) and (status != 304 or size == 0), "invalid fixture response timestamp or bytes")
        control = start["operation"] == APPROVAL and start["method"] == "POST" and status == 204
        quota = row.get("quota")
        if control:
            require(quota is None and size == 0, "approval control changed quota or body")
        elif status not in (200, 304) or start["operation"] == "unclassified" or not start["shapeSHA256"] or not quota:
            issues.append(f"denied, unmatched or unclassified fixture request {request_id} (status {status})")
        else:
            unit = {"graphql": "points", "core": "requests"}.get(quota["resource"])
            used, remaining, limit = (quota[key] for key in ("used", "remaining", "limit"))
            require(unit and quota["unit"] == unit and all(nonnegative(n) for n in (used, remaining, limit))
                    and used + remaining == limit and nonnegative(quota["resetEpochSeconds"]), "invalid fixture quota")
        if start["peerIsLoopback"] is not True:
            issues.append(f"fixture request {request_id} has a non-loopback peer")
        requests.append({**start, "statusCode": status, "decodedResponseBytes": size, "quota": quota,
                         "responseMonotonicNs": end, "control": control})
    if pending:
        issues.append(f"fixture requests without a response: {', '.join(pending)}")
    return sorted(requests, key=lambda row: row["monotonicNs"]), issues


def phase_traffic(requests, start, end):
    calls = [row for row in requests if start <= row["monotonicNs"] <= end]
    api = [row for row in calls if not row["control"]]
    before, last = {}, {}
    for row in requests:
        if row["monotonicNs"] > end:
            break
        quota = row["quota"]
        if not quota:
            continue
        bucket = (quota["resource"], quota["unit"], quota["limit"], quota["resetEpochSeconds"])
        if row["responseMonotonicNs"] < start:
            before[bucket] = max(before.get(bucket, 0), quota["used"])
        if start <= row["monotonicNs"] <= end:
            last[bucket] = max(last.get(bucket, 0), quota["used"])
    keys = ("method", "operation", "page", "shapeSHA256", "statusCode", "decodedResponseBytes")
    shape = Counter(tuple(row[key] for key in keys) for row in api)
    return {
        "httpRequestCount": len(api), "decodedResponseBytes": sum(row["decodedResponseBytes"] for row in api),
        "fixtureControlCount": len(calls) - len(api),
        "shape": [{**dict(zip(keys, row)), "count": count} for row, count in sorted(shape.items())],
        "quota": [{"resource": resource, "unit": unit, "limit": limit, "resetEpochSeconds": reset,
                   "used": used, "delta": used - before.get((resource, unit, limit, reset), 0)}
                  for (resource, unit, limit, reset), used in sorted(last.items())],
        "overlap": [row["id"] for row in requests
                    if row["monotonicNs"] < start <= row["responseMonotonicNs"]
                    or start <= row["monotonicNs"] <= end < row["responseMonotonicNs"]],
    }
