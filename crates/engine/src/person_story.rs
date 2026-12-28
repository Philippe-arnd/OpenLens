//! A person's story (#1063, UI v3 D5): whether they are at risk of
//! leaving and why, their lifecycle stage, where they first came from,
//! their account's health, their latest recorded session with its
//! frictions, and the features they use. `explore.person` returns it, so
//! the person page, the REST timeline and the MCP `user_timeline` read the
//! same words.
//!
//! Nothing here is a new rule: at risk and churned are the churn
//! section's ([`crate::churn::is_at_risk`], `churn_after_days`, the map's
//! `churn_event`), the stage is the lifecycle's (D-111, #714), the account
//! state is account health's (D-117, accounts under 3 users never named),
//! and the frictions are the session digest's, from the cache the
//! frictions report keeps next to each recording (D-155). Frictions come
//! from recordings, so only a session of the last
//! [`crate::frictions::MAX_DAYS`] days is read (docs/privacy.md).

use std::collections::{BTreeMap, HashSet};

use chrono::{Duration, Utc};
use openlens_featuremap::FeatureMap;
use openlens_meta::Person;
use openlens_replay::Summary;
use serde::Serialize;

use crate::accounts::{self, AccountState};
use crate::commands::Host;
use crate::frictions::{self, Spot, derive};
use crate::session_digest::{self, Kind};
use crate::{ERROR_COUNT, EngineError, Filters, INTERACTION, Result, int, lit, source, text};

/// The most features listed, most used first.
pub const FEATURES: usize = 8;
/// The most frictions of the latest session returned.
pub const MAX_FRICTIONS: usize = 50;

/// Whether a person is leaving, by the churn section's rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// Neither at risk nor churned.
    Steady,
    /// Quiet for over half the churn window and less active than in the
    /// window before ([`crate::churn::is_at_risk`]).
    AtRisk,
    /// No interaction for longer than the churn window, or sent the map's
    /// `churn_event`.
    Churned,
}

/// Where a person is in the lifecycle (D-111).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Never identified.
    Visitor,
    /// Identified, no success event (or none declared).
    SignedUp,
    /// Reached a success event of the map.
    Activated,
    /// Their plan resolves to a paid plan of the map's `plans:`.
    Paying,
    /// Churned.
    Churned,
}

/// Where they first came from: their first landing with a channel in the
/// last 90 days.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FirstTouch {
    /// `search`, `social`, `referral`, `email`, `paid`, `ai`, `internal`
    /// or `direct`.
    pub channel: String,
    /// The referrer's host, when there was one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// `utm_source`, when there was one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Their account's health, when it is listed (3 known users or more).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AccountNote {
    /// The account as the app sends it.
    pub account: String,
    /// Its state.
    pub state: AccountState,
    /// Its known users.
    pub users: i64,
    /// Of them, active in the last 30 days.
    pub active: i64,
}

/// One friction of the latest session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Friction {
    /// What happened.
    pub kind: Kind,
    /// When (UTC, `YYYY-MM-DD HH:MM:SS`).
    pub at: String,
    /// Position in the recording, in ms (the player's position).
    pub ms: i64,
    /// The page it happened on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// A click's label, a field's name, an error's message, a failed
    /// request's method, path and status. Data from the app's pages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub element: Option<String>,
    /// The feature's display name, when the moment has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
}

/// Their latest recorded session of the last 14 days.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LatestSession {
    /// The session id.
    pub session: String,
    /// When its recording started (UTC).
    pub started: String,
    /// When its last chunk arrived (UTC).
    pub ended: String,
    /// Its length in seconds.
    pub secs: i64,
    /// The first page it saw.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_page: Option<String>,
    /// Its frictions, in time order (at most [`MAX_FRICTIONS`]); none
    /// when the recording could not be read.
    pub frictions: Option<Vec<Friction>>,
    /// How many frictions it had.
    pub friction_count: usize,
}

/// A feature they use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeatureUse {
    /// Its key.
    pub key: String,
    /// Its display name.
    pub name: String,
    /// Their interactions with it in the last 90 days.
    pub uses: i64,
}

/// A person's story.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Story {
    /// At risk, churned or steady; none for an anonymous visitor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risk: Option<Risk>,
    /// Why, in a few sentences, when at risk or churned.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub why: Vec<String>,
    /// Days since their last active day; none without an interaction in
    /// the last 90 days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle_days: Option<i64>,
    /// The churn window (`churn_after_days`).
    pub churn_days: i64,
    /// Their lifecycle stage.
    pub stage: Stage,
    /// The stage in words.
    pub stage_label: String,
    /// Where they first came from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_touch: Option<FirstTouch>,
    /// Their account's health, when listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountNote>,
    /// Their sessions in the last 90 days (production).
    pub sessions: i64,
    /// Errors they met in the last 90 days.
    pub errors: i64,
    /// Their last event (UTC).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<String>,
    /// Their latest recorded session of the last 14 days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest: Option<LatestSession>,
    /// The features they use, most used first (at most [`FEATURES`]).
    pub features: Vec<FeatureUse>,
}

/// What the events say of one person over the last 90 days.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    /// Days since their last active day (none: no interaction).
    pub idle: Option<i64>,
    /// Active days in the last churn window.
    pub recent: i64,
    /// Active days in the window before.
    pub before: i64,
    /// Churned by the churn rules.
    pub gone: bool,
    /// Sent the map's `churn_event`.
    pub cancelled: bool,
    /// Reached a success event.
    pub activated: bool,
    /// Sessions.
    pub sessions: i64,
    /// Errors.
    pub errors: i64,
    /// Last event (UTC).
    pub last_seen: Option<String>,
}

/// The display name of feature `key`.
fn feature_name(map: Option<&FeatureMap>, key: &str) -> String {
    map.and_then(|m| m.features.iter().find(|f| f.key == key))
        .map_or_else(|| key.to_owned(), |f| f.name.clone())
}

/// The facts, first touch and features of `who` in production.
pub async fn read(
    q: &openlens_query::QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    who: &str,
) -> Result<(Facts, Option<FirstTouch>, Vec<FeatureUse>)> {
    // The team's own people too: this is one person's page, not a count.
    let f = Filters {
        internal: true,
        ..Filters::default()
    };
    let mut params = f.params()?;
    let who_p = params
        .set("who", who)
        .map_err(|_| EngineError::InvalidFilter("person"))?;
    let q = &q.with_params(&params);
    let src = source(map);
    let w = format!("{} AND distinct_id = {who_p}", f.clause(90)?);
    let c = map.map_or(14, |m| i64::from(m.churn_days()));
    let successes: Vec<String> = map
        .map(|m| {
            m.features
                .iter()
                .filter_map(|x| x.success.as_deref())
                .map(lit)
                .collect::<Result<Vec<_>>>()
        })
        .transpose()?
        .unwrap_or_default();
    let ok = if successes.is_empty() {
        "false".to_owned()
    } else {
        format!("event IN ({})", successes.join(", "))
    };
    let cancel = match map.and_then(|m| m.churn_event.as_deref()) {
        Some(ev) => format!("event = {}", lit(ev)?),
        None => "false".to_owned(),
    };
    // The churn section's own row for one user.
    let life_sql = crate::churn::users_sql(&src, &w, "true", c);
    let facts_sql = format!(
        "SELECT count(DISTINCT session_id) AS sessions, sum({ERROR_COUNT}) AS errors, \
         CAST(max(timestamp) AS VARCHAR) AS last_seen, \
         max(CASE WHEN {ok} THEN 1 ELSE 0 END) AS ok, max(CASE WHEN {cancel} THEN 1 ELSE 0 END) AS cancel \
         FROM {src} WHERE {w}"
    );
    let touch_sql = format!(
        "SELECT first_value(acq_channel ORDER BY timestamp) AS ch, \
         first_value(acq_ref_host ORDER BY timestamp) AS host, \
         first_value(acq_utm_source ORDER BY timestamp) AS utm \
         FROM {src} WHERE {w} AND event = '$pageview' AND acq_channel IS NOT NULL"
    );
    let features_sql = format!(
        "SELECT feature, count(*) AS n FROM {src} WHERE {w} AND feature IS NOT NULL AND {INTERACTION} \
         GROUP BY feature ORDER BY n DESC, feature LIMIT {FEATURES}"
    );
    let (life, facts, touch, feats) = futures::join!(
        q.sql(project, &life_sql),
        q.sql(project, &facts_sql),
        q.sql(project, &touch_sql),
        q.sql(project, &features_sql),
    );
    let facts = facts?;
    let row = facts.rows.first();
    let cancelled = row.is_some_and(|r| int(r, "cancel") > 0);
    let mut out = Facts {
        cancelled,
        activated: row.is_some_and(|r| int(r, "ok") > 0),
        sessions: row.map_or(0, |r| int(r, "sessions")),
        errors: row.map_or(0, |r| int(r, "errors")),
        last_seen: row.and_then(|r| text(r, "last_seen")),
        ..Facts::default()
    };
    let gone_ids: HashSet<String> = if cancelled {
        HashSet::from([who.to_owned()])
    } else {
        HashSet::new()
    };
    let today = Utc::now().date_naive();
    let life = life?;
    if let Some(r) = life.rows.first()
        && let Some(l) = crate::churn::life(r, today, c, &gone_ids)
    {
        out.idle = Some(l.idle);
        out.gone = l.gone;
        out.recent = int(r, "recent");
        out.before = int(r, "before");
    }
    let touch = touch?.rows.first().and_then(|r| {
        Some(FirstTouch {
            channel: text(r, "ch")?,
            host: text(r, "host").filter(|h| !h.is_empty()),
            source: text(r, "utm").filter(|s| !s.is_empty()),
        })
    });
    let features = feats?
        .rows
        .iter()
        .filter_map(|r| {
            let key = text(r, "feature")?;
            Some(FeatureUse {
                name: feature_name(map, &key),
                key,
                uses: int(r, "n"),
            })
        })
        .collect();
    Ok((out, touch, features))
}

/// At risk, churned or steady, by the churn section's rules. Without an
/// interaction in production over 90 days, they are judged only when
/// nothing at all was seen of them (`seen`: an event of any kind, in any
/// environment, in that time): an `$identify` or an error alone, or
/// events outside production, are no reason to call them gone, so they
/// get no judgement.
#[must_use]
pub fn risk(f: &Facts, c: i64, seen: bool) -> Option<Risk> {
    match f.idle {
        _ if f.cancelled => Some(Risk::Churned),
        Some(_) if f.gone => Some(Risk::Churned),
        Some(idle) if crate::churn::is_at_risk(idle, c, f.recent, f.before) => Some(Risk::AtRisk),
        Some(_) => Some(Risk::Steady),
        None if seen => None,
        None => Some(Risk::Churned),
    }
}

/// Their stage and its words: churned, else paying (their plan resolves
/// to a paid plan of the map), else activated (a success event), else
/// signed up.
#[must_use]
pub fn stage(
    map: Option<&FeatureMap>,
    identified: bool,
    risk: Option<Risk>,
    activated: bool,
    plan: Option<&str>,
) -> (Stage, String) {
    let sells = map.is_some_and(|m| m.plans.iter().any(|p| p.paid));
    let declares_success = map.is_some_and(|m| m.features.iter().any(|f| f.success.is_some()));
    let paying = plan
        .and_then(|p| map.and_then(|m| m.resolve_plan(p)))
        .is_some_and(|(_, p)| p.paid);
    let (s, words) = if !identified {
        (Stage::Visitor, "visitor, never logged in")
    } else if risk == Some(Risk::Churned) {
        (Stage::Churned, "churned")
    } else if paying {
        (Stage::Paying, "paying")
    } else if activated && sells {
        (Stage::Activated, "active, not yet paying")
    } else if activated {
        (Stage::Activated, "activated")
    } else if declares_success {
        (Stage::SignedUp, "signed up, not activated yet")
    } else {
        (Stage::SignedUp, "signed up")
    };
    (s, words.to_owned())
}

/// `n` days, in words.
fn days(n: i64) -> String {
    if n == 1 {
        "1 day".to_owned()
    } else {
        format!("{n} days")
    }
}

/// A friction kind as the object of "Hit …".
fn hit(kind: Kind) -> &'static str {
    match kind {
        Kind::DeadClick => "a dead click",
        Kind::Rage => "rage clicks",
        Kind::UTurn => "a U-turn",
        Kind::Correction => "a corrected field",
        Kind::Error => "an error",
        Kind::FailedRequest => "a failed request",
        Kind::SearchNoResult => "a search with no result",
        Kind::Help => "a need for help",
        _ => "a friction",
    }
}

/// The friction they met most in their latest session, idle left out (a
/// pause is as often reading as struggling, #1009): "Hit a dead click on
/// Checkout twice in their latest session."
fn worst(frictions: &[Friction]) -> Option<String> {
    let mut groups: BTreeMap<(Kind, String), (usize, i64)> = BTreeMap::new();
    for f in frictions.iter().filter(|f| f.kind != Kind::Idle) {
        let Some(place) = f.feature.clone().or_else(|| f.page.clone()) else {
            continue;
        };
        let e = groups.entry((f.kind, place)).or_insert((0, f.ms));
        e.0 += 1;
    }
    let ((kind, place), (n, _)) = groups
        .into_iter()
        .max_by(|a, b| a.1.0.cmp(&b.1.0).then(b.1.1.cmp(&a.1.1)))?;
    let times = match n {
        1 => String::new(),
        2 => " twice".to_owned(),
        n => format!(" {n} times"),
    };
    Some(format!(
        "Hit {} on {place}{times} in their latest session.",
        hit(kind)
    ))
}

/// Why they are at risk or churned, in a few sentences: their activity
/// against the window before, the friction they met most in their latest
/// session, and their account when it is at risk or inactive too.
#[must_use]
pub fn why(
    risk: Risk,
    f: &Facts,
    c: i64,
    churn_event: Option<&str>,
    latest: Option<&LatestSession>,
    account: Option<&AccountNote>,
) -> Vec<String> {
    let mut out = Vec::new();
    match (risk, f.idle) {
        (Risk::Steady, _) => return out,
        (Risk::Churned, _) if f.cancelled => out.push(format!(
            "Sent {}, which counts as leaving.",
            churn_event.unwrap_or("the cancel event")
        )),
        (Risk::Churned, Some(idle)) => out.push(format!(
            "Nothing for {}, past the {}-day churn window.",
            days(idle),
            c
        )),
        (Risk::Churned, None) => out.push("No activity in the last 90 days.".to_owned()),
        (Risk::AtRisk, idle) => out.push(format!(
            "Active on {} of the {c} days before, {} in the last {c}; nothing for {}.",
            f.before,
            f.recent,
            days(idle.unwrap_or(0))
        )),
    }
    if let Some(s) = latest.and_then(|l| l.frictions.as_deref()).and_then(worst) {
        out.push(s);
    }
    match account.map(|a| (a.state, a.account.as_str())) {
        Some((AccountState::AtRisk, a)) => out.push(format!("{a} is at risk too.")),
        Some((AccountState::Inactive, a)) => out.push(format!(
            "{a} has had no active user for {} days.",
            accounts::INACTIVE_DAYS
        )),
        _ => {}
    }
    out
}

/// The latest session's frictions, from its cache or derived again from
/// its recording, as the frictions report does. None when the recording
/// cannot be read.
async fn latest_frictions<H: Host>(
    host: &H,
    project: &str,
    map: Option<&(FeatureMap, i64)>,
    s: &Summary,
) -> Option<(Vec<Spot>, Option<String>)> {
    let version = map.map_or(0, |(_, v)| *v);
    let (root, pid, list) = (
        host.data_dir().to_path_buf(),
        project.to_owned(),
        vec![s.clone()],
    );
    let (found, missing) =
        tokio::task::spawn_blocking(move || derive::cached(&root, &pid, list, version))
            .await
            .ok()?;
    let session = match found.into_iter().next() {
        Some(x) => x,
        None => {
            let src = source(map.map(|(m, _)| m));
            let help = crate::searches::help_sql(map.map(|(m, _)| m));
            let events = session_digest::tracked(
                host.query(),
                project,
                &src,
                &s.session_id,
                s.started,
                &help,
            )
            .await
            .ok()?;
            let by_id = BTreeMap::from([(s.session_id.clone(), events)]);
            let (root, pid, now) = (
                host.data_dir().to_path_buf(),
                project.to_owned(),
                Utc::now(),
            );
            let (got, _) = tokio::task::spawn_blocking(move || {
                derive::derive_all(&root, &pid, &missing, &by_id, version, now)
            })
            .await
            .ok()?;
            got.into_iter().next()?
        }
    };
    let first = session.derived.pages.first().cloned();
    Some((session.derived.spots, first))
}

/// What `explore.person` already read of one person.
pub(crate) struct Known<'a> {
    /// Their id.
    pub who: &'a str,
    /// Their profile, none for an anonymous visitor.
    pub person: Option<&'a Person>,
    /// Their plans over time, oldest first.
    pub plans: &'a [(String, String)],
    /// Their recordings.
    pub replays: &'a [Summary],
    /// An event of theirs in the last 90 days, in any environment.
    pub seen: bool,
}

/// [`Story`] of a person, given what `explore.person` already read.
pub(crate) async fn build<H: Host>(
    host: &H,
    project: &str,
    map: Option<&(FeatureMap, i64)>,
    known: Known<'_>,
) -> Result<Story> {
    let Known {
        who,
        person,
        plans,
        replays,
        seen,
    } = known;
    let m = map.map(|(m, _)| m);
    let c = m.map_or(14, |m| i64::from(m.churn_days()));
    let (facts, first_touch, features) = read(host.query(), project, m, who).await?;
    let seen = seen || facts.last_seen.is_some();
    let risk = person.and_then(|_| risk(&facts, c, seen));
    let plan = plans
        .last()
        .map(|(p, _)| p.as_str())
        .or_else(|| person.and_then(|p| p.plan.as_deref()));
    let (stage, stage_label) = stage(m, person.is_some(), risk, facts.activated, plan);

    // Their account, named only when it is listed (3 known users or more).
    let mut account = None;
    if let Some(a) = person
        .and_then(|p| p.account.as_deref())
        .filter(|a| !a.is_empty())
    {
        let known: Vec<_> = host
            .meta()
            .account_plans(project)
            .unwrap_or_default()
            .into_iter()
            .filter(|(x, _, _)| x == a)
            .collect();
        let f = Filters::default();
        if let Ok((activity, _)) =
            accounts::activity(host.query(), project, &f, Utc::now(), Some(a)).await
        {
            account = accounts::assemble(&known, &activity)
                .0
                .into_iter()
                .next()
                .map(|h| AccountNote {
                    account: h.account,
                    state: h.state,
                    users: h.users,
                    active: h.active,
                });
        }
    }

    // Their latest recording of the frictions window.
    let since = Utc::now() - Duration::days(frictions::MAX_DAYS);
    let mut latest = None;
    if let Some(s) = replays
        .iter()
        .filter(|s| s.started >= since)
        .max_by_key(|s| s.started)
    {
        let read = latest_frictions(host, project, map, s).await;
        let fmt = |t: chrono::DateTime<Utc>| t.format("%Y-%m-%d %H:%M:%S").to_string();
        let (spots, first_page) = match read {
            Some((spots, first)) => (Some(spots), first),
            None => (None, None),
        };
        let friction_count = spots.as_ref().map_or(0, Vec::len);
        latest = Some(LatestSession {
            session: s.session_id.clone(),
            started: fmt(s.started),
            ended: fmt(s.updated),
            secs: (s.updated - s.started).num_seconds().max(0),
            first_page,
            frictions: spots.map(|v| {
                v.into_iter()
                    .take(MAX_FRICTIONS)
                    .map(|x| Friction {
                        kind: x.kind,
                        at: fmt(s.started + Duration::milliseconds(x.ms)),
                        ms: x.ms,
                        page: x.page,
                        element: x.element,
                        feature: x.feature.map(|k| feature_name(m, &k)),
                    })
                    .collect()
            }),
            friction_count,
        });
    }
    let why = risk.map_or_else(Vec::new, |r| {
        why(
            r,
            &facts,
            c,
            m.and_then(|m| m.churn_event.as_deref()),
            latest.as_ref(),
            account.as_ref(),
        )
    });
    Ok(Story {
        risk,
        why,
        idle_days: facts.idle,
        churn_days: c,
        stage,
        stage_label,
        first_touch,
        account,
        sessions: facts.sessions,
        errors: facts.errors,
        last_seen: facts.last_seen,
        latest,
        features,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn quiet(recent: i64, before: i64, idle: i64) -> Facts {
        Facts {
            idle: Some(idle),
            recent,
            before,
            gone: idle > 14,
            ..Facts::default()
        }
    }

    fn friction(kind: Kind, page: &str, ms: i64) -> Friction {
        Friction {
            kind,
            at: String::new(),
            ms,
            page: Some(page.to_owned()),
            element: None,
            feature: None,
        }
    }

    /// The churn section's rule decides: quieter than before and idle for
    /// over half the window is at risk; as active as before is steady;
    /// past the window is churned.
    #[test]
    fn the_person_is_judged_by_the_churn_rule() {
        assert_eq!(risk(&quiet(2, 10, 9), 14, true), Some(Risk::AtRisk));
        assert_eq!(risk(&quiet(10, 10, 9), 14, true), Some(Risk::Steady));
        assert_eq!(risk(&quiet(2, 10, 3), 14, true), Some(Risk::Steady));
        assert_eq!(risk(&quiet(0, 10, 20), 14, true), Some(Risk::Churned));
        let cancelled = Facts {
            cancelled: true,
            ..quiet(10, 10, 1)
        };
        assert_eq!(risk(&cancelled, 14, true), Some(Risk::Churned));
    }

    /// No interaction in production (just identified, only errors, or
    /// only other environments) is not leaving while something of them
    /// was seen; nothing at all in 90 days is.
    #[test]
    fn no_interaction_is_not_leaving_while_they_were_seen() {
        let none = Facts {
            errors: 1,
            last_seen: Some("2026-12-22T10:00:00+00:00".into()),
            ..Facts::default()
        };
        assert_eq!(risk(&none, 14, true), None);
        assert_eq!(risk(&Facts::default(), 14, false), Some(Risk::Churned));
    }

    /// The headline says why: the drop in activity, the friction met most
    /// (idle left out) and the account when it is at risk too.
    #[test]
    fn why_names_the_drop_the_worst_friction_and_the_account() {
        let latest = LatestSession {
            session: "s1".into(),
            started: String::new(),
            ended: String::new(),
            secs: 0,
            first_page: None,
            frictions: Some(vec![
                friction(Kind::Idle, "/a", 1),
                friction(Kind::Idle, "/a", 2),
                friction(Kind::Idle, "/a", 3),
                friction(Kind::DeadClick, "/checkout", 4),
                friction(Kind::DeadClick, "/checkout", 5),
                friction(Kind::Error, "/pay", 6),
            ]),
            friction_count: 6,
        };
        let acct = AccountNote {
            account: "Acme".into(),
            state: AccountState::AtRisk,
            users: 5,
            active: 2,
        };
        let w = why(
            Risk::AtRisk,
            &quiet(2, 10, 9),
            14,
            None,
            Some(&latest),
            Some(&acct),
        );
        assert_eq!(w.len(), 3);
        assert!(w[0].contains("nothing for 9 days"));
        assert!(w[1].contains("dead click on /checkout twice"));
        assert!(w[2].contains("Acme"));
        let healthy = AccountNote {
            state: AccountState::Healthy,
            ..acct
        };
        assert!(
            why(
                Risk::Steady,
                &quiet(10, 10, 1),
                14,
                None,
                Some(&latest),
                Some(&healthy)
            )
            .is_empty()
        );
        assert_eq!(
            why(
                Risk::AtRisk,
                &quiet(2, 10, 9),
                14,
                None,
                None,
                Some(&healthy)
            )
            .len(),
            1
        );
    }
}
