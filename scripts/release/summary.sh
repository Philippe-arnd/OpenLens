#!/usr/bin/env bash
# One table for a release (#258): did every part of it land? Each check
# prints a row; a check whose input is not configured is "skipped", never a
# failure. Exit 1 when a check failed, or when a run is missing or not over.
# Usage: summary.sh <tag>   (GH_TOKEN, GITHUB_REPOSITORY; optional
# OPENLENS_PROD_URL: a running instance that should be on the version)
set -uo pipefail
tag="$1"
v="${tag#v}"
repo="${GITHUB_REPOSITORY:-Philippe-arnd/OpenLens}"
fail=0
row() { printf '| %s | %s | %s |\n' "$1" "$2" "$3"; [ "$2" = "❌ failed" ] && fail=1; return 0; }
run_of() { # "status conclusion" of the latest run of a workflow for the tag
  # 300 runs: publish.yml also runs at every push to main.
  gh run list -R "$repo" --workflow "$1" --limit 300 --json status,conclusion,headBranch,displayTitle \
    -q "[.[] | select(.headBranch == \"$tag\" or .displayTitle == \"Release $tag\")][0] | select(. != null) | \"\(.status) \(.conclusion)\""
}
published() { # a row for a package that a registry has, or not, at this version
  if curl -fsS --max-time 20 -o /dev/null "$3"; then
    row "$1" "✅ ok" "$2 $v"
  else
    row "$1" "❌ failed" "$2 $v not found"
  fi
}
echo "| Check | Result | Detail |"
echo "|---|---|---|"
if assets=$(gh release view "$tag" -R "$repo" --json assets -q '"assets: \(.assets | length)"' 2> /dev/null); then
  row "GitHub release" "✅ ok" "$assets"
else
  row "GitHub release" "❌ failed" "no release $tag"
fi
for wf in publish.yml release.yml k8s.yml; do
  # Anything but a success is a failure: a part that did not start, or that
  # still runs an hour after the tag, is not out.
  c=$(run_of "$wf") || c="unknown"
  case "$c" in
    "completed success") row "$wf" "✅ ok" "run for $tag" ;;
    completed\ *) row "$wf" "❌ failed" "${c#completed }" ;;
    "") row "$wf" "❌ failed" "no run for $tag" ;;
    unknown) row "$wf" "❌ failed" "GitHub does not list its runs" ;;
    *) row "$wf" "❌ failed" "not finished: ${c% }" ;;
  esac
done
# The SDKs, asked to the registries: a dry run of npm.yml or pypi.yml on the
# tag is a success that publishes nothing. Only stable releases go there.
case "$v" in
  *-*) row "SDKs" "⏭️ skipped" "a build release is not published to npm or PyPI" ;;
  *)
    published "npm.yml" "@openlens-obs/web" "https://registry.npmjs.org/@openlens-obs/web/$v"
    published "npm.yml" "@openlens-obs/node" "https://registry.npmjs.org/@openlens-obs/node/$v"
    published "pypi.yml" "openlens-obs" "https://pypi.org/pypi/openlens-obs/$v/json"
    ;;
esac
# The public image, read like a registry client would (no docker needed).
ghcr_token=$(curl -fsS --max-time 20 "https://ghcr.io/token?scope=repository:philippe-arnd/openlens:pull" \
  | sed -n 's/.*"token":"\([^"]*\)".*/\1/p' || true)
if [ -n "$ghcr_token" ] && curl -fsSI --max-time 20 -H "Authorization: Bearer $ghcr_token" \
     -H "Accept: application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.docker.distribution.manifest.v2+json" \
     "https://ghcr.io/v2/philippe-arnd/openlens/manifests/$tag" > /dev/null; then
  row "Image" "✅ ok" "ghcr.io/philippe-arnd/openlens:$tag"
else
  row "Image" "❌ failed" "ghcr.io/philippe-arnd/openlens:$tag not found"
fi
pages=$(gh api "repos/$repo/pages" -q .html_url 2>/dev/null || true)
if [ -n "$pages" ]; then
  # Read the page first: `curl | grep -q` fails under pipefail when grep
  # stops reading early (curl exit 23), which reported a good site as failed.
  page=$(curl -fsSL --max-time 20 "$pages" || true)
  if grep -q "$v" <<< "$page"; then
    row "Site" "✅ ok" "$pages names $v"
  else
    row "Site" "❌ failed" "$pages does not name $v yet"
  fi
  # The images the site serves are the ones attached to the release
  # (screenshots.yml, #808), or docs/img on main for a release without them.
  # A warning, not a failure: Pages and its CDN can lag a few minutes.
  shots=$(grep -o 'img/[A-Za-z0-9_.-]*\.png' <<< "$page" | sort -u || true)
  stale=""
  for img in $shots; do
    served=$(curl -fsSL --max-time 20 "${pages%/}/$img" | sha256sum | cut -c1-64)
    want=$( { curl -fsSL --max-time 20 "https://github.com/$repo/releases/download/$tag/${img#img/}" \
      || curl -fsSL --max-time 20 "https://raw.githubusercontent.com/$repo/main/docs/$img"; } | sha256sum | cut -c1-64)
    [ "$served" = "$want" ] || stale="$stale ${img#img/}"
  done
  if [ -z "$shots" ]; then
    row "Images" "⚠️ warning" "the site names no image"
  elif [ -n "$stale" ]; then
    row "Images" "⚠️ warning" "differ from the release's screenshots:$stale"
  else
    row "Images" "✅ ok" "$(wc -w <<< "$shots") images match the release's screenshots"
  fi
else
  row "Site" "⏭️ skipped" "no Pages site"
fi
if [ -n "${OPENLENS_PROD_URL:-}" ]; then
  got=$(curl -fsS --max-time 20 "${OPENLENS_PROD_URL%/}/version" | sed -n 's/.*"version":"\([^"]*\)".*/\1/p' || true)
  if [ "$got" = "$v" ]; then
    row "Reference instance" "✅ ok" "runs $got"
  else
    row "Reference instance" "❌ failed" "runs ${got:-unknown}, expected $v"
  fi
else
  row "Reference instance" "⏭️ skipped" "set the OPENLENS_PROD_URL variable to check it"
fi
exit "$fail"
