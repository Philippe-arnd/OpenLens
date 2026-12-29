//! Delivery metrics (#523, part of #237, D-068): how often a project ships
//! to each environment, how long a change takes to reach its users, how
//! often a change fails and how long it takes to recover, over a period
//! (90 days by default). Definitions in `docs/kpis.md`.
//!
//! A **change** is one of:
//! - with the deploy hook (D-053) in the environment: a succeeded deploy,
//!   or a failed one (a change that never shipped);
//! - else, from traffic (D-049): a release that reached live (95 % of a
//!   day's visitors) or that was rolled back (it took the majority, then an
//!   older release took it back). It ships on the first day it held the
//!   majority, and is live on the first day it reached 95 %.
//!
//! A change **failed** when its deploy failed, a later deploy reported a
//! rollback, traffic shows its release rolled back, or the owner or their
//! agent recorded that its release *regressed* (#1144, #1145): without a
//! finding, only failed deploys and rollbacks count, and the metrics say
//! which. It is **restored** at the
//! rollback, or at the next shipped change that did not fail.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use openlens_meta::deploys::Deploy;
use serde::Serialize;

use crate::deploys::{self, Seen, Status};
use crate::releases::{Daily, LIVE_SHARE, PRODUCTION, Release, Releases, STAGING, WINDOW_DAYS};

/// The default period, in days, and the longest: release traffic is read
/// over [`WINDOW_DAYS`].
pub const DEFAULT_DAYS: i64 = WINDOW_DAYS;
/// Why lead time is unknown when no commit range was recorded.
pub const NO_COMMITS: &str = "unknown: no first commit recorded; set it with `openlens-cli release --commit` or a GitHub link";

/// Where an environment's changes come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The deploy hook's succeeded and failed deploys.
    Deploys,
    /// Releases reaching live, from the share of daily visitors.
    Releases,
    /// Nothing shipped in the period.
    None,
}

/// What the other parts of #237 know about releases, when they know it.
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// First commit of each release (Unix seconds), from the commit range
    /// `openlens-cli release` records (#237 part 4).
    pub first_commit: HashMap<String, i64>,
    /// (environment, release) whose finding concludes *regressed* (#1144).
    pub regressed: HashSet<(String, String)>,
}

/// One change to one environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// When it reached users (deploy time, or its first majority day), or
    /// was attempted, for a failed deploy (Unix seconds).
    pub at: i64,
    /// When it was live (Unix seconds): the end of its lead time.
    pub live_at: i64,
    /// Its release, when known.
    pub release: Option<String>,
    /// It reached users (false for a failed deploy).
    pub shipped: bool,
    /// It failed.
    pub failed: bool,
    /// It failed by its release's finding alone: no failed deploy, no
    /// rollback.
    pub by_finding: bool,
    /// When a rollback put the previous release back, if one did.
    pub restored_at: Option<i64>,
}

/// The delivery metrics of one environment.
#[derive(Debug, Clone, Serialize)]
pub struct Metrics {
    /// Environment.
    pub environment: String,
    /// Where its changes come from.
    pub source: Source,
    /// Changes shipped in the period (deploy frequency).
    pub deploys: usize,
    /// Changes shipped per week.
    pub per_week: f64,
    /// Median seconds from a release's first commit to live.
    pub lead_time_secs: Option<i64>,
    /// Releases the lead time is the median of.
    pub lead_time_samples: usize,
    /// Why there is no lead time, when there is none.
    pub lead_time_note: Option<String>,
    /// Changes in the period: shipped, or failed deploys.
    pub changes: usize,
    /// Changes that failed.
    pub failures: usize,
    /// `failures / changes`; none with no change.
    pub change_failure_rate: Option<f64>,
    /// Failures counted because a finding says the release regressed; the
    /// others are failed deploys and rollbacks (#1145).
    pub failures_from_findings: usize,
    /// Median seconds from a failed change to its restore.
    pub restore_secs: Option<i64>,
    /// Failures restored.
    pub restored: usize,
    /// Failures not restored yet.
    pub unrestored: usize,
}

/// The delivery metrics of a project.
#[derive(Debug, Clone, Serialize)]
pub struct Delivery {
    /// Days of the period.
    pub days: i64,
    /// Time zone of the days.
    pub timezone: String,
    /// Production first, then staging, then the others by name.
    pub environments: Vec<Metrics>,
    /// The first day whose traffic was read, when the oldest days are
    /// missing: more releases and days than one read returns (#1184).
    /// Changes before it are not counted from traffic.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_from: Option<String>,
}

/// The first event of each release in `daily`.
fn firsts(daily: &[Daily]) -> HashMap<&str, i64> {
    let mut first: HashMap<&str, i64> = HashMap::new();
    for d in daily {
        let e = first.entry(d.release.as_str()).or_insert(d.first);
        *e = (*e).min(d.first);
    }
    first
}

/// The day up to which a release may have been there before the traffic was
/// read, in the zone `tz`: the first of the [`WINDOW_DAYS`], which is read
/// in part, or the first of a cut read ([`Delivery::read_from`]).
fn there_before(read_from: Option<&str>, tz: &str, now: DateTime<Utc>) -> String {
    let tz = tz.parse().unwrap_or(chrono_tz::UTC);
    let first = (now - Duration::days(WINDOW_DAYS - 1)).with_timezone(&tz);
    let first = first.format("%Y-%m-%d").to_string();
    match read_from {
        Some(day) if day > first.as_str() => day.to_owned(),
        _ => first,
    }
}

/// The changes of one environment from its traffic: each release that
/// reached live or was rolled back, oldest first. Those seen on
/// the day `before` or earlier are left out ([`there_before`]): when they
/// shipped is not known, nor which of two of them is the older one.
#[must_use]
pub fn from_traffic(daily: &[Daily], before: &str) -> Vec<Change> {
    let first = firsts(daily);
    let rank = |r: &str| (first.get(r).copied().unwrap_or(i64::MAX), r.to_owned());
    let mut days: BTreeMap<&str, Vec<&Daily>> = BTreeMap::new();
    for d in daily.iter().filter(|d| d.visitors > 0) {
        days.entry(d.day.as_str()).or_default().push(d);
    }
    // Per release: first majority, first live, rollback.
    #[derive(Default)]
    struct Track {
        major: Option<i64>,
        live: Option<i64>,
        rolled_back: Option<i64>,
    }
    let mut track: HashMap<&str, Track> = HashMap::new();
    let mut holder: Option<&str> = None;
    for rows in days.values() {
        let total = rows.iter().map(|d| d.visitors).sum::<i64>().max(1);
        for d in rows {
            let r = d.release.as_str();
            let share = d.visitors as f64 / total as f64;
            if share > 0.5 {
                if let Some(h) = holder.filter(|h| *h != r)
                    && rank(r) < rank(h)
                    && let Some(old) = track.get_mut(h)
                    && old.rolled_back.is_none()
                {
                    old.rolled_back = Some(d.first);
                }
                let t = track.entry(r).or_default();
                t.major = t.major.or(Some(d.first));
                holder = Some(r);
            }
            if share >= LIVE_SHARE {
                let t = track.entry(r).or_default();
                t.live = t.live.or(Some(d.first));
            }
        }
    }
    let there: HashSet<&str> = daily
        .iter()
        .filter(|d| d.day.as_str() <= before)
        .map(|d| d.release.as_str())
        .collect();
    let mut out: Vec<Change> = track
        .into_iter()
        .filter(|(r, _)| !there.contains(r))
        .filter(|(_, t)| t.live.is_some() || t.rolled_back.is_some())
        .filter_map(|(r, t)| {
            let at = t.major.or(t.live)?;
            Some(Change {
                at,
                live_at: t.live.unwrap_or(at),
                release: Some(r.to_owned()),
                shipped: true,
                failed: t.rolled_back.is_some(),
                by_finding: false,
                restored_at: t.rolled_back,
            })
        })
        .collect();
    out.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.release.cmp(&b.release)));
    out
}

/// The changes of one environment from its deploys (oldest first, each
/// with the release it is tied to): each succeeded deploy, and each
/// failed one. A rollback restores the failed deploys right before it;
/// without any, it marks the latest succeeded one failed, restored then.
#[must_use]
pub fn from_deploys(deploys: &[(&Deploy, Option<String>)]) -> Vec<Change> {
    let mut out: Vec<Change> = Vec::new();
    for (d, release) in deploys {
        match Status::parse(&d.status) {
            // A deploy not tied to traffic yet keeps the release it names
            // (a release recorded before its first user, #633).
            Some(Status::Succeeded) => out.push(Change {
                at: d.at,
                live_at: d.at,
                release: release.clone().or_else(|| d.release.clone()),
                shipped: true,
                failed: false,
                by_finding: false,
                restored_at: None,
            }),
            Some(Status::Failed) => out.push(Change {
                at: d.at,
                live_at: d.at,
                release: release.clone().or_else(|| d.release.clone()),
                shipped: false,
                failed: true,
                by_finding: false,
                restored_at: None,
            }),
            Some(Status::RolledBack) => {
                let shipped = out.iter().rposition(|c| c.shipped);
                let mut failed = false;
                for c in out.iter_mut().skip(shipped.map_or(0, |i| i + 1)) {
                    if c.restored_at.is_none() {
                        c.restored_at = Some(d.at);
                        failed = true;
                    }
                }
                // After a failed deploy, the users stay on the change that
                // shipped before it: that one did not fail.
                if !failed
                    && let Some(c) = out
                        .iter_mut()
                        .rev()
                        .find(|c| c.shipped && c.restored_at.is_none())
                {
                    c.failed = true;
                    c.restored_at = Some(d.at);
                }
            }
            Some(Status::Started) | None => {}
        }
    }
    out
}

fn median(mut v: Vec<i64>) -> Option<i64> {
    v.sort_unstable();
    let mid = v.len() / 2;
    let upper = *v.get(mid)?;
    if mid * 2 == v.len() {
        // An even count: the mean of the two middle values.
        Some((*v.get(mid.checked_sub(1)?)? + upper) / 2)
    } else {
        Some(upper)
    }
}

/// The metrics of one environment from its changes (oldest first), those
/// at or after `since` counted, over a period of `days`.
#[must_use]
pub fn metrics(
    environment: &str,
    source: Source,
    changes: &[Change],
    since: i64,
    days: i64,
    known: &Known,
) -> Metrics {
    let counted: Vec<&Change> = changes.iter().filter(|c| c.at >= since).collect();
    let deploys = counted.iter().filter(|c| c.shipped).count();
    let failures: Vec<&Change> = counted.iter().copied().filter(|c| c.failed).collect();
    let mut restores = Vec::new();
    for f in &failures {
        let next = changes
            .iter()
            .filter(|c| c.at > f.at && c.shipped && !c.failed)
            .map(|c| c.at)
            .min();
        if let Some(t) = [f.restored_at, next].into_iter().flatten().min() {
            restores.push((t - f.at).max(0));
        }
    }
    let leads: Vec<i64> = counted
        .iter()
        .filter(|c| c.shipped)
        .filter_map(|c| {
            let t = *known.first_commit.get(c.release.as_deref()?)?;
            (t <= c.live_at).then_some(c.live_at - t)
        })
        .collect();
    let lead_time_note = if !leads.is_empty() {
        None
    } else if known.first_commit.is_empty() {
        Some(NO_COMMITS.to_owned())
    } else {
        Some("unknown: no release with a first commit shipped in this period".to_owned())
    };
    let (n, failed) = (counted.len(), failures.len());
    Metrics {
        environment: environment.to_owned(),
        source,
        deploys,
        per_week: deploys as f64 * 7.0 / days.max(1) as f64,
        lead_time_samples: leads.len(),
        lead_time_secs: median(leads),
        lead_time_note,
        changes: n,
        failures: failed,
        change_failure_rate: (n > 0).then_some(failed as f64 / n as f64),
        failures_from_findings: failures.iter().filter(|c| c.by_finding).count(),
        restored: restores.len(),
        unrestored: failed.saturating_sub(restores.len()),
        restore_secs: median(restores),
    }
}

/// The (environment, release) pairs among `releases` whose finding says
/// they regressed, as `releases.list` carries it.
#[must_use]
pub fn regressed(releases: &[Release]) -> HashSet<(String, String)> {
    releases
        .iter()
        .filter(|r| {
            r.finding
                .as_ref()
                .is_some_and(|f| f.latest.said.conclusion == "regressed")
        })
        .map(|r| (r.environment.clone(), r.release.clone()))
        .collect()
}

/// Mark the changes of `env` whose release was found regressed as failed.
fn with_findings(changes: &mut [Change], env: &str, known: &Known) {
    for c in changes.iter_mut().filter(|c| !c.failed) {
        if let Some(r) = &c.release
            && known.regressed.contains(&(env.to_owned(), r.clone()))
        {
            c.failed = true;
            c.by_finding = true;
        }
    }
}

fn env_rank(e: &str) -> (u8, &str) {
    match e {
        PRODUCTION => (0, e),
        STAGING => (1, e),
        _ => (2, e),
    }
}

/// The delivery metrics over the last `days` days (1 to [`WINDOW_DAYS`]) of
/// the project whose releases are `listed` ([`crate::releases::releases`]),
/// in every environment listed or in `environment` only (engine command
/// `releases.delivery`). They count from the days the list was read from:
/// nothing more is read (D-267). `deploys` are the hook's
/// ([`openlens_meta::Meta::deploys`]), oldest first; `known` what the commit
/// ranges and findings say.
#[must_use]
pub fn delivery(
    listed: &Releases,
    environment: Option<&str>,
    days: i64,
    deploys: &[Deploy],
    known: &Known,
) -> Delivery {
    let (now, days) = (Utc::now(), days.clamp(1, WINDOW_DAYS));
    let since = now.timestamp() - days * 86_400;
    let tz = listed.timezone.as_str();
    let before = there_before(listed.read_from.as_deref(), tz, now);
    let traffic = (&listed.daily, before.as_str());
    Delivery {
        read_from: listed.read_from.clone(),
        ..assemble(traffic, deploys, environment, (since, days), tz, known)
    }
}

/// The metrics of every environment with traffic or deploys. The traffic
/// goes with the day of [`there_before`]; `period` is its start (Unix
/// seconds) and its length in days.
fn assemble(
    (per_env, before): (&HashMap<String, Vec<Daily>>, &str),
    deploys: &[Deploy],
    environment: Option<&str>,
    period: (i64, i64),
    tz: &str,
    known: &Known,
) -> Delivery {
    let (since, days) = period;
    let asked = |env: &str| environment.is_none_or(|e| e == env);
    let ds: Vec<Deploy> = deploys
        .iter()
        .filter(|d| asked(&d.environment))
        .cloned()
        .collect();
    // The releases seen, to tie deploys to them as `releases.list` does.
    let seen: Vec<Seen> = per_env
        .iter()
        .filter(|(env, _)| asked(env))
        .flat_map(|(env, rows)| {
            firsts(rows).into_iter().map(move |(r, t)| Seen {
                environment: env.clone(),
                release: r.to_owned(),
                first: t,
            })
        })
        .collect();
    let tied = deploys::link(&ds, &seen);
    let mut envs: Vec<String> = per_env.keys().filter(|e| asked(e)).cloned().collect();
    envs.extend(ds.iter().map(|d| d.environment.clone()));
    envs.sort_by(|a, b| env_rank(a).cmp(&env_rank(b)));
    envs.dedup();
    let mut out = Vec::with_capacity(envs.len());
    for env in envs {
        let daily = per_env.get(&env).map(Vec::as_slice).unwrap_or_default();
        let traffic = from_traffic(daily, before);
        let mine: Vec<(&Deploy, Option<String>)> = ds
            .iter()
            .zip(&tied)
            .filter(|(d, _)| d.environment == env)
            .map(|(d, t)| (d, t.clone()))
            .collect();
        let hooked = mine.iter().any(|(d, _)| {
            d.at >= since
                && matches!(
                    Status::parse(&d.status),
                    Some(Status::Succeeded | Status::Failed)
                )
        });
        let (source, mut changes) = if hooked {
            let mut cs = from_deploys(&mine);
            // A release traffic shows rolled back fails its deploys.
            for c in &mut cs {
                let back = c.release.as_ref().and_then(|r| {
                    traffic
                        .iter()
                        .find(|t| t.release.as_ref() == Some(r) && t.failed)
                });
                if let Some(t) = back {
                    c.failed = true;
                    c.restored_at = c.restored_at.or(t.restored_at);
                }
            }
            (Source::Deploys, cs)
        } else if traffic.iter().any(|c| c.at >= since) {
            (Source::Releases, traffic)
        } else {
            (Source::None, Vec::new())
        };
        with_findings(&mut changes, &env, known);
        out.push(metrics(&env, source, &changes, since, days, known));
    }
    Delivery {
        days,
        timezone: tz.to_owned(),
        environments: out,
        read_from: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Days `1..` of `(release, visitors)`, a day apart.
    fn days(rows: &[&[(&str, i64)]]) -> Vec<Daily> {
        rows.iter()
            .enumerate()
            .flat_map(|(i, rs)| {
                rs.iter().map(move |(r, n)| Daily {
                    day: format!("2026-11-{:02}", i + 1),
                    release: (*r).to_owned(),
                    visitors: *n,
                    first: i as i64 * 86_400,
                })
            })
            .collect()
    }

    fn dep(release: &str, status: Status, at: i64) -> Deploy {
        Deploy {
            environment: PRODUCTION.into(),
            release: Some(release.into()),
            commit: None,
            status: status.as_str().into(),
            at,
            source: "plain".into(),
        }
    }

    #[test]
    fn traffic_counts_releases_reaching_live_and_rollbacks_as_failures() {
        let d = days(&[
            &[("v1", 100)],
            &[("v1", 10), ("v2", 90)],
            &[("v1", 99), ("v2", 1)],
            &[("v1", 2), ("v3", 98)],
        ]);
        let cs = from_traffic(&d, "");
        let names: Vec<_> = cs.iter().filter_map(|c| c.release.as_deref()).collect();
        assert_eq!(names, ["v1", "v2", "v3"]);
        let v2 = &cs[1];
        assert!(v2.failed, "an older release took the majority back");
        assert!(v2.restored_at > Some(v2.at));
        let m = metrics(PRODUCTION, Source::Releases, &cs, 0, 7, &Known::default());
        assert_eq!((m.deploys, m.failures, m.restored), (3, 1, 1));
        assert!(m.change_failure_rate > Some(0.0) && m.change_failure_rate < Some(1.0));
        assert!(m.lead_time_secs.is_none());
        assert!(m.lead_time_note.is_some(), "an unknown lead time says why");
    }

    #[test]
    fn a_canary_that_never_took_the_users_is_not_a_change() {
        let d = days(&[&[("v1", 100)], &[("v1", 95), ("v2", 5)]]);
        let cs = from_traffic(&d, "");
        assert!(cs.iter().all(|c| c.release.as_deref() == Some("v1")));
    }

    /// Two releases were there when the read starts: which one is older, and
    /// when they shipped, is not known.
    #[test]
    fn a_release_there_on_the_first_day_read_is_not_a_change() {
        let d = days(&[
            &[("old", 40), ("older", 60)],
            &[("old", 60), ("older", 40)],
            &[("old", 1), ("older", 99)],
            &[("older", 1), ("new", 99)],
            &[("older", 98), ("new", 2)],
        ]);
        let names = |before: &str| -> Vec<(String, bool)> {
            from_traffic(&d, before)
                .into_iter()
                .filter_map(|c| Some((c.release?, c.failed)))
                .collect()
        };
        let new = ("new".to_owned(), true);
        // Read from the first day on, `older` looks rolled back.
        assert_eq!(names(""), [("older".to_owned(), true), new.clone()]);
        assert_eq!(names("2026-11-01"), [new], "its rollback is known");
    }

    /// The 90 days start inside a day, and a cut read starts later.
    #[test]
    fn a_release_ships_when_a_day_was_read_before_it() {
        let now: DateTime<Utc> = "2026-11-29T23:30:00Z".parse().unwrap();
        assert_eq!(there_before(None, "UTC", now), "2026-09-01");
        for (cut, day) in [
            (None, "2026-09-02"),
            (Some("2026-08-31"), "2026-09-02"),
            (Some("2026-10-05"), "2026-10-05"),
        ] {
            assert_eq!(there_before(cut, "Europe/Paris", now), day);
        }
    }

    /// v2 never reached the users: rolling it back takes nothing from v1.
    #[test]
    fn a_rollback_after_a_failed_deploy_restores_that_deploy() {
        let ds = [
            dep("v1", Status::Succeeded, 100),
            dep("v2", Status::Failed, 1_000),
            dep("v2", Status::Failed, 1_100),
            dep("v2", Status::RolledBack, 1_300),
        ];
        let read = |ds: &[Deploy]| {
            let tied: Vec<_> = ds.iter().map(|d| (d, d.release.clone())).collect();
            let known = Known::default();
            metrics(
                PRODUCTION,
                Source::Deploys,
                &from_deploys(&tied),
                0,
                7,
                &known,
            )
        };
        let m = read(&ds);
        assert_eq!((m.changes, m.failures), (3, 2), "v1 did not fail");
        assert_eq!((m.restored, m.unrestored), (2, 0));
        assert!(m.restore_secs < Some(1_000), "{:?}", m.restore_secs);
        // Rolled back once more: now v1 is taken back.
        let mut more = ds.to_vec();
        more.push(dep("v1", Status::RolledBack, 2_000));
        assert_eq!(read(&more).failures, 3);
    }

    #[test]
    fn deploys_fail_by_status_rollback_or_finding_and_are_restored_after() {
        let ds = [
            dep("v1", Status::Started, 0),
            dep("v1", Status::Succeeded, 100),
            dep("v2", Status::Failed, 1_000),
            dep("v3", Status::Succeeded, 2_000),
            dep("v3", Status::RolledBack, 2_500),
            dep("v4", Status::Succeeded, 5_000),
            dep("v5", Status::Succeeded, 9_000),
        ];
        let tied: Vec<(&Deploy, Option<String>)> =
            ds.iter().map(|d| (d, d.release.clone())).collect();
        let mut cs = from_deploys(&tied);
        let mut known = Known::default();
        known.regressed.insert((PRODUCTION.into(), "v4".into()));
        known.first_commit.insert("v5".into(), 8_000);
        with_findings(&mut cs, PRODUCTION, &known);
        let m = metrics(PRODUCTION, Source::Deploys, &cs, 0, 7, &known);
        assert_eq!(m.deploys, 4, "succeeded deploys only");
        assert_eq!(m.changes, 5, "a failed deploy is a change too");
        assert_eq!(m.failures, 3, "failed, rolled back, found regressed");
        assert_eq!(m.failures_from_findings, 1, "and says which");
        assert_eq!((m.restored, m.unrestored), (3, 0));
        assert_eq!(m.lead_time_samples, 1);
        assert!(m.lead_time_secs > Some(0));
        assert!(m.lead_time_note.is_none());
    }

    fn found(env: &str, release: &str, conclusion: &str) -> Release {
        Release {
            release: release.into(),
            environment: env.into(),
            state: crate::releases::State::Superseded,
            share: 0.0,
            first_seen: String::new(),
            last_seen: String::new(),
            users: 1,
            all_visitors: 1,
            events: 1,
            staging_secs: None,
            staged_as: None,
            deployed_at: None,
            deploy: None,
            verdict: None,
            reasons: Vec::new(),
            finding: Some(crate::findings::tests::on_release(
                release, conclusion, None,
            )),
            runtime: None,
        }
    }

    /// #611: v1 and v2 reached live and both were found regressed; Delivery
    /// showed 0 failed of 2.
    #[test]
    fn releases_found_regressed_fail_their_changes() {
        let mut per_env = HashMap::new();
        per_env.insert(
            PRODUCTION.to_owned(),
            days(&[&[("v1", 100)], &[("v1", 1), ("v2", 99)]]),
        );
        let listed = [
            found(PRODUCTION, "v1", "regressed"),
            found(PRODUCTION, "v2", "regressed"),
            // Another environment's finding does not fail production's
            // change of the same name.
            found(STAGING, "v3", "regressed"),
            found(PRODUCTION, "v3", "healthy"),
        ];
        let known = Known {
            regressed: regressed(&listed),
            ..Known::default()
        };
        let before = assemble((&per_env, ""), &[], None, (0, 7), "UTC", &Known::default());
        let after = assemble((&per_env, ""), &[], None, (0, 7), "UTC", &known);
        let (b, a) = (&before.environments[0], &after.environments[0]);
        assert!(a.changes > 0);
        assert_eq!(a.changes, b.changes, "a finding adds no change");
        assert!(a.failures > b.failures, "regressed releases fail");
        assert_eq!(a.failures, a.changes, "every change here was regressed");
        assert!(a.change_failure_rate > b.change_failure_rate);
        assert!(
            !known
                .regressed
                .contains(&(PRODUCTION.to_owned(), "v3".to_owned()))
        );
    }

    #[test]
    fn the_hook_wins_over_traffic_and_a_traffic_rollback_fails_its_deploy() {
        let mut per_env = HashMap::new();
        per_env.insert(
            PRODUCTION.to_owned(),
            days(&[&[("v1", 100)], &[("v1", 10), ("v2", 90)], &[("v1", 99)]]),
        );
        per_env.insert(STAGING.to_owned(), days(&[&[("v2", 10)]]));
        let ds = [
            dep("v1", Status::Succeeded, 0),
            dep("v2", Status::Succeeded, 80_000),
        ];
        let d = assemble((&per_env, ""), &ds, None, (0, 7), "UTC", &Known::default());
        let envs: Vec<_> = d
            .environments
            .iter()
            .map(|m| m.environment.as_str())
            .collect();
        assert_eq!(envs, [PRODUCTION, STAGING]);
        let prod = &d.environments[0];
        assert_eq!(prod.source, Source::Deploys);
        assert_eq!((prod.deploys, prod.failures, prod.restored), (2, 1, 1));
        assert_eq!(d.environments[1].source, Source::Releases);
    }

    /// Past the engine's rows, the oldest days are left out whole and said
    /// to be missing (#1184).
    #[tokio::test]
    async fn a_cut_read_says_from_which_day_on() {
        use crate::whole::tests::{engine, event};
        let all: Vec<_> = (1..=4)
            .flat_map(|ago| {
                ["v1", "v2"].map(|r| {
                    let mut e = event("u1", &format!("{r}-{ago}"), "$pageview");
                    e.release = Some(r.into());
                    e.timestamp -= chrono::Duration::days(ago);
                    e
                })
            })
            .collect();
        let day = |ago: usize| all[ago * 2 - 1].timestamp.format("%Y-%m-%d").to_string();
        // Five rows: two whole days, and half of the third.
        for (max_rows, from) in [(100, None), (5, Some(day(2)))] {
            let (_dir, q) = engine(&all, max_rows);
            let r = crate::releases::releases(&q, "p", "UTC", None, &[], &[])
                .await
                .unwrap();
            assert_eq!(r.read_from, from);
            assert_eq!(r.releases.len(), 2);
            let d = delivery(&r, None, 90, &[], &Known::default());
            assert_eq!(d.read_from, from);
        }
    }
}
