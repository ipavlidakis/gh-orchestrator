"""Summarize a native product arm from the same raw files used for replay."""

from collections import defaultdict
from itertools import chain
from pathlib import Path
import signal

from fixture_traffic import loopback_url, nonnegative, phase_traffic, require
from process_samples import CLOCK, CPU_COUNTERS, CPU_TIME_UNIT, WAKEUP_COUNTERS


CHAIN = ("actionStart", "useful", "complete")
COMPLETION_ONLY = {"checks", "status"}
DIRECTIONS = ("appToService", "serviceToApp")
LEGACY_CPU_COUNTERS = ("userCpuNs", "systemCpuNs")
EXCLUDED_PROCESSES = {
    "WebKit": "workers are outside the verified app/service PID set; rendered-state latency includes their work",
    "fixture": "the independent loopback server and benchmark tooling are outside the product PID set",
}


def verify_guard(event, launch):
    details = event["details"]
    require(event["mode"] == launch["mode"] and event["appPID"] == launch["appPID"]
            and details.get("runtime", "swift") == launch.get("runtime", "swift")
            and details["endpoint"] == launch["fixtureURL"] and details["redirects"] is False
            and Path(details["profilePath"]) == Path(launch["events"]).parent / "home"
            and details["pollIntervalSeconds"] == 15, "signed probe did not attest isolated loopback settings")


def identity(row):
    return row["pid"], row["startTicks"], row["incarnation"]


def cpu_format(rows):
    fields = {tuple(key for key in (*CPU_COUNTERS, *LEGACY_CPU_COUNTERS) if key in row)
              for row in rows if row["status"] == "ok"}
    if fields == {CPU_COUNTERS}:
        return CPU_COUNTERS, CPU_TIME_UNIT
    if fields == {LEGACY_CPU_COUNTERS}:
        return LEGACY_CPU_COUNTERS, "legacy-mach-ticks"
    require(not fields, "mixed or missing process CPU counter fields")
    return CPU_COUNTERS, None


def delta(first, last, counters):
    result = {key: last[key] - first[key] for key in counters}
    require(all(value >= 0 for value in result.values()), "cumulative process counter decreased")
    return result


def resources(ticks, peers, start, end, cadence, mode, counters):
    roles = ("app", "service") if mode == "xpc" else ("app",)
    inside = [tick for tick in ticks if start <= tick["beginNs"] <= tick["endNs"] <= end]
    result = {"status": "incomplete", "firstTick": None, "lastTick": None, "processes": {}, "issues": []}
    if mode == "in-process":
        result["processes"]["service"] = {"status": "inapplicable"}
    issues = result["issues"]
    if inside:
        first, last = inside[0], inside[-1]
        result.update(firstTick=first["sequence"], lastTick=last["sequence"],
                      startOffsetNs=first["beginNs"] - start, endOffsetNs=end - last["endNs"])
    boundaries = [start, *(tick["beginNs"] for tick in inside), end]
    if len(inside) < 2 or any(b - a > 2 * cadence for a, b in zip(boundaries, boundaries[1:])):
        issues.append("insufficient cadence coverage")
    if any(b["sequence"] != a["sequence"] + 1 for a, b in zip(inside, inside[1:])):
        issues.append("skipped sample tick")
    if mode == "xpc":
        before = [peer for peer in peers if peer["monotonicNs"] <= start]
        observed = before[-1:] + [peer for peer in peers if start < peer["monotonicNs"] <= end]
        if len({(peer["servicePID"], peer["incarnation"]) for peer in observed}) > 1:
            issues.append("service identity changed during window")

    for role in roles:
        by_identity = defaultdict(list)
        failures = []
        for tick in inside:
            row = tick[role]
            if row["status"] == "ok":
                require(tick["beginNs"] <= row["sampleBeginNs"] <= row["sampleEndNs"] <= tick["endNs"],
                        "sample timestamp outside tick")
                by_identity[identity(row)].append((tick["sequence"], row))
            else:
                failures.append({"tick": tick["sequence"], **row})
        complete = bool(inside) and len(by_identity) == 1 and not failures
        if not complete:
            issues.append(f"missing or changed {role} identity")
        segments = []
        for entries in by_identity.values():
            first_index, first_row = entries[0]
            last_index, last_row = entries[-1]
            peak_index, peak_row = max(entries, key=lambda entry: entry[1]["physicalFootprintBytes"])
            segments.append({
                "pid": first_row["pid"], "startTicks": first_row["startTicks"], "incarnation": first_row["incarnation"],
                "firstTick": first_index, "lastTick": last_index, "samples": len(entries),
                "startSampleNs": first_row["sampleBeginNs"], "endSampleNs": last_row["sampleEndNs"],
                "firstFootprintBytes": first_row["physicalFootprintBytes"],
                "sampledPeakFootprintBytes": peak_row["physicalFootprintBytes"], "peakTick": peak_index,
                "counterDeltas": delta(first_row, last_row, counters) if len(entries) >= 2 else None,
            })
        result["processes"][role] = {"status": "measured" if complete else "incomplete",
                                     "identities": segments, "missing": failures}
    if issues:
        return result

    def footprint(tick):
        return sum(tick[role]["physicalFootprintBytes"] for role in roles)

    peak = max(inside, key=footprint)
    deltas = [delta(first[role], last[role], counters) for role in roles]
    result.update(status="measured", aligned={
        "firstFootprintBytes": footprint(first), "sampledPeakFootprintBytes": footprint(peak),
        "peakTick": peak["sequence"], "peakSampleBeginNs": peak["beginNs"], "peakSampleEndNs": peak["endNs"],
        **{key: sum(row[key] for row in deltas) for key in counters},
    })
    return result


def summarize(launch, events, ticks, peer_samples, requests, traffic_issues, commands, profile):
    mode, launched = launch["mode"], launch["launchMonotonicNs"]
    fixture_url = loopback_url(launch["fixtureURL"])
    cadence = profile["cadenceMs"] * 1_000_000
    require(mode in ("in-process", "xpc") and launch["clock"] == CLOCK and nonnegative(launched),
            "incompatible launch clock or mode")
    sample_rows = (tick[role] for tick in ticks for role in ("app", "service"))
    cpu_counters, cpu_unit = cpu_format(chain(sample_rows, peer_samples))
    counters = (*cpu_counters, *WAKEUP_COUNTERS)
    by_kind = defaultdict(list)
    previous = launched
    for event in events:
        stamp = event["monotonicNs"]
        require(event["mode"] == mode and event["appPID"] == launch["appPID"]
                and nonnegative(stamp) and stamp >= previous, "event clock/order, application PID or mode mismatch")
        previous = stamp
        by_kind[event["event"]].append(event)
    peers = by_kind["peer"]
    disruptions = list(traffic_issues)
    if by_kind["error"]:
        disruptions.append("probe emitted error events")
    guards = by_kind["fixtureGuard"]
    if len(guards) == 1:
        verify_guard(guards[0], launch)
    else:
        disruptions.append("missing or duplicate fixtureGuard event")
    if not any(tick["app"]["status"] == "ok" for tick in ticks):
        disruptions.append("missing verified application samples")
    verified_peers = {
        (row["pid"], row["incarnation"]): row for row in peer_samples if row["status"] == "ok"
    }
    if mode == "in-process":
        require(not peers and not by_kind["ipc"], "in-process probe emitted service or IPC observations")
    else:
        require(peers, "no XPC peer was announced")
        for peer in peers:
            require(type(peer["servicePID"]) is int and peer["servicePID"] > 0 and peer["incarnation"],
                    "invalid XPC peer identity")
            if (peer["servicePID"], peer["incarnation"]) not in verified_peers:
                disruptions.append(f"unverified XPC peer {peer['servicePID']} / {peer['incarnation']}")

    result = {"schemaVersion": 1, "mode": mode, "clock": CLOCK, "cadenceMs": profile["cadenceMs"],
              "processCpuTimeUnit": cpu_unit,
              "fixtureURL": fixture_url, "actions": {}, "windows": {}, "excludedProcesses": EXCLUDED_PROCESSES,
              "ipc": {}, "metrics": [], "fixtureGuard": guards[0] if len(guards) == 1 else None,
              "appPID": launch["appPID"], "fixturePID": launch.get("fixturePID"), "issues": disruptions}

    def pair_row(scenario, step, metrics):
        result["metrics"].append({"scenario": scenario, "step": step, "metrics": metrics})

    def marks(scenario, kinds):
        observations = [[event for event in by_kind[kind] if event.get("scenario") == scenario] for kind in kinds]
        if any(len(group) != 1 for group in observations):
            disruptions.append(f"missing or duplicate {scenario} markers for {', '.join(kinds)}")
            return None
        times = [group[0]["monotonicNs"] for group in observations]
        require(times == sorted(times), f"markers out of order for {scenario}")
        return [group[0] for group in observations]

    intervals = []

    def collect_traffic(name, start, end, expected):
        intervals.append((name, start, end))
        measured = phase_traffic(requests, start, end)
        if measured["overlap"]:
            disruptions.append(f"HTTP overlaps {name} boundaries: {', '.join(measured['overlap'])}")
        if expected is not None and measured["httpRequestCount"] != expected:
            disruptions.append(f"{name} expected {expected} fixture requests, found {measured['httpRequestCount']}")
        return measured

    for action in profile["actions"]:
        name = action["scenario"]
        markers = marks(name, ("actionStart", "complete") if name in COMPLETION_ONLY else CHAIN)
        if markers is None:
            result["actions"][name] = {"status": "incomplete"}
            continue
        start, done = markers[0]["monotonicNs"], markers[-1]["monotonicNs"]
        useful = markers[1]["monotonicNs"] if len(markers) == 3 else None
        metrics = {"completeMs": (done - start) / 1e6}
        if useful is not None:
            metrics["usefulMs"] = (useful - start) / 1e6
        if name in ("startup", "dashboard", "refresh") and markers[1].get("rows") != 100:
            disruptions.append(f"{name} useful marker did not report 100 rows")
        if name == "firstPatch" and markers[-1].get("files") != 101:
            disruptions.append("firstPatch completion did not report all 101 files")
        if action.get("startup"):
            metrics["launchToUsefulMs"] = (useful - launched) / 1e6
            metrics["launchToCompleteMs"] = (done - launched) / 1e6
        recovery = action.get("recovery")
        cause = launched if action.get("startup") else start
        signal_records = [row for row in commands if row.get("restart") == name]
        if recovery == "restart":
            if (len(signal_records) == 1 and signal_records[0].get("oldProcessExited") is True
                    and signal_records[0].get("signal") == signal.SIGKILL):
                cause = signal_records[0]["monotonicNs"]
                require(cause <= start, "helper loss follows recovery action start")
                metrics["lossToUsefulMs"] = (useful - cause) / 1e6
            else:
                disruptions.append(f"{name} missing verified helper termination")
        measured = collect_traffic(name, cause, done, action.get("httpRequests"))
        metrics.update({key: measured[key] for key in ("httpRequestCount", "decodedResponseBytes")})
        observation = {"status": "measured", "startNs": start, "usefulNs": useful, "completeNs": done,
                       "traffic": measured}
        if recovery:
            prior = [peer for peer in peers if peer["monotonicNs"] < cause]
            during = [peer for peer in peers if cause <= peer["monotonicNs"] <= useful]
            old = prior[-1].copy() if prior else None
            new = during[-1].copy() if during else None
            for peer in (old, new):
                if peer:
                    sample = verified_peers.get((peer["servicePID"], peer["incarnation"]))
                    peer["startTicks"] = sample["startTicks"] if sample else None
            observation["recovery"] = {"kind": recovery, "causeNs": cause, "oldPeer": old, "newPeer": new,
                                       "route": markers[-1].get("route") or markers[1].get("route")}
            if not old or not new:
                disruptions.append(f"{name} missing pre-loss or recovered peer")
            else:
                same_pid = old["servicePID"] == new["servicePID"]
                same_incarnation = old["incarnation"] == new["incarnation"]
                if recovery == "quiet" and (not same_pid or not same_incarnation or measured["httpRequestCount"]
                                             or old["connectionID"] == new["connectionID"]):
                    disruptions.append(f"{name} did not reconnect to the same peer with zero HTTP")
                if recovery == "restart" and (same_pid or same_incarnation or not signal_records
                        or signal_records[0]["pid"] != old["servicePID"]
                        or signal_records[0]["startTicks"] != old["startTicks"]):
                    disruptions.append(f"{name} did not replace the terminated PID and service incarnation")
        result["actions"][name] = observation
        pair_row(name, "action", metrics)

    for window in profile.get("windows", []):
        name = window["name"]
        markers = marks(name, ("windowBegin", "windowEnd"))
        if markers is None:
            result["windows"][name] = {"status": "incomplete"}
            continue
        start, end = (marker["monotonicNs"] for marker in markers)
        measured = resources(ticks, peers, start, end, cadence, mode, counters)
        measured.update(startNs=start, endNs=end, durationNs=end - start)
        if not 0 <= end - start - window["durationMs"] * 1_000_000 <= cadence:
            disruptions.append(f"{name} window duration differs from the profile by more than one sample interval")
        measured["traffic"] = collect_traffic(name, start, end, window.get("httpRequests"))
        result["windows"][name] = measured
        if measured["status"] == "measured":
            pair_row(name, "window", {"durationMs": (end - start) / 1e6,
                                      **{key: measured["aligned"][key] for key in
                                         (*counters, "firstFootprintBytes", "sampledPeakFootprintBytes")}})
        else:
            disruptions.append(f"incomplete resource window {name}")

    groups = defaultdict(lambda: {direction: {"messages": 0, "encodedBytes": 0, "operations": {}}
                                 for direction in DIRECTIONS})
    for row in by_kind["ipc"]:
        direction, size, operation = row["direction"], row["bytes"], row["operation"]
        require(direction in DIRECTIONS and nonnegative(size) and operation, "invalid IPC observation")
        # Actions precede windows in intervals so nested IPC is attributed once.
        phase = next((name for name, start, end in intervals if start <= row["monotonicNs"] <= end), "outside")
        totals = groups[phase][direction]
        totals["messages"] += 1
        totals["encodedBytes"] += size
        entry = totals["operations"].setdefault(operation, {"messages": 0, "encodedBytes": 0})
        entry["messages"] += 1
        entry["encodedBytes"] += size
    if mode == "xpc" and not groups:
        disruptions.append("no encoded XPC observations")
    result["ipc"] = {"status": "inapplicable" if mode == "in-process" else "measured" if groups else "missing",
                     "boundary": "encoded app/service payload; excludes NSXPC and Mach framing", "phases": dict(groups)}
    if profile.get("pairIPC"):
        for phase in sorted(groups):
            metrics = {f"{direction}{key[0].upper()}{key[1:]}": value
                       for direction in DIRECTIONS for key, value in groups[phase][direction].items() if key != "operations"}
            pair_row(phase, "ipc", metrics)
    result["unplannedHTTP"] = [row for row in requests if not row["control"] and
                               not any(start <= row["monotonicNs"] <= end for _, start, end in intervals)]
    if result["unplannedHTTP"]:
        disruptions.append("fixture HTTP outside declared action/window intervals")
    return result
