"""A small HTTP client for the benchmark scripts beside it: nightly.py and
pages.py. Only the standard library, one connection per request."""
import http.client
import json
import pathlib
import re
import time
import urllib.parse

HOST = "127.0.0.1"
TOKEN = "perf_admin_token_of_at_least_32_chars"
FAILURES = (OSError, http.client.HTTPException)


def processor():
    """The model of this machine's processor: hosted runners do not all have
    the same one, and the numbers follow it (#1183)."""
    try:
        text = pathlib.Path("/proc/cpuinfo").read_text()
    except OSError:
        return None
    found = re.search(r"^model name\s*:\s*(.+)$", text, re.M)
    return found[1].strip() if found else None


def ask(port, method, path, body=None, headers=None, timeout=900):
    """The answer to one request, and its whole body."""
    c = http.client.HTTPConnection(HOST, port, timeout=timeout)
    try:
        c.request(method, path, body=body, headers=headers or {})
        r = c.getresponse()
        return r, r.read()
    finally:
        c.close()


def wait_ready(port, alive=lambda: True, seconds=120):
    """Wait until the server answers. `alive` says whether it still runs."""
    deadline = time.monotonic() + seconds
    while True:
        try:
            if ask(port, "GET", "/healthz", timeout=5)[0].status == 200:
                return
        except FAILURES:
            pass
        if not alive():
            raise RuntimeError("the server stopped before it answered")
        if time.monotonic() > deadline:
            raise RuntimeError(f"the server did not answer within {seconds} s")
        time.sleep(0.1)


def sign_in(port):
    """The session cookie of a reader signed in with the admin token."""
    form = urllib.parse.urlencode({"token": TOKEN})
    r, _ = ask(port, "POST", "/login", form, {"content-type": "application/x-www-form-urlencoded"})
    cookies = [c.split(";")[0] for c in r.headers.get_all("set-cookie") or []]
    found = next((c for c in cookies if c.startswith("ol_session=")), None)
    if found is None:
        raise RuntimeError(f"no session: /login answered {r.status}")
    return found


def project_key(port, project="default"):
    r, text = ask(port, "GET", "/api/projects", headers={"authorization": f"Bearer {TOKEN}"})
    if r.status != 200:
        raise RuntimeError(f"/api/projects answered {r.status}")
    return next(p["key"] for p in json.loads(text)["projects"] if p["id"] == project)
