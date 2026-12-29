#!/usr/bin/env bash
# The version of the Nix package: what an archive of a release and of a later
# commit says (.gitattributes), read with the patterns of
# deploy/nix/package.nix, then set in the Cargo workspace. Nix itself is not
# run here.
source "$(dirname "$0")/lib.bash"

nix=$root/deploy/nix/package.nix
said=deploy/nix/archive-version.txt
repo=$tmp/repo
mkdir "$repo"
(cd "$root" && git ls-files -z -- Cargo.lock '*Cargo.toml' .gitattributes "$said" scripts/release/set-version.sh \
  | xargs -0 cp --parents -t "$repo")
cd "$repo"
git init -q
g add -A
export GIT_COMMITTER_DATE=2026-12-30T10:00:00Z
g commit -qm one

# The two lines an archive of $1 has, and the version they give: the pattern
# $2 of package.nix must match the first.
archived() { git archive "$1" "$said" | tar -xO "$said"; }
parts() {
  python3 - "$nix" "$2" "$(archived "$1" | head -1)" << 'PY'
import re, sys
nix, name, tag = sys.argv[1:]
pattern = re.search(rf'^  {name} = builtins\.match "([^"]+)" tag;$', open(nix).read(), re.M)[1]
found = re.fullmatch(pattern, tag)
print(*(found.groups() if found else ["no match:", tag]))
PY
}

# No tag, and a clone: neither pattern matches, Cargo.toml decides.
[[ "$(parts HEAD release) $(parts HEAD after)" == "no match:"*"no match:"* ]] || fail "a source without a tag has a version"
grep -q '^\$Format:' "$said" || fail "the file is not a pattern in a clone"

# A release. The tags of the builds and of the Go SDK are not its version.
g tag -a v0.19.1 -m "OpenLens v0.19.1"
g tag -a sdk/go/v0.19.1 -m "Go SDK"
g tag v0.20.0-261230-0123456
[ "$(parts HEAD release)" = 0.19.1 ] || fail "the archive of a tag: $(parts HEAD release)"

# A later commit of main.
g commit -q --allow-empty -m two
[[ "$(parts HEAD after)" =~ ^0\.19\ 1\ g[0-9a-f]{12}$ ]] || fail "the archive of main: $(parts HEAD after)"
[ "$(archived HEAD | sed -n 2p)" = 2026-12-30 ] || fail "no date: $(archived HEAD)"

# The version of the binary, without Node.js and without the SDKs. A build of
# main keeps its suffix.
for v in 0.19.1 0.19.2-261230-g0123456789ab; do
  [ "$(bash scripts/release/set-version.sh --cargo "v$v")" = "$v" ]
  grep -qx "version = \"$v\"" Cargo.toml || fail "Cargo.toml is not on $v"
  grep -qx 'name = "openlens"' Cargo.lock
  [ "$(grep -A1 -E '^name = "openlens(-cli)?"$' Cargo.lock | grep -cx "version = \"$v\"")" = 2 ] || fail "Cargo.lock is not on $v"
  [ -z "$(git status --porcelain | grep -v ' Cargo\.')" ] || fail "more than Cargo files changed"
done
grep -q 'set-version.sh --cargo v\${version}' "$nix" || fail "the package does not set its version"
