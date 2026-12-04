#!/usr/bin/env python3
"""Check the nightly board at scale against the footprint targets (D-097).

Usage: scale_targets.py <scale.json>

The nightly `scale` job measures 4 M events (realistic profile) under a
1 GiB cap, the case the targets in docs/benchmarks.md promise. Until now
nothing compared it with them, so a board computed in 8 s passed (#748).
This step only warns, with a Markdown table for the job summary: it fails
nothing until the board meets the targets again (#748), after which it
can become a check.

Always exits 0. Prints the table on stdout and one `::warning::` line per
missed target on stderr.
"""
import json
import pathlib
import sys

# (label, key in scale.json, scale to the target's unit, target, unit)
TARGETS = [
    ("Board computed, p50", "board_compute_ms_p50", 1 / 1000, 4.0, "s"),
    ("One filtered board", "board_role_filter_cold_s", 1, 3.0, "s"),
    ("Peak memory", "peak_rss_mb_max", 1, 900, "MB"),
]


def main() -> int:
    try:
        d = json.loads(pathlib.Path(sys.argv[1]).read_text())
    except (OSError, ValueError, IndexError) as e:
        print(f"::warning::scale targets: no readable scale.json ({e})", file=sys.stderr)
        return 0
    print("### Footprint targets at scale (D-097), warning only\n")
    print("| Target | Measured | Limit | |\n| --- | ---: | ---: | --- |")
    for label, key, factor, limit, unit in TARGETS:
        raw = d.get(key)
        if not isinstance(raw, (int, float)):
            print(f"| {label} | missing | ≤ {limit:g} {unit} | ⚠️ |")
            continue
        now = raw * factor
        ok = now <= limit
        print(f"| {label} | {now:.3g} {unit} | ≤ {limit:g} {unit} | {'✅' if ok else '⚠️'} |")
        if not ok:
            print(f"::warning::scale: {label} {now:.3g} {unit}, target ≤ {limit:g} {unit} (#748)", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
