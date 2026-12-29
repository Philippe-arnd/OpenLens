#!/usr/bin/env bash
# Evaluates the Nix package, on both platforms, and a NixOS host that follows
# docs/deploy/nixos.md, without building anything: about a minute, where a
# build takes the time of a release. It needs Nix, git and the network.
#
# The source is what GitHub gives for a tag and for a later commit of main
# (deploy/nix/archive-version.txt), so the version is checked too. nixpkgs is
# pinned by commit: the oldest NixOS that the guide allows, and the current
# one. Move the second when a new NixOS is out.
set -euo pipefail
cd "$(dirname "$0")/../.."
NIXPKGS=(
  b6018f87da91d19d0ab4cf979885689b469cdd41 # nixos-25.11, its last commit (2026-06-30)
  c0e0185d28c3e3e945c9a937dc59cc1f7ea5c684 # nixos-26.11 (2026-12-28)
)
needs=$(sed -n 's/^rust-version = "\(.*\)"$/\1/p' Cargo.toml)

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git clone -q --depth 1 "file://$PWD" "$tmp/repo"
g() { git -C "$tmp/repo" -c user.name=ci -c user.email=ci "$@"; }
mkdir "$tmp/release" "$tmp/after" "$tmp/host"
g tag -a v9.8.7 -m v9.8.7
g archive v9.8.7 | tar -x -C "$tmp/release"
g commit -q --allow-empty -m "a later commit"
g archive HEAD | tar -x -C "$tmp/after"

for rev in "${NIXPKGS[@]}"; do
  cat > "$tmp/host/flake.nix" << NIX
{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/$rev";
  inputs.openlens.url = "path:$tmp/release";
  inputs.openlens.inputs.nixpkgs.follows = "nixpkgs";
  inputs.after.url = "path:$tmp/after";
  inputs.after.inputs.nixpkgs.follows = "nixpkgs";

  outputs =
    { nixpkgs, openlens, after, ... }:
    let
      host = nixpkgs.lib.nixosSystem {
        system = "x86_64-linux";
        modules = [
          openlens.nixosModules.default
          {
            # A container: no disk and no boot loader to describe.
            boot.isContainer = true;
            system.stateVersion = "25.11";
            services.openlens = {
              enable = true;
              publicUrl = "https://analytics.example.com";
              environmentFile = "/run/secrets/openlens.env";
            };
          }
        ];
      };
    in
    {
      evaluated = {
        nixos = host.config.system.nixos.release;
        rustc = nixpkgs.legacyPackages.x86_64-linux.rustc.version;
        release = openlens.packages.x86_64-linux.default.version;
        after = after.packages.x86_64-linux.default.version;
        x86_64 = openlens.packages.x86_64-linux.default.drvPath;
        aarch64 = openlens.packages.aarch64-linux.default.drvPath;
        exec = host.config.systemd.services.openlens.serviceConfig.ExecStart;
        host = host.config.system.build.toplevel.drvPath;
      };
    };
}
NIX
  rm -f "$tmp/host/flake.lock"
  got=$(nix --extra-experimental-features 'nix-command flakes' eval --json --no-write-lock-file "path:$tmp/host#evaluated")
  jq . <<< "$got"
  is() { # field, extended regular expression
    jq -r ".$1" <<< "$got" | grep -qxE "$2" || { echo "::error::nixpkgs $rev: $1 is not $2"; exit 1; }
  }
  is release '9\.8\.7'
  is after '9\.8\.8-[0-9]{6}-g[0-9a-f]{12}'
  is exec '/nix/store/.*-openlens-9\.8\.7/bin/openlens'
  is x86_64 '/nix/store/.*\.drv'
  is aarch64 '/nix/store/.*\.drv'
  is host '/nix/store/.*\.drv'
  rustc=$(jq -r .rustc <<< "$got")
  [ "$(printf '%s\n' "$needs" "$rustc" | sort -V | head -n 1)" = "$needs" ] \
    || { echo "::error::nixpkgs $rev has Rust $rustc, and OpenLens needs $needs"; exit 1; }
done
