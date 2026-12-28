//! The API contract (#312): every `/api` route with its method, a summary
//! and the token scope it needs, served as OpenAPI 3.1 at
//! `/api/openapi.json` (and `/api/v1/openapi.json`). A test checks the
//! table against the routes in the source, both ways.
//!
//! `/api/v1/...` is the versioned prefix; `/api/...` stays as an alias.

use axum::Json;
use serde_json::{Map, Value, json};

/// `(method, path, scope, summary)` of every API route.
pub(crate) const ROUTES: &[(&str, &str, &str, &str)] = &[
    (
        "GET",
        "/api/projects",
        "read",
        "List projects and their capture keys.",
    ),
    (
        "POST",
        "/api/projects",
        "admin",
        "Create a project; returns its key and snippet.",
    ),
    (
        "PATCH",
        "/api/projects/{project}",
        "admin",
        "Change a project's environment settings (host rules, aliases, hidden environments, checks per environment). A new `environment_rule` also re-labels its host's events of the last 30 days (returned as `relabel`) unless `relabel` is false.",
    ),
    (
        "GET",
        "/api/projects/{project}/environments",
        "read",
        "Hosts per environment, host rules, unclassified hosts, aliases, hidden environments and checks per environment.",
    ),
    (
        "POST",
        "/api/projects/{project}/environments",
        "admin",
        "Re-label a host's past events (`host`, `days` up to 90, `dry_run`) with the current host rules; returns the moves per old and new environment.",
    ),
    (
        "POST",
        "/api/projects/{project}/environments/allow",
        "admin",
        "Preview a host allow-list (`hosts`, exact or `*.suffix`, at most 50; empty turns it off) over the last 24 h: the hosts outside it and their events. With `confirm: true` the list is saved; it drops other hosts' events only while a listed host has sent events in the last 7 days.",
    ),
    (
        "GET",
        "/api/projects/{project}/vitals",
        "read",
        "Web Vitals at p75 with thresholds, worst pages, likely cause and ranked actions.",
    ),
    (
        "DELETE",
        "/api/projects/{project}",
        "admin",
        "Delete a project and all its data (`?confirm=`).",
    ),
    (
        "POST",
        "/api/projects/{project}/sql",
        "read",
        "Run read-only SQL on `events`.",
    ),
    (
        "GET",
        "/api/projects/{project}/board",
        "read",
        "The Focus board as JSON: its period blocks over the last 7 days, against the 7 days before, with `window.releases_in_window` the releases that went out in them, each rate's 95% range in `<rate>_range`, and `capture_coverage` the share of the pages served that a browser reported (unknown, with `why`, without a server SDK) (`window=fixed`: the fixed 7-, 14- and 30-day windows). A date range or past release (`from`/`to`, `since`) reading more than 30 days of events answers 409 with its `estimate` until asked with `confirm=1`.",
    ),
    (
        "GET",
        "/api/projects/{project}/board/estimate",
        "read",
        "What the board's window would read, with the board's parameters: days from the daily rollups and from the events, bytes, rows, a rough time, and whether it needs `confirm=1` (`null` for the fixed windows).",
    ),
    (
        "POST",
        "/api/projects/{project}/board/jobs",
        "read",
        "Compute the board in the background, with the board's parameters in the query (`from`/`to`, `since`, filters): 202 with the job's `id` and `url`. 429 when the caller already has a job queued or running (its id in `job`) or the server runs as many as it takes (2 at once, 8 queued or running). A job is its starter's alone and kept an hour once finished.",
    ),
    (
        "GET",
        "/api/projects/{project}/board/jobs/{job}",
        "read",
        "A board job: `state` (queued, running, done, failed, cancelled), `progress` (0 to 1; while running, the time spent against the estimate), `elapsed_secs`, `estimate_secs`, `error`, and once done the `board` (as `GET …/board` answers it) and its `revenue`. 404 for another caller's job.",
    ),
    (
        "DELETE",
        "/api/projects/{project}/board/jobs/{job}",
        "read",
        "Cancel a board job: its queries stop. A finished job is left as it is. Answers the job.",
    ),
    (
        "GET",
        "/api/projects/{project}/errors",
        "read",
        "Error groups, each with its origin (`server`: raised on a server) and, for a server group, the browser sessions linked to it (`linked`, with `replay` when a recording exists). `origin=browser` or `origin=server` keeps one origin.",
    ),
    (
        "GET",
        "/api/projects/{project}/breakdown",
        "read",
        "Users (identified people), all visitors (`all_visitors`: anonymous ones included), sessions and events by one dimension.",
    ),
    (
        "GET",
        "/api/projects/{project}/insights",
        "read",
        "The project's audience (`solo`: 2 identified users at most over 30 days, or `normal`), the board's insights, paths to value, readiness (null when solo) and role gaps, with the board's parameters.",
    ),
    (
        "GET",
        "/api/projects/{project}/kpi-report",
        "read",
        "The board's KPIs trimmed for an agent (users, sessions, vitals, the top features, roles and releases, plans when the map declares them), each rate with its 95% range (`<rate>_range`: `low`, `high`), and `capture_coverage` (the share of the pages served that a browser reported), with the board's parameters; `by` adds the breakdown by one dimension.",
    ),
    (
        "GET",
        "/api/projects/{project}/people/{distinct_id}",
        "read",
        "One person's profile and recent events.",
    ),
    (
        "DELETE",
        "/api/projects/{project}/people/{who}/forget",
        "admin",
        "Erase a person everywhere.",
    ),
    (
        "GET",
        "/api/projects/{project}/feature-map",
        "read",
        "The feature map in force.",
    ),
    (
        "PUT",
        "/api/projects/{project}/feature-map",
        "write",
        "Save a new feature map version.",
    ),
    (
        "GET",
        "/api/projects/{project}/feature-map/health",
        "read",
        "Map health: score and defects, each with a YAML fix, and the events the map declares with what arrived in 30 days (`declared_events`).",
    ),
    (
        "GET",
        "/api/projects/{project}/feature-map/relations",
        "read",
        "Relations inferred between features from 30 days of sessions: lift, which comes first, leads to value (lift and leads to value null with a `solo` audience). `feature` keeps the relations of one feature.",
    ),
    (
        "GET",
        "/api/projects/{project}/feature-map/overview",
        "read",
        "Map health's score, coverage, features, areas and adoption ladder, each rate with its 95% range (`<rate>_range`), without the findings.",
    ),
    (
        "GET",
        "/api/projects/{project}/feature-map/suggestions",
        "read",
        "The map changes map health suggests (its findings with a fix), each with its evidence and patch; `limit` from 1 to 50 (default 10).",
    ),
    (
        "GET",
        "/api/projects/{project}/feature-map/versions",
        "read",
        "Saved versions of the map.",
    ),
    (
        "POST",
        "/api/feature-map/validate",
        "read",
        "Check a feature map without saving it.",
    ),
    (
        "GET",
        "/api/projects/{project}/tickets",
        "read",
        "The issues recorded for findings, with their measured outcome, and the learning log.",
    ),
    (
        "GET",
        "/api/projects/{project}/tickets/draft",
        "read",
        "The ticket for a finding (`kind`, `subject`, optional `flag`), in Markdown, for an agent to file with its own tools. OpenLens posts nothing.",
    ),
    (
        "POST",
        "/api/projects/{project}/tickets",
        "write",
        "Record the issue an agent filed for a finding (`kind`, `subject`, `url`, optional `number`, `flag`, `closed`), so OpenLens measures its effect. OpenLens opens no issue.",
    ),
    (
        "GET",
        "/api/projects/{project}/next-actions",
        "read",
        "Next actions: findings ranked by impact × confidence, each with its state (new, proposed, approved, shipped, learned); `state` keeps one state.",
    ),
    (
        "POST",
        "/api/projects/{project}/next-actions/{action}/propose",
        "read",
        "Propose to work on a next action (`note`): its ticket is drafted and kept, nothing is posted. A person approves it on the Next actions page.",
    ),
    (
        "GET",
        "/api/projects/{project}/approvals",
        "admin",
        "Approval requests waiting for an instance admin, oldest first (#804), and `approve_at`, the page where they are approved. Refused to a project-limited token.",
    ),
    (
        "POST",
        "/api/projects/{project}/approvals",
        "write",
        "File an approval request (`command`, `input`, `why`): one prepared command (`status_page.set`, `instance_status_page.set`, `alert_channels.add` without key or headers, `announcements.send`, `mood.set`), checked now, run when an instance admin approves it on the project's Setup progress page. Secrets are refused.",
    ),
    (
        "POST",
        "/api/projects/{project}/import",
        "write",
        "Import past events (JSON lines).",
    ),
    (
        "GET",
        "/api/projects/{project}/export",
        "read",
        "Export one day as JSON lines (`?date=`).",
    ),
    (
        "GET",
        "/api/projects/{project}/flows",
        "read",
        "Feature flows.",
    ),
    (
        "GET",
        "/api/projects/{project}/status",
        "read",
        "Up, down, under maintenance, unknown or off; open incidents and maintenance windows running or within 7 days; production's `availability` (as `uptime/report`).",
    ),
    (
        "GET",
        "/api/projects/{project}/churn",
        "read",
        "Churn report and people at risk.",
    ),
    (
        "GET",
        "/api/projects/{project}/goals",
        "read",
        "Goals and their progress.",
    ),
    (
        "POST",
        "/api/projects/{project}/goals",
        "write",
        "Set or remove a goal.",
    ),
    (
        "GET",
        "/api/projects/{project}/releases",
        "read",
        "Releases per environment over 90 days (`env` for one): state (rolling out, live, superseded, rolled back; failed or deploying for a deploy with no traffic) from the share of daily visitors (logged in or not, without the team unless nobody else came), first and last seen, users (identified people, as the verdict counts them), `all_visitors`, time in staging, deploy time and last deploy status; the deploys the deploy hook recorded; when the hook was set up.",
    ),
    (
        "GET",
        "/api/projects/{project}/releases/{release}/report",
        "read",
        "One release (`env`: its environment, production by default) compared with the release before it: the verdict (healthy, regressed, inconclusive, regressed_low_confidence or no_regression_seen_low_confidence; none until 30 sessions and 8 identified users or 24 h, unless a low-confidence regression shows first; with a `solo` audience, 30 sessions per side and no user minimum) and its reasons, both releases' numbers, and every check (sessions with errors, bounce, tasks, new error groups, Web Vitals, features with a success event, goals and guardrails).",
    ),
    (
        "POST",
        "/api/projects/{project}/releases",
        "write",
        "Record a release from the deploy step (`{release, commit?, from?, environment?, first_commit_at?, dry_run?}`; `openlens-cli release`): a succeeded deploy with its commit range, from `from` or the environment's previous deployed commit to `commit`. Idempotent: the same commit recorded again in the same environment adds nothing and answers `duplicate: true` with the stored release.",
    ),
    (
        "POST",
        "/api/projects/{project}/impact",
        "read",
        "The impact of a change before its merge (`{paths, environment?}`; `openlens-cli impact`, #1089): the features its files touch, found through the map's `paths`; the people, accounts and revenue behind them over 30 days, each counted once; and `guardrails`, the measures to read first once it ships, each with its value now, its sample, the 95% interval of a share and the map's target. `state`: touched, no_feature, no_paths or no_map. `markdown` says the same, for the app's CI to post on the pull request. Numbers, never a verdict; no person or account is named. Up to 3,000 files; those past it are in `skipped`.",
    ),
    (
        "PUT",
        "/api/projects/{project}/impact/{commit}",
        "write",
        "Record the impact of a change (`{paths, environment?}`) against the commit that ships it (7 to 64 hex digits); `openlens-cli release` does it from the deploy step. The release recorded with that commit then lists the guardrails first, in `armed`. The server reads the numbers itself. Recorded once per commit and environment: a second call answers `duplicate: true` with the first one, whose values are from before the release. The last 200 are kept, for 90 days.",
    ),
    (
        "GET",
        "/api/projects/{project}/delivery",
        "read",
        "Delivery metrics per environment over `days` (1 to 90, default 90; `env` for one): deploy frequency (succeeded deploys from the deploy hook, else releases reaching live), lead time from first commit to live (unknown until a commit range is recorded), change failure rate (failed or rolled-back deploys and releases, and regressed verdicts) and time to restore, as medians in seconds.",
    ),
    (
        "GET",
        "/api/projects/{project}/routes",
        "read",
        "Server routes of one environment (`env`, production by default) over `days` (1 to 90, default 7), from the server SDKs' route stats: per method and route template, requests, 5xx count and share, p50 and p95 in ms (upper bounds of the duration histogram), the largest duration, the feature whose key action the route is (`server:` in the feature map), the p95 of each of the last ten days (from that day's merged histograms), how the route moved from the release before to the latest one, and its exemplars (`slowest`: the slowest request of the period; `first_5xx`: the first answered 5xx; each with ms, time, status, and when known trace id and session id, with `replay` true when that session's recording is kept). Key actions come first, then the routes that got worse, then the largest change; the totals and the counts of worse routes and key actions come with the list.",
    ),
    (
        "GET",
        "/api/projects/{project}/runtime",
        "read",
        "Runtime health per release of one environment (`env`, production by default), from the Node SDK's runtime stats, newest first: process starts and restarts, restarts per day, the largest RSS and heap used (bytes), event-loop delay p50 and p99 (ms), and next to the release before the RSS growth and the restarts check (the only one judged in the verdict).",
    ),
    (
        "GET",
        "/api/projects/{project}/dependencies",
        "read",
        "Outgoing dependencies of one environment (`env`, production by default) over `days` (1 to 90, default 7), from `http.client.request.duration` (the Node SDK's `captureOutgoing()` or OTLP): per external host (`server.address`, never a path), calls, failed calls (5xx or no response) and their share, calls without a response, p95 in ms (upper bound of the duration histogram), the largest duration, and how the host moved from the release before to the latest one (fails more, slower). Shown, never judged: a dependency never changes a release verdict. The hosts that fail more come first, then those that got slower, each by the largest change, then the most called.",
    ),
    (
        "GET",
        "/api/projects/{project}/accounts",
        "read",
        "Account health when the app sends `account`, over the last 30 days in one environment (`env`, production by default): per account its known users, active users and their share (and the share over the 30 days before), the weekly return of its users, churned users, each share with its 95% range (`<share>_range`), its plan (the one most of its users have) and its state (`healthy`, `at_risk`: the active share fell by a third or more or 25% of its users churned, `inactive`: no active user for 14 days). At risk first, then inactive, then healthy; `state` keeps one state, `limit` (1 to 500, default 50) caps the list. Accounts with fewer than 3 known users are only counted, together, under `small`. When the app sends invitations or `seats`: `team` per account (invitations sent and accepted, seats used and paid, members who reached a success event, days to 3 members) and the app's `invitations` (#1103).",
    ),
    (
        "GET",
        "/api/projects/{project}/feedback",
        "read",
        "What users said (`$feedback`, and the mood check's texts after Not great) over `days` (1 to 90, default 30) in one environment (`env`, production by default), for one `feature` key or all: the count, feedbacks per rating 1 to 5, without a rating, the mean rating, per feature, `not_great`, the latest texts (newest first, `limit` 1 to 200, default 20) with their rating, date, feature, how it was found (`found`: `named`, `page` or `words`), `source` and who sent them, `recorded` (what agents recorded, second-hand: in no other count or mean), and `groups`: every feature's counts and latest texts, the texts without a feature last, with its `themes` while a project admin has them on (#1127), each with its people's `behaviour` against the feature's other users (#1128). Texts are removed after 90 days; the ratings stay.",
    ),
    (
        "GET",
        "/api/projects/{project}/searches",
        "read",
        "Searches with no result and help asked for (#1104) over `days` (1 to 90, default 30) in one environment (`env`, production by default), for one `feature` key or all. `searches` counts the `$search` events (`openlens.search(query, { results })`), `no_result` those that found nothing and `people` who made them; `help` counts the clicks on an element marked `data-openlens-help` or on a link the map lists under `help`. `places` gives them by page and feature, the most first (20 at most); `top` the texts searched most with no result (`limit` 1 to 200, default 20; `texts` says whether they are included), personal data removed after 90 days.",
    ),
    (
        "GET",
        "/api/projects/{project}/ai-outcomes",
        "read",
        "What becomes of the answers of each AI feature (#1101), from the `$ai_outcome` events the app sends, over `days` (1 to 90, default 30) in one environment (`env`, production by default), for one `feature` key or all. Per feature: `rates` (accepted, edited, rejected, retried and abandoned over the answers with an outcome, and `success`, its success event following in the same session), each with `count`, `of`, `share` and its 95 % range (`low`, `high`); the same per prompt version and per model, the newest first; and `comparisons`, the newest against the one before, with each `difference` and its range. Numbers only, no verdict. The events never hold a prompt or an answer.",
    ),
    (
        "POST",
        "/api/projects/{project}/feedback",
        "write",
        "Record what someone heard (`feedback.record`): `text` (no names or contact details), `source` (`conversation`, `email` or `support`), optional `feature` (a key of the map), `rating` (1 to 5) and `distinct_id` (the person, when known: then erased with them; refused for an erased person). Stored as a recorded feedback: listed by `feedback` with its source, never counted as the person's activity, its rating in no mean; the text is removed after 90 days.",
    ),
    (
        "POST",
        "/api/projects/{project}/deploy-hook",
        "write",
        "Make or rotate the project's deploy hook URL (`/hooks/deploy/<secret>`, shown in this response only; the previous URL stops working). The hook takes Coolify, Vercel, Netlify, Render, GitHub deployment_status, Argo CD, Flux and Fly notifications, or `{status, release?, commit?, environment?, at?}`.",
    ),
    (
        "GET",
        "/api/projects/{project}/timeline",
        "read",
        "Releases, map changes and notes.",
    ),
    (
        "POST",
        "/api/projects/{project}/timeline",
        "write",
        "Add a timeline note.",
    ),
    (
        "GET",
        "/api/projects/{project}/flags",
        "read",
        "Feature flags.",
    ),
    (
        "PUT",
        "/api/projects/{project}/flags/{key}",
        "write",
        "Create or change a flag.",
    ),
    (
        "DELETE",
        "/api/projects/{project}/flags/{key}",
        "write",
        "Delete a flag.",
    ),
    (
        "PATCH",
        "/api/projects/{project}/flags/{key}",
        "write",
        "Change the given fields of an existing flag (`enabled`, `rollout` 0-100, `description`, `roles`, `accounts`, `rules`); every field left out keeps its value.",
    ),
    (
        "DELETE",
        "/api/projects/{project}/goals/{goal}",
        "write",
        "Remove a goal.",
    ),
    (
        "POST",
        "/api/projects/{project}/objectives",
        "write",
        "Set an objective: `title`, one to three existing goal ids as key results (`goals`), and the last day of its period (`end`, YYYY-MM-DD, within a year).",
    ),
    (
        "DELETE",
        "/api/projects/{project}/objectives/{objective}",
        "write",
        "Remove an objective.",
    ),
    (
        "GET",
        "/api/projects/{project}/uptime",
        "read",
        "Status, availability over a day and a week (planned maintenance left out, and how long), response times, maintenance windows, incidents of 30 days and the last checks.",
    ),
    (
        "GET",
        "/api/projects/{project}/maintenance",
        "read",
        "Planned maintenance windows: planned, running and ended within 30 days (`windows`).",
    ),
    (
        "POST",
        "/api/projects/{project}/maintenance",
        "write",
        "Schedule a maintenance window: `start` (now, RFC 3339 or YYYY-MM-DD HH:MM in `?tz=`, else UTC; default now), `end` or `minutes` (at most 3 days), `components` (production, the default, and/or environments), `text`, `announce` (once on the alert channels). Its incidents are not announced and its time is not counted in availability.",
    ),
    (
        "POST",
        "/api/projects/{project}/maintenance/{window}/extend",
        "write",
        "Extend a planned or running window: a new `end`, or `minutes` added to its end.",
    ),
    (
        "POST",
        "/api/projects/{project}/maintenance/{window}/end",
        "write",
        "End a running window now; incidents still failing are announced from then.",
    ),
    (
        "DELETE",
        "/api/projects/{project}/maintenance/{window}",
        "write",
        "Cancel a window that has not started.",
    ),
    (
        "GET",
        "/api/projects/{project}/uptime/days",
        "read",
        "Uptime history, one row per UTC day (`uptime.days`): `from` and `to` (YYYY-MM-DD, at most 400 days; default the last 90), `env` (default production). Per day: state (up, partial, down, none), availability, seconds up and measured, checks, failed checks, down incidents, p50/p95/max response time.",
    ),
    (
        "GET",
        "/api/projects/{project}/incidents",
        "read",
        "Every incident, newest first, page by page (`uptime.incidents`): `limit` (1 to 100, default 50) and `before` (the previous page's `next`).",
    ),
    (
        "GET",
        "/api/projects/{project}/uptime/report",
        "read",
        "Availability (`uptime.report`) of `env` (default production) over 24h, 7d, 30d, 90d, this month, last month (in `?tz=`, else UTC) and 365d: time up over time measured, seconds not measured (no check: neither up nor down) and of planned maintenance left out, incidents, p95; and `slo` when a target is set: target, 30-day availability, error budget, spent and left (seconds), burn rate over the last hour and day.",
    ),
    (
        "PUT",
        "/api/projects/{project}/uptime/target",
        "write",
        "Set the availability target of an `environment` (default production) over a rolling 30 days (`uptime.set_target`): `target` a share from 0.5 to 0.99999 (0.999 for 99.9%), or null to remove it.",
    ),
    // Job check-ins (#609, D-086).
    (
        "GET",
        "/api/projects/{project}/jobs",
        "read",
        "Jobs that check in (`jobs.list`): per job its state (learning, ok, missed, failed, slower), last check-in, status and duration, the gap expected between runs (declared with `expectEvery` or learned: the median gap, after 3 gaps), when it counts as missed, and its usual duration; and whether jobs count in availability.",
    ),
    (
        "POST",
        "/api/projects/{project}/jobs/{slug}/check-in",
        "write",
        "Record a check-in of a job (`jobs.check_in`), for a holder of a token rather than the project key: optional JSON `status` (ok or error), `ms` (duration) and `expect_every` (seconds, 10 to 31 days; 0 learns again). One per job every 10 seconds; at most 200 jobs per project.",
    ),
    (
        "DELETE",
        "/api/projects/{project}/jobs/{slug}",
        "write",
        "Remove a job and its check-ins (`jobs.remove`); its open incidents close without a message.",
    ),
    (
        "PUT",
        "/api/projects/{project}/jobs/availability",
        "write",
        "Count jobs in the Uptime page's 24-hour and 7-day availability, or not (`jobs.set_availability`): `on` true or false (default false).",
    ),
    (
        "GET",
        "/api/projects/{project}/announcements",
        "read",
        "Status announcements of the last `days` (default 90, at most 400), newest first, each with its dated updates oldest first; the pinned notice; what the Uptime page proposes about recent incidents (`write_update`, `mark_resolved`); whether they are sent to the alert channels.",
    ),
    (
        "POST",
        "/api/projects/{project}/announcements",
        "write",
        "Post an announcement: `title`, `body` (plain text, at most 4000 characters), `level` (information, degraded, outage, resolved), `components` (production or environment names), `start`/`end` (RFC 3339, Unix seconds or `YYYY-MM-DD HH:MM` in `?tz=`, else UTC), `pinned` (information only), `incident` (an id), `state` (its first update).",
    ),
    (
        "PATCH",
        "/api/projects/{project}/announcements/{id}",
        "write",
        "Change an announcement: only the fields given change (`end: \"\"` removes the end).",
    ),
    (
        "DELETE",
        "/api/projects/{project}/announcements/{id}",
        "write",
        "Delete an announcement and its updates.",
    ),
    (
        "POST",
        "/api/projects/{project}/announcements/{id}/updates",
        "write",
        "Post a dated update: `state` (investigating, identified, monitoring, resolved) and `body`. A resolved update also resolves and ends the announcement.",
    ),
    (
        "POST",
        "/api/projects/{project}/announcements/{id}/close",
        "write",
        "End an announcement now (Mark resolved), with an optional closing `body`.",
    ),
    (
        "PUT",
        "/api/projects/{project}/announcements/send",
        "write",
        "Also send announcements, their updates and their end to the alert channels (`send`, off by default).",
    ),
    (
        "GET",
        "/api/projects/{project}/status-page",
        "read",
        "The public status page's settings (#561): `enabled`, `slug`, `components` (production first, then monitored environments, each with its public `name` and `response_time`), `link` (the page's icon and name open the app, D-197) and the app `address` it would publish, `path` (`/status/<slug>`) and the `monitored` environments that can be shown. The page itself is `/status/<slug>` (also `.json`, `/badge.svg?window=state|24h|7d|30d|90d` and `/feed.atom`), public, without a token.",
    ),
    (
        "PUT",
        "/api/projects/{project}/status-page",
        "write",
        "Change the public status page: only the fields given change. `enabled` (needs a slug), `slug` (3 to 40 of a-z, 0-9 and -, unique across projects), `components` (`[{environment, name, response_time}]`; production is always first), `link` (`true` publishes the project's app address as the link of the page's icon and name; off by default).",
    ),
    (
        "GET",
        "/api/status-page",
        "admin",
        "The instance status page's settings (#803, D-129): `enabled`, `title`, `projects` (`[{project, name, link}]` in the page's order; an empty `name` is the project's name; `link`: the section's icon and name link to the app, D-147), `path` (`/status`), the `candidates` that may be listed (projects whose own status page is on, with `name`, `slug` and their app `address`) and the selected projects `hidden` now because their own page is off. The page itself is `/status` (also `/status.json`, `/status/badge.svg`, `/status/feed.atom` and `/status/app.icon?n=<place>`), public, without a token.",
    ),
    (
        "PUT",
        "/api/status-page",
        "admin",
        "Change the instance status page: only the fields given change. `enabled`, `title` (one line, 60 characters at most; empty: Status), `projects` (`[{project, name, link}]`, at most 20, each with its own status page on; `link: true` publishes the project's app address as its section's link, off by default; the list replaces the current one).",
    ),
    (
        "GET",
        "/api/projects/{project}/alerts",
        "read",
        "Alert settings: what raises an alert, quiet hours, the probe's path, email. Webhooks and ntfy topics are alert channels (`/alert-channels`).",
    ),
    (
        "PUT",
        "/api/projects/{project}/alerts",
        "write",
        "Change alert settings: the fields sent, over the stored ones. `webhook` and `ntfy` are refused: add an alert channel instead.",
    ),
    (
        "POST",
        "/api/projects/{project}/alerts/test",
        "write",
        "Send a test message on every alert channel; `sent` lists each channel and why it failed.",
    ),
    (
        "GET",
        "/api/alert-channels",
        "read",
        "The instance's alert channels (#800) and every project's own: `channels` with id, project (none for the instance's), kind (`webhook` or `ntfy`), target (masked: host and end of the path, never the whole secret), label, `format` (and `detected`), `chat_id`, `headers` (names only), `key_set`, `routing` (see the add), `failed_in_a_row` (messages not delivered in a row; 5 or more flags the channel on the setup card and the board) and `log` (the last 20 attempts: at, project, rule, attempt, status, error, excerpt).",
    ),
    (
        "POST",
        "/api/alert-channels",
        "admin",
        "Add an instance alert channel, which every project inheriting it uses: `target` (an https:// webhook URL, an ntfy topic or topic URL), `kind` (detected when absent), `label`, `format` (`slack`, `discord`, `teams`, `google_chat`, `mattermost`, `telegram`, `ntfy`, `generic`, `pagerduty`, `opsgenie`; detected when absent), `chat_id` (Telegram), `headers` (`[{name, value}]`, at most 5), `key` (the HMAC key of `generic`, Telegram's bot token, ntfy's access token, PagerDuty's routing key, Opsgenie's API key), `routing` (which alerts it takes, every field optional: `rules` among `down`, `cert`, `traffic`, `failing`, `regressions`, `budget`, `jobs`, `status`, empty for every rule; `environments`, empty for production and every monitored one; `projects`, ids, instance channels only, empty for every project; `min_severity` `info` (default), `warning` or `critical`; `resolutions` (default true); `quiet_hours`, false to get non-urgent alerts during quiet hours at once (default true)). At most 10. Answers the channel, masked: header values and the key are never shown again.",
    ),
    (
        "PATCH",
        "/api/alert-channels/{id}",
        "admin",
        "Change any alert channel's `label`, `target` (and `kind`), `format` (`\"\"`: detected), `chat_id`, `headers` (they replace the stored ones; `[]` removes them), `key` (`\"\"` removes it) or `routing` (replaces the stored one; its absent fields take their default); absent fields keep their value.",
    ),
    (
        "DELETE",
        "/api/alert-channels/{id}",
        "admin",
        "Remove any alert channel and its log.",
    ),
    (
        "POST",
        "/api/alert-channels/{id}/test",
        "admin",
        "Send one test message on one channel, once: the `status` and the start of the answer (`excerpt`), or the `error`; recorded in its log.",
    ),
    (
        "GET",
        "/api/projects/{project}/alert-channels",
        "read",
        "A project's alert channels: its own, then the instance's with `inherited` and `active` (false when the project replaced them, or the channel's routing serves other projects); `inherit` says whether it uses the instance's.",
    ),
    (
        "POST",
        "/api/projects/{project}/alert-channels",
        "write",
        "Add a channel of the project's own: `target`, `kind` (detected when absent), `label`, `format`, `chat_id`, `headers`, `key`, `routing` (as for the instance's, without `projects`). At most 10.",
    ),
    (
        "PUT",
        "/api/projects/{project}/alert-channels/inherit",
        "write",
        "`inherit`: true sends the project's alerts to its own channels and the instance's, false to its own only (with none, no webhook or ntfy).",
    ),
    (
        "PATCH",
        "/api/projects/{project}/alert-channels/{id}",
        "write",
        "Change one of the project's channels: `label`, `target` (and `kind`), `format`, `chat_id`, `headers`, `key`, `routing` (as for the instance's).",
    ),
    (
        "DELETE",
        "/api/projects/{project}/alert-channels/{id}",
        "write",
        "Remove one of the project's channels and its log.",
    ),
    (
        "POST",
        "/api/projects/{project}/alert-channels/{id}/test",
        "write",
        "Test one channel of the project, its own or an inherited instance one: the status and the start of the answer.",
    ),
    (
        "PUT",
        "/api/projects/{project}/tickets/target",
        "write",
        "Set the project's GitHub repository (`repo`, owner/name; empty unsets it): recorded issues on it are followed and get their outcome as a comment. The token is set on the Tickets page.",
    ),
    (
        "GET",
        "/api/projects/{project}/churn/flags",
        "read",
        "Flags made from the users at risk, with how many treated and held-out users were active in the last 7 days.",
    ),
    (
        "POST",
        "/api/projects/{project}/churn/flags",
        "write",
        "Make a flag, off, listing the users at risk now with a control group (`holdout`, percent, default 20, at most 50).",
    ),
    (
        "GET",
        "/api/projects/{project}/acquisition",
        "read",
        "Users, never-linked visitors, signups and signup rate per channel, source, campaign or referrer (`by`), first or last touch (`touch`).",
    ),
    (
        "GET",
        "/api/projects/{project}/lifecycle",
        "read",
        "Visitor, account created, invited, activated, paid and retained: the stages with data, the visitor → account rate (a lower bound), the existing users (signed up before the window, active in it), optionally per `by` (channel, role, plan, release).",
    ),
    (
        "GET",
        "/api/projects/{project}/forms",
        "read",
        "Forms and where people give up.",
    ),
    (
        "GET",
        "/api/projects/{project}/pages",
        "read",
        "The 15 most viewed pages of the last 30 days (`env`, `role`, `release`): views, all visitors (`all_visitors`, logged in or not), median scroll depth, the share that reached half and the end of the page, and the 5 most clicked elements (label, feature, clicks, rage clicks). `viewport` (`mobile` < 768 px, `tablet` < 1024 px, `desktop`) counts only that class's clicks; views and scroll count every device.",
    ),
    (
        "GET",
        "/api/projects/{project}/pages/map",
        "read",
        "One page's click map (`path`, required) over the last 30 days: cells of 1/50 of the viewport width by 20 page pixels as `[column, row, clicks, rage]`, busiest first (`cells` 1 to 3000, default 3000), the clicks with a position and their median viewport width, clicks per viewport class, and the 20 most clicked elements (label, feature, clicks, rage). `viewport` keeps one class.",
    ),
    (
        "GET",
        "/api/projects/{project}/audience",
        "read",
        "Devices, browsers, countries and languages of all visitors with a page view in the last 30 days, logged in or not (`all_visitors`), and how many of them are users (`users`).",
    ),
    (
        "GET",
        "/api/projects/{project}/live",
        "read",
        "Who is on the app now: users and all visitors of the last 5 and 30 minutes, and per role, release, feature and page `[value, users, all visitors]`.",
    ),
    (
        "GET",
        "/api/projects/{project}/surveys",
        "read",
        "Micro-surveys.",
    ),
    (
        "PUT",
        "/api/projects/{project}/surveys/{key}",
        "write",
        "Create or change a survey. One with a `target` (a follow-up question) is saved switched off: an admin switches it on from the Surveys page.",
    ),
    (
        "DELETE",
        "/api/projects/{project}/surveys/{key}",
        "write",
        "Delete a survey.",
    ),
    (
        "GET",
        "/api/projects/{project}/digest",
        "read",
        "The weekly digest.",
    ),
    (
        "GET",
        "/api/digest",
        "read",
        "The weekly digest of every project the token may see (#717): that project's (`project`, `digest`, `markdown`) when it sees one; with two or more, `projects` (each `project`, `name`, `digest`, `available`) in the portfolio's order and one `markdown` with a section per project.",
    ),
    (
        "GET",
        "/api/setup",
        "read",
        "`setup.status` (#779), what the MCP tool `onboarding` returns: the Get started `steps` (`account`, `agent`, `first_app`, `wired`), each project's one checklist (`projects`, for the projects the token may see, #799: each step with `by` `agent` or `human`, `required`, `done`; `?project=` adds that project's `map_score`), `watch_url` (the *Setup progress* page to send the user to), `agent_active`, the `next` step (null once an app is wired) and `suggestions`, the features not on yet, each with `needs_operator` when it sends messages outside, makes something public or needs a secret.",
    ),
    (
        "GET",
        "/api/projects/{project}/setup/activity",
        "read",
        "`setup.activity` (#805): what the coding agent did on the project, oldest first (`entries`: `at`, `when`, `kind` `agent` for a write of an API token worded by the server, `fact` for a first-time fact, `note` for the agent's own status line, and `text`), the `now` line (`state`: `working`, `waiting`, `quiet`, `idle` or `done`; the last `note` under 15 minutes old; `for_you`, what waits for the person; `agent_step`, the first agent step left), `active` and `refresh`.",
    ),
    (
        "POST",
        "/api/projects/{project}/setup/note",
        "write",
        "`setup.note` (#805): the agent's status line on *Setup progress*, JSON `text`, plain text of 1 to 200 characters (one line; longer is refused). The last 20 per project are kept, for 7 days. Returns the line as kept and `watch_url`.",
    ),
    (
        "GET",
        "/api/portfolio",
        "read",
        "`portfolio.get` (#717): one row per project the token may see, the ones needing attention first (a regressed release, goals off track, open incidents, then activity), with the board's Outcomes over the last 7 days (rolling, the default board's window too; `value` and `quality` null with fewer than 5 sessions, `not_enough_data` says why), the latest production release and verdict, goals at risk or off track, open incidents and the top insight. Read from each board as last computed: a project whose board is not kept yet has `computing: true` and no numbers.",
    ),
    (
        "GET",
        "/api/projects/{project}/replays",
        "read",
        "Recordings.",
    ),
    (
        "GET",
        "/api/projects/{project}/replays/{session}",
        "read",
        "One recording's chunks.",
    ),
    (
        "GET",
        "/api/projects/{project}/replays/{session}/digest",
        "read",
        "One recorded session as a short timeline of moments (#961): pages, U-turns (back within 10 s), clicks with their label and feature, dead clicks (nothing changed within 1 s), rage clicks, fields typed in or corrected (by name, never their value), idle stretches of 10 s or more before an action, errors, failed requests (interrupted ones marked), scroll depth and the end, each with its position and a player link; with the session's `tally` of frictions and errors, its `context` (release, browser, system, device, network) and up to 5 other recorded sessions of the last 14 days with the same error (`same_error`, #1061). `from`/`to` (seconds into the recording) keep a stretch; at most 200 moments, `counts` per kind, `truncated` and `next_from` when cut.",
    ),
    (
        "GET",
        "/api/projects/{project}/frictions",
        "read",
        "Where people struggle across recorded sessions (#961): the session digest's friction moments (dead clicks, rage clicks, U-turns, corrected fields, idle stretches, errors, failed requests) of the recordings of the last `days` (default 7, 1 to 14; at most the 300 most recent), grouped by kind, page and element, with sessions and people touched, the share of the page's recorded sessions, the trend against the window before and 3 example sessions with player links. `feature`, `path`, `release`, `env` narrow it; `segment=errors` keeps sessions with an error or a failed request. `sample` states what was read: shares are over recorded, consenting sessions.",
    ),
    (
        "GET",
        "/api/projects/{project}/features/{key}/health",
        "read",
        "A feature's health in words (#1062): Healthy, Used but painful, Unused, Broken or Not enough data, from its adoption, the sessions with an error on its pages and its success event (last 30 days against the 30 before), where people struggle on it (frictions of its recorded sessions, last 14 days), the speed of its pages with the cause of a slow one, and its feedback. `reasons` gives each rule that holds with its window, `unchecked` the signals that could not be read, `signals` the five tiles, `pages`, `roles` and `frictions` the evidence. `env` picks the environment (production by default).",
    ),
    (
        "GET",
        "/api/projects/{project}/handbook",
        "read",
        "The product handbook (#1081): every feature of the map grouped by area, with its purpose, owner (mapped to a team member's display name, or why not), the outcomes it serves, stage, expected use, the users' words, targets, its health as the feature page judges it (read in the background and kept an hour; `health_read_at` is empty while it is being read), the latest releases that touched its code and the tickets that name it. Feedback is counts and the mean rating, never the texts. `markdown` says the same. `env` picks the environment (production by default).",
    ),
    (
        "GET",
        "/api/projects/{project}/subtraction",
        "read",
        "The subtraction review (#1082): what each feature costs against what it gives. Effort: per feature, the releases of the environment deployed in the last 60 days that changed its code and the files they changed (matched through its `paths`, following `renamed_from`), or `effort_unknown` with why (no GitHub link, no release, none matched, no `paths`). Value: map health's uses, users and success over 30 days (and the 30 before), the share of the active users, accounts, the revenue of its success event and whether the board calls it a stick driver. `verdict`: `retire` (unused when its cadence and stage say it should be used), `simplify` (among the third most changed by 2 releases or more, used by under 10% of the active users, no stick driver, no revenue), `retiring`, `keep` or `not_judged` (beta, added in the last 30 days, a solo audience), with `why`; candidates first, with `retire` (the flag `retire-<key>`, the map change and the steps). Counts only, no commit author. `env` picks the environment (production by default).",
    ),
    (
        "GET",
        "/api/projects/{project}/brief",
        "read",
        "The change brief (#1088): what a coding agent reads before it touches a feature (`feature`, a former key counts) or a set of files (`path`, repeated, from the repository root; 100 at most), or both. Files resolve to features through the map's `paths`; a file in none is listed in `unmatched` with the advice to add its folder to a feature's `paths`. For each feature concerned, 5 in full (the feature asked first, then the most files; the others in `also` with their file counts): purpose, owner, outcomes, stage, success event, its health as `features.health` judges it in counts (users, roles, task completion, sessions with errors, feedback count and mean, Not great answers on its pages, targets, the top 3 frictions with their page, element and one example session; an error's message is left out), the latest releases that changed its code, the tickets that name it, the flags active while it was used, the goals that name it, and `watch`: what the release verdict and the goals will check once the change ships. Counts only: no distinct id, account, email or feedback text. `env` picks the environment (production by default).",
    ),
    (
        "GET",
        "/api/projects/{project}/rhythm",
        "read",
        "The app's rhythm (#1098): how often people come back, over the last 90 days (UTC days), for the app (`app`) and per feature of use (`features`, the most used first, 100 at most). `median_days` is the median, over the people active on 3 days or more (`sample`, of `used_by`), of the mean days between two active days, with its 95% range (`low`, `high`); `rhythm` is `daily`, `weekly` or `monthly` when the whole range gives the same one, else null and `why`. A feature has its `declared` cadence and whether the learnt one `differs`. `windows` are the periods that fit (`period_days`, `churn_after_days`, `cohort_days`; `learnt` false: today's windows). A measure: no number changes by itself, and `churn_in_force` is the churn window in use. `env`, `role`, `release` and `internal` filter.",
    ),
    (
        "GET",
        "/api/projects/{project}/use-shape",
        "read",
        "The shape of use (#1105). `active_days`: how many people were active on 1, 2 … N days of the last period, and the same per role (`roles`) and feature (`features`), 12 of each at most, those with 3 people or more. `growth`: per period, oldest first, the people who are `new`, `back`, `stayed` or `left`; `change` is always `new` + `back` − `left`, and `quick_ratio` is (`new` + `back`) ÷ `left`. `accounts`: the same for the accounts, when the app sends `account`. A period is 7, 28 or 84 whole UTC days ending yesterday: the one that fits the app's rhythm (`period_from`: `rhythm`, or `default` when it is not known), or `period` = `week`, `month` or `quarter`. `feature` or `account` keeps one (422 for an account with fewer than 3 people). Counts only. `env`, `role`, `release` and `internal` filter.",
    ),
    (
        "GET",
        "/api/projects/{project}/journeys",
        "read",
        "The journeys people really take, as a spec for end-to-end tests (#1093; `openlens-cli journeys`). Per success event of the map, over the 5,000 most recent sessions of 30 days: the most frequent paths into it (10 at most), each with its pages, the names of the clicks on them, how often it is taken and how often it succeeds; `covered` is the share of the successful sessions the paths account for. Anything fewer than 3 people did is left out; no typed value, id, element id or query string. `env`: production unless given.",
    ),
    (
        "GET",
        "/api/projects/{project}/mood",
        "read",
        "The mood check (#1083): `on` (the browser SDK asks the app's users \"How's it going today?\" with three answers), `every_days` (30: at most one prompt per browser in that time), `languages` (the page languages it speaks, English otherwise), `after` (the map's success events it may follow; with none, only quiet moments) and `how` to change it. Off by default.",
    ),
    (
        "PUT",
        "/api/projects/{project}/mood",
        "admin",
        "Turn the mood check on or off (`{\"on\": true}`). It changes what the app's users see, so it needs an admin: an agent files `mood.set` with `POST /api/projects/{project}/approvals` instead, and a person approves it.",
    ),
    ("GET", "/api/audit", "admin", "The audit log."),
    (
        "GET",
        "/api/tokens",
        "admin",
        "API tokens (never their values), with their owners and last use; ?owner= a member, owner or none.",
    ),
    (
        "POST",
        "/api/tokens",
        "admin",
        "Create a scoped API token for a team member (owner, default the caller), within their rights; its value is shown once.",
    ),
    (
        "DELETE",
        "/api/tokens/{id}",
        "admin",
        "Revoke an API token.",
    ),
    (
        "PUT",
        "/api/tokens/{id}/owner",
        "admin",
        "Give an API token to a team member, within their rights.",
    ),
    (
        "POST",
        "/api/login-links",
        "admin",
        "A one-time login link or an invite.",
    ),
    ("GET", "/api/users", "admin", "Dashboard users."),
    (
        "GET",
        "/api/capacity",
        "admin",
        "What the disk budget gives (D-088): recordings kept per project a day, with its floor (300), ceiling and reason; replay and event retention, fixed whatever the disk (D-015); the budget (80 % of the data volume minus other files, or `OPENLENS_DISK_BUDGET`), the volume, what OpenLens uses, and each project's bytes a day and share. `derived` is false when the floor applies because the volume or the disk could not be measured. OpenLens's own footprint (#990): `memory` (the process's resident memory `rss_bytes` and its peak `peak_bytes` from /proc/self/status, not the container's cgroup figure, and `started_at`; null where the system does not report it) and `history`, one row per UTC day for 90 days (`samples`, `rss_min_bytes`, `rss_mean_bytes`, `rss_max_bytes`, `data_bytes`, `restarts`).",
    ),
    (
        "PATCH",
        "/api/users/{id}",
        "admin",
        "Change a user's role, projects or zone.",
    ),
    ("DELETE", "/api/users/{id}", "admin", "Remove a user."),
    ("GET", "/api/openapi.json", "none", "This document."),
    (
        "GET",
        "/api/projects/{project}/feature-map/features/{key}",
        "read",
        "One feature: its context and numbers.",
    ),
    (
        "GET",
        "/api/projects/{project}/replays/{session}/comments",
        "read",
        "Comments on a recording.",
    ),
    (
        "POST",
        "/api/projects/{project}/replays/{session}/comments",
        "write",
        "Comment on a recording.",
    ),
    (
        "PUT",
        "/api/projects/{project}/sourcemaps/{release}/{bundle}",
        "write",
        "Upload a source map for a release.",
    ),
];

fn params(path: &str) -> Vec<Value> {
    path.split('/')
        .filter_map(|s| s.strip_prefix('{').and_then(|s| s.strip_suffix('}')))
        .map(|name| json!({"name": name, "in": "path", "required": true, "schema": {"type": "string"}}))
        .collect()
}

/// The OpenAPI 3.1 document of [`ROUTES`], relative to `/api/v1`.
pub(crate) fn document() -> Value {
    let mut paths: Map<String, Value> = Map::new();
    for (method, path, scope, summary) in ROUTES {
        let rel = path.strip_prefix("/api").unwrap_or(path);
        let mut op = json!({
            "summary": summary,
            "x-scope": scope,
            "parameters": params(path),
            "responses": {
                "200": {"description": "OK", "content": {"application/json": {}}},
                "default": {"description": "An error", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Error"}}}},
            },
        });
        if matches!(*method, "POST" | "PUT" | "PATCH") {
            op["requestBody"] =
                json!({"content": {"application/json": {"schema": {"type": "object"}}}});
        }
        if *scope != "none" {
            op["security"] = json!([{"bearer": []}]);
        }
        let entry = paths.entry(rel.to_owned()).or_insert_with(|| json!({}));
        entry[method.to_ascii_lowercase()] = op;
    }
    json!({
        "openapi": "3.1.0",
        "info": {"title": "OpenLens API", "version": env!("CARGO_PKG_VERSION")},
        "servers": [{"url": "/api/v1"}, {"url": "/api", "description": "Unversioned alias"}],
        "paths": paths,
        "components": {
            "securitySchemes": {"bearer": {"type": "http", "scheme": "bearer"}},
            "schemas": {"Error": {
                "type": "object",
                "required": ["code", "message"],
                "properties": {
                    "code": {"type": "string", "enum": crate::apierr::CODES},
                    "message": {"type": "string"},
                    "error": {"type": "string", "deprecated": true},
                },
            }},
        },
    })
}

/// `GET /api/openapi.json`.
pub(crate) async fn serve() -> Json<Value> {
    Json(document())
}
