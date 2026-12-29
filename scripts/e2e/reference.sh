#!/usr/bin/env bash
# M2 exit check (D-013): each reference app, wired by following
# docs/agents/wire.md, reaches a lint-clean map and a green verify with every
# feature fired. Needs a running server at $OPENLENS_SERVER (token in
# $OPENLENS_TOKEN), built binaries in target/debug, and Playwright next to
# scripts/e2e.
#
# It also writes what it measured (#305) to $RUNNER_TEMP/reference.json, and
# a shields.io endpoint badge to $RUNNER_TEMP/badges/wiring.json that Pages
# publishes for the README: seconds from `init` to a pushed, lint-clean map
# (the agent's part), seconds to a green `verify`, features wired, and
# comparisons ready at first login.
set -euo pipefail
CLI=./target/debug/openlens-cli
port=3101
results=()
for app in notes-ssr tasks-spa; do
  dir=examples/$app
  start=$(date +%s)
  created=$($CLI init --name "$app")
  project=$(jq -r .id <<<"$created")
  key=$(jq -r .key <<<"$created")
  (cd "$dir" && ../../$CLI features lint --src . > /dev/null)
  $CLI features push --project "$project" --file "$dir/openlens.features.yaml" > /dev/null
  wired=$(date +%s)
  if [ "$app" = tasks-spa ]; then (cd "$dir" && npm install --no-audit --no-fund > /dev/null && npm run build > /dev/null); fi
  script=server.mjs; [ "$app" = tasks-spa ] && script=serve.mjs
  OPENLENS_HOST=$OPENLENS_SERVER OPENLENS_KEY=$key PORT=$port node "$dir/$script" > "$RUNNER_TEMP/$app.log" 2>&1 &
  app_pid=$!
  for i in $(seq 1 20); do curl -fs "localhost:$port/" > /dev/null && break; sleep 0.5; done
  node scripts/e2e/reference.mjs "$app" "http://localhost:$port"
  kill "$app_pid"
  sleep 12 # the server flushes buffered events to Parquet every 10 s
  report=$($CLI verify --project "$project" || true)
  echo "$report" | jq -c '{app: "'"$app"'", ok, features}'
  jq -e '.ok == true and ([.features[] | .events_last_day > 0] | all)' <<<"$report" > /dev/null \
    || { echo "::error::$app: verify is not green"; echo "$report"; exit 1; }
  green=$(date +%s)
  comparisons=$(curl -fs -H "authorization: Bearer $OPENLENS_TOKEN" \
    "$OPENLENS_SERVER/api/projects/$project/insights" | jq '.compared')
  results+=("$(jq -cn --arg app "$app" --argjson wire $((wired - start)) --argjson verify $((green - start)) \
    --argjson comparisons "$comparisons" --argjson report "$report" \
    '{app: $app, wire_seconds: $wire, verify_seconds: $verify, features: ($report.features | length), comparisons: $comparisons}')")
  port=$((port + 1))
done
# The first app again, measuring people anonymously (#1236, D-332): verify is
# green too, with nobody identified and nobody named.
dir=examples/notes-ssr
created=$($CLI init --name notes-anonymous)
project=$(jq -r .id <<<"$created")
$CLI features push --project "$project" --file "$dir/openlens.features.yaml" > /dev/null
OPENLENS_HOST=$OPENLENS_SERVER OPENLENS_KEY=$(jq -r .key <<<"$created") PORT=$port \
  node "$dir/server.mjs" anonymous > "$RUNNER_TEMP/notes-anonymous.log" 2>&1 &
app_pid=$!
for i in $(seq 1 20); do curl -fs "localhost:$port/" > /dev/null && break; sleep 0.5; done
node scripts/e2e/reference.mjs notes-ssr "http://localhost:$port"
kill "$app_pid"
sleep 12
named=$($CLI sql --project "$project" "SELECT count(*) AS n FROM events WHERE distinct_id IN ('u1', 'u2') OR role IS NOT NULL OR account IS NOT NULL")
report=$($CLI verify --project "$project" || true)
echo "$report" | jq -c '{app: "notes-anonymous", ok, checks: [.checks[] | {check, ok}]}'
jq -e --argjson named "$named" '.ok == true and ([.features[] | .events_last_day > 0] | all)
  and any(.checks[]; .check == "signed-in people are counted") and $named.rows[0].n == 0' <<<"$report" > /dev/null \
  || { echo "::error::notes-ssr, anonymous: verify is not green, or a person is named"; echo "$named"; echo "$report"; exit 1; }
# The journeys exported from the app, walked as its own tests (#1093).
node --test examples/notes-ssr/e2e/journeys.test.mjs
echo "reference apps: green"
printf '%s\n' "${results[@]}" | jq -s --arg date "$(date -u +%F)" --arg commit "${GITHUB_SHA:-local}" \
  '{date: $date, commit: $commit, apps: .}' > "$RUNNER_TEMP/reference.json"
mkdir -p "$RUNNER_TEMP/badges"
jq '{schemaVersion: 1, label: "agent wiring",
     message: "\(([.apps[].wire_seconds] | max)) s · \([.apps[].features] | add) features · \([.apps[].comparisons] | min) comparisons at first login",
     color: "brightgreen"}' "$RUNNER_TEMP/reference.json" > "$RUNNER_TEMP/badges/wiring.json"
jq -c . "$RUNNER_TEMP/reference.json"
