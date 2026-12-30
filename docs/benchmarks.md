# Benchmarks

Numbers to keep OpenLens honest about "lean". Re-run them when ingestion, storage or the board changes, and update this page in the same PR.

## Ingestion

**Target (M1):** 10,000 events/s on one vCPU. **Measured:** about **80,000 events/s**, with no failed requests.

**Latest (2026-12-29, series 2, #1183):** **110,600 to 158,200 events/s** depending on the processor of the runner, capture p99 **11 to 15 ms** while boards are read, no failed request. One event in 25 of this load is an `$error`. `main` is within 2 % of v0.19.1, measured in turn on the same machine:

| Run | Processor (4 vCPU) | `main` | v0.19.1 | Difference | Pages served |
| --- | --- | --- | --- | --- | --- |
| [52534503680](https://github.com/Philippe-arnd/OpenLens/actions/runs/52534503680) | Xeon 8370C | 110,558 | 112,023 | -1.3 % | +0.7 % |
| [52540292876](https://github.com/Philippe-arnd/OpenLens/actions/runs/52540292876) | Xeon 6975P-C | 158,228 | 160,143 | -1.2 % | -1.6 % |
| [52534509338](https://github.com/Philippe-arnd/OpenLens/actions/runs/52534509338) | EPYC 9V45 | 153,978 | `main` too: 154,490 | -0.3 % | +1.6 % |

**Before (restated after D-074, #578, #678):** **132,000 events/s**, capture p99 **23 ms** while boards are read, no failed request: the `perf.yml` run (started by hand, with the `scale` job) [46139867454](https://github.com/Philippe-arnd/OpenLens/actions/runs/46139867454) on `main` at `c044d22` (2026-11-28), as recorded in #748. It is the `ingestion and board` job (`xtask bench` on demo data, perf build, a 4-vCPU GitHub runner, not pinned to one core), so it is not comparable with the one-core table below, which is kept as the M1 measurement of 2026-11-22. Runs on hosted runners vary: the persona run of 2026-11-29 measured 96,100 events/s with the same job (see "Persona size"). Both are well over the D-097 floor of 20,000 events/s.

| Batch × connections | Events/s | p50 | p95 | p99 |
| --- | --- | --- | --- | --- |
| 50 × 4 | 83,300 | 1.8 ms | 3.4 ms | 4.9 ms |
| 50 × 8 | 80,800 | 3.8 ms | 6.5 ms | 8.8 ms |
| 20 × 8 (SDK batch size) | 67,500 | 1.9 ms | 3.4 ms | 4.9 ms |

- **Storage:** 2.3 M events took 25 MB on disk (WAL plus zstd Parquet), about 11 bytes per event.
- **What one event is:** realistic SDK events (page views, clicks with a feature, Web Vitals, feature uses, submits) for 5,000 users, each about 250 bytes of JSON.
- **Setup:** the server ran pinned to one core (`taskset -c 0`) of a 4-vCPU VPS (Intel Haswell, 2026-11-22), using the `perf` profile. The load generator ran on the other cores, over keep-alive HTTP/1.1 to `/capture`.

## Footprint targets (D-097)

What one small server promises for **4 M events in 90 days**, with no setting. `perf.yml` measures it every night: the `scale` job runs 4 M events, realistic profile, under a 1 GiB cap. A **promise** is what you can count on. An **alarm** is a level of our own, tighter than the promise and just outside what good runs measure: the nightly fails when two runs in a row cross it (D-317).

| Target | Promise | Alarm |
| --- | --- | --- |
| Peak memory | ≤ 900 MB (the query pool is 45 % of the limit, at most 768 MiB on any host) | > 400 MB for the default board |
| Board opened | ≤ 1 s (the default board is computed ahead, D-072) | none |
| Board computed | ≤ 8 s (D-156) | > 4 s, the median of the default board after three starts |
| Capture p99 while boards are read | ≤ 50 ms | > 50 ms |
| Capacity | ≥ 20,000 events/s | < 60,000 events/s on a 4-vCPU runner |
| Failed requests | none | one, at once |

**One filtered board** is a goal, not a promise: ≤ 3 s. It took 3.4 s on the median night of December 2026, and met the goal on 8 nights of 24. The nightly shows it, and warns when it takes longer than the default board of the same run.

**On the board of D-263**, 4 M events, first measured on 2026-12-29 (`8594d097` and `b5c78dfa`, before 0.20):

| | [52534503680](https://github.com/Philippe-arnd/OpenLens/actions/runs/52534503680), EPYC 9V45 | [52540292876](https://github.com/Philippe-arnd/OpenLens/actions/runs/52540292876), EPYC 9V74 |
| --- | --- | --- |
| Default board, median of three | 1.63 s | 2.20 s |
| Filtered board (against the default one) | 0.98 s (0.60) | 1.28 s (0.58) |
| Four filtered boards at once | 3.0 s | 4.1 s |
| Peak memory, default board | 284 MB | 282 MB |
| Peak memory, every page read in turn | not recorded, 947 MB seen in the log | **1,052 MB** |
| Goals, first load of the day, then again | 26.0 s, 8.5 s | 33.7 s, 8.6 s |
| Churn | 7.5 s | 10.5 s |
| Every other page | ≤ 3.7 s | ≤ 6.5 s |

**The memory promise is not met on the Churn page**, in either run. The server was not killed under its 1 GiB, but nothing is left beside it. No run had opened every page before that day. The nightly warns above 900 MB, until this is fixed.

Since D-072 the page's "cold" load is a cache hit (about 1 ms): what costs is computing the board, which the `scale` summary reports first (`board_compute_ms`). Since D-263 that is what the home page shows; the rest of the board is computed on demand, and the log times it apart (`board parts computed`). Measured on 2026-11-26 under 1 GiB ([run 45855092155](https://github.com/Philippe-arnd/OpenLens/actions/runs/45855092155)):

| Events | Board computed | Role-filtered board | 4 filtered boards, max | Peak RSS |
| --- | --- | --- | --- | --- |
| 1 M | 1.3–4.3 s | 1.3 s | 4.4 s | 350–390 MB |
| 2 M | 1.4–4.2 s | 1.4 s | 3.6 s | 490–510 MB |
| 4 M | 3.0–7.2 s | 3.0 s | 7.2 s | 650–790 MB |

At 4 M the slowest queries were the success journeys (four 2-s queries a board) and the release adoption scan (a 90-day read of raw events). Since 0.19.1 the board leaves the journeys to their own page (D-263) and reads the releases from the daily rollups (D-267).

## Transfer sizes (#674, 2026-11-28)

Pages, the API, the scripts and the assets are compressed (gzip or Brotli, whichever the browser prefers, at the library's default level); the ingestion routes (`/capture`, `/e`, `/flags`, `/r`, `/v1/metrics`) are not. Bytes on the wire, measured by the server's integration test through the real router:

| Resource | Before | gzip | Brotli |
| --- | --- | --- | --- |
| `/c.js` (every customer page) | 19,876 | 8,120 | 8,224 |
| `/assets/app.css` | 107,103 | 22,670 | 23,917 |
| `/r.js` (replay recorder) | 200,916 | 64,956 | 47,107 |
| `/assets/player.js` (replay player) | 291,808 | 92,845 | 73,117 |

## Image and asset sizes (#678, 2026-11-30)

**Docker image** `ghcr.io/philippe-arnd/openlens`, the multi-arch image published from `main` at `d3e6600` (the merge of #885; tags `d3e6600` and `edge`, index `sha256:9c1ae5d7…`). Compressed size, the sum of the layer sizes in each platform's registry manifest, which is what a `docker pull` downloads:

| Platform | Compressed | of which the two binaries | GeoIP country database | distroless base and the rest |
| --- | --- | --- | --- | --- |
| linux/amd64 | 58,819,037 B (56.1 MiB) | 45,635,250 B | 3,999,793 B | 9,183,994 B |
| linux/arm64 | 56,265,280 B (53.7 MiB) | 43,285,819 B | 3,999,797 B | 8,979,664 B |

The uncompressed (on-disk) size is not recorded: the image config does not carry it, and it is not measured by pulling the image here.

**Assets**, at `main` `ef2be9e` (2026-11-30): bytes of each embedded file, and compressed at the highest levels (`gzip -9`, `brotli -q 11`). The server compresses at the library's default level (#674), so its bytes on the wire are somewhat larger (see "Transfer sizes" above); these are the floor. The scripts of `sdk/js` were measured again for 0.20, with the two modes (2026-12-29, D-297); the budget of `openlens.min.js` is 11,264 bytes gzipped.

| File | Served at | Raw | gzip -9 | Brotli -q 11 |
| --- | --- | --- | --- | --- |
| `crates/ui/assets/app.css` | `/assets/app.css` (hashed URL too) | 110,299 | 22,970 | 19,403 |
| `crates/ui/assets/copy.js` | dashboard script | 999 | 515 | 395 |
| `crates/ui/assets/password-toggle.js` | `/assets/password-toggle/<hash>.js` | 1,166 | 611 | 459 |
| `crates/ui/assets/tz.js` | dashboard script | 685 | 479 | 360 |
| `sdk/js/dist/openlens-player.min.js` | `/assets/player.js` (replay player) | 293,881 | 92,400 | 62,987 |
| `sdk/js/dist/openlens-player.min.css` | replay player CSS | 3,171 | 1,673 | 1,358 |
| `sdk/js/dist/openlens.min.js` | `/c.js` (every customer page) | 25,218 | 10,724 | 9,786 |
| `sdk/js/dist/openlens-replay.min.js` | `/r.js`, `/sdk/r/<hash>.js` (recorder) | 207,707 | 67,108 | 43,086 |
| `sdk/js/dist/openlens-survey.min.js` | `/s.js`, `/sdk/s/<hash>.js` (survey widget) | 2,720 | 1,298 | 1,047 |

The first-party dashboard scripts (rule 12) take 1,605 bytes gzipped together, against a budget of 2 kB each and 8 kB in all. `/c.js` serves `openlens.min.js` with `/r.js` and `/s.js` replaced by the hashed URLs (#675), a few bytes more.

To measure again: `IMAGE=ghcr.io/philippe-arnd/openlens:<tag> scripts/perf/asset-sizes.sh` prints both tables' numbers (gzip, brotli, and for the image `docker buildx` and `jq`; nothing is built or pulled). Leave `IMAGE` unset for the assets only.

## Board

| Data | Board (API, one vCPU) |
| --- | --- |
| 21 k events (demo app, planted patterns) | about 0.4 s (slowest query 41 ms) |
| 368 k events, with identities (2026-11-22) | about **0.8 s** (1.7 s before #159) |
| 2.2 M events, with identities | about **3.7 s** (6–7 s before #190), peak memory 800 MB |

### At scale, under a memory cap (#460, 2026-11-26)

The `scale` job of `perf.yml`, on GitHub's hosted runners (a quiet 4-vCPU machine), `main` at `3b0d8ec` (lot A of #442 and DataFusion 55). Realistic profile of `xtask bench-gen` (#443), 90 days, map pushed. The server is capped with a cgroup v2 `memory.max` (what a container limit does; the query budget follows it, D-033), left to finish its rollups, then the cold board is measured three times, each after a restart. [Run 45730285319](https://github.com/Philippe-arnd/OpenLens/actions/runs/45730285319).

| Events (people) | Cap | Cold board (3 runs) | Server CPU for it | Peak RSS | Data on disk |
| --- | --- | --- | --- | --- | --- |
| 1 M (5,420) | 1 GiB | 0.81 / 0.81 / 0.87 s | 3.2 s | 394–419 MB | 52 MB |
| 1 M (5,420) | 2 GiB | 1.25 / 1.25 / 1.26 s | 4.9 s | 381–387 MB | 52 MB |
| 2 M (11,037) | 1 GiB | 2.64 / 2.54 / 2.50 s | 9.8–10.2 s | 601–613 MB | 102 MB |
| 2 M (11,037) | 2 GiB | 1.82 / 1.86 / 1.85 s | 7.1–7.2 s | 609–627 MB | 102 MB |
| 4 M (22,230) | 1 GiB | 7.16 / 2.12 / 4.31 s | 8.1–13.5 s | 1,051–1,070 MB | 193 MB |
| 4 M (22,230) | 2 GiB | 3.19 / 3.21 / 3.23 s | 12.4–12.7 s | 1,046–1,070 MB | 193 MB |

Every board answered (HTTP 200); none ran out of memory. Memory grows by about 220 MB per million events in the window. At 4 M under 1 GiB the process works at its limit and the times scatter (the kernel reclaims file pages); with 2 GiB they are steady. On most rows the job's second request took about as long as the first, so it did not hit the board's cache; why is not established yet, and warm times are left out here.

**With identities:** `xtask bench` sends realistic visits since #159. A third of the users browse anonymously before logging in, `$identify` links that visit, and one event in seven comes from a visitor who never logs in. So the board pays for the `persons` and `person_aliases` joins like a real app does.

Until #502 the board took one in-memory snapshot of the 90-day projection, then filtered it for every query (#75): about 160 bytes per event (#190), up to 4 M rows, and the files above that. The figures above were measured with it. Since D-051 it keeps no copy: the people, sessions and releases blocks read the daily rollups for closed days (D-040, D-047), success events and Web Vitals are 30- and 7-day scans of their own events, and the other queries read their own window of days from the files. The `scale` job re-measures time and memory; the tables here are updated from its runs.

**Watch out for subqueries in `OR`.** DataFusion turns `x IN (SELECT …)` into a semi-join, but not when it sits in an `OR` with `NOT EXISTS (…)`. The "identified users" filter written that way cost 20× more: 0.7 s instead of 35 ms per query. A scalar-subquery variant was fast, but it sometimes returned rows out of `ORDER BY` order. The engine now decides in Rust, from the cached `persons` count, and writes either the plain `IN` or `TRUE`. To see what each query costs, run with `RUST_LOG=openlens_query=debug`.

## Event mix (#701, 2026-11-28)

What the stored events are made of, on the two apps that send their production events to the owner's instance (Journal and Kanban, from 2026-11-22 to 2026-11-28 10:41 UTC, `raw_events`, production). Both are small (1 to 6 users a day), so the browser numbers are a first look, not a profile; the server numbers do not depend on traffic.

**Browser events per active user-day** (an active user-day is one user with events on one UTC day):

| Event | Journal | Kanban | Kind |
| --- | --- | --- | --- |
| `$click` | 3.9 | 8.0 | interaction (kept) |
| `$vital` | 3.2 | 5.2 | distribution only |
| `$scroll` | 2.8 | 5.6 | distribution only |
| `$pageview` | 2.5 | 2.9 | interaction (kept) |
| `$identify` | 1.4 | 7.0 | sent on every page load, mostly unchanged |
| success and custom events | 1.6 | 4.2 | the signal |
| `$submit`, `$request_failed` | 0.6 | 1.7 | kept |
| total | 16 (225 events, 14 user-days) | 35 (346 events, 10 user-days) | |

**Server events per day**, whatever the traffic (Node SDK, stats window of 60 s on a host with disk to spare, D-091), extrapolated from the first 10 h 41 of 2026-11-28:

| Event | Journal | Kanban | What it held |
| --- | --- | --- | --- |
| `$runtime_stats` | ~1,440 | ~1,440 | one a minute, idle or not |
| `$request_stats` | ~1,490 | ~2,920 | mostly `/health` and `/api/health` probes |
| `$client_stats` | ~2,900 | — | one app calling `localhost` 6 times a minute and refused |

Server telemetry was about **99%** of the events stored on 2026-11-28 (2,598 server events against 28 browser events for Journal, 1,940 against 36 for Kanban).

**Targets** (what the lot A changes aim at):
- **Browser:** at most about **25 stored events per active user-day** on an app of the persona's size (tens of thousands of users), with the distribution-only events (`$vital`, `$scroll`, `$field`) capped by a daily budget (#702, D-107) and `$identify` sent only when something changed (#703).
- **Server:** an idle instance sends **a few hundred events a day** (runtime health every 10 minutes), then grows with the routes really used, never with health checks (#726, D-110).

To measure it again (MCP `sql` or `openlens-cli sql`):

```sql
SELECT event, count(*) AS n,
       count(DISTINCT distinct_id || CAST(date AS VARCHAR)) AS user_days
FROM raw_events
WHERE date >= DATE '2026-11-22' AND environment = 'production'
GROUP BY event ORDER BY n DESC
```
### Persona size (#706)

The target persona is a product manager whose app has tens of thousands of active users. `cargo xtask bench-gen <data-dir> --profile persona --map-out map.yaml` writes that app as it is stored **after** the event budget (D-107), over 90 days:

- **People:** 120,000 known users, each active on a share of days drawn from a Pareto law (α = 1.6) with a mean of about 25 %, so about **30,000 daily active users**. Six raw roles (as the realistic profile), plans free (80 %) and pro (20 %).
- **Browser events:** about **25 stored per active user-day**: one or two sessions a day, each opened by a page view, then clicks (about 25 % of the stored events), page views (12 %), success and custom events (15 %), `$submit` and `$request_failed` (5 %), feature uses and a few errors for the rest, and one `$identify` per active user-day (the SDK sends at most one a UTC day when nothing changed).
- **Distribution-only events, capped as the budget does:** `$vital`, `$scroll` and `$field` only on the user-days the budget draws, about 2,000 a day (share `min(1, 2000 / daily active users)`, so 1 in 15 here), each carrying the share as `$sample`. Clicks carry their position (`$x`, `$y`, `$vw`) only on those days.
- **Anonymous visitors:** one known user in three is first seen anonymous on the landing page (`/`, `/pricing`, `/signup`), and its first `$identify` links that visit with `$anon_distinct_id`; 120,000 more visitors never sign up (three times those signups).
- **Server telemetry** of one app server: `$request_stats` for 30 routes every 10 minutes (24 feature APIs and 6 others, a 5xx row in 3 % of windows) and `$runtime_stats` every 10 minutes, with a process start at each release (every 15 days).

It is deterministic. Its size is derived from these numbers, not chosen: about **68 M events** (about 67 M browser events of known users, 0.5 M of anonymous visitors, 0.4 M of server stats); bench-gen prints the exact count (`events`) and the population (`persona`) in its JSON. `--events N` scales the known users, and the visitors with them, to about `N` events (the server stats stay one server's; under about 8,000 known users the budget measures every session, so no `$sample`); without `--events` the profile is written at full size, and `--events 68000000` is the full size too. `--users` is ignored. `--anonymous 90` measures 90% of the people anonymously (D-295): the same activity under another id every day, with no `$identify`, role or plan (`anonymous` in `perf.yml`, for the weekly test and the `scale` job). `map.yaml` is the realistic profile's 24-feature, 3-role map, which the persona uses as well; with `--map-out` it is stored as the project's map before the rollups.

**Locally:** with the perf build (a debug build is far too slow at this size), `./target/perf/xtask bench-gen /tmp/olp --profile persona --map-out /tmp/olp-map.yaml`, then start the server on `/tmp/olp` as in "How to run" and time the board. The data dir takes several GB: delete it afterwards (`docs/development.md`).

**In CI:** the `scale` job of `perf.yml` (run by hand) with `scale_profile` set to `persona` and `scale_events` to `68000000` (or a smaller count for a scaled-down persona), and the caps to measure in `scale_memory`. The `scale_profile` input is in `perf.yml` since #742.

| Persona, 90 days, budget on, one node | Value |
| --- | --- |
| events (known users, active a day) | 67,690,012 (120,000 known users, about 30,000 active a day; 120,000 visitors) |
| generation and rollups | 775 s to write the 90 days, of which 170 s of rollups (perf build, 4 vCPU) |
| ingestion (`xtask bench`, events/s) | 96,100 events/s, capture p99 6.0 ms, 16.0 ms while boards are read (the run's `ingestion and board` job, standard bench data) |
| data on disk, total and per day | 4,152 MB, about 46 MB a day |
| default board | **never computed**, under either cap |
| wait before the default board's page said it failed (3 runs) | 39.9 / 47.4 / 46.2 s (2 GiB), 44.3 / 75.9 / 70.2 s (4 GiB) |
| `role=admin` board, asked for alone | failed after 92 s (2 GiB) and 82 s (4 GiB) |
| 4 role boards asked for at once | `guest` computed in 71 s and `owner` in 126 s (2 GiB), 98 s and 64 s (4 GiB); `member` and `viewer` failed under both caps |
| server CPU during the failed default board | 156–183 s (2 GiB), 174–297 s (4 GiB) |
| server peak memory, before the role boards | 1,833–1,902 MB (2 GiB), 1,574–1,859 MB (4 GiB) |

Measured on 2026-11-29, `main` at `b8af3ae` (v0.9.0 code), [run 46270121945](https://github.com/Philippe-arnd/OpenLens/actions/runs/46270121945), whose `server.log` (in the `scale-68000000-2G` and `scale-68000000-4G` artifacts) gives the reasons. **At this size the default board does not finish, so it has no compute time to compare with a target.** This section first gave the waits above as the board's times and said that every board had answered: the page answers HTTP 200 even when its board failed, since it streams, and the run's own warnings (*the board failed, see server.log*) were missed.

- **Why they fail:** nearly always because one query ran past the 15 s limit: 73 of the 75 failed boards logged under 2 GiB, and 34 of 36 under 4 GiB. The other two under each cap needed more memory than the query pool allows. Several boards that ended on the time limit had first run out of memory and been computed again alone (D-074).
- **Why the second request was no faster:** a failed board is not cached (D-071), so each request computed it again. This run says nothing about the cache.
- **Read the times with care:** the server was also trying the default board again in the background during part of the run (D-072), and the four role boards ran together. The server used nearly all of the 4 vCPU while it computed.

Making this size work is #1193's (D-265). Under 1 GiB it was first measured in December 2026, below.

### One small server, 17 M events (#1193, December 2026)

The weekly test's smallest size: a quarter of the persona app, about 7,500 active users a day (18.7 M events written), on **1 vCPU and 1 GB**, with 15 minutes of traffic at the rate of the full app (9 events/s) and a board open. Before and after the work of 0.19.1 (D-261 to D-268, D-275, D-276):

| 17 M events, 90 days, 1 vCPU / 1 GB | Target | Before | 0.19.1 |
| --- | --- | --- | --- |
| Events lost | 0 | 0 of 8,100 | 0 of 8,100 |
| Peak memory | ≤ 900 MB | 777 MB | 470 MB |
| Default board, opened | ≤ 1 s | failed after 32 s | 0.004 s |
| Retention page | ≤ 8 s | failed after 109 s | 7.9 s |
| Releases page | ≤ 8 s | 21.8 s | 1.4 s |
| Board filtered on a role | ≤ 15 s | 64.0 s | 9.1 s |
| Default board for a reader in Europe/Paris | none | failed after 82.6 s | 7.8 s |
| Board opened during the traffic (180 loads) | ≤ 1 s | 19 loads, all failed | p95 0.04 s, slowest 2.8 s |
| Age of the live numbers | ≤ 60 s | no board to show | p50 28 s, p95 54 s, oldest 72 s |
| Capture p99, board open | ≤ 50 ms | 14.7 ms | 4.8 ms |
| Processor, board open | ≤ 50 % | 99.9 % | 25.5 % |
| Daily tables on disk | | 146 MB | 157 MB |

*Before* is v0.19.0 with its first fixes (`d0203c9b`, [run 52410378736](https://github.com/Philippe-arnd/OpenLens/actions/runs/52410378736)); *0.19.1* is `bd1b5278`, before its last fixes ([run 52482075253](https://github.com/Philippe-arnd/OpenLens/actions/runs/52482075253)). One run each, and the second runner was about 1.5 times slower (57 s against 37 s to build the same daily tables), so the gain is larger than it reads. On a runner as fast as the first, an earlier commit of 0.19.1 answered the filtered board in 6.9 s ([run 52421603490](https://github.com/Philippe-arnd/OpenLens/actions/runs/52421603490)).

### One small server, 34 M and 68 M events (#1193, December 2026)

The same test on v0.19.1 (`42bd97dc`), at half the persona app and at its full size, one run each ([run 52519283826](https://github.com/Philippe-arnd/OpenLens/actions/runs/52519283826)). **0.19.1 holds neither size**: it stays up, loses nothing and answers fast, but misses two targets at 34 M and four at 68 M (in bold). The two sizes ran on two runners, so compare them with care.

| 90 days, 1 vCPU / 1 GB | Target | 34 M | 68 M |
| --- | --- | --- | --- |
| Active users a day | | 15,000 | 30,000 |
| Events lost | 0 | 0 of 8,100 | 0 of 8,100 |
| Peak memory | ≤ 900 MB | 665 MB | **964 MB** |
| Default board, opened | ≤ 1 s | 0.004 s | 0.004 s |
| Retention page | ≤ 8 s | **10.9 s** | **20.5 s** |
| Releases page | ≤ 8 s | 2.3 s | 3.6 s |
| Board filtered on a role | ≤ 15 s | 11.2 s | **16.0 s** |
| Default board for a reader in Europe/Paris | none | 10.3 s | 15.4 s |
| Board opened during the traffic (180 loads) | ≤ 1 s | p95 0.03 s, slowest 2.6 s | p95 0.03 s, slowest 2.8 s |
| Age of the live numbers | ≤ 60 s | p50 35 s, **p95 135 s**, oldest 180 s | p50 53 s, **p95 297 s**, oldest 342 s |
| Capture p99, board open | ≤ 50 ms | 11.7 ms | 11.7 ms |
| Processor, board open | ≤ 50 % | 25.8 % | 21.0 % |
| Daily tables on disk | | 310 MB | 587 MB |
| Data on disk, all | | 1.2 GB | 2.3 GB |

- **The age comes from one moment.** The open board was computed while another board and its parts were, on the only core: it took 33 s at 34 M and 66 s at 68 M, against 6 and 9 s on the median. It then rested four times as long (D-264), and nothing new showed meanwhile.
- **The memory peak at 68 M is reached during the traffic.** One part of the board was refused there for lack of query memory, in that same overlap. The pages asked one by one stay under 480 MB.
- **The retention page takes about twice the time for twice the events:** it reads in proportion to the history.

Before the work of 0.19.1, with 4 vCPU ([run 52401975450](https://github.com/Philippe-arnd/OpenLens/actions/runs/52401975450)), the default board never completed at 68 M under 1 GB, and three filtered boards took 64, 74 and 97 s.

### One small server with 0.20 (#1193, December 2026)

The same test on the last commit of 0.20 (`b2559448`), one run for each size ([run 52600465064](https://github.com/Philippe-arnd/OpenLens/actions/runs/52600465064)), beside 0.19.1 at its full size. **0.20 holds 34 M**, but for the capture time of that one run (see below). At 68 M it misses two targets where 0.19.1 missed four, with half the memory.

| 90 days, 1 vCPU / 1 GB | Target | 17 M | 34 M | 68 M | 68 M, 0.19.1 |
| --- | --- | --- | --- | --- | --- |
| Active users a day | | 7,500 | 15,000 | 30,000 | 30,000 |
| Events lost | 0 | 0 of 8,100 | 0 of 8,100 | 0 of 8,100 | 0 of 8,100 |
| Peak memory | ≤ 900 MB | 346 MB | 439 MB | 486 MB | **964 MB** |
| Default board, opened | ≤ 1 s | 0.003 s | 0.004 s | 0.006 s | 0.004 s |
| Retention page | ≤ 8 s | 1.3 s | 2.6 s | 5.2 s | **20.5 s** |
| Releases page | ≤ 8 s | 1.3 s | 2.8 s | 5.8 s | 3.6 s |
| Board filtered on a role | ≤ 15 s | 5.8 s | 12.0 s | **23.3 s** | **16.0 s** |
| Default board for a reader in Europe/Paris | none | 5.2 s | 11.4 s | 23.4 s | 15.4 s |
| Page of one feature | none | 13.9 s | 29.9 s | 57.5 s, one part missing | not measured |
| Board opened during the traffic (180 loads) | ≤ 1 s | p95 0.03 s, slowest 0.1 s | p95 0.03 s, slowest 0.2 s | p95 0.2 s, slowest 0.3 s | p95 0.03 s, slowest 2.8 s |
| Age of the live numbers | ≤ 60 s | p50 20 s, p95 31 s, oldest 39 s | p50 32 s, p95 55 s, oldest 71 s | p50 53 s, **p95 116 s**, oldest 141 s | p50 53 s, **p95 297 s**, oldest 342 s |
| Capture p99, board open | ≤ 50 ms | 4.0 ms | **202 ms** | 13.1 ms | 11.7 ms |
| Processor, board open | ≤ 50 % | 21.9 % | 22.8 % | 23.4 % | 21.0 % |
| Daily tables on disk | | 157 MB | 310 MB | 587 MB | 587 MB |

- **The filtered board is barely slower than before:** the runner of the 68 M job was the slow part. The 27 queries of that board that are word for word the same in both versions took 1.39 times as long as in the run of 0.19.1, and the whole board 1.45 times.
- **The live numbers** can still be two minutes old at 68 M: a board that takes long to compute rests four times as long (D-264).
- **Capture at 34 M:** more than one request in twenty took over 100 ms. The same program took 4 ms at 17 M in the same hour, on another machine, so the machine is the likely cause. The test did not say then how long the server waited for its disk; it does since 0.21.
- **The page of one feature** is measured since 0.20. Before its last fix it took 34.5 s at 17 M, and failed at 68 M.

**With the work of 0.21** (#1277, D-360), before the other changes of that version, one run for each column ([34 M](https://github.com/Philippe-arnd/OpenLens/actions/runs/52632298534), [68 M](https://github.com/Philippe-arnd/OpenLens/actions/runs/52645744995), [68 M across midnight UTC](https://github.com/Philippe-arnd/OpenLens/actions/runs/52638394238)). The first line says how long the queries that are the same in both versions took, against the run of 0.20 at that size: under 1, the machine was faster.

| 90 days, 1 vCPU / 1 GB | Target | 34 M | 68 M | 68 M, across midnight |
| --- | --- | --- | --- | --- |
| Same queries, against 0.20 | | 1.19 | 0.91 | 1.21 |
| Board filtered on a role | ≤ 15 s | 8.8 s | 13.5 s | **18.5 s** |
| Age of the live numbers | ≤ 60 s | p50 31 s, p95 51 s, oldest 78 s | p50 40 s, **p95 70 s**, oldest 110 s | p50 49 s, **p95 104 s**, oldest 144 s |
| Peak memory | ≤ 900 MB | 451 MB | 503 MB | **994 MB** |
| Releases page | ≤ 8 s | 3.6 s | 5.1 s | **16.6 s** |
| Capture p99, board open | ≤ 50 ms | 4.2 ms | 4.2 ms | 4.1 ms |
| Processor, board open | ≤ 50 % | 24.7 % | 25.4 % | 27.0 % |
| Time the server waited for the disk | none | 0 % | 0 % | 0 % |

- **At 68 M, one target is still missed:** the age of the live numbers, by ten seconds. The filtered board meets its own, with little to spare: a machine as slow as that of the third column would miss it.
- **Midnight UTC costs a large app more than the rest of the day.** The server read some pages from the events again, and made the daily tables of one more day. One of them, `person_day`, took the memory of the third column.

**Closing a day** had never been measured: the generator made the tables of every closed day. The test now leaves the last one to the server. At 68 M, a day of 750,000 events, on the whole of 0.21, before and after that table was counted another way ([before](https://github.com/Philippe-arnd/OpenLens/actions/runs/52654512309), [after](https://github.com/Philippe-arnd/OpenLens/actions/runs/52658796289)):

| The daily tables of one day | Before | After |
| --- | --- | --- |
| Peak memory of the server, `person_day` | **926 MB** | 240 MB |
| Peak memory of the server, all nine tables | **926 MB** | 277 MB |
| Time, `person_day` | 2.5 s | 0.25 s |

The second machine was about 1.3 times faster than the first, on the queries that both ran. Its disk was slow: one small write in a hundred took over 162 ms outside the server too, and one capture in a hundred over 142 ms. On the other machines the same probe reads 1.3 to 1.6 ms, and the capture about 4 ms.

The same app when 90 % of the people are measured anonymously, each with an id that changes every day ([run 52600477586](https://github.com/Philippe-arnd/OpenLens/actions/runs/52600477586)):

| 90 % anonymous, 1 vCPU / 1 GB | Target | 17 M | 68 M |
| --- | --- | --- | --- |
| Events lost | 0 | 0 of 8,100 | 0 of 8,100 |
| Peak memory | ≤ 900 MB | 418 MB | 518 MB |
| Retention page | ≤ 8 s | 1.1 s | 3.5 s |
| Releases page | ≤ 8 s | 2.3 s | **11.5 s** |
| Board filtered on a role | ≤ 15 s | 5.6 s | **16.0 s** |
| Default board for a reader in Europe/Paris | none | 3.2 s | 9.3 s |
| Page of one feature | none | 17.2 s | 63.9 s, one part missing |
| Age of the live numbers | ≤ 60 s | p50 19 s, p95 32 s, oldest 38 s | p50 41 s, **p95 66 s**, oldest 84 s |
| Capture p99, board open | ≤ 50 ms | 3.4 ms | 39.4 ms |
| Daily tables on disk | | 197 MB | 755 MB |

**With 0.22** (#1519), one run of each size, beside 0.21 ([17 M](https://github.com/Philippe-arnd/OpenLens/actions/runs/52768875034), its last commit; [68 M](https://github.com/Philippe-arnd/OpenLens/actions/runs/52764687707), a few commits earlier). At 17 M, 0.22 was measured with D-480 to D-483 ([run 52835825059](https://github.com/Philippe-arnd/OpenLens/actions/runs/52835825059)). At 68 M it was measured before D-483 and before the last changes of the Releases page ([run 52821782023](https://github.com/Philippe-arnd/OpenLens/actions/runs/52821782023)), and not since.

The machines differ. On the queries that both versions ran (median), the one of 0.22 took 0.81 times as long at 17 M, so it was faster, and 1.23 times as long at 68 M, so it was slower.

| 90 days, 1 vCPU / 1 GB | Target | 17 M, 0.21 | 17 M, 0.22 | 68 M, 0.21 | 68 M, 0.22 before D-483 |
| --- | --- | --- | --- | --- | --- |
| Open board, one computation (median) | none | 3.5 s | 0.99 s | 4.8 s | 2.1 s |
| Processor, board open | ≤ 50 % | 23.8 % | 10.1 % | 22.0 % | 21.1 % |
| Age of the live numbers | ≤ 60 s | p50 19 s, p95 31 s, oldest 59 s | p50 11 s, p95 17 s, oldest 44 s | p50 26 s, **p95 144 s**, oldest 189 s | p50 11 s, **p95 219 s**, oldest 264 s |
| Board opened during the traffic (180 loads) | ≤ 1 s | p95 0.05 s | p95 0.03 s, slowest 0.23 s | p95 0.04 s, slowest 0.8 s | **p95 2.2 s**, slowest 3.9 s |
| Board filtered on a role | ≤ 15 s | 10.2 s | 6.4 s | **27.4 s** | **32.9 s** |
| Releases page, its list | none | with the comparison | 2.1 s | with the comparison | 12.9 s |
| Releases page, compared | ≤ 8 s | **8.05 s** | 6.2 s | 6.1 s | **39.2 s** |
| Peak memory | ≤ 900 MB | 365 MB | 374 MB | 735 MB | 737 MB |

- **The board opens at once again at 17 M.** Before D-483 it had become light enough to be served for ten seconds only, while new data lands every 10 to 12 s, so some pages waited for the next one: p95 1.4 s at 17 M in run 52821782023. The 2.2 s at 68 M have the same cause.
- **The Releases page at 17 M** is compared in 6.2 s, for 8.05 s with 0.21. The faster machine alone would explain most of that: 8.05 s times 0.81 is 6.5 s. So the comparison is not shown to be faster; its list comes first, after 2.1 s. Before the last changes, on a machine about a third slower, it took 10.2 s.
- **The Releases page at 68 M** was much slower than with 0.21. About 5 s of the 12.9 s of its list went to the roles and the releases of a filter bar that shows the environments only; it no longer reads them. The time of the comparison includes the page that the test loaded again and again while it waited.
- **The age at 68 M comes from the start.** The first board of that reader took 65 s, so it rested for four minutes. After that the age stayed near its median.
- **Memory over every page**, at 4 M events under 1 GiB with 4 vCPU: 855 MB, for 929 MB with 0.21 ([run 52768889165](https://github.com/Philippe-arnd/OpenLens/actions/runs/52768889165)) and 912 MB on the first scheduled night ([run 52725348952](https://github.com/Philippe-arnd/OpenLens/actions/runs/52725348952)). The first two had the same processor. One run each.

## How to run

```sh
cargo build --profile perf -p openlens -p xtask
OPENLENS_DATA_DIR=/tmp/olb OPENLENS_ADDR=127.0.0.1:18740 OPENLENS_ADMIN_TOKEN=demo-admin-token-for-local-use-only taskset -c 0 ./target/perf/openlens &
KEY=$(curl -s -H "authorization: Bearer demo-admin-token-for-local-use-only" localhost:18740/api/projects | jq -r '.projects[0].key')
taskset -c 1-3 ./target/perf/xtask bench http://127.0.0.1:18740 "$KEY" 10 4 50   # secs, connections, batch
```

`xtask bench` prints JSON (events/s and latency percentiles), and exits non-zero if any request failed.

**Steady load and time to visible:** `--rate 200` paces the senders to 200 events/s in all (400 times the average of 4 M events in 90 days) instead of as fast as the server answers, and with `--with-board` each reader loads one page every 5 s, so the board is recomputed on fresh data instead of served from its cache. With `OPENLENS_BENCH_TOKEN` set to the admin token, it also sends one marker event after the warm-up and reports `visible_s` (until `/api/projects/PROJECT/sql` reads it: the WAL is flushed every 10 s) and `board_refreshed_s` (until `/api/projects/PROJECT/board` changes). These are the seconds a PM waits to see what users just did.

**At scale** (#321): `cargo xtask bench-gen <data-dir> [--events N] [--users N]` writes a large synthetic app straight into a data dir: 63 M events over 90 days and 200,000 people by default, in 4 roles, on 20 features, with a release every 15 days. It is deterministic, and it compacts each day at the end. Start the server on the dir and time the board. A debug build writes about 20,000 events/s, so use the perf build for the full size. The `scale` job of `perf.yml` (run by hand, input `scale_events`) does this on a GitHub runner: one job per event count, which generates the app once (or restores it from the Actions cache when the same count and profile were generated the same UTC day, `"cached": true`), then measures each cap of `scale_memory` in turn on a fresh copy, one artifact `scale-EVENTS-CAP` per cap. Its `scale.json` also records how long each wait for the server to go idle took (`idle_seconds`). The perf build is compiled once per run, by the `build` job.

**Realistic profile** (ARCH-10, #443): `cargo xtask bench-gen <data-dir> --events 2000000 --profile realistic --map-out map.yaml` writes what a real product's 90 days look like, for the range D-023 promises (1, 2 and 4 M events): about 160 events per user (12,500 users for 2 M), activity drawn from a Pareto law (α = 1.6) scaled to 20 % of days on average and clamped to 1–95 %, one session per active day (two in 30 % of cases) of Poisson(9) events 25 s apart, 80 % of paths in the session's feature (24 routes `/app/featN/:id`), a `$identify` with `$anon_distinct_id` as each user's first event, six raw roles with case variants, and a release every 15 days. `map.yaml` is the matching 24-feature, 3-role map: push it (`PUT /api/projects/default/feature-map`) before measuring the board. Running it in the `scale` job at 1, 2 and 4 M with the server capped at 1 GiB is a separate CI change.

**Rollups** (D-046): bench-gen then rolls up every closed day with the server's own functions (`days_rolled` and `rollup_seconds` in its output), so the board reads `person_day` and `session_day` for the closed days, as on a server that has run for weeks. With `--map-out` the map is stored as the project's map (version 1) first, so the rollups carry the version the board expects, and pushing the same file again keeps it. `--no-rollups` leaves the rolling to the server's background pass (7 days per 10 minutes), as before.

Measured on 2026-11-24 (perf build, `ubuntu-latest`, 4 vCPU and not pinned, so one vCPU is slower; run 45362175892):

| 63 M events, 200,000 people, 90 days | |
|---|---|
| generation and compaction | 377 s |
| data dir | 2,955 MB (about 47 bytes per event: the synthetic properties compress worse than real traffic) |
| board, first load | 22.0 s |
| board, second load | 12.1 s |
| board with a role filter, first load | 15.2 s |
| server peak memory | 2,590 MB |

At this size the 90-day window was 16 times the snapshot cap of the time (4 M rows), so every board query read the Parquet files: this was the slow path, not the snapshot (D-023). The snapshot is gone since D-051, and these numbers predate the rollups; the `scale` job measures them again.

**Every night** (#314, #1183): `perf.yml` compares `main` with the last stable release. Hosted runners do not all have the same processor: one commit read 99,000 events/s on one night and 170,000 on another. So both run on the same machine, in the same perf build, one at a time: release, `main`, release, `main`, release, `main`. Each of the six turns starts on a fresh copy of the demo data, and has 20 s of ingestion, then 20 s with `--with-board`. A value is the median of three turns. The same night runs the `scale` job at 4 M events (realistic profile, 1 GiB cap), which then loads every page of the project twice.

`scripts/perf/nightly_report.py` writes the summary of the run:

| Part | What it does |
| --- | --- |
| **Alarms** | The levels of [Footprint targets](#footprint-targets-d-097). A failed request, or a value that is missing, fails the run at once. The others fail it when the run before on `main` missed the same level: one night alone says as much about the machine as about the code (#896). An alarm opens one issue, or comments on the open one |
| **Beside the last release** | The two medians and their difference. It warns when `main` takes in 10 % fewer events, or serves 15 % fewer pages. It never fails (D-318) |
| **The last runs on main** | One line per run, with its processor. Nothing is concluded from one night to another |
| **The ten slowest pages** | Of the project at 4 M events, one cold and one warm load each. No level is set for a time; the memory of the server that shows them warns above the promise |

`perf.json` keeps every turn, the two p99.9 included, and the model of the processor. Its `series` changes when the load or the method does, and two series are not compared. Series 2 started on 2026-12-29: one event in 25 of the load is an `$error`, so the masking of secrets is timed too.

**How much the machine alone changes:** `gh workflow run perf.yml --ref main -f same_binary=true` runs `main` on both sides. The levels of 10 % and 15 % come from the spread between nights on the same kind of runner. Seven such runs confirm or correct them, and the summary keeps the count. The first one differed by 0.3 % for ingestion and 1.6 % for the pages served, but by 13 % and 16 % for the two capture p99, which is why these have no level here.

**Every week** (#1194): `perf.yml` looks for the largest app one small server holds (#1193): not how many events a second it takes in, but how large an app it serves all day, boards included. Each size (17, 34 and 68 M events over 90 days, `persona` profile) has its own job, with the server alone in a cgroup of **1 vCPU and 1 GB** (`cpu.max` and `memory.max`, as a container limit). `scripts/perf/small_server.py` takes it through a server's day:

1. its start-up work;
2. the pages people open, once each: the default board, Retention, Releases, a board filtered on a role, the default board of a reader in Europe/Paris, then the page of a feature;
3. 15 minutes of traffic at 9 events/s, the rate of 750,000 events a day, with the board of that reader open and loaded again every 5 s.

A server that dies is started again for the next step, as a container is, and the summary says when it died.

The summary starts with one line, the largest size held: it meets every target of #1193, and so does every smaller size. Then come each size beside its targets, the bytes of each daily table, and the bytes on disk per event and per column (`cargo xtask disk-use DATA_DIR`, which reads the Parquet footers and counts apart the copy an upgrade keeps). It warns and never fails on a missed target. Read it over several weeks, never on one run: the runners are shared.

| Number | How it is measured |
| --- | --- |
| Events lost | Events sent during the traffic that a query does not find within two minutes |
| Peak memory | The most resident memory of the server, from its start to the end |
| Age of the live numbers | Each time the open board is shown, the time since the last flush its numbers include, from the server's log |
| Processor | The cgroup's `cpu.stat` over the traffic; 100 % is the whole vCPU |
| Disk, during the traffic | The share of the time in which the server waited for it (the cgroup's `io.pressure`), the writes of half a second or more in the server's log, and how long the machine takes to sync one write of 4 KB a second, made outside the server. No target: when the capture is slow and these are too, the machine is the cause |

By hand, on any branch: `gh workflow run perf.yml --ref BRANCH -f small_server=68000000` (one size, or several separated by commas), which runs nothing of the nightly. `-f steady_minutes=2` is only for checking the test itself.

**Ingestion while the dashboard is read** (#344): add `--with-board PROJECT` to compute that project's board in a loop on two more connections. Give it a session in `OPENLENS_BENCH_COOKIE` (for example `ol_session=…`, from the `set-cookie` of `curl -i -XPOST $URL/login -d token=$TOKEN`). The JSON gains a `board` entry (pages computed, p50 and max in microseconds), and the bench warns when the capture p99 goes above 50 ms. Delete the data dir and the `perf` build afterwards: see the disk rule in `docs/development.md`.
