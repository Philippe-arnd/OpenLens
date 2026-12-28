//! The API routes about agents and what they and OpenLens may do (#1094,
//! #1090), apart from the main table for the 1000-line limit.

/// `(method, path, scope, summary)`, as [`super::ROUTES`].
pub(super) const ROUTES: &[(&str, &str, &str, &str)] = &[
    (
        "GET",
        "/api/projects/{project}/agent-visitors",
        "read",
        "The sessions browsing agents made (#1094), over the last `days` (1 to 30, default 30), counted in no number about people. Per agent: its name (the host whose key signed its requests) or `unknown`, `by` (`signature`: verified; `claim`: it says it signed, not verified; `automation`: the browser says it is automated; the last two are hints), its sessions and its task success. `unnamed_controls`: the clicked controls with no accessible name, which an agent or a screen reader cannot tell apart, with their page, a CSS selector, and the clicks of people and agents.",
    ),
    (
        "GET",
        "/api/projects/{project}/orders",
        "read",
        "Standing orders (#1090): what an admin allowed OpenLens to switch off by itself when an alert rule fires. Per order: `state` (`on`, `blocked`, `used_up`, `ended`, `stopped`) and `why`, the order in `words`, its `rule`, `reaction` (`flag_off`, `survey_pause`, `mood_pause`) and `target`, `ends_at`, `max_runs`, and its `runs` (`at`, `cause`, `done`, `undone_at`, `can_undo`). Only a signed-in admin of every project switches one on, stops it or undoes a run, on the Next actions page; an agent files `orders.set` as an approval request.",
    ),
];
