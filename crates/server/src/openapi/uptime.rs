//! The API routes about uptime, incidents, jobs, maintenance, announcements and the status page.

/// `(method, path, scope, summary)`, one line per route.
pub(super) const ROUTES: &[super::Route] = &[
    (
        "GET",
        "/api/projects/{project}/status",
        "read",
        "Up, down, under maintenance, unknown or off; open incidents and maintenance windows running or within 7 days; production's `availability` (as `uptime/report`).",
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
        "Schedule a maintenance window: `start` (now, RFC 3339 or YYYY-MM-DD HH:MM in `?tz=`, else UTC; default now), `end` or `minutes` (at most 3 days), `components` (production, the default, and/or environments), `text`, `announce` (once on the alert channels). Its incidents are not announced and its time is not counted in availability. In the answer, `announced` is false when no channel took the message.",
    ),
    (
        "POST",
        "/api/projects/{project}/maintenance/{window}/extend",
        "write",
        "Extend a planned or running window: a new `end` (in `?tz=`, else UTC), or `minutes` added to its end.",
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
        "Every incident, newest first, page by page (`uptime.incidents`): `limit` (1 to 100, default 50) and `before` (the previous page's `next`). `told` is there when an announcement follows the incident: the id of the first one published (`announcement`) and the whole `minutes` from the start to its publication (0 when it came before). `told_unread` is there when the announcements cannot be read: nobody knows then whether the users were told.",
    ),
    (
        "GET",
        "/api/projects/{project}/uptime/report",
        "read",
        "Availability (`uptime.report`) of `env` (default production) over 24h, 7d, 30d, 90d, this month, last month (in `?tz=`, else UTC) and 365d: time up over time measured, seconds not measured (no check: neither up nor down) and of planned maintenance left out, incidents, p95; and `slo` when a target is set: target, 30-day availability, error budget, spent and left (seconds), burn rate over the last hour and day. `target_unread` is there only when the stored targets cannot be read: no error budget is watched then.",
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
        "Jobs that check in (`jobs.list`): per job its state (learning, ok, missed, failed), last check-in, status and duration, the gap expected between runs (declared with `expectEvery` or learned: the median gap, after 3 gaps), when a declared run counts as missed, and its usual duration, with no word on a run that is late or slow; and whether jobs count in availability. Alerts by itself: a failed run, and one missed on a declared schedule.",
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
        "Post an announcement: `title`, `body` (plain text, at most 4000 characters), `level` (information, degraded, outage, resolved), `components` (production or environment names), `start`/`end` (RFC 3339, Unix seconds or `YYYY-MM-DD HH:MM` in `?tz=`, else UTC), `pinned` (information only), `incident` (an id), `state` (its first update; `resolved` also resolves and ends it).",
    ),
    (
        "PATCH",
        "/api/projects/{project}/announcements/{id}",
        "write",
        "Change an announcement: only the fields given change (`end: \"\"` removes the end; times in `?tz=`, else UTC).",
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
        "The instance status page's settings (#803, D-129): `enabled`, `title`, `projects` (`[{project, name, link}]` in the page's order; an empty `name` is the project's name; `link`: the section's icon and name link to the app, D-147), `path` (`/status`), the `candidates` that may be listed (projects whose own status page is on, with `name`, `slug`, their app `address` and the `environments` their page shows) and the selected projects `hidden` now because their own page is off. The page itself is `/status` (also `/status.json`, `/status/badge.svg`, `/status/feed.atom` and `/status/app.icon?n=<place>`), public, without a token.",
    ),
    (
        "PUT",
        "/api/status-page",
        "admin",
        "Change the instance status page: only the fields given change. `enabled`, `title` (one line, 60 characters at most; empty: Status), `projects` (`[{project, name, link}]`, at most 20, each with its own status page on; `link: true` publishes the project's app address as its section's link, off by default; the list replaces the current one), or `show` (`{project, on, name, link, place}`): one project changed alone, the others stay.",
    ),
];
