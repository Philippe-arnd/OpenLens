# Roadmap

OpenLens is a method plus the tool that carries it out ([docs/method.md](docs/method.md)): **define → measure → analyse → improve → control**, with every setup step done by agents. The milestones follow that loop. Each one has an exit check, and GitHub milestones mirror this file (this file wins if they disagree). From M12 on, each milestone serves one or more of the North Star's three promises (D-170).

## North Star

> **See everything. Know what's next. Keep it yours.**
>
> *The product manager's best assistant, for the 99% of web apps, on your own server.*
>
> OpenLens sees everything that happens in your app: every visit, click, task, error, slow page and release, and how people feel about it. It tells you what to do next, briefs your coding agents, and tells you as soon as a change helped or hurt. It is built for the apps most people actually run: a few thousand users or fewer, a small team, coding agents, and no analyst. One binary on your own server, set up by your agents, with nothing to configure.

Everything we build serves at least one of three promises ([D-170](docs/decisions/D-170.md), [docs/vision.md](docs/vision.md)):

| Promise | We know we are moving when… |
| --- | --- |
| **See everything.** Nothing that happens in the app stays invisible, and what OpenLens cannot see, it says. | **Coverage** rises: the share of real activity captured, times the share the feature map names. |
| **Know what's next.** The product manager's best assistant explains, ranks, briefs the agents, reacts within the day and remembers what worked. | **Time to answer** falls (from a signal to a decision), and more shipped changes get a clear conclusion, helped or hurt. |
| **Keep it yours.** One binary on your own server: private by default, nothing to configure, honest with a few hundred users. | **Footprint and honesty** hold: under 1 GiB, no required setting, fixed retentions, no conclusion reversed later. |

Two rules come with the promises:

- **No arbitrary calendar windows.** Windows follow each app's rhythm and traffic, and a comparison may be read at any time.
- **Product knowledge lives in the feature map,** written by agents, never in settings.

The first North Star, *a PM's first login shows a populated Focus board that nobody configured by hand*, has held since M3. It stays as the promise of day zero.

## Status

Last updated: 2026-12-29, for v0.20.0. The latest stable release is at the top of the [releases page](https://github.com/Philippe-arnd/OpenLens/releases). Each release's notes are in [docs/releases/](docs/releases/), and everything else is in [CHANGELOG.md](CHANGELOG.md).

| Milestone | Status | Exit check |
| --- | --- | --- |
| M0 Foundations | ✅ | ✅ |
| M1 Measure | ✅ | ✅ smoke test in CI; events show within ~10 s (the flush interval) |
| M2 Map | ✅ | 🟡 2 of 3 apps (`examples/`, green `verify` nightly); Journal is wired outside this repo (OpenLens deployed 2026-11-22); its green `verify` and lint-clean map still need to be confirmed and recorded on #18 |
| M3 Focus | ✅ | ✅ planted patterns found (testkit); 🟡 "Journal's board makes sense to Phil" waits for the deployment |
| M4 Act | ✅ | ✅ a flagged cohort shows on the board |
| M5 See it | ✅ | ✅ churn card → replay of a session that churned there |
| M6 Production + dogfooding | 🚧 | ⏳ Journal and Kanban on OpenLens since 2026-11-22. The 30 days ended on 2026-12-22, and the dogfooding report (#472) confirms the exit. |
| M7 The former Later list (D-016) | ✅ | every item shipped, optional ones off until configured |
| M8 Kubernetes (v0.2) | ✅ | ✅ `helm install` with no value and `kubectl apply -k`, installed, upgraded and smoke-tested on kind in CI (#148); shipped in v0.2.0 |
| M9 Maintenance on autopilot | 🚧 | ✅ dependencies, security checks, the release train and upgrades of running installs run without a person; ⏳ repository settings only the owner can change (#243) |
| M10 Polish (v0.3) | ✅ | ✅ every item shipped in v0.3.0–v0.6.0. The release cycle on autopilot (#237) followed in later releases and is closed. |
| M11 Explore, category parity (v0.4) | ✅ | ✅ every item shipped in v0.3.0–v0.6.0 ([docs/target-app-parity.md](docs/target-app-parity.md)) |
| M12 The feature map, the product's model | ✅ | ✅ lint and verify check the new keys, the handbook lists every feature, and next actions and tickets name their outcome; ⏳ on real apps, agents write the keys with no hand edit |
| M13 How's it going? Users' voice in one tap | ✅ | ✅ answers stay within the cap, a release whose answers drop says so, and the planted friction is found (tests); ⏳ a real app with the check on |
| M14 Agents on both sides | ✅ | ✅ a standing order turns a flag off with an audit entry, and a planted agent visit is counted apart (tests); ⏳ the reference agent reads `change_brief` and a pull request gets its impact on a real app |
| M15 Fast and honest with a few thousand users | ✅ | ✅ a comparison holds however often it is read, at the false alarm rate announced (simulations), and every headline rate has its range and its coverage. The rhythm is a measure and changes no window by itself (#1098) |
| M16 Everything that happens | ✅ | ✅ each view shows only when the app sends its data (tests); ⏳ a real app that sends them |
| M17 OpenLens measures, the agent judges | ✅ | ✅ no automatic verdict on a release, a ticket, a feature, an account or a goal ([D-200](docs/decisions/D-200.md)); alerts are facts, or rules the owner chose; no fixed limit turns a number into a word. What stays fixed is a definition, a public standard, a technical limit or a minimum that protects people, listed in [D-253](docs/decisions/D-253.md) |

---

## M0: Foundations ✅
A layered workspace, `cargo xtask ci`, AGENTS.md, Docker and compose with the healthcheck, and CI on every PR (fast gate). Browser, image and smoke tests run on `main` and nightly.

## M1: Measure, the one-dependency pipeline ✅
- **`POST /capture`:** batched and gzip-compressed, with a key per project, and safe against hostile input. Events go to the WAL, then to **daily** Parquet partitions (`project=/date=`), with compaction.
- **Metadata:** projects, persons, role history (D-009).
- **`environment` and `release`** on every event (D-012).
- **`@openlens-obs/web` SDK** (4.6 kB gz), served at `/c.js`. It covers autocapture (page views, SPA routes, clicks, submits, rage clicks, scroll depth), `identify(id, { role, account, plan })`, sessions, errors, Web Vitals, failed requests, environment and release detection, consent and DNT.
- **Query engine:** DataFusion over the partitions, with read-only SQL per project.
- **Dashboard:** login with the admin token or a one-time link.
- **Deployment:** the GHCR image and a one-click template, with no required environment variables.
- 📦 `@openlens-obs/web` on npm: it publishes on `v*` tags with `@openlens-obs/node`, from v0.8.0 on (`.github/workflows/npm.yml`). Until then, use the script tag or a `file:` dependency.

**Exit:** `docker compose up`, then a page with one script tag. Its events, sessions, errors and vitals show on the dashboard within ~10 s, and `scripts/smoke.sh` passes in CI.

## M2: Map, the agent toolkit ✅
- **`openlens.features.yaml`:** features (entry points, success event, optional steps), roles with match rules, the churn window, and a JSON Schema.
- **`openlens-cli`:** `init`, `features lint|push`, `import` (backfill), `verify`, `sourcemaps`, `flags`, `export`, `sql`, `login-link`, `guide`.
- **MCP server** (`openlens-cli mcp`) with every command, plus `insights`, `kpi_report`, `user_timeline`, `errors` and `board`.
- **Agent guides:** [wire.md](docs/agents/wire.md) (served at `/agents.md`) and [analyze.md](docs/agents/analyze.md).
- **Reference apps** in [`examples/`](examples/): `notes-ssr` (script tag) and `tasks-spa` (npm).

**Exit:** an agent following `docs/agents/wire.md` connects 3 apps (an npm SPA, a server-rendered app with the script tag, and Journal) to a green `verify` and a lint-clean map, with no hand edits. The first two are checked nightly; Journal is a real app wired outside this repo, so its result is recorded by hand on #18 rather than replayed in CI.

## M3: Focus, the board ✅
- **KPIs** per [docs/kpis.md](docs/kpis.md), split by role, environment and release. `kpi_report` also splits them by account, plan, page or feature, and states its role rule ("role at event time").
- **Insight cards:** stick drivers, value moment, churn points, friction, role blind spots, release regressions, slow pages, funnel drops, flag wins and regressions. Each card shows its evidence, its cohort size and a next step.
- **Board sections:** feature pulse (adoption, frequency, active days, completion, task time p50/p90), *Who uses what* (roles × features), role gaps, journeys into each success event, and release comparison on every KPI.
- **Agents:** `insights`, `kpi_report`, `user_timeline`, read-only SQL, JSONL export.

**Exit:** on a synthetic dataset with planted patterns (testkit), the planted driver ranks first, the planted churn point is found, and a planted regression in release N+1 is flagged ✅. Journal's board makes sense to Phil ⏳.

## M4: Act, flags and deeper analysis ✅
- **Feature flags:** rollout by percentage, role or account, using deterministic hashing. The SDK has `isEnabled`, each event carries `$flags`, and every flag becomes a cohort (*with vs without*).
- **Funnels** from the declared steps, **weekly retention cohorts**, and paths (journeys). Ad hoc funnels are left to agents (`sql`), because there is no builder by design (D-014).

**Exit:** a flagged change for one role shows up as its own cohort on the board ✅.

## M5: See it, replay, errors, heatmaps ✅
- **Session replay:** rrweb recorder loaded lazily, inputs masked, zstd chunks, a player page, and links from events, errors and churn cards.
- **Errors:** grouped by fingerprint, split by role, release and place, with **source maps** per release.
- **Pages:** scroll depth, most-clicked elements, rage clicks.

**Exit:** from a churn-point card, one click opens a replay of a session that churned there ✅.

## M6: Production-grade and dogfooding 🚧
- ✅ Fixed retention (events 400 days, replays 30 days), `openlens backup` while running, benchmarks ([docs/benchmarks.md](docs/benchmarks.md)): about 80k events/s on one vCPU.
- ✅ A nightly check of every dashboard page in a real browser, under the real CSP, with screenshots.
- ✅ OpenLens deployed (2026-11-22). Journal and Kanban send their events to it, with OpenObserve RUM kept in parallel for the comparison (#42).
- ✅ An audit of the numbers against [docs/kpis.md](docs/kpis.md): anonymous visits linked to the user, identified users only, bounces, tasks, and first seen (#133–#136).
- ⏳ 30 days of dogfooding, from 2026-11-22 to 2026-12-22. They are over, and the report (#472) gives the volumes, the incidents and the gaps.

**Exit:** two of Phil's prod apps run on OpenLens for 30 days without data loss.

## M7: The former Later list (D-016) ✅
- ✅ Experiment significance on flag cohorts (#122)
- ✅ Server SDKs: Node and Python, no dependencies ([sdk/SERVER.md](sdk/SERVER.md))
- ✅ Visual heatmaps: click density per page (SVG) and over a recorded visit of the real page
- ✅ Weekly digest: dashboard page, MCP `digest`, Monday email when SMTP is set
- ✅ Users and roles: admin / viewer, optional per-project access, invites by login link (`/users`, CLI, MCP)
- ✅ Single sign-on with OpenID Connect (optional: issuer, client id and secret; invited emails only)
- ✅ In-app micro-surveys: one question after a success event, sampled, once per user; results by role (`/p/{id}/surveys`, CLI, MCP `set_survey`)
- ✅ LLM rewording of cards (removed in v0.19.0 with the cards, D-212)
- ✅ S3 copy (optional): closed days and a daily metadata snapshot, signed with our own SigV4 (checked against the AWS example)

## M8: Kubernetes, packaged for agents (v0.2) ✅
Same philosophy as the Docker image: one command, no required value, and a guide an agent can follow from an empty cluster to a wired app.
- ✅ Helm chart (`deploy/helm/openlens`): exactly one replica (single writer), PVC, a generated admin token kept across upgrades, an optional Ingress with TLS, probes, a hardened pod, optional features from Secrets (#145).
- ✅ Plain manifests and a Kustomize base rendered from the chart, plus an Ingress component and an example overlay (#146).
- ✅ [docs/deploy/kubernetes.md](docs/deploy/kubernetes.md): install, token, reach, wire, options, upgrade, backup, sizing (#147).
- ✅ CI on kind: lint, install, `helm test`, events in, upgrade with the events and the token kept, Kustomize base too (#148). The chart is published to `oci://ghcr.io/philippe-arnd/charts` on release tags.
- ✅ Scheduled backups in the cluster: `openlens backup --into --keep` and a CronJob next to the server (#149).

**Exit:** on a fresh kind cluster, an agent following the guide gets a running instance, a wired example app and a green `verify`, with no hand edits.

## M9: Maintenance on autopilot 🚧
Dependencies, CI, releases and upgrades of running installs happen without a person: bots propose, CI proves, automerge ships.
- ✅ Renovate: grouped updates, merged once CI is green, an issue when it is not (#195).
- ✅ Security: RustSec checks, and an issue on a new advisory that closes itself once the check is green again (#196).
- ✅ A release train: CI cuts a stable release every Tuesday when the nightlies are green (#197), with screenshots regenerated, a notes draft and post-release checks (#246, #258).
- ✅ Running installs update safely: `:latest`, minor channels and `:edge`; a backup on version change and a data-format guard in the binary (#199); Docker, systemd, panels and an opt-in Kubernetes auto-update (#198, #238).
- ✅ A scheduled agent picks up red builds and failed bumps (#200); toolchains, runners and base images stay current (#201).
- ⏳ Repository settings only the owner can change (#243).

## M10: Polish (v0.3) ✅
Feedback from dogfooding v0.2.
- ✅ A replay player that fits the screen, and comments pinned to a timestamp (#212, #213).
- ✅ Times in the viewer's time zone (#215), project icons from the app's favicon (#214).
- ✅ Settings for users, projects, storage and backups, flags and surveys, and the feature map, all from the UI (#216, #218–#221).
- ✅ Readable board and events, a person profile and a data explorer (#217, #222).
- ✅ Scale by looking at the present (#223): a bench at 60 M events, daily rollups, the board read since the current release, past periods in the background, query guard rails and an S3 cold tier, automatic replay sampling (#321–#327).
- ✅ Self-hosting guides: Docker and Compose, binary and systemd, panels, Nomad, Swarm, NixOS, with hands-off updates (#238).
- ✅ The release cycle on autopilot (#237):
  - releases detected with no setup (#495);
  - a Releases page and deploy hooks (#500, #504);
  - a verdict per release (#522);
  - `openlens-cli release` (#521);
  - delivery metrics (#523);
  - release notes read from GitHub, and the verdict written back (#574, #575).

## M11: Explore, category parity (v0.4) ✅
A clean-room pass over the public feature lists of product and web analytics suites (2026-11-22). Every feature works with no configuration, from the feature map. The row-by-row status is in [docs/target-app-parity.md](docs/target-app-parity.md).
- ✅ Feature flow, audience, acquisition, live view, forms and revenue (#224–#226, #228, #231, #232).
- ✅ Alerts and a timeline of changes (#227, #267), uptime from real traffic with alerts (#256, #266).
- ✅ Share links and embeds (#229); erasure, access export, cookieless mode and an audit log (#230, #273); import from other tools' export formats (#233).
- ✅ Goals with guardrails (#235, #272), a full churn section (#247, #269), flag variants and property targeting (#252, #279).
- ✅ Feature map quality (#240), Ask OpenLens (#244), findings turned into tickets with their effect measured (#245).
- ✅ Navigation and settings: sections with tabs, breadcrumbs, setup progress, a page per feature, every board card opens its detail, KPI definitions on hover, AI settings, environments by host, Web Vitals explained, idle replays paused (#402–#406, #408–#411).

## M12: The feature map, the product's model ✅
*Promises: See everything, Know what's next* ([milestone](https://github.com/Philippe-arnd/OpenLens/milestone/18), [vision](docs/vision.md#bet-1-the-feature-map-becomes-the-products-model-m12)).

No team of people keeps a complete model of its product current, but agents can. The map grows from what the app *is* to what it is *for*, and every reader uses it.

- The app's outcomes, and the features that serve them (#1077).
- Quality targets per feature, met or missed in feature health (#1078).
- The map as the tracking plan: declared events and properties, checked live (#1079).
- Cadence, stage and the users' words per feature (#1080).
- A product handbook written from the map, with news to each feature's owner (#1081).
- The subtraction review: effort against value, and retiring as a measured change (#1082).

**Exit:**

- On the reference apps and Journal, agents write the new keys with no hand edit, and lint and verify check them.
- The handbook lists every feature.
- A next action, a ticket and a release report name the outcome they serve.

## M13: How's it going? Users' voice in one tap ✅
*Promise: See everything* ([milestone](https://github.com/Philippe-arnd/OpenLens/milestone/19), [vision](docs/vision.md#bet-2-hows-it-going-users-voice-in-one-tap-m13)).

One optional question with three answers, tied to the session, release, feature, role and account. It is off until the app's team turns it on.

- The one-tap check in the browser SDK (#1083).
- How people feel: a net score with its range, and the answers of a release beside the others (#1084).
- What unhappy sessions have in common (#1085).
- Feedback themes per feature; a local model keeps the texts on the server (#1086).
- Ask the right people: a follow-up to a cohort chosen by behaviour, and conversations recorded by the agent (#1087).

**Exit:**

- A reference app with the check turned on gets answers within the cap.
- A release whose answers drop shows it in its report.
- `insights` finds a friction planted in testkit.
- Texts stay admin-only and are kept 90 days.

## M14: Agents on both sides ✅
*Promises: Know what's next, See everything* ([milestone](https://github.com/Philippe-arnd/OpenLens/milestone/20), [vision](docs/vision.md#bet-3-agents-on-both-sides-m14)).

The coding agents read OpenLens before they code and before they merge, act within standing orders, and remember. The agents that use the app are told apart from people.

- Change brief (#1088).
- Impact before merge (#1089).
- Standing orders (#1090).
- Decisions inbox (#1091).
- Product memory and predictions (#1092).
- Real journeys as end-to-end tests (#1093).
- Agent visitors (#1094).

**Exit:**

- The reference agent reads `change_brief` before a change.
- A pull request that touches a feature gets its impact before the merge.
- A standing order turns a flag off on the next pass, with an audit entry.
- A planted agent visit is recognised and counted apart.

## M15: Fast and honest with a few thousand users ✅
*Promises: Keep it yours, Know what's next* ([milestone](https://github.com/Philippe-arnd/OpenLens/milestone/21), [vision](docs/vision.md#fast-and-honest-with-a-few-thousand-users-m15)).

No arbitrary windows. A comparison may be read as soon as there are numbers, and says how sure it is.

- Comparisons valid whenever they are read (#1095).
- Control charts for small apps (#1096).
- A range on every rate, and shrinkage before ranking (#1097).
- The app's rhythm, measured, with the windows that fit it (#1098).
- What OpenLens can't see: capture coverage (#1099).
- Evidence budget (#1100).

**Exit:**

- On planted data, a clear regression shows within its first day, at the false alarm rate announced.
- A weekly app reads weekly with no setting.
- Every headline number shows its range and its coverage.

## M16: Everything that happens ✅
*Promise: See everything* ([milestone](https://github.com/Philippe-arnd/OpenLens/milestone/22), [vision](docs/vision.md#everything-that-happens-m16)).

- AI features' outcomes (#1101).
- Recurring revenue for SaaS (#1102).
- Teams that grow (#1103).
- Searches with no result, and help needed (#1104).
- The shape of use (#1105).

**Exit:**

- A reference app that sends these events shows each view only when its data exists.
- An internal tool sees no revenue view.

## M17: OpenLens measures, the agent judges ✅
*Promises: Know what's next, Keep it yours* ([milestone](https://github.com/Philippe-arnd/OpenLens/milestones), [D-200](docs/decisions/D-200.md)).

A fixed threshold is wrong for most apps. OpenLens gives numbers, differences and sample sizes, and runs the rules it is given. The owner and their agent decide what the numbers mean, and that conclusion is kept.

- The principle, and the list of every limit that judged (#1138).
- Alert rules in the owner's own values, drafted from the app's history, with a page and a step in the setup (#1139 to #1142).
- Judgement alerts become drafts; alerts on facts stay on (#1143, #1112, #1113).
- Findings: what the agent or the owner concluded, with an author and a reason (#1144).
- Releases, tickets, features, accounts, churn, goals and the digest give measures, not verdicts (#1145 to #1150).

**Exit:** no judgement constant is left in the code ([D-253](docs/decisions/D-253.md) lists what stays and why), and nothing that was a verdict lost its numbers.

## Next
Batches A to E of the [Backlog](https://github.com/Philippe-arnd/OpenLens/milestone/12) milestone (#720–#724) are done.

M12 to M17 shipped in v0.19.0. v0.20.0 added the anonymous mode, person by person (#1233 to #1236), and made the pages of a large app faster on a small server (#1193, #1206, #1227). What comes next is to use them on real apps: the exit checks marked ⏳ above, the dogfooding report (#472), and the nightly performance trend (#1107). New work is chosen from what those apps show.

The remaining gaps are in [docs/gaps.md](docs/gaps.md).
