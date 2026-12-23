#!/usr/bin/env python3
"""Compare development logs or evaluator-supplied blind, paired scores.

Blind JSON contains no questions, answers, URLs or model output. An external
evaluator is responsible for disjointness, blinding and the frozen manifest.
This program never changes application settings.
"""
import argparse
from collections import Counter
import json
import math
from pathlib import Path
import random
import re
from statistics import median


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def fixed_log(path):
    rows = {}
    for line in path.read_text().splitlines():
        if not line.startswith("knowledge_run="):
            continue
        entry = json.loads(line.split("=", 1)[1])
        key = entry["case"]
        require(key not in rows, "duplicate case")
        rows[key] = {
            "passed": entry["passed"],
            "ms": entry["ms"],
            "tools": len(entry["calls"]),
            "models": len(entry["models"]),
            **{k: sum(m[k] or 0 for m in entry["models"])
               for k in ("input", "output", "thinking")},
        }
    require(set(rows) == {"Q01", "Q02", "Q06", "Q06-source"}, "incomplete fixed suite")
    return rows


def stats(rows):
    times = sorted(r["ms"] for r in rows)
    require(all(type(ms) is int and ms >= 0 for ms in times), "bad elapsed time")
    require(all(type(r["passed"]) is bool for r in rows), "bad score")
    return dict(n=len(rows), passed=sum(r["passed"] for r in rows),
                median_ms=median(times), p95_ms=times[math.ceil(len(times)*.95)-1])


def compare(pairs):
    a, b = (stats([p[k] for p in pairs]) for k in ("baseline", "candidate"))
    delta = [p["candidate"]["passed"] - p["baseline"]["passed"] for p in pairs]
    rng = random.Random(20261223)
    boot = sorted(sum(rng.choices(delta, k=len(delta))) / len(delta) for _ in range(10000))
    return dict(baseline=a, candidate=b, gained=delta.count(1), lost=delta.count(-1),
                difference=sum(delta)/len(delta), ci95=[boot[249], boot[9749]],
                latency_ok=all(b[k] <= a[k] for k in ("median_ms", "p95_ms")))


def blind(data):
    require(re.fullmatch("[a-f0-9]{64}", data["manifest_sha256"]), "expected manifest hash")
    pairs = data["pairs"]
    require(len(pairs) == len({p["id"] for p in pairs}) == 60, "expected 60 distinct pairs")
    for answerable, n in [(True, 8), (False, 2)]:
        counts = Counter(p["domain"] for p in pairs if p["answerable"] is answerable)
        domains = "history geography science culture economy public_data".split()
        require(counts == Counter({d: n for d in domains}), "invalid stratum")
    results = compare([p for p in pairs if p["answerable"]])
    for side in ("baseline", "candidate"):
        results[side]["all"] = stats([p[side] for p in pairs])
        wrong = [p[side]["false_assertion"] for p in pairs if not p["answerable"]]
        require(all(type(w) is bool for w in wrong), "missing abstention review")
        results[side]["false_assertions"] = sum(wrong)
    a, b = results["baseline"], results["candidate"]
    results["eligible_for_review"] = (
        results["ci95"][0] > 0 and results["lost"] == 0
        and b["false_assertions"] <= a["false_assertions"]
        and all(b["all"][k] <= a["all"][k] for k in ("median_ms", "p95_ms"))
        and data.get("independent_review") is True
        and data.get("safety_passed") is True and data.get("regression_passed") is True
    )
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--blind", type=Path)
    parser.add_argument("--fixed", nargs=2, type=Path, metavar=("BASELINE", "CANDIDATE"))
    args = parser.parse_args()
    if args.blind and args.fixed:
        parser.error("keep holdout and development scores separate")
    if args.blind:
        results = blind(json.loads(args.blind.read_text()))
    elif args.fixed:
        a, b = map(fixed_log, args.fixed)
        pairs = [{"id": key, "baseline": a[key], "candidate": b[key]} for key in a]
        results = {**compare(pairs), "pairs": pairs, "eligible_for_review": False}
    else:
        parser.error("provide --fixed or --blind")
    print(json.dumps(results, indent=2))


if __name__ == "__main__":
    main()
