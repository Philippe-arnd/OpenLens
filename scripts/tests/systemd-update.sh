#!/usr/bin/env bash
# deploy/systemd/openlens-update: which release it takes, and what a failed
# update leaves. Its functions run on a data directory of the test, with a
# service that is played by a few files.
source "$(dirname "$0")/lib.bash"
script=$root/deploy/systemd/openlens-update

# --- The newest release of a channel, asked to GitHub.

fake curl << 'CURL'
for url; do :; done
echo "$url" >> "$tmp/asked"
code=404 body=""
case "$url" in
  */git/matching-refs/tags/v)
    code=200
    body=$(printf '%s\n' v0.6.0 v0.6.1 v0.19.0 v0.19.1-270101-abc1234 v0.20.0 v0.21.0 | jq -R '{ref: "refs/tags/\(.)"}' | jq -s .)
    ;;
  */git/matching-refs/tags/v0.6.) code=200 body='[{"ref":"refs/tags/v0.6.0"},{"ref":"refs/tags/v0.6.1"},{"ref":"refs/tags/v0.6.2-270101-abc1234"}]' ;;
  */git/matching-refs/tags/*) code=200 body='[]' ;;
  */releases/tags/v0.20.0) code=200 body='{"tag_name":"v0.20.0","draft":false,"prerelease":true}' ;;
  */releases/tags/v0.19.0 | */releases/tags/v0.6.1) code=200 body='{"tag_name":"x","draft":false,"prerelease":false,"body":"a\nb"}' ;;
esac
[ "${REFUSED:-}" = "" ] || code=403
[ "$code" = 200 ] || body=""
printf '%s\n%s' "$body" "$code"
[ "$code" = 200 ] || exit 22
CURL
export tmp
newest() { # channel; prints the tag, as the script $2 finds it
  : > "$tmp/asked"
  with_fakes "${3:-bash}" -c "set -eu; REPO=o/r; $(functions_of "$2" github resolve_tag); resolve_tag $1"
}
for s in "$script bash" "$root/deploy/systemd/install.sh sh"; do
  read -r file shell <<< "$s"
  # v0.21.0 is tagged and not released yet, v0.20.0 was withdrawn.
  [ "$(newest latest "$file" "$shell")" = v0.19.0 ] || fail "$file: wrong newest release"
  [ "$(newest 0.6 "$file" "$shell")" = v0.6.1 ] || fail "$file: wrong release of an old minor"
  [ "$(wc -l < "$tmp/asked")" -le 2 ] || fail "$file: too many calls: $(cat "$tmp/asked")"
  [ -z "$(newest 0.7 "$file" "$shell")" ] || fail "$file: a release in an empty channel"
  if REFUSED=yes newest latest "$file" "$shell" > /dev/null; then fail "$file: no answer is taken for no release"; fi
done

# --- An update that fails.

# The service: `current` is what runs. The new release (v2) copies the data
# as the server does, then writes what v1 cannot read. v1 is a release up to
# 0.19.0: on data of another version, it makes a copy and keeps one.
cat > "$tmp/service" << 'EOS'
log() { echo "$*" >> "$tmp/log"; }
die() { log "$*"; exit 1; }
unit_env() { [ "$1" != OPENLENS_DATA_DIR ] || echo "$DATA"; }
resolve_tag() { echo v2; }
fetch_release() { mkdir -p "$ROOT/$1"; }
stamp() { cat "$DATA/openlens-version.json" 2> /dev/null || echo none; }
copy_data() { # into the folder $1
  mkdir "$upgrade/$1"
  cp -a "$DATA/events" "$DATA/wal" "$DATA/meta.db" "$upgrade/$1/"
}
systemctl() {
  case "$1" in
    restart | start) ;;
    *) return 0 ;;
  esac
  up=no
  case "$(current_tag)" in
    v2)
      case "$NEW" in
        old-name) copy_data 2027-01-01T04-00-00Z ;;
        named) copy_data 2027-01-01T04-00-00Z-from-1 ;;
        no-copy) ;;
        refused) return 1 ;;
      esac
      echo v2 > "$DATA/openlens-version.json"
      echo unreadable > "$DATA/events/day"
      ;;
    v1)
      if [ "$(stamp)" != v1 ]; then
        made=$((made + 1))
        copy_data "2027-01-01T04-2$made-00Z"
        for old in "$upgrade"/*Z; do [ "$old" = "$upgrade/2027-01-01T04-2$made-00Z" ] || rm -r "$old"; done
      fi
      echo v1 > "$DATA/openlens-version.json"
      if [ "$(cat "$DATA/events/day")" = good ]; then up=yes; fi
      ;;
  esac
}
wait_healthy() { [ "$up" = yes ]; }
EOS
export DATA=$tmp/data ROOT=$tmp/opt upgrade=$tmp/data/backups/upgrade
prepare() {
  rm -rf "$DATA" "$ROOT" "$tmp/log"
  mkdir -p "$DATA/events" "$DATA/wal" "$DATA/icons" "$upgrade" "$ROOT/v1"
  ln -s v1 "$ROOT/current"
  echo good > "$DATA/events/day"
  echo meta > "$DATA/meta.db"
  echo wal > "$DATA/meta.db-wal"
  echo key > "$DATA/.secret.key"
  echo v1 > "$DATA/openlens-version.json"
}
update() { # how the new release fails; then what to run in between
  NEW=$1 bash -c "set -euo pipefail; CHANNEL=latest KEEP=3 UNIT=openlens.service
    renames=() made=0
    $(functions_of "$script" data_dir current_tag point_to upgrade_copy keep_copy rename undo_renames restore_upgrade_backup main)
    $(cat "$tmp/service")
    ${2:-}
    main"
}
events() { cat "$DATA/events/day"; }
said() { grep -q "$1" "$tmp/log" || fail "not said: $1, in: $(cat "$tmp/log")"; }

for name in old-name named; do
  prepare
  if update $name; then fail "$name: a rolled back update must fail"; fi
  [ "$(events)" = good ] || fail "$name: the data is not the one from before: $(cat "$tmp/log")"
  [ "$(readlink "$ROOT/current")" = v1 ] || fail "$name: not back on v1"
  [ ! -e "$DATA/.replaced" ] || fail "$name: the replaced data stays"
  [ -f "$DATA/.secret.key" ] && [ -d "$DATA/icons" ] || fail "$name: keys or icons are gone"
  [ ! -e "$DATA/meta.db-wal" ] || fail "$name: a journal of the replaced meta.db stays"
  said 'rolled back to v1 with the data from before v2'
  # It is not tried again every day.
  update $name || fail "$name: the second run fails"
  said 'v2 failed its health check here before'
done

# A service that systemd refuses to start is a failed update, not the end of the script.
prepare
if update refused; then fail "a refused start must fail the update"; fi
said 'rolled back to v1; v2 failed'
grep -qx v2 "$ROOT/failed" || fail "the refused release is not remembered"

# No copy: nothing is touched.
prepare
if update no-copy; then fail "v1 cannot start on this data"; fi
said 'there is no upgrade backup to restore'
[ "$(events)" = unreadable ] || fail "the data changed without a copy to restore"

# A step that fails leaves the data as it was, and the copy where it is.
prepare
# shellcheck disable=SC2016
if update named 'mv() { case "$*" in *"/meta.db "*) return 1 ;; esac; command mv "$@"; }'; then fail "a failed restore must fail"; fi
said 'nothing was deleted'
if grep -q 'with the data from before' "$tmp/log"; then fail "a failed restore is called a success"; fi
[ "$(events)" = unreadable ] || fail "half of the copy is in place"
[ -f "$DATA/meta.db" ] && [ -d "$DATA/wal" ] || fail "a part of the data is gone"
[ ! -e "$DATA/.replaced" ] || fail "the undo left something behind: $(ls "$DATA/.replaced")"
[ "$(cat "$upgrade/2027-01-01T04-00-00Z-from-1/events/day")" = good ] || fail "the copy is not whole any more"

# backups/ on another disk: a copy that fails half-way deletes nothing.
prepare
elsewhere='stat() { echo "$3"; }'
if update named "$elsewhere; cp() { case \"\$*\" in *.restoring*) mkdir -p \"$DATA/.restoring/events\"; return 1 ;; esac; command cp \"\$@\"; }"; then fail "a failed copy must fail"; fi
[ "$(events)" = unreadable ] && [ -f "$DATA/meta.db" ] || fail "the data went before its replacement was there"
[ ! -e "$DATA/.restoring" ] || fail "a partial copy stays"
prepare
if update named "$elsewhere"; then fail "a rolled back update must fail"; fi
[ "$(events)" = good ] || fail "the copy from another disk is not in place"
[ "$(cat "$upgrade/2027-01-01T04-00-00Z-from-1/events/day")" = good ] || fail "the copy on the other disk is gone"
[ ! -e "$DATA/.restoring" ] || fail "the staged copy stays"
