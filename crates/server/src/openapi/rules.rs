//! The API routes of alert rules and findings (#1139, #1141, #1144): what
//! the owner and the agent decide, apart from the main table for the
//! 1000-line limit.

/// `(method, path, scope, summary)`, one line per route.
pub(super) const ROUTES: &[super::Route] = &[
    (
        "GET",
        "/api/projects/{project}/findings",
        "read",
        "What the agents and the owner concluded (#1144), by the priority they gave, then the latest: conclusion, reason, numbers read when it was written, author, date, and what changed since. `id` gives one with every version, `kind` and `subject` filter, `closed=true` adds the closed ones, `limit` 1 to 200 (default 50). `last_analysis` says when and by whom.",
    ),
    (
        "POST",
        "/api/projects/{project}/findings",
        "write",
        "Record a conclusion (`kind`: release, ticket, feature, account or app; `subject`, `environment`, `conclusion`, `reason`, optional `priority`, `next_step`, `reads`). OpenLens reads the numbers itself from the `reads` named. One open finding per release, ticket, feature and account.",
    ),
    (
        "POST",
        "/api/projects/{project}/findings/{finding}/revise",
        "write",
        "Write a new version of an open finding (`conclusion`, `reason`, optional `priority`, `next_step`, `reads`), with its numbers read again. The earlier versions stay.",
    ),
    (
        "POST",
        "/api/projects/{project}/findings/{finding}/close",
        "write",
        "Close a finding, with its `reason`. It stays readable.",
    ),
    (
        "GET",
        "/api/projects/{project}/alert-rules",
        "read",
        "Alert rules (#1139): `rules` with key, `state` (`draft`, `active`, `paused`, `dismissed`), the rule in `words` and its fields (`rule`), who changed it last (`by`), when and why (`reason`), its last `check` (`outcome`: `ok`, `firing`, `small_sample`, `no_data`, `outside_hours`, `not_read`, `not_heard`; `value`, `base`, `sample`, `text`), its `gauge` (the `value` of that check and the `limit` in words, where each stands on one scale, `value_at` and `limit_at` from 0 to 1, and `warns`, the side of the limit on which the rule warns: `left` or `right`; for `rises` and `falls` the value is the change in percent, for `nothing` the time watched since the last event) or `no_gauge`, why there is none, `last_fired` and whether it is `firing`; `unreadable`, there when the stored fields of some rules cannot be read: their keys, and nothing checks them (remove each one, then set it again); `max`, the most a project may have; `declined` (`at`, `by`, `reason`) when the project said that it wants none.",
    ),
    (
        "PUT",
        "/api/projects/{project}/alert-rules/{key}",
        "write",
        "Create a rule or change the fields sent, over the stored ones (`null` clears one). `reason` is required. Fields: `state` (`active`, the default of a new rule, or `draft`), `measure` (`events`, `active_users`, `error_sessions`, `failed_requests`, `route_5xx`, `route_p95`, `route_requests`, `dependency_failures`, `success_event`, `web_vital`, `error_budget`, `new_error`, `job_gap` and `job_time`: percent of a job's usual gap or run time; of a feature: `completion`, `error_free_sessions`, `feature_lcp_p75`, `feature_inp_p75`, `rating`), `subject` (a route `POST /api/orders`, a host, a feature key, a Web Vital, a job), `condition` (`above`, `below`, `nothing`, `rises`, `falls`), `value`, `against` (`previous`, `day`, `week`), `window_minutes` (5 to 10080), `min_sample`, `from_hour`, `to_hour`, `days` (`mon` to `sun`), `tz` (required with hours or days), `wait_minutes`, `urgent` (not held by quiet hours). Production only. The author is the token's.",
    ),
    (
        "DELETE",
        "/api/projects/{project}/alert-rules/{key}",
        "write",
        "Remove a rule (`?reason=`, required); its history is kept and restores it.",
    ),
    (
        "POST",
        "/api/projects/{project}/alert-rules/{key}/pause",
        "write",
        "Pause a rule: `reason`, and `until` (RFC 3339 or YYYY-MM-DD HH:MM in UTC) or `minutes`; neither: until `state: active` is sent. It sends nothing meanwhile and resumes by itself at the end.",
    ),
    (
        "POST",
        "/api/projects/{project}/alert-rules/{key}/restore",
        "write",
        "Undo a change (`change`, an id of the history; the last one by default): the value before it comes back. Undoing a creation removes the rule (answers null), undoing a removal brings it back.",
    ),
    (
        "PUT",
        "/api/projects/{project}/alert-rules-declined",
        "write",
        "Record that the project's owner wants no alert rule (`reason`), so that the setup does not ask again; `undo: true` forgets it. No rule changes.",
    ),
    (
        "POST",
        "/api/projects/{project}/alert-rules/{key}/dismiss",
        "write",
        "Refuse a draft, stored or proposed (`reason`): it is not proposed again. Sending `state: active` or `draft` brings it back.",
    ),
];
