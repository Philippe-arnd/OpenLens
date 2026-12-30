//! The API routes about the administration: users, tokens, storage and the audit log.

/// `(method, path, scope, summary)`, one line per route.
pub(super) const ROUTES: &[super::Route] = &[
    (
        "GET",
        "/api/audit",
        "admin",
        "The audit log, newest first. ?text=, ?project=, ?actor= (a part of a name, an email or a token's label), ?limit= (1000 at most) and ?before= an entry's id, given as `before` when there is more. 503 when it cannot be read, never an empty log.",
    ),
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
        "A one-time login link: the owner's without a body, an invite with `{email, role?, projects?}`. `role` or `projects` without `email` is refused.",
    ),
    ("GET", "/api/users", "admin", "Dashboard users."),
    (
        "GET",
        "/api/capacity",
        "admin",
        "What the disk budget gives (D-088): recordings kept per project a day, with its floor (300), ceiling and reason; replay and event retention, fixed whatever the disk (D-015); the budget (80 % of the data volume minus other files, or `OPENLENS_DISK_BUDGET`), the volume, what OpenLens uses, and each project's bytes a day and share. `derived` is false when the floor applies because the volume or the disk could not be measured. OpenLens's own footprint (#990): `memory` (the process's resident memory `rss_bytes` and its peak `peak_bytes` from /proc/self/status, not the container's cgroup figure, and `started_at`; null where the system does not report it) and `history`, one row per UTC day for 90 days (`samples`, `rss_min_bytes`, `rss_mean_bytes`, `rss_max_bytes`, `data_bytes`, `restarts`). `room` says how long before the budget is used up: `used_bytes`, `budget_bytes`, `bytes_per_day` (the median of the daily changes over the last 28 measured days), `days_measured`, `days_left` (0 when already over it) and, without a number of days, the `reason`.",
    ),
    (
        "GET",
        "/api/storage",
        "admin",
        "What the S3 destination holds, read from the bucket now (#1227): `cold_tier`, `cold_days` (days of events that are on S3 only), `leftovers` (per project id, the files that no project here reads: `objects`, `bytes`, `days`, `first_day`, `last_day`, and `reused` when a newer project here has the id), `running` (the action under way) and `error` (why the last one stopped before its end). 422 without a destination.",
    ),
    (
        "DELETE",
        "/api/storage/leftovers/{project}",
        "admin",
        "Delete what S3 holds under this project id that no project here reads, as listed by `GET /api/storage`. There is no undo. 202: it runs in the background.",
    ),
    (
        "POST",
        "/api/storage/bring-back",
        "admin",
        "Bring the days of events that are on S3 only back to the disk. 202 with `days` and `bytes`: it runs in the background. 422 while the cold tier is on, or without twice their size free on the disk.",
    ),
    (
        "PATCH",
        "/api/users/{id}",
        "admin",
        "Change a user's name, email, role, projects, zone or sign-in, all or nothing. `unlink_sign_in: true` forgets the account at the sign-in provider that is linked to them and ends their sessions: the next sign-in with their email links the one it comes from.",
    ),
    ("DELETE", "/api/users/{id}", "admin", "Remove a user."),
    ("GET", "/api/openapi.json", "none", "This document."),
];
