#!/usr/bin/env bash
# deploy/systemd/install.sh, run again on an install: what the admin changed
# in the service stays, and one update timer runs.
source "$(dirname "$0")/lib.bash"
script=$root/deploy/systemd/install.sh

export UNITS=$tmp/units ROOT=$tmp/opt
mkdir -p "$UNITS/timers.target.wants"
unit=$UNITS/openlens.service
run() { # what to run with the functions of the script
  sh -c "set -eu
    log() { echo \"\$*\" >> '$tmp/log'; }
    systemctl() { echo \"\$*\" >> '$tmp/systemctl'; }
    $(functions_of "$script" install_unit shipped stop_other_timers)
    $1"
}
release() { printf 'Environment=OPENLENS_DATA_DIR=/var/lib/openlens\n# %s\n' "$1" > "$tmp/$1"; }
release one; release two; release three

[ "$(run "install_unit '$tmp/one'; echo \$kept_unit")" = no ] && cmp -s "$unit" "$tmp/one" || fail "a first install has no service"
[ "$(run "install_unit '$tmp/two'; echo \$kept_unit")" = no ] && cmp -s "$unit" "$tmp/two" || fail "a service nobody changed is not updated"
sed -i 's#/var/lib/openlens#/srv/openlens#' "$unit"
for next in two three; do
  [ "$(run "install_unit '$tmp/$next'; echo \$kept_unit")" = yes ] || fail "the changes are not said"
  grep -q '=/srv/openlens$' "$unit" || fail "the data directory the admin set is lost"
  cmp -s "$ROOT/openlens.service" "$tmp/$next" || fail "the service of the release is nowhere"
done
rm "$unit"
[ "$(run "install_unit '$tmp/three'; echo \$kept_unit")" = no ] && cmp -s "$unit" "$tmp/three" || fail "the service of the release is not taken once the file is deleted"

# The timers enabled here, as systemd links them.
timer() { echo "openlens-update@$1.timer"; }
for c in latest 0.18; do ln -s "$UNITS/openlens-update@.timer" "$UNITS/timers.target.wants/$(timer $c)"; done
run "stop_other_timers 0.18"
[ "$(cat "$tmp/systemctl")" = "disable --now $(timer latest)" ] || fail "wrong timers stopped: $(cat "$tmp/systemctl")"
rm "$UNITS/timers.target.wants/"* "$tmp/systemctl"
run "stop_other_timers latest"
[ ! -e "$tmp/systemctl" ] || fail "a timer is stopped where there is none"
