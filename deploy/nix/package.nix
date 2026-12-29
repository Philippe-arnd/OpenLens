# OpenLens built from this source tree. Guide: docs/deploy/nixos.md.
# Needs a nixpkgs with Rust 1.89 or newer (NixOS 25.11 and later).
{ lib, rustPlatform }:

let
  # A release is a tag (D-140): Cargo.toml does not say its version. GitHub
  # writes the tag and the date of the commit in this file when it makes the
  # archive that `github:` flake references and fetchTarball download. Tag
  # v0.19.1 is 0.19.1. A commit after it is 0.19.2-261230-g0123456789ab:
  # newer than that release, older than any later one. A source without a tag
  # to read (a clone, `path:`, `git+https:`) has the version of Cargo.toml.
  archive = lib.splitString "\n" (builtins.readFile ./archive-version.txt);
  tag = builtins.elemAt archive 0;
  date = lib.removePrefix "20" (lib.replaceStrings [ "-" ] [ "" ] (builtins.elemAt archive 1));
  release = builtins.match "v([0-9]+[.][0-9]+[.][0-9]+)" tag;
  after = builtins.match "v([0-9]+[.][0-9]+)[.]([0-9]+)-[0-9]+-(g[0-9a-f]+)" tag;
  version =
    if release != null then
      builtins.elemAt release 0
    else if after != null then
      "${builtins.elemAt after 0}.${toString (lib.toInt (builtins.elemAt after 1) + 1)}-${date}-${builtins.elemAt after 2}"
    else
      (lib.importTOML ../../Cargo.toml).workspace.package.version;
in
rustPlatform.buildRustPackage {
  pname = "openlens";
  inherit version;

  # The whole repository: the binary embeds the SDK bundles (sdk/js/dist)
  # and some docs. Local build output and notebooks are left out.
  src = lib.cleanSourceWith {
    src = lib.cleanSource ../..;
    filter =
      path: _type:
      !(builtins.elem (baseNameOf path) [
        "target"
        "data"
        "plan"
        "log"
        "node_modules"
        ".claude"
      ]);
  };

  # Every dependency comes from crates.io and is pinned by Cargo.lock: no
  # hash to update per release.
  cargoLock.lockFile = ../../Cargo.lock;
  # After nixpkgs compared Cargo.lock with the one above.
  preBuild = ''
    bash scripts/release/set-version.sh --cargo v${version}
  '';
  cargoBuildFlags = [
    "-p"
    "openlens"
    "-p"
    "openlens-cli"
  ];
  # The test suite runs in this repository's CI.
  doCheck = false;

  meta = {
    description = "Self-hosted product analytics, one binary and one data directory";
    homepage = "https://github.com/Philippe-arnd/OpenLens";
    license = lib.licenses.agpl3Only;
    mainProgram = "openlens";
    platforms = [
      "x86_64-linux"
      "aarch64-linux"
    ];
  };
}
