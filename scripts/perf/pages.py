#!/usr/bin/env python3
"""Time every page of a project, one cold and one warm load each (#1183).

Usage: pages.py <port> <server-pid> <pages.json>

For a server that has just started and is quiet: the first load of a page is
then its cold one. The pages are those of the menu, read from the menu itself
so that a new page is timed without a change here, and a few that it does not
name. The home page is computed ahead of its reader (D-072): both its loads
read the cache.

Writes a JSON list to <pages.json>, in the order of the loads: path, cold_s,
warm_s, and `why` when a load failed. Prints the ten slowest in Markdown. A
page that fails is a result, not an error, and no level is set.
"""
import json
import pathlib
import re
import sys
import time

import client

BASE = "/p/default"
# Not in the menu. `feat1` is a feature of `xtask bench-gen`.
ALSO = ["/features/feat1", "/breakdown?by=role", "/rules/edit", "/setup"]
MENU = re.compile(r"<nav\b.*?</nav>", re.S)
LINK = re.compile(r'href="(/p/default(?:/[a-z-]+){0,2})"')
# A page of a project has a few seconds of queries, or is given up.
LOAD_WITHIN_S = 180


def load(port, cookie, path):
    """Seconds until all of the page is there, its text, and what is wrong
    with it. A slow page is streamed, so one that failed still answers 200."""
    t = time.monotonic()
    try:
        r, body = client.ask(port, "GET", path, headers={"cookie": cookie}, timeout=LOAD_WITHIN_S)
    except client.FAILURES as e:
        return round(time.monotonic() - t, 3), "", type(e).__name__
    s, text = round(time.monotonic() - t, 3), body.decode(errors="replace")
    if r.status != 200:
        return s, text, f"answered {r.status}"
    if "t show that" in text or "t finish this page" in text:
        return s, text, "could not be shown"
    return s, text, None


def alive(pid):
    """A server that died stays there as a zombie until its shell waits."""
    try:
        stat = pathlib.Path(f"/proc/{pid}/stat").read_text()
    except OSError:
        return False
    return stat.rpartition(")")[2].split()[0] not in "ZX"


def slowest(pages):
    """The ten slowest pages, those that failed first."""
    print(f"\n### The ten slowest of {len(pages)} project pages\n")
    print("One cold load, then a warm one, on a server that has just started. No level.\n")
    print("| Page | Cold | Warm | |\n| --- | ---: | ---: | --- |")
    for p in sorted(pages, key=lambda p: ("why" not in p, -max(p["cold_s"], p["warm_s"] or 0)))[:10]:
        warm = "" if p["warm_s"] is None else f"{p['warm_s']:.2f} s"
        print(f"| `{p['path']}` | {p['cold_s']:.2f} s | {warm} | {p.get('why', '')} |")


def main():
    port, pid = int(sys.argv[1]), int(sys.argv[2])
    cookie = client.sign_in(port)
    todo, seen, out = [BASE] + [BASE + p for p in ALSO], set(), []
    while todo:
        path = todo.pop(0)
        if path in seen:
            continue
        seen.add(path)
        cold, text, why = load(port, cookie, path)
        page = {"path": path.removeprefix(BASE) or "/", "cold_s": cold, "warm_s": None}
        if why is None:
            page["warm_s"], _, why = load(port, cookie, path)
        if why is not None:
            page["why"] = why
        out.append(page)
        if not alive(pid):
            page["why"] = "the server died"
            break
        for menu in MENU.findall(text):
            todo += LINK.findall(menu)
    pathlib.Path(sys.argv[3]).write_text(json.dumps(out))
    slowest(out)


if __name__ == "__main__":
    main()
