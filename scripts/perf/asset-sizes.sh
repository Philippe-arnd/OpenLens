#!/usr/bin/env bash
# Print the raw, gzip -9 and Brotli -q 11 sizes (bytes) of the files the
# server embeds and serves to browsers: the dashboard's CSS and first-party
# scripts, the replay player, and the SDK bundles (#678). Needs gzip and
# brotli; no build. The server compresses at the library's default level
# (#674), so its bytes on the wire are a little larger: these are the floor.
#
# With IMAGE=ghcr.io/philippe-arnd/openlens:<tag>, also prints the
# compressed size of each platform of that image, from the registry
# manifests only (needs docker buildx and jq; nothing is pulled).
set -euo pipefail
cd "$(dirname "$0")/../.."

# The stylesheet as it is served: its files in the order of `css.rs`.
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
sed -n 's|^ *include_str!("\.\./\(assets/css/.*\.css\)"),$|crates/ui/\1|p' \
  crates/ui/src/css.rs | xargs cat >"$work/app.css"

printf '%-40s %9s %9s %9s\n' file raw gzip brotli
for f in "$work/app.css" crates/ui/assets/*.js \
  sdk/js/dist/openlens-player.min.js sdk/js/dist/openlens-player.min.css \
  sdk/js/dist/openlens.min.js sdk/js/dist/openlens-replay.min.js \
  sdk/js/dist/openlens-survey.min.js; do
  printf '%-40s %9d %9d %9d\n' "$f" "$(wc -c <"$f")" \
    "$(gzip -9 -c "$f" | wc -c)" "$(brotli -c -q 11 "$f" | wc -c)"
done

if [ -n "${IMAGE:-}" ]; then
  echo
  echo "image $IMAGE (compressed layers, bytes)"
  docker buildx imagetools inspect --raw "$IMAGE" |
    jq -r '.manifests[] | select(.platform.os == "linux") | "\(.platform.architecture) \(.digest)"' |
    while read -r arch digest; do
      size=$(docker buildx imagetools inspect --raw "${IMAGE%:*}@$digest" | jq '[.layers[].size] | add')
      printf '%-8s %12d\n' "$arch" "$size"
    done
fi
