//! OpenLens tools for the MCP server (`openlens-cli mcp`).
//!
//! Every tool goes through the same HTTP API as the CLI ([`Api`]). Tools
//! that read files only accept paths inside `--automation-read-root`.
//! The server serves the tools of one profile (`--profile`, D-115).

use std::path::{Path, PathBuf};

use openlens_mcp::{Effect, ToolSpec, Tools};
use serde_json::{Value, json};

use crate::mcp_profile::Profile;
use crate::mcp_schema::with;
use crate::{Api, Body};

/// The MCP tools, over any [`Api`] (the CLI's HTTP client, a test fake).
pub struct OpenLensTools<A> {
    /// The API every tool calls.
    pub client: A,
    /// None over HTTP (`/mcp`): no file access at all (rule 15).
    read_root: Option<PathBuf>,
    // Reserved for tools that write (exports): enforced from day one.
    _write_root: PathBuf,
    profile: Profile,
}

impl<A: Api> OpenLensTools<A> {
    /// The tools of `profile`, reading files under `read` only.
    pub fn new(client: A, read: &Path, write: &Path, profile: Profile) -> Result<Self, String> {
        let canon = |p: &Path| {
            p.canonicalize()
                .map_err(|e| format!("{}: {e}", p.display()))
        };
        let read_root = canon(read)?;
        let write_root = canon(write)?;
        for r in [&read_root, &write_root] {
            if !r.is_dir() {
                return Err(format!("{} is not a directory", r.display()));
            }
        }
        Ok(Self {
            client,
            read_root: Some(read_root),
            _write_root: write_root,
            profile,
        })
    }

    /// The tools of `profile` with no file access (the HTTP endpoint).
    pub fn without_files(client: A, profile: Profile) -> Self {
        let (read_root, _write_root) = (None, PathBuf::new());
        Self {
            client,
            read_root,
            _write_root,
            profile,
        }
    }
}

/// Rows the `sql` tool returns when the agent gives no `limit`, and the
/// most it may ask for: one call must not flood the agent's context (#687).
const SQL_DEFAULT_ROWS: u64 = 200;
const SQL_MAX_ROWS: u64 = 1000;

/// The `sql` tool's result: at most the agent's `limit` rows (default
/// [`SQL_DEFAULT_ROWS`], at most [`SQL_MAX_ROWS`]), saying when it cut.
fn capped_rows(mut rows: Vec<Value>, args: &Value) -> Value {
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map_or(SQL_DEFAULT_ROWS, |l| l.clamp(1, SQL_MAX_ROWS));
    let total = rows.len();
    rows.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    if rows.len() < total {
        return json!({
            "truncated": true,
            "shown": rows.len(),
            "total": total,
            "hint": "add LIMIT or narrow the period / filters, or pass a larger `limit`",
            "rows": rows,
        });
    }
    json!({ "rows": rows })
}

fn s(args: &Value, k: &str) -> Option<String> {
    args.get(k).and_then(Value::as_str).map(str::to_owned)
}

/// A path segment or query value, percent-encoded (RFC 3986 unreserved
/// characters kept). Every value an agent passes goes through it before
/// it reaches a URL (#667).
fn enc(v: &str) -> String {
    v.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// The project id as a path segment, percent-encoded.
fn project(args: &Value) -> String {
    enc(&s(args, "project").unwrap_or_else(|| "default".into()))
}

fn ok_or(status: u16, v: Value) -> Result<Value, String> {
    if (200..300).contains(&status) {
        Ok(v)
    } else {
        Err(crate::api_error(status, &v))
    }
}

impl<A: Api> OpenLensTools<A> {
    /// Every tool, whatever the profile.
    fn every_tool() -> Vec<ToolSpec> {
        let proj = with(json!({}));
        let mut tools = vec![
            ToolSpec {
                name: "guide",
                effect: Effect::ReadOnly,
                description: "The wiring guide: how to connect an app to OpenLens so the PM's first login shows a populated board. Read this first.",
                input_schema: json!({"type":"object","properties":{}}),
            },
            ToolSpec {
                name: "projects",
                effect: Effect::ReadOnly,
                description: "List projects with their capture keys.",
                input_schema: json!({"type":"object","properties":{}}),
            },
            ToolSpec {
                name: "init",
                effect: Effect::Additive,
                description: "Create a project; returns the capture key, the snippet to add to the app and, under keep_it_running, the deploy hook URL (shown only here: store it as a secret at once) and the steps that measure every release. A project has no time zone: pages follow each reader's zone, the API counts days in UTC (D-137).",
                input_schema: json!({"type":"object","properties":{"name":{"description":"The project's name, shown in the dashboard","type":"string"}},"required":["name"]}),
            },
            ToolSpec {
                name: "lint_feature_map",
                effect: Effect::ReadOnly,
                description: "Validate an openlens.features.yaml (`file`, relative to the read root, or its text as `content`) and check it against the app code under `src` (default: the read root). The HTTP endpoint (`/mcp`) reads no file: pass `content`; it checks the map only and says so (`code_checked: false`). Clicked buttons with no data-feature show only in usage: map_health lists them (finding `fallback`).",
                input_schema: json!({"type":"object","properties":{"file":{"description":"Path of openlens.features.yaml, relative to the read root","type":"string"},"content":{"description":"The text of openlens.features.yaml, instead of file","type":"string"},"src":{"description":"Directory of the app code to check against, relative to the read root (default: the read root)","type":"string"}}}),
            },
            ToolSpec {
                name: "push_feature_map",
                effect: Effect::Destructive,
                description: "Upload openlens.features.yaml (`file`, relative to the read root, or its text as `content`; over `/mcp`, `content` only) as the project's new feature map. Returns issues with fixes when invalid.",
                input_schema: json!({"type":"object","properties":with(json!({"file":{"description":"Path of openlens.features.yaml, relative to the read root","type":"string"},"content":{"description":"The text of openlens.features.yaml, instead of file","type":"string"}}))}),
            },
            ToolSpec {
                name: "map_health",
                effect: Effect::ReadOnly,
                description: "How good the pushed feature map is, measured on 30 days of usage: a score out of 100, findings ranked by impact (pages no feature claims, overlapping routes, dead features, success events that never fire or fire on every use, data-feature values not declared, requires contradicted by usage, a feature whose users split into separate paths (split it), two features almost always used together (merge them), steps done in another order than declared, routes new in the latest release that no feature claims, events a feature declares (`events:`) that stopped arriving in the current release or never arrived (`event_missing`, which replaces `success_never` on a success event) or that come without a required property (`prop_missing`), and, as information that does not lower the score, clicks a week on buttons with no data-feature that fall back to their page's feature, with their author labels, and, when the map declares events, the most frequent custom events no feature declares (`event_undeclared`)), each with evidence and a YAML fix, plus the relations inferred between features (lift, which comes first, leads to value) and `declared_events` (each declared event with its feature, properties, events in 30 days and when the last arrived). `audience` comes first: with a `solo` audience (2 identified users at most over 30 days) lift and leads_to_value are null (not enough people to tell) and a feature nobody used is `low_sample` with a `note`, not `dead`. Nothing is applied: edit the file, then push_feature_map.",
                input_schema: json!({"type":"object","properties":proj}),
            },
            ToolSpec {
                name: "map_overview",
                effect: Effect::ReadOnly,
                description: "Every feature with its area, status and numbers (uses, users, users who reached success; 30 days vs the 30 before), the roll-up by area and the adoption ladder. Start here, then feature_context for one feature.",
                input_schema: json!({"type":"object","properties":proj}),
            },
            ToolSpec {
                name: "feature_context",
                effect: Effect::ReadOnly,
                description: "One feature in depth: its definition (area, requires, renamed_from), health and findings, users and success by role, top pages, the ladder rungs it is on, features that require it and its area peers, the features used with it (lift, which comes first, whether it leads to value) and its use per release, each counted with the map version in force when the release came out; `touched_by`: the releases whose changed files are in its code paths, with how many files.",
                input_schema: json!({"type":"object","properties":with(json!({"key":{"description":"The feature's key in the feature map","type":"string"}})),"required":["key"]}),
            },
            ToolSpec {
                name: "feature_relations",
                effect: Effect::ReadOnly,
                description: "Which features are used together, from every session of the last 30 days: per pair, the sessions using both, the lift (how many times more often than chance), which one usually comes first, and whether using the first raises the success of the second (leads to value, significant at p < 0.05); with a `solo` audience (2 identified users at most over 30 days) lift and leads_to_value are null: not enough people to tell. Pass `feature` to keep the pairs it is part of.",
                input_schema: json!({"type":"object","properties":with(json!({"feature":{"type":"string","description":"A feature key (optional)"}}))}),
            },
            ToolSpec {
                name: "suggest_map_changes",
                effect: Effect::ReadOnly,
                description: "Changes to make to openlens.features.yaml, ranked by impact, each with its evidence and a YAML patch. Nothing is applied: edit the file, then push_feature_map.",
                input_schema: json!({"type":"object","properties":with(json!({"limit":{"description":"How many changes at most, 1 to 50 (default: 10)","type":"integer","minimum":1,"maximum":50}}))}),
            },
            ToolSpec {
                name: "goals",
                effect: Effect::ReadOnly,
                description: "Goals on KPIs and objectives: value now, target, deadline, status (reached, on track, at risk, off track), guardrails and whether they are breached, what moved each goal (releases with their effect, flag/survey/map changes and notes since it was set), suggested targets per KPI, and `not_available`: the business KPIs this project cannot set a goal on yet, with why.",
                input_schema: json!({"type":"object","properties":proj}),
            },
            ToolSpec {
                name: "set_goal",
                effect: Effect::Additive,
                description: "Set a goal: a KPI key from `goals` suggestions (or success:<feature>), a target in KPI units (a share as 0-1). Business KPIs, offered only when their data exists: revenue (last 30 days, one currency), paid_conversion (needs plans: with a free and a paid plan), signup_rate (needs anonymous traffic, not cookieless), weekly_retention (week-1 retention of weekly cohorts), feature_adoption:<feature key of the map>; a refused one says why. Also not_great (the share of Not great answers to the mood check, lower is better) and not_great:<feature> (the answers on its pages), offered once they have a value. Also a deadline (YYYY-MM-DD) or a number of releases. Optional guardrails: KPIs that must not get worse, with a limit (default 5% worse than now).",
                input_schema: json!({"type":"object","properties":with(json!({
                    "kpi":{"description":"The KPI key, from the suggestions of `goals`, or success:<feature>","type":"string"},
                    "target":{"description":"The value to reach, in the KPI's units (a share as 0 to 1)","type":"number"},
                    "deadline":{"description":"The day to reach it by, YYYY-MM-DD (or give releases)","type":"string"},
                    "releases":{"description":"Reach it within this many releases instead of by a day, 1 to 50","type":"integer","minimum":1,"maximum":50},
                    "owner":{"description":"Who answers for the goal (free text)","type":"string"},
                    "guardrails":{"description":"KPIs that must not get worse meanwhile, each with its limit (default: 5% worse than now)","type":"array","items":{"type":"object","properties":{"kpi":{"type":"string"},"limit":{"type":"number"}},"required":["kpi"]}}
                })),"required":["kpi","target"]}),
            },
            ToolSpec {
                name: "releases",
                effect: Effect::ReadOnly,
                description: "The app's releases per environment over 90 days: state (rolling out, live at 95 % or more of the latest day's users, superseded by a newer release, rolled back when an older release took the majority back; with deploy records, the release of the latest succeeded deploy is live and every release before it superseded, traffic or not: an old release still seen is open tabs, its share), share of the latest day, first and last seen, users, events, and for production the time in staging (from the same name or build fingerprint first seen in staging). With the deploy hook: each release's deploy time and last deploy status, the deploys recorded, and releases with no traffic whose deploy failed ('failed'), was rolled back, or is under way ('deploying'). Each release of production (or of env when given) also has its verdict against the days before it: healthy, regressed or inconclusive (null until 30 sessions and 8 identified users or 24 h), with its reasons. A release too short to judge alone (not 30 sessions and 8 identified users before the next release, nor 24 h) is judged with the next ones until the group is (#1031): each release of that batch carries the batch's verdict, a reason saying it was judged with N releases, and `batch` (`first`, `last`, `releases`, and on a regression `candidates`: the releases it can come from: a new error group's first release, the releases whose notes touched the feature or route, else every one; each worse check has them as `candidates` and in its note); a release due on its own is a batch of one. A batch is compared with the 7 days before its first event, 28 when those hold under 30 sessions, in `baseline` (`from`, `to`, `days`, `sessions`); a baseline still short cannot make a batch healthy (inconclusive, with the reason). Below that traffic it is judged with low confidence: regressed_low_confidence (a new error group, even with one user, a Web Vital rated worse or fewer sessions with a completed task than before, on 3 sessions or samples each) at once, else no_regression_seen_low_confidence once 24 h old; low-confidence verdicts are never written to GitHub. `audience` comes first: `solo` (2 identified users at most over 30 days) or `normal`; with a solo audience a release is judged healthy or regressed on sessions alone (30 per side, no user minimum), its last reason says it is judged on one person's sessions, and it is written to GitHub with that solo confidence. Then `release_report` gives the whole comparison. `notes`: release notes of the newest releases recorded with a commit range (merged pull requests read from GitHub hourly, grouped Added/Fixed/Changed, with counts, and `touched`: the features their changed files touched), or `unavailable` saying why there are none. Optional env for one environment.",
                input_schema: json!({"type":"object","properties":with(json!({"env":{"description":"One environment's releases (default: every environment)","type":"string"}}))}),
            },
            ToolSpec {
                name: "release_report",
                effect: Effect::ReadOnly,
                description: "One release compared with the days before it in its environment (production unless env): the verdict (healthy, regressed or inconclusive; null until 30 sessions and 8 identified users or 24 h) and its reasons. A release too short to judge alone (not 30 sessions and 8 identified users before the next release, nor 24 h) is judged with the next ones until the group is (#1031): each release of that batch carries the batch's verdict, a reason saying it was judged with N releases, and `batch` (`first`, `last`, `releases`, and on a regression `candidates`: the releases it can come from: a new error group's first release, the releases whose notes touched the feature or route, else every one; each worse check has them as `candidates` and in its note); a release due on its own is a batch of one. A batch is compared with the 7 days before its first event, 28 when those hold under 30 sessions, in `baseline` (`from`, `to`, `days`, `sessions`); a baseline still short cannot make a batch healthy (inconclusive, with the reason). `previous_release` names those days. Below that traffic it is judged with low confidence: regressed_low_confidence (a new error group, even with one user, a Web Vital rated worse or fewer sessions with a completed task than before, on 3 sessions or samples each) at once, else no_regression_seen_low_confidence once 24 h old; low-confidence verdicts are never written to GitHub. `audience` comes first: `solo` (2 identified users at most over 30 days) or `normal`; with a solo audience a release is judged healthy or regressed on sessions alone (30 per side, no user minimum), its last reason says it is judged on one person's sessions, and it is written to GitHub with that solo confidence. Also both sides' numbers, and every check with its outcome (worse, better, same, too_few, info): sessions with errors, bounce rate, sessions with a completed task, sessions per user, error groups first seen in the release (2 users or more), LCP/INP/CLS p75 ratings, success rate of each feature with a success event (the features the release's code change touched come first, before every other check, and one that cannot be compared says so; `current.touched` lists them), goal guardrails (breached by this release and not the one before), goals (shown, not judged) and, when the mood check got answers, the share of not great answers (`kind: mood`, #1119): under 3 answers a side it is not judged (too_few, said in the reasons), up to 30 a rise of 10 points gives at most regressed_low_confidence, at once, and from 30 a side a rise of 10 points that is significant makes the release regressed; `current.mood` and `previous.mood` are the answers per level (not great, okay, great). `notes`: the release's notes from GitHub (state `ready`: its merged pull requests grouped Added/Fixed/Changed with number, title and URL, the range's commit, PR and file counts with `_more` for those not kept, the tag; any other state, with `reason`: no GitHub link, no commit range, not read yet, or the reads failed). `notes.touched`: the features whose map `paths` the release's changed files are in (state `ready`, with files per feature and `note` saying how many changed files match no feature), or `reason` why not (`no_paths`: the map in force for the release declares no code paths, see `openlens-cli rules`; `no_map`; `pending`); `notes.write_back`: what was written back to GitHub for a production release once its verdict is healthy or regressed (commit status `openlens/release`, a note in the GitHub release, one comment per pull request, an issue when regressed), with `state` (off, waiting, writing, written, denied when the token lacks a permission, failed) and `reason`. Read it after each deploy and act on a regressed verdict.",
                input_schema: json!({"type":"object","properties":with(json!({"release":{"description":"The release to judge, by the name the SDK sends","type":"string"},"env":{"type":"string"}})),"required":["release"]}),
            },
            ToolSpec {
                name: "delivery",
                effect: Effect::ReadOnly,
                description: "The app's delivery metrics per environment over the last `days` (1 to 90, default 90): deploy frequency (succeeded deploys from the deploy hook, else releases reaching live), lead time from first commit to live (median; 'unknown' with why until a commit range is recorded), change failure rate (failed deploys, rollbacks seen by the hook or in traffic, regressed verdicts) and time to restore (median from a failure to the rollback or the next good change, with failures not restored yet). Optional env for one environment.",
                input_schema: json!({"type":"object","properties":with(json!({"env":{"description":"One environment (default: every environment)","type":"string"},"days":{"description":"How many days back to measure, 1 to 90 (default: 90)","type":"integer","minimum":1,"maximum":90}}))}),
            },
            ToolSpec {
                name: "rotate_deploy_hook",
                effect: Effect::Destructive,
                description: "Make or rotate the app's deploy hook URL (/hooks/deploy/SECRET), shown in this result only: the previous URL stops working at once. Paste it in the platform's deploy notifications (Coolify, Vercel, Netlify, Render, GitHub deployment_status, Argo CD, Flux), or post {status: started|succeeded|failed|rolled_back, release?, commit?, environment?, at?} to it from a deploy step; add ?env=NAME when the platform does not say the environment. Deploys then show in `releases`.",
                input_schema: json!({"type":"object","properties":proj}),
            },
            ToolSpec {
                name: "record_release",
                effect: Effect::Additive,
                description: "Record a release from the deploy step, after the deploy: its name (the one the SDK sends), the commit deployed and the commit its range starts after (default: the environment's previous deployed commit), and optionally when the range's first commit was made (first_commit_at, from `git log`), which gives the release's lead time in `delivery`. It shows in `releases` as a succeeded deploy. Recording the same commit again in the same environment adds nothing: the result says duplicate: true and gives the stored release. In CI prefer `openlens-cli release` or the openlens-release GitHub Action, which also upload the source maps.",
                input_schema: json!({"type":"object","properties":with(json!({"release":{"description":"The release name, as the SDK sends it","type":"string"},"commit":{"type":"string","description":"7 to 64 hex digits"},"from":{"type":"string","description":"7 to 64 hex digits"},"first_commit_at":{"type":"integer","description":"Author time (Unix seconds) of the oldest commit of the range, for the lead time"},"environment":{"description":"The environment deployed to (default: production)","type":"string","default":"production"}})),"required":["release"]}),
            },
            ToolSpec {
                name: "ticket_draft",
                effect: Effect::ReadOnly,
                description: "The ticket for a finding, for you to file in the app's tracker with your own tools (OpenLens files nothing): kind insight (subject '<card kind>:<card subject>'), release (subject '<environment>:<release>'), error (subject = the error group fingerprint), goal (subject = goal id), map (subject '<finding kind>:<feature>'), route (subject '<environment>:<METHOD> <route>') or retire (subject = a feature `subtraction_review` lists to retire or simplify: the ticket hides it behind the flag `retire-<feature>` and is judged on task completion without it). Returns the title and the prefilled Markdown (problem, evidence, links, hypothesis, success metric with its check date, acceptance criteria), the metric with its baseline and target, `repo` (the project's GitHub repository, if set) and `existing` (an issue already recorded for this finding and still followed). Once filed, call `record_ticket` with the issue's address so OpenLens measures the effect. With flag (a flag key; a flag card fills it), the change is judged on the sessions with that flag against the others.",
                input_schema: json!({"type":"object","properties":with(json!({"kind":{"description":"What the finding is","type":"string","enum":["insight","release","error","goal","map","route","retire"]},"subject":{"description":"Which one: '<card kind>:<card subject>', '<environment>:<release>', the error fingerprint, the goal id, '<finding kind>:<feature>', '<environment>:<METHOD> <route>' or the feature key","type":"string"},"flag":{"type":"string","description":"The flag the change ships behind"}})),"required":["kind","subject"]}),
            },
            ToolSpec {
                name: "record_ticket",
                effect: Effect::Additive,
                description: "Record the issue you filed for a finding (same kind and subject as `ticket_draft`), so OpenLens measures its effect. OpenLens keeps the finding's metric and its value now, then 14 days after the release that ships the fix it judges the metric: improved, worse or inconclusive, in the learning log (`tickets`) and on the Focus board. An issue on the project's GitHub repository is read to know when it is closed and gets the outcome as a comment; for another tracker, record it again with closed (the day it was closed). Recording the same finding again updates the ticket still followed. With flag, the change is judged on the sessions with that flag against the others; otherwise on the metric's normal weekly range (mean ± 3σ of the 8 weeks before), else a before/after test for shares.",
                input_schema: json!({"type":"object","properties":with(json!({"kind":{"description":"What the finding is","type":"string","enum":["insight","release","error","goal","map","route","retire"]},"subject":{"description":"Which one, as `ticket_draft` takes it","type":"string"},"url":{"description":"The issue's https:// address","type":"string"},"number":{"description":"The issue's number (default: the address's last segment when it is a number)","type":"integer","minimum":0},"flag":{"type":"string","description":"The flag the change ships behind"},"closed":{"description":"The day the issue was closed (YYYY-MM-DD), for a tracker OpenLens does not read","type":"string"}})),"required":["kind","subject","url"]}),
            },
            ToolSpec {
                name: "tickets",
                effect: Effect::ReadOnly,
                description: "Tickets recorded for findings (the issues agents filed), the release that shipped each, and the measured effect (improved / worse / inconclusive) with how it was judged (method: flag, control_chart, before_after or none): the learning log and its counts.",
                input_schema: json!({"type":"object","properties":proj}),
            },
            ToolSpec {
                name: "manage_environments",
                effect: Effect::Destructive,
                description: "The app's environments: hosts per environment over 30 days (events, last seen, the rule that applies), the host rules, hosts no rule classifies yet (stored as 'unknown', counted in no production number), aliases, hidden environments and per-environment checks. Optional changes, applied first: host+env sets the rule for a host (exact or *.suffix; env is a name or 'ignore' to drop its events), remove removes it; alias+to stores an environment the app sends under another name ('ignore' drops it), unalias removes it; hide / show takes an environment out of the selector or back (its events stay readable by name); monitor+url (+level 'log' or 'notify', default log) checks a non-production environment at its own address every minute, unmonitor stops it. Rules and aliases apply to the next events, with no change to the app; a new rule (host+env) also moves that host's events of the last 30 days to it (the result's 'relabel'), unless no_relabel is true; relabel (a host or *.suffix, +days 1-90, default 30) moves a host's past events to the environment the rules give now, as a dry run that only counts the moves unless dry_run is false. allow (a list of hosts or *.suffix, at most 50; [] turns it off) previews a host allow-list: the hosts outside it and their events over the last 24 h; with confirm true it is saved, and events of other hosts are then dropped at ingestion, but only while a listed host has sent events in the last 7 days (otherwise it is 'pending' and drops nothing); events without a page address always pass. The result's 'allow' shows the list, its status and the events it dropped per host.",
                input_schema: json!({"type":"object","properties":with(json!({"allow":{"description":"Hosts or *.suffix to allow (at most 50; [] turns the allow-list off): previewed unless confirm is true","type":"array","items":{"type":"string"},"maxItems":50},"confirm":{"description":"Save the allow-list instead of previewing it (default: false)","type":"boolean","default":false},"relabel":{"description":"A host or *.suffix whose past events move to the environment the rules give now","type":"string"},"days":{"description":"How many days of past events relabel moves, 1 to 90 (default: 30)","type":"integer","minimum":1,"maximum":90},"dry_run":{"description":"Only count the events relabel would move (default: true)","type":"boolean","default":true},"host":{"description":"A host (exact or *.suffix) to classify, with env","type":"string"},"no_relabel":{"description":"With host+env: only save the rule, without moving the host's past events (default: false)","type":"boolean","default":false},"env":{"description":"With host: the environment its events go to, or ignore to drop them","type":"string"},"remove":{"description":"A host rule to remove","type":"string"},"alias":{"description":"An environment name the app sends, stored under `to`","type":"string"},"to":{"description":"With alias: the environment to store it as, or ignore to drop its events","type":"string"},"unalias":{"description":"An alias to remove","type":"string"},"hide":{"description":"An environment to take out of the selector","type":"string"},"show":{"description":"A hidden environment to put back in the selector","type":"string"},"monitor":{"description":"A non-production environment to check every minute, with url","type":"string"},"url":{"description":"With monitor: the address to check","type":"string"},"level":{"description":"With monitor: log only records failures, notify also alerts (default: log)","type":"string","enum":["log","notify"]},"unmonitor":{"description":"An environment to stop checking","type":"string"}}))}),
            },
            ToolSpec {
                name: "verify",
                effect: Effect::ReadOnly,
                description: "Wiring checklist: events arrive, users identified with a role, release tagged, map pushed, events per feature, and `visitor linked to the person` (sends a test page view and identify, marked internal, in development; waits up to 45 s; says when the project has a single production host). Each failing check carries its fix. Also `release_layers`: which release layers are active (build fingerprint seen, deploy hook configured, releases recorded, verdicts present), each with how to turn it on; the deploy hook and recorded releases are `optional` (they add deploy times and release notes) and never affect `ok`.",
                input_schema: json!({"type":"object","properties":proj}),
            },
            ToolSpec {
                name: "insights",
                effect: Effect::ReadOnly,
                description: "What to focus on: the project's `audience` first (`solo`: 2 identified users at most over 30 days, with `audience_note`; else `normal`), the ranked insight cards (evidence, cohort size, next step), paths to value, readiness (null with a solo audience: not enough people to tell) and role gaps. `unhappy` cards name what the sessions whose latest mood-check answer was Not great met before answering more often than the others' (last 30 days, one session per person; subject `<family>:<what>`: `error`, `request`, `vital`, `feature` or a recorded `friction`), with both shares, both group sizes and the lift, held to a 5% false discovery rate; their `sessions` are up to 3 recorded Not great session ids to read with `session_digest`. `readiness.unhappy` gives both groups' sizes, the 8 people each side needs and `why` no card shows. `ticket_draft` takes them (`kind: insight`, `subject: unhappy:<family>:<what>`).",
                input_schema: json!({"type":"object","properties":with(json!({"env":{"type":"string"},"role":{"type":"string"},"release":{"type":"string"}}))}),
            },
            ToolSpec {
                name: "digest",
                effect: Effect::ReadOnly,
                description: "This week vs last week (active users: the identified people; visitors: everyone who came, logged in or not; sessions, errors, completed tasks per feature) plus the top 3 insight cards and, when the mood check asked someone, `mood` (how people feel: the net score with its range, as in `kpi_report`) and, when a feature missed one of its targets, `below_target` (value, target and sample), as JSON and ready-to-send Markdown. With `project`, that project's digest. Without it, every project the token may see (#717): one project's digest when it sees one; with two or more, `projects` (one entry each, in the `portfolio` order: what needs attention first) and one Markdown with a section per project.",
                input_schema: json!({"type":"object","properties":proj}),
            },
            ToolSpec {
                name: "kpi_report",
                effect: Effect::ReadOnly,
                description: "Headline KPIs in one compact payload: users (DAU/WAU/MAU, stickiness), sessions, vitals, top features and roles, latest two releases. With `by` (role|account|plan|page|feature), also users, sessions, events, tasks and errors per value (30 days). Roles are 'role at event time'. When the feature map declares `plans:`, also `plans`: upgrades and downgrades (last 30 days, the 30 before, per release) and plan gaps, plans being 'plan at event time'. When the mood check asked someone, also `mood`: how people feel over the period (answers per level, `answer_rate`; `net`: the share of great minus the share of not great, −100 to +100, with its 95% range `low`..`high`, null below `needed` answers: not enough to tell; `before`: the period before's; `moved`: better, worse or same, called beyond chance only).",
                input_schema: json!({"type":"object","properties":with(json!({"env":{"type":"string"},"role":{"type":"string"},"release":{"type":"string"},"by":{"description":"Also break the KPIs down per value of this dimension (30 days)","type":"string","enum":["role","account","plan","page","feature"]}}))}),
            },
            ToolSpec {
                name: "user_timeline",
                effect: Effect::ReadOnly,
                description: "One user's story: role, account, plan, role and plan changes, recorded sessions (with dashboard links) and their latest 100 events (90 days), plus `story`: `risk` (steady, at_risk, churned, by the churn rules) with `why` in sentences, `stage_label` (lifecycle stage), `first_touch`, `account` (its health, only for accounts of 3 users or more), `sessions`, `errors`, `last_seen`, `latest` (their latest recorded session of the last 14 days with its frictions) and `features` (most used first). Use it to see what a churned or frustrated user did.",
                input_schema: json!({"type":"object","properties":with(json!({"distinct_id":{"description":"The user's id, as the app sends it with identify()","type":"string"}})),"required":["distinct_id"]}),
            },
            ToolSpec {
                name: "board",
                effect: Effect::ReadOnly,
                description: "The Focus board numbers (KPIs by role/environment/release, features, roles, role gaps, releases, vitals). Period blocks read the last 7 days by default, against the 7 days before, and `window.releases_in_window` lists the releases that went out in them; `since` (a release) or `from`/`to` (YYYY-MM-DD, project days, at most 400 days, none in the future) pick another period, compared in `window` with the same length before. A period reading more than 30 days of events fails with its estimate (days, bytes, rough time) until called again with `confirm: \"1\"`.",
                input_schema: json!({"type":"object","properties":with(json!({"env":{"type":"string"},"role":{"type":"string"},"release":{"type":"string"},"since":{"type":"string"},"from":{"description":"First day of the period, YYYY-MM-DD in UTC (with to)","type":"string"},"to":{"description":"Last day of the period, YYYY-MM-DD in UTC (with from)","type":"string"},"confirm":{"description":"1 to read a period longer than 30 days of events after seeing its estimate","type":"string"}}))}),
            },
            ToolSpec {
                name: "run_board_job",
                effect: Effect::Destructive,
                description: "A long board period (a date range or past release that reads more than 30 days of events) computed in the background instead of in one call. `action: start` with the `board` tool's parameters returns the job's `id` (refused while you already have one queued or running; the error names it); `action: status` with `job` returns `state` (queued, running, done, failed, cancelled), `progress` (0 to 1, time against the estimate) and, once done, the `board`; `action: cancel` with `job` stops it. Jobs are kept an hour, for whoever started them.",
                input_schema: json!({"type":"object","properties":with(json!({"action":{"description":"start a job, read its status, or cancel it","type":"string","enum":["start","status","cancel"]},"job":{"description":"The job id that start returned (for status and cancel)","type":"string"},"env":{"type":"string"},"role":{"type":"string"},"release":{"type":"string"},"since":{"type":"string"},"from":{"description":"First day of the period, YYYY-MM-DD in UTC (with to)","type":"string"},"to":{"description":"Last day of the period, YYYY-MM-DD in UTC (with from)","type":"string"}})),"required":["action"]}),
            },
            ToolSpec {
                name: "vitals",
                effect: Effect::ReadOnly,
                description: "Web Vitals explained (LCP, INP, CLS, FCP, TTFB), last 7 days: what each means for a visitor, p75, rating (good, needs-improvement, poor, `not measured`, or `too_few` under 8 measurements: then no dominant cause, likely_cause or action is claimed), good/poor thresholds, the worst pages at p75, the p75 per device class (`devices`, with an `unknown` row for measurements without a device class, and `devices_left_out` counting the measurements of classes with too few, left out of the split) and the elements most often behind slow measurements (LCP, INP, CLS), the dominant cause with the part of the vital that weighs most (likely_cause; for LCP whose first byte weighs most, the cause TTFB's breakdown names, else `first_byte` with no cause named), and what to do, most likely cause first. For TTFB, `ttfb` says where its slow measurements went: the visitor's network, connection setup (DNS, TCP, TLS), redirects, or the server side, split into proxy or app with the server SDK's route stats; `unknown` when the browser SDK did not send the parts (never guessed), and `not_the_app` when no release caused it; `ttfb.pages` gives the same per page (most slow first bytes first), each compared with the GET route template that serves it, or with every GET route pooled when none matches (`pooled`).",
                input_schema: json!({"type":"object","properties":with(json!({"env":{"type":"string"},"role":{"type":"string"},"release":{"type":"string"}}))}),
            },
            ToolSpec {
                name: "errors",
                effect: Effect::ReadOnly,
                description: "Top error groups (normalised message + source), with users, sessions, roles, releases and places hit. Last 30 days. `failed_requests` counts the browser's failed requests, and apart those the visitor interrupted (page hidden or request aborted), which are not errors; a server group's linked session is marked `interrupted` when only such requests link it. `failed_requests.reach` splits the real failures by whether the server ever saw them (#959), from the server SDK's trace filters: `not_received` (in no filter around it: it never reached the server, the network or the device; never a regression, never a failing-requests alert), `received` (probably: a Bloom filter has false positives, about 0.2 % per filter) and `unknown` (no trace id, no filter for that time, a saturated filter, a route the server SDK does not count, a restart or too recent; never guessed). `failed_requests.recent` lists the latest traced ones with `reach`, `why` when unknown, and `server` (route, status, ms) when an exemplar has its trace id.",
                input_schema: json!({"type":"object","properties":with(json!({"env":{"type":"string"},"role":{"type":"string"},"release":{"type":"string"}}))}),
            },
            ToolSpec {
                name: "sql",
                effect: Effect::ReadOnly,
                description: "Read-only SQL (DataFusion) on table `events`: uuid, event, distinct_id, session_id, timestamp, url, path, feature, role, account, plan, environment, release, properties (JSON text), date, and on page views (NULL on other events) country, device, browser, os, lang, screen_width, channel. Read another property with json_get_str(properties, '$key'). Prune with `date >= 'YYYY-MM-DD'`. Returns at most `limit` rows (default 200, max 1000) and 50 KB; a cut result says `truncated: true` with `shown` and `total`: add LIMIT or narrow the period.",
                input_schema: json!({"type":"object","properties":with(json!({"query":{"description":"One read-only SQL statement on the table `events`","type":"string"},"limit":{"description":"Rows returned at most (default 200)","type":"integer","minimum":1,"maximum":SQL_MAX_ROWS}})),"required":["query"]}),
            },
            ToolSpec {
                name: "flags",
                effect: Effect::ReadOnly,
                description: "The project's feature flags (key, enabled, rollout %, target roles and accounts, property rules, variants).",
                input_schema: json!({"type":"object","properties":proj}),
            },
            ToolSpec {
                name: "set_flag",
                effect: Effect::Destructive,
                description: "Create or update a flag: put a risky change behind openlens.isEnabled(key), start with a small rollout or one role, then widen it once the board shows its cohort is fine. On an existing flag only the fields you pass change; the others (and its variants, users and holdout) are kept.",
                input_schema: json!({"type":"object","properties":with(json!({
                    "key":{"description":"The flag's key, as the app checks it with openlens.isEnabled(key)","type":"string"},
                    "enabled":{"description":"Whether the flag is on (default: true)","type":"boolean"},
                    "rollout":{"description":"Share of matching users who get it, 0 to 100 % (default: 0)","type":"integer","minimum":0,"maximum":100},
                    "roles":{"description":"Only users with one of these roles (default: every role)","type":"array","items":{"type":"string"}},
                    "accounts":{"description":"Only users of these accounts (default: every account)","type":"array","items":{"type":"string"}},
                    "description":{"description":"What the flag guards, for the team","type":"string"},
                    "rules":{"type":"array","items":{"type":"string"},"description":"Property rules, all must match: 'plan in pro, team', 'country not in FR' (any identify() property; a user without it is out)"}
                })),"required":["key"]}),
            },
            ToolSpec {
                name: "surveys",
                effect: Effect::ReadOnly,
                description: "The project's micro-surveys and their results (answers, mean rating, by role, latest text answers, dismissals), last 30 days.",
                input_schema: json!({"type":"object","properties":proj}),
            },
            ToolSpec {
                name: "set_survey",
                effect: Effect::Destructive,
                description: "Create or update a micro-survey: one question shown right after `trigger` (a success event like entry_saved) to `sample`% of users (optionally some roles), once each. kind: rating (1-5), yes_no, choice (2-6 choices) or text. Ask about the moment that just happened, in plain words. A new survey needs question, kind and trigger; on an existing one only the fields you pass change. With `target`, it is a follow-up question asked only to one cohort chosen by behaviour over the last 30 days (the team and people who already answered left out): it is saved switched off, only an admin switches it on from the Surveys page, and changing its question or target switches it off again; pass `target: null` to remove it. Propose the question and the target, then tell the person to switch it on.",
                input_schema: json!({"type":"object","properties":with(json!({
                    "key":{"description":"The survey's key","type":"string"},
                    "question":{"description":"The question, in plain words","type":"string"},
                    "kind":{"description":"The answer asked for: rating 1-5, yes_no, choice or text","type":"string","enum":["rating","yes_no","choice","text"]},
                    "choices":{"description":"With kind choice: the 2 to 6 choices","type":"array","items":{"type":"string"}},
                    "trigger":{"description":"The event right after which the survey shows, such as a success event","type":"string"},
                    "sample":{"description":"Share of users asked, 0 to 100 % (default: 10)","type":"integer","minimum":0,"maximum":100},
                    "roles":{"description":"Only users with one of these roles (default: every role)","type":"array","items":{"type":"string"}},
                    "enabled":{"description":"Whether the survey shows (default: true; a survey with a target is always saved off)","type":"boolean"},
                    "target":{"description":"A follow-up question's cohort: abandoned (left a task of `feature` unfinished, optionally after its `step` event), at_risk (users of accounts at risk), churned (sent the map's churn_event) or not_great (last mood answer Not great)","type":["object","null"],"properties":{"cohort":{"description":"Which cohort","type":"string","enum":["abandoned","at_risk","churned","not_great"]},"feature":{"description":"With abandoned: the feature's key","type":"string"},"step":{"description":"With abandoned, optional: the step event they stopped after","type":"string"}},"required":["cohort"]}
                })),"required":["key"]}),
            },
            ToolSpec {
                name: "create_login_link",
                effect: Effect::Additive,
                description: "A one-time login link. Without email: an owner link for the PM (valid 24 hours). With email (+ role viewer|maintainer|admin, optional projects; an App maintainer needs projects): invites that person with that access (valid 7 days); for someone who already has an account, a role or projects left out keep their current access.",
                input_schema: json!({"type":"object","properties":{"email":{"description":"The person to invite (none: an owner link for the PM)","type":"string"},"role":{"description":"With email: their access (default: viewer)","type":"string","enum":["viewer","maintainer","admin"]},"projects":{"description":"With email: the project ids they may see (default: every project)","type":"array","items":{"type":"string"}}}}),
            },
        ];
        // Tools over the commands only a page ran before (#525).
        tools.extend(crate::mcp_commands::specs());
        // Planned maintenance (#563).
        tools.extend(crate::mcp_maintenance::specs());
        // Status announcements and incident updates (#562).
        tools.extend(crate::mcp_announcements::specs());
        // The public status page (#561).
        tools.extend(crate::mcp_status_page::specs());
        // API tokens and their owners (#807).
        tools.extend(crate::mcp_tokens::specs());
        // Approval requests (#804).
        tools.extend(crate::mcp_approvals::specs());
        // Alert rules (#1139).
        tools.extend(crate::mcp_alert_rules::specs());
        tools.extend(crate::agent_kit::specs(&proj));
        tools
    }
}

impl<A: Api> Tools for OpenLensTools<A> {
    /// The tools of this server's profile.
    fn list(&self) -> Vec<ToolSpec> {
        let mut tools = Self::every_tool();
        tools.retain(|t| self.profile.serves(t.name));
        tools
    }

    fn unavailable(&self, name: &str) -> Option<String> {
        self.profile.refusal(name)
    }

    fn initialized(&self, client: &openlens_mcp::ClientInfo) {
        self.client.set_client(&client.name, &client.version);
    }

    fn call(&self, name: &str, args: &Value) -> Result<Value, String> {
        if !self.profile.serves(name) {
            return Err(self
                .profile
                .refusal(name)
                .unwrap_or_else(|| format!("unknown tool {name}")));
        }
        let c = &self.client;
        match name {
            "guide" => {
                let (st, v) = c.call("GET", "/agents.md", None)?;
                ok_or(st, json!({ "guide": v }))
            }
            "projects" => {
                let (st, v) = c.call("GET", "/api/projects", None)?;
                ok_or(st, v)
            }
            "init" => {
                let name = s(args, "name").ok_or("name is required")?;
                let body = json!({ "name": name });
                let (st, mut v) = c.call("POST", "/api/projects", Some(Body::Json(body)))?;
                // As `openlens-cli init` (#799): the deploy hook URL, shown
                // only here, and the steps that keep the project running.
                if st == 201 {
                    v["keep_it_running"] = crate::keep_it_running(c, &v);
                }
                ok_or(st, v)
            }
            "lint_feature_map" => crate::mcp_files::lint(self.read_root.as_deref(), args),
            "push_feature_map" => {
                let text = crate::mcp_files::map_text(self.read_root.as_deref(), args)?;
                let (st, v) = c.call(
                    "PUT",
                    &format!("/api/projects/{}/feature-map", project(args)),
                    Some(Body::Text(text)),
                )?;
                ok_or(st, v)
            }
            // Map health and its views (`featuremap.overview`,
            // `featuremap.suggestions`, #690): the engine trims them.
            "map_health" | "map_overview" | "suggest_map_changes" => {
                let p = project(args);
                let path = match name {
                    "map_overview" => format!("/api/projects/{p}/feature-map/overview"),
                    "suggest_map_changes" => {
                        let mut path = format!("/api/projects/{p}/feature-map/suggestions");
                        if let Some(l) = args.get("limit").and_then(Value::as_u64) {
                            path.push_str(&format!("?limit={l}"));
                        }
                        path
                    }
                    _ => format!("/api/projects/{p}/feature-map/health"),
                };
                let (st, v) = c.call("GET", &path, None)?;
                ok_or(st, v)
            }
            "feature_context" => {
                let key = s(args, "key").ok_or("key is required")?;
                if !openlens_featuremap::valid_key(&key) {
                    return Err(format!("`{key}` is not a feature key"));
                }
                let (st, v) = c.call(
                    "GET",
                    &format!("/api/projects/{}/feature-map/features/{key}", project(args)),
                    None,
                )?;
                ok_or(st, v)
            }
            "feature_relations" => {
                let feature = s(args, "feature");
                if let Some(k) = feature
                    .as_deref()
                    .filter(|k| !openlens_featuremap::valid_key(k))
                {
                    return Err(format!("`{k}` is not a feature key"));
                }
                // `featuremap.relations` keeps one feature's (#690).
                let q = feature
                    .map(|k| format!("?feature={}", enc(&k)))
                    .unwrap_or_default();
                let (st, v) = c.call(
                    "GET",
                    &format!("/api/projects/{}/feature-map/relations{q}", project(args)),
                    None,
                )?;
                ok_or(st, v)
            }
            "goals" => {
                let (st, v) = c.call(
                    "GET",
                    &format!("/api/projects/{}/goals", project(args)),
                    None,
                )?;
                ok_or(st, v)
            }
            "releases" => {
                let mut path = format!("/api/projects/{}/releases", project(args));
                if let Some(e) = s(args, "env") {
                    path.push_str(&format!("?env={}", enc(&e)));
                }
                let (st, v) = c.call("GET", &path, None)?;
                ok_or(st, v)
            }
            "release_report" => {
                let Some(release) = s(args, "release") else {
                    return Err("release is required".into());
                };
                let mut path = format!(
                    "/api/projects/{}/releases/{}/report",
                    project(args),
                    enc(&release)
                );
                if let Some(e) = s(args, "env") {
                    path.push_str(&format!("?env={}", enc(&e)));
                }
                let (st, v) = c.call("GET", &path, None)?;
                ok_or(st, v)
            }
            "delivery" => {
                let mut q = Vec::new();
                if let Some(e) = s(args, "env") {
                    q.push(format!("env={}", enc(&e)));
                }
                if let Some(d) = args.get("days").and_then(Value::as_i64) {
                    q.push(format!("days={d}"));
                }
                let mut path = format!("/api/projects/{}/delivery", project(args));
                if !q.is_empty() {
                    path.push('?');
                    path.push_str(&q.join("&"));
                }
                let (st, v) = c.call("GET", &path, None)?;
                ok_or(st, v)
            }
            "set_goal" => {
                let mut body = args.clone();
                if let Some(o) = body.as_object_mut() {
                    o.remove("project");
                }
                let (st, v) = c.call(
                    "POST",
                    &format!("/api/projects/{}/goals", project(args)),
                    Some(Body::Json(body)),
                )?;
                ok_or(st, v)
            }
            "ticket_draft" => {
                let mut q = Vec::new();
                for k in ["kind", "subject", "flag"] {
                    if let Some(v) = s(args, k) {
                        q.push(format!("{k}={}", enc(&v)));
                    }
                }
                let path = format!(
                    "/api/projects/{}/tickets/draft?{}",
                    project(args),
                    q.join("&")
                );
                let (st, v) = c.call("GET", &path, None)?;
                ok_or(st, v)
            }
            "record_ticket" => {
                let mut body = args.clone();
                if let Some(o) = body.as_object_mut() {
                    o.remove("project");
                }
                let (st, v) = c.call(
                    "POST",
                    &format!("/api/projects/{}/tickets", project(args)),
                    Some(Body::Json(body)),
                )?;
                ok_or(st, v)
            }
            "record_release" => {
                let mut body = args.clone();
                if let Some(o) = body.as_object_mut() {
                    o.remove("project");
                }
                let (st, v) = c.call(
                    "POST",
                    &format!("/api/projects/{}/releases", project(args)),
                    Some(Body::Json(body)),
                )?;
                ok_or(st, v)
            }
            "rotate_deploy_hook" => {
                let (st, v) = c.call(
                    "POST",
                    &format!("/api/projects/{}/deploy-hook", project(args)),
                    None,
                )?;
                ok_or(st, v)
            }
            "tickets" => {
                let (st, v) = c.call(
                    "GET",
                    &format!("/api/projects/{}/tickets", project(args)),
                    None,
                )?;
                ok_or(st, v)
            }
            "manage_environments" => {
                let p = project(args);
                let change = crate::mcp_environments::environment_change(args)?;
                // The re-labelling a new rule ran (#802).
                let mut rule_relabel = None;
                if let Some(body) = change {
                    let (st, v) = c.call(
                        "PATCH",
                        &format!("/api/projects/{p}"),
                        Some(Body::Json(body)),
                    )?;
                    rule_relabel = ok_or(st, v)?.get("relabel").cloned();
                }
                // Re-labelling: a dry run unless the agent says otherwise.
                let relabelled = match s(args, "relabel") {
                    Some(host) => {
                        let mut body = json!({
                            "host": host,
                            "dry_run": args.get("dry_run").and_then(Value::as_bool).unwrap_or(true),
                        });
                        if let Some(d) = args.get("days").and_then(Value::as_i64) {
                            body["days"] = json!(d);
                        }
                        let (st, v) = c.call(
                            "POST",
                            &format!("/api/projects/{p}/environments"),
                            Some(Body::Json(body)),
                        )?;
                        Some(ok_or(st, v)?)
                    }
                    None => None,
                };
                // The allow-list: a preview unless the agent confirms.
                let allowed = match args.get("allow").and_then(Value::as_array) {
                    Some(hosts) => {
                        let body = json!({
                            "hosts": hosts,
                            "confirm": args.get("confirm").and_then(Value::as_bool).unwrap_or(false),
                        });
                        let (st, v) = c.call(
                            "POST",
                            &format!("/api/projects/{p}/environments/allow"),
                            Some(Body::Json(body)),
                        )?;
                        Some(ok_or(st, v)?)
                    }
                    None => None,
                };
                let (st, v) = c.call("GET", &format!("/api/projects/{p}/environments"), None)?;
                let mut v = ok_or(st, v)?;
                if let Some(r) = relabelled.or(rule_relabel) {
                    v["relabel"] = r;
                }
                if let Some(a) = allowed {
                    v["allow_preview"] = a["preview"].clone();
                    v["allow_saved"] = a["saved"].clone();
                }
                Ok(v)
            }
            "verify" => crate::verify_report(c, &project(args)),
            "suggested_features" | "set_feature" | "stale_flags" => {
                crate::agent_kit::tool(c, name, args)
            }
            "insights" | "kpi_report" | "board" => {
                let mut q = Vec::new();
                let keys: &[&str] = if name == "board" {
                    &["env", "role", "release", "since", "from", "to", "confirm"]
                } else {
                    &["env", "role", "release"]
                };
                for k in keys {
                    if let Some(v) = s(args, k) {
                        q.push(format!("{k}={}", enc(&v)));
                    }
                }
                // `board.insights` and `board.kpi_report` (#690): the
                // engine trims the board.
                if name == "kpi_report"
                    && let Some(by) = s(args, "by")
                {
                    q.push(format!("by={}", enc(&by)));
                }
                let (p, q) = (project(args), q.join("&"));
                let path = match name {
                    "insights" => format!("/api/projects/{p}/insights?{q}"),
                    "kpi_report" => format!("/api/projects/{p}/kpi-report?{q}"),
                    _ => format!("/api/projects/{p}/board?{q}"),
                };
                let (st, v) = c.call("GET", &path, None)?;
                ok_or(st, v)
            }
            "run_board_job" => {
                let base = format!("/api/projects/{}/board/jobs", project(args));
                let job = || -> Result<String, String> {
                    let id: String = s(args, "job")
                        .ok_or("job is required")?
                        .chars()
                        .filter(char::is_ascii_alphanumeric)
                        .collect();
                    Ok(format!("{base}/{id}"))
                };
                let (st, v) = match s(args, "action").as_deref() {
                    Some("start") => {
                        let q: Vec<String> = ["env", "role", "release", "since", "from", "to"]
                            .iter()
                            .filter_map(|k| s(args, k).map(|v| format!("{k}={}", enc(&v))))
                            .collect();
                        c.call("POST", &format!("{base}?{}", q.join("&")), None)?
                    }
                    Some("status") => c.call("GET", &job()?, None)?,
                    Some("cancel") => c.call("DELETE", &job()?, None)?,
                    _ => return Err("action is start, status or cancel".into()),
                };
                match v.get("job").and_then(Value::as_str) {
                    Some(running) if st == 429 => Err(format!(
                        "{} (your job: {running})",
                        crate::api_error(st, &v)
                    )),
                    _ => ok_or(st, v),
                }
            }
            "vitals" => {
                let mut q = Vec::new();
                for k in ["env", "role", "release"] {
                    if let Some(v) = s(args, k) {
                        q.push(format!("{k}={}", enc(&v)));
                    }
                }
                let path = format!("/api/projects/{}/vitals?{}", project(args), q.join("&"));
                let (st, v) = c.call("GET", &path, None)?;
                ok_or(st, v)
            }
            "digest" => {
                // No project: the digest across the token's projects (#717).
                let path = match s(args, "project") {
                    Some(p) => format!("/api/projects/{p}/digest"),
                    None => "/api/digest".to_owned(),
                };
                let (st, v) = c.call("GET", &path, None)?;
                ok_or(st, v)
            }
            "user_timeline" => {
                let who = s(args, "distinct_id").ok_or("distinct_id is required")?;
                let who = enc(&who);
                let (st, v) = c.call(
                    "GET",
                    &format!("/api/projects/{}/people/{who}", project(args)),
                    None,
                )?;
                ok_or(st, v)
            }
            "errors" => {
                let (st, v) = c.call(
                    "GET",
                    &format!("/api/projects/{}/errors", project(args)),
                    None,
                )?;
                ok_or(st, v)
            }
            "sql" => {
                let query = s(args, "query").ok_or("query is required")?;
                Ok(capped_rows(c.sql(&project(args), &query)?, args))
            }
            "flags" => {
                let (st, v) = c.call(
                    "GET",
                    &format!("/api/projects/{}/flags", project(args)),
                    None,
                )?;
                ok_or(st, v)
            }
            "set_flag" => {
                let key = s(args, "key").ok_or("key is required")?;
                let rules = args
                    .get("rules")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(openlens_flags::Rule::parse)
                            .collect::<Result<Vec<_>, String>>()
                    })
                    .transpose()?;
                // An existing flag: `flags.update` changes only what was
                // passed and keeps variants, users and holdout (#665).
                let mut change = serde_json::Map::new();
                for k in ["enabled", "rollout", "roles", "accounts", "description"] {
                    if let Some(v) = args.get(k) {
                        change.insert(k.into(), v.clone());
                    }
                }
                if let Some(r) = &rules {
                    change.insert("rules".into(), json!(r));
                }
                let path = format!("/api/projects/{}/flags/{}", project(args), enc(&key));
                let (st, v) = c.call("PATCH", &path, Some(Body::Json(Value::Object(change))))?;
                if st != 404 || v.get("error").and_then(Value::as_str) != Some("no such flag") {
                    return ok_or(st, v);
                }
                let body = json!({
                    "key": key,
                    "enabled": args.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                    "rollout": args.get("rollout").and_then(Value::as_u64).unwrap_or(0),
                    "roles": args.get("roles").cloned().unwrap_or_else(|| json!([])),
                    "accounts": args.get("accounts").cloned().unwrap_or_else(|| json!([])),
                    "description": s(args, "description").unwrap_or_default(),
                    "rules": rules.unwrap_or_default(),
                });
                let (st, v) = c.call("PUT", &path, Some(Body::Json(body)))?;
                ok_or(st, v)
            }
            "surveys" => {
                let (st, v) = c.call(
                    "GET",
                    &format!("/api/projects/{}/surveys", project(args)),
                    None,
                )?;
                ok_or(st, v)
            }
            "set_survey" => {
                let key = s(args, "key").ok_or("key is required")?;
                let list = format!("/api/projects/{}/surveys", project(args));
                let (st, v) = c.call("GET", &list, None)?;
                let v = ok_or(st, v)?;
                // An existing survey keeps every field not passed (#665).
                let stored = v
                    .get("surveys")
                    .and_then(Value::as_array)
                    .and_then(|a| {
                        a.iter()
                            .find(|x| x.get("key").and_then(Value::as_str) == Some(key.as_str()))
                    })
                    .cloned();
                let mut body = if let Some(Value::Object(m)) = stored {
                    m
                } else {
                    {
                        let need =
                            |k: &str| s(args, k).ok_or(format!("{k} is required for a new survey"));
                        let mut m = serde_json::Map::new();
                        m.insert("question".into(), json!(need("question")?));
                        m.insert("kind".into(), json!(need("kind")?));
                        m.insert("trigger".into(), json!(need("trigger")?));
                        m.insert("choices".into(), json!([]));
                        m.insert("sample".into(), json!(10));
                        m.insert("roles".into(), json!([]));
                        m.insert("enabled".into(), json!(true));
                        m
                    }
                };
                for k in [
                    "question", "kind", "choices", "trigger", "sample", "roles", "enabled",
                    "target",
                ] {
                    if let Some(x) = args.get(k) {
                        body.insert(k.into(), x.clone());
                    }
                }
                body.insert("key".into(), json!(key));
                let (st, v) = c.call(
                    "PUT",
                    &format!("{list}/{}", enc(&key)),
                    Some(Body::Json(Value::Object(body))),
                )?;
                ok_or(st, v)
            }
            "create_login_link" => {
                // Role and projects only when given: a new link for an
                // existing user keeps their access.
                let body = s(args, "email").map(|e| {
                    let mut b = serde_json::Map::new();
                    b.insert("email".into(), json!(e));
                    if let Some(r) = s(args, "role") {
                        b.insert("role".into(), json!(r));
                    }
                    if let Some(p) = args.get("projects").filter(|p| !p.is_null()) {
                        b.insert("projects".into(), p.clone());
                    }
                    Body::Json(Value::Object(b))
                });
                let (st, v) = c.call("POST", "/api/login-links", body)?;
                ok_or(st, v)
            }
            // Tools over the commands only a page ran before (#525).
            _ => crate::mcp_commands::call(c, name, args)
                .or_else(|| crate::mcp_maintenance::call(c, name, args))
                .or_else(|| crate::mcp_announcements::call(c, name, args))
                .or_else(|| crate::mcp_status_page::call(c, name, args))
                .or_else(|| crate::mcp_tokens::call(c, name, args))
                .or_else(|| crate::mcp_approvals::call(c, name, args))
                .or_else(|| crate::mcp_alert_rules::call(c, name, args))
                .unwrap_or_else(|| Err(format!("unknown tool {name}"))),
        }
    }
}

#[cfg(test)]
#[path = "mcp_tests.rs"]
mod tests;
