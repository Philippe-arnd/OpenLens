#!/usr/bin/env bash
# scripts/release/summary.sh: green only when every part of the release is out.
source "$(dirname "$0")/lib.bash"

fake gh << 'GH'
case "$1 $2" in
  "release view") echo "assets: 20" ;;
  "run list")
    while [ $# -gt 0 ]; do case "$1" in --workflow) wf=$2; shift ;; -q) q=$2; shift ;; esac; shift; done
    jq -r "$q" "$RUNS/$wf"
    ;;
  *) exit 1 ;;
esac
GH
fake curl << 'CURL'
for url; do :; done
for missing in $MISSING; do case "$url" in *"$missing"*) exit 22 ;; esac; done
case "$url" in */token*) echo '{"token":"t"}' ;; esac
CURL
export RUNS=$tmp/runs MISSING=""
mkdir "$RUNS"
run() { # workflow, branch, title, status, conclusion
  jq -n --arg b "$2" --arg t "$3" --arg s "$4" --arg c "$5" \
    '[{headBranch: "main", displayTitle: "Release main", status: "completed", conclusion: "failure"},
      {headBranch: $b, displayTitle: $t, status: $s, conclusion: $c}]' > "$RUNS/$1"
}
all_done() {
  run publish.yml main "Release v0.3.0" completed success
  run release.yml v0.3.0 Image completed success
  run k8s.yml v0.3.0 Kubernetes completed success
}
summary() { with_fakes "$root/scripts/release/summary.sh" "${1:-v0.3.0}" > "$tmp/out"; }

all_done
summary || fail "a complete release is not accepted: $(cat "$tmp/out")"
grep -q 'openlens-obs' "$tmp/out" || fail "the SDKs are not in the table"

run k8s.yml v0.3.0 Kubernetes in_progress ""
if summary; then fail "a run that is not over is accepted"; fi
grep -q 'k8s.yml.*not finished: in_progress' "$tmp/out" || fail "the state is not said: $(cat "$tmp/out")"
all_done; echo '[]' > "$RUNS/release.yml"
if summary; then fail "a missing run is accepted"; fi
all_done; run publish.yml main "Release v0.3.0-270101-abc1234" completed success
if summary; then fail "the run of a build release is taken for the release's"; fi
all_done
for p in pypi.org registry.npmjs.org/@openlens-obs/node; do
  if MISSING=$p summary; then fail "a release without $p is accepted"; fi
done
run release.yml v0.3.0-270101-abc1234 Image completed success
run k8s.yml v0.3.0-270101-abc1234 Kubernetes completed success
run publish.yml v0.3.0-270101-abc1234 "Release v0.3.0-270101-abc1234" completed success
MISSING="pypi.org npmjs" summary v0.3.0-270101-abc1234 || fail "a build release is asked for its npm packages: $(cat "$tmp/out")"
