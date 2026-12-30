#!/usr/bin/env bash
# scripts/perf: the weekly small-server test says what each daily table takes
# on the disk (#1227),
# and how long the disk made it wait (#1277).
source "$(dirname "$0")/lib.bash"
export PYTHONPATH=$root/scripts/perf BIN=$fakes

fake xtask << 'X'
echo '{"events":{"rows":0},"folders":{"rollups":30}}'
X
for day in 2027-01-01 2027-01-02; do
  mkdir -p "$tmp/data/rollups/v1/project=default/date=$day"
  printf '%010d' 0 > "$tmp/data/rollups/v1/project=default/date=$day/person_q.parquet"
done
printf '%05d' 0 > "$tmp/data/rollups/v1/project=default/date=2027-01-02/click_q.parquet"
disk=$(python3 -c 'import json, pathlib, sys, small_server; print(json.dumps(small_server.disk(pathlib.Path(sys.argv[1]))))' "$tmp/data")
[ "$(jq -c '[.folders.rollups, .daily_tables.person_q, .daily_tables.click_q]' <<< "$disk")" = '[30,20,5]' ] || fail "$disk"

# The server closes the last day itself, and that day only.
day=$(python3 -c 'import pathlib, sys, small_server; print(small_server.open_last_day(pathlib.Path(sys.argv[1])))' "$tmp/data")
[ "$day $(ls "$tmp/data/rollups/v1/project=default")" = "2027-01-02 date=2027-01-01" ] || fail "$day"

mkdir "$tmp/sizes"
jq -n --argjson disk "$disk" '{asked_events: 1000000, cpus: 1, steps: {"page of a feature": {s: 2.5, ok: true}, "releases": {first_s: 3.5, s: 7.5, ok: true}, "release counts": {s: 1.5, releases: 10, ok: true}}, died: [], peak_rss_mb: {}, disk: $disk}' > "$tmp/sizes/small-server.json"
python3 "$root/scripts/perf/small_server_report.py" "$tmp/sizes" > "$tmp/report" 2> /dev/null
grep -q '`person_q` | 0.0 MB (80 %)' "$tmp/report" || fail "$(cat "$tmp/report")"
grep -q '^| Page of a feature | .*2.5 s' "$tmp/report" || fail "$(cat "$tmp/report")"
grep -q '^| Releases page, its list | 3.5 s' "$tmp/report" || fail "$(cat "$tmp/report")"
grep -q '^| Releases page, compared | .*7.5 s' "$tmp/report" || fail "$(cat "$tmp/report")"
grep -q '^| The newest releases compared, one pass | 1.5 s' "$tmp/report" || fail "$(cat "$tmp/report")"

# The time of one pass over the releases, from the server's own line.
counts=$(python3 - << 'P'
import json, small_server
class Server:
    started = 0
    def api(self, method, path):
        return {"releases": [{"release": "v2", "changes": {"with": "v1"}}, {"release": "v1"}]}
    def lines(self, since):
        return [(1, "INFO openlens_server::boards: releases compared project=\"default\" releases=10 ms=1500")]
print(json.dumps(small_server.release_counts(Server())))
P
)
[ "$(jq -c '[.s, .releases, .ok]' <<< "$counts")" = '[1.5,10,true]' ] || fail "$counts"

# The disk's own time, apart from what the server says of it.
waits=$(python3 - "$tmp" << 'P'
import json, pathlib, sys, time, small_server
probe = small_server.Disk(pathlib.Path(sys.argv[1]))
probe.start()
time.sleep(1.5)
assert len(probe.stop()) == 1 and not probe.path.exists()
lines = [
    (0, "WARN openlens_storage::wal: event log: the disk was slow to sync, captures waited ms=900"),
    (1, "WARN openlens_server::capture: capture: event log write slow lock_ms=700 write_ms=600"),
    (2, "INFO openlens_server: board computed project=default ms=5000 key=x"),
]
print(json.dumps(small_server.disk_waits(lines, [2.0, 4.0, 800.0], 3_000_000, 60)))
P
)
jq -e '[.sync_ms.p50, .sync_ms.p99, .server_waited_percent, .slow_writes, .slow_write_max_ms] == [4, 800, 5, 2, 900]' \
  <<< "$waits" > /dev/null || fail "$waits"
jq --argjson waits "$waits" '.steps.traffic = {disk: $waits}' "$tmp/sizes/small-server.json" > "$tmp/with-waits"
mv "$tmp/with-waits" "$tmp/sizes/small-server.json"
python3 "$root/scripts/perf/small_server_report.py" "$tmp/sizes" > "$tmp/report" 2> /dev/null
grep -q '^| Time the server waited for the disk, a board open | 5 % |' "$tmp/report" || fail "$(cat "$tmp/report")"
grep -q '^| The machine.s disk, one small write synced (p99) | 800 ms |' "$tmp/report" || fail "$(cat "$tmp/report")"
