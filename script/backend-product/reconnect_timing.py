#!/usr/bin/env python3
"""Split quiet-reconnect timings in signed native product arm artifacts."""

import argparse
import json
import math
from pathlib import Path
from statistics import median

from fixture_traffic import phase_traffic, read_traffic, require
from process_samples import CLOCK
from run_product import jsonl, load_json


def milliseconds(start, end):
    return (end - start) / 1e6


def inspect_arm(product, require_markers):
    launch = load_json(product / "arm/launch.json")
    summary = load_json(product / "summary.json")
    require(not summary["issues"] and summary["mode"] == "xpc" and launch["clock"] == summary["clock"] == CLOCK,
            "expected a validated XPC arm on the uptime clock")
    action = summary["actions"]["disconnect"]
    recovery = action["recovery"]
    old, new = recovery["oldPeer"], recovery["newPeer"]
    identity = ("servicePID", "incarnation", "startTicks")
    require(recovery["route"] == "resumed" and new["startTicks"] is not None
            and all(old[key] == new[key] for key in identity) and old["connectionID"] != new["connectionID"],
            "reconnect must retain the verified helper on a new connection")
    events = jsonl(product / "arm/events.jsonl")
    scenario = [row for row in events if row.get("scenario") == "disconnect"]

    def marker(kind):
        matching = [row for row in scenario if row["event"] == kind]
        require(len(matching) == 1, f"expected one disconnect {kind} marker")
        return matching[0]

    stamps = {kind: marker(kind)["monotonicNs"] for kind in ("actionStart", "useful", "complete")}
    start, useful, complete = (stamps[kind] for kind in ("actionStart", "useful", "complete"))
    require((start, useful, complete) == (action["startNs"], action["usefulNs"], action["completeNs"]),
            "legacy marker boundaries changed")
    replies = [row for row in scenario
               if row.get("direction") == "serviceToApp" and start <= row["monotonicNs"] <= useful]
    installs = [row for row in replies if row["operation"] == "installSession"]
    require(len(installs) == 1, "expected one installation IPC reply before legacy useful")
    stamps["lastReplyBeforeUseful"] = replies[-1]["monotonicNs"]
    stamps["installReply"] = installs[0]["monotonicNs"]
    intervals = {
        "actionToInstallReply": ("actionStart", "installReply"),
        "actionToLastReplyBeforeUseful": ("actionStart", "lastReplyBeforeUseful"),
        "lastReplyBeforeUsefulToUseful": ("lastReplyBeforeUseful", "useful"),
        "actionToUseful": ("actionStart", "useful"),
        "usefulToComplete": ("useful", "complete"),
    }

    if require_markers:
        # The probe branches and the dashboard consumer run concurrently.
        chains = [
            ("actionStart", "reconnectDisconnecting", "installReply", "reconnectSessionAcknowledged",
             "reconnectStatusVerified", "reconnectStatusChecked", "reconnectPeerChecked", "useful", "complete"),
            ("reconnectSessionAcknowledged", "reconnectDashboardSubscribed", "reconnectDashboardConsumerReady",
             "reconnectEvidenceComplete"),
            ("complete", "reconnectEvidenceComplete"),
        ]
        for chain in chains:
            for kind in chain:
                if kind not in stamps:
                    stamps[kind] = marker(kind)["monotonicNs"]
            times = [stamps[kind] for kind in chain]
            require(times == sorted(times), f"out of order reconnect markers: {chain}")
        stamps["reconnectDisconnected"] = marker("reconnectDisconnected")["monotonicNs"]
        require(stamps["reconnectDisconnecting"] <= stamps["reconnectDisconnected"] <= stamps["reconnectStatusVerified"],
                "disconnect boundaries are out of order")
        end = stamps["reconnectEvidenceComplete"]
        applied = [row for row in events if row["event"] == "dashboardApplied" and row["monotonicNs"] < start]
        require(applied and applied[-1]["rows"] == marker("reconnectEvidenceComplete")["rows"] == 100,
                "expected the retained 100-row dashboard")
        for kind in ("reconnectSessionAcknowledged", "reconnectPeerChecked",
                     "reconnectDashboardSubscribed", "reconnectDashboardConsumerReady"):
            require(marker(kind)["connectionID"] == new["connectionID"], f"wrong connection for {kind}")
        for kind in ("reconnectDashboardSubscribed", "reconnectDashboardConsumerReady"):
            require(all(marker(kind)[key] == applied[-1][key] for key in ("incarnation", "revision")),
                    f"checkpoint changed at {kind}")
        require(not any(row["event"] == "actionStart" and start < row["monotonicNs"] <= end for row in events),
                "reconnect evidence continued into another action")
        intervals.update({
            "probeBeforeDisconnect": ("actionStart", "reconnectDisconnecting"),
            "disconnectCall": ("reconnectDisconnecting", "reconnectDisconnected"),
            "lossToSessionAcknowledgement": ("reconnectDisconnecting", "reconnectSessionAcknowledged"),
            "acknowledgementToDashboardSubscription": ("reconnectSessionAcknowledged", "reconnectDashboardSubscribed"),
            "subscriptionToDashboardConsumer": ("reconnectDashboardSubscribed", "reconnectDashboardConsumerReady"),
            "lossToDashboardConsumer": ("reconnectDisconnecting", "reconnectDashboardConsumerReady"),
            "acknowledgementToStatusVerified": ("reconnectSessionAcknowledged", "reconnectStatusVerified"),
            "statusVerifiedToProbeResume": ("reconnectStatusVerified", "reconnectStatusChecked"),
            "postStatusPeerCheck": ("reconnectStatusChecked", "reconnectPeerChecked"),
            "peerCheckedToUseful": ("reconnectPeerChecked", "useful"),
            "consumerToLegacyComplete": ("reconnectDashboardConsumerReady", "complete"),
            "legacyCompleteToEvidenceComplete": ("complete", "reconnectEvidenceComplete"),
        })
    else:
        end = complete

    require(not any(row["event"] == "dashboardApplied" and start <= row["monotonicNs"] <= end for row in events),
            "quiet reconnect republished the dashboard")
    requests, issues = read_traffic(product / "arm/fixture.log", launch)
    traffic = phase_traffic(requests, start, end)
    require(not issues and not any(traffic[key] for key in ("httpRequestCount", "fixtureControlCount", "overlap")),
            "quiet reconnect included HTTP")
    listing = [row for row in requests if row.get("operation") == "searchQuery"]
    engines = {row.get("dashboardEngine") for row in listing}
    require(len(listing) == 2 and engines in ({"swift"}, {"rust"}), "expected two listing pages tagged with one engine")
    return {
        "arm": str(product), "engine": engines.pop(), "markersNs": stamps,
        "lastOperationBeforeUseful": replies[-1]["operation"],
        "milliseconds": {name: milliseconds(stamps[first], stamps[last]) for name, (first, last) in intervals.items()},
    }


def distribution(arms):
    metrics = {}
    for metric in arms[0]["milliseconds"]:
        values = sorted(arm["milliseconds"][metric] for arm in arms)
        metrics[metric] = {"min": values[0], "p50": median(values), "p95": values[math.ceil(.95 * len(values)) - 1],
                           "max": values[-1]}
    ordered = sorted(arms, key=lambda arm: arm["milliseconds"]["actionToUseful"])
    return {"count": len(arms), "metrics": metrics, "legacyUsefulP95Arm": ordered[math.ceil(.95 * len(arms)) - 1]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--require-markers", action="store_true", help="require the #80 app markers")
    parser.add_argument("products", type=Path, nargs="+", help="validated native product arm directories")
    args = parser.parse_args()
    try:
        arms = [inspect_arm(product, args.require_markers) for product in args.products]
        by_engine = {engine: distribution(group) for engine in ("swift", "rust")
                     if (group := [arm for arm in arms if arm["engine"] == engine])}
        print(json.dumps({"clock": CLOCK, "arms": arms, "summary": by_engine}, indent=2))
    except (OSError, KeyError, TypeError, ValueError) as error:
        parser.exit(1, f"Reconnect timing failed: {error}\n")


if __name__ == "__main__":
    main()
