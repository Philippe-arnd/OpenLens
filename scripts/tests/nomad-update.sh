#!/usr/bin/env bash
# deploy/nomad/openlens-nomad-update: it follows the deployment of the job
# version it submitted, not the newest one, which after a failure is the
# successful revert.
source "$(dirname "$0")/lib.bash"

# Nomad, as files: `image` and `version` of the job, and one line per
# deployment, newest first. A job named bad fails and is reverted, one named
# stopped is cancelled. A deployment appears one look after the job.
fake nomad << 'NOMAD'
job() { jq -n --arg image "$(cat "$S/image")" --argjson version "$(cat "$S/version")" \
  '{Job: {Version: $version, TaskGroups: [{Tasks: [{Config: {image: $image}}]}]}}'; }
deployment() { printf '{"JobVersion":%s,"Status":"%s"}\n' "$1" "$2" | cat - "$S/deployments" > "$S/new"; mv "$S/new" "$S/deployments"; }
version=$(cat "$S/version")
case "$1 $2" in
  "job inspect") job ;;
  "job run")
    echo "$*" >> "$S/runs"
    cp "$S/image" "$S/previous"
    for a; do case "$a" in image=*) echo "${a#image=}" > "$S/image" ;; esac; done
    echo $((version + 1)) > "$S/version"
    echo 0 > "$S/looks"
    ;;
  "job deployments")
    looks=$(($(cat "$S/looks") + 1)); echo $looks > "$S/looks"
    case "$looks $(cat "$S/image")" in
      2*bad) deployment "$version" running ;;
      3*bad)
        sed -i 1d "$S/deployments"
        deployment "$version" failed
        deployment $((version + 1)) successful
        echo $((version + 1)) > "$S/version"
        cp "$S/previous" "$S/image" ;;
      2*stopped) deployment "$version" cancelled ;;
      2*) deployment "$version" successful ;;
    esac
    case "$*" in *-latest*) head -1 "$S/deployments" ;; *) jq -s . "$S/deployments" ;; esac ;;
  *) echo "unexpected: nomad $*" >&2; exit 1 ;;
esac
NOMAD
fake curl << 'CURL'
case "$*" in
  *ghcr.io/token*) echo '{"token":"t"}' ;;
  *) printf 'HTTP/2 200\r\ndocker-content-digest: sha256:%s\r\n' "$NEW" ;;
esac
CURL
fake cosign < /dev/null
fake sleep < /dev/null
export S=$tmp/state
image() { echo "ghcr.io/philippe-arnd/openlens@sha256:$1"; }
update() { NEW=$1 with_fakes "$root/deploy/nomad/openlens-nomad-update" "$tmp/openlens.nomad.hcl" 0.19 -var a=b 2> "$tmp/log"; }
mkdir "$S"
touch "$tmp/openlens.nomad.hcl"
image good > "$S/image"
echo 4 > "$S/version"
echo '{"JobVersion":4,"Status":"successful"}' > "$S/deployments"
: > "$S/runs"
failed=$tmp/.openlens-failed-digests

if update bad; then fail "a reverted update must fail: $(cat "$tmp/log")"; fi
grep -qx sha256:bad "$failed" || fail "the reverted digest is not remembered"
[ "$(cat "$S/image")" = "$(image good)" ]
: > "$S/runs"
update bad || fail "the run after a revert fails: $(cat "$tmp/log")"
[ ! -s "$S/runs" ] || fail "the reverted digest is tried again"

update better || fail "the next image is refused: $(cat "$tmp/log")"
[ "$(cat "$S/image")" = "$(image better)" ]
grep -q -- '-var a=b' "$S/runs" || fail "the options are not passed on"
grep -q 'updated to sha256:better' "$tmp/log"

# A deployment somebody cancelled says nothing about its image.
if update stopped; then fail "a cancelled update must fail"; fi
if grep -q stopped "$failed"; then fail "a cancelled digest is remembered as failed"; fi
