//! The API routes about releases, their impact and their delivery.

/// `(method, path, scope, summary)`, one line per route.
pub(super) const ROUTES: &[super::Route] = &[
    (
        "GET",
        "/api/projects/{project}/releases",
        "read",
        "Releases per environment over 90 days (`env` for one): state (rolling out, live, superseded, rolled back; failed or deploying for a deploy with no traffic) from the share of daily visitors (logged in or not, without the team unless nobody else came), first and last seen, users (identified people, as the release report counts them), `users_change` (when some users are measured anonymously: the change against the release before in the same environment, made before the rounding), `all_visitors`, time in staging, deploy time and last deploy status; the deploys the deploy hook recorded; when the hook was set up. `changes`, on the newest 10 releases of the environment compared (`env`, else production): how many measures are clearly `better` and `worse` than on the release before it (`with`), as the report counts them, and `compared_at`. Its `state` is `compared`, `not_compared_yet` (the server compares it now: ask again in a few minutes), `no_release_before` or `failed` (tried again later); `changes_left_out` is how many older releases have none. `read_from`, when present: the first day whose visitors were read; the older days did not fit in one read. `kept_per_day`, when present: there are more releases and days than one read returns, and states and shares rest on that many releases a day at most, those with the most people first, with a part for every environment.",
    ),
    (
        "GET",
        "/api/projects/{project}/releases/{release}/report",
        "read",
        "One release (`env`: its environment, production by default) compared with the days before it (`before_days`, 1 to 28, default 7) or with another release (`with`): numbers, no verdict (#1145). Every check has its value before and after, the difference, its 95% interval and p-value for a share, and both samples (sessions with errors, bounce, tasks, Web Vitals, features with a success event, goals and guardrails, server routes, restarts, the share of the people who used each feature, its sessions with an error on it, and the visits that did well). `higher_is_better` says which way a measure is better, absent when it has none; `clear` is `better` or `worse` when the interval leaves out 0, absent otherwise. `better`, `worse`, `unclear` and `without_range` count the measures, each once: they say how many moved, not what the release is worth. Then the new error groups, the releases that touched each feature, and the `finding` recorded on it.",
    ),
    (
        "POST",
        "/api/projects/{project}/releases",
        "write",
        "Record a release from the deploy step (`{release, commit?, from?, environment?, first_commit_at?, dry_run?}`; `openlens-cli release`): a succeeded deploy with its commit range, from `from` or the environment's previous deployed commit to `commit`. Idempotent: the same commit recorded again in the same environment adds nothing and answers `duplicate: true` with the stored release. After a rollback, record the release that is back: the next range then starts at its commit.",
    ),
    (
        "POST",
        "/api/projects/{project}/impact",
        "read",
        "The impact of a change before its merge (`{paths, environment?}`; `openlens-cli impact`, #1089): the features its files touch, found through the map's `paths`; the people, accounts and revenue behind them over 30 days, each counted once; and `guardrails`, the measures to read first once it ships, each with its value now, its sample, the 95% interval of a share and the map's target. `state`: touched, no_feature, no_paths or no_map. `markdown` says the same, for the app's CI to post on the pull request. Numbers, never a verdict; no person or account is named. Up to 3,000 files; those past it are in `skipped`.",
    ),
    (
        "PUT",
        "/api/projects/{project}/impact/{commit}",
        "write",
        "Record the impact of a change (`{paths, environment?}`) against the commit that ships it (7 to 64 hex digits); `openlens-cli release` does it from the deploy step. The release recorded with that commit then lists the guardrails first, in `armed`. The server reads the numbers itself. Recorded once per commit and environment: a second call answers `duplicate: true` with the first one, whose values are from before the release. The last 200 are kept, for 90 days.",
    ),
    (
        "GET",
        "/api/projects/{project}/delivery",
        "read",
        "Delivery metrics per environment over `days` (1 to 90, default 90; `env` for one): deploy frequency (succeeded deploys from the deploy hook, else releases reaching live), lead time from first commit to live (unknown until a commit range is recorded), change failure rate (failed or rolled-back deploys and releases, and releases a finding says regressed) and time to restore, as medians in seconds. `read_from`, when present: the first day whose traffic was read; the older days did not fit in one read.",
    ),
    (
        "POST",
        "/api/projects/{project}/deploy-hook",
        "write",
        "Make or rotate the project's deploy hook URL (`/hooks/deploy/<secret>`, shown in this response only; the previous URL stops working). The hook takes Coolify, Vercel, Netlify, Render, GitHub deployment_status, Argo CD, Flux and Fly notifications, or `{status, release?, commit?, environment?, at?}`.",
    ),
    (
        "PUT",
        "/api/projects/{project}/sourcemaps/{release}/{bundle}",
        "write",
        "Upload a source map for a release.",
    ),
];
