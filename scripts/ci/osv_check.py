#!/usr/bin/env python3
"""GitHub advisories (GHSA) on the locked dependencies, through OSV.

`cargo deny check advisories` reads RustSec only, and a GHSA published
without a RustSec entry passed it (cookie, GHSA-8wcq-xq25-7fhm). This asks
https://api.osv.dev about every crate in Cargo.lock and every npm package
in sdk/js/package-lock.json, and fails on a GHSA advisory that is not
withdrawn and not one of deny.toml's reasoned ignores (by id or alias).
RustSec-only entries are left to cargo deny.

Usage: scripts/ci/osv_check.py [repo root]
"""

import json
import sys
import tomllib
import urllib.request
from pathlib import Path

OSV = "https://api.osv.dev/v1"


def post(url, body):
    req = urllib.request.Request(
        url, json.dumps(body).encode(), {"Content-Type": "application/json"}
    )
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.load(r)


def get(url):
    with urllib.request.urlopen(url, timeout=60) as r:
        return json.load(r)


def crates(root):
    lock = tomllib.loads((root / "Cargo.lock").read_text())
    return [
        ("crates.io", p["name"], p["version"])
        for p in lock.get("package", [])
        if p.get("source", "").startswith("registry+")
    ]


def npm(root):
    path = root / "sdk/js/package-lock.json"
    if not path.exists():
        return []
    lock = json.loads(path.read_text())
    out = set()
    for key, p in lock.get("packages", {}).items():
        if key.startswith("node_modules/") and "version" in p:
            out.add(("npm", key.rsplit("node_modules/", 1)[1], p["version"]))
    return sorted(out)


def ignored(root):
    deny = tomllib.loads((root / "deny.toml").read_text())
    return {
        i["id"] if isinstance(i, dict) else i
        for i in deny.get("advisories", {}).get("ignore", [])
    }


def main():
    root = Path(sys.argv[1] if len(sys.argv) > 1 else ".")
    pkgs = crates(root) + npm(root)
    skip = ignored(root)
    found = {}
    for at in range(0, len(pkgs), 1000):
        chunk = pkgs[at : at + 1000]
        queries = [
            {"package": {"ecosystem": e, "name": n}, "version": v} for e, n, v in chunk
        ]
        for (e, n, v), res in zip(chunk, post(f"{OSV}/querybatch", {"queries": queries})["results"]):
            for vuln in res.get("vulns", []):
                found.setdefault(vuln["id"], []).append(f"{n} {v} ({e})")
    bad = []
    for vid, where in sorted(found.items()):
        if not vid.startswith("GHSA-"):
            continue
        detail = get(f"{OSV}/vulns/{vid}")
        if detail.get("withdrawn") or skip & ({vid} | set(detail.get("aliases", []))):
            continue
        bad.append(f"{vid}: {detail.get('summary', '').strip()} [{', '.join(where)}]")
    print(f"{len(pkgs)} locked packages checked against OSV.")
    for line in bad:
        print(f"::error::{line}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
