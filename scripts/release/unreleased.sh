#!/usr/bin/env bash
# The [Unreleased] section of the CHANGELOG that a release ships (#808).
# main keeps one [Unreleased] section: nothing renames it after a release.
# So the entries of a release are those under [Unreleased] at its commit
# that were not there at the previous release's tag. Subsection headings
# (### Added...) are kept only when an entry is left under them.
# usage: scripts/release/unreleased.sh [<ref>] [<previous tag>]
#   <ref>: the commit to read (default: the file $CHANGELOG, or CHANGELOG.md)
# Nothing on stdout means "no new entry", and callers count lines: any other
# reason for it is said on stderr, as an annotation in a workflow.
set -euo pipefail
ref="${1:-}"
prev="${2:-}"
say() { echo "${GITHUB_ACTIONS:+::error::}unreleased.sh: $*" >&2; }
# (141 is a reader that wanted no more, `| head` for example.)
trap '[ $? = 141 ] || say "stopped at line $LINENO: the entries of ${ref:-the working tree} are not known"' ERR
section() { awk 'index($0, "## [Unreleased]") == 1 && !done {on=1; next} on && /^## \[/ {on=0; done=1} on {print}'; }
if [ -n "$ref" ]; then now=$(git show "$ref:CHANGELOG.md" | section); else now=$(section < "${CHANGELOG:-CHANGELOG.md}"); fi
old=""
if [ -n "$prev" ]; then
  git rev-parse -q --verify "$prev^{commit}" > /dev/null || { say "no tag $prev"; exit 1; }
  # Releases before the CHANGELOG have none: everything is new.
  if git cat-file -e "$prev:CHANGELOG.md" 2> /dev/null; then
    old=$(git show "$prev:CHANGELOG.md" | section)
  fi
fi
# Both sections go through files: Linux refuses an argument or an environment
# variable of 128 KiB or more, and [Unreleased] only grows.
awk '
  pass == 1 { if (/^- /) seen[$0] = 1; next }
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
' pass=1 <(printf '%s\n' "$old") pass=2 <(printf '%s\n' "$now")
