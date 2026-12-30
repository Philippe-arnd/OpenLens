#!/usr/bin/env python3
"""The largest app a small server holds (#1193), from the weekly runs.

Usage: small_server_report.py <dir>   (holds one small-server.json per size,
written by small_server.py, at any depth)

Environment: SIZES, the sizes asked for, comma-separated: one without a
result is said, not left out.

Prints Markdown: one line first, the largest size held, then every size
beside its targets. A size is held when it meets all of them, and so does
every smaller size. Judge it on several weeks, never on one run: the
machines are shared.

Always exits 0, and prints one `::warning::` per size not held on stderr.
"""
import json
import os
import pathlib
import sys


def get(d, *path):
    for k in path:
        d = d.get(k) if isinstance(d, dict) else None
    return d


def page(name):
    return lambda d: "failed" if get(d, "steps", name, "ok") is False else get(d, "steps", name, "s")


def first(name):
    """Until the page came, with or without the part it does not wait for."""
    return lambda d: get(d, "steps", name, "first_s") or page(name)(d)


def traffic(*path):
    return lambda d: get(d, "steps", "traffic", *path)


def opened(d):
    failed = traffic("board_loads_failed")(d)
    if failed:
        return f"failed {failed} of {traffic('board_loads')(d)} times"
    return traffic("board_open_s", "p95")(d)


def age(d):
    p95 = traffic("board_age_s", "p95")(d)
    return "never computed" if p95 is None and traffic()(d) else p95


def peak(d):
    if any(death["out_of_memory"] for death in d["died"]):
        return "killed"
    return max((v for v in d["peak_rss_mb"].values() if v), default=None)


# (label, how to read it, limit, unit): the targets of #1193.
TARGETS = [
    ("Events lost", traffic("lost"), 0, ""),
    ("Peak memory", peak, 900, "MB"),
    ("Default board, opened (p95)", opened, 1, "s"),
    ("Age of the live numbers (p95)", age, 60, "s"),
    ("Filtered board, computed", page("filtered board"), 15, "s"),
    ("Retention page", page("retention"), 8, "s"),
    ("Releases page, compared", page("releases"), 8, "s"),
    ("`/capture` p99, a board open", traffic("capture_ms", "p99"), 50, "ms"),
    ("Processor, a board open", traffic("cpu_percent"), 50, "%"),
]


def disk_per_event(*folders):
    def read(d):
        rows, sizes = get(d, "disk", "events", "rows"), get(d, "disk", "folders") or {}
        if not rows:
            return None
        kept = folders or [f for f in sizes if f != "backups"]
        return sum(sizes.get(f, 0) for f in kept) / rows
    return read


# Numbers with no target. The app is about the size asked for: a small one
# holds more events, since the profile samples only the busy ones.
ALSO = [
    ("Events in the app", lambda d: get(d, "generator", "events"), ""),
    ("People a day", lambda d: get(d, "generator", "persona", "daily_users"), ""),
    ("Start-up work", lambda d: get(d, "steps", "start-up", "s"), "s"),
    ("Default board, another time zone, computed", page("board in another zone"), "s"),
    ("Page of a feature", page("page of a feature"), "s"),
    ("Releases page, its list", first("releases"), "s"),
    ("The newest releases compared, one pass", page("release counts"), "s"),
    ("Open board, one computation (median)", lambda d: scaled(traffic("board_compute_ms", "p50")(d), 1000), "s"),
    ("Open board, computed", traffic("boards_computed"), "times"),
    ("Age of the live numbers, worst", traffic("board_age_s", "max"), "s"),
    ("`/capture`, worst", traffic("capture_ms", "max"), "ms"),
    ("Time short of processor, a board open", traffic("cpu_short_percent"), "%"),
    ("Time the server waited for the disk, a board open", traffic("disk", "server_waited_percent"), "%"),
    ("Slow writes the server logged (0.5 s or more)", traffic("disk", "slow_writes"), "times"),
    ("Slow writes the server logged, worst", traffic("disk", "slow_write_max_ms"), "ms"),
    ("The machine's disk, one small write synced (p99)", traffic("disk", "sync_ms", "p99"), "ms"),
    ("The machine's disk, one small write synced, worst", traffic("disk", "sync_ms", "max"), "ms"),
    ("Disk, events", disk_per_event("events"), "bytes per event"),
    ("Disk, daily tables", disk_per_event("rollups"), "bytes per event"),
    ("Disk, everything", disk_per_event(), "bytes per event"),
]


def scaled(v, by):
    return None if v is None else v / by


def shown(v, unit):
    if v is None:
        return "not measured"
    if isinstance(v, str):
        return v
    number = f"{v:,.0f}" if v == int(v) or abs(v) >= 100 else f"{v:.3g}"
    return f"{number} {unit}".rstrip()


def table_size(tables, name):
    size, total = tables.get(name, 0), sum(tables.values())
    return f"{size / 1e6:,.1f} MB ({100 * size / total:.0f} %)" if total else "not measured"


def met(v, limit):
    return isinstance(v, (int, float)) and v <= limit


def limits_applied(d):
    """The server saw the limits it was given: without them the numbers are
    those of a larger machine."""
    return get(d, "seen", "cpus") == d["cpus"] and get(d, "seen", "memory_mib") == 1024


def misses(d):
    if d is None or not (d["steps"] or d["died"]):
        return ["no result"]
    out = [] if limits_applied(d) else ["its limits did not apply"]
    for death in d["died"]:
        cause = "out of memory" if death["out_of_memory"] else "stopped by itself"
        out.append(f"the server died ({death['during']}, after {death['after_s']} s, {cause})")
    for label, read, limit, unit in TARGETS:
        v = read(d)
        # A death says why a number is missing.
        if not met(v, limit) and not (d["died"] and v in (None, "killed")):
            out.append(f"{label.lower() if label[0] != '`' else label} {shown(v, unit)}")
    return out


def size_name(events):
    return f"{events / 1e6:g} M"


def row(cells):
    print("| " + " | ".join(cells) + " |")


def main():
    found = {}
    for f in pathlib.Path(sys.argv[1]).rglob("small-server.json"):
        d = json.loads(f.read_text())
        found[d["asked_events"]] = d
    asked = [int(s) for s in os.environ.get("SIZES", "").split(",") if s.strip()]
    sizes = sorted(set(asked) | set(found))
    missed = {n: misses(found.get(n)) for n in sizes}

    held = None
    for n in sizes:
        if missed[n]:
            break
        held = n
    if held is None:
        line = "**No size held on 1 vCPU and 1 GB.**"
    else:
        people = get(found[held], "generator", "persona", "daily_users")
        line = f"**Largest size held on 1 vCPU and 1 GB: {size_name(held)} events over 90 days (about {people:,.0f} people a day).**"
    after = next((n for n in sizes if missed[n]), None)
    if after is not None:
        line += f" {size_name(after)} is not held: {'; '.join(missed[after])}."
    print(line)
    for n in sizes:
        if missed[n]:
            print(f"::warning::small server, {size_name(n)} events, not held: {'; '.join(missed[n])}", file=sys.stderr)

    results = [found[n] for n in sizes if n in found]
    if not results:
        return
    print("\n### Targets (#1193)\n")
    row(["", "Target", *(size_name(d["asked_events"]) for d in results)])
    row(["---", "---:", *("---:" for _ in results)])
    for label, read, limit, unit in TARGETS:
        goal = "0" if limit == 0 else f"≤ {limit} {unit}"
        row([label, goal, *(f"{shown(read(d), unit)} {'✅' if met(read(d), limit) else '⚠️'}" for d in results)])
    print("\n### Also measured\n")
    row(["", *(size_name(d["asked_events"]) for d in results)])
    row(["---", *("---:" for _ in results)])
    for label, read, unit in ALSO:
        row([label, *(shown(read(d), unit) for d in results)])

    minutes = sorted({m for d in results if (m := traffic("minutes")(d))})
    print(
        f"\nProfile `persona`. Traffic: {results[0].get('zone')} board open, 9 events/s"
        + (f", {' / '.join(f'{m:g}' for m in minutes)} min" if minutes else "")
        + ". One run says little on shared machines: read it over several weeks."
    )

    if any(get(d, "disk", "daily_tables") for d in results):
        print("\n### Daily tables on the disk\n")
        row(["", *(size_name(d["asked_events"]) for d in results)])
        row(["---", *("---:" for _ in results)])
        tables = [get(d, "disk", "daily_tables") or {} for d in results]
        names = {name for t in tables for name in t}
        for name in sorted(names, key=lambda name: -tables[-1].get(name, 0)):
            row([f"`{name}`", *(table_size(t, name) for t in tables)])
        row(["All", *(f"{sum(t.values()) / 1e6:,.1f} MB" for t in tables)])

    # The columns weigh about the same at every size: the largest one shown.
    events = get(results[-1], "disk", "events") or {}
    if events.get("rows"):
        print(f"\n<details><summary>Bytes on disk per event and per column, {size_name(results[-1]['asked_events'])}</summary>\n")
        row(["Column", "Bytes per event", "Share"])
        row(["---", "---:", "---:"])
        columns = sorted(events["columns"].items(), key=lambda c: -c[1])
        light = [c for c in columns if c[1] < 0.01 * events["rows"]]
        rows = [(f"`{name}`", size) for name, size in columns[:len(columns) - len(light)]]
        if light:
            names = ", ".join(f"`{name}`" for name, _ in sorted(light))
            rows.append((f"{len(light)} columns under 0.01 each: {names}", sum(size for _, size in light)))
        rows.append(("footers and indexes", events["bytes"] - sum(events["columns"].values())))
        for name, size in rows:
            row([name, f"{size / events['rows']:.2f}", f"{100 * size / events['bytes']:.1f} %"])
        print("\n</details>")


if __name__ == "__main__":
    main()
