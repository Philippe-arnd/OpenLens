#!/usr/bin/env bash
# The release version comes from the tag (#808): a release build runs this on
# its tag before building, so `openlens-cli --version`, `GET /version`, the
# upgrade check and the npm packages all carry the tag's version, whatever
# version `main` is on. It rewrites, in the working tree only:
# - the Cargo workspace version, and the workspace crates in Cargo.lock (so a
#   `--locked` build still passes);
# - the version of @openlens-obs/web (and its package-lock.json) and
#   @openlens-obs/node;
# - the version of the Python SDK (pyproject.toml and `__version__`) and of the
#   Ruby SDK (`OpenLens::VERSION`, which its gemspec reads), both published as
#   openlens-obs (D-146).
# Prints the version it set. A build release (vX.Y.Z-YYMMDD-sha) gets X.Y.Z:
# a short sha is not always a valid SemVer identifier (a leading zero).
# With --cargo, only the Cargo workspace: the Nix package has no Node.js, and
# builds no SDK (deploy/nix/package.nix).
# usage: scripts/release/set-version.sh [--cargo] vX.Y.Z
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo_only=
if [ "${1:-}" = --cargo ]; then cargo_only=1; shift; fi
tag="${1:?usage: scripts/release/set-version.sh [--cargo] vX.Y.Z}"
v="${tag#v}"
if [[ "$v" =~ ^([0-9]+\.[0-9]+\.[0-9]+)-[0-9]{6}-[0-9a-f]{7,}$ ]]; then v="${BASH_REMATCH[1]}"; fi
[[ "$v" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || { echo "not a release version: $tag" >&2; exit 1; }

# Crates that take the workspace version.
members=$(find . -name Cargo.toml -not -path './target/*' -not -path '*/node_modules/*' \
  -exec grep -l '^version.workspace = true' {} + \
  | xargs awk '/^\[package\]/{p=1;next} /^\[/{p=0} p && /^name = /{gsub(/"/,"",$3); print $3}')
[ -n "$members" ] || { echo "no workspace crate found" >&2; exit 1; }

awk -v v="$v" '/^\[workspace\.package\]/{w=1; print; next} /^\[/{w=0}
  w && /^version = /{print "version = \"" v "\""; w=0; next} {print}' Cargo.toml > Cargo.toml.new
mv Cargo.toml.new Cargo.toml

awk -v v="$v" -v names="$members" 'BEGIN{n=split(names, a, "\n"); for (i=1; i<=n; i++) m[a[i]]=1}
  /^name = /{name=$3; gsub(/"/,"",name)}
  /^version = / && (name in m){print "version = \"" v "\""; name=""; next}
  /^\[\[package\]\]/{name=""} {print}' Cargo.lock > Cargo.lock.new
mv Cargo.lock.new Cargo.lock
grep -q "^version = \"$v\"" Cargo.toml || { echo "Cargo.toml version not set" >&2; exit 1; }
if [ -n "$cargo_only" ]; then echo "$v"; exit 0; fi

node - "$v" <<'EOF'
const fs = require("fs");
const v = process.argv[2];
const edit = (file, f) => {
  const j = JSON.parse(fs.readFileSync(file, "utf8"));
  f(j);
  fs.writeFileSync(file, JSON.stringify(j, null, 2) + "\n");
};
edit("sdk/js/package.json", (j) => { j.version = v; });
edit("sdk/node/package.json", (j) => { j.version = v; });
edit("sdk/js/package-lock.json", (j) => { j.version = v; j.packages[""].version = v; });
EOF

# Python and Ruby SDKs: one version line each, rewritten in place.
setline() { # file, line pattern, replacement line
  sed "s/$2.*/$3/" "$1" > "$1.new" && mv "$1.new" "$1"
  grep -q "^$3\$" "$1" || { echo "$1 version not set" >&2; exit 1; }
}
setline sdk/python/pyproject.toml '^version = ' "version = \"$v\""
setline sdk/python/openlens/__init__.py '^__version__ = ' "__version__ = \"$v\""
setline sdk/ruby/lib/openlens.rb '^  VERSION = ' "  VERSION = \"$v\""

echo "$v"
