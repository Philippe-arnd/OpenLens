#!/usr/bin/env bash
# scripts/perf: the nightly benchmark (#1183), on made-up servers and numbers.
# nightly.py runs both sides in turn, pages.py follows the menu, and
# nightly_report.py stops the run when it must and not before.
source "$(dirname "$0")/lib.bash"
perf=$root/scripts/perf

# A server with a login, a menu of three pages, one that is not in the menu
# and one that fails while it answers 200.
mkdir "$tmp/main" "$tmp/release"
cat > "$tmp/main/openlens" << 'PY'
#!/usr/bin/env python3
import http.server, os
MENU = '<nav class="side-nav"><a href="/p/default">Board</a><a href="/p/default/errors">Errors</a></nav>'
TABS = '<nav class="section-tabs"><a href="/p/default/routes">Routes</a><a href="/p/default/errors/12">One</a></nav><a href="/p/default/lost">no menu</a>'
class Server(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = {"/api/projects": '{"projects":[{"id":"default","key":"pk"}]}', "/p/default/errors": MENU + TABS, "/p/default/routes": "<p>Can't show that</p>"}.get(self.path, MENU)
        self.send_response(200)
        self.end_headers()
        self.wfile.write(body.encode())
    def do_POST(self):
        self.send_response(303)
        self.send_header("set-cookie", "ol_session=s; HttpOnly")
        self.end_headers()
    def log_message(self, *_):
        pass
assert os.path.exists(os.environ["OPENLENS_DATA_DIR"] + "/events")
host, port = os.environ["OPENLENS_ADDR"].split(":")
http.server.HTTPServer((host, int(port)), Server).serve_forever()
PY
cp "$tmp/main/openlens" "$tmp/release/openlens"
# The load: refused requests make it fail after it printed its result.
cat > "$tmp/main/xtask" << 'SH2'
#!/usr/bin/env bash
if [ "$1" = demo ]; then mkdir -p "$2/events"; exit; fi
echo "$*" >> "$CALLS"
board=null; case "$*" in *--with-board*) board='{"pages":100,"us":{"p50":6000,"max":9000}}' ;; esac
echo "{\"events_per_sec\":100000,\"failed_requests\":${REFUSED:-0},\"latency_ms\":{\"p99\":5},\"board\":$board}"
[ "${REFUSED:-0}" = 0 ]
SH2
chmod 755 "$tmp"/*/openlens "$tmp/main/xtask"
PORT=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
export PORT CALLS=$tmp/calls BIN=$tmp/main RELEASE_BIN=$tmp/release TURNS=1 TURN_SECONDS=1 QUIET_S=0.1
nightly() { python3 "$perf/nightly.py" "$tmp/out" > /dev/null 2> "$tmp/err" || fail "$(cat "$tmp/err")"; }
sides() { jq -r '[.turns[].side] | join(" ")' "$tmp/out/perf.json"; }

RELEASE=v1.2.3 REFUSED=2 nightly
[ "$(sides)" = "release main" ] || fail "not both sides in turn: $(sides)"
[ "$(jq '.turns[1].with_board.failed_requests' "$tmp/out/perf.json")" = 2 ] || fail "refused requests are not counted"
[ "$(sort -u "$CALLS" | wc -l)" = 2 ] || fail "the two sides did not get the same load: $(cat "$CALLS")"
printf '#!/bin/sh\nexit 1\n' > "$tmp/release/openlens"
RELEASE=v1.2.3 nightly
[ "$(sides) $(jq '.release_error != null' "$tmp/out/perf.json")" = "main true" ] || fail "a release that does not start stops main, or is not said"

# The pages: those of the menu, then of its tabs, and nothing else.
OPENLENS_DATA_DIR=$(mktemp -d -p "$tmp") OPENLENS_ADDR=127.0.0.1:$PORT
export OPENLENS_DATA_DIR OPENLENS_ADDR
mkdir "$OPENLENS_DATA_DIR/events"
"$tmp/main/openlens" & server=$!
trap 'kill "$server" 2> /dev/null || true; rm -rf "$tmp"' EXIT
(cd "$perf" && python3 -c "import client; client.wait_ready($PORT)")
python3 "$perf/pages.py" "$PORT" "$server" "$tmp/pages.json" > "$tmp/pages.md"
[ "$(jq -r '[.[].path | select(test("lost|12") | not)] | contains(["/", "/errors", "/routes"])' "$tmp/pages.json")" = true ] || fail "a page of the menu is missing: $(cat "$tmp/pages.json")"
if grep -qE 'lost|/12' "$tmp/pages.json"; then fail "a link outside the menu was followed"; fi
grep -A1 -- '--- |$' "$tmp/pages.md" | grep -q '`/routes`.*could not be shown' || fail "the page that failed is not first: $(cat "$tmp/pages.md")"

# The report. night DIR JQ: a good night, changed by JQ.
night() {
  mkdir -p "$1"
  jq -n 'def turn($side; $e; $p): {side: $side, ingest: {events_per_sec: $e, failed_requests: 0, latency_ms: {p99: 5}},
      with_board: {failed_requests: 0, latency_ms: {p99: 18}, board: {pages: $p, us: {p50: 6000}}}};
    {perf: {series: 2, date: "2027-01-02", sha: "0123456789", processor: "A", threads: 4, turn_seconds: 20, release: "v1.2.3", same_binary: false, release_error: null,
      turns: [range(3) | turn("release"; 100000; 5000), turn("main"; 99000; 5100)]},
     scale: {profile: "realistic", default_board_ms: [2000, 1000, 9000], board_role_filter_cold_s: 1, peak_rss_mb_max: 300, pages: [], pages_peak_rss_mb: 500}}
    | '"$2" > "$tmp/night.json"
  jq .perf "$tmp/night.json" > "$1/perf.json"
  jq .scale "$tmp/night.json" > "$1/scale.json"
}
main_ingest() { echo "(.perf.turns[] | select(.side == \"main\") | .ingest.events_per_sec) = $1"; }
report() { # earlier, tonight: the exit code
  local code=0
  rm -rf "$tmp/tonight" "$tmp/earlier"; mkdir "$tmp/earlier"
  [ -z "$1" ] || night "$tmp/earlier/7" "$1"
  night "$tmp/tonight" "$2"
  python3 "$perf/nightly_report.py" "$tmp/tonight" "$tmp/earlier" > "$tmp/report" 2> "$tmp/warnings" || code=$?
  [ "$code" -le 3 ] && [ "$code" != 1 ] || fail "the report failed: $(cat "$tmp/warnings")"
  echo "$code"
}
expect() { # what, wanted code, earlier, tonight
  local got; got=$(report "$3" "$4")
  [ "$got" = "$2" ] || fail "$1: exit $got, not $2: $(cat "$tmp/report")"
}

expect "a good night" 0 . .
[ ! -s "$tmp/warnings" ] || fail "a good night warns: $(cat "$tmp/warnings")"
expect "one slow night" 0 . "$(main_ingest 50000)"
grep -q 'Missed tonight only.*Ingestion' "$tmp/report" || fail "a missed night is not said"
expect "a second slow night" 3 "$(main_ingest 50000)" "$(main_ingest 50000)"
expect "a refused request" 3 . '.perf.turns[1].ingest.failed_requests = 1'
expect "a refused request of the release" 0 . '.perf.turns[0].ingest.failed_requests = 1'
expect "no measurement of main" 3 . '(.perf.turns) |= map(select(.side == "release"))'
expect "too much memory twice" 3 '.scale.peak_rss_mb_max = 700' '.scale.peak_rss_mb_max = 700'
expect "too much memory for a page" 0 '.scale.pages_peak_rss_mb = 1000' '.scale.pages_peak_rss_mb = 1000'
grep -q 'every page took 1,000 MB' "$tmp/warnings" || fail "a page over the promise does not warn: $(cat "$tmp/warnings")"
expect "a server that died on a page" 0 . '.scale.pages_peak_rss_mb = null'
grep -q 'the server died' "$tmp/warnings" || fail "a server that died does not warn: $(cat "$tmp/warnings")"
expect "a slow default board twice" 3 '.scale.default_board_ms = [5000, 4500, 1000]' '.scale.default_board_ms = [5000, 4500, 1000]'
expect "another profile at scale" 0 '.scale.peak_rss_mb_max = 700' '.scale |= (.profile = "persona" | .peak_rss_mb_max = 700)'
expect "a slow filtered board" 0 '.scale.board_role_filter_cold_s = 9' '.scale.board_role_filter_cold_s = 9'
grep -q 'filtered board takes 4.50 times' "$tmp/warnings" || fail "the ratio does not warn: $(cat "$tmp/warnings")"

# Slower than the release on the same machine: a warning, never an alarm.
expect "slower than the release" 0 "$(main_ingest 85000)" "$(main_ingest 85000)"
grep -q 'ingestion: -15.0 % beside v1.2.3' "$tmp/warnings" || fail "a slower main does not warn: $(cat "$tmp/warnings")"
expect "no release" 0 . '.perf |= (.release = null | .turns |= map(select(.side == "main")))'
grep -q 'No comparison' "$tmp/report" || fail "a missing comparison is not said"
expect "the same binary" 0 '.perf |= (.release = null | .same_binary = true)' '.perf |= (.release = null | .same_binary = true)'
grep -q '2 of the 7 runs.*1.0 % at most for ingestion.*2.0 % for the pages' "$tmp/report" || fail "the noise is not given: $(cat "$tmp/report")"

# A night of the first series: said, and compared with nothing.
expect "a new series" 0 '.perf |= {ingest: {events_per_sec: 50000}, with_board: .turns[0].with_board}' "$(main_ingest 50000)"
grep -q 'A new series starts here' "$tmp/report" || fail "the new series is not said"
