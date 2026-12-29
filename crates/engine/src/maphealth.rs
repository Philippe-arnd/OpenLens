//! The feature map against real usage (#240): the share of pages and clicks
//! it covers, and findings, each with its numbers and a YAML fix an agent
//! can apply: coverage (pages and clicks no feature claims), overlapping
//! routes, dead features, success events that never fire or fire on every
//! use, `data-feature` values the map does not declare, and `requires`
//! that usage contradicts; a feature's `stage` and `cadence` say when a
//! quiet spell is expected (#1080, D-172). Plus the per-feature numbers
//! (30 days against the 30 before), roll-ups by area and the adoption
//! ladder. Since #283, also how the features are cut (`mapshape`), routes
//! new in the latest release that no feature claims (`drift`) and the
//! relations inferred between features (`relations`).
//!
//! No score and no limit on what is worth showing (D-200, D-253). The two
//! levels are facts: a `warning` when the map and the usage say two
//! different things, `info` for the rest. Each finding gives its counts
//! ([`Numbers`]), and the reader decides which ones matter.

use std::collections::{BTreeMap, HashMap, HashSet};

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::ranges::Range;
use crate::{Filters, Result, int, source, text};

/// Findings listed, the warnings first, then the highest impact. A size:
/// [`MapHealth::findings_left_out`] counts the others.
const MAX_FINDINGS: usize = 50;
/// Routes no feature claims listed at most, the most used first.
const MAX_ROUTES: usize = 10;
/// Author labels listed in a `fallback` finding.
const FALLBACK_LABELS: usize = 5;
/// Addresses read for the findings on pages at most, the most used first.
const MAX_PATHS: usize = 2_000;
/// Features and author labels read for the `fallback` findings at most.
const MAX_LABELS: usize = 500;

/// The counts behind a finding (D-253).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Numbers {
    /// What was counted.
    pub n: i64,
    /// Out of how many, when it is a share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<i64>,
    /// `n` over `of`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share: Option<f64>,
    /// The share's 95% range (D-240).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share_range: Option<Range>,
    /// How many the rate before would have given, for an event that
    /// stopped in a release.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<f64>,
}

impl Numbers {
    /// `n` alone.
    #[must_use]
    pub fn count(n: i64) -> Self {
        Self {
            n,
            ..Self::default()
        }
    }

    /// `n` out of `of`.
    #[must_use]
    pub fn share(n: i64, of: i64) -> Self {
        Self {
            n,
            of: Some(of),
            share: (of > 0).then_some(n as f64 / of as f64),
            share_range: Range::of(n, of),
            expected: None,
        }
    }
}

/// One thing the usage says of the map, and what to change.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Finding {
    /// `coverage`, `overlap`, `dead`, `success_never`, `success_always`,
    /// `undeclared`, `requires`, `drift`,
    /// `plan_gap` (#712), `fallback` (#988), `shared_route` (#999),
    /// `event_missing`, `prop_missing`, `event_undeclared` (#1079).
    pub kind: &'static str,
    /// `warning`: the map and the usage say two different things. `info`:
    /// anything else.
    pub level: &'static str,
    /// The feature concerned, if any.
    pub feature: Option<String>,
    /// What is wrong.
    pub message: String,
    /// The numbers behind it, in words.
    pub evidence: String,
    /// The numbers behind it.
    pub numbers: Numbers,
    /// A YAML change that fixes it (to adapt, then `features push`).
    pub fix: Option<String>,
    /// Events or users affected: findings are ranked by it.
    pub impact: i64,
}

/// One feature's numbers.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FeatureHealth {
    /// Key.
    pub key: String,
    /// Name.
    pub name: String,
    /// Area, if declared.
    pub area: Option<String>,
    /// Events, last 30 days.
    pub uses: i64,
    /// Users, last 30 days.
    pub users: i64,
    /// `users` before the average of the days, to make a share of.
    #[serde(skip)]
    pub user_days: i64,
    /// Users who reached its success event, last 30 days.
    pub success_users: i64,
    /// `success_users` over `users`; none without a success event or a
    /// user.
    pub success_rate: Option<f64>,
    /// Its 95% range (#1097, D-240).
    pub success_rate_range: Option<Range>,
    /// Events, the 30 days before.
    pub prev_uses: i64,
    /// Users, the 30 days before.
    pub prev_users: i64,
    /// Users who reached success, the 30 days before.
    pub prev_success_users: i64,
    /// `ok` (no warning names it), `dead`, `quiet` (unused, as its stage
    /// or cadence allows, #1080), `no_success`, `low_sample` (no user to
    /// measure it on: visitors only, or a solo audience) or `issues` (a
    /// warning names it).
    pub status: &'static str,
    /// Why it is `low_sample` and not `dead` with a solo audience (#1002).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl FeatureHealth {
    /// Share of users who reached success (None without a success event or users).
    #[must_use]
    pub fn success_rate(&self) -> Option<f64> {
        (self.users > 0).then_some(self.success_users as f64 / self.users as f64)
    }
}

/// An area's roll-up.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AreaHealth {
    /// Name (`(none)` for features without an area).
    pub area: String,
    /// Features in it.
    pub features: usize,
    /// Events, last 30 days.
    pub uses: i64,
    /// Distinct users of any of its features.
    pub users: i64,
}

/// One rung of the adoption ladder: of the users of `from` (the
/// prerequisite), how many went on to `to` (#240).
#[derive(Debug, Clone, Default, Serialize)]
pub struct Rung {
    /// The feature required first.
    pub from: String,
    /// The feature that requires it.
    pub to: String,
    /// Users of `from`, last 30 days.
    pub from_users: i64,
    /// Of them, users of `to`.
    pub reached: i64,
    /// `reached` over `from_users`; none without a user of `from`.
    pub reached_rate: Option<f64>,
    /// Its 95% range (#1097, D-240).
    pub reached_rate_range: Option<Range>,
    /// Users of `to` who never used `from` (the declared order is wrong
    /// for them).
    pub skipped: i64,
}

/// The map's health.
#[derive(Debug, Clone, Default, Serialize)]
pub struct MapHealth {
    /// Solo or normal (#1002, D-160).
    pub audience: crate::audience::Audience,
    /// What a solo audience changes, in plain words.
    pub audience_note: Option<String>,
    /// Share of pages and clicks (30 days) that resolve to a feature.
    pub coverage: f64,
    /// Its 95% range (#1097, D-240); none without a page or a click.
    pub coverage_range: Option<Range>,
    /// Pages and clicks counted for coverage.
    pub interactions: i64,
    /// Findings: the warnings first, then the highest impact (at most 50).
    pub findings: Vec<Finding>,
    /// Findings that are warnings, listed or not.
    pub warnings: usize,
    /// Findings not listed.
    pub findings_left_out: usize,
    /// Every feature, in map order.
    pub features: Vec<FeatureHealth>,
    /// Roll-ups by area (only when some feature has one).
    pub areas: Vec<AreaHealth>,
    /// The adoption ladder, from `requires`.
    pub ladder: Vec<Rung>,
    /// Relations inferred from sessions (#283), most shared sessions
    /// first, at most [`crate::relations::MAX_RELATIONS`].
    pub relations: Vec<crate::relations::Relation>,
    /// Splits, merges and step orders to weigh, with their numbers
    /// (#1149, D-218).
    pub candidates: Vec<crate::mapshape::Shape>,
    /// Candidates not listed ([`crate::mapshape::MAX_PER_KIND`] per kind).
    pub candidates_left_out: usize,
    /// What was measured on part of the 30 days only, in words (#1184):
    /// more sessions, or more addresses, than one read returns.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub partial: Vec<String>,
    /// What could not be read, and why: its lists are empty for that reason.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<UnreadPart>,
    /// Days of the 60 read that count nobody (#489, D-070), oldest first.
    pub unavailable_days: Vec<String>,
    /// The events the map declares, with what arrived in 30 days (#1079,
    /// D-175); empty when it declares none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub declared_events: Vec<crate::tracking::Declared>,
}

/// Turn a path into a route pattern: ids (digits, long hex, uuids) become `:id`.
#[must_use]
pub fn route_for(path: &str) -> String {
    let segs: Vec<String> = path
        .trim_end_matches('/')
        .split('/')
        .map(|s| {
            let id = !s.is_empty()
                && (s.bytes().all(|b| b.is_ascii_digit())
                    || (s.len() >= 16 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')));
            if id { ":id".to_owned() } else { s.to_owned() }
        })
        .collect();
    let r = segs.join("/");
    if r.is_empty() { "/".into() } else { r }
}

/// [`route_for`] of the column `path` (an address that starts with `/`),
/// in SQL. The slashes are doubled so that two ids in a row both match.
pub(crate) const ROUTE_SQL: &str = "CASE WHEN path IS NOT NULL THEN coalesce(nullif(\
     regexp_replace(replace(regexp_replace(concat(replace(path, '/', '//'), '/'), \
     '/([0-9]+|[0-9a-fA-F-]{16,})/', '/:id/', 'g'), '//', '/'), '/+$', ''), ''), '/') END";

/// A key for a new feature from a route: `/billing/:id/invoices` → `billing-invoices`.
pub(crate) fn key_for(route: &str) -> String {
    let k: Vec<String> = route
        .split('/')
        .filter(|s| !s.is_empty() && !s.starts_with(':') && *s != "*")
        .map(|s| {
            s.to_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect()
        })
        .collect();
    let k = k.join("-");
    let k = k.trim_matches('-');
    if k.is_empty() {
        "home".into()
    } else {
        k.chars().take(64).collect()
    }
}

/// What the queries return, folded in [`assess`].
#[derive(Debug, Clone, Default)]
pub struct Usage {
    /// (feature resolved or None, current period, events, users).
    pub by_feature: Vec<(Option<String>, bool, i64, i64)>,
    /// (feature, current period, users who reached its success event).
    pub success: Vec<(String, bool, i64)>,
    /// Pages and clicks, last 30 days: (path, events, feature resolved),
    /// the most used first.
    pub paths: Vec<(String, i64, bool)>,
    /// Every page and click of the 30 days, listed in `paths` or not, and
    /// those that resolve to a feature; `None`: `paths` holds them all.
    pub interactions: Option<(i64, i64)>,
    /// Raw `feature` values sent by the app (`data-feature`), with events.
    pub tagged: Vec<(String, i64)>,
    /// (feature, one it `requires`, users of both), last 30 days.
    pub both: Vec<(String, String, i64)>,
    /// Users per area, last 30 days.
    pub areas: HashMap<String, i64>,
    /// What was read in part, in words (#1184).
    pub partial: Vec<String>,
    /// What could not be read.
    pub unread: Vec<UnreadPart>,
    /// What each session did with the features (#283).
    pub sessions: crate::mapsessions::Sessions,
    /// The relations' counts (#483); `None`: taken from `sessions`.
    pub relations: Option<crate::relations::Counts>,
    /// Who uses the project (#1002, D-160).
    pub audience: crate::audience::Audience,
    /// The current release's routes (#283, D-070).
    pub drift: crate::drift::Observed,
    /// Raw plan values sent, with their users, last 30 days (#712): read
    /// only when the map declares plans.
    pub plans: Vec<(String, i64)>,
    /// Clicks of the last 7 days whose feature is their page's (a route),
    /// not a `data-feature` of their element (#988): (feature, author
    /// label, clicks), most clicked first.
    pub fallback: Vec<(String, Option<String>, i64)>,
    /// What arrived of the declared events (#1079): read only when the
    /// map declares some.
    pub tracking: crate::tracking::Observed,
    /// How the users above are counted: with anonymous users, once a day
    /// each, and shown as the average of the days (D-322).
    pub daily: openlens_query::Daily,
}

/// A finding, from its kind and its level.
fn finding(
    (kind, level): (&'static str, &'static str),
    feature: Option<&str>,
    message: String,
    evidence: String,
    numbers: Numbers,
    fix: Option<String>,
    impact: i64,
) -> Finding {
    Finding {
        kind,
        level,
        feature: feature.map(str::to_owned),
        message,
        evidence,
        numbers,
        fix,
        impact,
    }
}

/// How a feature nobody used in 30 days is reported, from what the map
/// says of it (#1080, D-172): not at all when it is retiring (its fall is
/// expected), `info` when it is occasional or monthly with use the 30 days
/// before (one quiet month may be normal), else a `warning`.
fn unused_level(f: &openlens_featuremap::Feature, prev_uses: i64) -> Option<&'static str> {
    if f.is_retiring() {
        return None;
    }
    match f.cadence.as_deref() {
        Some("occasional") => Some("info"),
        Some("monthly") if prev_uses > 0 => Some("info"),
        _ => Some("warning"),
    }
}

/// Every user of a feature reached its success event: map health reports
/// it as a `success_always` finding (#612). It can fire on entry, before
/// the user gets value, or the feature simply always works: the reader
/// knows which.
#[must_use]
pub fn success_always(users: i64, success_users: i64) -> bool {
    users > 0 && success_users >= users
}

/// Fold measured usage into the health report (pure, so it is tested
/// without data files).
#[must_use]
pub fn assess(m: &FeatureMap, u: &Usage) -> MapHealth {
    let mut out = MapHealth::default();
    let mut findings = Vec::new();
    // Per feature.
    let mut rows: Vec<FeatureHealth> = m
        .features
        .iter()
        .map(|f| FeatureHealth {
            key: f.key.clone(),
            name: f.name.clone(),
            area: f.area.clone(),
            ..FeatureHealth::default()
        })
        .collect();
    let pos: HashMap<&str, usize> = m
        .features
        .iter()
        .enumerate()
        .map(|(i, f)| (f.key.as_str(), i))
        .collect();
    for (feat, cur, n, users) in &u.by_feature {
        let Some(i) = feat.as_deref().and_then(|k| pos.get(k)) else {
            continue;
        };
        let r = &mut rows[*i];
        if *cur {
            r.uses += n;
            r.users += users;
        } else {
            r.prev_uses += n;
            r.prev_users += users;
        }
    }
    for (feat, cur, users) in &u.success {
        let Some(r) = pos.get(feat.as_str()).map(|i| &mut rows[*i]) else {
            continue;
        };
        if *cur {
            r.success_users += users;
        } else {
            r.prev_success_users += users;
        }
    }
    for (f, r) in m.features.iter().zip(rows.iter_mut()) {
        if f.success.is_some() {
            r.success_rate = r.success_rate().map(|x| x.min(1.0));
            r.success_rate_range = Range::of(r.success_users, r.users);
        }
    }
    let any_data = u.by_feature.iter().any(|(_, cur, n, _)| *cur && *n > 0);
    for (f, r) in m.features.iter().zip(rows.iter_mut()) {
        r.status = "ok";
        if !any_data {
            continue;
        }
        if r.uses == 0 && u.audience.is_solo() {
            (r.status, r.note) = ("low_sample", Some(crate::audience::SOLO_UNUSED.into()));
            continue;
        }
        if r.uses == 0 {
            // What the map says of it (#1080, D-172): a retiring feature's
            // quiet spell is expected; an occasional one's, or a monthly
            // one's after a month with use, may be normal.
            let level = unused_level(f, r.prev_uses);
            r.status = if level == Some("warning") {
                "dead"
            } else {
                "quiet"
            };
            let Some(level) = level else {
                continue;
            };
            let had = if r.prev_uses > 0 {
                format!("{} events the 30 days before", r.prev_uses)
            } else {
                "none the 30 days before either".to_owned()
            };
            let (message, fix) = if level == "info" {
                (
                    format!(
                        "`{}` was not used in 30 days, which can be normal for {} feature",
                        f.key,
                        if f.cadence.as_deref() == Some("occasional") {
                            "an occasional"
                        } else {
                            "a monthly"
                        }
                    ),
                    format!(
                        "# If people should have used it, check the wiring (routes {:?}, data-feature=\"{}\")",
                        f.entry.routes, f.key
                    ),
                )
            } else {
                (
                    format!("`{}` was not used in 30 days", f.key),
                    format!(
                        "# Check the wiring (routes {:?}, data-feature=\"{}\"), or remove the feature if it is gone:\n- key: {}   # delete this entry",
                        f.entry.routes, f.key, f.key
                    ),
                )
            };
            findings.push(finding(
                ("dead", level),
                Some(&f.key),
                message,
                format!("0 events in 30 days, {had}"),
                Numbers::count(0),
                Some(fix),
                r.prev_uses.max(1),
            ));
            continue;
        }
        let Some(ev) = &f.success else {
            r.status = "no_success";
            continue;
        };
        // Only visitors used it (#1167): no user to measure its success on.
        if r.users == 0 {
            r.status = "low_sample";
            continue;
        }
        if r.success_users == 0 {
            r.status = "issues";
            let n = averages::of(u, r.users);
            findings.push(finding(
                ("success_never", "warning"),
                Some(&f.key),
                format!("no user of `{}` reached its success event `{ev}` in 30 days", f.key),
                format!("{n} users used the feature, 0 reached `{ev}`"),
                Numbers::share(0, n),
                Some(format!(
                    "# Track it where the user gets value: openlens.track(\"{ev}\")\n# or point success at an event the app sends:\n- key: {}\n  success: <event name>",
                    f.key
                )),
                r.users,
            ));
        } else if success_always(r.users, r.success_users) {
            let (ok, n) = (averages::of(u, r.success_users), averages::of(u, r.users));
            findings.push(finding(
                ("success_always", "info"),
                Some(&f.key),
                format!("every user of `{}` reached its success event `{ev}`", f.key),
                format!("{ok} of {n} users reached it in 30 days"),
                Numbers::share(ok, n),
                Some(format!(
                    "# If it fires when the feature opens, pick the event that means the job is done:\n- key: {}\n  success: <later event>",
                    f.key
                )),
                r.users,
            ));
        }
    }
    // The tracking plan (#1079, D-175): an `event_missing` on a success
    // event replaces its `success_never`.
    let used: HashSet<&str> = rows
        .iter()
        .filter(|r| r.uses > 0)
        .map(|r| r.key.as_str())
        .collect();
    let tracked = crate::tracking::findings(m, &u.tracking, &used, u.audience.is_solo());
    let replaced: HashSet<String> = tracked
        .iter()
        .filter(|(event, f)| {
            f.kind == "event_missing"
                && m.features.iter().any(|x| {
                    f.feature.as_deref() == Some(x.key.as_str())
                        && x.success.as_deref() == Some(event.as_str())
                })
        })
        .filter_map(|(_, f)| f.feature.clone())
        .collect();
    findings.retain(|f| {
        !(f.kind == "success_never" && f.feature.as_ref().is_some_and(|k| replaced.contains(k)))
    });
    findings.extend(tracked.into_iter().map(|(_, f)| f));
    out.declared_events = crate::tracking::declared(m, &u.tracking);
    // Coverage and unmapped pages.
    let (total, mapped) = u.interactions.unwrap_or_else(|| {
        u.paths
            .iter()
            .fold((0_i64, 0_i64), |(all, mapped), (_, n, f)| {
                (all + n, mapped + if *f { *n } else { 0 })
            })
    });
    out.interactions = total;
    out.coverage = if total > 0 {
        mapped as f64 / total as f64
    } else {
        1.0
    };
    out.coverage_range = Range::of(mapped, total);
    let mut unmapped: BTreeMap<String, i64> = BTreeMap::new();
    for (path, n, f) in &u.paths {
        if !f {
            *unmapped.entry(route_for(path)).or_default() += n;
        }
    }
    let drift = crate::drift::findings(&u.drift);
    // A new route is reported as drift, the more specific finding; those
    // past its list count here.
    unmapped.retain(|r, _| !drift.iter().any(|(d, _)| d == r));
    findings.extend(drift.into_iter().map(|(_, f)| f));
    out.relations = match &u.relations {
        Some(c) => crate::relations::from_counts(m, c),
        None => crate::relations::infer(m, &u.sessions),
    };
    (out.audience, out.audience_note) = (u.audience, u.audience.note());
    out.partial.clone_from(&u.partial);
    out.unread.clone_from(&u.unread);
    crate::audience::hide(u.audience, &mut out.relations);
    // One or two people are not a way to cut a feature (#1002, D-160).
    if !u.audience.is_solo() {
        (out.candidates, out.candidates_left_out) =
            crate::mapshape::candidates(m, &u.sessions, &out.relations);
    }
    out.relations.truncate(crate::relations::MAX_RELATIONS);
    let mut unmapped: Vec<(String, i64)> = unmapped.into_iter().collect();
    unmapped.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut not_listed = unmapped.len().saturating_sub(MAX_ROUTES);
    for (route, n) in unmapped.iter().take(MAX_ROUTES) {
        let key = key_for(route);
        findings.push(finding(
            ("coverage", "warning"),
            None,
            format!("`{route}` is used but belongs to no feature"),
            format!(
                "{n} pages and clicks in 30 days ({} of all)",
                crate::shares::words(*n as f64 / total.max(1) as f64)
            ),
            Numbers::share(*n, total),
            Some(format!(
                "# Add the route to the feature it belongs to, or declare it:\n- key: {key}\n  name: {}\n  entry:\n    routes: [\"{route}\"]",
                key.replace('-', " ")
            )),
            *n,
        ));
    }
    // Overlaps: a path several features claim (the first one wins).
    let mut overlaps: BTreeMap<(String, String), (i64, String)> = BTreeMap::new();
    for (path, n, _) in &u.paths {
        let fs = m.features_for_path(path);
        if fs.len() > 1 {
            for other in &fs[1..] {
                let e = overlaps
                    .entry((fs[0].to_owned(), (*other).to_owned()))
                    .or_insert((0, path.clone()));
                e.0 += n;
            }
        }
    }
    for ((a, b), (n, path)) in overlaps {
        findings.push(finding(
            ("overlap", "warning"),
            Some(&b),
            format!("routes of `{a}` and `{b}` both match `{path}`: it counts for `{a}` only"),
            format!("{n} pages and clicks in 30 days on paths both claim"),
            Numbers::count(n),
            Some(format!(
                "# Make the routes disjoint (`*` matches everything below), or put `{b}` first:\n- key: {a}\n  entry:\n    routes: [<narrower routes>]"
            )),
            n,
        ));
    }
    // `server:` routes several features claim (#999).
    findings.extend(shared::shared_routes(m, &rows));
    // Raw plan values no plan matches (#712, D-113), like role gaps: they
    // count as `unmatched:<value>` and in no upgrade or downgrade.
    if !m.plans.is_empty() {
        for (raw, n) in &u.plans {
            if m.resolve_plan(raw).is_none() {
                findings.push(finding(
                    ("plan_gap", "warning"),
                    None,
                    format!("the app sends the plan `{raw}` but no plan of the map matches it"),
                    format!("{n} users in 30 days"),
                    Numbers::count(*n),
                    Some(format!(
                        "# Add it to the `match` list of the plan it belongs to:\nplans:\n  - key: <plan>\n    match: [\"{raw}\"]"
                    )),
                    *n,
                ));
            }
        }
    }
    // data-feature values the map does not declare.
    for (k, n) in &u.tagged {
        if m.current_key(k).is_none() && openlens_featuremap::valid_key(k) {
            findings.push(finding(
                ("undeclared", "warning"),
                Some(k),
                format!("the app tags `{k}` (data-feature) but the map has no such feature"),
                format!("{n} events in 30 days"),
                Numbers::count(*n),
                Some(format!(
                    "- key: {k}\n  name: {}\n  success: <event that means value>\n# or, if it was renamed: renamed_from: [{k}] on the new feature",
                    k.replace(['-', '_'], " ")
                )),
                *n,
            ));
        }
    }
    // Clicks on elements with no data-feature, counted for their page's
    // feature (#988): a hint to tag the controls that are their own
    // feature. Information only: the route claims them rightly.
    let mut fallback: BTreeMap<&str, Fallback<'_>> = BTreeMap::new();
    for (feat, label, n) in &u.fallback {
        let e = fallback.entry(feat.as_str()).or_default();
        e.clicks += n;
        match label {
            Some(l) => e.labels.push((l.as_str(), *n)),
            None => e.bare += n,
        }
    }
    for (
        feat,
        Fallback {
            clicks: n,
            mut labels,
            bare,
        },
    ) in fallback
    {
        labels.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let mut listed: Vec<String> = labels
            .iter()
            .take(FALLBACK_LABELS)
            .map(|(l, c)| format!("{} ({c})", serde_json::to_string(l).unwrap_or_default()))
            .collect();
        if labels.len() > FALLBACK_LABELS {
            listed.push(format!("{} more labels", labels.len() - FALLBACK_LABELS));
        }
        if bare > 0 {
            listed.push(format!("{bare} clicks without a label"));
        }
        findings.push(finding(
            ("fallback", "info"),
            Some(feat),
            format!("{n} clicks a week on buttons with no data-feature fall back to `{feat}`"),
            format!("last 7 days, by author label (aria-label or title): {}", listed.join(", ")),
            Numbers::count(n),
            Some(format!(
                "# Tag the controls that are a feature of their own in the app's code,\n# e.g. <button data-feature=\"<key>\" ...>, then declare it:\n- key: <key>\n  name: <name>\n  success: <event that means value>\n# Controls that belong to `{feat}` can stay as they are."
            )),
            n,
        ));
    }
    // Ladder and `requires` contradicted by usage.
    let users_of = |k: &str| pos.get(k).map_or(0, |i| rows[*i].users);
    let both: HashMap<(&str, &str), i64> = u
        .both
        .iter()
        .map(|(f, r, n)| ((f.as_str(), r.as_str()), *n))
        .collect();
    for f in &m.features {
        let to = users_of(&f.key);
        for r in &f.requires {
            let from = users_of(r);
            let reached = both
                .get(&(f.key.as_str(), r.as_str()))
                .copied()
                .unwrap_or(0);
            let skipped = (to - reached).max(0);
            let rung = Rung {
                from: r.clone(),
                to: f.key.clone(),
                from_users: from,
                reached,
                reached_rate: (from > 0).then_some(reached as f64 / from as f64),
                reached_rate_range: Range::of(reached, from),
                skipped,
            };
            if skipped > 0 {
                let (skipped, to) = (averages::of(u, skipped), averages::of(u, to));
                // With anonymous users, two features of one person are only
                // known on the same day (D-322).
                let (that_day, evidence) = if u.daily.on() {
                    let of = format!("{skipped} of the {to} users of `{}`", f.key);
                    let text = format!("on an average day, {of} did not use `{r}` that day");
                    (" on the same day", text)
                } else {
                    let of = format!("{skipped} of {to} users of `{}`", f.key);
                    ("", format!("{of} did not use `{r}` in the same 30 days"))
                };
                findings.push(finding(
                    ("requires", "info"),
                    Some(&f.key),
                    format!(
                        "some users of `{}` did not use `{r}`{that_day}, which it requires",
                        f.key
                    ),
                    evidence,
                    Numbers::share(skipped, to),
                    Some(format!(
                        "# If `{r}` is not a step before `{}`:\n- key: {}\n  requires: []   # drop `{r}`",
                        f.key, f.key
                    )),
                    skipped,
                ));
            }
            out.ladder.push(rung);
        }
    }
    // Areas.
    if m.features.iter().any(|f| f.area.is_some()) {
        let mut areas: BTreeMap<String, (usize, i64)> = BTreeMap::new();
        for (f, r) in m.features.iter().zip(&rows) {
            let a = areas
                .entry(f.area.clone().unwrap_or_else(|| "(none)".into()))
                .or_default();
            a.0 += 1;
            a.1 += r.uses;
        }
        out.areas = areas
            .into_iter()
            .map(|(area, (features, uses))| AreaHealth {
                users: u.areas.get(&area).copied().unwrap_or(0),
                area,
                features,
                uses,
            })
            .collect();
        // An area with no count falls back to its largest feature's users (a
        // lower bound).
        for a in &mut out.areas {
            if a.users == 0 {
                a.users = m
                    .features
                    .iter()
                    .zip(&rows)
                    .filter(|(f, _)| f.area.as_deref().unwrap_or("(none)") == a.area)
                    .map(|(_, r)| r.users)
                    .max()
                    .unwrap_or(0);
            }
        }
    }
    for f in findings.iter().filter(|f| f.level != "info") {
        if let Some(k) = &f.feature
            && let Some(i) = pos.get(k.as_str())
            && rows[*i].status == "ok"
        {
            rows[*i].status = "issues";
        }
    }
    let warning = |f: &Finding| f.level == "warning";
    findings.sort_by(|a, b| warning(b).cmp(&warning(a)).then(b.impact.cmp(&a.impact)));
    // The unclaimed routes past their list are warnings too.
    out.warnings = findings.iter().filter(|f| warning(f)).count() + not_listed;
    not_listed += findings.len().saturating_sub(MAX_FINDINGS);
    findings.truncate(MAX_FINDINGS);
    out.findings_left_out = not_listed;
    out.findings = findings;
    out.features = rows;
    averages::show(&mut out, u);
    out
}

/// Measure the map on the last 60 days and assess it, every day from the
/// events (see [`map_health_in`] to read the rollups).
pub async fn map_health(
    q: &QueryEngine,
    project: &str,
    m: &FeatureMap,
    f: &Filters,
) -> Result<MapHealth> {
    map_health_in(q, project, m, None, f).await
}

/// [`map_health`] for the map version `version`: the closed days rolled
/// up with it are read from the rollups (#483, D-054).
pub async fn map_health_in(
    q: &QueryEngine,
    project: &str,
    m: &FeatureMap,
    version: Option<i64>,
    f: &Filters,
) -> Result<MapHealth> {
    let q = &q.with_params(&f.params()?);
    let days = crate::mapdays::MapDays::load(q, project, version).await?;
    measure(q, project, m, &days, f).await
}

/// Measure and assess, with `q` already bound to the filters' values.
async fn measure(
    q: &QueryEngine,
    project: &str,
    m: &FeatureMap,
    days: &crate::mapdays::MapDays,
    f: &Filters,
) -> Result<MapHealth> {
    let src = source(Some(m));
    let w30 = f.clause(30)?;
    // The addresses used most and, on the rows with no address, all of them.
    let paths = format!(
        "SELECT path, mapped, count(*) AS n FROM (SELECT path, feature IS NOT NULL AS mapped \
         FROM {src} WHERE {w30} AND event IN ('$pageview', '$click') AND path IS NOT NULL) p \
         GROUP BY GROUPING SETS ((path, mapped), (mapped)) \
         ORDER BY path IS NOT NULL, n DESC LIMIT {}",
        MAX_PATHS + 2
    );
    let tagged = format!(
        "SELECT feature, count(*) AS n FROM events WHERE {w30} AND feature IS NOT NULL \
         GROUP BY feature ORDER BY n DESC LIMIT 200"
    );
    // Clicks whose feature only comes from their page (#988).
    let w7 = f.clause(7)?;
    let own = crate::own_feature(&src);
    let fallback = format!(
        "SELECT feature, label, count(*) AS n FROM (SELECT feature, {} AS label FROM {src} \
         WHERE {w7} AND event = '$click' AND {own} IS NULL AND feature IS NOT NULL) c \
         GROUP BY feature, label ORDER BY n DESC LIMIT {MAX_LABELS}",
        crate::pages::AUTHOR_LABEL
    );
    let mut u = Usage::default();
    let (b, c, fb, people) = futures::join!(
        q.sql(project, &paths),
        q.sql(project, &tagged),
        q.sql(project, &fallback),
        days.usage(q, project, m, f, &mut u)
    );
    people?;
    let fb = fb?.rows;
    if fb.len() >= MAX_LABELS {
        u.partial.push(format!(
            "`fallback` counts the clicks of the {MAX_LABELS} buttons used most, not all of them"
        ));
    }
    for r in &fb {
        if let Some(k) = text(r, "feature") {
            u.fallback.push((k, text(r, "label"), int(r, "n")));
        }
    }
    let mut all = (0, 0);
    for r in &b?.rows {
        let mapped = r.get("mapped") == Some(&serde_json::Value::Bool(true));
        let n = int(r, "n");
        match text(r, "path") {
            Some(p) if u.paths.len() < MAX_PATHS => u.paths.push((p, n, mapped)),
            Some(_) => {}
            None => all = (all.0 + n, all.1 + if mapped { n } else { 0 }),
        }
    }
    u.interactions = Some(all);
    // More addresses than the list holds, as when they carry ids.
    if u.paths.len() >= MAX_PATHS {
        u.partial.push(format!(
            "the findings on pages (`coverage`, `overlap`) count the {MAX_PATHS} addresses used most in the last 30 days, not all of them; the share covered counts them all"
        ));
    }
    for r in &c?.rows {
        if let Some(k) = text(r, "feature") {
            u.tagged.push((k, int(r, "n")));
        }
    }
    // Raw plan values, for plan gaps (#712): only a map with plans has any.
    if !m.plans.is_empty() {
        let plans = format!(
            "SELECT plan, {} AS n FROM events WHERE {w30} \
             AND plan IS NOT NULL GROUP BY plan ORDER BY n DESC LIMIT 200",
            crate::population::people_over("timestamp", crate::Span::days(30))
        );
        for r in &q.sql(project, &plans).await?.rows {
            if let Some(p) = text(r, "plan") {
                u.plans.push((p, int(r, "n")));
            }
        }
    }
    let (s, d, rel, gone, who) = futures::join!(
        crate::mapsessions::load(q, project, m, f),
        crate::drift::load(q, project, m, f),
        days.relations(q, project, m, f),
        days.unavailable(q, project),
        crate::audience::read(q, project, chrono::Utc::now())
    );
    // Three parts of it, on every session or address of the app: without
    // one of them, the others still answer.
    let (sessions, partial) = unread::take(&mut u.unread, "candidates", s)?;
    let drift = unread::take(&mut u.unread, "drift", d)?;
    let relations = unread::take(&mut u.unread, "relations", rel)?;
    if partial {
        u.partial.push(format!(
            "`candidates` are measured on {} sessions of the last 30 days, not all of them: one read does not return more",
            sessions.len()
        ));
    }
    (u.sessions, u.drift, u.relations, u.audience) = (sessions, drift, Some(relations), who?);
    if u.drift.paths.len() >= crate::drift::MAX_PATHS {
        u.partial.push(format!(
            "`drift` counts the {} addresses used most in the current release, not all of them",
            crate::drift::MAX_PATHS
        ));
    }
    let release = u.drift.release.clone().zip(u.drift.since);
    u.tracking = crate::tracking::load(q, project, m, f, release).await?;
    let mut h = assess(m, &u);
    h.unavailable_days = gone?;
    Ok(h)
}

pub use crate::inforce::FeatureRelease;
pub use context::{
    FeatureContext, FeatureError, FeatureFlag, FeatureSession, PARTS, feature_context,
    feature_context_of,
};
pub use unread::UnreadPart;

/// One feature's clicks that fell back to it from the route (#988): all of
/// them, by author label, and those with no label.
#[derive(Default)]
struct Fallback<'a> {
    clicks: i64,
    labels: Vec<(&'a str, i64)>,
    bare: i64,
}

mod averages;
mod context;
mod shared;
#[cfg(test)]
mod tests;
mod unread;
