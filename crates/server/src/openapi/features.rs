//! The API routes about the feature map and what is said of a feature.

/// `(method, path, scope, summary)`, one line per route.
pub(super) const ROUTES: &[super::Route] = &[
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
        "PUT",
        "/api/projects/{project}/feature-map/churn-window",
        "write",
        "Change one value of the map, `churn_after_days`: `days`, 1 to 365. Everything else is kept, comments included, in a new version. With `seen`, the version you read, nothing is saved when somebody saved another one since. Answers the `version` in force, the `days`, the value `before` (null: the default, 14) and whether it `changed`. Write the same value in the file of the repository: its next push replaces this one.",
    ),
    (
        "GET",
        "/api/projects/{project}/feature-map/health",
        "read",
        "Map health: `coverage` (the share of pages and clicks a feature claims), `warnings` (their count), `findings`, each with its `numbers` and a YAML fix (`findings_left_out`: how many more), the ways to cut the features that usage suggests (`candidates`, numbers without a verdict), and the events the map declares with what arrived in 30 days (`declared_events`). `partial`, when present, says in words what was measured on part of the 30 days only.",
    ),
    (
        "GET",
        "/api/projects/{project}/feature-map/relations",
        "read",
        "Relations inferred between features from 30 days of sessions: lift, which comes first, and the success of the second with and without the first (difference, 95% interval, p; null with a `solo` audience). `feature`, `min_together`, `min_difference`, `sort` (together, lift, difference, p) and `limit` (50, at most 200) filter them.",
    ),
    (
        "GET",
        "/api/projects/{project}/feature-map/overview",
        "read",
        "Map health's coverage, warnings, features, areas and adoption ladder, each rate with its 95% range (`<rate>_range`), without the findings. `partial`, when not null, says in words what was measured on part of the 30 days only.",
    ),
    (
        "GET",
        "/api/projects/{project}/feature-map/suggestions",
        "read",
        "The map changes map health suggests (its findings with a fix), each with its evidence and patch; `limit` from 1 to 50 (default 10). `partial` as in the overview.",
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
        "/api/projects/{project}/features/{key}/health",
        "read",
        "A feature's health in numbers (#1062, #1147), no verdict: `summary` (who uses it, and how many of its targets it meets), `missed` (each target of the map it misses, with its value and sample), `facts` (its success event, the sessions with an error on its pages, its first friction, its slowest page with the cause, its ratings, each with its sample), `unchecked` (what could not be read), `signals` (the tiles), `targets` (met, missed or unchecked, with the 95% interval of a share), and `pages` (a page is a route: `/orders/:id` for every order; the slowest first, each with `performance`: the visits that sent a Web Vital on it, `visits`, and the share of them that did well there, as on the board; for a slow one `cause` has the part that weighs most, `part_ms` of `load_ms`), `measures.performance` the same over all of them, `roles` and `frictions`. Use, errors, speed and feedback over the last 30 days against the 30 before, frictions over the last 14 days. `env` picks the environment (production by default).",
    ),
    (
        "GET",
        "/api/projects/{project}/features/{key}/trend",
        "read",
        "One feature day by day (#1362), over the last 28 whole days or from `from` to `to` (`YYYY-MM-DD`, 90 days at most), with as many days before. `users`, `share` (of the active users), `finished` (the share of its users who reached its success event; null without one), `error_sessions` (the share of its sessions with an error on it) and `performance` (the share of the visits measured on its pages that load fast, react fast and stay still there, as on Home; no value without one). Each has `value`, `before`, `daily` and `daily_before` (one value per day of `days` and `days_before`, null when there was nothing to count); a share also has `of`, its 95% `range` and the range of its `change`, and, when a goal or a target of the map is on it, `against` and `standing` (`better`, `close` when the range holds the target, `worse`). `unread` names the parts that could not be read. `env` (production by default), `role` and `release` filter it.",
    ),
    (
        "GET",
        "/api/projects/{project}/handbook",
        "read",
        "The product handbook (#1081): every feature of the map grouped by area, with its purpose, owner (mapped to a team member's display name, or why not; `owner_news` is what they hear), the outcomes it serves, stage, expected use, the users' words, targets, its health as the feature page gives it (read in the background and kept an hour; `health_read_at` is empty while it is being read), the latest releases that touched its code and the tickets that name it, its pages (`routes`), its running `goals`, how many recommendations wait for a decision on it (`waiting`) and who uses and finishes it as Home shows it (`use`, over `use_period`, read with the health; no `finished` without a success event). `goals` and `waiting` are null when they could not be read. `without_owner` lists the features whose owner the map leaves empty, not those whose owner is no team member. Feedback is counts and the mean rating, never the texts. `markdown` says the same. `env` picks the environment (production by default).",
    ),
    (
        "GET",
        "/api/projects/{project}/subtraction",
        "read",
        "The subtraction review (#1082): what each feature costs against what it gives. Effort: per feature, the releases of the environment deployed in the last 60 days (`days`, 1 to 90) that changed its code and the files they changed (matched through its `paths`, following `renamed_from`), or `effort_unknown` with why (no GitHub link, no release, none matched, no `paths`). Value: map health's uses, users and success over 30 days (and the 30 before), the share of the active users, accounts, the revenue of its success event (`revenue_unread` when it could not be read) and `retention` (how many of those who used it in their first week stayed, against the others). No verdict: beside the numbers, the feature's `stage`, `cadence`, `added_days` and the open `finding` on it, with an open finding first, then the least used. `retire_steps` say how to retire one as a measured change. Counts only, no commit author. `env` picks the environment (production by default).",
    ),
    (
        "GET",
        "/api/projects/{project}/brief",
        "read",
        "The change brief (#1088): what a coding agent reads before it touches a feature (`feature`, a former key counts) or a set of files (`path`, repeated, from the repository root; 100 at most), or both. Files resolve to features through the map's `paths`; a file in none is listed in `unmatched` with the advice to add its folder to a feature's `paths`. For each feature concerned, 5 in full (the feature asked first, then the most files; the others in `also` with their file counts): purpose, owner, outcomes, stage, success event, its health as `features.health` measures it, in counts (users, roles, task completion, sessions with errors, feedback count and mean, Not great answers on its pages, targets, the top 3 frictions with their page, element and one example session; an error's message is left out), the latest releases that changed its code, the tickets that name it, the flags active while it was used, the goals that name it, and `watch`: what the release report and the goals will compare once the change ships. Counts only: no distinct id, account, email or feedback text. `env` picks the environment (production by default).",
    ),
    (
        "GET",
        "/api/projects/{project}/journeys",
        "read",
        "The journeys people really take, as a spec for end-to-end tests (#1093; `openlens-cli journeys`). Per success event of the map, over the 5,000 most recent sessions of 30 days: the most frequent paths into it (10 at most), each with its pages, the names of the clicks on them, how often it is taken and how often it succeeds; `covered` is the share of the successful sessions the paths account for. Anything fewer than 3 people did is left out; no typed value, id, element id or query string. `env`: production unless given.",
    ),
    (
        "GET",
        "/api/projects/{project}/feature-map/features/{key}",
        "read",
        "One feature: its context and numbers. `partial`, when present, says in words what was measured on part of the 30 days only.",
    ),
];
