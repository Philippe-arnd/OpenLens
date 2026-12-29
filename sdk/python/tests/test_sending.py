"""How events travel: one bad value, a server that is away, a fork and the
shutdown."""

import enum
import http.client
import io
import json
import math
import multiprocessing
import os
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import urllib.request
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
def server(answer=lambda n: 200, body=None, location=None):
    """A server that answers its nth request with the status `answer(n)` and
    `body`; yields its address and the batches it got. A redirect leads to
    `location`, and a GET says that one was followed."""
    batches = []
    lock = threading.Lock()

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def do_POST(self):
            batch = json.loads(self.rfile.read(int(self.headers["content-length"])))["batch"]
            with lock:
                batches.append(batch)
                n = len(batches)
            status = answer(n)
            self.send_response(status)
            if location and 300 <= status < 400:
                self.send_header("location", location)
            self.end_headers()
            self.wfile.write(json.dumps(body or {"accepted": len(batch)}).encode())

        def do_GET(self):
            batches.append([{"event": "GET"}])
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'{"accepted":1}')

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
            [json.loads(e)["properties"]["$created_at"] for e in ol._queue],
            ["2026-12-29T10:00:00+00:00", "2026-12-29T10:00:00+02:00", "2026-12-29T00:00:00Z", "2026-12-29T10:00:00Z"],
        )
        ol.shutdown()

    def test_the_error_of_a_wrong_host_does_not_quote_the_user(self):
        for host in ("lens.example.com", "http://127.0.0.1:9/my app", "http://127.0.0.1:9/app\n", "http://127.0.0.1:80a"):
            errors = []
            ol = OpenLens(host=host, key="k", flush_interval=60, on_error=errors.append)
            self.assertFalse(ol.is_enabled("beta", "user-42", account="acme"))
            self.assertEqual(len(errors), 1, host)
            self.assertNotIn("user-42", str(errors[0]))
            self.assertNotIn("acme", str(errors[0]))

    def test_what_the_server_would_refuse_is_said(self):
        def nested(lists, inner):
            for _ in range(lists):
                inner = [inner]
            return inner

        errors = []
        with server() as (host, batches):
            ol = OpenLens(host=host, key="k", flush_interval=60, on_error=lambda e: errors.append(str(e)))
            # The server counts a text as 1 and takes 10.
            ol.capture("u1", "deep", {"fits": nested(9, "x"), "empty": nested(9, []), "over": nested(10, "x")})
            # It takes 64 KB of properties, in UTF-8, without those it stores apart.
            room = 64 * 1024 - len(b'{"$lib":"python","text":""}')
            ol.capture("u1", "fits", {"text": "é" * (room // 2 - 1), "$role": "r" * 2000})
            ol.capture("u1", "over", {"text": "é" * (room // 2 + 1)})
            ol.capture("u1", "$feedback", {"$text": "a" * 100_000})  # which it cuts itself
            ol.shutdown()
        self.assertEqual([names(b) for b in batches], [["deep", "fits", "$feedback"]])
        deep = batches[0][0]["properties"]
        self.assertEqual((deep["fits"], deep["empty"]), (nested(9, "x"), nested(9, [])))
        self.assertNotIn("over", deep)
        self.assertEqual(len(errors), 2)
        self.assertIn('"over" of "deep" left out', errors[0])
        self.assertIn('"over" dropped: its properties pass 64 KB', errors[1])

    def test_the_events_that_the_server_refuses_in_an_answer_200_are_counted(self):
        errors = []
        answer = {"accepted": 1, "rejected": [{"index": 1, "reason": "distinct_id is too long"}]}
        with server(body=answer) as (host, _batches):
            ol = OpenLens(host=host, key="k", flush_interval=60, on_error=lambda e: errors.append(str(e)))
            ol.capture("u1", "a")
            ol.capture("a" * 300, "a")
            ol.shutdown()
        self.assertEqual(errors, ["OpenLens: 1 events refused by the server"])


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
                ol = OpenLens(host=host, key="k", flush_at=2, flush_interval=60, on_error=lambda e: errors.append(ol._failing))
                ol.capture("u1", "a")
                ol.capture("u1", "b")
                self.assertTrue(wait_for(lambda: errors))
                self.assertTrue(errors[0], "known before it is reported")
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

    def test_events_go_through_the_opener_of_the_app_without_following_a_redirect(self):
        class Proxy(urllib.request.BaseHandler):
            seen = []

            def http_request(self, req):
                self.seen.append((req.get_method(), req.get_header("User-agent")))
                return req

        opener = urllib.request.build_opener(Proxy)
        opener.addheaders = [("User-agent", "shop")]
        self.addCleanup(urllib.request.install_opener, None)
        urllib.request.install_opener(opener)
        errors = []
        with server(lambda n: 302 if n == 1 else 200, location="/login") as (host, batches):
            ol = OpenLens(host=host, key="k", flush_interval=60, on_error=lambda e: errors.append(str(e)))
            ol.capture("u1", "a")
            ol.flush()
            ol.flush()
            ol.shutdown()
        self.assertEqual([names(b) for b in batches], [["a"], ["a"]], "no redirect was followed")
        self.assertEqual(len(errors), 1, errors)
        self.assertEqual(Proxy.seen, [("POST", "shop")] * 2)
        self.assertIs(opener.handlers[0].parent, opener, "the app's opener is as it was")

    def test_events_go_through_the_proxy_handler_of_the_app(self):
        """The app's own class of proxy keeps what it does, and a request that
        it starts over, as urllib does for an https proxy in front of an http
        server, stays in the SDK's opener."""

        class Signed(urllib.request.ProxyHandler):
            def __init__(self, proxies, token):
                super().__init__(proxies)
                self.token = token

            def proxy_open(self, req, proxy, type):
                req.add_unredirected_header("Proxy-authorization", self.token)
                return super().proxy_open(req, proxy, type)

        class Tunnel(urllib.request.HTTPSHandler):
            """Stands for TLS: what goes to the proxy is read as it is."""

            seen = []

            def https_open(self, req):
                self.seen.append((req.host, req.selector, req.get_header("Proxy-authorization")))
                return self.do_open(http.client.HTTPConnection, req)

        self.addCleanup(urllib.request.install_opener, None)
        errors = []
        with mock.patch.dict(os.environ, {"no_proxy": "", "NO_PROXY": ""}):
            with server(lambda n: 302 if n == 1 else 200, location="/login") as (proxy, batches):
                at = proxy.partition("://")[2]
                for scheme in ("http", "https"):
                    signed = Signed({"http": f"{scheme}://{at}"}, "secret")
                    opener = urllib.request.build_opener(signed, Tunnel)
                    urllib.request.install_opener(opener)
                    ol = OpenLens(host="http://lens.test", key="k", flush_interval=60, on_error=lambda e: errors.append(str(e)))
                    ol.capture("u1", scheme)
                    ol.flush()
                    ol.flush()
                    ol.shutdown()
                    self.assertIs(signed.parent, opener, "the app's opener is as it was")
        self.assertEqual([names(b) for b in batches], [["http"], ["http"], ["https"]], "no redirect was followed")
        self.assertEqual(len(errors), 1, errors)
        self.assertEqual(Tunnel.seen, [(at, "http://lens.test/capture", "secret")])

    def test_events_wait_when_something_else_answers_and_it_is_said_once(self):
        site = "https://lens.example.com"
        for status, location, body, said in (
            (301, f"https://user:pw{chr(64)}lens.example.com/ol/capture?key=s3cr3t", None, f"HTTP 301, a redirect to {site}/ol: "),
            (302, "https://sso.example.com/login/user-42?next=s3cr3t", None, "HTTP 302, a redirect to https://sso.example.com: "),
            (302, "/login?next=s3cr3t", None, "HTTP 302, a redirect to http://127.0.0.1:"),
            (308, None, None, "HTTP 308, a redirect: "),
            (200, None, {"page": "Sign in"}, "HTTP 200, but not as OpenLens does"),
        ):
            errors = []
            with server(lambda n: status, body, location) as (host, batches):
                ol = OpenLens(host=host, key="k", flush_interval=60, on_error=lambda e: errors.append(str(e)))
                ol.capture("u1", "a")
                ol.flush()
                ol.capture("u1", "b")
                ol.flush()
                self.assertEqual([names(b) for b in batches], [["a"], ["a", "b"]], "kept, and no redirect was followed")
                self.assertEqual(len(errors), 1, "said once")
                self.assertIn(said, errors[0])
                for private in ("s3cr3t", "user", "pw"):
                    self.assertNotIn(private, errors[0])
                with server() as (right, taken):
                    ol.host = right
                    ol.flush()
                    self.assertEqual([names(b) for b in taken], [["a", "b"]], "sent when OpenLens answers")
                ol.host = host
                ol.capture("u1", "c")
                ol.shutdown()
            self.assertEqual(len(errors), 3, "said again, with what is lost at the end")
            self.assertIn("1 events not sent", errors[2])

    def test_an_app_without_a_handler_reads_in_its_log_once_that_something_else_answers(self):
        for on_error, lines in ((None, 1), (lambda e: None, 0)):
            status = 503
            location = "https://lens.example.com/ol/capture?key=s3cr3t"
            with server(lambda n: status, None, location) as (host, batches), mock.patch.object(sys, "stderr", io.StringIO()) as log:
                ol = OpenLens(host=host, key="k", flush_interval=60, on_error=on_error)

                def send():
                    ol.capture("u1", "a")
                    ol.flush()

                send()
                self.assertEqual(log.getvalue(), "", "any other error is silent")
                status = 307
                send()
                send()
                self.assertEqual(len(batches), 3)
                self.assertEqual(log.getvalue().count("\n"), lines, "once for two sends")
                status = 200
                ol.flush()
                status = 307
                send()
                status = 200
                ol.shutdown()
                said = log.getvalue().splitlines()
            self.assertEqual(len(said), 2 * lines, "again after OpenLens answered")
            for line in said:
                self.assertIn("HTTP 307, a redirect to https://lens.example.com/ol: ", line)
                self.assertNotRegex(line, "s3cr3t|u1")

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

    def test_a_burst_is_sent_whole_while_the_server_answers(self):
        errors = []
        with server(lambda n: time.sleep(0.02) or 200) as (host, batches):
            ol = OpenLens(host=host, key="k", on_error=errors.append)
            for i in range(20_000):
                ol.capture("u1", f"e{i}")
            ol.shutdown()
        self.assertEqual([n for b in batches for n in names(b)], [f"e{i}" for i in range(20_000)])
        self.assertEqual(errors, [])

    def test_a_server_that_is_away_keeps_fewer_events_and_the_queue_has_a_bound_in_bytes(self):
        with server(lambda n: 503) as (host, _batches):
            ol = OpenLens(host=host, key="k", flush_at=100_000, flush_interval=60)
            for i in range(6000):
                ol.capture("u1", f"e{i}")
            self.assertEqual(len(ol._queue), 6000)
            ol.flush()
            self.assertEqual(len(ol._queue), 5000)
            self.assertEqual(json.loads(ol._queue[-1])["event"], "e5999", "the oldest go")
            for _ in range(700):
                ol.capture("u1", "big", {"text": "x" * 60_000})
            self.assertEqual(ol._bytes, sum(map(len, ol._queue)))
            self.assertLessEqual(ol._bytes, 32_000_000)
            self.assertGreater(len(ol._queue), 400)
            ol.shutdown()

    def script(self, host, code):
        """Runs a script with a client `ol` of `host` in a process of its own."""
        setup = f"import os\nfrom openlens import OpenLens\nol = OpenLens(host={host!r}, key='k', timeout=2)\n"
        env = {**os.environ, "PYTHONPATH": os.path.dirname(os.path.dirname(openlens.__file__))}
        return subprocess.run([sys.executable, "-B", "-c", setup + code], env=env, timeout=30, check=True)

    def test_a_script_that_ends_without_shutdown_sends_its_events(self):
        with server() as (host, batches):
            self.script(host, "for i in range(1010): ol.capture('u1', f'e{i}')")
            self.assertEqual([n for b in batches for n in names(b)], [f"e{i}" for i in range(1010)])
            batches.clear()
            # Once, and an event captured after a shutdown too.
            self.script(host, "ol.capture('u1', 'a'); ol.shutdown(); ol.capture('u1', 'b')")
            self.assertEqual([names(b) for b in batches], [["a"], ["b"]])

    @unittest.skipUnless(hasattr(os, "fork"), "no fork on this system")
    def test_a_script_that_forks_sends_the_events_of_each_process_once(self):
        with server() as (host, batches):
            self.script(
                host,
                "ol.capture('u1', 'parent')\n"
                "pid = os.fork()\n"
                "if pid: os.waitpid(pid, 0)\n"
                "else: ol.capture('u1', 'child')\n",
            )
        self.assertEqual(sorted(n for b in batches for n in names(b)), ["child", "parent"])

    def test_the_workers_of_multiprocessing_send_their_events_when_they_end(self):
        # A file: a worker that is not forked imports it.
        code = (
            "import multiprocessing, sys\n"
            "from openlens import OpenLens\n"
            "ol = OpenLens(host=sys.argv[1], key='k', timeout=2)\n"
            "def work(name): ol.capture('u1', name)\n"
            "if __name__ == '__main__':\n"
            "    context = multiprocessing.get_context(sys.argv[2])\n"
            "    ol.capture('u1', 'parent')\n"
            "    process = context.Process(target=work, args=('process',))\n"
            "    process.start()\n"
            "    process.join()\n"
            "    pool = context.Pool(2)\n"
            "    pool.map(work, ['a', 'b', 'c'])\n"
            "    pool.close()\n"
            "    pool.join()\n"
        )
        env = {**os.environ, "PYTHONPATH": os.path.dirname(os.path.dirname(openlens.__file__))}
        with tempfile.TemporaryDirectory() as folder:
            script = os.path.join(folder, "workers.py")
            with open(script, "w") as f:
                f.write(code)
            for method in multiprocessing.get_all_start_methods():
                with self.subTest(method), server() as (host, batches):
                    subprocess.run([sys.executable, "-B", script, host, method], env=env, timeout=60, check=True)
                    self.assertEqual(sorted(n for b in batches for n in names(b)), ["a", "b", "c", "parent", "process"])

    def test_a_process_forked_without_the_hooks_of_python_starts_afresh(self):
        with server() as (host, batches):
            ol = OpenLens(host=host, key="k", flush_at=2, flush_interval=60)
            ol.capture("u1", "parent")
            # What uWSGI's child sees: another pid, no thread, and maybe a lock
            # that a thread of its parent held.
            wake, thread = ol._wake, ol._thread
            held = threading.Thread(target=ol._lock.acquire)
            held.start()
            held.join()
            pid = os.getpid() + 1
            with mock.patch.object(os, "getpid", lambda: pid):
                done = threading.Thread(target=lambda: [ol.capture("u1", "a"), ol.capture_exception(ValueError("b"))], daemon=True)
                done.start()
                done.join(10)
                self.assertFalse(done.is_alive())
                self.assertTrue(wait_for(lambda: batches), "a thread of its own")
                ol.shutdown()
            self.assertEqual([names(b) for b in batches], [["a", "$error"]])
            wake.put(None)
            thread.join(10)

    def test_a_signal_handler_may_capture_whatever_the_thread_was_doing(self):
        ol = OpenLens(host="http://127.0.0.1:9", key="k", flush_at=1, flush_interval=60, timeout=1)

        def interrupted():
            with ol._lock:  # held by the thread that the handler interrupts
                ol.capture("u1", "a")
                ol.shutdown()

        t = threading.Thread(target=interrupted, daemon=True)
        t.start()
        t.join(10)
        self.assertFalse(t.is_alive())
        self.assertEqual(ol._deadline, math.inf)

    def test_a_thread_that_ended_is_replaced(self):
        with server() as (host, batches):
            ol = OpenLens(host=host, key="k", flush_at=1, flush_interval=60)
            with mock.patch.object(ol, "_send", side_effect=SystemExit):  # what a handler may raise
                ol.capture("u1", "a")
                ol._thread.join(10)
            ol.capture("u1", "b")
            self.assertTrue(wait_for(lambda: batches))
            ol.shutdown()
        self.assertEqual([n for b in batches for n in names(b)], ["a", "b"])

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

    def test_an_error_handler_may_capture_and_shut_down(self):
        calls = []

        def handler(e):
            calls.append(e)
            ol.capture("u1", "noted")
            ol.shutdown()

        with server(lambda n: 400) as (host, batches):
            ol = OpenLens(host=host, key="k", flush_at=1, flush_interval=60, on_error=handler)
            ol.capture("u1", "a")
            self.assertTrue(wait_for(lambda: calls and ol._sender is None))
            time.sleep(0.2)
            self.assertLessEqual(len(batches), 2, "no request for each report")
            self.assertLessEqual(len(calls), 2, "nor a report for each report")
            self.assertEqual(ol._deadline, math.inf)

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
