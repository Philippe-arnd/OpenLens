#!/usr/bin/env bash
# The recipes people take from `main`, and the commands of the guides, follow
# no minor of their own: nothing on `main` moves at a release (D-140), and
# only the latest minor gets security fixes. The Coolify template and the
# Swarm stack are attached to each release on its minor instead
# (scripts/release/deploy-files.sh), and the plain manifests on its tag.
source "$(dirname "$0")/lib.bash"
cd "$root"

image=ghcr.io/philippe-arnd/openlens
grep -qx "  default = \"$image:latest\"" deploy/nomad/openlens.nomad.hcl || fail "the Nomad job is not on latest"
python3 - "$image" << 'PY' || fail "the CapRover or the Unraid template is not on latest"
import re, sys, xml.etree.ElementTree as xml
template = open("deploy/caprover/openlens.yml").read()
channel = template.split("- id: $$cap_openlens_channel", 1)[1]
assert re.search(r"^ +defaultValue: (\S+)$", channel, re.M)[1] == "latest"
assert re.search(r"^ +validRegex: /(.+)/$", channel, re.M)[1] == r"^(latest|[0-9]+\.[0-9]+)$"
assert xml.parse("deploy/unraid/openlens.xml").findtext("Repository") == sys.argv[1] + ":latest"
PY
if grep -rnE "philippe-arnd/openlens(:v?[0-9]|/v[0-9]|/archive/v[0-9])" -i docs/deploy; then
  fail "a guide names a version that no release moves: use latest, or X.Y.Z"
fi
