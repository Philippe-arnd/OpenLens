#!/usr/bin/env bash
# scripts/release/tested-image.sh: a release takes the image of its build
# release only when everything about it is there and green, and is built otherwise.
source "$(dirname "$0")/lib.bash"

commit=0123456789abcdef0123456789abcdef01234567
other=fedcba9876543210fedcba9876543210fedcba98
digest=sha256:$(printf 'a%.0s' {1..64})
from=v0.3.0-270101-0123456
export S=$tmp/state
mkdir "$S"

fake gh << 'GH'
case "$1 $2" in
  "run list") cat "$S/runs" ;;
  "attestation verify") printf '%s\n' "$@" > "$S/asked"; [ ! -e "$S/unsigned" ] ;;
  *) exit 1 ;;
esac
GH
fake docker << 'DOCKER'
case "$*" in "buildx imagetools inspect ghcr.io/philippe-arnd/openlens:v0.3.0-270101-0123456 "*) cat "$S/image" ;; *) exit 1 ;; esac
DOCKER

run() { # tag, commit, status, conclusion, hour: one more run in the list
  jq --arg b "$1" --arg c "$2" --arg s "$3" --arg r "$4" --arg h "$5" \
    '. + [{headBranch: $b, headSha: $c, status: $s, conclusion: $r, createdAt: "2027-01-01T\($h):00:00Z", url: "https://run/\($h)"}]' \
    "$S/runs" > "$S/runs.new"
  mv "$S/runs.new" "$S/runs"
}
image() { # revision, version, platforms as JSON: the image in the registry
  jq -n --arg d "$digest" --arg r "$1" --arg v "$2" --argjson p "$3" '
    {manifest: {digest: $d, manifests: ([$p[] | {platform: {os: "linux", architecture: .}}] + [{platform: {os: "unknown", architecture: "unknown"}}])},
     image: ([$p[] | {key: "linux/\(.)", value: {config: {Labels: {"org.opencontainers.image.revision": $r, "org.opencontainers.image.version": $v}}}}] | from_entries)}' \
    > "$S/image"
}
good() {
  rm -f "${S:?}"/*
  echo '[]' > "$S/runs"
  run main "$commit" completed failure 23
  run "$from" "$commit" completed success 10
  image "$commit" v0.3.0 '["arm64", "amd64"]'
}
ask() { # tag, commit
  : > "$tmp/output"; : > "$tmp/summary"
  GITHUB_REPOSITORY=o/r GITHUB_OUTPUT=$tmp/output GITHUB_STEP_SUMMARY=$tmp/summary \
    with_fakes "$root/scripts/release/tested-image.sh" "${1:-v0.3.0}" "${2:-$commit}" > "$tmp/said" 2> "$tmp/err" \
    || fail "it stops the release: $(cat "$tmp/said" "$tmp/err")"
}
taken() { ask "$@"; grep -qxF "digest=$digest" "$tmp/output" || fail "a tested image is built again: $(cat "$tmp/said")"; }
built() { # what is wrong, words of the reason, then the arguments of ask
  local what=$1 why=$2; shift 2
  ask "$@"
  [ "$(cat "$tmp/output")" = "digest=" ] || fail "$what: the image is taken"
  grep -qF -- "$why" "$tmp/summary" || fail "$what: the summary says '$(cat "$tmp/summary")'"
}

good; taken
grep -qF "$from" "$tmp/summary" || fail "the summary does not say which image"
# The provenance is asked for this digest, this commit and this build release.
for want in "oci://ghcr.io/philippe-arnd/openlens@$digest" "refs/tags/$from" "$commit" o/r/.github/workflows/release.yml; do
  grep -qxF "$want" "$S/asked" || fail "the provenance is not checked against $want"
done
good; run "$from" "$commit" completed cancelled 12; taken

good; built "a build release" "not a stable release" "$from"
good; built "a pre-release" "not a stable release" v0.3.0-rc.1
good; built "an older minor" "no build release" v0.2.1
good; built "another commit" "no build release" v0.3.0 "$other"
good; echo '[]' > "$S/runs"; run main "$commit" completed success 10; built "only the image of main" "no build release"
good; rm "$S/runs"; built "GitHub does not answer" "does not list"
good; echo 'oops' > "$S/runs"; built "an answer that is not JSON" "cannot be read"
good; run "$from" "$commit" completed failure 12; built "a newer red run" "completed/failure"
good; run "$from" "$commit" in_progress "" 12; built "a run that is not over" "in_progress"
good; rm "$S/image"; built "no image" "cannot be read"
good; : > "$S/image"; built "an empty answer" "has no digest"
good; image "$commit" v0.3.0 '["amd64"]'; built "one platform" "is for 'linux/amd64'"
good; touch "$S/unsigned"; built "no provenance" "provenance"
good; image "$other" v0.3.0 '["amd64", "arm64"]'; built "the label of another commit" "revision label"
good; image "$commit" "$from" '["amd64", "arm64"]'; built "the label of the build release" "version label"
