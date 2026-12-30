"""OpenLens server SDK for Python: a thin client over the HTTP API.

Standard library only. Events are queued and sent in batches from a
background thread, started by the first event of each process, and what is
left goes when the process ends; errors never raise into the app (they go to
`on_error`), except those of `forget`.

    from openlens import OpenLens
    ol = OpenLens(host="https://lens.example.com", key="pk_...", release="v1.4.2")
    ol.identify("42", role="owner", account="acme")
    ol.capture("42", "invoice_sent")
    if ol.is_enabled("new-billing", "42", role="owner"):
        ...
    ol.shutdown()

Server errors: `ol.capture_exception(err)` in an `except` block, or
`ol.capture_uncaught()` once at start-up for crashes.
"""

from __future__ import annotations

import atexit
import copy
import http.client
import json
import math
import os
import queue
import re
import sys
import sysconfig
import threading
import time
import traceback
import urllib.error
import urllib.parse
import urllib.request
import uuid
import weakref
from datetime import date, datetime, time as clock_time, timezone
from typing import Any, Callable, Dict, Mapping, Optional, Union

__all__ = ["ForgetError", "OpenLens", "detect_release", "request_context", "SERVER_ID", "SESSION_HEADER"]
__version__ = "0.1.0"

#: The distinct id of events that belong to no user (server errors).
SERVER_ID = "$server"
#: The header the browser SDK adds to its own requests: the session id.
SESSION_HEADER = "x-openlens-session"
#: What it says when the browser SDK measures the person anonymously (D-331).
_ANONYMOUS = "$anonymous"
#: Variables hosts set to the deployed commit, in order of preference (#495).
COMMIT_VARS = (
    "SOURCE_COMMIT",
    "GITHUB_SHA",
    "VERCEL_GIT_COMMIT_SHA",
    "CF_PAGES_COMMIT_SHA",
    "RENDER_GIT_COMMIT",
    "HEROKU_SLUG_COMMIT",
)
#: At most this many errors with one message per minute.
MAX_SAME_ERROR = 5
#: Events kept while the server is away: past it, the oldest go.
MAX_AWAY = 5000
#: Events and bytes that may wait at all, in a burst: a bound on memory.
MAX_QUEUE = 50_000
MAX_QUEUE_BYTES = 32_000_000
#: Most events and bytes in one request: the server takes 1,000 and 1 MiB.
MAX_BATCH = 500
MAX_BODY = 900_000
#: How long `forget` sends the same call again, and how long it waits for one
#: answer: OpenLens answers within 2 minutes.
FORGET_SECONDS = 300.0
FORGET_ANSWER_SECONDS = 130.0
#: Deepest value the server stores: 1 for a text or a number, and 1 more for
#: each list or mapping around it.
MAX_DEPTH = 10
#: Most bytes the server stores of one event's properties.
MAX_PROPERTIES = 64 * 1024
#: Properties it stores apart: they do not count in that size.
_APART = {"$current_url", "$pathname", "$feature", "$role", "$account", "$plan", "$environment", "$release", "$flags"}
#: Events whose long texts it cuts itself.
_CUT = {"$feedback", "$mood", "$mood_shown", "$ai_outcome", "$search", "invite_sent", "invite_accepted"}

_FULL_SHA = re.compile(r"^[0-9a-fA-F]{13,64}$")
_TRACEPARENT = re.compile(r"^([0-9a-f]{2})-([0-9a-f]{32})-([0-9a-f]{16})-[0-9a-f]{2}$")
_TRACE_ID = re.compile(r"^[0-9a-f]{32}$")
_SESSION_ID = re.compile(r"^[A-Za-z0-9_-]{1,100}$")
_LIB_DIRS = tuple(
    os.path.normcase(os.path.abspath(d)) + os.sep
    for d in {sysconfig.get_paths().get("stdlib"), sysconfig.get_paths().get("platstdlib")}
    if d
)


def detect_release(env: Mapping[str, str]) -> Optional[str]:
    """The release the host exposes: the deployed commit (shortened to 12
    characters when it is a full hash), else None."""
    for name in COMMIT_VARS:
        v = (env.get(name) or "").strip()
        if v:
            return v[:12].lower() if _FULL_SHA.match(v) else v[:200]
    return None


def request_context(headers: Mapping[str, str]) -> Dict[str, Any]:
    """`trace_id` of the incoming W3C `traceparent` (read, never written)
    and `session_id` from the browser SDK's `x-openlens-session` header,
    or `anonymous` when that header says so, for `capture_exception`. Header
    names are matched case-insensitively."""
    h = {str(k).lower(): v for k, v in headers.items()}
    ctx: Dict[str, Any] = {}
    m = _TRACEPARENT.match(str(h.get("traceparent") or "").strip())
    if m and m.group(1) != "ff" and m.group(2).strip("0") and m.group(3).strip("0"):
        ctx["trace_id"] = m.group(2)
    sid = str(h.get(SESSION_HEADER) or "").strip()
    if _SESSION_ID.match(sid):
        ctx["session_id"] = sid
    if sid == _ANONYMOUS:
        ctx["anonymous"] = True
    return ctx


def _app_frame(tb: Any) -> Optional[str]:
    """The innermost frame outside installed packages and the standard
    library, as `file:line:0`: the error's group is its message @ this file."""
    for f in reversed(traceback.extract_tb(tb, limit=50)):
        name = f.filename or ""
        if not name or name.startswith("<"):
            continue
        norm = os.path.normcase(os.path.abspath(name))
        if "site-packages" in norm or "dist-packages" in norm or norm.startswith(_LIB_DIRS):
            continue
        return f"{name}:{f.lineno or 0}:0"
    return None


def _now() -> str:
    return datetime.now(timezone.utc).isoformat().replace("+00:00", "Z")


def _moment(v: Any) -> str:
    """A date and time as RFC 3339, the only form the server reads. Without
    a time zone it is UTC, as `datetime.utcnow()` gives it."""
    if isinstance(v, datetime):
        return (v.replace(tzinfo=timezone.utc) if v.utcoffset() is None else v).isoformat()
    if isinstance(v, date):
        return f"{v.isoformat()}T00:00:00Z"
    return v.isoformat() if hasattr(v, "isoformat") else str(v)


def _plain(v: Any, inside: int = 0) -> Any:
    """`v` as JSON can hold it: a date in RFC 3339, another type as its text.
    Raises for what has no such form: not a finite number, a list that is too
    deep (one that contains itself is), a `__str__` that fails."""
    if inside >= MAX_DEPTH:
        raise ValueError("too deep")
    if v is None or isinstance(v, (bool, str)):
        return v
    if isinstance(v, (int, float)):
        if not math.isfinite(v):  # raises for an int that no float can hold
            raise ValueError("not a finite number")
        return v
    if isinstance(v, (Mapping, list, tuple, set, frozenset)):
        inside += 1
        if isinstance(v, Mapping):
            return {k if isinstance(k, str) else str(k): _plain(x, inside) for k, x in v.items()}
        return [_plain(x, inside) for x in v]
    if isinstance(v, datetime):
        return _moment(v)
    return v.isoformat() if isinstance(v, (date, clock_time)) else str(v)


def _encode(v: Any) -> bytes:
    """JSON as the server measures it. Half of a character, as in a file name
    that is not UTF-8, would make it refuse the whole body."""
    return json.dumps(v, ensure_ascii=False, separators=(",", ":")).encode("utf-8", "replace")


def _fits(event: str, line: bytes, props: dict[str, Any]) -> bool:
    """Would the server store an event of this size?"""
    if len(line) <= MAX_PROPERTIES or event in _CUT:
        return True
    apart = {k for k in _APART if isinstance(props.get(k), (str, int, float))}
    return len(_encode({k: v for k, v in props.items() if k not in apart})) <= MAX_PROPERTIES


# What a token is made of: anything else in a header is an error.
_TOKEN = re.compile(r"[!-~]+")


class ForgetError(Exception):
    """What `forget` raises: OpenLens did not say that the person is erased.
    `status` is its answer, 0 without one; `retryable`: the same call may work
    later. Its text has neither the person's id nor the token."""

    def __init__(self, message: str, status: int = 0, retryable: bool = False) -> None:
        super().__init__(message)
        self.status = status
        self.retryable = retryable


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    """What is sent goes to the host given, nowhere else: urllib makes a
    redirected POST a GET without the events, which any page answers, and gives
    the token to where it leads. A redirect is then an error."""

    def redirect_request(self, *args: Any, **kwargs: Any) -> None:
        return None


def _send_to_host(req: urllib.request.Request, timeout: float) -> Any:
    """As `urlopen` does, without following a redirect: through the opener that
    the app installed (its proxy, its certificates), if it did."""
    installed = getattr(urllib.request, "_opener", None)
    if not isinstance(installed, urllib.request.OpenerDirector):
        return urllib.request.build_opener(_NoRedirect).open(req, timeout=timeout)
    opener = urllib.request.OpenerDirector()
    opener.addheaders = installed.addheaders
    opener.add_handler(_NoRedirect())
    for h in installed.handlers:
        if isinstance(h, urllib.request.HTTPRedirectHandler):
            continue
        # A copy: a handler belongs to one opener, and may call it again.
        own = copy.copy(h)
        if isinstance(h, urllib.request.ProxyHandler) and hasattr(h, "proxies"):
            # It keeps its class, which may be the app's. Its `http_open` and
            # the like still call the original: these are made again.
            urllib.request.ProxyHandler.__init__(own, h.proxies)
        opener.add_handler(own)
    return opener.open(req, timeout=timeout)


def _leads_to(location: Optional[str], url: str, path: str) -> str:
    """" to <address>" for a redirect of `url`: the one to give as `host` when
    it leads to the same `path`, else the site alone. Never its query, nor
    another path: they may name someone."""
    try:
        to = urllib.parse.urlsplit(urllib.parse.urljoin(url, location or ""))
        if not location or not to.hostname:
            return ""
        base = to.path[: -len(path)] if to.path.endswith(path) else ""
        return f" to {to.scheme}://{to.netloc.rpartition('@')[2]}{base}"
    except ValueError:
        return ""


# What the server takes away around an id: `strip()` also takes U+001C to
# U+001F, which would name another person.
_AROUND = "\t\n\v\f\r \x85\xa0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000"


def _segment(text: str) -> str:
    """One segment of a path, with every reserved character encoded. Half of a
    character is replaced, as in the events."""
    return urllib.parse.quote(text, safe="", errors="replace")


def _is_done(answer: bytes) -> bool:
    """Does this answer to `forget` say that the person is erased?"""
    try:
        return json.loads(answer).get("done") is True
    except Exception:  # noqa: BLE001 - not JSON, or another one
        return False


def _silent(e: Exception) -> None:
    """The `on_error` of an app that gives none."""


def _refused_by(answer: bytes) -> Optional[int]:
    """How many events the server took but could not store: a name or an id too
    long. None when the answer is not the one of `/capture`: a page that
    something in front of it gave."""
    try:
        said = json.loads(answer)
        return len(said.get("rejected") or []) if isinstance(said["accepted"], int) else None
    except Exception:  # noqa: BLE001 - not JSON, or another one
        return None


_CLIENTS: weakref.WeakSet[OpenLens] = weakref.WeakSet()


def _after_fork() -> None:
    for client in list(_CLIENTS):
        client._reset()


# A forked worker (gunicorn --preload, Celery) has none of its parent's
# threads, and maybe a lock that one of them held. What forks without Python
# (uWSGI) does not call this: see `_own`.
if hasattr(os, "register_at_fork"):
    os.register_at_fork(after_in_child=_after_fork)


def _at_exit() -> None:
    for client in list(_CLIENTS):
        # Events came since the last shutdown(), if there was one.
        if client._wake:
            client.shutdown()


# A script that ends without shutdown(): a daemon thread ends with it.
atexit.register(_at_exit)
_worker = 0  # the process that `_at_worker_exit` was last called in


def _at_worker_exit() -> None:
    """A worker of multiprocessing leaves without `atexit`, unless it was
    spawned. It runs the finalizers of multiprocessing instead, those that it
    set itself."""
    global _worker
    util = sys.modules.get("multiprocessing.util")
    process = sys.modules.get("multiprocessing.process")
    if util and process and process.parent_process() and _worker != os.getpid():
        _worker = os.getpid()
        util.Finalize(None, _at_exit, exitpriority=-100)  # after those of the app


class OpenLens:
    def __init__(
        self,
        host: str,
        key: str,
        release: Optional[str] = None,
        environment: Optional[str] = None,
        flush_at: int = 50,
        flush_interval: float = 5.0,
        timeout: float = 5.0,
        on_error: Optional[Callable[[Exception], None]] = None,
        token: Optional[str] = None,
        project: str = "default",
        erase_token: Optional[str] = None,
    ) -> None:
        if not host or not key:
            raise ValueError("OpenLens: host and key are required")
        self.host = host.rstrip("/")
        self.key = key
        # An API token with the `write` scope on this project, for
        # `subscription()` only (#1102): a secret, unlike the key.
        self.token = token
        # Another one, with the `erase` scope, for `forget()` only.
        self._erase_token = (erase_token or "").strip()
        self.project = project
        # An explicit release wins; else what the host exposes (#495).
        self.release = release or detect_release(os.environ)
        self.environment = environment or os.environ.get("OPENLENS_ENVIRONMENT", "production")
        self.flush_at = flush_at
        self.timeout = 5.0 if timeout is None else timeout
        self.on_error = on_error or _silent
        self._interval = flush_interval
        self._seen_minute = -1
        self._seen_errors: dict[str, int] = {}
        self._reset()
        _CLIENTS.add(self)

    def _reset(self) -> None:
        """An empty queue and no thread: a new client, or a forked process,
        whose parent sends the events it had queued."""
        self._queue: list[bytes] = []  # each event as JSON
        self._bytes = 0
        self._dropped = 0  # by the full queue, since the last report
        # The queue and the fields below. Taken again by its own thread when a
        # signal handler captures: so is a SimpleQueue, not an Event.
        self._lock = threading.RLock()
        # The background thread runs as long as `_wake` is the one it was
        # given; None: the next event starts one.
        self._wake: Optional[queue.SimpleQueue[None]] = None
        self._thread: Optional[threading.Thread] = None
        # The last request failed and its events are queued again: the
        # thread tries again at its interval, a full queue does not wake it.
        self._failing = False
        # What `on_error` was told of an answer that is not OpenLens's: a
        # mistake of the settings is said once, until OpenLens answers.
        self._misled: Optional[str] = None
        self._send_lock = threading.Lock()  # one request at a time
        self._sender: Optional[int] = None  # the thread that holds it
        self._deadline = math.inf  # when shutdown() stops starting requests
        self._closing: Optional[int] = None  # the thread that is in shutdown()
        # Last: another thread that reads it takes the lock above.
        self._pid = os.getpid()

    def _own(self) -> None:
        """Start afresh in a process that was forked without `_after_fork`."""
        if self._pid != os.getpid():
            self._reset()

    def capture(self, distinct_id: str, event: str, properties: Optional[dict[str, Any]] = None) -> None:
        """Record an event for a user."""
        self._push(distinct_id, event, properties, None)

    def _push(self, distinct_id: str, event: str, properties: Optional[dict[str, Any]], session_id: Optional[str]) -> None:
        try:
            if not distinct_id or not event:
                return
            self._own()
            props: dict[str, Any] = {"$lib": "python", "$environment": self.environment}
            if self.release:
                props["$release"] = self.release
            # Copied now: the app may change its lists before they are sent.
            for k, v in (properties or {}).items():
                try:
                    props[k if isinstance(k, str) else str(k)] = _plain(v)
                except Exception:  # noqa: BLE001 - costs this property only
                    self._report(ValueError(f'OpenLens: property "{k}" of "{event}" left out: it cannot be written as JSON, or nests too deep'))
            item = {
                "event": str(event),
                "distinct_id": str(distinct_id),
                "uuid": str(uuid.uuid4()),
                "timestamp": _now(),
                "properties": props,
            }
            if session_id:
                item["session_id"] = session_id
            line = _encode(item)
            if not _fits(str(event), line, props):
                self._report(ValueError(f'OpenLens: event "{event}" dropped: its properties pass 64 KB'))
                return
            failed = None
            with self._lock:
                self._queue.append(line)
                self._bytes += len(line)
                self._bound()
                if self._wake is None or not (self._thread and self._thread.is_alive()):
                    failed = self._start()
                # Not for an error handler that captures: it would go on for ever.
                full = len(self._queue) >= self.flush_at and self._sender != threading.get_ident()
                if self._wake and full and not self._failing and self._wake.empty():
                    self._wake.put(None)
            if failed:
                self._report(failed)
        except Exception as e:  # noqa: BLE001 - never raise into the app
            self._report(e)

    def _bound(self) -> None:
        """Keep the latest events (under the lock)."""
        over = len(self._queue) - (MAX_AWAY if self._failing else MAX_QUEUE)
        if over > 0:
            self._cut(over)
        while self._bytes > MAX_QUEUE_BYTES and self._queue:
            self._cut(1)

    def _cut(self, n: int) -> None:
        self._bytes -= sum(map(len, self._queue[:n]))
        del self._queue[:n]
        self._dropped += n

    def _start(self) -> Optional[Exception]:
        """Start the background thread (under the lock)."""
        self._wake = queue.SimpleQueue()
        self._thread = threading.Thread(target=self._loop, args=(self._wake,), name="openlens", daemon=True)
        try:
            self._thread.start()
            _at_worker_exit()
            return None
        except Exception as e:  # noqa: BLE001 - no thread left, or the interpreter is stopping
            self._wake = self._thread = None
            return e

    def feature(self, distinct_id: str, key: str, properties: Optional[dict[str, Any]] = None) -> None:
        """Mark a use of a feature (a task start)."""
        self.capture(distinct_id, "$feature", {**(properties or {}), "$feature": key})

    def ai_outcome(
        self,
        distinct_id: str,
        feature: str,
        outcome: str,
        prompt_version: Optional[str] = None,
        model: Optional[str] = None,
        id: Optional[str] = None,
        session_id: Optional[str] = None,
    ) -> None:
        """What became of one answer of an AI feature: shown, accepted,
        edited, rejected, retried or abandoned. Never the prompt nor the
        answer. `id` is your own id of the answer (its outcomes count once);
        `session_id` comes from `request_context(headers)`.
        """
        labels = {"$about": feature, "$outcome": outcome, "$prompt_version": prompt_version, "$model": model, "$interaction": id}
        sid = session_id if session_id and _SESSION_ID.match(session_id) else None
        self._push(distinct_id, "$ai_outcome", {k: v for k, v in labels.items() if v is not None}, sid)

    def identify(
        self,
        distinct_id: str,
        role: Optional[str] = None,
        account: Optional[str] = None,
        plan: Optional[str] = None,
        created_at: Any = None,
        seats: Optional[int] = None,
        display_name: Optional[str] = None,
    ) -> None:
        """Set the user's role (and account, plan): what OpenLens slices every KPI by.

        ``created_at`` (an RFC 3339 string or a ``datetime``, UTC when it has no
        time zone) is when the account was created: its signup, so a user who
        signed up before the wiring is not counted as new. ``seats`` is how
        many the account pays. ``display_name`` is the name that the pages show
        instead of the id: only when you give it, and never an email address."""
        p: dict[str, Any] = {k: v for k, v in (("$role", role), ("$account", account), ("$plan", plan)) if v}
        if created_at:
            p["$created_at"] = _moment(created_at)
        if isinstance(seats, int):
            p["$seats"] = seats
        if display_name is not None:
            p["$display_name"] = display_name
        self.capture(distinct_id, "$identify", p)

    def is_enabled(
        self,
        flag: str,
        distinct_id: str,
        role: Optional[str] = None,
        account: Optional[str] = None,
        plan: Optional[str] = None,
        properties: Optional[Dict[str, Any]] = None,
    ) -> bool:
        """Is a flag on for this user? False on any error. `plan` and
        `properties` feed the flag's rules (never stored)."""
        try:
            q = {"key": self.key, "distinct_id": str(distinct_id)}
            if role:
                q["role"] = role
            if account:
                q["account"] = account
            if plan:
                q["plan"] = plan
            for k, v in list((properties or {}).items())[:20]:
                if v is not None and v != "":
                    q[f"p.{str(k).lower()}"] = str(v).lower() if isinstance(v, bool) else str(v)
            url = f"{self.host}/flags?{urllib.parse.urlencode(q)}"
            with urllib.request.urlopen(url, timeout=self.timeout) as r:
                flags = json.loads(r.read().decode("utf-8")).get("flags", [])
            return isinstance(flags, list) and flag in flags
        except Exception as e:  # noqa: BLE001 - never raise into the app
            self._fail(e)
            return False

    def check_in(
        self,
        slug: str,
        status: Optional[str] = None,
        ms: Optional[float] = None,
        expect_every: Optional[float] = None,
    ) -> bool:
        """Job check-in (#609): call it at the end of a cron or background
        job, so OpenLens alerts when the job does not run, fails or gets
        slower. `status` is "ok" (default) or "error", `ms` the run's
        duration, `expect_every` the seconds between runs (instead of the
        schedule OpenLens learns). Sent at once; False on any error, never
        raises."""
        try:
            q: dict[str, str] = {}
            if status:
                q["status"] = status
            if ms is not None:
                q["ms"] = str(max(0, round(ms)))
            if expect_every is not None:
                q["expectEvery"] = str(round(expect_every))
            url = f"{self.host}/check-in/{urllib.parse.quote(str(slug), safe='')}"
            if q:
                url += f"?{urllib.parse.urlencode(q)}"
            req = urllib.request.Request(url, data=b"", method="POST", headers={"x-openlens-key": self.key})
            with _send_to_host(req, self.timeout) as r:
                r.read()
            return True
        except Exception as e:  # noqa: BLE001 - never raise into the app
            self._fail(e)
            return False

    def subscription(
        self,
        account: str,
        amount: float,
        currency: str,
        status: str,
        subscription: Optional[str] = None,
        plan: Optional[str] = None,
        interval: Optional[str] = None,
        seats: Optional[int] = None,
        at: Optional[Union[str, datetime]] = None,
    ) -> bool:
        """What a subscription became (#1102): call it from your billing
        webhooks. Sent at once with the client's `token`, never with the
        public key. `amount` is what one `interval` ("month", "quarter" or
        "year") costs, seats included, in units of the currency (49.9, not
        4990); `status` is "trialing", "active", "past_due", "paused" or
        "canceled". `at` as a datetime is UTC when it has no time zone. No
        card and no billing address. False on any error, never raises."""
        try:
            token = str(self.token or "").strip()
            # Checked here: http.client says a token it cannot send in its error.
            if not _TOKEN.fullmatch(token):
                raise ValueError("OpenLens: subscription() needs the client's token: an API token with the `write` scope")
            body = {
                "account": account,
                "subscription": subscription,
                "plan": plan,
                "amount": amount,
                "currency": currency,
                "interval": interval,
                "status": status,
                "seats": seats,
                "at": _moment(at) if isinstance(at, date) else at,
                "environment": self.environment,
            }
            data = json.dumps({k: v for k, v in body.items() if v is not None}).encode()
            url = f"{self.host}/api/projects/{urllib.parse.quote(self.project, safe='')}/subscriptions"
            headers = {"content-type": "application/json", "authorization": f"Bearer {token}"}
            req = urllib.request.Request(url, data=data, method="POST", headers=headers)
            with _send_to_host(req, self.timeout) as r:
                r.read()
            return True
        except Exception as e:  # noqa: BLE001 - never raise into the app
            self._fail(e)
            return False

    def forget(self, who: str, reason: str = "leave") -> None:
        """Erase a person: what they did, their profile, their recordings,
        and the rest of the list in docs/privacy.md (D-300, D-301). What your
        team wrote about them, such as a ticket, stays. "leave": they close
        their account, and nothing about this id is ever kept again.
        "withdraw": they take back the detailed measurement, and may accept
        again later; change the mode in the browser first.

        The one call that raises: it returns only once OpenLens says that it
        is done, and raises a `ForgetError` otherwise. It sends the same call
        again for up to 5 minutes, so call it from a job that can run again,
        not from a request."""
        who = "" if who is None else str(who).strip(_AROUND)  # as the id of an event is
        if not who:
            raise ForgetError("OpenLens: forget() needs the id of a person")
        if reason not in ("leave", "withdraw"):
            raise ForgetError('OpenLens: forget() takes the reason "leave" or "withdraw"')
        if not _TOKEN.fullmatch(self._erase_token):
            raise ForgetError("OpenLens: forget() needs the client's erase_token: an API token with the `erase` scope")
        path = f"/api/projects/{_segment(self.project)}/people/{_segment(who)}/forget"
        end = time.monotonic() + FORGET_SECONDS
        pause = 1.0
        while True:
            left = max(1.0, end - time.monotonic())
            error, after = self._try_forget(path, reason, min(left, FORGET_ANSWER_SECONDS))
            if error is None:
                return
            wait = max(pause, after)
            if not error.retryable or time.monotonic() + wait >= end:
                raise error
            time.sleep(wait)
            pause = min(2 * pause, 60.0)

    def _try_forget(self, path: str, reason: str, timeout: float) -> tuple[Optional[ForgetError], float]:
        """One call of `forget`: why it is not done, and how many seconds the
        server asks to wait. What urllib raises is never shown, nor kept as the
        cause: it may hold the address or the token."""
        url = f"{self.host}{path}"
        after = 0.0
        try:
            req = urllib.request.Request(f"{url}?reason={reason}", method="DELETE", headers={"authorization": f"Bearer {self._erase_token}"})
            with _send_to_host(req, timeout) as r:
                status, answer = r.status, r.read()
        except urllib.error.HTTPError as e:
            status, answer = e.code, b""
            asked = e.headers.get("retry-after") or ""
            if re.fullmatch(r"[0-9]{1,6}", asked):
                after = float(asked)
            to = _leads_to(e.headers.get("location"), url, path)
            e.close()
            if 300 <= status < 400:
                return ForgetError(f"OpenLens: forget() answered HTTP {status}, a redirect{to}: `host` must be the final address of OpenLens", status), 0
        except Exception as e:  # noqa: BLE001 - whatever it is, it is not done
            why = e.reason if isinstance(e, urllib.error.URLError) and isinstance(e.reason, Exception) else e
            again = isinstance(e, (OSError, http.client.HTTPException))
            return ForgetError(f"OpenLens: forget() got no answer: {type(why).__name__}", 0, again), 0
        if status != 200:
            return ForgetError(f"OpenLens: forget() answered HTTP {status}", status, status == 429 or status >= 500), after
        if not _is_done(answer):
            return ForgetError("OpenLens: forget() answered HTTP 200, but not as OpenLens does: check `host` and the proxy in front of it", 200), 0
        return None, 0

    def capture_exception(
        self,
        err: BaseException,
        distinct_id: Optional[str] = None,
        session_id: Optional[str] = None,
        trace_id: Optional[str] = None,
        route: Optional[str] = None,
        method: Optional[str] = None,
        properties: Optional[dict[str, Any]] = None,
        anonymous: bool = False,
    ) -> None:
        """Report a server exception. It is sent as `$error` with
        `$kind: "server"`, so it is grouped and compared per
        release like a browser error. `session_id`, `trace_id` and `anonymous`
        come from `request_context(request.headers)`; `route` is the route
        template (`/api/entries/<id>`), never the raw URL. With `anonymous`,
        `distinct_id` is not sent. Never raises."""
        try:
            if getattr(err, "__openlens_reported__", False):
                return
            try:
                err.__openlens_reported__ = True  # type: ignore[attr-defined]
            except Exception:  # noqa: BLE001 - some exceptions take no attribute
                pass
            name = type(err).__name__ if isinstance(err, BaseException) else "Error"
            message = f"{name}: {err}"[:500]
            if not self._allow_error(message):
                return
            props: dict[str, Any] = {**(properties or {}), "$kind": "server", "$message": message}
            tb = getattr(err, "__traceback__", None)
            if tb is not None:
                props["$stack"] = "".join(traceback.format_exception(type(err), err, tb, limit=50))[-4000:]
                source = _app_frame(tb)
                if source:
                    props["$source"] = source
            # OpenTelemetry semantic-convention names next to OpenLens's own.
            props["exception.type"] = name[:200]
            if route:
                props["http.route"] = str(route)[:300]
            if method:
                props["http.request.method"] = str(method).upper()[:10]
            if trace_id and _TRACE_ID.match(trace_id) and trace_id.strip("0"):
                props["trace_id"] = trace_id
            sid = session_id if session_id and _SESSION_ID.match(session_id) else None
            self._push((not anonymous and distinct_id) or SERVER_ID, "$error", props, sid)
        except Exception as e:  # noqa: BLE001 - never raise into the app
            self._report(e)

    def capture_uncaught(self) -> None:
        """Report uncaught exceptions (main thread and other threads), send
        them at once, then let Python handle them as it would have. Opt-in."""
        prev = sys.excepthook
        prev_thread = threading.excepthook

        def hook(t: Any, v: BaseException, tb: Any) -> None:
            if not isinstance(v, (KeyboardInterrupt, SystemExit)):
                self.capture_exception(v)
                self.flush()
            prev(t, v, tb)

        def thread_hook(args: Any) -> None:
            if args.exc_value is not None and not isinstance(args.exc_value, SystemExit):
                self.capture_exception(args.exc_value)
                self.flush()
            prev_thread(args)

        sys.excepthook = hook
        threading.excepthook = thread_hook

    def _allow_error(self, message: str) -> bool:
        minute = int(time.time() // 60)
        self._own()
        with self._lock:
            if minute != self._seen_minute:
                self._seen_minute = minute
                self._seen_errors.clear()
            n = self._seen_errors.get(message, 0) + 1
            if len(self._seen_errors) < 1000 or message in self._seen_errors:
                self._seen_errors[message] = n
        return n <= MAX_SAME_ERROR

    def flush(self) -> None:
        """Send queued events now, once the request being sent has ended."""
        self._send()

    def _send(self, wait: float = -1) -> None:
        """Send the events queued now, in as many requests as they need. When
        the server is away (no answer, 429, 5xx, or something else answers in
        its place) they are queued again, with the same uuids, so none counts
        twice; what it refuses is dropped."""
        self._own()
        if self._sender == threading.get_ident():
            return  # `on_error` called flush(): it would fail and report again
        if not self._send_lock.acquire(timeout=wait):
            self._report(TimeoutError("OpenLens: the request being sent did not end"))
            return
        self._sender = threading.get_ident()
        try:
            left = len(self._queue)
            while left > 0 and time.monotonic() < self._deadline:
                lines = self._take(min(left, MAX_BATCH))
                if not lines:
                    break
                left -= len(lines)
                if not self._post(lines):
                    with self._lock:
                        self._queue[:0] = lines
                        self._bytes = sum(map(len, self._queue))
                        self._bound()
                    break
            with self._lock:
                dropped, self._dropped = self._dropped, 0
            if dropped:
                self._report(RuntimeError(f"OpenLens: {dropped} events dropped, the oldest of a full queue"))
        finally:
            self._sender = None
            self._send_lock.release()

    def _take(self, most: int) -> list[bytes]:
        """Take the events of one request from the queue."""
        with self._lock:
            n = size = 0
            while n < min(most, len(self._queue)):
                more = len(self._queue[n])
                if n and size + more + n > MAX_BODY:
                    break
                size += more
                n += 1
            lines = self._queue[:n]
            del self._queue[:n]
            # Added up again: a signal handler may have captured in the middle
            # of an addition.
            self._bytes = sum(map(len, self._queue))
            return lines

    def _post(self, lines: list[bytes]) -> bool:
        """Send one batch; False when the server is away and may take it later."""
        body = b'{"sent_at":"%s","batch":[%s]}' % (_now().encode(), b",".join(lines))
        headers = {"content-type": "application/json", "x-openlens-key": self.key}
        url = f"{self.host}/capture"
        try:
            req = urllib.request.Request(url, data=body, method="POST", headers=headers)
            with _send_to_host(req, self.timeout) as r:
                status, refused = r.status, _refused_by(r.read())
            other = "but not as OpenLens does: check `host` and the proxy in front of it"
        except Exception as e:  # noqa: BLE001
            status, refused = e.code if isinstance(e, urllib.error.HTTPError) else 500, None
            if not isinstance(e, urllib.error.HTTPError) or not 300 <= status < 400:
                # Known before the report: the app goes on capturing.
                self._failing = status == 429 or status >= 500
                if not self._failing:
                    self._misled = None
                self._fail(e)
                return not self._failing
            other = f"a redirect{_leads_to(e.headers.get('location'), url, '/capture')}: `host` must be the final address of OpenLens"
            e.close()
        self._failing = refused is None
        said, self._misled = self._misled, f"answered HTTP {status}, {other}" if refused is None else None
        if self._misled and self._misled != said:
            self._report(RuntimeError(f"OpenLens: /capture {self._misled}"), loud=True)
        if refused:
            self._report(RuntimeError(f"OpenLens: {refused} events refused by the server"))
        return not self._failing

    def _fail(self, e: Exception) -> None:
        """A failed request goes to `on_error`. An HTTP error holds the
        server's open response: close it first, so an app that keeps the
        error does not keep the socket (#694). The error of a wrong `host`,
        of several types, quotes the URL, whose query names the user: it stops
        before."""
        if isinstance(e, urllib.error.HTTPError):
            e.close()
        elif "?" in str(e):
            e = ValueError(str(e).split("?", 1)[0])
        self._report(e)

    def _report(self, e: Exception, loud: bool = False) -> None:
        """Without a handler an error is silent, unless it is `loud`: no event
        arrives until the settings change, and nobody would know (D-319)."""
        try:
            if loud and self.on_error is _silent:
                sys.stderr.write(f"{e}\n")
            self.on_error(e)
        except Exception:  # noqa: BLE001 - the app's own handler failed
            pass

    def shutdown(self) -> None:
        """Send what is left and stop the background thread. It gives up
        after about two timeouts, and reports the events it could not send.
        Called when the process ends, if the app did not."""
        self._own()
        if self._closing == threading.get_ident():
            return  # `on_error` called it, to say what this one could not send
        self._closing = threading.get_ident()
        self._deadline = time.monotonic() + self.timeout
        try:
            with self._lock:
                wake, thread = self._wake, self._thread
                self._wake = self._thread = None
            if wake and thread:
                wake.put(None)
                if thread is not threading.current_thread():  # `on_error` called it
                    thread.join(timeout=self.timeout)
            self._send(wait=self.timeout)
            # A server that is away was reported by this last try.
            if self._queue and (not self._failing or self._misled):
                self._report(TimeoutError(f"OpenLens: {len(self._queue)} events not sent before the shutdown"))
        except Exception as e:  # noqa: BLE001 - never raise into the app
            self._report(e)
        finally:
            self._deadline = math.inf
            self._closing = None

    def _loop(self, wake: queue.SimpleQueue[None]) -> None:
        while True:
            try:
                wake.get(timeout=self._interval)
            except queue.Empty:
                pass  # the interval is over
            if self._wake is not wake:
                return
            try:
                self._send()
            except Exception as e:  # noqa: BLE001 - the thread must live on
                self._report(e)
