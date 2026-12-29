# Decisions

Append-only. One file per decision, `D-0xx.md` in this folder. Each entry: id, date, decision, why, consequences.

Status is `accepted`, `amended by D-…` (a later decision changes part of it) or `superseded by D-…` (a later decision replaces it). Numbers have gaps: a missing number was never recorded.

## Adding a decision

1. Take the next free number: one more than the highest in the index (today D-281). Never reuse a gap.
2. Create `D-0xx.md` in this folder: `# D-0xx (YYYY-MM-DD, who, for #issue) Title`, a blank line, `Status: accepted`, a blank line, then **Decision**, **Why** and **Consequences**.
3. Add its row at the end of the table below.
4. When it amends or supersedes an earlier decision, say so in its text, then update the earlier file's `Status:` line and its row here. Leave the earlier text as it is.

## Index

| Id | Date | Title | Status |
|---|---|---|---|
| [D-001](D-001.md) | 2026-11-21 | Rust + DataFusion + Parquet, single binary | accepted |
| [D-002](D-002.md) | 2026-11-21 | Licence AGPL-3.0-only; dependencies limited to a permissive allowlist | accepted |
| [D-003](D-003.md) | 2026-11-21 | Rust everywhere except the browser SDK (UI part superseded by D-011) | amended by [D-011](D-011.md) (its UI part is superseded) |
| [D-004](D-004.md) | 2026-11-21 | Roles and features are first-class concepts | accepted |
| [D-005](D-005.md) | 2026-11-21 | Agent wiring returns plans, not free-form edits (superseded by D-013) | superseded by [D-013](D-013.md) |
| [D-006](D-006.md) | 2026-11-21 | The feature map is an explicit file that agents maintain in the app repo | accepted |
| [D-007](D-007.md) | 2026-11-21 | Simple UI, deep agent access | accepted |
| [D-008](D-008.md) | 2026-11-21 | Home screen is the Focus board, an insights feed rather than a builder | accepted |
| [D-009](D-009.md) | 2026-11-21 | Roles are declared and matched in the feature map, and history-aware | accepted |
| [D-010](D-010.md) | 2026-11-21 | KPI catalog with fixed definitions; errors and Web Vitals move to M1 | accepted |
| [D-011](D-011.md) | 2026-11-21 | UI is server-rendered HTML (maud), not Leptos/WASM | amended by [D-136](D-136.md) |
| [D-012](D-012.md) | 2026-11-21 | Environment and release are first-class dimensions | amended by [D-034](D-034.md) |
| [D-013](D-013.md) | 2026-11-21 | Coherence pass: the method first, less machinery | accepted |
| [D-014](D-014.md) | 2026-11-21 | Almost no configuration: a methodology, not a toolbox | amended by [D-200](D-200.md) |
| [D-015](D-015.md) | 2026-11-22 | Fixed retention, one volume, no OIDC yet | amended by [D-016](D-016.md) |
| [D-016](D-016.md) | 2026-11-22 | The Later list is built, as defaults or optional add-ons | amended by [D-031](D-031.md), [D-032](D-032.md), [D-212](D-212.md) and [D-270](D-270.md) |
| [D-017](D-017.md) | 2026-11-22 | A time zone per project | superseded by [D-018](D-018.md) (display) and [D-137](D-137.md) |
| [D-018](D-018.md) | 2026-11-22 | Times follow the reader, the project's zone is the default | amended by [D-137](D-137.md) |
| [D-019](D-019.md) | 2026-11-23 | An explicit cancel event, optional, in the feature map | accepted |
| [D-020](D-020.md) | 2026-11-23 | Ask runs server-side, without a script, and only proposes changes | accepted |
| [D-021](D-021.md) | 2026-11-23 | Ask's SQL without person-level detail runs on an aggregate-only view | accepted |
| [D-022](D-022.md) | 2026-11-24 | Ingestion limits follow the connection, and stop on a full disk | accepted |
| [D-023](D-023.md) | 2026-11-24 | The board's snapshot cap stays at 4 M rows; larger apps wait for daily rollups | accepted |
| [D-024](D-024.md) | 2026-11-24 | What a beta release promises | accepted |
| [D-025](D-025.md) | 2026-11-24 | Rollups by 15-minute UTC bucket, gone with the events | amended by [D-026](D-026.md), [D-191](D-191.md), [D-261](D-261.md), [D-272](D-272.md) |
| [D-026](D-026.md) | 2026-11-24 | Rollups outlive the events | amended by [D-041](D-041.md) |
| [D-027](D-027.md) | 2026-11-24 | SQL values are bound, or quoted in one place | accepted |
| [D-028](D-028.md) | 2026-11-24 | Page rollups, and clicks lose their detail after 30 days | amended by [D-158](D-158.md) |
| [D-029](D-029.md) | 2026-11-24 | One long query at a time; compacted days sorted for pruning | amended by [D-138](D-138.md) |
| [D-030](D-030.md) | 2026-11-24 | The API contract: `/api/v1`, a typed route table, closed error codes | accepted |
| [D-031](D-031.md) | 2026-11-24 | With S3 set, old event days live on S3 only | amended by [D-032](D-032.md) and [D-270](D-270.md) |
| [D-032](D-032.md) | 2026-11-25 | The cold tier is an explicit opt-in, guarded by the bucket's lifecycle | accepted |
| [D-033](D-033.md) | 2026-11-25 | The query budget follows the container, with no setting | amended by [D-097](D-097.md) and [D-133](D-133.md) |
| [D-034](D-034.md) | 2026-11-25 | Environments: host rules on the server, and an unknown host is not production | accepted |
| [D-035](D-035.md) | 2026-11-26 | Replay sampling: about 300 recordings a day, no setting | amended by [D-088](D-088.md) |
| [D-036](D-036.md) | 2026-11-26 | Identity is kept at ingestion, with dense integer person ids | accepted |
| [D-037](D-037.md) | 2026-11-26 | Web Vitals facts are stored as typed columns; old files are read through the text | accepted |
| [D-038](D-038.md) | 2026-11-26 | A daily per-person rollup, keyed by the person's id as text, features resolved when the day closes | amended by [D-148](D-148.md) |
| [D-039](D-039.md) | 2026-11-26 | Error, acquisition and friction facts are typed columns too, with a version on every row | accepted |
| [D-040](D-040.md) | 2026-11-27 | The board's people blocks combine `person_day` for closed days with the events for the rest | amended by [D-262](D-262.md) and [D-271](D-271.md) |
| [D-041](D-041.md) | 2026-11-26 | A daily per-session rollup, re-assembled across midnight on reading | amended by [D-268](D-268.md) |
| [D-042](D-042.md) | 2026-11-26 | Commands live in the engine, with a registry and an access level each | accepted |
| [D-043](D-043.md) | 2026-11-26 | A host allow-list that cannot lock out ingestion | accepted |
| [D-044](D-044.md) | 2026-11-26 | Automatic release names from a build fingerprint, kept in a small table; stored events are not renamed | accepted |
| [D-045](D-045.md) | 2026-11-26 | The self-healing routine opens pull requests; a person merges them | accepted |
| [D-046](D-046.md) | 2026-11-26 | The scale benchmark rolls up its days before measuring, with the map stored first | accepted |
| [D-047](D-047.md) | 2026-11-27 | The board's sessions and releases combine `session_day` for closed days with the events for the rest | accepted |
| [D-049](D-049.md) | 2026-11-26 | Release states from the share of daily users; time in staging from the name or the build fingerprint | amended by [D-194](D-194.md) |
| [D-050](D-050.md) | 2026-11-26 | Self-hosting part 2: install.sh delegates to openlens-update, no in-binary updater, Nomad pinned by digest, NixOS built from source | accepted |
| [D-051](D-051.md) | 2026-11-27 | The board holds no copy of the events: success events and Web Vitals are bounded scans, and boards are no longer capped at two | amended by [D-261](D-261.md) |
| [D-053](D-053.md) | 2026-11-26 | A per-project deploy hook: one secret URL, formats told apart by shape, deploys tied to releases by name, commit or time | accepted |
| [D-054](D-054.md) | 2026-11-27 | Feature relations from a per-session, per-feature daily rollup; map numbers from `person_day` | accepted |
| [D-055](D-055.md) | 2026-11-27 | The board pages read since the current release, against the same length before; every other caller keeps the fixed windows | amended by [D-161](D-161.md) (its default window is superseded), [D-263](D-263.md) |
| [D-057](D-057.md) | 2026-11-27 | Ask's tools are `ask.*` commands; the flag change Ask applies is `flags.update` | accepted |
| [D-058](D-058.md) | 2026-11-27 | No SQL in the server, checked by a lint; MCP parity checked by a test | accepted |
| [D-059](D-059.md) | 2026-11-27 | The board's insight cards, retention, resurrected users and journeys read the daily rollups | accepted |
| [D-060](D-060.md) | 2026-11-27 | A date range or a past release on the board, as spans of the release window | accepted |
| [D-061](D-061.md) | 2026-11-27 | A board window that reads more than 30 days of events shows its cost and runs once confirmed | amended by [D-262](D-262.md) |
| [D-062](D-062.md) | 2026-11-27 | Success events per person and day are rolled up, and the board's events side names the days it reads | accepted |
| [D-063](D-063.md) | 2026-11-27 | A confirmed long board runs as a background job, private to its starter | accepted |
| [D-064](D-064.md) | 2026-11-27 | A date range before today keeps its period blocks until a day it read is written | amended by [D-263](D-263.md) |
| [D-065](D-065.md) | 2026-11-27 | Metadata write transactions begin IMMEDIATE; a batch's identifies are one write | accepted |
| [D-066](D-066.md) | 2026-11-27 | A release recorded by the deploy step is a succeeded deploy that keeps the start of its commit range | accepted |
| [D-067](D-067.md) | 2026-11-27 | A release is judged against the release before it, once it has 30 sessions and 8 users or a day; one comparison for the verdict and the regression alert | amended by [D-162](D-162.md), [D-200](D-200.md) and [D-210](D-210.md) |
| [D-068](D-068.md) | 2026-11-27 | Delivery metrics from the deploy hook when it reports, else from releases reaching live; lead time unknown until a commit range is recorded | amended by [D-210](D-210.md) and [D-267](D-267.md) |
| [D-069](D-069.md) | 2026-11-26 | The release agent kit reads through the API: release layers are reported apart from `ok`, map entries come from map health, and a flag is ready to remove once settled for 14 days | amended by [D-092](D-092.md), [D-218](D-218.md) |
| [D-070](D-070.md) | 2026-11-27 | A release's map version is recorded once; drift reads the current release; days that count nobody are named | accepted |
| [D-071](D-071.md) | 2026-11-27 | A query out of memory beside others runs once more after them; a failed board is logged | amended by [D-267](D-267.md) and [D-269](D-269.md) |
| [D-072](D-072.md) | 2026-11-27 | A board reads its rollups once, into memory; task times resolve the map only near a success; the default board is computed ahead | amended by [D-264](D-264.md), [D-266](D-266.md) and [D-267](D-267.md) |
| [D-073](D-073.md) | 2026-11-27 | A cold board page shows a waiting panel with the last compute time, hidden in CSS when the board arrives | accepted |
| [D-074](D-074.md) | 2026-11-27 | A board that failed for memory is computed once more, alone; boards hold no rollup rows | amended by [D-267](D-267.md) |
| [D-075](D-075.md) | 2026-11-27 | Uptime history: raw checks for 7 days, the checks around an incident for a year, one row per UTC day for good | amended by [D-204](D-204.md) |
| [D-076](D-076.md) | 2026-11-27 | Planned maintenance time is left out of availability, and the figure says so | accepted |
| [D-077](D-077.md) | 2026-11-27 | Status announcements: plain text, one pinned notice, sent to the alert channels only when the project turns it on | accepted |
| [D-078](D-078.md) | 2026-11-27 | Availability over fixed windows, time with no check counted neither way, and one 30-day availability target per environment as project data | amended by [D-204](D-204.md) |
| [D-079](D-079.md) | 2026-11-27 | The public status page: off by default, one slug per project, only public fields, one cached read per page | amended by [D-197](D-197.md) |
| [D-080](D-080.md) | 2026-11-26 | No webfont: the UI keeps the system font stack | accepted |
| [D-081](D-081.md) | 2026-11-26 | No speculation rules: no prerender or prefetch on hover | accepted |
| [D-082](D-082.md) | 2026-11-27 | Backend signal: server errors as `$error`, route stats aggregated in the SDK, trace headers same-origin by default | accepted |
| [D-083](D-083.md) | 2026-11-27 | Server routes in the verdict and the alerts: fixed rules, key actions in the map, no new setting | amended by [D-204](D-204.md) |
| [D-084](D-084.md) | 2026-11-27 | OpenTelemetry alignment: trace context read, never written; semantic-convention names | accepted |
| [D-085](D-085.md) | 2026-11-27 | OTLP metrics ingestion: `http.server.request.duration` over OTLP/HTTP, no spans | accepted |
| [D-086](D-086.md) | 2026-11-27 | Job check-ins: one endpoint, a learned schedule, three alerts, one availability switch | amended by [D-204](D-204.md) and [D-253](D-253.md) |
| [D-087](D-087.md) | 2026-11-27 | Runtime health per release: `$runtime_stats` from the Node SDK, restarts judged, memory and loop delay shown | accepted |
| [D-088](D-088.md) | 2026-11-27 | Capacity follows the host: one disk budget drives the recordings kept a day | accepted |
| [D-089](D-089.md) | 2026-11-27 | Exemplars: the slowest request and the first 5xx of each route window, linked to its session, never to the user | accepted |
| [D-090](D-090.md) | 2026-11-27 | Outgoing dependencies: `$client_stats` per external host, shown in the verdict, alerted after 15 minutes of failures | amended by [D-204](D-204.md) |
| [D-091](D-091.md) | 2026-11-27 | The route-stats window follows the disk: 1, 5 or 10 minutes, advertised by the server, one SDK override | accepted |
| [D-092](D-092.md) | 2026-11-27 | Code paths per feature: a bounded glob subset in the map, matched by a pure function | accepted |
| [D-093](D-093.md) | 2026-11-27 | Git host link, read side: each recorded release's commits, merged pull requests and files, read hourly from GitHub and kept | accepted |
| [D-095](D-095.md) | 2026-11-27 | Features touched by a release: matched once with the map in force, stored, and compared first by the verdict | accepted |
| [D-096](D-096.md) | 2026-11-27 | Git host link, write side: a production release's final verdict written back to GitHub, once, from the hourly pass | amended by [D-166](D-166.md) and [D-210](D-210.md) |
| [D-097](D-097.md) | 2026-11-28 | OpenLens stays under 1 GiB: the query pool stops at 768 MiB, and the footprint has measured targets | amended by [D-133](D-133.md), [D-156](D-156.md) and [D-265](D-265.md) |
| [D-107](D-107.md) | 2026-11-28 | A daily event budget: distribution-only events from a sample of sessions, errors and identify sent once | accepted |
| [D-108](D-108.md) | 2026-11-28 | Ticket verdicts: the flag's cohorts when there is one, else a control chart of the weekly series; inside normal variation is inconclusive | amended by [D-166](D-166.md), [D-200](D-200.md) and [D-211](D-211.md) |
| [D-109](D-109.md) | 2026-11-28 | Insight cards: Benjamini–Hochberg at a 5% false discovery rate within each card family | amended by [D-200](D-200.md), [D-218](D-218.md) and [D-253](D-253.md) |
| [D-110](D-110.md) | 2026-11-28 | Health checks are not route stats; runtime stats every 10 minutes | accepted |
| [D-111](D-111.md) | 2026-11-28 | Signup date, the lifecycle and the Visitors block | amended by [D-159](D-159.md), [D-250](D-250.md), [D-268](D-268.md) and [D-281](D-281.md) |
| [D-112](D-112.md) | 2026-11-28 | One visitor across the project's own hosts: the anonymous id in a link, own hosts are internal | accepted |
| [D-113](D-113.md) | 2026-11-28 | Plans in the feature map: dated plan history, upgrades and downgrades, and conversion drivers, shown only for apps that declare plans | accepted |
| [D-114](D-114.md) | 2026-11-28 | Next actions: one ranked queue of findings with a state, proposed by agents, approved by a person | amended by [D-166](D-166.md), [D-200](D-200.md), [D-211](D-211.md), [D-212](D-212.md), [D-236](D-236.md) and [D-255](D-255.md) |
| [D-115](D-115.md) | 2026-11-28 | MCP profiles: product tools by default, operations tools behind `--profile ops`, operations scope frozen | amended by [D-201](D-201.md) |
| [D-116](D-116.md) | 2026-11-28 | What users say: a `$feedback` event, its text kept 90 days and read by admins only | accepted |
| [D-117](D-117.md) | 2026-11-28 | Account health: fixed windows and thresholds, small accounts grouped, shown on People › Audience | amended by [D-216](D-216.md) and [D-250](D-250.md) |
| [D-118](D-118.md) | 2026-11-28 | The portfolio reads kept boards, and the digest across projects follows its order | amended by [D-212](D-212.md) |
| [D-119](D-119.md) | 2026-11-28 | Goals on business outcomes, each offered only when its data exists; the lifecycle's paid stage reads the plans | amended by [D-251](D-251.md) |
| [D-120](D-120.md) | 2026-11-28 | Node SDK: RegExp routes get a template, and one optional `route` function names the rest | accepted |
| [D-121](D-121.md) | 2026-11-29 | Next actions: a route slowing down over weeks, compared week to week across releases | amended by [D-253](D-253.md) |
| [D-122](D-122.md) | 2026-11-29 | Data-store time per route: per kind, from the Node SDK, `pg` first | accepted |
| [D-123](D-123.md) | 2026-11-29 | MCP over Streamable HTTP at `/mcp`: JSON answers, API tokens only, no file access | accepted |
| [D-124](D-124.md) | 2026-11-29 | Share links expire after 30 days by default; "never" is an explicit choice | accepted |
| [D-125](D-125.md) | 2026-11-29 | Trusted proxies: loopback and the attached networks, or the listed ones | accepted |
| [D-126](D-126.md) | 2026-11-29 | A new host rule re-labels its host's past events by default; `unknown` leaves the selector once no host is left in it | accepted |
| [D-127](D-127.md) | 2026-11-29 | API tokens belong to a team member; the owner's state wins | amended by [D-134](D-134.md) |
| [D-128](D-128.md) | 2026-11-29 | Alert channels: N per instance and per project, inherited, retried and logged | amended by [D-277](D-277.md) |
| [D-129](D-129.md) | 2026-11-29 | The instance status page: one public page at `/status` with the projects an instance admin selects | amended by [D-147](D-147.md) and [D-198](D-198.md) |
| [D-130](D-130.md) | 2026-11-29 | Approval requests: the agent prepares a command, an instance admin approves it in one click | amended by [D-234](D-234.md) and [D-254](D-254.md) |
| [D-131](D-131.md) | 2026-11-29 | The coding agent's status lines on *Setup progress*: the last 20 per project, 7 days | accepted |
| [D-132](D-132.md) | 2026-11-29 | A show/hide toggle on password fields: the one script besides the replay player | amended by [D-136](D-136.md) |
| [D-133](D-133.md) | 2026-11-29 | The query pool is 45 % of the memory limit, 768 MiB with none; hot queries at once follow it (#748) | accepted |
| [D-134](D-134.md) | 2026-11-29 | A third role, App maintainer: wires their projects, holds their own write token | accepted |
| [D-135](D-135.md) | 2026-11-29 | A copy button next to the blocks to paste: a third first-party script | amended by [D-136](D-136.md) |
| [D-136](D-136.md) | 2026-11-30 | First-party enhancement scripts: one general rule instead of one decision per script | amended by [D-164](D-164.md) |
| [D-137](D-137.md) | 2026-11-30 | Times follow the reader's browser; projects own no time zone | amended by [D-262](D-262.md) |
| [D-138](D-138.md) | 2026-11-30 | Free-form queries wait for their turn | accepted |
| [D-139](D-139.md) | 2026-11-30 | Uptime: only 2xx and 3xx are up, and the health path finds itself | amended by [D-277](D-277.md) |
| [D-140](D-140.md) | 2026-11-30 | The release version comes from the tag; release files are made at publication | accepted |
| [D-141](D-141.md) | 2026-11-28 | A chosen admin token has at least 32 characters, and failed tokens share the address's failure budget | amended by [D-273](D-273.md) |
| [D-142](D-142.md) | 2026-12-04 | Signing out ends every session of that person; sessions keep a fixed 30 days | accepted |
| [D-143](D-143.md) | 2026-12-04 | The replay player loads nothing from another host | accepted |
| [D-144](D-144.md) | 2026-12-04 | The first start's owner link goes to a private file, not to the log | accepted |
| [D-145](D-145.md) | 2026-12-04 | The Uptime page shows one availability: time up over time measured, from half the window | accepted |
| [D-146](D-146.md) | 2026-12-04 | The Python and Ruby SDKs are published as openlens-obs, like the npm packages | accepted |
| [D-147](D-147.md) | 2026-12-04 | The instance status page shows each app's icon, and links a section to its app only when the admin chooses to | amended by [D-197](D-197.md) |
| [D-148](D-148.md) | 2026-12-04 | `person_day` gains interaction columns; a table that gains columns is rolled up again, and the board's churn line reads it | amended by [D-271](D-271.md) |
| [D-149](D-149.md) | 2026-12-11 | The portfolio's Outcomes cover the last 7 days, and say "not enough data" under 5 sessions | accepted |
| [D-150](D-150.md) | 2026-12-11 | Users are identified people everywhere; visitors are counted beside them; robots are told by a fixed list of user-agent markers | amended by [D-191](D-191.md) and [D-233](D-233.md) |
| [D-151](D-151.md) | 2026-12-11 | Small releases get a low-confidence verdict, not their own thresholds | amended by [D-200](D-200.md) and [D-210](D-210.md) |
| [D-152](D-152.md) | 2026-12-11 | The `events` table names the page views' audience as columns, and SQL gets `json_get_str` | accepted |
| [D-153](D-153.md) | 2026-12-11 | TTFB's parts, the visitor's network and interrupted requests are typed columns, under `facts_version` 3 | amended by [D-253](D-253.md) |
| [D-154](D-154.md) | 2026-12-11 | The session digest is computed on read from the recording and the session's events, with fixed thresholds and recording-only dead clicks | accepted |
| [D-155](D-155.md) | 2026-12-11 | Frictions group the session digest's moments across recorded sessions, on read, with a per-recording cache that goes with the recording | amended by [D-218](D-218.md) |
| [D-156](D-156.md) | 2026-12-12 | The board computed at 4 M events targets 8 s, not 4 s | accepted |
| [D-157](D-157.md) | 2026-12-12 | Server SDKs send a Bloom filter of the trace ids they received per 10-minute window; a failed browser request absent from it never reached the server | amended by [D-204](D-204.md) |
| [D-158](D-158.md) | 2026-12-14 | Clicks carry the authors' label (`$label`) even under mask, and a click is named by its element, not by its page's feature | amended by [D-253](D-253.md) |
| [D-159](D-159.md) | 2026-12-16 | The lifecycle counts the existing users (signed up before the window, active in it) next to its signup cohort | accepted |
| [D-160](D-160.md) | 2026-12-16 | A project with 2 identified users at most is a solo audience: releases are judged on sessions, per-person numbers are not enough people to tell | amended by [D-210](D-210.md) and [D-218](D-218.md) |
| [D-161](D-161.md) | 2026-12-21 | The board's default window is the last 7 days, releases are markers on it | amended by [D-263](D-263.md) |
| [D-163](D-163.md) | 2026-12-21 | The dashboard's icons are a vendored subset of Lucide, not drawn by us | accepted |
| [D-164](D-164.md) | 2026-12-21 | First-party enhancement scripts: 4 kB per file and 20 kB in all | accepted |
| [D-165](D-165.md) | 2026-12-21 | The value number is task completion (completed ÷ started tasks), else the share of sessions with a completed task; tasks per session is shown, not judged | amended by [D-252](D-252.md) |
| [D-162](D-162.md) | 2026-12-21 | Short releases are judged together, against the 7 days before | amended by [D-166](D-166.md), [D-200](D-200.md) and [D-210](D-210.md) |
| [D-166](D-166.md) | 2026-12-21 | OpenLens stops creating tickets: the agent files the issue, OpenLens records its link (`tickets.record`) and measures | amended by [D-211](D-211.md), [D-254](D-254.md), [D-259](D-259.md) and [D-278](D-278.md) |
| [D-167](D-167.md) | 2026-12-22 | The stylesheet's budget rises to 28 kB gzipped for the v3 data views | accepted |
| [D-168](D-168.md) | 2026-12-22 | *Since your visit* keeps each dashboard user's last board view per project and environment, as hashes of what the board showed | amended by [D-212](D-212.md) |
| [D-169](D-169.md) | 2026-12-22 | A feature's health is one verdict in words (Healthy, Used but painful, Unused, Broken, Not enough data) from five signals with fixed rules; a feature's frictions include every moment on its pages, and frictions take an environment | amended by [D-200](D-200.md), [D-215](D-215.md) |
| [D-170](D-170.md) | 2026-12-22 | The North Star: see everything, know what's next, keep it yours, for the 99% of web apps; three promises, no arbitrary calendar windows, product knowledge in the feature map | amended by [D-200](D-200.md) |
| [D-171](D-171.md) | 2026-12-22 | App outcomes in the feature map: `outcomes:` (key, name, measure) and each feature's `serves`, named by cards, next actions (first at equal rank), ticket drafts, release reports, a feature's context, the map's overview and goals; lint gains an `info` level | accepted |
| [D-172](D-172.md) | 2026-12-22 | Cadence, stage and the users' words per feature: an unused feature is read against its `cadence` and `stage` (`quiet`, `info`), a retiring feature's success is shown, not judged, a beta's drop alone gives a low-confidence verdict, task completion is judged again without them, and Ask's brief lists the words within a budget | amended by [D-210](D-210.md) |
| [D-173](D-173.md) | 2026-12-22 | Quality targets per feature (`targets:` completion, error-free sessions, LCP and INP p75 per page, rating): a target replaces only the fixed rule it matches, a miss makes the feature used but painful, a small sample is not checked, and drafts from the last 30 days only tighten a bar; amends D-169 | amended by [D-205](D-205.md) and [D-215](D-215.md) |
| [D-174](D-174.md) | 2026-12-22 | The product handbook (`features.handbook`: page, Markdown, API, CLI, MCP): every feature by area with its purpose, owner, outcomes, stage, targets, health as its page judges it (read in the background two at a time, kept an hour), latest releases and tickets; an owner routes by email or a unique display name, shown by name only; news to owners split out (#1113) | amended by [D-206](D-206.md) |
| [D-175](D-175.md) | 2026-12-22 | The feature map as the tracking plan (`events:` per feature: name, `props`, `required`): `features lint` finds each name quoted in the code; map health says `event_missing` (stopped in the current release against its own rate, or none in 30 days of 20 sessions; replaces `success_never`), `prop_missing` (over a tenth of 20 events) and `event_undeclared` (top 10, information); the Events page lists them first; a map without events reads as before | amended by [D-253](D-253.md) |
| [D-176](D-176.md) | 2026-12-22 | The subtraction review (`features.subtraction`: API, MCP `subtraction_review`, CLI): per feature, effort (releases of the last 60 days that changed its code and their files, or unknown with why) against value (map health's 30 days, share of active users, accounts, revenue, stick driver); verdicts `retire` (dead), `simplify` (top third of changes, 2 releases, under 10% of users, no stick driver or revenue), `retiring`, `keep`, `not_judged`; retiring is the flag `retire-<key>` judged by its cohorts without that feature; at most one board card, ranked last | amended by [D-212](D-212.md) |
| [D-177](D-177.md) | 2026-12-22 | The mood check (`$mood_shown`, `$mood`; `mood.get`, `mood.set`, MCP `mood`): the browser SDK asks "How's it going today?" with three answers, at most once every 30 days per browser, after a success event or at a quiet moment; off until an instance admin approves `mood.set` (the approval allow-list now also covers what changes what the app's users see); never in cookieless mode, without consent or to someone identified as internal; the optional text after *Not great* is handled like a feedback's (90 days, admins only) | #1083 |
| [D-178](D-178.md) | 2026-12-22 | How people feel (`mood_score`): the mood check's net score (the share of *Great* minus the share of *Not great*, −100 to +100) with its 95% adjusted Wald range (one pseudo-answer per level, never empty), from 10 answers (*Not enough answers* below, with the count; also per day of the curve); against the window before only when both had 10, better or worse only beyond chance; on the board (tile *How people feel*), in *The week in short*, `kpi_report` and `digest`; counts only, no text | amended by [D-215](D-215.md) |
| [D-179](D-179.md) | 2026-12-22 | The release verdict reads how people feel (`kind: mood`): the share of *Not great* answers against the release or the days before, with floors of its own whatever the sessions; under 3 answers a side not judged (said in the reasons); from 3 to 29 a rise of 10 points gives at most *regressed (low confidence)*, at once, never written to GitHub; from 30 a side a rise of 10 points that a two-proportion test finds significant makes it regressed; a batch sums its answers | amended by [D-210](D-210.md) |
| [D-180](D-180.md) | 2026-12-22 | How people feel per feature, account, person and project, always with its range: a sixth signal of feature health from the answers on its pages, which never weighs in the verdict; a column of Accounts, only from 3 different people who answered (under 3, no figure at all); a column of the portfolio over its 7 days; a person's own answers on their page, for admins only, never in the REST timeline or `user_timeline` | amended by [D-215](D-215.md) |
| [D-181](D-181.md) | 2026-12-22 | What unhappy sessions have in common (`unhappy` cards in `insights` and `next_actions`): each person's latest mood-check answer over 30 days, one session each; errors, failed requests, poor vitals, features and recorded frictions met before the answer, compared between *Not great* and the others as one Benjamini–Hochberg family at 5%; a card needs 8 people a side (recorded ones for a friction), 3 *Not great* people who met it and a gap of 10 points, names both shares, sizes and the lift, and carries up to 3 recorded *Not great* sessions (`sessions`); `readiness.unhappy` says why none shows; tickets measure the feature's success, else the error rate | amended by [D-218](D-218.md) |
| [D-182](D-182.md) | 2026-12-22 | Feedback grouped by feature and rating, without a model (`feedback.groups`, the *Feedback* tab under Product): every feedback and every text after *Not great*; a text's feature is the one it names, else its page's (the map's routes), else the one feature whose users' words (`says`) it uses, none when several; current keys, so a renamed feature keeps its texts; `found` and `source` on each text, `not_great` counts; `feedback { feature }` matches the placed feature; texts and senders for admins and the automation token as for a feedback, counts for viewers; the newest 10,000 of the period (`capped`) | accepted |
| [D-183](D-183.md) | 2026-12-22 | Recorded conversations (`feedback.record`, MCP `record_feedback`, `POST /api/projects/{id}/feedback`): the agent records what someone heard (text, source `conversation`, `email` or `support`, a feature key of the map, optional rating and distinct id) as `$feedback_recorded`, which the `events` view leaves out and capture refuses; `feedback` lists it with its source and counts it in `recorded` only, its rating in no mean; texts kept 90 days, for admins and the automation token only, erased with the person, refused for an erased one | accepted |
| [D-184](D-184.md) | 2026-12-22 | Feedback themes from the configured model, off until a person turns them on for a project (#1127) | accepted |
| [D-185](D-185.md) | 2026-12-22 | How each feedback theme's people behave against the feature's other users (#1128) | amended by [D-253](D-253.md) |
| [D-186](D-186.md) | 2026-12-22 | Follow-up questions: a micro-survey with a `target` asks only a cohort chosen by behaviour over 30 days (`abandoned`, `at_risk`, `churned`, `not_great`), the team and who already answered left out; members kept in memory only; switched on by an admin signed in, never by a token or an edit (#1131) | amended by [D-217](D-217.md) and [D-279](D-279.md) |
| [D-187](D-187.md) | 2026-12-22 | The share of *Not great* answers as a KPI (`not_great`, `not_great:<feature>`, lower is better): the last 7 days from 3 answers, else the last week with 3; weekly points from 3 answers; a goal KPI and a map measure; a ticket from an *unhappy* card measures it, its before/after test counts answers (under 3 a side not judged, the test needs 30 a side); counts only (#1124) | accepted |
| [D-188](D-188.md) | 2026-12-28 | The change brief (`features.brief`, MCP `change_brief`, `GET …/brief`): for a feature, the files of a change or both, what its users meet in one bounded read (5 features in full), found through the map's `paths`; counts only, no error message (#1088) | accepted |
| [D-189](D-189.md) | 2026-12-28 | Secrets in captured errors are masked at ingestion, by shape and by name (#1161) | accepted |
| [D-190](D-190.md) | 2026-12-28 | A probe that fails while the server has no network is not recorded, and *traffic stopped* waits (#1162) | amended by [D-204](D-204.md) |
| [D-191](D-191.md) | 2026-12-28 | Who is a user is one function of the query layer, `is_user`, used by every count of users; until somebody outside the team is identified, every visitor counts (#1163) | accepted |
| [D-192](D-192.md) | 2026-12-28 | On the board, a feature's people are users, like the active users they are a share of; uses and completed tasks stay on all traffic and say so (#1165) | accepted |
| [D-193](D-193.md) | 2026-12-28 | Audience and Pages count all visitors and say so; Breakdown and Live show users and all visitors side by side; the API calls the count `all_visitors`; `$server` is in none (#1168) | accepted |
| [D-194](D-194.md) | 2026-12-28 | A release's rollout share counts every visitor, logged in or not, without the team; its users are those its verdict counts, on Releases and on the board; the API adds `all_visitors` (#1169) | accepted |
| [D-195](D-195.md) | 2026-12-28 | Journeys, funnels and flag cohorts count users by the one rule; experiment arms count all visitors and say so; one test asks every surface for its users (#1170) | amended by [D-253](D-253.md) and [D-280](D-280.md) |
| [D-200](D-200.md) | 2026-12-28 | OpenLens measures, the agent judges: no judgement constant and no automatic verdict; only facts alert without a rule; rules belong to the project, with author, reason, history and undo; the list of every judgement constant with the issue that removes it (#1138) | amended by [D-253](D-253.md) |
| [D-208](D-208.md) | 2026-12-28 | An MCP tool's description helps choose and call it; how to read its result is a note sent with the result, as a second content block outside the untrusted-data envelope, never with an error; no size limit on descriptions | accepted |
| [D-240](D-240.md) | 2026-12-28 | Every headline rate carries its 95% Wilson range; a list ordered by a rate is ordered on the careful end of the range, not on an empirical Bayes estimate; ranges filter and judge nothing (#1097) | accepted |
| [D-241](D-241.md) | 2026-12-28 | Capture coverage is the page loads reported over the pages the server served, from what is already stored; nothing is sent after a refused consent; a change is a measure, not a finding; no number is corrected (#1099) | accepted |
| [D-196](D-196.md) | 2026-12-28 | Missing traffic never shows an app as down: only the probe does; *traffic stopped* stays an internal alert, needs 3 regular weeks of 4 and closes with no message once the hour has no usual level (#1151) | accepted |
| [D-197](D-197.md) | 2026-12-28 | A project's status page links its icon and name to the app only when the admin chooses to, off by default (#1152) | accepted |
| [D-198](D-198.md) | 2026-12-28 | The instance status page's banner counts the apps down, degraded or not checked and names them; `down` only when all are (#1160) | accepted |
| [D-199](D-199.md) | 2026-12-28 | The uptime views of the status pages and the Uptime page: what each shows, where, with the definitions of D-145 (#1159) | accepted |
| [D-220](D-220.md) | 2026-12-28 | Searches with no result (`$search`, text kept only when nothing was found, 90 days, admins only) and help asked for (`data-openlens-help`, the map's `help` addresses) are frictions of the session digest, and `searches.list` counts them over every session (#1104) | accepted |
| [D-226](D-226.md) | 2026-12-28 | The app's rhythm (`use.rhythm`: API, MCP `rhythm`, CLI, People › Retention): the median days between uses over the people active on 3 days or more in 90, with its 95% range, per app and per feature; daily, weekly or monthly only when the whole range agrees; it proposes windows and changes none (#1098) | accepted |
| [D-227](D-227.md) | 2026-12-28 | The shape of use (`use.shape`: API, MCP `use_shape`, CLI, People › Retention, a sentence in `kpi_report` and the digest): people per number of active days, and new, back, stayed and left per period, which add up to the change; the period follows the rhythm; no account under 3 people (#1105) | accepted |
| [D-233](D-233.md) | 2026-12-28 | Browsing agents are counted apart: their production events are filed under the environment `agent`; named only by a signature the server verified, else a hint (`claim`, `automation`); key directories read through the protected client; the controls with no accessible name (#1094) | amended by [D-252](D-252.md) |
| [D-201](D-201.md) | 2026-12-28 | Alert rules: measures from a closed list, a condition and a value the project chose, hours and days in the rule's own zone; up to 50, author, reason, history and undo; one read per measure; what was not measured opens nothing; in the default MCP profile (#1139) | amended by [D-252](D-252.md) |
| [D-209](D-209.md) | 2026-12-28 | Findings: a conclusion on a release, a ticket, a feature, an account or the app, from a short list per subject, with its reason, the numbers OpenLens read itself, its author and date; every version kept (#1144) | accepted |
| [D-210](D-210.md) | 2026-12-28 | Releases: a comparison with the days or the release the caller names, every measure with its interval and samples, no verdict; what a release did is its finding, read by the board, GitHub and the change failure rate (#1145) | amended by [D-252](D-252.md) |
| [D-211](D-211.md) | 2026-12-28 | Tickets: the metric before and after is measured when someone asks, over the days they choose (`tickets.measure`); the finding on the ticket concludes, and the learning log and the comment on the issue read it (#1146) | amended by [D-278](D-278.md) |
| [D-212](D-212.md) | 2026-12-28 | The board, the next actions, the digest and the portfolio give the numbers, then the recorded findings in their author's words and by their author's priority, always with the last analysis or *Not analysed yet*; impact × confidence, the cards, the verdicts of the subtraction review and the rewording of cards go (#1148) | accepted |
| [D-234](D-234.md) | 2026-12-28 | Standing orders: an alert rule as the condition, switching off a flag, a survey or the mood check as the reaction; switched on, stopped and undone by a signed-in admin only, never a token; 90 days, 5 runs and 20 orders at most; what was not read runs nothing (#1090) | accepted |
| [D-247](D-247.md) | 2026-12-28 | The impact of a change before its merge (`releases.impact`, `openlens-cli impact`, MCP `change_impact`): features touched, people, accounts, revenue, and guardrails with their values, never a verdict; recorded once against the commit that ships (`releases.arm`, write token, from the deploy step), so its release lists them first (#1089) | accepted |
| [D-250](D-250.md) | 2026-12-28 | Teams that grow: `invite_sent` and `invite_accepted` without an address, `seats` on `identify`, invitations, seats, team activation and days to 3 members per account, an *invited* stage in the lifecycle (#1103) | accepted, amended by [D-251](D-251.md) |
| [D-248](D-248.md) | 2026-12-28 | The journeys people really take, as a spec for end-to-end tests (`journeys.export`, MCP `real_journeys`, `openlens-cli journeys`): the most frequent paths into each success event, covering 80% of its sessions when 10 paths can, each with its success rate; nothing fewer than 3 people did, no typed value, id or full address (#1093) | accepted |
| [D-221](D-221.md) | 2026-12-28 | What becomes of an AI feature's answers (`$ai_outcome`: six outcomes, labels only, every other field dropped at capture): shares with ranges, success after, the newest prompt version and model against the one before with the difference's range, no verdict (#1101) | accepted |
| [D-243](D-243.md) | 2026-12-28 | A comparison that may be read at any time (`evidence.compare`): the always-valid range of the difference between two shares and the evidence so far, with the period, the size and the false alarm rate the caller chooses; heavy users counted for less; never a verdict (#1095) | accepted |
| [D-244](D-244.md) | 2026-12-28 | A control chart is a read (`evidence.chart`): p′ limits that follow each period's size, an individuals chart for numbers; the caller chooses the period, the baseline and the rules, and the answer simulates the false alarms each rule adds; it judges no ticket and no goal (#1096) | accepted |
| [D-215](D-215.md) | 2026-12-28 | Feature health and how people feel are numbers, not labels: no verdict in words, targets met or missed from the first value with their sample and interval, the mood score from the first answer with its range (#1147); amends D-169, D-173, D-178, D-180 | amended by [D-252](D-252.md) |
| [D-216](D-216.md) | 2026-12-28 | Goals and accounts have facts, not states: a goal is reached, missed, open or not measured; accounts give their change and last activity, sorted and filtered by the caller (#1147); amends D-117 | accepted |
| [D-217](D-217.md) | 2026-12-28 | The caller says who is about to leave (`idle_days`, `min_drop`), churn gives comparisons with their intervals in place of reasons, and a follow-up question for accounts at risk takes its author's limits (#1147); amends D-186 | accepted |
| [D-251](D-251.md) | 2026-12-28 | Recurring revenue: subscriptions recorded by the app's server with a write token, never the public key, kept in the metadata store; monthly movements, quick ratio, net and gross retention, per account and per feature; the goal KPI `recurring_revenue` (#1102) | accepted |
| [D-245](D-245.md) | 2026-12-28 | The evidence budget (`evidence.budget`): per way to measure a change, the smallest one the traffic shows in the days given and the days it needs, or *not measurable by a test*; a flag's difference also comes less what people already did in the 28 days before (CUPED); a drafted ticket states its method and its time (#1100) | accepted |
| [D-202](D-202.md) | 2026-12-28 | Rule drafts: proposed from the app's own history, at the edge of what it holds, empty under 14 days; the replay says how often a rule would have fired over 28 days; nothing runs before someone accepts | amended by [D-205](D-205.md) and [D-252](D-252.md) |
| [D-203](D-203.md) | 2026-12-28 | An optional setup step for the alert rules: the agent asks four questions with a proposed answer; done with a rule or with a recorded refusal; never blocks *App wired* | accepted |
| [D-235](D-235.md) | 2026-12-28 | Product memory (`learnings.list`): what was tried with its recorded conclusion, dismissed and why, decided and retired; decisions are a journal; a prediction is made once, before the change ships (a later one is never scored), and scored (Brier) for agents and for people from 20 judged ones (#1092) | amended by [D-253](D-253.md) |
| [D-218](D-218.md) | 2026-12-28 | `insights` gives every comparison with its sizes, interval and p, and the caller filters; the same for frictions, relations, the shape of the map and stale flags; mood answers are compared from 3 people a side (#1149); amends D-069, D-109, D-155, D-160, D-181 | amended by [D-212](D-212.md) and [D-253](D-253.md) |
| [D-236](D-236.md) | 2026-12-28 | The decisions inbox: Next actions opens with 5 decisions at most and counts the rest; approve, ask for more (`needs_evidence`) or dismiss; the agent brings the options, their cost, its advice and the files; recorded findings enter the list by their author's priority; the digest opens with the decisions (#1091) | amended by [D-212](D-212.md) and [D-255](D-255.md) |
| [D-204](D-204.md) | 2026-12-28 | The alerts that judged are stopped: with no rule only facts alert; an upgrade turns each one that was on into a draft, once, without a message; `down` comes from the probe only; the former settings are refused | accepted |
| [D-205](D-205.md) | 2026-12-28 | A missed target: a line in the weekly digest, and a draft alert rule with the map's own value; five measures per feature, one query each, over 7 days | amended by [D-252](D-252.md) |
| [D-206](D-206.md) | 2026-12-28 | News to owners: a digest recipient who owns features gets those first in their copy; an alert about a feature names its owner's display name; no new recipient, setting or event | accepted |
| [D-252](D-252.md) | 2026-12-28 | A session counts for a task once it has been quiet for 30 minutes, on every surface that gives a completion; a rule on `completion` judges the window that ended 30 minutes ago; sessions, errors and bounces count at once; amends D-165, D-201, D-202, D-205, D-210, D-215, D-233 | accepted |
| [D-253](D-253.md) | 2026-12-28 | The last limits that judged are gone: feedback themes, map health (no score), slow pages, routes over weeks, flags and variants, jobs and the board's colours give values, difference, interval and sample; the constants that stay are listed with their reason (#1149); amends D-086, D-109, D-121, D-153, D-158, D-175, D-185, D-195, D-200, D-218, D-235 | accepted |
| [D-254](D-254.md) | 2026-12-28 | An instance admin sets the GitHub repository of a project, since every project shares the token; an agent files `tickets.target` as an approval request; amends D-130, D-166 | accepted |
| [D-255](D-255.md) | 2026-12-28 | A proposal made with a `read` token takes the place of nothing: a `write` token replaces it, and only a `write` token answers what a person asked; amends D-114, D-236 | accepted |
| [D-259](D-259.md) | 2026-12-28 | A ticket's closing day may be one day ahead of UTC, the agent's local day; it is kept as today in UTC; amends D-166 | accepted |
| [D-270](D-270.md) | 2026-12-29 | The S3 copy follows the disk: a file replaced here and the days of a deleted project are deleted there at the next hourly copy; an object this server did not send is never deleted as replaced; amends D-016, D-031 | accepted |
| [D-273](D-273.md) | 2026-12-29 | A new account gets a random id; the failure budget covers every place that reads a bearer token; an access check that cannot read the store refuses; amends D-141 | accepted |
| [D-274](D-274.md) | 2026-12-29 | An imported event without a `uuid` gets one from its content, so sending it again stores it once; a chunk counts as imported once its events are stored | accepted |
| [D-277](D-277.md) | 2026-12-29 | PagerDuty and Opsgenie get alerts only, never a notice nor a test that stays open; a channel's key and headers stay on their server; a health route that answers with a server error stays the one asked for; amends D-128, D-139 | accepted |
| [D-261](D-261.md) | 2026-12-29 | The daily tables of a closed day are computed and written one by one, each within two minutes: a board waits for one table, one that fails stops nothing else and is tried again less and less often; amends D-025, D-051 | accepted |
| [D-262](D-262.md) | 2026-12-29 | In every time zone, the board counts people per day from the daily rollups: a row counts on the local days of its first and last moments, which gives the numbers of the events; amends D-040, D-061, D-137 | amended by [D-267](D-267.md) |
| [D-263](D-263.md) | 2026-12-29 | The home page computes only what it shows: the comparisons, the weekly cohorts, the releases table, the journeys, the funnels and the task times are computed when something asks for the whole board, then kept beside it; amends D-055, D-064, D-161 | accepted |
| [D-264](D-264.md) | 2026-12-29 | A board that is heavy to compute rests for 4 times as long as it took, is served meanwhile and gives the time of its numbers; background work no longer keeps a board warm; an erasure empties what is kept at once; amends D-072 | amended by [D-266](D-266.md) and [D-269](D-269.md) |
| [D-265](D-265.md) | 2026-12-28 | OpenLens aims to hold an app of 30,000 daily active users (68 M events in 90 days) on 1 vCPU and 1 GB, with exact numbers; a weekly test measures it, and the promise at 4 M events stays until it holds; amends D-097 | accepted |
| [D-266](D-266.md) | 2026-12-29 | The numbers of the board that take long to count (people of the month, known users, visitors, revenue, accounts, states of the releases) are kept for 100 times as long as they took, one hour at most, and the board gives their time; an erasure empties everything made of the events; amends D-072, D-264 | accepted |
| [D-267](D-267.md) | 2026-12-29 | Each query of a board has two minutes, and one that runs out of memory runs again alone on one thread; people are put on one row before they are counted, task times are exact, and the release states, the delivery metrics, the filter bar and the survival curve read the daily tables in every zone; amends D-068, D-071, D-072, D-074, D-262 | accepted |
| [D-268](D-268.md) | 2026-12-29 | `session_day` says how a session started (the stored id of its first event, its first page view), and the board's anonymous traffic reads it for closed days; each kept day is rolled up once more for that table; amends D-041, D-111 | accepted |
| [D-269](D-269.md) | 2026-12-29 | A block of the board that cannot be read leaves the others: the page and the API name it and say why, what decides from a board refuses it, and the board is computed again soon; amends D-071, D-264 | amended by [D-281](D-281.md) |
| [D-270](D-270.md) | 2026-12-29 | The S3 copy follows the disk: a file replaced here and the days of a deleted project are deleted there at the next hourly copy; an object this server did not send is never deleted as replaced; amends D-016, D-031 | accepted |
| [D-271](D-271.md) | 2026-12-29 | After a change of the feature map, the four daily tables that depend on it are made again in the background for every closed day that has its events, the newest days first; a mark in the file says which map made it; amends D-040, D-148 | accepted |
| [D-272](D-272.md) | 2026-12-29 | Events that come after a day was rolled up reach its daily tables: once a day at most for those of an SDK that was offline, while the days of an import are read from their events until they are rolled up again; amends D-025 | accepted |
| [D-273](D-273.md) | 2026-12-29 | A new account gets a random id; the failure budget covers every place that reads a bearer token; an access check that cannot read the store refuses; amends D-141 | accepted |
| [D-274](D-274.md) | 2026-12-29 | An imported event without a `uuid` gets one from its content, so sending it again stores it once; a chunk counts as imported once its events are stored | accepted |
| [D-280](D-280.md) | 2026-12-29 | An experiment's arm counts what each person did from their first event with the variant, not over the whole 30 days; amends D-195 | accepted |
| [D-279](D-279.md) | 2026-12-29 | A form is counted per fill: sending it ends one, the next field starts another, in the same session or not; a page of a feature is a route, `/orders/:id` for every order; a task is left unfinished when its last attempt has no success since it began; amends D-186 | accepted |
| [D-278](D-278.md) | 2026-12-29 | A ticket's issue is read until a release ships it: the closing time is compared to the minute, an issue opened again waits, one closed without being done ships nothing, and every release of 90 days is looked at; amends D-166, D-211 | accepted |
| [D-281](D-281.md) | 2026-12-29 | A share link (board or digest) names no page of the app; the board says when its revenue or its active accounts could not be read, and what decides from a board is not refused for them; amends D-111, D-269 | accepted |
