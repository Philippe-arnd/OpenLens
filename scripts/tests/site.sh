#!/usr/bin/env bash
# scripts/site/build.py: what a release's notes can put on the public site.
source "$(dirname "$0")/lib.bash"

cd "$tmp"
mkdir -p site docs/img
printf '%s\n' '<h2>{{VERSION}}</h2>' '<p>{{SUMMARY}}</p>' '{{HIGHLIGHTS}}' > site/index.html
cat > notes.md << 'MD'
# OpenLens

Braces such as {{x}} and {{HIGHLIGHTS}} are text.

## Highlights

- **One**, with [a link](https://example.com/a?b=1&c=2)
  that wraps on two lines
  - a detail that is left out
    on two lines
- [Two](https://example.com/" onmouseover="alert(1) and [three](javascript:alert(1))
- <img src=x> "quoted"

## Other
- not a highlight
MD
python3 "$root/scripts/site/build.py" v0.3.0 2027-01-01 https://example.com/r notes.md > log || fail "the build stops on braces in the notes"
page=$(cat _site/index.html)
has() { case "$page" in *"$1"*) ;; *) fail "missing: $1, in: $page" ;; esac; }
lacks() { case "$page" in *"$1"*) fail "present: $1, in: $page" ;; esac; }
has 'Braces such as {{x}} and {{HIGHLIGHTS}} are text.'
has '<li><strong>One</strong>, with <a href="https://example.com/a?b=1&amp;c=2">a link</a> that wraps on two lines</li>'
lacks 'a detail'
lacks 'not a highlight'
lacks ' onmouseover="'
lacks 'javascript:'
lacks '<img'
[ "$(grep -o '<li>' <<< "$page" | wc -l)" = 3 ] || fail "not three highlights: $page"

# A placeholder of the page that nobody fills still stops the build.
echo '{{TYPO}}' >> site/index.html
if python3 "$root/scripts/site/build.py" v0.3.0 2027-01-01 https://example.com/r notes.md > log 2>&1; then fail "an unknown placeholder is published"; fi
