#!/usr/bin/env bash
# deploy/swarm/openlens-swarm-update: a digest Swarm rolled back is not
# deployed again, and nothing is deployed when nothing is new.
source "$(dirname "$0")/lib.bash"

# Docker, as files: the image of the service and the state of its update,
# which goes through `updating` first. An image named bad is rolled back.
fake docker << 'DOCKER'
case "$*" in
  *"service inspect"*ContainerSpec.Image*) cat "$S/image" ;;
  *"service inspect"*UpdateStatus*)
    cat "$S/state"
    case "$(cat "$S/state") $(cat "$S/image")" in
      updating*bad) echo rollback_completed > "$S/state"; cp "$S/previous" "$S/image" ;;
      updating*) echo completed > "$S/state" ;;
    esac ;;
  "stack deploy -c "*" openlens")
    echo "$*" >> "$S/deploys"
    cp "$S/image" "$S/previous"
    echo "ghcr.io/philippe-arnd/openlens:0.19@sha256:$NEW" > "$S/image"
    echo updating > "$S/state" ;;
  *) echo "unexpected: docker $*" >&2; exit 1 ;;
esac
DOCKER
fake curl << 'CURL'
case "$*" in
  *ghcr.io/token*) echo '{"token":"t"}' ;;
  */manifests/0.19) printf 'HTTP/2 200\r\ndocker-content-digest: sha256:%s\r\n' "$NEW" ;;
  *) echo "unexpected: curl $*" >&2; exit 1 ;;
esac
CURL
fake cosign < /dev/null
fake sleep < /dev/null
export S=$tmp/state
mkdir "$S"
sed -E 's#^( *image: [^:]*):.*#\1:0.19#' "$root/deploy/swarm/openlens.yaml" > "$tmp/openlens.yaml"
echo 'ghcr.io/philippe-arnd/openlens:0.19@sha256:good' > "$S/image"
echo completed > "$S/state"
: > "$S/deploys"
update() { NEW=$1 with_fakes "$root/deploy/swarm/openlens-swarm-update" "$tmp/openlens.yaml" 2> "$tmp/log"; }

update good || fail "nothing new: $(cat "$tmp/log")"
[ ! -s "$S/deploys" ] || fail "deployed with nothing new"

if update bad; then fail "a rolled back update must fail"; fi
grep -qx sha256:bad "$tmp/.openlens-failed-digests" || fail "the digest is not remembered: $(cat "$tmp/log")"
: > "$S/deploys"
update bad || fail "the run after a rollback fails: $(cat "$tmp/log")"
[ ! -s "$S/deploys" ] || fail "the failed digest is deployed again"

update better || fail "the next image is refused: $(cat "$tmp/log")"
grep -q better "$S/image" || fail "the next image is not deployed"

sed -i 's#openlens:0.19#openlens:edge#' "$tmp/openlens.yaml"
if update better; then fail "edge is refused"; fi
