#!/usr/bin/env bash
# The Helm chart: every pod it makes goes where the chart is told to run, and
# a new version has the time to copy its data before the kubelet restarts it.
source "$(dirname "$0")/lib.bash"
cd "$root/deploy/helm/openlens/templates"

# Every template with containers. The backup job has an affinity of its own:
# the node of OpenLens, which already satisfies the chart's.
pods=$(grep -rlE '^ *containers:' .)
[ "$(wc -l <<< "$pods")" -ge 4 ] || fail "pod templates not found: $pods"
for f in $pods; do
  want="nodeSelector tolerations"
  grep -q podAffinity "$f" || want="$want affinity"
  for key in $want; do
    grep -A1 -F "{{- with .Values.$key }}" "$f" | grep -qE "^ *$key: \{\{- toYaml \. " || fail "$f does not follow $key"
  done
done

# As long as the updaters wait for a new version to be healthy.
wait=$(sed -nE 's/^HEALTH_WAIT=([0-9]+).*/\1/p' "$root/deploy/docker/openlens-compose-update")
for f in statefulset.yaml "$root/deploy/k8s/base/openlens.yaml"; do
  read -r period failures < <(awk '/startupProbe:/ { on = 1 } on && /periodSeconds:/ { p = $2 } on && /failureThreshold:/ { print p, $2; exit }' "$f")
  [ $((period * failures)) -ge "${wait:?no HEALTH_WAIT}" ] || fail "$f: the start probe allows $((period * failures)) s, a new version may need $wait s"
done
