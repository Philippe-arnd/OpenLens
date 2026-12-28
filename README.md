<p align="center"><img alt="" src="docs/img/logo.svg" width="112"></p>

<h1 align="center">OpenLens</h1>

<p align="center"><b>See everything. Know what's next. Keep it yours.</b></p>

<p align="center"><i>The product manager's best assistant, for the 99% of web apps, on your own server.</i></p>

<p align="center"><a href="#-what-the-board-answers"><b>See everything</b></a> that happens in your app: visits, clicks, tasks, errors, slow pages, releases, and what users say.<br><a href="#-dmaic-closed-by-software"><b>Know what's next</b></a>: ranked findings, tickets drafted for your coding agents, and every release compared with the days before it.<br><a href="#-configured-by-an-agent-not-a-console"><b>Keep it yours</b></a>: one binary on your own server, set up by your agents in one conversation, with nothing to configure.</p>

<p align="center">
  <a href="https://philippe-arnd.github.io/OpenLens/demo/"><b>See the demo</b></a> (read-only, nothing to install) ·
  <a href="#-dmaic-closed-by-software"><b>The DMAIC loop</b></a> ·
  <a href="#-configured-by-an-agent-not-a-console"><b>Agent-native</b></a> ·
  <a href="#-what-the-board-answers">The board</a> ·
  <a href="#-wire-an-app">Wire an app</a> ·
  <a href="#-try-it-in-two-minutes">Try it</a> ·
  <a href="#-deploy">Deploy</a> ·
  <a href="#-how-it-works">How it works</a> ·
  <a href="#-performance">Performance</a> ·
  <a href="#-known-limits">Known limits</a> ·
  <a href="#-where-its-going">Where it's going</a> ·
  <a href="#-releases">Releases</a>
</p>

<p align="center"><img alt="The DMAIC loop: Define and Improve belong to your agents; Measure, Analyze and Control are OpenLens. Every release starts the next cycle." src="docs/img/dmaic.svg" width="900"></p>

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

OpenLens is self-hosted product analytics in **one Rust binary**: ingestion, storage, queries, dashboard and an MCP server for agents. It follows one method, **map → measure → focus → act → compare** ([the method](docs/method.md)), which is [DMAIC](#-dmaic-closed-by-software) applied to a web app, so there is nothing to configure.

## 🔁 DMAIC, closed by software

DMAIC (**D**efine, **M**easure, **A**nalyze, **I**mprove, **C**ontrol) is the Six Sigma loop for improving a process with data instead of opinions. Software teams are good at *Improve*, and with coding agents they are getting very fast at it. What they rarely have is the rest of the loop: **a reliable Measure, and a Control that says whether the change held**. A self-improving app needs both, because an agent that ships without them is guessing faster.

| Phase | The question | Who | In OpenLens |
| --- | --- | --- | --- |
| **Define** | What is value in this app? | your agents | The **feature map** (`openlens.features.yaml`): features, success moments, roles. Agents draft it from the code and keep it current. |
| **Measure** | What really happens? | **OpenLens** | One script, `identify(user, { role })`, and a backfill from the app's database: usage, sessions, errors, Web Vitals and server routes, each event tagged with its **release** and **environment**. Fixed [KPI definitions](docs/kpis.md). |
| **Analyze** | Why, and where to look first? | **OpenLens** | Every **comparison**, with both sizes and its uncertainty: what makes users stick, where they churn, which journeys lead to value. Your agent concludes, and the board shows its **findings**. |
| **Improve** | What do we change? | your agents | `propose_action` turns a finding into a drafted ticket; a human approves; the agent files the issue with its own tools, records its link (`record_ticket`) and ships it as a release, optionally behind a flag. |
| **Control** | Did it work, and does it hold? | **OpenLens** | **Every release compared** with the days before it, with its interval and samples, and the finding your agent records on it written back to GitHub as the `openlens/release` commit status, **each ticket measured** before and after its release, over the days your agent chooses, with **control charts** of its metric, **goals** with trend and projection, **alerts**, and a learning log of what past changes did. |

The loop never ends, by design: what Control measures on this release is what the next cycle defines. That is the whole product, and every screen belongs to one of the five phases.

## 🤖 Configured by an agent, not a console

Most services are installed by a human who reads a manual, then configured through a settings page. OpenLens inverts that: **the agent is the operator, and the product is built for it.**

<p align="center"><img alt="A coding agent connects to OpenLens over MCP with one line, then creates the project, adds the SDK, writes the feature map, backfills history, verifies, and hands the product manager a login link" src="docs/img/agent-setup.svg" width="780"></p>

- **One line to connect.** *Get started* shows `claude mcp add --transport http openlens https://<server>/mcp …`, a token that is never the admin one, and the prompt to paste. Nothing to install.
- **The server explains itself.** `/agents.md` is its own wiring guide, and the `onboarding` tool says what is done, what comes next and what to propose to you.
- **No settings to find.** No required variable: keys and the admin token generate themselves, and every optional feature stays off until your agent proposes it and you say yes. Anything that sends messages outside, goes public or needs a secret is flagged `needs_operator`: **the agent asks, you decide.**
- **Configuration is a verified result, not a checklist.** `openlens-cli verify` sends test events and checks the round trip, the roles and the feature entry points; `features lint` checks the map against the code. The agent knows it is wired when `verify` is green, and CI re-proves it on two reference apps every night.
- **Deploying is a one-liner too.** One container, one volume, no database to provision, so an agent can stand it up on [Docker, Kubernetes, Coolify and the rest](#-deploy) without a runbook.

The PM never sees any of this. They get a login link and open a board that already holds history.

<p align="center">
  <img alt="Apps send events through the browser or server SDKs to /capture; a write-ahead log becomes daily Parquet files next to a SQLite metadata store; DataFusion and the method turn them into the Focus board, the MCP server and CLI, and the weekly digest, all in one binary" src="docs/img/architecture.svg" width="860">
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://philippe-arnd.github.io/OpenLens/img/board-dark.png">
  <img alt="The OpenLens Focus board: KPIs, findings, feature pulse, roles × features, retention cohorts and release comparison" src="https://philippe-arnd.github.io/OpenLens/img/board-light.png">
</picture>

## 🎯 What the board answers

- **What was concluded.** The findings you or your agent recorded, by the priority they gave, each with its reason, its next step, its author and its date. For example:
  - *"Feature export: opportunity. Users who use it in their first week stay more: 61% of 84, against 38% of 212."*
  - *"Release v2: regressed. Sessions with errors went from 3% to 33%."*

  The board always says when the app was last analysed, or *Not analysed yet*. OpenLens measures; it concludes nothing itself.
- **Who does what.** Every KPI by role, account and plan, plus a *roles × features* grid. The team's own accounts are left out.
- **KPIs with fixed definitions** ([docs/kpis.md](docs/kpis.md)):
  - DAU/WAU/MAU of identified users, and stickiness;
  - weekly retention, resurrected users;
  - sessions, bounces, tasks completed per user-day;
  - error rate and Core Web Vitals.
- **Feature pulse:** adoption, frequency, active days, completion and task time (median and p90) for every feature.
- **Journeys and funnels:** the paths into each success event, and the step where people drop off.
- **Release vs release, environment vs environment.** Every event carries its release.
- **Act on it:**
  - feature flags, each one a cohort with a significance test;
  - one-question micro-surveys after a success;
  - a weekly digest.
- **See it:**
  - session replays, with inputs always masked;
  - errors grouped by cause, with source maps;
  - scroll depth, rage clicks and click heatmaps.

## 🧭 What the agent does, step by step

Every server serves its own wiring guide at `/agents.md` ([docs/agents/wire.md](docs/agents/wire.md)). Open the server, create your account, follow **Get started**: it makes your coding agent's token and gives you the prompt. Then the agent:

1. `openlens-cli init` creates the project.
2. The agent adds the SDK and `identify(user.id, { role })`, using the app's real role field.
3. It drafts `openlens.features.yaml`: features, entry points, success events and roles. `features lint` checks the map against the code.
4. `openlens-cli import` backfills history, so day one already shows months of signal.
5. `openlens-cli verify` goes green, and *Get started* shows the app wired.

From then on, agents keep the map current. Over **MCP** (`openlens-cli mcp`, or `/mcp` over HTTP) they can ask:
- `insights`, `kpi_report` (by role, account, plan, page or feature), `user_timeline`;
- `errors`, `vitals`, `releases`, `release_report`, `digest`, read-only `sql`, `flags`, `surveys`, `goals`, `next_actions`.

That is the default product profile. Operations agents (uptime, status page, announcements, maintenance, job check-ins) start it with `openlens-cli mcp --profile ops`, or `--profile all` for every tool.

## 🔌 Wire an app

```html
<!-- server-rendered apps: one tag -->
<script src="https://lens.example.com/c.js" data-key="pk_…" data-release="v1.4.2" defer></script>
```

```js
// SPAs and frameworks
import openlens from "@openlens-obs/web";
openlens.init({ host: "https://lens.example.com", key: "pk_…", release: BUILD_SHA });
openlens.identify(user.id, { role: user.role, account: user.orgId, plan: user.plan });
```

- **Captured on its own:**
  - page views (History API and `#/` routes);
  - clicks named by `data-feature`, including inside web components;
  - submits, errors, Web Vitals, failed requests and scroll depth.
- **Privacy:**
  - no cookies; its state is in `localStorage`, or nowhere with `data-cookieless` ([privacy](docs/privacy.md));
  - input values are never sent;
  - Do Not Track and consent are respected;
  - `data-openlens-mask` and `data-openlens-block` for what replays may show.
- **Reliable:** failed sends are retried with the same event ids and stored once. Tabs share one session. Robots are not counted.
- **Guides:**
  - [framework recipes](docs/agents/wire.md#framework-recipes) for Next.js, Nuxt, SvelteKit, Astro, Remix, Vite and Angular;
  - [strict CSP](docs/agents/wire.md#strict-content-security-policy);
  - an [ad-blocker proxy](docs/agents/wire.md#ad-blockers-proxy-through-the-apps-domain).
- **Server events:** [Node, Python, Go, Ruby and PHP](sdk/SERVER.md) thin clients, or a plain `POST /capture`.
- **Examples:** [`examples/`](examples/) has two reference apps (script tag and npm package), which CI clicks through every night until `verify` is green. Journal, a real app wired outside this repo, is the third.

## 🌐 Try it in two minutes

```sh
cargo xtask demo ./data          # 300 synthetic users with planted patterns
OPENLENS_DATA_DIR=./data OPENLENS_ADMIN_TOKEN=demo-admin-token-for-local-use-only cargo run -p openlens
# → http://localhost:8686, token "demo-admin-token-for-local-use-only"
```

Or with Docker, which doesn't need a Rust toolchain:

```sh
docker run -p 8686:8686 -v openlens-data:/data ghcr.io/philippe-arnd/openlens:latest
# first start: docker exec <container> openlens owner-link prints a one-hour owner link (or pass -e OPENLENS_ADMIN_TOKEN=…)
```

## 🚀 Deploy

| Where | How | Guide |
| --- | --- | --- |
| **Docker / Compose** | one container, one volume | [docs/deploy/docker.md](docs/deploy/docker.md) |
| **Binary + systemd** | one file, `x86_64` or `aarch64` Linux | [docs/deploy/systemd.md](docs/deploy/systemd.md) |
| **Kubernetes** | `helm install openlens oci://ghcr.io/philippe-arnd/charts/openlens`, or `kubectl apply -k` | [docs/deploy/kubernetes.md](docs/deploy/kubernetes.md) |
| **Coolify** | one-click template | [docs/deploy/coolify.md](docs/deploy/coolify.md) |
| **Swarm, Nomad, NixOS** | a stack file, a job, a module | [swarm](docs/deploy/swarm.md), [nomad](docs/deploy/nomad.md), [nixos](docs/deploy/nixos.md) |
| **Dokploy, CapRover, Dokku, Portainer, Unraid, TrueNAS** | the Docker image | [docs/deploy/panels.md](docs/deploy/panels.md) |

The [self-hosting guide](docs/deploy/README.md) covers requirements, release channels, updates, backups and settings for all of them.

- The admin token generates itself.
- Optional features stay off until their variables are set: SMTP digest, OpenID Connect single sign-on, S3 copy.
- `openlens backup` makes a consistent copy while the server runs.

## 🔍 How it works

- **Capture.** `POST /capture` takes gzip-compressed batches and treats every field as hostile: sizes and depth are bounded, and clock skew is corrected. Events reach a **write-ahead log** (fsynced), then **daily Parquet files** (zstd). Compaction merges each day and drops resent events.
- **Metadata** lives in **SQLite**: projects, keys, people and role history, flags, surveys, users. Everything is in one directory you own.
- **Queries** run on **DataFusion**, read-only and scoped to one project, with time, memory and row caps. `events` is a view that gives each user the events they sent before logging in.
- **The method** is code, not configuration. The feature map resolves canonical roles and features in SQL. The engine computes the KPIs, the comparisons, journeys, funnels, cohorts and significance tests, and each board is computed once per project and filters, then served from memory until new data lands (it shows the new data within about 20 s).
- **The dashboard** is server-rendered HTML (maud) with a strict CSP: no inline script, no framework, no build. A few small first-party scripts add comfort (show a password, copy a block) and every page works without them (D-136); the replay player runs under its own policy.
- **Agents** use `openlens-cli`, which prints JSON, and its MCP server. They drive the same commands as the dashboard.
- **The codebase** is a layered Rust workspace (`cargo xtask layers`), with no `unwrap` or `panic` in production code ([architecture](docs/architecture.md), [decisions](docs/decisions/README.md)).

## ⚡ Performance

Measured on 2026-11-22, on one core of a 4-vCPU VPS ([docs/benchmarks.md](docs/benchmarks.md)):

- **Ingestion:** about **80,000 events/s on one vCPU**, p99 under 9 ms (measured by hand; the nightly benchmark tracks it on GitHub's runners).
- **Storage:** about **11 bytes per event** on disk (2.3 M events took 25 MB).
- **Board:** computed in about **0.8 s on 368k events and 3.7 s on 2.2 M** (one vCPU, with identities), then served from memory until new data lands, so most page views wait for no computation. A board keeps no copy of the events: closed days come from daily rollups and each query reads its own window of days (D-051). The [nightly benchmark](.github/workflows/perf.yml) re-measures ingestion and the board every night.
- **SDK:** **5.5 kB** gzipped. The replay recorder loads separately, once the page is idle.
- **Footprint:** one process, 256 MiB requested on Kubernetes, and no Kafka, ClickHouse or Redis to run next to it.

## 🚧 Known limits

- **One node.** The WAL and SQLite have one writer, so Kubernetes runs one replica. S3 holds a copy of closed days, not shared storage; with the opt-in cold tier, it becomes the only copy of days older than 120 days (D-032).
- **Web first.** There is no native mobile SDK yet.
- **Sessions are cut at UTC midnight** by the SDK; KPI days follow the reader's browser zone (UTC in the API).
- **Small samples:** every comparison comes with its sizes and its interval. With few users the interval is wide: read it before you conclude.
- **npm:** `@openlens-obs/web` and `@openlens-obs/node` are published from v0.8.0 on. Use the script tag before that.

The full list, with what is planned, is in [docs/gaps.md](docs/gaps.md) and the [backlog](https://github.com/Philippe-arnd/OpenLens/milestones).

## 🔭 Where it's going

The North Star and the plan are in [ROADMAP.md](ROADMAP.md) and [docs/vision.md](docs/vision.md) (D-170). The first version of all five milestones ships in v0.19.0.

- **M12, the feature map becomes the product's model.** What each feature is for, its quality bar, its events, its rhythm and what users call it, all kept current by agents. A handbook writes itself from it.
- **M13, How's it going?** One optional question with three answers, tied to the session and the release. OpenLens learns from the answers how people feel, and why.
- **M14, agents on both sides.**
  - For the coding agents that build your app: a brief before the agent codes, the impact before it merges, standing orders, a decisions inbox and a product memory.
  - For the agents people send to use your app: they are told apart from people.
- **M15, fast and honest with a few thousand users.** Comparisons you may read at any time, a range on every rate, windows that follow your app's rhythm, and what OpenLens cannot see.
- **M16, everything that happens.** The outcomes of AI features, recurring revenue, teams that grow, searches with no result, and the shape of use.

## 📦 Releases

OpenLens follows [SemVer](https://semver.org) and keeps a [CHANGELOG](CHANGELOG.md). Every merge to `main` publishes a build release, **`vX.Y.Z-YYMMDD-sha`** (for example `v0.2.0-261122-a1b2c3d`), and versions are tagged `vX.Y.Z`. Each [GitHub release](https://github.com/Philippe-arnd/OpenLens/releases) ships:
- its notes;
- Linux binaries for x86_64 and aarch64 (`openlens`, `openlens-cli`);
- the SDK bundles;
- the Helm chart;
- SHA-256 checksums.

Next to it, the image `ghcr.io/philippe-arnd/openlens:vX.Y.Z` and the chart `oci://ghcr.io/philippe-arnd/charts/openlens` are published.

The process is in [docs/development.md](docs/development.md#releasing).

## 🛠️ Develop

```sh
cargo xtask ci     # fmt, clippy, tests, layers, licences: what the PR gate runs
```

More in [docs/development.md](docs/development.md). Contributors and agents: read [AGENTS.md](AGENTS.md) first.

| Path | What |
| --- | --- |
| `apps/openlens` | The server binary: API, ingestion, dashboard, `backup`, `healthcheck` |
| `apps/openlens-cli` | The agent toolkit and MCP server |
| `crates/*` | Layered engine crates |
| `sdk/js`, `sdk/node`, `sdk/python` | The browser SDK, replay and player; the server SDKs |
| `deploy/` | Helm chart, Kustomize base, Coolify template |
| `examples/` | Reference apps |
| `docs/` | Method, KPIs, decisions, architecture, agent guides, deploy, benchmarks, clean-room log |

## 🙏 Credits

- **OpenObserve's public design** inspired the architecture: one binary, columnar storage, DataFusion.
- **The ArtCraft team's shared contribution standards** ([storytold/craft-contrib](https://github.com/storytold/craft-contrib)) shaped the way of working.
- **rrweb** (MIT) records the sessions.
- **DataFusion, Arrow, axum, maud and SQLite** carry the rest.

This is a clean-room implementation: no code or text was copied from these projects or from any product-analytics suite ([clean-room log](docs/clean-room.md), [ATTRIBUTION.md](ATTRIBUTION.md)).

## 📄 License

[AGPL-3.0](LICENSE).
