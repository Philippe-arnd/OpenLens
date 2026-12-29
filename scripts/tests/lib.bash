# Shared by the tests beside it: `source` it first. Each test is a bash
# script that ends with an error when something is wrong; `cargo test -p
# xtask` runs them all (xtask/src/script_tests.rs), and so does
# `for t in scripts/tests/*.sh; do bash "$t"; done`.
# They need bash, git, jq, python3 and the GNU tools, and touch nothing
# outside a temporary directory: no network, no Docker, no systemd.
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null PYTHONDONTWRITEBYTECODE=1

fail() { echo "FAIL ($(basename "$0")): $*" >&2; exit 1; }

for tool in git jq python3; do
  command -v "$tool" > /dev/null || fail "$tool is missing"
done

# git with an identity of its own.
g() { git -c user.name=test -c user.email=test "$@"; }

# A command of the test's own, read from stdin: it takes the place of the real one $1.
fakes=$tmp/bin
mkdir "$fakes"
fake() { { echo '#!/usr/bin/env bash'; cat; } > "$fakes/$1"; chmod 755 "$fakes/$1"; }
with_fakes() { PATH="$fakes:$PATH" "$@"; }

# The text of functions $2... of script $1, to run them without the script.
functions_of() {
  local file=$1 f; shift
  for f; do
    grep -qxF "$f() {" "$file" || fail "no function $f in $file"
    awk -v first="$f() {" '$0 == first { on = 1 } on { print } on && $0 == "}" { exit }' "$file"
  done
}
