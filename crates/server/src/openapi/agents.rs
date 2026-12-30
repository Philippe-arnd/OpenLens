//! The API routes about agents, what they and OpenLens may do and the
//! evidence they read (#1094, #1090, #1095, #1096, #1100), apart from the
//! main table for the 1000-line limit.

/// `(method, path, scope, summary)`, one line per route.
pub(super) const ROUTES: &[super::Route] = &[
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
    (
        "GET",
        "/api/projects/{project}/learnings",
        "read",
        "Product memory (#1092), newest first, 20 of each at most: `tried` (the recorded tickets, each with its `conclusion`, the finding someone recorded on it, and its `predictions` with `happened`, or `late` when made after the change was closed and so not scored), `dismissed` and `decided` (what a person decided on the next actions, with the `reason`), `retired` (the features whose `retire` ticket shipped) and `calibration` per author group (`brier`, with `judged`, how many predictions it rests on, and `right`, how many of them came true; null without one). Optional `feature`, `outcome` (the features serving it) and `search` (100 characters at most).",
    ),
    (
        "GET",
        "/api/projects/{project}/evidence/compare",
        "read",
        "A comparison readable at any time (#1095): a share before and after a change, with the range of the true difference. Read as often as wanted, the range excludes the true difference in a share `false_alarm` of comparisons at most (0.05 by default). `measure`: `errors`, `task_completion`, `not_great`, `lcp`, `inp` or `cls`; `feature` keeps what happens on it. Give `release` (against the days before it), `flag` with `from` (with it on against the others), or `from` alone (against the days before); `to`, `base_from` and `base_to` choose the days, 90 at most a side. `effect` is the size of change that matters (0.05). Answers both sides, `spread`, `read` (`difference`, `low`, `high`, `excludes_zero`, `evidence`, `p_value`, `size`), `first_excluded`, one entry of `looks` per day and, for a flag, `adjusted`: the same difference less what people already did in the 28 days before (CUPED). Numbers, never a verdict. Counts only.",
    ),
    (
        "GET",
        "/api/projects/{project}/evidence/chart",
        "read",
        "A control chart (#1096): a measure per period, with the limits of its normal variation learnt from a baseline. `measure` is one of `evidence/compare`'s, or `active_users`; `feature` keeps what happens on it. `period_days` is 1 to 28 (what fits the app's rhythm by default), counted from a Monday; `from` is the first day watched, `to` the last read, `baseline` the periods before `from` (12, 4 at least). Rules: `sigmas` (3), `run` (8 points on one side; 0 for none), `trend` (0). A share gets a p′ chart, whose limits follow each period's size; a number gets an individuals chart. Answers `points` with their limits, `outside`, `runs`, `trends`, and `false_alarms`, the chance that these rules show something when nothing changed, rule by rule. Numbers, never a verdict. Counts only.",
    ),
    (
        "GET",
        "/api/projects/{project}/tickets/{ticket}/measure",
        "read",
        "What a recorded ticket's metric did (#1146), whenever asked. `ticket` is its `fp`. `from` is the first day after the change (the day of the release that shipped it), `to` the last (today), `base_from` and `base_to` the days compared with (the 28 before), `period_days` the periods of the chart (7; 1 for a daily series), `effect` and `false_alarm` as in `evidence/compare`. Answers the ticket (`metric`, `baseline`, `target`, `flag`, `release`), `before_after` and, for a ticket behind a flag, `with_flag` (each as `evidence/compare`), `chart` (as `evidence/chart`), or `weeks` for a metric that is no share, `missing` (what cannot be measured, with why), and what the finding on it says. Numbers, never a verdict: conclude with a finding on the ticket.",
    ),
    (
        "GET",
        "/api/projects/{project}/evidence/budget",
        "read",
        "What the traffic can teach about a change before it ships (#1100). `measure` is one of `evidence/compare`'s; `feature` the one the change touches; `effect` the size expected (0.05), `days` the days available (28, 365 at most), `false_alarm` (0.05), `power` the chance to see a real change of that size (0.8), `rollout` the share of people given the flag (0.5). Answers `traffic`, and `ways` to measure it, the quickest first (`flag`, `flag_adjusted` with CUPED, `flag_everyone`, `release`, `answers`, `read_sessions`), each with `detectable`, the smallest change it shows in `days`, and `days_needed` for `effect`. `measurable` is false when no test of the measure sees `effect` in `days`, and `summary` says so. Counts only.",
    ),
];
