# Architecture

One process. The server takes events over HTTP, appends them to a write-ahead log, flushes them into compressed Parquet files, and answers queries with DataFusion. SQLite holds the metadata: projects, keys, people with their role and plan history, flags, feature maps, findings, alert rules. The same binary renders the dashboard as HTML (maud) with SVG charts. Every page works without JavaScript, apart from the replay player; a few small first-party scripts add comfort (D-136).

```
browser SDK (@openlens-obs/web, /c.js)          agents (openlens-cli, MCP)
   │ POST /capture  GET /flags  POST /r (replay)        │ HTTP API + API token
   ▼                                                    ▼
┌──────────────────────────── openlens (one binary) ─────────────────────────────┐
│ server (axum) ──► engine (board, KPIs, findings) ──► query (DataFusion)        │
│   │ capture · api · dashboard      │                    │                       │
│   │                                ├─ featuremap (roles, features, lint)        │
│   │                                ├─ flags · replay · errors (source maps)     │
│   ▼                                ▼                    ▼                       │
│ ui (maud, HTML)               meta (SQLite)      storage: WAL → Parquet (zstd)  │
└────────────────────────────────────────────────────────────────────────────────┘
                     one data dir: events/ wal/ replay/ sourcemaps/ meta.db
```

## Layers

A crate depends only on crates in strictly lower layers. `cargo xtask layers` enforces this, using `xtask/src/layers.rs`.

| Layer | Crates | Role |
| --- | --- | --- |
| L0 | `event`, `sqlgen` | Event schema, ids, validation of hostile input; the one place SQL values are bound or quoted (D-027) |
| L1 | `storage`, `meta` | WAL, Parquet segments, compaction, retention; SQLite metadata |
| L2 | `query`, `flags`, `replay`, `errors`, `featuremap` | Feature logic, each independent of the others |
| L3 | `engine`, `mcp` | The commands: the only API the upper layers use; the agent protocol |
| L4 | `ui`, `agentkit` | HTML rendering; the MCP tools and the feature map lint |
| L5 | `server` | HTTP: capture, API, dashboard |
| L6 | `apps/openlens`, `apps/openlens-cli` | Binaries |

`testkit` holds test helpers, for dev-dependencies only.

## Data model

- **Event**: `uuid`, `event` (name), `timestamp`, `received_at`, `distinct_id`, `session_id`. Promoted columns: `url`, `path`, `feature`, `role` (raw), `account`, `plan`, `environment`, `release`. Everything else stays in `properties` (JSON); `$vital` facts are also written as typed `vital_*` columns (D-037), and error, acquisition and friction facts as `error_*`, `acq_*`, `vital_rating` and `click_rage` (D-039). The `project` and `date` columns come from the partition directories.
- **Person**: `distinct_id` → properties, including `role`, `account` and `plan`, stored in SQLite and joined at query time. Person properties are also copied onto each event at capture time, so role breakdowns need no join.
- **Feature map**: pushed from the app repo (`openlens.features.yaml`) and stored, versioned, in SQLite. Features and canonical roles are resolved at query time, so editing the map re-labels history without rewriting any event. The daily rollups that hold features are made again in the background (D-271).

## Storage

- **Events:** `<root>/events/project=<p>/date=<yyyy-mm-dd>/<segment>.parquet`, one folder per day. A closed day compacts to one file; the current day compacts once it holds more than 24 segments. While a new file replaces others, `.<id>.replaces` lists them and readers leave them out (D-305).
- **Rollups of closed days** (D-025): `<root>/rollups/v1/project=<p>/date=<d>/`, in nine tables. `person_q` and `metric_q` hold one row per person or per metric and 15-minute bucket, `click_q`, `label_q` and `scroll_q` are per page (D-028), and `person_day`, `session_day`, `session_feature_day` and `success_day` are per person or session (D-038, D-041, D-054, D-062). A day is rolled up once it has been over for a full day, one table at a time: a reader takes a day from a table that has it, and from the events otherwise (D-040, D-261). No page reads the first five: they are for SQL queries, and a pass makes them last (D-349). The last four depend on the feature map: after a change of the map they are made again, the newest days first, and a reader takes the events until then (D-271). Events that come later still reach the tables: once a day at most for those of an SDK that was offline, while the days of an import are read from their events until they are rolled up again (D-272). Rollups outlive their events (D-026), so they are in backups. The board reads closed days from them.
- **Write-ahead log:** fsynced per batch. On restart, unflushed segments are replayed. One server per data directory: it holds a lock on `<root>/openlens.lock` while it runs (D-284).
- **Replays:** one zstd file per chunk, `<root>/replay/project=<p>/<session>/<seq>.zst`, plus `info.json` (owner, start). A session is capped at 32 MB compressed, and at most 256 MB of its text is read.
- **Source maps:** `<root>/sourcemaps/project=<p>/release=<r>/<bundle>.map`, uploaded by `openlens-cli sourcemaps`.
- **Retention is fixed** (D-015): events 400 days, recordings 30 days after their last activity.
- **The data directory is the source of truth,** and the one thing to back up (`openlens backup`). S3 can hold a copy of closed days and a daily metadata snapshot (D-016). With the opt-in cold tier, days older than 120 days live on S3 only (D-031, D-032).

## Why no separate database or queue

The target is one server with 1 vCPU and 1 GB, run by one person. Parquet and DataFusion give columnar scans in the same process, so there is one thing to back up and one to upgrade. If scale demands it later, the storage layer is where another backend would go.
