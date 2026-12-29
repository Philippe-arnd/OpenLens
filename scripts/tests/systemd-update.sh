#!/usr/bin/env bash
# deploy/systemd/openlens-update: which release it takes, and what a failed
# update leaves. Its functions run on a data directory of the test, with a
# service that is played by a few files.
source "$(dirname "$0")/lib.bash"
script=$root/deploy/systemd/openlens-update

# --- The newest release of a channel, asked to GitHub.

fake curl << 'CURL'
for url; do :; done
echo "$url" >> "$tmp/asked"
code=404 body=""
case "$url" in
  */git/matching-refs/tags/v)
    code=200
    body=$(printf '%s\n' v0.6.0 v0.6.1 v0.19.0 v0.19.1-270101-abc1234 v0.20.0 v0.21.0 | jq -R '{ref: "refs/tags/\(.)"}' | jq -s .)
    ;;
  */git/matching-refs/tags/v0.6.) code=200 body='[{"ref":"refs/tags/v0.6.0"},{"ref":"refs/tags/v0.6.1"},{"ref":"refs/tags/v0.6.2-270101-abc1234"}]' ;;
  */git/matching-refs/tags/*) code=200 body='[]' ;;
  */releases/tags/v0.20.0) code=200 body='{"tag_name":"v0.20.0","draft":false,"prerelease":true}' ;;
  */releases/tags/v0.19.0 | */releases/tags/v0.6.1) code=200 body='{"tag_name":"x","draft":false,"prerelease":false,"body":"a\nb"}' ;;
esac
[ "${REFUSED:-}" = "" ] || code=403
[ "$code" = 200 ] || body=""
printf '%s\n%s' "$body" "$code"
[ "$code" = 200 ] || exit 22
CURL
export tmp
newest() { # channel; prints the tag, as the script $2 finds it
  : > "$tmp/asked"
  with_fakes "${3:-bash}" -c "set -eu; REPO=o/r; $(functions_of "$2" github resolve_tag); resolve_tag $1"
}
for s in "$script bash" "$root/deploy/systemd/install.sh sh"; do
  read -r file shell <<< "$s"
  # v0.21.0 is tagged and not released yet, v0.20.0 was withdrawn.
  [ "$(newest latest "$file" "$shell")" = v0.19.0 ] || fail "$file: wrong newest release"
  [ "$(newest 0.6 "$file" "$shell")" = v0.6.1 ] || fail "$file: wrong release of an old minor"
  [ "$(wc -l < "$tmp/asked")" -le 2 ] || fail "$file: too many calls: $(cat "$tmp/asked")"
  [ -z "$(newest 0.7 "$file" "$shell")" ] || fail "$file: a release in an empty channel"
  if REFUSED=yes newest latest "$file" "$shell" > /dev/null; then fail "$file: no answer is taken for no release"; fi
done
