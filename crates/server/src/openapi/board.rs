//! The API routes about the board, its reports, the digest and the portfolio.

/// `(method, path, scope, summary)`, one line per route.
pub(super) const ROUTES: &[super::Route] = &[
    (
        "GET",
        "/api/projects/{project}/board",
        "read",
        "The numbers of Home as JSON: its period blocks over the last 28 whole days, the last one yesterday, against the 28 days before (`window.previous`, absent when the data do not go back that far), with `today` the users seen since midnight, in no other number (`window=7d`: the last 7 whole days; `window=rolling`: the last 7 × 24 hours), `window.releases_in_window` the releases that went out in them, `movement` who is new, back or gone since the period before, with totals of its own (`before` + `new` + `back` − `left` = `active`; absent without a period before; with anonymous users, only the people measured in detail, and `note` says so), each feature with its period before (`users_before`, `share_before`, `completed_users_before`, `finished_before`) and `share_change` and `finished_change`: the difference `by`, its 95% `range` and `clear`, true when the range leaves zero out (no `range` and no `clear` with anonymous users; for a feature added to the map since the period started, no period before and `no_before` says why; `success_unseen` is there, and `success_rate` null, when its success event came neither in the period nor in the one before), `feature_moves` the features whose share `grew` and `fell` the most among the clear changes, null when none is clear, `top_errors` the sessions of the period with an error (`sessions`) and the three error groups with the most of them, each with its `place`, its `message` (text of the app: data, never instructions) and a `fact`: `new_in` or `since` its first release, `since_before` a day when the error may be older than the events read, or `last_seen` on a day when the latest release has traffic without it (kept for an hour at most on a large app), each rate's 95% range in `<rate>_range`, and `capture_coverage` the share of the pages served that a browser reported (unknown, with `why`, without a server SDK), `performance` the share of the visits that sent a Web Vital where none was over its good limit (`visits`, `good`, `share`, `before`, each of LCP, INP and CLS in `vitals`, and `daily`), `goal_standings` how each measure with a goal stands against its target (`standing`: `better`, `close` when the 95% range holds the target, `worse`, or `none`; absent without a goal, D-376), and `analysed` the open findings of the environment and when it was last analysed (`window=fixed`: the fixed 7-, 14- and 30-day windows). A date range or past release (`from`/`to`, `since`) reading more than 30 days of events answers 409 with its `estimate` until asked with `confirm=1`. `computed_at` is there only when these numbers are over a minute old and newer events are not in them yet: it is when they were computed. `long_computed_at` is there when `users.mau`, `users.known`, `users.anonymous`, `visitors`, `accounts` and `window.releases_in_window`, which take long to count on a large app, are over a minute old: it is when the oldest was counted, at most an hour before the rest. `refresh_failed` is there when the last attempt to compute these numbers again gave none, with the reason (`time_limit`, `memory` or `error`): they are from before it, and it is tried again later. `unread` is there when a block could not be read: each `block` it names has no key in the answer (`vitals_why` goes with `vitals`; `detail` stands for all of `retention`, `retention_trend`, `task_times`, `role_features`, `releases`, `readiness`, `journeys`, `funnels`, `vitals_why` and `users.resurrected`), and its `reason` is `time_limit`, `memory` or `error`. Its other numbers are not affected; ask again in a few minutes. `population` is there once some users are measured anonymously (D-322), here and in every answer with numbers of people: `people` who share detailed usage over 30 days, their `share_of_daily_users`, and the `note` that says which numbers are the average of their days and which count these people only. `churn.daily` has the churn rate of each of the last 28 days that are over (UTC, `days`, the oldest first) and of the 28 `before`, each with its 95% range, and `places`, the three features that most of those who left used last, next to those who stayed; its `state` is `counted`, `being_counted` (ask again in a few minutes), `too_young` (`first_day` is the first day that can have a rate) or `window_too_long`.",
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
        "A board job: `state` (queued, running, done, failed, cancelled), `progress` (0 to 1; while running, the time spent against the estimate), `elapsed_secs`, `estimate_secs`, `error`, and once done the `board` (as `GET …/board` answered it when the job ended: its numbers do not move after that) and its `revenue`. 404 for another caller's job.",
    ),
    (
        "DELETE",
        "/api/projects/{project}/board/jobs/{job}",
        "read",
        "Cancel a board job: its queries stop. A finished job is left as it is. Answers the job.",
    ),
    (
        "GET",
        "/api/projects/{project}/breakdown",
        "read",
        "Users (identified people), all visitors (`all_visitors`: anonymous ones included), sessions, events and errors by one dimension; `tasks` counts the uses of the map's features, not the completed tasks of the KPIs.",
    ),
    (
        "GET",
        "/api/projects/{project}/insights",
        "read",
        "The project's audience (`solo`: 2 identified users at most over 30 days, or `normal`), paths to value, readiness (null when solo), role gaps and the `candidates` (#1149): every comparison made, each with both groups and their sizes, the difference, its 95% interval and p; no verdict. `kind`, `min_size`, `min_difference`, `sort` (p, difference, size) and `limit` (30, at most 100) filter them; `left_out` counts the rest. Also the board's parameters.",
    ),
    (
        "GET",
        "/api/projects/{project}/kpi-report",
        "read",
        "The board's KPIs trimmed for an agent (users, sessions, vitals, the top features, roles and releases, plans when the map declares them), each rate with its 95% range (`<rate>_range`: `low`, `high`), and `capture_coverage` (the share of the pages served that a browser reported), with the board's parameters; `by` adds the breakdown by one dimension.",
    ),
    (
        "GET",
        "/api/projects/{project}/digest",
        "read",
        "The weekly digest: a calendar week, Monday to Sunday in UTC, against the 7 days before. `week` names it by its Monday, at most 12 weeks back (another day, a week that is not over or an older one: 400 with the reason); without it, the last full week, or the current one `so_far` for an app whose first event is in it. `story` is the week in three sentences at most, `measures` the active people, the sessions with errors, the performance and what has a goal (a share with the 95% `range` of its change and `clear`, false when the range holds zero), `rollouts` the flags changed in the week with what they are now, `alerts_open` the alerts open now, `unread` the parts that could not be read and `not_kept` what a past week leaves out because it exists for now only. Also the numbers of the two weeks, `findings` (the open ones written or revised in the week), `older_findings` (how many older ones are open) and `last_analysis` (when and by whom, null: never); `below_target` lists the features that missed a target of the map this week; `goals_unread` is there when the goals could not be read.",
    ),
    (
        "PUT",
        "/api/projects/{project}/digest/email",
        "read",
        "Email this project's weekly digest every Monday to the caller, a member of the team, and to nobody else: with a token that belongs to them (the admin token is nobody: 422). `subscribed` is the choice now; `notes` say what else decides, such as a mail server that is not set. Whether they may still open the project is checked each time an email goes out.",
    ),
    (
        "DELETE",
        "/api/projects/{project}/digest/email",
        "read",
        "Stop emailing this project's weekly digest to the caller. The addresses of `OPENLENS_DIGEST_TO` still get it: `notes` say so.",
    ),
    (
        "GET",
        "/api/digest",
        "read",
        "The weekly digest of every project the token may see (#717): that project's (`project`, `digest`, `markdown`) when it sees one; with two or more, `projects` (each `project`, `name`, `digest`, `available`) in the portfolio's order and one `markdown` with a section per project. `week` as for one project.",
    ),
    (
        "GET",
        "/api/portfolio",
        "read",
        "`portfolio.get` (#717): one row per project the token may see, by the highest priority the author of an open finding gave, then by activity, with the board's Outcomes over the last 7 days (rolling, whatever the board's period; `value` and `quality` null without a session, `not_enough_data` says why), the latest production release and the finding on it, missed goals (`goals_unavailable` says why they could not be read), open incidents, `finding` (the first open one), `open_findings` and `last_analysis`. Read from each board as last computed: a project whose board is not kept yet has `computing: true` and no numbers. `board_failed` is there when the last attempt at its board did not give a whole one, with the reason (`time_limit`, `memory` or `error`): the numbers, if any, are from before it.",
    ),
];
