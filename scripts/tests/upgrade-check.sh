#!/usr/bin/env bash
# scripts/upgrade-check.sh: it passes when the same facts are read from the
# three starts, and never when they cannot be read.
source "$(dirname "$0")/lib.bash"

fake docker < /dev/null
fake sleep < /dev/null
# A server that keeps its data, less what $BROKEN names.
fake curl << 'CURL'
body="" url=""
while [ $# -gt 0 ]; do case "$1" in -d) body=$2; shift ;; http*) url=$1 ;; -w) code=200; shift ;; esac; shift; done
case "$url $body" in
  *" "*"$BROKEN"*) [ -z "$BROKEN" ] || exit 22 ;;
esac
case "$url" in
  */capture*) echo '{"accepted":180}' ;;
  */sql) case "$body" in
      *"GROUP BY"*) echo '{"rows":[{"event":"note_saved","n":60}]}' ;;
      *sessions*) echo '{"rows":[{"n":180,"ids":20,"sessions":60}]}' ;;
      *) echo "{\"rows\":[{\"n\":${COUNT:-180}}]}" ;;
    esac ;;
  */flags) echo '{"flags":[{"key":"upgrade-check","enabled":true,"rollout":25}]}' ;;
  */feature-map) echo "{\"yaml\":\"${MAP-roles:}\"}" ;;
  */api/projects) echo '{"projects":[{"id":"default","key":"pk_upgrade"}]}' ;;
esac
[ -z "${code:-}" ] || printf '%s' "$code"
CURL
export BROKEN=""
check() { with_fakes "$root/scripts/upgrade-check.sh" old new > "$tmp/out" 2>&1; }

check || fail "a server that keeps its data is refused: $(cat "$tmp/out")"
grep -q '^upgrade check passed' "$tmp/out" || fail "$(cat "$tmp/out")"
if COUNT=0 check; then fail "a server that never gives the events is accepted"; fi
if BROKEN="GROUP BY" check; then fail "a query that fails with both versions is accepted"; fi
grep -q 'UPGRADE FAIL: cannot read: by event' "$tmp/out" || fail "the reason is not said: $(cat "$tmp/out")"
if MAP="" check; then fail "an empty answer from both versions is accepted"; fi
