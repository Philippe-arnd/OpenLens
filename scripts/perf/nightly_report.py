#!/usr/bin/env python3
"""Check the nightly benchmark, and compare main with the last release (#314,
#1183).

Usage: nightly_report.py <tonight-dir> <earlier-dir>

<tonight-dir> holds perf.json (nightly.py) and, when the board was measured at
4 M events, scale.json (perf-scale-cap.sh), at any depth. <earlier-dir> holds
one such folder per earlier run on main, named after the run's id.

Prints a Markdown report with three parts:

- **Alarms** (D-317). Each has a level that no good night has crossed, tighter
  than what OpenLens promises. A failed request, or a value that is missing,
  fails the run at once. A timing, or the memory, fails it when the run before
  missed the same level too: one night alone says as much about the machine
  as about the code (#896).
- **Beside the last release** (D-318): both ran in turn on this machine, so
  what differs is the code. It only warns: on
  some nights the same binary differs from itself by more (D-318).
- **The last runs**, as facts: nothing is concluded from one night to another,
  since the machine changes between them.

Exit 0: no alarm. Exit 3: an alarm. Anything else: the report itself failed.
"""
import json
import os
import pathlib
import statistics
import sys

ALARM = 3


def get(d, *path):
    for k in path:
        d = d.get(k) if isinstance(d, dict) else None
    return d if isinstance(d, (int, float)) and not isinstance(d, bool) else None


def median(values):
    known = [v for v in values if v is not None]
    return statistics.median(known) if known else None


def of(side, *path):
    """What the turns of one side read, in order."""
    return lambda run: [get(t, *path) for t in run["perf"].get("turns", []) if t["side"] == side]


def main_median(*path):
    return lambda run: median(of("main", *path)(run))


def failures(part):
    def read(run):
        found = of("main", part, "failed_requests")(run)
        return None if not found or None in found else sum(found)
    return read


def scale(read):
    return lambda run: read(run["scale"]) if run["scale"] else None


def default_board(d):
    ms = median(d.get("default_board_ms") or [])
    return None if ms is None else ms / 1000


def filtered_board(d):
    return get(d, "board_role_filter_cold_s")


def ratio(d):
    default, filtered = default_board(d), filtered_board(d)
    return filtered / default if default and filtered is not None else None


INGESTION, PAGES = ("ingest", "events_per_sec"), ("with_board", "board", "pages")
P99_BOARDS = ("with_board", "latency_ms", "p99")

# The promise: every page is held to it, and the board has an alarm below it.
MEMORY_MB = 900

# (what, how to read it, higher is better, alarm, promise, unit, fails at once)
PERF = [
    ("Ingestion", main_median(*INGESTION), True, 60_000, 20_000, "events/s", False),
    ("`/capture` p99 while boards are read", main_median(*P99_BOARDS), False, 50, 50, "ms", False),
    ("Failed requests", failures("ingest"), False, 0, 0, "", True),
    ("Failed requests while boards are read", failures("with_board"), False, 0, 0, "", True),
]
SCALE = [
    ("4 M events: default board, median of three", scale(default_board), False, 4, 8, "s", False),
    ("4 M events: peak memory, default board", scale(lambda d: get(d, "peak_rss_mb_max")), False, 400, MEMORY_MB, "MB", False),
]
# Nothing fails for these. The ratio warns above its level: it was read on
# boards that computed everything, and D-263 changed what the default board
# computes. The 3 s are a goal, met on 8 nights of 24 in December 2026.
RATIO = 1.0
GOAL_S = 3

# (what, path in a turn, factor, unit, how much worse is a warning)
BESIDE = [
    ("Ingestion", INGESTION, 1, "events/s", 0.10),
    ("Pages served", PAGES, 1, "", 0.15),
    ("Board page, p50", ("with_board", "board", "us", "p50"), 1e-3, "ms", None),
    ("`/capture` p99", ("ingest", "latency_ms", "p99"), 1, "ms", None),
    ("`/capture` p99 while boards are read", P99_BOARDS, 1, "ms", None),
]


def shown(v, unit=""):
    if v is None:
        return "not measured"
    number = f"{v:,.0f}" if v == int(v) or abs(v) >= 100 else f"{v:.3g}"
    return f"{number} {unit}".rstrip()


def percent(v):
    return "" if v is None else f"{v * 100:+.1f} %"


def warn(text):
    print(f"::warning::{text}", file=sys.stderr)


def read_run(folder, name):
    """The run in `folder`; none without a perf.json."""
    found = {}
    for part in ("perf", "scale"):
        file = next(iter(sorted(folder.rglob(f"{part}.json"))), None)
        try:
            found[part] = json.loads(file.read_text()) if file else None
        except (OSError, ValueError):
            found[part] = None
    # The levels at scale are those of one profile.
    if found["scale"] and found["scale"].get("profile") != "realistic":
        found["scale"] = None
    return {"id": name, **found} if found["perf"] else None


def alarms(tonight, earlier):
    print("### Alarms\n")
    print("| | Tonight | Alarm | Promise | |\n| --- | ---: | ---: | ---: | --- |")
    failed, once = [], []
    for what, read, higher, alarm, promise, unit, at_once in PERF + (SCALE if tonight["scale"] else []):
        def met(v):
            return v >= alarm if higher else v <= alarm

        now, sign = read(tonight), "≥ " if higher else "≤ " if alarm else ""
        ok = now is not None and met(now)
        print(f"| {what} | {shown(now, unit)} | {sign}{shown(alarm, unit)} | {sign}{shown(promise, unit)} | {'✅' if ok else '❌'} |")
        if ok:
            continue
        before = next((v for run in earlier if (v := read(run)) is not None), None)
        if now is None or at_once or (before is not None and not met(before)):
            failed.append(what)
        else:
            once.append(what)
    if tonight["scale"]:
        r, filtered = ratio(tonight["scale"]), filtered_board(tonight["scale"])
        over = r is not None and r > RATIO
        print(f"| 4 M events: filtered board, against the default one | {'not measured' if r is None else f'{r:.2f} times'} | warns above {RATIO:g} | | {'⚠️' if over else ''} |")
        print(f"| 4 M events: filtered board | {shown(filtered, 's')} | | goal: ≤ {GOAL_S} s | |")
        if over:
            warn(f"4 M events: the filtered board takes {r:.2f} times the default one")
        if "pages" in tonight["scale"]:
            peak = get(tonight["scale"], "pages_peak_rss_mb")
            over = peak is None or peak > MEMORY_MB
            print(f"| 4 M events: peak memory, every page read in turn | {shown(peak, 'MB')} | warns above {MEMORY_MB} MB | ≤ {MEMORY_MB} MB | {'⚠️' if over else ''} |")
            if over:
                warn("4 M events: " + ("the server died while its pages were read" if peak is None else f"reading every page took {peak:,} MB, more than the {MEMORY_MB} MB promised"))
    else:
        print("\nThe board at 4 M events was not measured in this run.")
    if failed:
        print("\n**Alarm:** " + ", ".join(failed))
    if once:
        print("\n**Missed tonight only**, an alarm if the next run misses it too: " + ", ".join(once))
        warn("missed tonight only: " + ", ".join(once))
    return bool(failed)


def against(run, path):
    """How much main differs from the release, as a share of the release."""
    release, main_ = (median(of(side, *path)(run)) for side in ("release", "main"))
    return None if not release or main_ is None or run["perf"].get("release_error") else (main_ - release) / release


def beside(run):
    perf = run["perf"]
    same = perf.get("same_binary")
    name = "the same binary" if same else perf.get("release")
    print(f"\n### Beside {name or 'the last release'}\n")
    if perf.get("release_error"):
        print(f"No comparison: {name} was not measured ({perf['release_error']}).")
        return
    if not of("release", *INGESTION)(run):
        print("No comparison: there was no build of the last release.")
        return
    print(f"In turn on this machine, {perf['turn_seconds']} s each: the median of three turns, then the lowest and the highest.\n")
    print(f"| | {'main, first' if same else name} | {'main, second' if same else 'main'} | Difference | Warns at | |\n| --- | ---: | ---: | ---: | ---: | --- |")
    for what, path, factor, unit, level in BESIDE:
        cells = []
        for side in ("release", "main"):
            known = [v * factor for v in of(side, *path)(run) if v is not None]
            cells.append(f"{shown(median(known), unit)} ({shown(min(known))} to {shown(max(known))})" if known else "not measured")
        change = against(run, path)
        bad = level is not None and change is not None and change < -level
        limit = "" if level is None else f"-{level * 100:.0f} %"
        print(f"| {what} | {cells[0]} | {cells[1]} | {percent(change)} | {limit} | {'⚠️' if bad else ''} |")
        if bad:
            warn(f"{what.lower()}: {percent(change)} beside {name}, on the same machine")
    print("\nIt only warns: on some nights the same binary differs from itself by more than these levels (D-318). Look at it when the next nights say the same.")
    refused = sum(v or 0 for part in ("ingest", "with_board") for v in of("release", part, "failed_requests")(run))
    if refused:
        print(f"\n{refused} requests failed on the side of {name}.")


def last_runs(tonight, earlier):
    series = tonight["perf"].get("series")
    runs = [r for r in earlier if r["perf"].get("series") == series]
    print("\n### The last runs on main\n")
    if len(runs) < len(earlier) or not runs:
        print("**A new series starts here:** the load now sends errors too, and a value is the median of three turns of 20 s. Earlier nights read other numbers for the same code, and are left out.\n")
    repo = f"{os.environ.get('GITHUB_SERVER_URL', 'https://github.com')}/{os.environ.get('GITHUB_REPOSITORY', '')}"
    print("| Night | Commit | Processor | Ingestion | Pages served | Beside | Ingestion | Pages served | 4 M: filtered / default |")
    print("| --- | --- | --- | ---: | ---: | --- | ---: | ---: | ---: |")
    for run in [tonight, *runs]:
        perf, r = run["perf"], ratio(run["scale"]) if run["scale"] else None
        night = "tonight" if run is tonight else f"[{perf.get('date')}]({repo}/actions/runs/{run['id']})"
        name = "itself" if perf.get("same_binary") else perf.get("release") or ""
        print(
            f"| {night} | {(perf.get('sha') or '')[:7]} | {perf.get('processor') or 'unknown'} | {shown(main_median(*INGESTION)(run))} | {shown(main_median(*PAGES)(run))} "
            f"| {name} | {percent(against(run, INGESTION))} | {percent(against(run, PAGES))} | {'' if r is None else f'{r:.2f}'} |"
        )
    noise = [r for r in [tonight, *runs] if r["perf"].get("same_binary")]
    if noise:
        worst = [max((abs(d) for r in noise if (d := against(r, path)) is not None), default=None) for path in (INGESTION, PAGES)]
        print(
            f"\nThe same binary on both sides, {len(noise)} of the 7 runs that #1183 asks for: they differ by "
            f"{'?' if worst[0] is None else f'{worst[0] * 100:.1f}'} % at most for ingestion (it warns at 10 %), "
            f"and {'?' if worst[1] is None else f'{worst[1] * 100:.1f}'} % for the pages served (15 %)."
        )


def main():
    tonight = read_run(pathlib.Path(sys.argv[1]), "tonight")
    print("## Nightly benchmark\n")
    if tonight is None:
        print("**Alarm:** ingestion and the board were not measured, see the job *ingestion and board*.")
        return ALARM
    # Run ids grow with time: newest first.
    folders = [f for f in pathlib.Path(sys.argv[2]).glob("*") if f.name.isdigit()]
    earlier = [run for f in sorted(folders, key=lambda f: -int(f.name)) if (run := read_run(f, f.name))]
    perf = tonight["perf"]
    print(f"On {perf.get('processor') or 'an unknown processor'}, {perf.get('threads')} threads.\n")
    alarm = alarms(tonight, earlier)
    beside(tonight)
    last_runs(tonight, earlier)
    return ALARM if alarm else 0


if __name__ == "__main__":
    sys.exit(main())
