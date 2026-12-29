#!/usr/bin/env bash
# The Helm chart: a new version has the time to copy its data before the
# kubelet restarts it.
source "$(dirname "$0")/lib.bash"
cd "$root/deploy/helm/openlens/templates"

# As long as the updaters wait for a new version to be healthy.
wait=$(sed -nE 's/^HEALTH_WAIT=([0-9]+).*/\1/p' "$root/deploy/docker/openlens-compose-update")
for f in statefulset.yaml "$root/deploy/k8s/base/openlens.yaml"; do
  read -r period failures < <(awk '/startupProbe:/ { on = 1 } on && /periodSeconds:/ { p = $2 } on && /failureThreshold:/ { print p, $2; exit }' "$f")
  [ $((period * failures)) -ge "${wait:?no HEALTH_WAIT}" ] || fail "$f: the start probe allows $((period * failures)) s, a new version may need $wait s"
done
