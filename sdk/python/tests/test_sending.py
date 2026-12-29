"""How events travel: one bad value, a server that is away, a fork and the
shutdown."""

import enum
import json
import os
import threading
import time
import unittest
import uuid
import warnings
from contextlib import contextmanager
from datetime import date, datetime, timedelta, timezone
from decimal import Decimal
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from unittest import mock

import openlens
from openlens import OpenLens


@contextmanager
def server(answer=lambda n: 200):
    """A server that answers its nth request with `answer(n)`; yields its
    address and the batches it got."""
    batches = []
    lock = threading.Lock()

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["content-length"])))
            with lock:
                batches.append(body["batch"])
                n = len(batches)
            self.send_response(answer(n))
            self.end_headers()
            self.wfile.write(b"{}")

    srv = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    srv.daemon_threads = True
    threading.Thread(target=srv.serve_forever, args=(0.02,), daemon=True).start()
    try:
        yield f"http://127.0.0.1:{srv.server_port}", batches
    finally:
        srv.shutdown()
        srv.server_close()


def names(batch):
    return [e["event"] for e in batch]


def wait_for(what, seconds=10):
    end = time.monotonic() + seconds
    while not what() and time.monotonic() < end:
        time.sleep(0.01)
    return what()


class Plan(enum.Enum):
    PRO = "pro"


class Broken:
    def __str__(self):
        raise RuntimeError("no text")


class ValuesTest(unittest.TestCase):
    def test_a_value_json_cannot_hold_costs_its_property_only(self):
        loop = []
        loop.extend([loop, loop])
        deep = []
        for _ in range(500):
            deep = [deep]
        uid = uuid.uuid4()
        cart = {"items": [1, 2]}
        errors = []
        with server() as (host, batches):
            ol = OpenLens(host=host, key="k", flush_interval=60, on_error=errors.append)
            ol.capture("u1", "before")
            ol.capture(
                "u1",
                "paid",
                {
                    "amount": Decimal("9.90"),
                    "at": datetime(2026, 12, 29, 10),
                    "local": datetime(2026, 12, 29, 10, tzinfo=timezone(timedelta(hours=2))),
                    "day": date(2026, 12, 29),
                    "id": uid,
                    "tags": {"a"},
                    "by_day": {date(2026, 1, 1): 1},
                    "cart": cart,
                    "file": "caf\udce9.txt",
                    "emoji": "\U0001f600",
                    "nan": float("nan"),
                    "huge": 10**400,
                    "loop": loop,
                    "deep": deep,
                    "broken": Broken(),
                },
            )
            cart["items"].append(3)
            ol.capture(42, "after")
            ol.shutdown()
        self.assertEqual([names(b) for b in batches], [["before", "paid", "after"]])
        p = batches[0][1]["properties"]
        self.assertEqual((p["amount"], p["id"], p["tags"]), ("9.90", str(uid), ["a"]))
        self.assertEqual((p["at"], p["local"]), ("2026-12-29T10:00:00+00:00", "2026-12-29T10:00:00+02:00"))
        self.assertEqual((p["day"], p["by_day"]), ("2026-12-29", {"2026-01-01": 1}))
        self.assertEqual(p["cart"], {"items": [1, 2]}, "as it was when it was captured")
        self.assertEqual((p["file"], p["emoji"]), ("caf?.txt", "\U0001f600"))
        left_out = {"nan", "huge", "loop", "deep", "broken"}
        self.assertFalse(left_out & set(p))
        self.assertEqual(len(errors), len(left_out), "one report each")
        self.assertEqual(batches[0][2]["distinct_id"], "42")

    def test_a_creation_date_without_a_time_zone_is_utc(self):
        ol = OpenLens(host="http://127.0.0.1:9", key="k", flush_interval=60, timeout=1)
        given = [
            datetime(2026, 12, 29, 10),
            datetime(2026, 12, 29, 10, tzinfo=timezone(timedelta(hours=2))),
            date(2026, 12, 29),
            "2026-12-29T10:00:00Z",
        ]
        for v in given:
            ol.identify("u1", created_at=v)
        self.assertEqual(
            [e["properties"]["$created_at"] for e in ol._queue],
            ["2026-12-29T10:00:00+00:00", "2026-12-29T10:00:00+02:00", "2026-12-29T00:00:00Z", "2026-12-29T10:00:00Z"],
        )
        ol.shutdown()

    def test_the_error_of_a_wrong_host_does_not_quote_the_user(self):
        errors = []
        ol = OpenLens(host="lens.example.com", key="k", flush_interval=60, on_error=errors.append)
        self.assertFalse(ol.is_enabled("beta", "user-42", account="acme"))
        self.assertEqual(len(errors), 1)
        self.assertNotIn("user-42", str(errors[0]))
        self.assertNotIn("acme", str(errors[0]))


class SendingTest(unittest.TestCase):
    def test_a_full_queue_is_sent_without_holding_the_caller(self):
        release = threading.Event()

        def answer(_n):
            release.wait(20)
            return 200

        with server(answer) as (host, batches):
            ol = OpenLens(host=host, key="k", flush_at=2, flush_interval=60, timeout=20)
            sent_from = []
            real = ol._post
            with mock.patch.object(ol, "_post", lambda lines: (sent_from.append(threading.current_thread()), real(lines))[1]):
                ol.capture("u1", "a")
                ol.capture("u1", "b")
                self.assertTrue(wait_for(lambda: batches), "sent before the interval")
                # The server has not answered, and the caller is here.
                ol.capture("u1", "c")
                release.set()
                ol.shutdown()
        self.assertIsNot(sent_from[0], threading.current_thread())
        self.assertEqual([n for b in batches for n in names(b)], ["a", "b", "c"], "nothing lost at the shutdown")

    def test_events_are_kept_while_the_server_is_away(self):
        for away in (500, 503, 429):
            errors = []
            with server(lambda n: away if n <= 2 else 200) as (host, batches):
                ol = OpenLens(host=host, key="k", flush_at=2, flush_interval=60, on_error=errors.append)
                ol.capture("u1", "a")
                ol.capture("u1", "b")
                self.assertTrue(wait_for(lambda: errors))
                ol.capture("u1", "c")
                ol.capture("u1", "d")
                time.sleep(0.1)
                self.assertEqual(len(batches), 1, "not asked again at each event")
                ol.flush()
                ol.flush()
                ol.shutdown()
            self.assertEqual(names(batches[2]), ["a", "b", "c", "d"], "in order")
            self.assertEqual([e["uuid"] for e in batches[2][:2]], [e["uuid"] for e in batches[0]])
            self.assertEqual(len(batches), 3)

    def test_what_the_server_refuses_is_dropped(self):
        with server(lambda n: 400 if n == 1 else 200) as (host, batches):
            ol = OpenLens(host=host, key="k", flush_interval=60)
            ol.capture("u1", "a")
            ol.flush()
            ol.capture("u1", "b")
            ol.shutdown()
        self.assertEqual([names(b) for b in batches], [["a"], ["b"]])

    def test_shutdown_starts_no_request_after_its_time_even_on_a_slow_server(self):
        errors = []
        with server(lambda n: time.sleep(0.4) or 200) as (host, batches), mock.patch.object(openlens, "MAX_BATCH", 1):
            ol = OpenLens(host=host, key="k", flush_at=5, flush_interval=60, timeout=0.5, on_error=errors.append)
            for _ in range(5):
                ol.capture("u1", "a")
            self.assertTrue(wait_for(lambda: batches))
            ol.shutdown()
            # One in the first timeout, one started just before its end.
            self.assertLessEqual(len(batches), 2)
        self.assertTrue(errors)

    def test_the_queue_and_the_bodies_have_a_bound(self):
        errors = []
        with server() as (host, batches):
            with mock.patch.object(openlens, "MAX_QUEUE", 60):
                ol = OpenLens(host=host, key="k", flush_at=1000, flush_interval=60, on_error=errors.append)
                for i in range(100):
                    ol.capture("u1", f"e{i}", {"text": "é" * 30_000})
                self.assertEqual(len(ol._queue), 60)
                ol.shutdown()
        self.assertEqual([n for b in batches for n in names(b)], [f"e{i}" for i in range(40, 100)], "the oldest go")
        self.assertGreater(len(batches), 1)
        for b in batches:
            self.assertLess(len(json.dumps(b, ensure_ascii=False).encode()), 1024 * 1024)
        self.assertTrue(any("dropped" in str(e) for e in errors))

    def test_nothing_an_error_handler_does_stops_the_sdk(self):
        calls = []

        def handler(e):
            calls.append(e)
            ol.flush()
            raise RuntimeError("the handler's own")

        with server(lambda n: 503 if n == 1 else 200) as (host, batches):
            ol = OpenLens(host=host, key="k", flush_at=1, flush_interval=0.2, on_error=handler)
            ol.capture("u1", "a")
            self.assertTrue(wait_for(lambda: len(batches) == 2), "the thread tried again")
            ol.shutdown()
        self.assertEqual(len(calls), 1)

    @unittest.skipUnless(hasattr(os, "register_at_fork"), "no fork on this system")
    def test_a_forked_process_sends_its_own_events_on_time_and_only_them(self):
        before = threading.active_count()
        with server() as (host, batches):
            ol = OpenLens(host=host, key="k", flush_interval=0.3)
            idle = OpenLens(host=host, key="k", flush_interval=0.3)
            self.assertEqual(threading.active_count(), before + 1, "a client without events has no thread")
            ol.capture("u1", "parent")
            with warnings.catch_warnings():
                warnings.simplefilter("ignore", DeprecationWarning)  # a fork with threads: that is the case tested
                pid = os.fork()
            if pid == 0:
                # Never back in the test runner, whatever happens.
                try:
                    ol.capture("u1", "child")
                    idle.capture("u1", "idle")
                    for c in (ol, idle):
                        wait_for(lambda c=c: not c._queue)
                        c._send_lock.acquire(timeout=10)  # the request has its answer
                finally:
                    os._exit(0)
            os.waitpid(pid, 0)
            ol.shutdown()
        self.assertEqual(sorted(n for b in batches for n in names(b)), ["child", "idle", "parent"])


if __name__ == "__main__":
    unittest.main()
