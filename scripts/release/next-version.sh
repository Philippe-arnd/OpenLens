#!/usr/bin/env bash
# The version of the next stable release (#808), read from the tags, not
# from a commit on main: the next minor after the newest stable tag
# (v0.12.3 -> 0.13.0). When the Cargo.toml workspace version is above that
# tag and not tagged yet, it wins: a person chose it in a PR (a major
# release, or the first release after #808). The release train tags it, the
# notes draft and build releases are named after it.
# usage: scripts/release/next-version.sh   (prints X.Y.Z)
set -euo pipefail
cd "$(dirname "$0")/../.."
cur=$(awk '/^\[workspace\.package\]/{w=1; next} /^\[/{w=0}
  w && /^version = /{gsub(/"/, "", $3); print $3; exit}' Cargo.toml)
last=$(git tag --list 'v*' --sort=-v:refname | grep -v -e - | head -1 || true)
last="${last#v}"
if [ -z "$last" ]; then echo "$cur"; exit 0; fi
if [ "$cur" != "$last" ] && [ "$(printf '%s\n%s\n' "$cur" "$last" | sort -V | tail -1)" = "$cur" ] \
  && ! git rev-parse -q --verify "refs/tags/v$cur" > /dev/null; then
  echo "$cur"; exit 0
fi
IFS=. read -r major minor _ <<< "$last"
echo "$major.$((minor + 1)).0"
