//! The API routes about projects, their environments, their data and their setup.

/// `(method, path, scope, summary)`, one line per route.
pub(super) const ROUTES: &[super::Route] = &[
    (
        "GET",
        "/api/projects",
        "read",
        "List projects and their capture keys.",
    ),
    (
        "POST",
        "/api/projects",
        "write",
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
        "Hosts per environment over the last `days` (28), host rules, unclassified hosts, aliases, hidden environments and checks per environment. Each host has its `events`, `first_seen` and `last_seen` in these days; `since_before` is true when it already sent events on the first of them, so it is at least that old. `states` has the state of each environment now, as the status page says it: `operational`, `degraded`, `down`, `maintenance`, or `not_checked` when nothing checks it or not lately, with `since` and `last_check` (Unix seconds).",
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
        "DELETE",
        "/api/projects/{project}",
        "admin",
        "Delete a project and all its data (`?confirm=`).",
    ),
    (
        "DELETE",
        "/api/projects/{project}/data",
        "admin",
        "Erase what a project collected and keep the project, its key and its settings. `?confirm=` the project's name. People who were forgotten stay forgotten. When a part could not go, the error names it: run it again. Backups made before still hold the data.",
    ),
    (
        "POST",
        "/api/projects/{project}/sql",
        "read",
        "Run read-only SQL on `events`. At most 10,000 rows: `truncated` is true when the query has more. A query of over 200 operators in a row, 100 tables or 100 `UNION`s is refused, and so is one that reads over 300 tables once each `WITH` part counts each time it is read, or has over 10 calls such as `CAST` or `EXTRACT` in one another: write `x IN ('a', 'b')`, not a long chain of `OR`.",
    ),
    (
        "POST",
        "/api/projects/{project}/import",
        "write",
        "Import past events (JSON lines; a row of an export is one). `timestamp` is RFC 3339: an event without one that can be read, or more than an hour in the future, is refused. Sending a line again is safe: an event without a `uuid` gets one from its content, so it is stored once. The same line twice in a request is two events; `repeat` (a number) says how many times the requests before had it. Lines about an erased person are refused.",
    ),
    (
        "GET",
        "/api/projects/{project}/export",
        "read",
        "Export one day as JSON lines (`?date=`). `x-openlens-truncated: true` when the day has more than 500,000 events; 409 when the day is on S3 only; 503 when another export is still running after a minute.",
    ),
    (
        "GET",
        "/api/setup",
        "read",
        "`setup.status` (#779), what the MCP tool `onboarding` returns: the Get started `steps` (`account`, `agent`, `first_app`, `wired`; whose account it is and which agent called are said to the admin token only), each project's one checklist (`projects`, for the projects the token may see, #799: each step with `by` `agent` or `human`, `required`, `done`; `?project=` adds that project's `map_coverage`, a percentage, and `map_warnings`), `watch_url` (the *Setup progress* page to send the user to), `agent_active`, the `next` step (null once an app is wired) and `suggestions`, the features not on yet, each with `needs_operator` when it sends messages outside, makes something public or needs a secret, and `waiting_on_human`, the approval requests waiting for a person (`waiting_unread`: the projects whose requests could not be read now).",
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
        "/api/projects/{project}/setup/arrivals",
        "read",
        "`setup.arrivals`: what arrived over the last 24 hours (`hours`), every environment together. For each kind, `count` and `last_at` (Unix seconds, null when none came): `events`, `pages`, `clicks`, `browser_errors`, `server_requests` (the requests counted, not the messages that carry them), `releases` (different ones), `logins`, `with_role`, `anonymous` (people signed in and measured anonymously: with some, no login and no role is not a gap). `features` has how many features of the map were used, `of` how many (null without a map), and `map_version`. An error when it could not be read, never zeros.",
    ),
];
