//! The API routes about tickets, next actions, approvals, goals and the timeline.

/// `(method, path, scope, summary)`, one line per route.
pub(super) const ROUTES: &[super::Route] = &[
    (
        "GET",
        "/api/projects/{project}/tickets",
        "read",
        "The issues recorded for findings, the release that shipped each, what the finding on each concludes (`outcome`: conclusion and reason; `concluded`: `by`, `at`, `finding`, `days`), and the learning log's counts. Outcomes OpenLens judged itself before 0.19 have `by` `OpenLens`.",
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
        "Record the issue an agent filed for a finding (`kind`, `subject`, `url`, optional `number`, `flag`, `closed` (the day it was closed, YYYY-MM-DD, in your time zone or UTC), `prediction`), so OpenLens follows it to its release and can measure it. OpenLens opens no issue.",
    ),
    (
        "GET",
        "/api/projects/{project}/next-actions",
        "read",
        "Next actions: the open findings that call for an action and the missed goals, by the priority the author gave, each with its state (new, proposed, needs_evidence, approved, shipped, learned) and a `mark` of what it says: the page sends it back with a decision, which is refused when the action changed in between (D-325); `state` keeps one state. `last_analysis` says when the app was last analysed and by whom (null: never).",
    ),
    (
        "GET",
        "/api/projects/{project}/next-actions/history",
        "read",
        "Every approval and dismissal, newest first, 50 a page (`page`, from 1), and the tickets recorded without a decision (`decision`: `none`). Each has its `state` (`under_way`, `shipped`, `dismissed` or `dropped`, closed without being done), its `issue`, its `release`, the `reason` of a dismissal, the `conclusion` somebody recorded, and `measure`: the value `before`, the one `expected`, the value `now` with its 95% range (`low`, `high`) over `days`, and `standing`, how it stands against the one expected (`better`, `close`, `worse`, or `none` without a range or an expected value). The values are stored once a day, 90 days at most after the release: no event is read. `missing` says why there is none. `counts` has the decisions per state, `calibration` how many predictions were `right` of those `judged`. `state` keeps one state (`all`).",
    ),
    (
        "GET",
        "/api/projects/{project}/next-actions/{action}/curve",
        "read",
        "The curve of a next action, read apart from the list: `days`, the last 28 closed days, and `previous`, the 28 before, each with a `value`, null for a day that was not measured. It draws the users a day of the feature that a finding is about, or the KPI of a missed goal (`dau`, `error_rate`, `bounce_rate`, `task_completion`); `curve` is null for any other.",
    ),
    (
        "POST",
        "/api/projects/{project}/next-actions/{action}/propose",
        "read",
        "Propose to work on a next action (`title`, a question of 80 characters at most that a person answers with yes, `work`, the amount of work in 40, `expected`, the `value` of a `metric` `by` a day, `retire`, true to remove the feature that the finding is about, `note`, `options` of `what` and `cost`, `recommendation`, `paths` the change touches, and a `prediction` with a `write` token), or, with a `write` token, answer one a person `asked` more about: its ticket is drafted and kept, nothing is posted. A `write` token replaces the proposal of a `read` one; any other stays. A person approves it on the Next actions page.",
    ),
    (
        "GET",
        "/api/projects/{project}/unreadable",
        "admin",
        "What the project stores and cannot read any more (D-327): `unreadable`, each `document` with the `error`, a `mark` and its `content` as stored; `set_aside`, the contents of those started again, each kept `until` a date, or until a person of the project is erased. Refused to a project-limited token.",
    ),
    (
        "POST",
        "/api/projects/{project}/unreadable/{document}/reset",
        "admin",
        "Start a document that cannot be read again from an empty one (`{\"mark\": \"…\"}`, the one the list gives). Its content is set aside for 90 days at most, and is in the answer. 422, and nothing changes, when the document can be read or holds something else by now. Refused to a project-limited token.",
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
        "File an approval request (`command`, `input`, `why`): one prepared command (`status_page.set`, `instance_status_page.set` with a token for every project, `alert_channels.add` without key or headers, `announcements.send`, `mood.set`, `orders.set`, `tickets.target`), checked now, run when an instance admin approves it on the project's Setup progress page. Secrets are refused.",
    ),
    (
        "GET",
        "/api/projects/{project}/goals",
        "read",
        "Goals and their progress: value, target, `gap`, days left, the projection at the deadline when there are 3 points, a status that is a fact (reached, missed, open or not measured), and `standing`, the value against the target (`wanted`, in words): `better`, `close` (the target is inside the 95% `range`), `worse`, or `none` without a value or a known range (D-376). `n` is what a share is out of. `past_goals` holds the goals that ended, each with the value of its last day (`goal.ended`), written once; `last_value_pending` says that a goal is past its deadline and that value is still to be read. `suggestions` holds each measure a goal can be set on, those of Home first, with `suggested_target` and its `best` value so far; `objectives_unread` is there when the objectives could not be read.",
    ),
    (
        "POST",
        "/api/projects/{project}/goals",
        "write",
        "Set or remove a goal.",
    ),
    (
        "GET",
        "/api/projects/{project}/timeline",
        "read",
        "What changed over the last 90 days, newest first: releases of production first seen and rolled back, flag, survey, feature map and goal changes, alerts and notes. Each entry has its `day` (UTC), `kind` and `text`, then `what` it is about (`release`, `rollback`, `flag`, `survey`, `map`, `goal`, `alert` or `note`), `open` (an alert that is not over), and when known `ends` (the day an alert ended), `link` (the page of what it is about) and `count` (the goals one person set that day are one entry). A rollback has the first day most people were on the older release again, and is left out when no day shows it. `releases_unread` is true when the releases could not be read: they are then missing from the list.",
    ),
    (
        "POST",
        "/api/projects/{project}/timeline",
        "write",
        "Add a timeline note.",
    ),
    (
        "PATCH",
        "/api/projects/{project}/goals/{goal}",
        "write",
        "Change a goal that still runs: `target`, `deadline` or `releases` (counted from today), `owner`, `guardrails` (in place of those it has; `[]` for none). A field left out keeps its value, and so do the goal's id, KPI, baseline and day of creation.",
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
        "PUT",
        "/api/projects/{project}/tickets/target",
        "admin",
        "Set the project's GitHub repository (`repo`, owner/name; empty unsets it): recorded issues on it are followed and get their outcome as a comment. The GitHub token is shared by every project, so this needs an instance admin (refused to a project-limited token): an agent files `tickets.target` with `POST /api/projects/{project}/approvals` instead. The token is set on the Install page of the project's settings.",
    ),
];
