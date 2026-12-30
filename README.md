<p align="center"><img alt="" src="docs/img/logo.svg" width="112"></p>

<h1 align="center">OpenLens</h1>

<p align="center"><b>See everything. Know what's next. Keep it yours.</b></p>

<p align="center"><i>Product analytics on your own server, for the 99% of web apps. OpenLens measures, your agent analyses, you decide.</i></p>

<p align="center">
  <a href="https://philippe-arnd.github.io/OpenLens/demo/"><b>See the demo</b></a> (read-only, nothing to install) ·
  <a href="#-the-loop"><b>The loop</b></a> ·
  <a href="#-set-up-by-your-agent"><b>Setup</b></a> ·
  <a href="#-what-you-see">What you see</a> ·
  <a href="#-try-it">Try it</a> ·
  <a href="#-deploy">Deploy</a> ·
  <a href="#-how-it-works">How it works</a> ·
  <a href="#-known-limits">Known limits</a> ·
  <a href="#-releases">Releases</a>
</p>

<p align="center">
  <a href="https://github.com/Philippe-arnd/OpenLens/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Philippe-arnd/OpenLens/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="https://github.com/Philippe-arnd/OpenLens/actions/workflows/k8s.yml"><img alt="Kubernetes" src="https://github.com/Philippe-arnd/OpenLens/actions/workflows/k8s.yml/badge.svg?branch=main"></a>
  <a href="https://github.com/Philippe-arnd/OpenLens/releases"><img alt="Release" src="https://img.shields.io/github/v/release/Philippe-arnd/OpenLens?color=6d5efc"></a>
  <a href="LICENSE"><img alt="License: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-6d5efc"></a>
  <a href=".github/workflows/pages.yml"><img alt="SDK size, gzipped" src="https://img.shields.io/endpoint?url=https%3A%2F%2Fphilippe-arnd.github.io%2FOpenLens%2Fbadges%2Fsdk-size.json"></a>
  <a href="scripts/e2e/reference.sh"><img alt="Agent wiring of the reference apps, measured every night" src="https://img.shields.io/endpoint?url=https%3A%2F%2Fphilippe-arnd.github.io%2FOpenLens%2Fbadges%2Fwiring.json"></a>
  <a href="docs/stability.md"><img alt="Status: beta" src="https://img.shields.io/badge/status-beta-d99400"></a>
  <a href="docs/deploy/README.md#optional-settings-d-016"><img alt="No setting required" src="https://img.shields.io/badge/settings-none%20required-d99400"></a>
</p>

OpenLens captures what happens in your web app: visits, tasks, errors, slow pages, releases, and what users say. It is **one Rust binary** with its storage, dashboard and MCP server, and your coding agent sets it up.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://philippe-arnd.github.io/OpenLens/img/board-dark.png">
  <img alt="The Home page of OpenLens, on demo data" src="https://philippe-arnd.github.io/OpenLens/img/board-light.png">
</picture>

## 🔁 The loop

Coding agents make changes quickly. Knowing which change to make, and whether it worked, is the hard part. OpenLens follows DMAIC, the Six Sigma loop for improving with data:

<p align="center"><img alt="The DMAIC loop, and who acts at each step. Define: the agent writes the feature map, the person sets the goals. Measure: OpenLens. Analyse: the agent records a finding with its reason. Improve: the person approves, the agent builds. Control: OpenLens measures again, the agent concludes. Then the loop starts again at Define." src="docs/img/dmaic.svg" width="900"></p>

| Step | What happens | Who |
| --- | --- | --- |
| **Define** | The **feature map** (`openlens.features.yaml`) says what each feature is for and which event means success. You set goals and targets. | Agent drafts, you choose |
| **Measure** | Use, sessions, errors and speed, by role, release and environment. Each headline rate has its range and sample, and OpenLens says what it cannot see. | OpenLens |
| **Analyse** | The agent compares, then records a **finding** with its reason. *Not enough evidence* is a valid one. | Agent |
| **Improve** | The finding waits in **Next actions** with options and a prediction. You approve. The agent reads a brief before it codes, and the impact before it merges. | You decide, agent builds |
| **Control** | The change is measured again when asked, and a finding says what it did. Alert rules you agreed keep watch. What was tried is remembered. | OpenLens measures, agent concludes |

Nothing wakes the agent by itself: run it on a schedule and after each release ([how](docs/agents/analyze.md#rhythm)). [The method](docs/method.md) follows one example through the five steps.

## 🤖 Set up by your agent

<p align="center"><img alt="A coding agent connects to OpenLens over MCP with one line, then creates the project, adds the SDK, writes the feature map, imports the history, verifies the wiring, agrees the alert rules with you, and hands over a login link" src="docs/img/agent-setup.svg" width="780"></p>

Open your server, create your account, and follow **Get started**. It gives you one line to connect your agent (`claude mcp add --transport http openlens https://<server>/mcp …`), a token that is never the admin one, and the prompt to paste. The agent then:

1. creates the project, and adds the SDK and `identify(user.id, { role })`;
2. drafts the feature map from the code, and checks it with `features lint`;
3. imports your history from the app's database;
4. runs `openlens-cli verify` until the wiring is complete.

No setting is required. Anything that sends data outside, goes public or needs a secret waits for your answer. Each server has its own guide at `/agents.md` ([wire.md](docs/agents/wire.md)). MCP tools cover the product work by default. For uptime, status pages and job check-ins, use the `ops` or `all` profile (`openlens-cli mcp --profile ops`, or `/mcp?profile=ops`).

To wire an app by hand:

```html
<!-- server-rendered apps: one tag -->
<script src="https://lens.example.com/c.js" data-key="pk_…" data-release="v1.4.2" defer></script>
```

```js
// single-page apps
import openlens from "@openlens-obs/web";
openlens.init({ host: "https://lens.example.com", key: "pk_…", release: BUILD_SHA });
openlens.identify(user.id, { role: user.role, account: user.orgId, plan: user.plan });
```

- **Captured without code:** page views, clicks, submits, errors, Web Vitals, failed requests and scroll depth.
- **Privacy:** no cookies. State is in `localStorage`, or nowhere with `data-cookieless`. Input values are never sent, and Do Not Track and consent are respected. `data-openlens-mask` and `data-openlens-block` limit what replays show ([privacy](docs/privacy.md)).
- **Reliable:** failed sends are retried and stored once. Robots are not counted.
- **Recipes:** [frameworks](docs/agents/wire.md#framework-recipes), [strict CSP](docs/agents/wire.md#strict-content-security-policy), [ad-blocker proxy](docs/agents/wire.md#ad-blockers-proxy-through-the-apps-domain).
- **Server events:** [Node, Python, Go, Ruby and PHP](sdk/SERVER.md), or a plain `POST /capture`.
- **Examples:** [two reference apps](examples/), checked every night.

## 🎯 What you see

- **Home:** four measures (active people, churn, sessions with errors, performance) over the last 28 whole days, against the 28 before and your goals, and the features people use most. It says when the app was last analysed, or *Not analysed yet*.
- **Next actions:** the decisions that wait for you, one at a time, and the history of those you took.
- **People:** who is active, who came and who left, retention, churn, accounts and revenue, by role. The team's own accounts are left out.
- **Features:** how many people use each one, how many finish, where they struggle, and the paths to a first success.
- **Quality:** errors grouped by cause with source maps, Web Vitals, server routes, session replays with inputs masked, click and scroll maps.
- **Releases:** what is clearly better or worse in each one, against the release or the days before.
- **Ways to act:** feature flags, one-question surveys, alert rules, a weekly digest.

Every KPI has a [fixed definition](docs/kpis.md).

## 🌐 Try it

```sh
docker run -d --name openlens -p 8686:8686 -v openlens-data:/data ghcr.io/philippe-arnd/openlens:latest
docker exec openlens openlens owner-link   # a sign-in path, valid one hour: open it after the server's address
```

Or from source, with 300 synthetic users:

```sh
cargo xtask demo ./data
OPENLENS_DATA_DIR=./data OPENLENS_ADMIN_TOKEN=demo-admin-token-for-local-use-only cargo run -p openlens
# → http://localhost:8686, token "demo-admin-token-for-local-use-only"
```

## 🚀 Deploy

One process and one data directory: no database to provision.

| Where | How |
| --- | --- |
| [Docker or Compose](docs/deploy/docker.md) | one container, one volume |
| [Binary with systemd](docs/deploy/systemd.md) | one file, `x86_64` or `aarch64` Linux |
| [Kubernetes](docs/deploy/kubernetes.md) | `helm install openlens oci://ghcr.io/philippe-arnd/charts/openlens`, or `kubectl apply -k` |
| Other platforms | [Swarm](docs/deploy/swarm.md), [Nomad](docs/deploy/nomad.md), [NixOS](docs/deploy/nixos.md), [Coolify](docs/deploy/coolify.md), [Dokploy, CapRover, Dokku, Portainer, Unraid, TrueNAS](docs/deploy/panels.md) |

The [self-hosting guide](docs/deploy/README.md) covers requirements, updates, backups and the optional features: email, single sign-on, S3 copy.

## 🔍 How it works

<p align="center">
  <img alt="Apps send events through the browser or server SDKs to /capture; a write-ahead log becomes daily Parquet files next to a SQLite metadata store; DataFusion and the feature map turn them into the measures behind Home, the MCP server and CLI, and the weekly digest, all in one binary" src="docs/img/architecture.svg" width="860">
</p>

Events go to a write-ahead log, then to daily Parquet files. SQLite holds the metadata, and DataFusion runs the queries. The dashboard is HTML rendered on the server and works without JavaScript. The dashboard, the CLI and the MCP server run the same commands. More in [architecture](docs/architecture.md) and [decisions](docs/decisions/README.md).

Measured on 2026-11-22 on one core of a 4-vCPU VPS ([benchmarks](docs/benchmarks.md)):

- **Ingestion:** about 80,000 events/s, p99 under 9 ms.
- **Storage:** about 11 bytes per event.
- **Board:** computed in about 0.8 s on 368k events and 3.7 s on 2.2 M, then served from memory until new data lands.

The browser SDK is about 11 kB gzipped. The replay recorder loads apart, once the page is idle.

## 🚧 Known limits

- **One node.** One process with a local disk, so one replica on Kubernetes. S3 holds a copy of closed days. With the opt-in cold tier, it holds the only copy of days older than 120 days.
- **Web first.** There is no native mobile SDK.
- **Days.** The SDK cuts sessions at midnight UTC. KPI days follow the reader's browser zone, or UTC in the API.
- **Small samples.** With few users, ranges are wide: read them before you conclude.
- **Beta.** A 0.x release may change behaviour, and its notes say so ([stability](docs/stability.md)).

The full list is in [docs/gaps.md](docs/gaps.md). The plan is in [ROADMAP.md](ROADMAP.md) and [docs/vision.md](docs/vision.md).

## 📦 Releases

OpenLens follows [SemVer](https://semver.org) and keeps a [CHANGELOG](CHANGELOG.md). Versions are tagged `vX.Y.Z`. Each merge to `main` also publishes a build release, `vX.Y.Z-YYMMDD-sha`. A [GitHub release](https://github.com/Philippe-arnd/OpenLens/releases) has its notes, Linux binaries for x86_64 and aarch64, the SDK bundles, the Helm chart and SHA-256 checksums. The image is `ghcr.io/philippe-arnd/openlens`, and the npm packages are `@openlens-obs/web` and `@openlens-obs/node`. [How a release is made](docs/development.md#releasing).

## 🛠️ Develop

Read [AGENTS.md](AGENTS.md) first, then [docs/development.md](docs/development.md). `cargo xtask ci` runs what the PR gate runs.

| Path | What |
| --- | --- |
| `apps/openlens` | The server: API, ingestion, dashboard, `backup`, `healthcheck` |
| `apps/openlens-cli` | The agent toolkit and MCP server |
| `crates/*` | Layered engine crates |
| `sdk/` | The browser SDK with its replay and player, and the server SDKs |
| `deploy/` | Deployment files: Helm chart, Kustomize base, templates |
| `examples/` | Reference apps |
| `docs/` | Method, KPIs, decisions, architecture, guides, benchmarks, clean-room log |

## 🙏 Credits

- **OpenObserve's public design** inspired the architecture: one binary, columnar storage, DataFusion.
- **The ArtCraft team's shared contribution standards** ([storytold/craft-contrib](https://github.com/storytold/craft-contrib)) shaped the way of working.
- **rrweb** (MIT) records the sessions.
- **DataFusion, Arrow, axum, maud and SQLite** carry the rest.

This is a clean-room implementation: no code or text was copied from these projects or from any product-analytics suite ([clean-room log](docs/clean-room.md), [ATTRIBUTION.md](ATTRIBUTION.md)).

## 📄 License

[AGPL-3.0](LICENSE).
