#!/bin/sh
# install.sh [CHANNEL]: install OpenLens as a hardened systemd service, or
# update an existing install. Guide: docs/deploy/systemd.md.
#
#   curl -fsSL https://raw.githubusercontent.com/Philippe-arnd/OpenLens/main/deploy/systemd/install.sh \
#     | sudo OPENLENS_PUBLIC_URL=https://analytics.example.com sh
#
# With `sh -s -- CHANNEL` instead of `sh`: `latest`, or a minor X.Y (patches
# of that minor only). Without it, the minor of the newest stable release.
#
# 1. Checks the machine: root, systemd, Linux x86_64 or aarch64 with glibc,
#    and the tools openlens-update needs (curl, jq, gh 2.49+ for the build
#    provenance).
# 2. Finds the newest stable release of the channel, and takes the systemd
#    files (openlens.service, openlens-update and its timer) from that
#    release's tag, so they match the binary.
# 3. Creates the `openlens` user and /etc/openlens/openlens.env (root only),
#    with OPENLENS_PUBLIC_URL when it is set. An existing file is kept.
# 4. Runs `openlens-update CHANNEL`, which downloads the release, checks
#    SHA256SUMS and the build provenance (Sigstore, signed by the release
#    workflow), installs it in /opt/openlens and, on an existing install,
#    restarts it and rolls back if it is not healthy.
# 5. Enables openlens.service and the daily openlens-update@CHANNEL.timer,
#    and prints where to find the first start's owner link.
#
# Running it again updates the files and the release; the data, the env file
# and the user stay, and so does an openlens.service that you changed. With
# another channel, it replaces the timer of the one before.
set -eu

REPO=Philippe-arnd/OpenLens
RAW=https://raw.githubusercontent.com/$REPO
ROOT=/opt/openlens
UNITS=/etc/systemd/system
ENV_FILE=/etc/openlens/openlens.env

log() { printf 'install.sh: %s\n' "$*" >&2; }
die() { log "$*"; exit 1; }

# GET $1 of the repository on GitHub's API. Returns 2 when it has no such
# thing (404), 1 when it does not answer or refuses.
github() {
  answer=$(curl -fsS --retry 3 -w '\n%{http_code}' -H 'Accept: application/vnd.github+json' \
    "https://api.github.com/repos/$REPO/$1") || true
  case "$(printf '%s\n' "$answer" | tail -n 1)" in
    200) printf '%s\n' "$answer" | sed '$d' ;;
    404) return 2 ;;
    *) return 1 ;;
  esac
}

# Newest stable release (vX.Y.Z, no suffix) of channel $1; nothing when it
# has none. The same as in openlens-update, which says why it asks this way.
resolve_tag() {
  case "$1" in latest) prefix=v ;; *) prefix="v$1." ;; esac
  json=$(github "git/matching-refs/tags/$prefix") || return 1
  tags=$(printf '%s\n' "$json" | jq -r '.[].ref') || return 1
  tags=$(printf '%s\n' "$tags" | sed -n 's#^refs/tags/\(v[0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\)$#\1#p' | sort -rV | sed -n 1,5p)
  for candidate in $tags; do
    found=0
    json=$(github "releases/tags/$candidate") || found=$?
    [ "$found" != 1 ] || return 1
    [ "$found" = 0 ] || continue
    if printf '%s\n' "$json" | jq -e '.draft == false and .prerelease == false' > /dev/null; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
}

# True when version $1 (vX.Y.Z) is older than $2.
older() {
  [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | head -n 1)" = "$1" ]
}

check_machine() {
  [ "$(id -u)" -eq 0 ] || die "run it as root (sudo sh install.sh)"
  [ "$(uname -s)" = Linux ] || die "Linux only: see docs/deploy/README.md for the Docker image"
  case "$(uname -m)" in
    x86_64 | amd64 | aarch64 | arm64) ;;
    *) die "no release for $(uname -m): the binaries are x86_64 and aarch64" ;;
  esac
  [ -d /run/systemd/system ] || die "systemd is not running here: use the Docker image (docs/deploy/docker.md)"
  if ldd --version 2>&1 | grep -qi musl; then
    die "the binaries need glibc (Debian 12, Ubuntu 22.04 or later): use the Docker image on musl systems"
  fi
  missing=""
  for tool in bash curl jq gh sha256sum tar flock sort useradd systemctl; do
    command -v "$tool" > /dev/null 2>&1 || missing="$missing $tool"
  done
  if [ -n "$missing" ]; then
    log "missing:$missing"
    log "on Debian or Ubuntu: apt install curl jq; gh 2.49+ from https://github.com/cli/cli/blob/trunk/docs/install_linux.md"
    exit 1
  fi
  gh attestation verify --help > /dev/null 2>&1 \
    || die "this gh has no 'attestation verify': install gh 2.49 or newer (see above)"
}

# Download the systemd files of release $1 and install them.
install_files() {
  work=$(mktemp -d)
  for f in openlens-update openlens.service openlens-update@.service openlens-update@.timer; do
    curl -fsSL --retry 3 -o "$work/$f" "$RAW/$1/deploy/systemd/$f" \
      || { rm -rf "$work"; die "cannot download $f of $1"; }
  done
  install -m 755 "$work/openlens-update" /usr/local/sbin/openlens-update
  for f in openlens-update@.service openlens-update@.timer; do
    install -m 644 "$work/$f" "$UNITS/$f"
  done
  install_unit "$work/openlens.service"
  rm -rf "$work"
  systemctl daemon-reload
}

# Install the service $1 of the release, unless the one in place was changed
# by the admin: an address or a data directory set there would be lost, and
# the server would start on an empty one. The release's file is also kept in
# $ROOT: the next run compares with it.
install_unit() {
  install -d -m 755 "$ROOT"
  if [ -e "$UNITS/openlens.service" ] && ! cmp -s "$UNITS/openlens.service" "$1" && ! shipped "$UNITS/openlens.service"; then
    kept_unit=yes
  else
    kept_unit=no
    install -m 644 "$1" "$UNITS/openlens.service"
  fi
  install -m 644 "$1" "$ROOT/openlens.service"
}

# True when $1 is the service of a release as it came: the one installed last,
# or one of the two of 0.6 to 0.19.0, which left no copy in $ROOT.
shipped() {
  cmp -s "$1" "$ROOT/openlens.service" && return 0
  case "$(sha256sum < "$1")" in
    47c8784cbf86ef9896b4f05254712559aab9d61ec7349e7bdb0c9f6784b53db0* | \
      dee26926347ed6f90f96702eadbec00836add88e7db9f84a38dd19ced5293918*) return 0 ;;
  esac
  return 1
}

# One channel at a time: the timer of another one would go on updating.
stop_other_timers() {
  for link in "$UNITS"/timers.target.wants/openlens-update@*.timer; do
    timer=${link##*/}
    if [ ! -L "$link" ] || [ "$timer" = "openlens-update@$1.timer" ]; then continue; fi
    if systemctl disable --now "$timer"; then
      log "stopped $timer: the channel is now $1"
    else
      log "cannot stop $timer, which goes on updating: systemctl disable --now $timer"
    fi
  done
}

# One value of the unit's Environment=, drop-ins included.
unit_env() {
  systemctl show -p Environment --value openlens.service | tr ' ' '\n' | sed -n "s/^$1=//p" | tail -n 1
}

create_user_and_env() {
  if ! getent passwd openlens > /dev/null; then
    nologin=$(command -v nologin || echo /usr/sbin/nologin)
    useradd --system --home-dir /var/lib/openlens --shell "$nologin" openlens
    log "created the user openlens"
  fi
  install -d -m 700 /etc/openlens
  if [ ! -e "$ENV_FILE" ]; then
    (
      umask 077
      echo '# Optional settings and secrets: docs/deploy/README.md#optional-settings-d-016'
      if [ -n "${OPENLENS_PUBLIC_URL:-}" ]; then
        echo "OPENLENS_PUBLIC_URL=$OPENLENS_PUBLIC_URL"
      fi
    ) > "$ENV_FILE"
    log "wrote $ENV_FILE"
  elif [ -n "${OPENLENS_PUBLIC_URL:-}" ] && ! grep -q '^OPENLENS_PUBLIC_URL=' "$ENV_FILE"; then
    echo "OPENLENS_PUBLIC_URL=$OPENLENS_PUBLIC_URL" >> "$ENV_FILE"
    log "added OPENLENS_PUBLIC_URL to $ENV_FILE"
  fi
  chmod 600 "$ENV_FILE"
}

# Start (or restart, coming from an older install) and wait for /healthz.
# A new version first copies the data to backups/upgrade/, hence 15 minutes.
first_start() {
  systemctl enable openlens.service
  systemctl restart openlens.service
  port=$(unit_env OPENLENS_ADDR)
  port=${port##*:}
  port=${port:-8686}
  data=$(unit_env OPENLENS_DATA_DIR)
  i=0
  until OPENLENS_ADDR=127.0.0.1:$port "$ROOT/current/openlens" healthcheck 2> /dev/null; do
    systemctl is-failed --quiet openlens.service && die "openlens failed to start: journalctl -u openlens"
    i=$((i + 1))
    [ "$i" -lt 450 ] || die "openlens did not answer on 127.0.0.1:$port within 15 minutes: journalctl -u openlens"
    sleep 2
  done
  log "OpenLens is running on 127.0.0.1:$port; put your HTTPS reverse proxy in front (docs/deploy/docker.md#https-and-reverse-proxy)"
  log "owner link of a new install (single use, valid 1 hour): sudo cat ${data:-/var/lib/openlens}/owner-link.txt"
}

main() {
  check_machine
  channel=${1:-}
  if [ -z "$channel" ]; then
    newest=$(resolve_tag latest) || die "cannot read the releases from GitHub"
    [ -n "$newest" ] || die "no stable release yet"
    channel=$(printf '%s\n' "${newest#v}" | cut -d. -f1-2)
  fi
  printf '%s\n' "$channel" | grep -Eqx 'latest|[0-9]+\.[0-9]+' \
    || die "usage: install.sh [latest|X.Y]"

  tag=$(resolve_tag "$channel") || die "cannot read the releases from GitHub"
  [ -n "$tag" ] || die "no stable release in channel $channel"
  if older "$tag" v0.6.0; then
    die "$tag is not signed (signed releases start with 0.6.0): install it by hand, docs/deploy/systemd.md#update-by-hand-without-the-script"
  fi
  log "channel $channel: $tag"

  fresh=yes
  [ -L "$ROOT/current" ] && fresh=no
  install_files "$tag"
  create_user_and_env
  # Verifies, installs, and on an existing install restarts and rolls back.
  /usr/local/sbin/openlens-update "$channel"

  systemctl enable --now "openlens-update@$channel.timer"
  stop_other_timers "$channel"
  log "daily updates on channel $channel: systemctl list-timers 'openlens-update*'"
  if [ "$fresh" = yes ]; then
    first_start
  else
    systemctl enable openlens.service
    log "updated; the data, the settings and the user are as before"
  fi
  if [ "$kept_unit" = yes ]; then
    log "$UNITS/openlens.service was changed here, so it was kept; the one of $tag is $ROOT/openlens.service."
    log "To take it: put your changes in a drop-in (systemctl edit openlens), delete $UNITS/openlens.service and run this again"
  fi
}

main "$@"
