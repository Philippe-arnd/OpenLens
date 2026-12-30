# Self-hosting OpenLens

OpenLens is **one binary and one data directory**. It needs **no environment variable**: the admin token and the capture keys generate themselves on first start.

```sh
docker run -d --name openlens --restart unless-stopped -p 127.0.0.1:8686:8686 -v openlens-data:/data ghcr.io/philippe-arnd/openlens:latest
docker exec openlens openlens owner-link   # first start: a sign-in path, valid one hour: open it after the server's address
```

| Where | Install | Guide |
| --- | --- | --- |
| **Docker or Compose** | one container, one volume | [docker.md](docker.md) |
| **Binary with systemd** (server, VM, LXC, Raspberry Pi) | a `.tar.gz` for `x86_64` or `aarch64`, with a hardened unit; `install.sh` does it in one command | [systemd.md](systemd.md) |
| **Kubernetes** | Helm chart or Kustomize base | [kubernetes.md](kubernetes.md) |
| **Docker Swarm** | a stack file, one replica | [swarm.md](swarm.md) |
| **Nomad** | a job with one allocation and a host volume | [nomad.md](nomad.md) |
| **NixOS** | a flake and the module `services.openlens` | [nixos.md](nixos.md) |
| **Coolify** | a Compose template | [coolify.md](coolify.md) |
| **Dokploy, CapRover, Dokku, Portainer, Unraid, TrueNAS** | the Docker image; a template for CapRover and Unraid | [panels.md](panels.md) |

The Nomad job, the NixOS module and the panel recipes follow each tool's public documentation. CI does not test them on the tools themselves yet ([#486](https://github.com/Philippe-arnd/OpenLens/issues/486)). YunoHost is not covered: it needs a package of its own ([#487](https://github.com/Philippe-arnd/OpenLens/issues/487)).

## Requirements
- **CPU:** one vCPU is enough for most apps (about 80k events/s per vCPU).
- **Memory:** **1 GiB for up to about 4 M events in 90 days.** Measured under a 1 GiB cap: a peak of 350–390 MB at 1 M events, 490–510 MB at 2 M and 650–790 MB at 4 M ([benchmarks](../benchmarks.md#footprint-targets-d-097)). A board takes 1.3–4.3 s to compute at 1 M and 3–7 s at 4 M. It is computed ahead, so it opens at once. A small app (up to about 1 M events) is expected to run in 512 MiB, not yet measured.
  Query memory is 45 % of the limit, from 128 MiB to 768 MiB (D-097, D-133). Above 4 M events, send fewer low-value events rather than add memory. [Sizing](kubernetes.md#sizing) has the details, which apply everywhere.
- **Disk:** about 11 bytes per event, kept 400 days, plus replays, kept 30 days (at least 300 recordings a project a day). Leave room for one more copy of the data, made before each upgrade. A larger disk keeps more recordings a day, never longer ([what grows with the disk](kubernetes.md#what-grows-with-the-disk), D-088).
- **A public HTTPS URL** for the browser SDK, through your reverse proxy ([recipes](docker.md#https-and-reverse-proxy)). Set `OPENLENS_PUBLIC_URL` to it, so that login links and emails point to the right place.

## Image and release channels

The image `ghcr.io/philippe-arnd/openlens` is public, for `linux/amd64` and `linux/arm64` (before 0.6, `linux/amd64` only). Each [GitHub release](https://github.com/Philippe-arnd/OpenLens/releases) has the binaries for `x86_64` and `aarch64` Linux.

| Tag | What it follows |
| --- | --- |
| `:latest` | the highest stable version (recommended for hands-off updates) |
| `:X.Y` | patches of one minor version: fixes, no behaviour change. Only the latest minor gets security fixes ([SECURITY.md](../../SECURITY.md#supported-versions)), and there is a new one about every week |
| `:0` | the highest release of one major version. Before 1.0, the same as `:latest`; from 1.0 on, `:1` follows 1.x without breaking changes |
| `:vX.Y.Z` | one release, never moves |
| `:edge` | `main`, for testing only |

A channel never goes back: when a fix is released for an older minor, `:0.6` takes it, and `:latest` and `:0` stay where they are.

### Verify what you run

CI signs images and release assets with Sigstore, without a key: the signature names the GitHub workflow that built them. Each release also carries an SPDX SBOM (`openlens-vX.Y.Z.spdx.json`), and the image carries its own.

```sh
# The image (any tag: the signature covers the digest behind it, and each platform's image).
cosign verify ghcr.io/philippe-arnd/openlens:latest \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  --certificate-identity-regexp '^https://github.com/Philippe-arnd/OpenLens/\.github/workflows/release\.yml@refs/(heads/main|tags/v.*)$'
# A downloaded binary, SDK bundle, chart or SBOM: its build provenance.
gh attestation verify openlens-vX.Y.Z-x86_64-linux.tar.gz -R Philippe-arnd/OpenLens
```

This provenance is SLSA Build level 2: the workflow that builds also makes it.

**SLSA Build level 3.** Each release also carries `openlens-vX.Y.Z.intoto.jsonl`, and each image a second provenance. The [SLSA GitHub generator](https://github.com/slsa-framework/slsa-github-generator) makes them apart from the release workflow, from the hashes only, so the build cannot forge them. [`slsa-verifier`](https://github.com/slsa-framework/slsa-verifier) checks them and prints the builder that signed (`generator_generic_slsa3.yml` or `generator_container_slsa3.yml`, at a release tag of the generator):

```sh
# A downloaded asset (binary, SDK bundle, chart, SBOM or SHA256SUMS), with the release's provenance file.
slsa-verifier verify-artifact openlens-vX.Y.Z-x86_64-linux.tar.gz \
  --provenance-path openlens-vX.Y.Z.intoto.jsonl \
  --source-uri github.com/Philippe-arnd/OpenLens
# The image, by digest (slsa-verifier refuses a tag).
DIGEST=$(docker buildx imagetools inspect ghcr.io/philippe-arnd/openlens:latest --format '{{json .Manifest}}' | jq -r .digest)
slsa-verifier verify-image "ghcr.io/philippe-arnd/openlens@$DIGEST" \
  --source-uri github.com/Philippe-arnd/OpenLens
```

To check the ref too, add `--source-branch main` for a build release or a release cut by the release train, or `--source-tag vX.Y.Z` for a tag pushed by hand.

**The image of a release** is, from 0.22 on, the image of its build release: the same commit, tested, then tagged `vX.Y.Z` without a new build. Its provenance names the tag it was built for, `vX.Y.Z-YYMMDD-sha` (listed with the [tags](https://github.com/Philippe-arnd/OpenLens/tags)), so that is the one to give to `--source-tag`. The signature is made for both tags. An image that was built for the release itself (a hotfix, the monthly rebuild, a release before 0.22) names `vX.Y.Z`.

Releases before 0.6 are not signed, and 0.6.0 is the first with level 3.

## Updates without anyone
- **Safety net, built in:** when the version changes, OpenLens copies its data to `backups/upgrade/` at start, in a folder named after the time and the version the data comes from. It refuses data written in a newer format. To undo an update, go back to the previous tag and restore the copy of that version: going back deletes no copy, the next upgrade keeps only its own.
- **One server per data directory:** a second one on the same data does not start (D-284), so an update must stop the old server before it starts the new one, as every guide here does. `openlens backup` works beside the running server.
- On data kept from 0.19, 0.18 counts the feedback an agent recorded (`$feedback_recorded`) as a visitor's event.
- **Hands-off updates.** Each way follows `:latest` or a minor channel, never `:edge`:

  | Where | How | When the new version is not healthy |
  | --- | --- | --- |
  | [Docker Compose](docker.md#updates) | `openlens-compose-update` from cron | back to the previous image |
  | [systemd](systemd.md#hands-off-updates) | `openlens-update` and its daily timer, which check the checksum and the provenance first | back to the previous release, and to the upgrade backup if needed |
  | [Kubernetes](kubernetes.md#hands-off-updates) | the chart's opt-in `autoUpdate` CronJob, or Argo CD Image Updater or Flux on the tag in Git | no automatic rollback |
  | [Swarm](swarm.md#updates) | `openlens-swarm-update` from cron, on the digest behind the channel | rolled back by Swarm |
  | [Nomad](nomad.md#updates) | `openlens-nomad-update` from cron, on the digest behind the channel | reverted by Nomad |
  | [NixOS](nixos.md#updates) | the system's upgrades, with the release tag pinned in the flake | `nixos-rebuild switch --rollback` |
  | [Coolify](coolify.md#updates), [other panels](panels.md) | a redeploy pulls the channel tag again | by hand |

  When the new release changed the data format, the previous version refuses the data. Only `openlens-update` then restores the upgrade backup by itself; the guides say how to do it by hand elsewhere.
- **The bottom of every page** says *Update available: vX.Y.Z*, from a daily check of GitHub's public releases API. It sends nothing about the install. `OPENLENS_UPDATE_CHECK=off` disables it.

## Backups

`openlens backup --into <dir> --keep 7` writes a consistent copy while the server runs, names it after the UTC time and keeps the newest seven. Run it from cron, a systemd timer, a CronJob or your panel's scheduled tasks, then copy the directory off the machine.

**Or from the dashboard:** *Administration → Storage* schedules daily or weekly backups at an hour (UTC), keeps the newest N in a folder (default `<data>/backups`) and optionally on S3 as `.tar.gz`. It has a history, *Back up now* and a download of the latest copy. Failures are emailed to the admins of every project when SMTP is set. A scheduled backup that failed, or whose hour the server was down, is tried again every hour until it is done, with one email; when only the S3 upload failed, the same copy is sent again. A copy made by hand does not move the schedule. Copies still being made have a hidden name (`.<time>.partial`): never restore one. A copy that does not fit in the free space of its volume is refused before it starts, and so is the one made before an upgrade.

A backup holds `meta.db` (projects, team, settings, sealed secrets), events, WAL, replays, rollups, source maps, project icons and the cold-tier markers, plus `cold-manifest.json`: the days whose only copy is on S3 (D-031), so a restored server knows them.

**To restore:** stop OpenLens, replace the data directory with the backup, copy the two key files below into it, start again. If the admin token came from `OPENLENS_ADMIN_TOKEN`, keep the same value.

**Two key files are not in a backup, on purpose,** so that a stolen backup cannot open sessions or unseal secrets. Keep a copy of them in your secret store:

- `.secret.key` seals the S3 secret and the authenticator-app second factors. Without it, enter the S3 secret again on *Storage and backups*, and members set up their authenticator app again (an admin resets their password). With `OPENLENS_SECRET_KEY`, keep the same value instead: the file is not used.
- `.session.key` signs session cookies. Without it, everyone signs in again.

## Watching it run

- **`GET /readyz`:** `ready`, or 503 with the reason (metadata store, data volume not writable or almost full). The Helm chart and the Kustomize base use it as the readiness probe. Liveness and startup stay on `/healthz` (a bare `ok`), so a full volume takes the pod out of the Service without restarting it.
- **`GET /metrics`:** Prometheus text, with the admin token or a `read` API token (`openlens-cli tokens create --scope read`):
  - requests and events captured, rejected and rate-limited; writes refused for disk; flushes, their duration and the age of the last one; buffered events; WAL size and fsyncs (`wal_syncs_total`: under load, well below the capture requests); board computations and cache; SQL queries stopped at their time limit; free disk;
  - `openlens_process_start_time_seconds`, `openlens_process_resident_bytes` and `openlens_process_resident_peak_bytes`, from `/proc/self/status` (absent without `/proc`);
  - `openlens_data_bytes{kind}`, with `kind` one of `events`, `replays`, `wal`, `meta`, `backups` and `other`. They add up to the capacity's `used_bytes`, measured each hour, and are absent for the first seconds after a start.

  **The resident memory is the process's, not the container's.** `docker stats` and the cgroup counters also count the page cache of the data files, which the kernel gives back under memory pressure.
- **`GET /api/capacity`** (admin, or the `capacity` MCP tool) has `memory` and `history`: per UTC day over 90 days, the lowest, mean and highest resident memory, the bytes on disk and the starts. It is kept in `meta.db`, so it is in backups. `room` says how long before the disk budget is used up (D-421): the room left, divided by the median of the daily changes over the last 28 measured days. One large backup does not change it by itself. Without two measured days, or when the data does not grow, there is no number and `reason` says why.
- **Time limits:** 10 seconds to send the request headers (fixed, #346), 10 seconds for an ingestion request, 2 minutes for the others (408).
- **A slow disk is in the log**, as a warning. `event log: the disk was slow to sync` (500 ms or more): every event received at that moment waited for it. `capture: event log write slow` has the time waited for the log (`lock_ms`) and to write to it (`write_ms`), `capture: metadata write slow` that of `meta.db`.
- **Every response has `x-request-id`** (the proxy's, when it sent one), also in the log line of the request.

## When a list or a setting cannot be read

Some lists and settings of a project are each stored as one document. When OpenLens cannot read one any more, it never writes over it, since that would lose what it holds. So the page that needs it fails, and says so, until somebody repairs it (D-327).

| Document | What it holds |
|---|---|
| `goals`, `objectives` | The goals and the objectives |
| `actions` | What was proposed, approved and dismissed on Next actions |
| `tickets` | The recorded tickets |
| `approvals` | The approval requests that wait |
| `alerts` | The alert settings, not the alert rules |
| `uptime_targets` | The availability targets |

**If you went back to an older version,** upgrade again first: the newer one may read it.

Otherwise, an admin starts the document again from an empty one, with an admin token for every project. Both calls are refused to any other token.

1. **List** what cannot be read: each document has the reason, its `content` as stored, and a `mark`. Keep a copy of the content.

   ```sh
   curl -H "Authorization: Bearer $TOKEN" \
     https://openlens.example.com/api/projects/<project>/unreadable
   ```

2. **Start it again,** with its mark. This is refused, and nothing changes, when the document can be read or changed since you listed it.

   ```sh
   curl -X POST -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
     -d '{"mark": "<mark>"}' \
     https://openlens.example.com/api/projects/<project>/unreadable/goals/reset
   ```

The old content is set aside for 90 days, in `set_aside` of the first call. It goes sooner when a person of the project is erased, because nothing can tell whom it names. The audit log says who started which document again, never what it held.

**An alert rule that cannot be read** is not one of these documents, and the others go on. *Alert rules* names it, and so do `alert_rules` and the server's log, once an hour. Nothing checks it, so it warns of nothing. Remove it, then add it again: an admin on the page, or a `write` token.

## Optional settings (D-016)

None of these is needed, and each feature stays off until its variables are set. Defaults are in the [configuration reference](../configuration.md).

| Feature | Variables |
| --- | --- |
| **Address and data.** Default `0.0.0.0:8686`, and `./data` (`/data` in the image). | `OPENLENS_ADDR`, `OPENLENS_DATA_DIR` |
| **Your own admin token,** instead of a generated one with a one-hour owner link in `<data>/owner-link.txt` (D-144). **At least 32 characters** (`openssl rand -hex 24`), else the server does not start (D-141). Wrong tokens (on the API, `/metrics`, `/mcp` and the pages) and wrong passwords share one budget per client address: 30 per 15 minutes, then the address is refused until the window ends. | `OPENLENS_ADMIN_TOKEN` |
| **No email and password sign-in,** for SSO only. By default, the first sign-in with the token opens *Welcome*, which creates your admin account (with the setting off, it asks for the email only). **The admin token always works** on the login page (*Use the admin token*): it is the way back in. An admin can reset a member's password from *Administration → Team* (a one-time link). Members can add an authenticator app on *My profile → Sign-in*. | `OPENLENS_PASSWORD_LOGIN=off` |
| **A project `default` with this capture key,** created at start when there is no project yet (CI, demos, templates). | `OPENLENS_PROJECT_KEY` |
| **GitHub.** OpenLens opens no issue (D-166): your agent files it and records its link. With the app's repository and a token (stored encrypted from *Project settings → Install*, or this variable; both set by an instance admin, since every project shares the token), OpenLens reads whether a recorded issue is closed and comments the finding on it, reads each release's pull requests (release notes), and writes the finding on a production release back: a commit status `openlens/release`, a note in the GitHub release, one comment per pull request. Fine-grained permissions on that repository: *Metadata* read; *Contents*, *Commit statuses*, *Issues* and *Pull requests* read and write (classic: `repo`, or `public_repo` for a public repository). A missing permission is reported on the Releases page and in `release_report`, and only that part is not written. Links back need `OPENLENS_PUBLIC_URL`. | `OPENLENS_GITHUB_TOKEN` |
| **Single sign-on** (OpenID Connect). The redirect URI is `<public url>/oidc/callback`. Only invited emails (Team) can sign in. The first sign-in links the account at the provider to the member, and no other one can sign in as them. When that account changes, an admin unlinks it on the member's page, or with `openlens-cli users unlink <id>`. | `OPENLENS_OIDC_ISSUER`, `OPENLENS_OIDC_CLIENT_ID`, `OPENLENS_OIDC_CLIENT_SECRET` |
| **[Ask](../ai.md),** the AI chat. The model sees aggregates and definitions, never event properties or user ids unless an admin allows it per project. | `OPENLENS_LLM_PROVIDER` (`anthropic` or `openai-compatible`), `OPENLENS_LLM_BASE_URL`, `OPENLENS_LLM_API_KEY`, `OPENLENS_LLM_MODEL`, optional `OPENLENS_LLM_FAST_MODEL`, `OPENLENS_LLM_DAILY_TOKENS`; or Administration → AI |
| **Countries** on the Audience page. The Docker image ships the DB-IP Lite country file. With the binary, download `dbip-country-lite-YYYY-MM.mmdb.gz` from db-ip.com each month into the data directory as `dbip-country-lite.mmdb.gz`, or point to it. The client address is only looked up, never stored. | `OPENLENS_GEOIP_DB` (optional path) |
| **Alert emails.** Set the probe, the certificate and email per project in *Settings → Alerts*; anything else is an alert rule. Webhooks and ntfy topics are alert channels, for the instance or per project (#800). Email goes to this list, else `OPENLENS_DIGEST_TO`, else the admins (needs `OPENLENS_SMTP_URL`). | `OPENLENS_ALERT_TO` (optional, comma-separated) |
| **S3 copy** (AWS, R2, MinIO, Garage), hourly: closed days of events, their daily rollups (kept after the events, D-026) and a daily `meta.db` snapshot. **Optional cold tier** (`OPENLENS_S3_COLD=on`, or *Move old days to S3* in Administration → Storage): event days older than 120 days leave the disk once S3 holds them, verified (D-031), and S3 is then their only copy. OpenLens moves no day when a bucket lifecycle rule expires objects or moves the events to Glacier or Deep Archive in under 400 days, or when the rules cannot be read (D-032, D-348; the key needs `s3:GetLifecycleConfiguration`). The key must be able to read, write, list and delete objects: files replaced on the disk and the days of a deleted project are deleted from the copy too (D-270). After a change of destination, the files of a project deleted just before stay in the first bucket, and the log names it: delete them there (D-347). *Storage and backups* also lists the files that no project reads, such as those of a project deleted before 0.19.1, for you to delete (D-307), and brings the days that are on S3 only back to the disk once the cold tier is off (D-308). | `OPENLENS_S3_BUCKET`, `OPENLENS_S3_ACCESS_KEY_ID`, `OPENLENS_S3_SECRET_ACCESS_KEY`, optional `OPENLENS_S3_REGION`, `OPENLENS_S3_ENDPOINT` (non-AWS), `OPENLENS_S3_PREFIX`; or *Storage and backups* (the variables win). The secret is sealed with `OPENLENS_SECRET_KEY` (64 hex characters) when set, else with the key file `.secret.key` |
| **Weekly digest by email** (Mondays, 07:00 UTC). It goes to the addresses of `OPENLENS_DIGEST_TO`, for every project, and to each person who turned *Email me every Monday* on, on a project's *Digest* page: one email each, about the projects they chose and may still open (D-436). It has a plain text and an HTML part with the same week, no image and no address but your server's: set `OPENLENS_PUBLIC_URL`, or its links go to `http://localhost:8686`. With an empty `OPENLENS_DIGEST_TO`, set `OPENLENS_DIGEST_FROM`. A recipient who owns features in the feature map gets those first (#1113). An email that fails is tried again, a few times until about noon; a project whose week could not be computed is named. | `OPENLENS_SMTP_URL` (for example `smtps://user:pass@smtp.example.com:465`), `OPENLENS_DIGEST_FROM`, and optional `OPENLENS_DIGEST_TO` (comma-separated; its first address is the sender when the other is not set) |
| **Sign-in by email** ("Email me a login link" for invited users). Links work once, within 15 minutes, and are rate-limited. | the SMTP settings above and `OPENLENS_PUBLIC_URL` |
| **No daily check for a newer release.** | `OPENLENS_UPDATE_CHECK=off` |
| **A cap on the data volume.** Default: 80 % of the volume minus other files (D-088). A share (`40%`, 1 to 95 %) or bytes (`500GB`, `2TiB`), never past what leaves 5 % free. Recordings kept a day follow it, never below 300. Retention stays fixed: 400 days of events, 30 days of recordings. | `OPENLENS_DISK_BUDGET` |

The digest is always in the dashboard (*Digest*) and in the MCP `digest` tool.

## After the deploy: hand it to your agent

Open the server and sign in with the owner link or the admin token. OpenLens creates your admin account, then opens **Get started**, four steps that tick themselves:

1. *Your admin account*.
2. *Connect your coding agent*: **Create the agent token** makes a `write` token for every project, never the admin token. It shows the one-line MCP setup (`claude mcp add --transport http openlens https://<your-domain>/mcp …`) and the prompt to paste. Your reverse proxy must pass `/mcp` with its `Authorization` header and bodies up to 4 MB.
3. *First app connected*: the first event arrived.
4. *App wired*: users identified with their role, or signed in and measured anonymously, a feature map pushed, a release recorded.

## Who can do what

An admin invites people in *Administration → Team*, with one of three roles. A person sees every project, or only those in their list; an App maintainer always has a list.

| In a project they see | Viewer | App maintainer | Admin |
|---|---|---|---|
| Read the pages, and the settings except *Data* | yes | yes | yes |
| Change the app address on *Setup progress*, the environments and host rules, the feature map, the flags, the surveys, and connect the releases | no | yes | yes |
| Change the other settings: name, key, alerts, share links, status page | no | no | yes |
| Change the goals, the alert rules, the uptime goals and the announcements | no | no | yes |
| Export, erase and delete the data | no | no | yes |
| Hold an API token that writes | no | yes, on their projects | yes |

*Administration* is for admins who see every project: the team, the tokens, AI, the alert channels of the server, its status page, the storage and the audit log. The buttons follow this table: a page shows a form only to those who may send it.

## Already on OpenTelemetry

An app that exports OpenTelemetry metrics can send its server route stats to `POST /v1/metrics` (OTLP/HTTP, protobuf or JSON), with the project key in `x-openlens-key` or `Authorization: Bearer`. Point a Collector's `otlp_http` exporter at `https://<your-domain>` (it appends `/v1/metrics`), or set on an SDK `OTEL_EXPORTER_OTLP_METRICS_ENDPOINT=https://<your-domain>/v1/metrics` and `OTEL_EXPORTER_OTLP_METRICS_HEADERS=x-openlens-key=<key>`. Your reverse proxy must pass `/v1/metrics` and bodies up to 4 MB (Nginx's default `client_max_body_size` is 1 MB). gRPC (port 4317) is not served. Recipes and limits: [Server SDKs](../../sdk/SERVER.md#already-on-opentelemetry).

## A status page on its own host name

A project's public status page (Settings → Sharing) is at `/status/<slug>`, and the instance's (Administration → Status page) at `/status`. To show one at the root of a host such as `status.example.com`, point that host at OpenLens and rewrite `/` in the reverse proxy. Only `/status` and `/assets/` need to be reachable there. With Caddy:

```
status.example.com {
    rewrite / /status/my-app
    reverse_proxy openlens:8686
}
```

With Nginx: `location = / { proxy_pass http://openlens:8686/status/my-app; }` and `location / { proxy_pass http://openlens:8686; }`. For the instance page, write `/status` in place of `/status/my-app`.

## Job check-ins behind a proxy

Cron and background jobs check in at `POST /check-in/<project-key>/<slug>`, or `POST /check-in/<slug>` with the key in `X-OpenLens-Key` (the server SDKs do this, see `sdk/SERVER.md`). OpenLens never logs the key, but a proxy's access log records the full path: keep `/check-in/` out of it, or send the header form. The route takes no body and answers within 10 seconds.

## Environments

Every event carries an environment, and the pages show production by default.

- **Detected** by the browser SDK from the page's host. `localhost`, `*.local` and `*.test` are `development`. A host with `staging`, `stage` or `stg` is `staging`. `preview`, `review`, `pr-<n>`, `*.vercel.app` and `*.netlify.app` are `preview`.
- **Unknown is not production:** a host that no pattern and no rule matches is `unknown`, and left out of production numbers (D-034). `openlens-cli verify` lists these hosts.
- **Rules per host:** `openlens-cli env rule kanban-test.example.com staging`, or `*.preview.example.com preview`. `ignore` drops a host's events, for example your developers' machines. `openlens-cli env list` shows the hosts per environment. The project's app address gets its `production` rule by itself.
- **Past events:** a new or changed rule also moves that host's events of the last 30 days (`--no-relabel` only saves the rule). To move them again later, `openlens-cli env relabel <host> --dry-run` counts the events that would move (`--days`, at most 90), and the same command without `--dry-run` moves them (audited as `environments.relabel`). Bots stay bots, and a host the rules `ignore` keeps its events. An environment the app set itself on that host moves too, so read the preview. A day older than 30 days whose events move loses its click map and its button labels (D-261).
- **Allowed hosts:** `openlens-cli env allow app.example.com '*.preview.example.com'` shows what the list would have dropped over the last 24 hours, and `--confirm` saves it. Events from other hosts are then dropped and counted per host. The list is *pending* and drops nothing until a host on it has sent events in the last 7 days, so a typo cannot lock the app out. Events without a page address (server SDKs) always pass. `openlens-cli env allow --confirm` with no host turns it off (D-043).
- **Set in the app:** `init({ environment })`, the server SDKs' option or `OPENLENS_ENVIRONMENT` win over the rules.
- **Aliases:** `openlens-cli env alias live-eu production` stores what the app sends as `live-eu` under `production`, on top of the usual folding (`prod`, `stage`, `dev`, …). `env alias sandbox ignore` drops it. Rules and aliases apply to the next events.
- **Hide:** `openlens-cli env hide qa` takes `qa` out of the selector. Its events stay readable by name (`?env=qa`, SQL, the API), and `env show qa` brings it back. Production cannot be hidden.
- **Checks:** production is checked at the project's app address and gets every alert. `openlens-cli env monitor staging https://staging.example.com` checks staging every minute too (same health path, certificate daily). Its incidents are only recorded on Uptime, unless you add `--level notify`. Only a 2xx or 3xx answer is up. Behind many reverse proxies a stopped app answers 404, which is down. Leave the health path at `/` and OpenLens finds a health route such as `/api/health` by itself (D-139).

All of this is also in *Settings → Environments*, `PATCH /api/projects/{id}` and the MCP `manage_environments` tool (its `relabel` is a dry run unless `dry_run` is false). The browser SDK sends `unknown` for a host no pattern matches, and older SDKs send `production`: the server reads both the same way.

After an upgrade, every host that sent production events in the last 30 days gets a `production` rule, so nothing moves.
