#!/usr/bin/env bash
# scripts/release/unreleased.sh and notes.sh: what a release says it ships.
source "$(dirname "$0")/lib.bash"

repo=$tmp/repo
git init -q "$repo"
cd "$repo"
entries() { # $1 entries, then the text of $2
  printf '# Changelog\n\n## [Unreleased]\n\n### Added\n'
  for ((i = 0; i < $1; i++)); do printf -- '- **Entry %05d**: %0100d\n  more of it\n' "$i" 0; done
  printf '%s\n## [0.1.0]\n\n- Old\n' "${2:-}"
}
# An [Unreleased] section longer than Linux takes in one variable (128 KiB).
entries 1500 > CHANGELOG.md
[ "$(wc -c < CHANGELOG.md)" -gt 131072 ]
git add . && g commit -qm one && git tag v0.2.0
entries 1500 $'- **New**: this\n  and that\n\n### Fixed\n- **Bug**: gone\n' > CHANGELOG.md
git add . && g commit -qm two

want=$'### Added\n\n- **New**: this\n  and that\n\n### Fixed\n\n- **Bug**: gone'
got=$("$root/scripts/release/unreleased.sh" HEAD v0.2.0) || fail "unreleased.sh stops on a long section"
[ "$got" = "$want" ] || fail "unreleased.sh gave: $got"
[ "$(CHANGELOG=CHANGELOG.md "$root/scripts/release/unreleased.sh" "" v0.2.0)" = "$want" ] || fail "the file gives other entries than the commit"
"$root/scripts/release/notes.sh" v0.3.0 v0.2.0 HEAD > notes || fail "notes.sh stops"
grep -qxF -- '- **Bug**: gone' notes || fail "the notes lack an entry"

# Nothing new is an empty answer, and only that: the release train counts lines.
[ -z "$("$root/scripts/release/unreleased.sh" HEAD HEAD)" ] || fail "old entries are given as new"
if "$root/scripts/release/unreleased.sh" HEAD v9.9.9 2> err; then fail "an unknown tag is taken for no entry"; fi
grep -q 'v9.9.9' err || fail "the reason is not said"
if GITHUB_ACTIONS=true "$root/scripts/release/unreleased.sh" nosuch v0.2.0 2> err; then fail "an unknown commit is taken for no entry"; fi
grep -q '^::error::' err || fail "no annotation in a workflow"
