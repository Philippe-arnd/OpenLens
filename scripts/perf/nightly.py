#!/usr/bin/env python3
"""The nightly test of ingestion and board pages: main beside the last
release, in turn on the same machine (#314, #1183, D-318).

Usage: nightly.py <out-dir>

Hosted runners do not all have the same processor: the same commit has read
99,000 and 170,000 events/s on two nights. So both servers run here, one at a
time: release, main, release, main, release, main. In each turn:

1. the server starts on a fresh copy of the same demo data (`xtask demo`), so
   that no turn pays for the events of the one before, and is left alone until
   its start-up work is done;
2. TURN_SECONDS of ingestion, 4 connections, batches of 50, no pause;
3. as long again with two readers who open the board all the time.

`xtask bench` is the one of main for both. It judges nothing and compares
nothing: nightly_report.py does.

A release that cannot be measured is said, and main is measured alone. The
script fails only when main cannot be measured, and still writes what it has.

Environment: BIN, the folder of main's binaries (./bin); RELEASE_BIN, the
folder of the release's (./release-bin), and RELEASE, its tag, empty to
measure main alone; SAME_BINARY=true, to run main on both sides, which shows
what the machine alone changes; TURN_SECONDS (20). TURNS (3), QUIET_S (2) and
PORT are for the test of this script.

Writes to <out-dir>: perf.json and server.log.
"""
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time

import client

# Raised when the load or the method changes: nights of two series are not
# compared. 1: one minute of each on main alone (until 2026-12-29). 2: turns,
# and errors in the load.
SERIES = 2
TURNS = int(os.environ.get("TURNS") or 3)
CONNECTIONS, BATCH = 4, 50
PORT = int(os.environ.get("PORT", "18740"))
BIN = pathlib.Path(os.environ.get("BIN", "bin")).resolve()
RELEASE_BIN = pathlib.Path(os.environ.get("RELEASE_BIN", "release-bin")).resolve()
SECONDS = int(os.environ.get("TURN_SECONDS") or 20)
# Start-up work is over when the server takes less than a twentieth of a
# processor for this long.
QUIET_S, QUIET_WITHIN_S = float(os.environ.get("QUIET_S") or 2), 60


def cpu_seconds(pid):
    fields = pathlib.Path(f"/proc/{pid}/stat").read_text().rpartition(")")[2].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def wait_quiet(process):
    deadline = time.monotonic() + QUIET_WITHIN_S
    while process.poll() is None and time.monotonic() < deadline:
        before = cpu_seconds(process.pid)
        time.sleep(QUIET_S)
        if process.poll() is None and cpu_seconds(process.pid) - before <= QUIET_S / 20:
            return


def bench(key, cookie, *options):
    """What `xtask bench` printed. It fails after a refused request, but
    prints its result first: the report counts them."""
    run = subprocess.run(
        [str(BIN / "xtask"), "bench", f"http://{client.HOST}:{PORT}", key, str(SECONDS), str(CONNECTIONS), str(BATCH), *options],
        env=os.environ | {"OPENLENS_BENCH_COOKIE": cookie}, stdout=subprocess.PIPE, text=True,
    )
    if not run.stdout.strip():
        raise RuntimeError(f"xtask bench gave no result (exit {run.returncode})")
    return json.loads(run.stdout)


def turn(binary, demo, log):
    with tempfile.TemporaryDirectory(dir=demo.parent) as folder:
        data = pathlib.Path(folder) / "data"
        shutil.copytree(demo, data)
        # What the turn before wrote is on the disk before this one starts.
        os.sync()
        server = subprocess.Popen(
            [str(binary)], stdout=log, stderr=subprocess.STDOUT,
            env=os.environ | {
                "OPENLENS_DATA_DIR": str(data),
                "OPENLENS_ADDR": f"{client.HOST}:{PORT}",
                "OPENLENS_ADMIN_TOKEN": client.TOKEN,
            },
        )
        try:
            client.wait_ready(PORT, lambda: server.poll() is None)
            key, cookie = client.project_key(PORT), client.sign_in(PORT)
            wait_quiet(server)
            return {"ingest": bench(key, cookie), "with_board": bench(key, cookie, "--with-board", "default")}
        finally:
            server.terminate()
            try:
                server.wait(60)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait()


def main():
    out = pathlib.Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    same = os.environ.get("SAME_BINARY") == "true"
    release = None if same else os.environ.get("RELEASE") or None
    result = {
        "series": SERIES,
        "date": time.strftime("%Y-%m-%d", time.gmtime()),
        "sha": os.environ.get("GITHUB_SHA"),
        "processor": client.processor(),
        "threads": os.cpu_count(),
        "turn_seconds": SECONDS,
        "release": release,
        "same_binary": same,
        "release_error": None,
        "turns": [],
    }
    sides = [("main", BIN / "openlens")]
    if same:
        sides.insert(0, ("release", BIN / "openlens"))
    elif release:
        sides.insert(0, ("release", RELEASE_BIN / "openlens"))
    try:
        with tempfile.TemporaryDirectory() as folder, open(out / "server.log", "wb") as log:
            demo = pathlib.Path(folder) / "demo"
            subprocess.run([str(BIN / "xtask"), "demo", str(demo)], check=True)
            for n in range(1, TURNS + 1):
                for side, binary in sides:
                    if side == "release" and result["release_error"]:
                        continue
                    log.write(f"\n=== {side}, turn {n} ===\n".encode())
                    log.flush()
                    try:
                        result["turns"].append({"side": side, "turn": n, **turn(binary, demo, log)})
                    except (RuntimeError, ValueError, KeyError, StopIteration, *client.FAILURES) as e:
                        if side == "main":
                            raise
                        result["release_error"] = f"turn {n}: {e or type(e).__name__}"
                        print(f"::warning::the last release was not measured, {result['release_error']}", file=sys.stderr)
    finally:
        text = json.dumps(result)
        (out / "perf.json").write_text(text)
        print(text)


if __name__ == "__main__":
    main()
