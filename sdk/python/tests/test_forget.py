"""Erasing a person (D-300, D-301, D-320): the one call whose outcome the app
must learn."""

import threading
import traceback
import unittest
import urllib.error
import urllib.parse
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from unittest import mock

import openlens
from openlens import ForgetError, OpenLens

TOKEN = "olt_s3cr3t"
DONE = (200, {}, b'{"done":true}')


class Clock:
    """Goes forward by what is waited, at once."""

    def __init__(self):
        self.now = 0.0
        self.waits = []

    def monotonic(self):
        return self.now

    def sleep(self, seconds):
        self.waits.append(seconds)
        self.now += seconds


@contextmanager
def server(*answers):
    """A server that gives each answer (status, headers, body; None: it hangs
    up) in turn, the last one again and again; yields its address, the calls it
    got and the clock of the SDK."""
    calls = []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def answer(self):
            calls.append((self.command, self.path, dict(self.headers)))
            answer = answers[min(len(calls), len(answers)) - 1]
            if answer is None:
                self.close_connection = True
                return
            status, headers, body = answer
            self.send_response(status)
            for name, value in headers.items():
                self.send_header(name, value)
            self.end_headers()
            self.wfile.write(body)

        do_DELETE = do_GET = answer

    srv = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    srv.daemon_threads = True
    threading.Thread(target=srv.serve_forever, args=(0.02,), daemon=True).start()
    clock = Clock()
    try:
        with mock.patch.object(openlens, "time", clock):
            yield f"http://127.0.0.1:{srv.server_port}", calls, clock
    finally:
        srv.shutdown()
        srv.server_close()


class ForgetTest(unittest.TestCase):
    def client(self, host, **options):
        return OpenLens(host=host, key="pk_t", **{"project": "shop", "erase_token": TOKEN, "on_error": self.told.append, **options})

    def setUp(self):
        self.told = []

    def refusal(self, call):
        with self.assertRaises(ForgetError) as raised:
            call()
        return raised.exception

    def test_it_names_the_person_in_one_segment_says_why_and_sends_the_erase_token_only(self):
        with server(DONE) as (host, calls, _):
            ol = self.client(f"{host}/", token="olt_w", erase_token=f"{TOKEN}\n")
            odd = "a/b c?d#e&f=%+é!'()*:;,@$[]"
            self.assertIsNone(ol.forget(f" {odd} "))
            ol.forget(42, "withdraw")
        self.assertEqual([c[0] for c in calls], ["DELETE", "DELETE"])
        self.assertRegex(calls[0][1], r"^/api/projects/shop/people/[A-Za-z0-9_.~%-]+/forget\?reason=leave$")
        self.assertEqual(urllib.parse.unquote(calls[0][1].split("/")[5]), odd, "without the spaces around, as in an event")
        self.assertEqual(calls[1][1], "/api/projects/shop/people/42/forget?reason=withdraw")
        for _, _, headers in calls:
            headers = {k.lower(): v for k, v in headers.items()}
            self.assertEqual(headers["authorization"], f"Bearer {TOKEN}")
            self.assertNotIn("x-openlens-key", headers)

    def test_it_names_the_person_as_the_events_do(self):
        for who, sent in [
            ("\x1f42", "%1F42"),  # another person than 42: the server keeps it
            ("\xa0\x85u1\u2003\n", "u1"),
            ("u\ud83d", "u%3F"),  # half of an emoji
        ]:
            with self.subTest(who), server(DONE) as (host, calls, _):
                self.client(host).forget(who)
                self.assertEqual(calls[0][1], f"/api/projects/shop/people/{sent}/forget?reason=leave")

    def test_it_sends_the_same_call_again_until_it_is_done(self):
        answers = [(503, {"Retry-After": "60"}, b"later"), None, (429, {"Retry-After": "7"}, b""), (504, {}, b""), DONE]
        with server(*answers) as (host, calls, clock):
            self.client(host).forget("u1", "withdraw")
        self.assertEqual(len(calls), 5)
        self.assertEqual(len({c[1] for c in calls}), 1, "the same call")
        self.assertEqual(clock.waits[0], 60)
        self.assertTrue(clock.waits[1] >= 1 and clock.waits[2] >= 7 and clock.waits[3] >= 1, clock.waits)

    def test_it_never_says_that_it_is_done_when_it_is_not(self):
        for answer, text in [
            *[((status, {}, b"no"), f"HTTP {status}") for status in (400, 401, 403, 404)],
            ((200, {}, b"<html>Sign in</html>"), "not as OpenLens does"),
            ((200, {}, b'{"done":false}'), "not as OpenLens does"),
            ((200, {}, b"null"), "not as OpenLens does"),
            ((204, {}, b""), "HTTP 204"),
            (
                (301, {"Location": "https://new.example.com/ol/api/projects/shop/people/u%2F42/forget?reason=leave"}, b""),
                "a redirect to https://new.example.com/ol: ",
            ),
            ((302, {"Location": "https://sso.example.com/login/u%2F42"}, b""), "a redirect to https://sso.example.com: "),
            ((307, {"Location": "/login/u%2F42"}, b""), "a redirect to http://127.0.0.1:"),
        ]:
            with self.subTest(answer), server(answer, DONE) as (host, calls, _):
                e = self.refusal(lambda: self.client(host).forget("u/42"))
                self.assertEqual((e.status, e.retryable), (answer[0], False))
                self.assertIn(text, str(e))
                self.assertNotRegex(str(e), "u(/|%2F)42")
                self.assertEqual(len(calls), 1, "asked once, and no redirect followed")

    def test_it_gives_up_in_the_end_and_says_that_it_may_be_sent_again(self):
        for answer in [(503, {"Retry-After": "60"}, b""), (500, {}, b""), None]:
            with self.subTest(answer), server(answer) as (host, calls, clock):
                e = self.refusal(lambda: self.client(host).forget("u1"))
                self.assertEqual((e.status, e.retryable), (answer[0] if answer else 0, True))
                self.assertGreater(len(calls), 1)
                self.assertLessEqual(sum(clock.waits), 300)
        # No use to wait for longer than that.
        with server((503, {"Retry-After": "3600"}, b"")) as (host, calls, clock):
            self.assertEqual(self.refusal(lambda: self.client(host).forget("u1")).status, 503)
            self.assertEqual(clock.waits, [])

    def test_it_asks_nothing_without_a_person_a_reason_it_knows_or_its_token(self):
        with server(DONE) as (host, calls, _):
            for args in [("",), ("  ",), (None,), ("u1", "bye"), ("u1", ""), ("u1", None)]:
                e = self.refusal(lambda: self.client(host).forget(*args))
                self.assertEqual((e.status, e.retryable), (0, False))
            for token in [None, "", " \n", "olt_a\nolt_b", "olt_é"]:
                e = self.refusal(lambda: self.client(host, erase_token=token, token="olt_w").forget("u1"))
                self.assertIn("erase_token", str(e))
                self.assertNotIn("olt_", str(e))
        self.assertEqual(calls, [])

    def test_the_token_and_the_person_are_in_no_error_nor_in_the_text_of_the_client(self):
        ol = self.client("http://127.0.0.1:9")
        failure = urllib.error.URLError(OSError(f"Bearer {TOKEN} /people/u42/forget"))
        with mock.patch.object(openlens, "time", Clock()), mock.patch.object(openlens, "_send_to_host", side_effect=failure):
            e = self.refusal(lambda: ol.forget("u42"))
        self.assertIn("OSError", str(e))
        for text in ["".join(traceback.format_exception(type(e), e, e.__traceback__)), repr(e), repr(ol), str(ol)]:
            self.assertNotIn(TOKEN, text)
        self.assertNotIn("u42", f"{e!r} {e.__cause__!r} {e.__context__!r}")
        self.assertEqual((self.told, ol._queue), ([], []), "the caller has the error, and nothing else is sent")


if __name__ == "__main__":
    unittest.main()
