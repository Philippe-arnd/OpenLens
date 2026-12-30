//! The API routes about people, accounts and revenue.

/// `(method, path, scope, summary)`, one line per route.
pub(super) const ROUTES: &[super::Route] = &[
    (
        "GET",
        "/api/projects/{project}/people",
        "read",
        "The people of a period, 50 per page, the last ones active first, then by id. `period` is `week` (7 days), `month` (28, default) or `quarter` (84): whole UTC days ending yesterday. `state` keeps `all` (default: those active in the period), `new`, `back` (active again after a period or more without use) or `left` (active in the period before, not in this one). `q` keeps the people whose id starts with it, or whose account's name does, in any case (200 bytes at most); `search_cut` is true when these accounts have more than 1,000 people, and only the last ones seen were looked for. Each person has `id`, `role`, `account`, `days` (the days they were active in the period), `last_day` (today included) and `state`. An account with fewer than 3 known users is never named nor found (`small_account`). `totals` counts everyone in each state, whatever the search, as `use-shape` does. `page` goes from 1 to 200, `more` says that there is another one. `uncounted_days`: closed days in no number. `env`, `role`, `release` and `internal` filter.",
    ),
    (
        "GET",
        "/api/projects/{project}/people/{distinct_id}",
        "read",
        "One person's profile and recent events, their story over 90 days (`story`), and `activity`, what they did over the last `days` (1 to 90, default 30) in `env`, on the days of `tz` (UTC by default): `days`, each `active` or not (null: not known any more), `sessions` and `sessions_with_errors`, `errors` by feature (without a `key`: on no feature), and `features`, each with its `uses` in the period, `before` in as many days before, and `not_since`, the release that came after their last use when they never used it again. Two numbers and no verdict: one person's counts are too few to call a change. The visits before the sign-in are theirs. `one_day`: this person is measured anonymously, so there is one day at most.",
    ),
    (
        "DELETE",
        "/api/projects/{project}/people/{who}/forget",
        "admin",
        "Erase a person and the anonymous ids linked to them (events, recordings, profile, Ask conversations that name them), or finish an erasure that stopped. `reason`: `leave` (default: what the id sends later is dropped for ever) or `withdraw` (from detailed measurement: what the person does after this call is kept, D-301). Also open to an `erase` token of this project (D-300), which is only told `done`; an admin gets the counts too. 200: done, also for someone unknown or erased before. 429, 5xx or no answer: not known to be finished, send the same call again, after `Retry-After` when there is one. Another 4xx: the call is wrong.",
    ),
    (
        "GET",
        "/api/projects/{project}/churn",
        "read",
        "Churn report: how many left, after how long and where, `comparisons` between those who left and those who stayed (both sizes, the difference, its 95% interval, the p-value; the 20 least likely by chance, `compared` counts all), and `quiet`: the users who have not churned and pass `idle_days` (days without activity, or more) and `min_drop` (fewer active days than in the window before, by this many or more), 0 to 90 each, 100 at most, `quiet_matched` counts them. `env` (production by default), `role` and `release` filter the whole report. `counted_to` is the last day (UTC) that `comparisons`, `compared`, `last_place`, `errors_at_end`, `friction`, `lift`, `by_release` and `winback` cover: they are counted once a day, and the answer waits for them when they are not there yet. The other numbers go up to now. `daily` has the churn rate of each day that is over, as in the board's `churn.daily`. `followed_days` is the longest time that one of the `arrived` users was followed, in days since their first visit (89 at most): `survival` stops there, and the share of a role after 30 days (`by_role`) is null when nobody with it was followed that long.",
    ),
    (
        "GET",
        "/api/projects/{project}/accounts",
        "read",
        "Account health when the app sends `account`, over the last 30 days in one environment (`env`, production by default): per account its known users, active users and their share (and the share over the 30 days before), the weekly return of its users, churned users, each share with its 95% range (`<share>_range`), its plan (the one most of its users have), the `change` of the active share (−1 to 1), its last activity and the days since (`idle_days`). No state is given: `sort` picks the column (`users`, the default, `active`, `change`, `churned`, `last_active` or `name`), `idle_days` keeps the accounts without activity for that many days or more, `min_drop` those whose active share fell by that many points or more; `limit` (1 to 500, default 50) caps the list. `listed`, `active` and `matched` count the accounts before the filters, those with an active user and those the filters keep. Accounts with fewer than 3 known users are only counted, together, under `small`. `truncated`: there are more accounts than one read returns, and `unread` says how many known ones are left out, their activity being unknown. `mood_unread`: how people feel could not be read for every account. When the app sends invitations or `seats`: `team` per account (invitations sent and accepted, seats used and paid, members who reached a success event, days to 3 members) and the app's `invitations` (#1103). When the app's server records subscriptions: `recurring` per account, what it pays a month now and paid 30 days ago (#1102).",
    ),
    (
        "POST",
        "/api/projects/{project}/subscriptions",
        "write",
        "Record what a subscription became (`subscriptions.record`, #1102), from the app's server on its billing webhooks, with an API token: the public capture key is refused. `account` (as `identify` names it), `amount` (what one period costs, seats included, in units of the currency: 49.9, not 4990), `currency` (ISO code), `status` (`trialing`, `active`, `past_due`, `paused` or `canceled`), and optionally `subscription` (its id; the account when absent), `plan`, `interval` (`month`, the default, `quarter` or `year`), `seats`, `at` (RFC 3339; now when absent) and `environment` (production when absent). Any other field refuses the call, as does a value with an email address or a card number. Sending the same state twice adds nothing (`recorded: false`).",
    ),
    (
        "GET",
        "/api/projects/{project}/recurring-revenue",
        "read",
        "Recurring revenue (#1102) of one environment (`env`, production by default), from the recorded subscriptions: per currency (one when the map's `revenue:` rates convert them), the last 12 calendar months (UTC) with `start`, `new`, `resurrected`, `expansion`, `contraction`, `churned` and `end`, `quick_ratio`, `net_retention` and `gross_retention`; `by_account` for accounts of 3 known users or more (`limit` 1 to 500, default 50) with what each pays now, 30 days ago and at each month's end, the others together in `small`; and `behaviour`: the features used by the accounts that pay more than 90 days ago against those that pay less, in counts (`behaviour_unread` when the events could not be read). `moved`: the accounts of 3 known users or more whose amount changed in 30 days, the largest change first (`limit` too, `moved_more` beyond it), each with its `kind` (`new`, `back`, `more`, `less`, `left`), the date, the plan and the seats now and 30 days ago, its known `users` and those `active` in 30 days (null when not known); the others together in `moved_small`. `first_payment`: when the project's first payment was seen in production. Empty, with a note, without a subscription.",
    ),
    (
        "GET",
        "/api/projects/{project}/churn/flags",
        "read",
        "Flags made from the quiet users of the churn report, with how many treated and held-out users were active in the last 7 days. With `env`, `role` or `release`, only the activity under these filters counts (`env` is then production by default); without any, all of it.",
    ),
    (
        "POST",
        "/api/projects/{project}/churn/flags",
        "write",
        "Make a flag, off, listing the quiet users that `idle_days` and `min_drop` keep (at least one is required) with a control group (`holdout`, percent, default 20, at most 50). `env` (production by default), `role` and `release` filter as in `GET …/churn`: with the same values, the flag lists the same users.",
    ),
    (
        "GET",
        "/api/projects/{project}/acquisition",
        "read",
        "Users, never-linked visitors, signups and signup rate per channel, source, campaign, referrer or page they landed on (`by`: `channel`, `source`, `campaign`, `referrer`, `page`), first or last touch (`touch`). `steps`: visitors, accounts created in the 90 days, and of these accounts those with a first success and those who came back on another day, for the whole project, with `accounts_without_landing` in no row. By channel, `names` are the 3 campaigns or sites that brought the most people, from 3 people on, and `others` counts the rest. By page, 200 pages at most (`more_pages`). In an app with people measured anonymously, `visitors` is those of an average day, and somebody signed in anonymously is in no column.",
    ),
    (
        "GET",
        "/api/projects/{project}/lifecycle",
        "read",
        "Visitor, account created, invited, activated, paid and retained: the stages with data, the visitor → account rate (a lower bound), the existing users (signed up before the window, active in it), optionally per `by` (channel, role, plan, release).",
    ),
    (
        "GET",
        "/api/projects/{project}/audience",
        "read",
        "Devices, browsers, countries and languages of all visitors with a page view in the last 30 days, logged in or not (`all_visitors`), and how many of them are users (`users`). `days`, when the app measures some users anonymously: the same counts with each person once a day, before the average; make shares from these.",
    ),
    (
        "GET",
        "/api/projects/{project}/live",
        "read",
        "Who is on the app now: users and all visitors of the last 5 and 30 minutes, and per role, release, feature and page `[value, users, all visitors]`. `minutes`: the users and all visitors of each of the last 30 minutes, the oldest first, a zero when nobody came, `over` false for the current one (somebody there for several minutes is in each, so they do not add up to people). `today`: the same two since midnight in `tz`, at most a minute old (null when it cannot be read). `error_sessions_30m`: sessions with an error; `errors_by_feature`: the errors and sessions per feature, `feature` null for the errors on none. `events` are the latest of the last 30 minutes (30 at most), or of the last 24 hours when nobody came in them.",
    ),
    (
        "GET",
        "/api/projects/{project}/rhythm",
        "read",
        "The app's rhythm (#1098): how often people come back, over the last 90 days (UTC days), for the app (`app`) and per feature of use (`features`, the most used first, 100 at most). `median_days` is the median, over the people active on 3 days or more (`sample`, of `used_by`), of the mean days between two active days, with its 95% range (`low`, `high`); `rhythm` is `daily`, `weekly` or `monthly` when the whole range gives the same one, else null and `why`. A feature has its `declared` cadence and whether the learnt one `differs`. `windows` are the periods that fit (`period_days`, `churn_after_days`, `cohort_days`; `learnt` false: today's windows). A measure: no number changes by itself, and `churn_in_force` is the churn window in use. `unavailable_days`: closed days not counted per feature; `uncounted_days`: those of them that count for the app neither. `env`, `role`, `release` and `internal` filter.",
    ),
    (
        "GET",
        "/api/projects/{project}/use-shape",
        "read",
        "The shape of use (#1105). `active_days`: how many people were active on 1, 2 … N days of the last period, and the same per role (`roles`) and feature (`features`), 12 of each at most, those with 3 people or more. `growth`: per period (12 weeks, 5 times 28 days or 2 times 84), oldest first, the people who are `new`, `back`, `stayed` or `left`; `change` is always `new` + `back` − `left`, and `quick_ratio` is (`new` + `back`) ÷ `left`. `accounts`: the same for the accounts, when the app sends `account`. A period is 7, 28 or 84 whole UTC days ending yesterday: the one that fits the app's rhythm (`period_from`: `rhythm`, or `default` when it is not known), or `period` = `week`, `month` or `quarter`. `feature` or `account` keeps one (422 for an account with fewer than 3 people). `unavailable_days`: closed days not counted per feature; `uncounted_days`: closed days in no number of everyone. Counts only. `env`, `role`, `release` and `internal` filter.",
    ),
];
