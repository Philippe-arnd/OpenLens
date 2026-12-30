# Deploy on NixOS

The general guide is [README.md](README.md): requirements, release channels, backups and settings. The files are [`flake.nix`](../../flake.nix) and [`deploy/nix/`](../../deploy/nix/):

| File | What it is |
| --- | --- |
| `deploy/nix/package.nix` | OpenLens built from the source of the release you pin (`openlens` and `openlens-cli`) |
| `deploy/nix/module.nix` | the NixOS module `services.openlens`: the service of [systemd.md](systemd.md), its user and its sandbox |
| `flake.nix` | both, as `packages.<system>.default` and `nixosModules.default` |

The package needs Rust 1.89 or newer: NixOS 25.11 or later. It is built on your machine (or your binary cache): the first build takes a while, like any Rust program of this size.

## Install

With flakes, pin a [release tag](https://github.com/Philippe-arnd/OpenLens/releases/latest) in your system flake:

```nix
{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-25.11";
  inputs.openlens.url = "github:Philippe-arnd/OpenLens/vX.Y.Z";
  inputs.openlens.inputs.nixpkgs.follows = "nixpkgs";

  outputs = { nixpkgs, openlens, ... }: {
    nixosConfigurations.myhost = nixpkgs.lib.nixosSystem {
      system = "x86_64-linux";
      modules = [ ./configuration.nix openlens.nixosModules.default ];
    };
  };
}
```

Without flakes, import the module from the release's archive:

```nix
imports = [ "${builtins.fetchTarball "https://github.com/Philippe-arnd/OpenLens/archive/vX.Y.Z.tar.gz"}/deploy/nix/module.nix" ];
```

**The version comes from that archive.** `openlens --version`, `GET /version`, the *Update available* notice and the copy made before an upgrade all need it, and only the tag says it:

| Source | Version |
| --- | --- |
| `github:Philippe-arnd/OpenLens/vX.Y.Z`, or the archive of the tag | `X.Y.Z` |
| `github:Philippe-arnd/OpenLens/main` | the last release, one patch up, with the date and the commit: `0.19.2-261230-g0123456789ab` |
| `git+https:`, `path:`, a clone | the one in `Cargo.toml`, which is not the release: do not run it on data you keep |

Then, in `configuration.nix`:

```nix
services.openlens = {
  enable = true;
  publicUrl = "https://analytics.example.com";
  # Secrets (OPENLENS_SMTP_URL, OPENLENS_S3_SECRET_ACCESS_KEY, ...) stay out of the Nix store:
  # environmentFile = "/run/secrets/openlens.env";
};

# HTTPS in front, for example with Caddy:
services.caddy.enable = true;
services.caddy.virtualHosts."analytics.example.com".extraConfig = "reverse_proxy 127.0.0.1:8686";
```

```sh
sudo nixos-rebuild switch
sudo cat /var/lib/openlens/owner-link.txt   # first start: a single-use owner link, valid 1 hour
```

| Option | Default | What it sets |
| --- | --- | --- |
| `enable` | `false` | the `openlens` service, user and group |
| `package` | built from the module's source | the OpenLens package |
| `address` | `127.0.0.1:8686` | `OPENLENS_ADDR` |
| `publicUrl` | none | `OPENLENS_PUBLIC_URL` |
| `environmentFile` | none | a file of `OPENLENS_*` variables, read by systemd |

Other settings ([the list](README.md#optional-settings-d-016)) go in `systemd.services.openlens.environment`, or in the environment file when they are secret. The service is the unit of [systemd.md](systemd.md#what-the-unit-sets): data in `/var/lib/openlens`, its own user, the same sandbox, and `MemoryMax=1G`, which covers about 4 M events in 90 days.

**Trusted proxies.** OpenLens reads the client's address and the public URL from forwarded headers sent by loopback and, by default, by any address on the networks this host is attached to (D-125). On a bare-metal host that is often the whole LAN, so any machine on it could pose as a proxy. With the reverse proxy on the same host, as with the Caddy above, trust loopback only:

```nix
systemd.services.openlens.environment.OPENLENS_TRUSTED_PROXIES = "127.0.0.1";
```

Loopback (`127.0.0.0/8` and `::1`) is always trusted, so this adds nothing beyond it. A proxy on another machine goes in the list instead, as addresses or CIDR ranges separated by commas.

## Updates

The system's own upgrades update OpenLens: move the tag (`inputs.openlens.url = "github:Philippe-arnd/OpenLens/vX.Y.Z"`, or the archive URL), then `nixos-rebuild switch`. Pin a release tag, never `main`, which is the `edge` channel: the archive of a commit also changes when that commit becomes a release, and Nix then reports a hash mismatch until you run `nix flake update openlens`. Patches of a minor (`vX.Y.*`) bring fixes without behaviour changes; before the next minor, read its **Changed** section in the [CHANGELOG](../../CHANGELOG.md). The bottom of the dashboard's pages says *Update available* when a newer release is out.

On start, a new version backs up its data to `backups/upgrade/` and refuses data written by a newer release ([README.md](README.md#updates-without-anyone)). The packages of 0.12.0 to 0.19.0 all call themselves 0.12.0, so an update between two of them made no copy, and the footer always announced an update. The first update to a later release makes one.

### Roll back

`sudo nixos-rebuild switch --rollback` (or boot the previous generation) brings the previous OpenLens back. If the log then says *this data was written by OpenLens X (data format N)*, the newer release changed the data format: put back the copy it made before it started with the steps of [systemd.md](systemd.md#roll-back).

## Backups

From the dashboard (*Projects → Storage and backups*), or a timer or cron line as the `openlens` user:

```sh
sudo -u openlens env OPENLENS_DATA_DIR=/var/lib/openlens openlens backup --into /var/lib/openlens/backups/daily --keep 7
```

Then copy that directory off the machine. Details in [README.md](README.md#backups).
