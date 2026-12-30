//! The API routes about alerts, their channels and their rules.

/// `(method, path, scope, summary)`, one line per route.
pub(super) const ROUTES: &[super::Route] = &[
    (
        "GET",
        "/api/projects/{project}/alert-rule-history",
        "read",
        "The last 50 changes of the rule `?key=` (of every rule without it), newest first: id, key, `at`, `by`, `action`, `reason`, the rule `before` and `after` in words, and the fields that `moved` with both values.",
    ),
    (
        "GET",
        "/api/projects/{project}/alert-rule-drafts",
        "read",
        "Rules to choose from (#1141): the drafts stored, then those the app's last 28 days suggest: `key`, `words`, the fields (`rule`), the numbers behind it (`evidence`) and its `replay` (`times` it would have fired, over `days`, the latest `firings` with their dates, `points`: the worst value of each day, 28 at most, beside the `limit`; `read` false and a `note` when it says nothing). Under 14 days of history the values are left empty. `?tz=` for the hours and dates, `?dismissed=true` for the refused ones too. `complete` is false when a draft may be missing: the time ran out, or something could not be read. `at` is when they were computed. Nothing is stored or sent.",
    ),
    (
        "GET",
        "/api/projects/{project}/alert-rule-replay",
        "read",
        "How often a rule would have fired over the last 28 days: `?fields=` (a JSON object, as the PUT takes it, 4096 bytes at most) over the rule or draft `?key=`, or over a new rule. Answers the rule in `words`, its fields, a sentence (`text`) and the `replay`: when it would have fired, and `points`, the worst value of each day (`day`, `value`: percent for a rule that compares, minutes for a silence, else the unit of the rule; a day on which nothing was judged has none) beside the `limit`. `?tz=` for the dates.",
    ),
    (
        "GET",
        "/api/projects/{project}/alerts",
        "read",
        "Alert settings: the alerts that need no rule, quiet hours, the probe's path, email. `email_delivery` is the last alert email: `state` (`not_set_up` when this server has no SMTP, `none` when no alert email was sent yet, `delivered`, `failed`), `at` (Unix seconds), `rule` and `error`. Webhooks and ntfy topics are alert channels (`/alert-channels`).",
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
        "The instance's alert channels (#800) and every project's own: `channels` with id, project (none for the instance's), kind (`webhook` or `ntfy`), target (masked: host and end of the path, never the whole secret), label, `format` (and `detected`), `chat_id`, `headers` (names only), `key_set`, `routing` (see the add), `failed_in_a_row` (messages not delivered in a row; 5 or more flags the channel on the setup card and the board) and `log` (the last 20 attempts: at, project, rule, attempt, status, error, excerpt). A token limited to some projects gets the attempts and the project ids of those only.",
    ),
    (
        "POST",
        "/api/alert-channels",
        "admin",
        "Add an instance alert channel, which every project inheriting it uses: `target` (an https:// webhook URL, an ntfy topic or topic URL), `kind` (detected when absent), `label`, `format` (`slack`, `discord`, `teams`, `google_chat`, `mattermost`, `telegram`, `ntfy`, `generic`, `pagerduty`, `opsgenie`; detected when absent; the last two open incidents, so they get alerts only, not the notices), `chat_id` (Telegram), `headers` (`[{name, value}]`, at most 5), `key` (the HMAC key of `generic`, Telegram's bot token, ntfy's access token, PagerDuty's routing key, Opsgenie's API key), `routing` (which alerts it takes, every field optional: `rules` among `down`, `cert`, `regressions` (goal guardrails), `budget`, `jobs`, `status`, `rules` (alert rules), empty for every rule; `environments`, empty for production and every monitored one; `projects`, ids, instance channels only, empty for every project; `min_severity` `info` (default), `warning` or `critical`; `resolutions` (default true); `quiet_hours`, false to get non-urgent alerts during quiet hours at once (default true)). At most 10. Answers the channel, masked: header values and the key are never shown again.",
    ),
    (
        "PATCH",
        "/api/alert-channels/{id}",
        "admin",
        "Change any alert channel's `label`, `target` (and `kind`), `format` (`\"\"`: detected), `chat_id`, `headers` (they replace the stored ones; `[]` removes them), `key` (`\"\"` removes it) or `routing` (replaces the stored one; its absent fields take their default); absent fields keep their value. A `target` on another server is refused until the stored `headers` and `key` are given again or removed: they are never sent there.",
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
        "Send one test message on one channel, once: the `status` and the start of the answer (`excerpt`), or the `error`; recorded in its log. PagerDuty and Opsgenie get the event that closes a test incident, so nobody is paged.",
    ),
    (
        "GET",
        "/api/projects/{project}/alert-channels",
        "read",
        "A project's alert channels: its own, then the instance's with `inherited` and `active` (false when the project replaced them, or the channel's routing serves other projects); `inherit` says whether it uses the instance's. A token limited to some projects gets the `log` and the routing of those only.",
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
];
