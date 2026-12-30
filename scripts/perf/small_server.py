#!/usr/bin/env python3
"""Measure one size of the weekly small-server test (#1194).

Usage: small_server.py <data-dir> <out-dir>

The server runs on the generated app in <data-dir> (`xtask bench-gen
--profile persona --map-out …`), which it writes to: use it once. It is held
to one processor and 1 GB of memory by a cgroup, and goes through what a day
asks of it, in this order:

1. **start-up**: the work a server does first, with the daily tables of the
   last closed day to make, as every night, until its default board is
   computed, or has failed, and the processor is quiet;
2. **pages**: the default board, Retention, Releases, a board filtered on a
   role, the default board of a reader in Europe/Paris, then the page of a
   feature, each asked for once. The counts that Releases asks for are waited
   for before the next page;
3. **traffic**: events at the rate of the reference app (#1193), with the
   board of that reader open and loaded again every 5 s. Beside it, a probe
   syncs one small write a second to the disk of the data, to tell a slow
   disk from a slow server.

Only the server is in the cgroup: the load generator, the reader and the
probe run beside it, on the machine's other processors.

A server that dies is a result, not an error: the step it died in is kept,
and it is started again for the next one, as a container is. The script fails
only when it could not measure (no binary, no data, no cgroup), and still
writes what it has. It judges nothing: small_server_report.py compares the
sizes with their targets.

Environment: EVENTS, the size asked of bench-gen; BIN, the directory of the
perf binaries (./bin); GEN_JSON, what bench-gen printed; STEADY_MINUTES (15).
Needs Linux, cgroup v2 and sudo.

Writes to <out-dir>: small-server.json, server.log and queries.txt (the 25
slowest queries, in ms).
"""
import collections
import datetime
import http.client
import json
import math
import os
import pathlib
import re
import shutil
import subprocess
import sys
import threading
import time
import tomllib
import urllib.parse

CPUS = 1
MEMORY = "1G"
CGROUP = pathlib.Path(os.environ.get("CGROUP", "/sys/fs/cgroup/openlens"))
BIN = pathlib.Path(os.environ.get("BIN", "bin")).resolve()
HOST, PORT = "127.0.0.1", 18742
TOKEN = "perf_admin_token_of_at_least_32_chars"
# Most readers are not in UTC, and their boards may cost more (#1197).
ZONE = "Europe/Paris"
# The reference app of #1193 sends 750,000 events a day: about 9 a second,
# in small batches, as browsers do.
RATE, CONNECTIONS, BATCH = 9, 3, 5
# As the paced readers of `xtask bench --with-board`. Not that option: it
# opens two boards, one of them filtered, and counts a board that failed as
# a page like any other.
LOAD_EVERY_S = 5
# How long the start-up work may last before the pages are asked for anyway,
# and how long to wait for a quiet processor after its board: one that fails
# is tried again, so quiet may never come.
START_UP_S, QUIET_S = 45 * 60, 10 * 60
# A buffered event reaches the files within 10 s, checked every 2 s.
STORED_WITHIN_S = 120
# How long to wait for the releases to be compared.
COUNTS_S = 10 * 60

ANSI = re.compile(r"\x1b\[[0-9;]*m")
FLUSHED = "flushed events to parquet"
# What the Releases page says until its comparison is there.
LATER = b"The releases are being compared"
COMPUTED = re.compile(r"board computed .*?\bms=(\d+) key=(.*)")
# What the server says itself of a disk that made a capture wait (from half a
# second): crates/storage/src/wal.rs and crates/server/src/capture.rs.
SLOW_SYNC = re.compile(r"the disk was slow to sync, captures waited ms=(\d+)")
COMPARED = re.compile(r"releases compared .*?\breleases=(\d+) ms=(\d+)")
SLOW_WRITE = re.compile(r"event log write slow lock_ms=(\d+) write_ms=(\d+)")
QUERY = re.compile(r" query ms=(\d+) sql=(.*)")


class Died(Exception):
    """The server stopped by itself, or was killed."""


def sudo_write(path, text):
    subprocess.run(["sudo", "tee", str(path)], input=text, text=True, stdout=subprocess.DEVNULL, check=True)


def limit():
    """The cgroup of the server, with its limits: what a container gets."""
    sudo_write(CGROUP.parent / "cgroup.subtree_control", "+cpu +memory")
    subprocess.run(["sudo", "mkdir", "-p", str(CGROUP)], check=True)
    sudo_write(CGROUP / "cpu.max", f"{CPUS * 100_000} 100000")
    sudo_write(CGROUP / "memory.max", MEMORY)
    sudo_write(CGROUP / "memory.swap.max", "0")


def stamp(data):
    """Mark the data as written by this version. Generated data has no mark,
    and the server would first copy all of it, as it does for an upgrade."""
    with open("Cargo.toml", "rb") as f:
        version = tomllib.load(f)["workspace"]["package"]["version"]
    (data / "openlens-version.json").write_text(json.dumps({"version": version, "format": 1}))


def counters(path):
    return {k: int(v) for k, v in (line.split() for line in path.read_text().splitlines())}


def open_last_day(data):
    """Take away the daily tables of the last closed day, which the generator
    has made: the server makes them, as it does every night. Returns the
    day."""
    days = sorted((data / "rollups").glob("v*/project=default/date=*"), key=lambda d: d.name)
    if not days:
        return None
    shutil.rmtree(days[-1])
    return days[-1].name.removeprefix("date=")


class Server:
    def __init__(self, data, log):
        self.data, self.log = data, log
        self.process, self.started, self.cookie = None, 0, None
        log.write_bytes(b"")
        self.env = os.environ | {
            "OPENLENS_DATA_DIR": str(data),
            "OPENLENS_ADDR": f"{HOST}:{PORT}",
            "OPENLENS_ADMIN_TOKEN": TOKEN,
            # Each query with its time, and each flush: the age of a board
            # is counted from them (`ages`).
            "RUST_LOG": "info,openlens_query=debug,openlens_server=debug",
        }

    def start(self):
        # The shell enters the cgroup, then becomes the server.
        enter = 'echo $$ | sudo tee "$0" > /dev/null; exec "$1"'
        self.started = time.time()
        with open(self.log, "ab") as out:
            self.process = subprocess.Popen(
                ["bash", "-ec", enter, str(CGROUP / "cgroup.procs"), str(BIN / "openlens")],
                env=self.env, stdout=out, stderr=subprocess.STDOUT,
            )

    def alive(self):
        return self.process.poll() is None

    def ask(self, method, path, body=None, headers=None, timeout=900):
        """One request on its own connection: the answer and its body."""
        c = http.client.HTTPConnection(HOST, PORT, timeout=timeout)
        try:
            c.request(method, path, body=body, headers=headers or {})
            r = c.getresponse()
            return r, r.read()
        except (OSError, http.client.HTTPException) as e:
            # The connection is cut a moment before the process is gone.
            time.sleep(1)
            if not self.alive():
                raise Died from e
            raise
        finally:
            c.close()

    def api(self, method, path, body=None):
        headers = {"authorization": f"Bearer {TOKEN}", "content-type": "application/json"}
        r, text = self.ask(method, path, body and json.dumps(body), headers)
        if r.status != 200:
            raise RuntimeError(f"{path} answered {r.status}: {text[:200]!r}")
        return json.loads(text)

    def ready(self):
        """Wait until it answers, then sign in as a reader."""
        deadline = time.monotonic() + 300
        while True:
            try:
                if self.ask("GET", "/healthz", timeout=5)[0].status == 200:
                    break
            except Died as e:
                if self.oom_kills():
                    raise
                raise RuntimeError("the server did not start, see server.log") from e
            except (OSError, http.client.HTTPException):
                if time.monotonic() > deadline:
                    raise
        form = urllib.parse.urlencode({"token": TOKEN})
        r, _ = self.ask("POST", "/login", form, {"content-type": "application/x-www-form-urlencoded"})
        cookies = [c.split(";")[0] for c in r.headers.get_all("set-cookie") or []]
        self.cookie = next(c for c in cookies if c.startswith("ol_session="))

    def page(self, path, zone=None):
        """Load a page as a signed-in reader: seconds until all of it is
        there, and whether it shows what it should. One that failed can
        still answer 200, since a slow page is streamed."""
        cookie = self.cookie + (f"; tz={zone}" if zone else "")
        cpu, t = self.cpu()["usage_usec"], time.monotonic()
        body = b""
        try:
            r, body = self.ask("GET", path, headers={"cookie": cookie})
            ok = r.status == 200 and b"t show that" not in body and b"t finish this page" not in body
        except (OSError, http.client.HTTPException) as e:
            print(f"{path}: {e!r}", file=sys.stderr)
            ok = False
        took = round(time.monotonic() - t, 3)
        out = {"s": took, "cpu_s": round((self.cpu()["usage_usec"] - cpu) / 1e6, 2), "ok": ok}
        # A page that came before one of its parts (D-481): `s` is until the
        # whole of it can be read, as before, and `first_s` until it came.
        while ok and LATER in body and time.monotonic() - t < COUNTS_S:
            # As long as the page took: it takes the processor from the rest.
            time.sleep(took)
            try:
                r, body = self.ask("GET", path, headers={"cookie": cookie})
                ok = r.status == 200
            except (OSError, http.client.HTTPException):
                ok = False
            out |= {"first_s": took, "s": round(time.monotonic() - t, 3), "ok": ok and LATER not in body}
        return out

    def cpu(self):
        return counters(CGROUP / "cpu.stat")

    def io_wait_us(self):
        """How long at least one of its tasks waited for the disk, since the
        cgroup exists; none on a kernel that does not count it."""
        try:
            some = (CGROUP / "io.pressure").read_text().splitlines()[0]
            return int(some.rsplit("total=", 1)[1])
        except (OSError, IndexError, ValueError):
            return None

    def oom_kills(self):
        return counters(CGROUP / "memory.events").get("oom_kill", 0)

    def peak_mb(self):
        """The most resident memory since `forget_peak`; none once dead."""
        try:
            status = pathlib.Path(f"/proc/{self.process.pid}/status").read_text()
        except OSError:
            return None
        peak = re.search(r"VmHWM:\s+(\d+) kB", status)
        return int(peak[1]) // 1024 if peak else None

    def forget_peak(self):
        try:
            pathlib.Path(f"/proc/{self.process.pid}/clear_refs").write_text("5")
        except OSError:
            pass  # The peak then also covers the steps before.

    def lines(self, since=0):
        """The log so far: (seconds since the epoch, text) per line."""
        with open(self.log, errors="replace") as f:
            for line in f:
                at, _, text = ANSI.sub("", line).rstrip("\n").partition(" ")
                try:
                    at = datetime.datetime.fromisoformat(at).timestamp()
                except ValueError:
                    continue
                if at >= since:
                    yield at, text

    def stop(self):
        self.process.terminate()
        try:
            self.process.wait(120)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()


def start_up(server):
    """Start it, and wait until the default board is computed ahead, which
    comes last (D-074), or has failed, then until the server uses less than a
    tenth of a processor over 5 s: another job may ask for a board before
    the end."""
    t = time.monotonic()
    server.start()
    server.ready()
    done = ("board computed", "board not computed")
    while not any(d in text for _, text in server.lines(server.started) for d in done):
        if not server.alive():
            raise Died
        if time.monotonic() - t > START_UP_S:
            return {"s": round(time.monotonic() - t, 1), "quiet": False}
        time.sleep(2)
    board, quiet = time.monotonic(), False
    while not quiet and time.monotonic() - board < QUIET_S:
        before = server.cpu()["usage_usec"]
        time.sleep(5)
        if not server.alive():
            raise Died
        quiet = server.cpu()["usage_usec"] - before < 500_000
    return {"s": round(time.monotonic() - t, 1), "quiet": quiet}


PAGES = [
    ("default board", "/p/default", None),
    ("retention", "/p/default/retention", None),
    ("releases", "/p/default/releases", None),
    ("filtered board", "/p/default?role=admin", None),
    ("board in another zone", "/p/default", ZONE),
    # Last, so that the pages above are measured as before it was added.
    ("page of a feature", "/p/default/features/feat1", None),
]


def release_counts(server):
    """Wait for the better and worse counts of the newest releases (#1367),
    which the page before asked for: the server compares them all in one
    pass, behind the pages. Its own time, and how many it compared."""
    t = time.monotonic()
    path = "/api/projects/default/releases?env=production"
    if not any(r.get("changes", {}).get("with") for r in server.api("GET", path)["releases"]):
        return None  # Nothing to compare in this app.
    while time.monotonic() - t < COUNTS_S:
        for _, text in server.lines(server.started):
            if m := COMPARED.search(text):
                return {"s": round(int(m[2]) / 1000, 3), "releases": int(m[1]), "ok": True}
            if "releases not compared" in text:
                return {"ok": False}
        if not server.alive():
            raise Died
        time.sleep(1)
    return {"ok": False}


def quantile(values, q):
    """Nearest rank; none without a value."""
    ordered = sorted(values)
    return ordered[max(0, math.ceil(q * len(ordered)) - 1)] if ordered else None


def spread(values):
    return {"p50": quantile(values, 0.5), "p95": quantile(values, 0.95), "max": max(values, default=None)}


class Disk(threading.Thread):
    """Syncs 4 KB to the disk of `folder` once a second until it is stopped:
    `ms` holds how long each took."""

    def __init__(self, folder):
        super().__init__(daemon=True)
        self.path, self.ms, self.over = folder / ".disk-probe", [], threading.Event()

    def run(self):
        try:
            with open(self.path, "wb", buffering=0) as f:
                while not self.over.wait(1):
                    t = time.monotonic()
                    f.write(bytes(4096))
                    os.fsync(f.fileno())
                    self.ms.append(round((time.monotonic() - t) * 1000, 1))
        except OSError as e:
            print(f"disk probe: {e}", file=sys.stderr)

    def stop(self):
        self.over.set()
        self.join(60)
        self.path.unlink(missing_ok=True)
        return self.ms


def disk_waits(lines, synced, waited_us, elapsed):
    """What the disk did during the traffic: how long the probe's writes took
    to sync, the share of the time the server waited for it, and the waits
    that the server logged."""
    slow = []
    for _, text in lines:
        if m := SLOW_SYNC.search(text):
            slow.append(int(m[1]))
        elif m := SLOW_WRITE.search(text):
            slow.append(int(m[2]))
    return {
        "sync_ms": spread(synced) | {"p99": quantile(synced, 0.99), "count": len(synced)},
        "server_waited_percent": None if waited_us is None else round(waited_us / 1e4 / elapsed, 1),
        "slow_writes": len(slow),
        "slow_write_max_ms": max(slow, default=0),
    }


def ages(lines, loads):
    """How old the live numbers were each time the open board was shown.

    `loads` holds the times it was shown at. The numbers are those of the
    last board computed for this reader by then, which read the files as
    they were when it started: their age counts from the last flush before
    that start. Also returns those boards: when each was ready, and the ms
    it took."""
    flushes, boards = [], []
    for at, text in lines:
        if FLUSHED in text:
            flushes.append(at)
        elif (m := COMPUTED.search(text)) and ZONE in m[2] and "role: None" in m[2]:
            boards.append((at, int(m[1])))
    out = []
    for shown in loads:
        last = max((b for b in boards if b[0] <= shown), default=None)
        if last is None:
            continue
        started = last[0] - last[1] / 1000
        read = max((f for f in flushes if f <= started), default=started)
        out.append(round(shown - read, 1))
    return out, boards


def stored(server, since, sent):
    """The events received since `since` that a query reads: `sent`, unless
    some are still missing after STORED_WITHIN_S. None when it cannot say."""
    day, instant = since.strftime("%Y-%m-%d"), since.strftime("%Y-%m-%dT%H:%M:%S.%f")
    sql = (
        "SELECT count(*) AS n FROM events "
        f"WHERE date >= '{day}' AND received_at >= CAST('{instant}' AS TIMESTAMP)"
    )
    n, deadline = None, time.monotonic() + STORED_WITHIN_S
    while (n is None or n < sent) and time.monotonic() < deadline:
        time.sleep(3)
        try:
            n = server.api("POST", "/api/projects/default/sql", {"sql": sql})["rows"][0]["n"]
        except RuntimeError as e:  # Refused or too slow for now.
            print(f"count not read: {e}", file=sys.stderr)
    return n


def traffic(server, minutes):
    projects = server.api("GET", "/api/projects")["projects"]
    key = next(p["key"] for p in projects if p["id"] == "default")
    seconds = round(minutes * 60)
    since = datetime.datetime.now(datetime.timezone.utc)
    cpu, waited, t = server.cpu(), server.io_wait_us(), time.monotonic()
    probe = Disk(server.data.parent)
    probe.start()
    load = subprocess.Popen(
        [str(BIN / "xtask"), "bench", f"http://{HOST}:{PORT}", key, str(seconds), str(CONNECTIONS), str(BATCH), "--rate", str(RATE)],
        stdout=subprocess.PIPE, text=True,
    )
    loads, shown = [], []
    try:
        while time.monotonic() < t + seconds:
            at = time.monotonic()
            loads.append(server.page("/p/default", ZONE))
            if loads[-1]["ok"]:
                shown.append(time.time())
            time.sleep(max(0, min(at + LOAD_EVERY_S, t + seconds) - time.monotonic()))
        used, elapsed = server.cpu(), time.monotonic() - t
        if waited is not None:
            waited = server.io_wait_us() - waited
        printed, _ = load.communicate(timeout=120)
    finally:
        load.kill()
        synced = probe.stop()
    if not server.alive():
        raise Died
    # It prints its result, then fails if a request did.
    if not printed.strip():
        raise RuntimeError("the load generator gave no result")
    sent = json.loads(printed)
    events = sent["requests"] * BATCH
    kept = stored(server, since, events)
    age, boards = ages(server.lines(), shown)
    took = [ms for at, ms in boards if at >= since.timestamp()]
    since_start = {k: used[k] - cpu[k] for k in used}
    return {
        "minutes": minutes,
        "events_per_s": RATE,
        "sent": events,
        "failed_requests": sent["failed_requests"],
        "stored": kept,
        "lost": None if kept is None else events - kept,
        "capture_ms": sent["latency_ms"],
        "cpu_percent": round(since_start["usage_usec"] / 1e4 / elapsed / CPUS, 1),
        # The share of the time, in periods of 100 ms, in which it asked for
        # more. Not of `nr_periods`, which leaves out those it slept through.
        "cpu_short_percent": round(100 * since_start["nr_throttled"] / (elapsed * 10), 1),
        "board_loads": len(loads),
        "board_loads_failed": sum(not p["ok"] for p in loads),
        "board_open_s": spread([p["s"] for p in loads if p["ok"]]),
        "board_age_s": spread(age),
        "boards_computed": len(took),
        "board_compute_ms": spread(took),
        "disk": disk_waits(server.lines(since.timestamp()), synced, waited, elapsed),
    }


def disk(data):
    out = subprocess.run([str(BIN / "xtask"), "disk-use", str(data)], stdout=subprocess.PIPE, text=True, check=True)
    # Each day has one file per daily table, named after it. Some tables are
    # read by no page (#1227): this is what they take.
    tables = collections.Counter()
    for f in (data / "rollups").rglob("*.parquet"):
        tables[f.stem] += f.stat().st_size
    return json.loads(out.stdout) | {"daily_tables": dict(tables)}


def seen_limits(server):
    """What the server found when it read its limits: proof they applied."""
    for _, text in server.lines():
        m = re.search(r"memory_limit_mib=(\d+) query_threads=(\d+)", text)
        if m:
            return {"memory_mib": int(m[1]), "cpus": int(m[2])}
    return None


def main():
    data, out = (pathlib.Path(a).resolve() for a in sys.argv[1:3])
    minutes = float(os.environ.get("STEADY_MINUTES") or 15)
    out.mkdir(parents=True, exist_ok=True)
    result = {
        "asked_events": int(os.environ["EVENTS"]),
        "generator": json.loads(pathlib.Path(os.environ["GEN_JSON"]).read_text()),
        "sha": os.environ.get("GITHUB_SHA"),
        "cpus": CPUS,
        "memory": MEMORY,
        "zone": ZONE,
        "steps": {},
        "peak_rss_mb": {},
        "died": [],
    }

    def save():
        text = json.dumps(result, indent=2)
        (out / "small-server.json").write_text(text)
        return text

    stamp(data)
    result["day_to_close"] = open_last_day(data)
    limit()
    server = Server(data, out / "server.log")
    todo = collections.deque([
        ("start-up", start_up),
        *((name, lambda s, path=path, zone=zone: s.page(path, zone)) for name, path, zone in PAGES),
        ("traffic", lambda s: traffic(s, minutes)),
    ])
    # Next to the page that asks for them, so that they run beside no other.
    todo.insert(2 + [name for name, _, _ in PAGES].index("releases"), ("release counts", release_counts))
    try:
        while todo:
            name, step = todo.popleft()
            kills, t = server.oom_kills(), time.monotonic()
            try:
                result["steps"][name] = step(server)
            except Died:
                result["died"].append({
                    "during": name,
                    "after_s": round(time.monotonic() - t),
                    "out_of_memory": server.oom_kills() > kills,
                })
                if name == "restart":
                    break
                if todo:
                    todo.appendleft(("restart", start_up))
            finally:
                result["peak_rss_mb"][name] = server.peak_mb()
                # After each step: a run cut short keeps what it measured.
                result["seen"] = seen_limits(server)
                save()
            server.forget_peak()
    finally:
        server.stop()
        queries = ((int(m[1]), m[2]) for _, text in server.lines() if (m := QUERY.search(text)))
        slowest = sorted(queries, reverse=True)[:25]
        (out / "queries.txt").write_text("".join(f"{ms}\t{sql}\n" for ms, sql in slowest))
    result["disk"] = disk(data)
    print(save())


if __name__ == "__main__":
    main()
