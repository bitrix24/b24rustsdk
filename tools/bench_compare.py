#!/usr/bin/env python3
"""Compare two tools/bench.sh result files.

    tools/bench_compare.py BASE.jsonl NEW.jsonl

Prints, per bench, the medians, the relative median change, and allocations
per iteration in both runs. Allocation counts of CPU benches are
deterministic; treat timing changes below the noise level of the bench as noise.
"""
import json
import sys


def load(path):
    with open(path) as f:
        return {r["name"]: r for r in map(json.loads, filter(str.strip, f))}


def fmt(ns):
    for unit, scale in (("s", 1e9), ("ms", 1e6), ("us", 1e3)):
        if ns >= scale:
            return f"{ns / scale:.3f} {unit}"
    return f"{ns:.1f} ns"


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    base, new = load(sys.argv[1]), load(sys.argv[2])
    print(f"{'bench':<46} {'base median':>12} {'new median':>12} {'delta':>8} {'allocs base':>12} {'allocs new':>12}")
    for name in list(base) + [n for n in new if n not in base]:
        a, b = base.get(name), new.get(name)
        if not a or not b:
            print(f"{name:<46} {'missing in ' + ('new' if a else 'base'):>12}")
            continue
        delta = (b["median_ns"] - a["median_ns"]) / a["median_ns"] * 100 if a["median_ns"] else 0.0
        print(
            f"{name:<46} {fmt(a['median_ns']):>12} {fmt(b['median_ns']):>12} {delta:>+7.1f}% "
            f"{a['allocs']:>12.1f} {b['allocs']:>12.1f}"
        )


if __name__ == "__main__":
    main()
