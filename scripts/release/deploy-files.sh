#!/usr/bin/env bash
# The deploy files of a release, generated at publication (#808) instead of
# committed to main by the release train. Writes into <out-dir>:
# - openlens-k8s.yaml: the plain Kubernetes manifests (deploy/k8s/base,
#   rendered from the chart) on the image of this tag;
# - openlens-coolify.yaml, openlens-swarm.yaml: the Coolify template and the
#   Swarm stack on the minor channel of this release (X.Y), or on the exact
#   tag for a pre-release.
# The release attaches them, so `releases/latest/download/<file>` is always
# the newest stable one. Needs helm.
# usage: scripts/release/deploy-files.sh vX.Y.Z <out-dir>
set -euo pipefail
tag="${1:?usage: deploy-files.sh vX.Y.Z <out-dir>}"
out="${2:?usage: deploy-files.sh vX.Y.Z <out-dir>}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
v="${tag#v}"
case "$v" in
  *-*) channel="$tag" ;;
  *) IFS=. read -r major minor _ <<< "$v"; channel="$major.$minor" ;;
esac

# The chart with this release's version, rendered like scripts/render-k8s.sh.
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
cp -r "$root/deploy/helm/openlens" "$tmp/chart"
sed -i "s/^appVersion: .*/appVersion: \"$tag\"/; s/^version: .*/version: $v/" "$tmp/chart/Chart.yaml"
{
  echo "# OpenLens $tag: plain Kubernetes manifests, rendered from the Helm chart."
  echo "# kubectl create namespace openlens && kubectl apply -n openlens -f openlens-k8s.yaml"
  helm template openlens "$tmp/chart" --skip-tests \
    --set adminToken.existingSecret=openlens-admin --set adminToken.optional=true \
    | grep -v -e '^ *helm.sh/chart:' -e '^ *app.kubernetes.io/managed-by:' -e '^# Source:'
} > "$out/openlens-k8s.yaml"
grep -q "ghcr.io/philippe-arnd/openlens:$tag\"" "$out/openlens-k8s.yaml" \
  || { echo "openlens-k8s.yaml does not run $tag" >&2; exit 1; }

for f in coolify swarm; do
  sed -E "s#^(\s*image: ghcr.io/philippe-arnd/openlens):.*#\\1:$channel#" \
    "$root/deploy/$f/openlens.yaml" > "$out/openlens-$f.yaml"
  grep -q "image: ghcr.io/philippe-arnd/openlens:$channel$" "$out/openlens-$f.yaml" \
    || { echo "openlens-$f.yaml does not follow $channel" >&2; exit 1; }
done
ls "$out"/openlens-k8s.yaml "$out"/openlens-coolify.yaml "$out"/openlens-swarm.yaml
