#!/usr/bin/env bash
# The [Unreleased] section of the CHANGELOG that a release ships (#808).
# main keeps one [Unreleased] section: nothing renames it after a release.
# So the entries of a release are those under [Unreleased] at its commit
# that were not there at the previous release's tag. Subsection headings
# (### Added...) are kept only when an entry is left under them.
# usage: scripts/release/unreleased.sh [<ref>] [<previous tag>]
#   <ref>: the commit to read (default: the file $CHANGELOG, or CHANGELOG.md)
set -euo pipefail
ref="${1:-}"
prev="${2:-}"
section() { awk 'index($0, "## [Unreleased]") == 1 && !done {on=1; next} on && /^## \[/ {on=0; done=1} on {print}'; }
if [ -n "$ref" ]; then now=$(git show "$ref:CHANGELOG.md" | section); else now=$(section < "${CHANGELOG:-CHANGELOG.md}"); fi
old=""
if [ -n "$prev" ] && git cat-file -e "$prev:CHANGELOG.md" 2> /dev/null; then
  old=$(git show "$prev:CHANGELOG.md" | section)
fi
OLD="$old" awk '
  BEGIN { n = split(ENVIRON["OLD"], o, "\n"); for (i = 1; i <= n; i++) if (o[i] ~ /^- /) seen[o[i]] = 1 }
  /^### / { head = $0; shown = 0; next }
  /^- / {
    if ($0 in seen) { skip = 1; next }
    skip = 0
    if (head != "" && !shown) { if (out) print ""; print head; print ""; shown = 1 }
    print; out = 1; next
  }
  /^[[:space:]]*$/ { next }
  # A continuation line (indented) follows its entry.
  { if (!skip) print }
' <<< "$now"
