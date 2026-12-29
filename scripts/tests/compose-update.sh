#!/usr/bin/env bash
# deploy/docker/openlens-compose-update: an image that does not come up is
# taken back and remembered, whichever way it fails.
source "$(dirname "$0")/lib.bash"

# Docker, as files: a tag holds the id of its image, `running` the one of the
# container. An image named unstartable makes `up` fail once the old
# container is gone, one named crashing exits.
fake docker << 'DOCKER'
id_of() { cat "$S/tags/${1//\//_}" 2> /dev/null || echo "$1"; }
case "$*" in
  "compose config --images openlens") echo reg/openlens:0.19 ;;
  "compose ps -q openlens") [ ! -s "$S/running" ] || echo container ;;
  "compose pull -q openlens") echo "$NEW" > "$S/tags/reg_openlens:0.19" ;;
  "compose up -d --pull never openlens")
    id=$(id_of reg/openlens:0.19)
    echo "$id" >> "$S/started"
    : > "$S/running"
    [ "$id" != unstartable ] || exit 1
    echo "$id" > "$S/running"
    ;;
  "inspect -f {{if .Config.Healthcheck}}yes{{end}} container") echo yes ;;
  "inspect -f {{.Image}} container") cat "$S/running" ;;
  "inspect -f {{.RestartCount}} container") echo 0 ;;
  "inspect -f {{.State.Health.Status}} {{.State.Status}} {{.RestartCount}} container")
    if [ "$(cat "$S/running")" = crashing ]; then echo "starting exited 0"; else echo "healthy running 0"; fi ;;
  "image inspect -f {{.Id}} "*) id_of "$5" ;;
  "image inspect -f {{index .RepoDigests 0}} "*) echo reg/openlens@sha256:0 ;;
  "image rm "*) rm -f "$S/tags/${3//\//_}" ;;
  "tag "*) id=$(id_of "$2"); echo "$id" > "$S/tags/${3//\//_}" ;;
  *) echo "unexpected: docker $*" >&2; exit 1 ;;
esac
DOCKER
fake cosign < /dev/null
export S=$tmp/state
update() { NEW=$1 with_fakes "$root/deploy/docker/openlens-compose-update" "$tmp/project" 2> "$tmp/log"; }

for bad in unstartable crashing; do
  rm -rf "$S" "$tmp/project"
  mkdir -p "$S/tags" "$tmp/project"
  echo good > "$S/running"
  echo good > "$S/tags/reg_openlens:0.19"
  if update $bad; then fail "$bad: a rolled back update must fail"; fi
  [ "$(cat "$S/running")" = good ] || fail "$bad: the service is down: $(cat "$tmp/log")"
  grep -qx "$bad" "$tmp/project/.openlens-failed-images" || fail "$bad: the image is not remembered"
  : > "$S/started"
  update $bad || fail "$bad: the next run fails: $(cat "$tmp/log")"
  [ ! -s "$S/started" ] || fail "$bad: the failed image is tried again"
  update better || fail "$bad: the next image is refused: $(cat "$tmp/log")"
  [ "$(cat "$S/running")" = better ] || fail "$bad: the next image does not run"
done
