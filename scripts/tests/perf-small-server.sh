#!/usr/bin/env bash
# scripts/perf: the weekly small-server test says what each daily table takes
# on the disk (#1227).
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

mkdir "$tmp/sizes"
jq -n --argjson disk "$disk" '{asked_events: 1000000, cpus: 1, steps: {"page of a feature": {s: 2.5, ok: true}}, died: [], peak_rss_mb: {}, disk: $disk}' > "$tmp/sizes/small-server.json"
python3 "$root/scripts/perf/small_server_report.py" "$tmp/sizes" > "$tmp/report" 2> /dev/null
grep -q '`person_q` | 0.0 MB (80 %)' "$tmp/report" || fail "$(cat "$tmp/report")"
grep -q '^| Page of a feature | .*2.5 s' "$tmp/report" || fail "$(cat "$tmp/report")"
