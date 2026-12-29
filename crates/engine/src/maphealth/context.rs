//! One feature in depth (#240): its definition, health, numbers by role,
//! top pages, releases, errors, sessions and flags, for agents and the
//! feature page.

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use super::unread::take;
use super::{FeatureHealth, Finding, MapHealth, Rung, UnreadPart, measure};
use crate::errors::SERVER_ID;
use crate::inforce::{FeatureRelease, rate};
use crate::population::{all_per_day_between, per_day};
use crate::{Filters, OCCURRENCES, Result, USER, int, source, text};

/// One feature in depth (#240): its definition, health, numbers by role,
/// top pages and where it sits on the ladder. Bounded, for agents.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FeatureContext {
    /// The feature as declared.
    pub definition: Option<openlens_featuremap::Feature>,
    /// Its numbers (30 days vs the 30 before).
    pub health: Option<FeatureHealth>,
    /// Findings about it.
    pub findings: Vec<Finding>,
    /// The splits, merges and step orders to weigh that it is part of
    /// (#1149).
    pub candidates: Vec<crate::mapshape::Shape>,
    /// What was measured on part of the 30 days only, in words (#1184).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub partial: Vec<String>,
    /// What could not be read, and why: the field is empty for that reason,
    /// not because there is nothing.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<UnreadPart>,
    /// (canonical role, users, success users), last 30 days.
    pub roles: Vec<(String, i64, i64)>,
    /// (path, events), top 10, last 30 days.
    pub pages: Vec<(String, i64)>,
    /// Rungs where it is the prerequisite or the next step.
    pub ladder: Vec<Rung>,
    /// Features that require it.
    pub required_by: Vec<String>,
    /// Other features in its area.
    pub area_peers: Vec<String>,
    /// Use per release, newest first (#411), last 90 days, each counted
    /// with the map version in force (#283).
    pub releases: Vec<FeatureRelease>,
    /// The releases whose code change touched it (#576), newest first:
    /// `(release, changed files matching its code paths)`. Empty when no
    /// release was matched (no git host link, or no `paths` declared).
    pub touched_by: Vec<(String, i64)>,
    /// Inferred relations it is part of (#283).
    pub relations: Vec<crate::relations::Relation>,
    /// Errors in the sessions that used it (#411), most users first, last 30 days.
    pub errors: Vec<FeatureError>,
    /// Latest sessions that used it (#411; the page keeps those with a replay).
    pub sessions: Vec<FeatureSession>,
    /// Flags active while it was used (#411, from `$flags`), last 30 days.
    pub flags: Vec<FeatureFlag>,
    /// The app outcomes it serves (#1077, D-171), with their names.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub app_outcomes: Vec<crate::outcomes::Named>,
}

/// An error message seen in sessions that used a feature.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FeatureError {
    /// One message.
    pub message: String,
    /// Occurrences.
    pub count: i64,
    /// People hit, logged in or not, as on the Errors page: `$server` is
    /// nobody.
    pub users: i64,
    /// The session of the latest one.
    pub last_session: Option<String>,
}

/// A session that used a feature.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FeatureSession {
    /// Session id.
    pub session_id: String,
    /// Who.
    pub distinct_id: String,
    /// When it last used the feature.
    pub at: String,
    /// It reached the success event.
    pub succeeded: bool,
}

/// A flag active while a feature was used.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FeatureFlag {
    /// Flag key.
    pub flag: String,
    /// Users of the feature with it on.
    pub users: i64,
    /// Their share of the users of the feature, 0 to 1, made from the days
    /// when people are counted by the day; none without a user.
    pub share: Option<f64>,
    /// Of whom reached the success event.
    pub success_users: i64,
    /// Their share, 0 to 1, made from the days when people are counted by
    /// the day; none without a success event.
    pub success_rate: Option<f64>,
}

/// The parts of a [`FeatureContext`] that are read apart, by the names of
/// [`UnreadPart::part`]. `map` is everything that comes from the health of
/// the map. `flags` alone counts the users of the feature by itself, for the
/// share of them who had each one on: when that cannot be read, the part that
/// is missing is `users`.
pub const PARTS: [&str; 7] = [
    "map", "roles", "pages", "releases", "errors", "sessions", "flags",
];

/// The whole [`FeatureContext`] of `key`: [`feature_context_of`] with every
/// part.
pub async fn feature_context(
    q: &QueryEngine,
    project: &str,
    m: &FeatureMap,
    history: &crate::inforce::History,
    f: &Filters,
    key: &str,
) -> Result<Option<FeatureContext>> {
    feature_context_of(q, project, m, history, f, key, &PARTS).await
}

/// The rows of `sql`; none, and nothing read, when they are not `asked`.
async fn rows(
    q: &QueryEngine,
    project: &str,
    sql: &str,
    asked: bool,
) -> Result<Vec<Map<String, Value>>> {
    if asked {
        Ok(q.sql(project, sql).await?.rows)
    } else {
        Ok(Vec::new())
    }
}

/// [`FeatureContext`] for `key` (its current key or a former one), with
/// these `parts` of [`PARTS`] only: the others are not read and stay empty,
/// so who asks must not show them.
/// `history` holds the stored map versions and the recorded releases, for
/// the releases (#283, D-070); record what they derived with
/// [`crate::inforce::record`]. A part that cannot be read leaves the
/// others: [`FeatureContext::unread`] names it.
pub async fn feature_context_of(
    q: &QueryEngine,
    project: &str,
    m: &FeatureMap,
    history: &crate::inforce::History,
    f: &Filters,
    key: &str,
    parts: &[&str],
) -> Result<Option<FeatureContext>> {
    let q = &q.with_params(&f.params()?);
    let Some(key) = m.current_key(key).map(str::to_owned) else {
        return Ok(None);
    };
    let def = m.features.iter().find(|x| x.key == key).cloned();
    // The map's stored version, when `m` is one: its rolled-up days are
    // read from the rollups (#483, D-054).
    let version = history
        .versions
        .iter()
        .filter(|h| h.map == *m)
        .map(|h| h.version)
        .max();
    let days = crate::mapdays::MapDays::load(q, project, version).await?;
    let mut unread = Vec::new();
    let asked = |part: &str| parts.contains(&part);
    let mut health = if asked("map") {
        take(&mut unread, "map", measure(q, project, m, &days, f).await)?
    } else {
        MapHealth::default()
    };
    unread.append(&mut health.unread);
    let src = source(Some(m));
    let w30 = f.clause(30)?;
    let k = crate::lit(&key)?;
    let succ = def
        .as_ref()
        .and_then(|d| d.success.as_deref())
        .and_then(|s| crate::lit(s).ok());
    let roles = days.roles_sql(m, f, &key, succ.is_some())?;
    let pages = format!(
        "SELECT path, count(*) AS n FROM {src} WHERE {w30} AND feature = {k} AND path IS NOT NULL \
         GROUP BY path ORDER BY n DESC LIMIT 10"
    );
    let ok = succ.as_deref().unwrap_or("NULL");
    let errors = format!(
        "SELECT coalesce(error_message, '(no message)') AS msg, \
         sum({OCCURRENCES}) AS n, {people} AS u, last_value(session_id ORDER BY timestamp) AS last_session \
         FROM {src} WHERE {w30} AND event = '$error' AND session_id IN \
         (SELECT DISTINCT session_id FROM {src} WHERE {w30} AND feature = {k}) \
         GROUP BY 1 ORDER BY u DESC, n DESC LIMIT 10",
        people = all_per_day_between(
            &format!("count(DISTINCT on_day(nullif(distinct_id, '{SERVER_ID}'), timestamp))"),
            "min(timestamp)",
            "max(timestamp)"
        ),
    );
    let sessions = format!(
        "SELECT session_id, coalesce(min(nullif(distinct_id, '{SERVER_ID}')), min(distinct_id)) AS who, CAST(max(timestamp) AS VARCHAR) AS at, \
         max(CASE WHEN event = {ok} THEN 1 ELSE 0 END) AS ok \
         FROM {src} WHERE {w30} AND feature = {k} AND session_id IS NOT NULL \
         GROUP BY session_id ORDER BY at DESC LIMIT 50"
    );
    let who_succeeded = format!("count(DISTINCT CASE WHEN event = {ok} THEN who END)");
    let flags = format!(
        "WITH y AS (SELECT on_day(distinct_id, timestamp) AS who, event, \
           unnest(string_to_array(flags, ',')) AS flag \
           FROM {src} WHERE {w30} AND {USER} AND feature = {k} AND flags IS NOT NULL) \
         SELECT flag, {u} AS u, {s} AS s, count(DISTINCT who) AS used, {who_succeeded} AS ok \
         FROM y WHERE flag <> '' GROUP BY flag ORDER BY u DESC LIMIT 10",
        u = per_day("count(DISTINCT who)", crate::Span::days(30)),
        s = per_day(&who_succeeded, crate::Span::days(30)),
    );
    let releases = async {
        if asked("releases") {
            crate::inforce::releases(q, project, m, history, f, &key).await
        } else {
            Ok(Vec::new())
        }
    };
    // The health of the map has them too, among much more.
    let users = async {
        if asked("flags") && !asked("map") {
            days.users_of(q, project, m, f, &key).await.map(Some)
        } else {
            Ok(None)
        }
    };
    let (r, p, rel, err, ses, fl, users) = futures::join!(
        rows(q, project, &roles, asked("roles")),
        rows(q, project, &pages, asked("pages")),
        releases,
        rows(q, project, &errors, asked("errors")),
        rows(q, project, &sessions, asked("sessions")),
        rows(q, project, &flags, asked("flags")),
        users
    );
    let releases = take(&mut unread, "releases", rel)?;
    let (r, p) = (
        take(&mut unread, "roles", r)?,
        take(&mut unread, "pages", p)?,
    );
    let (err, ses, fl) = (
        take(&mut unread, "errors", err)?,
        take(&mut unread, "sessions", ses)?,
        take(&mut unread, "flags", fl)?,
    );
    let users = take(&mut unread, "users", users)?;
    let area = def.as_ref().and_then(|d| d.area.clone());
    let own = health.features.iter().find(|x| x.key == key).cloned();
    let user_days = users.or(own.as_ref().map(|h| h.user_days)).unwrap_or(0);
    Ok(Some(FeatureContext {
        app_outcomes: crate::outcomes::of_feature(m, &key),
        health: own,
        findings: health
            .findings
            .iter()
            .filter(|x| x.feature.as_deref() == Some(key.as_str()))
            .cloned()
            .collect(),
        candidates: health
            .candidates
            .iter()
            .filter(|x| x.feature == key || x.with.as_deref() == Some(key.as_str()))
            .cloned()
            .collect(),
        partial: health.partial.clone(),
        unread,
        roles: r
            .iter()
            .filter_map(|x| Some((text(x, "role")?, int(x, "u"), int(x, "s"))))
            .collect(),
        pages: p
            .iter()
            .filter_map(|x| Some((text(x, "path")?, int(x, "n"))))
            .collect(),
        ladder: health
            .ladder
            .iter()
            .filter(|x| x.from == key || x.to == key)
            .cloned()
            .collect(),
        required_by: m
            .features
            .iter()
            .filter(|x| x.requires.contains(&key))
            .map(|x| x.key.clone())
            .collect(),
        area_peers: m
            .features
            .iter()
            .filter(|x| area.is_some() && x.area == area && x.key != key)
            .map(|x| x.key.clone())
            .collect(),
        releases,
        touched_by: crate::release_features::touched_by(history, &key, def.as_ref()),
        relations: health
            .relations
            .iter()
            .filter(|x| x.first == key || x.then == key)
            .cloned()
            .collect(),
        errors: err
            .iter()
            .map(|x| FeatureError {
                message: text(x, "msg").map(crate::unescaped).unwrap_or_default(),
                count: int(x, "n"),
                users: int(x, "u"),
                last_session: text(x, "last_session"),
            })
            .collect(),
        sessions: ses
            .iter()
            .filter_map(|x| {
                Some(FeatureSession {
                    session_id: text(x, "session_id")?,
                    distinct_id: text(x, "who").unwrap_or_default(),
                    at: text(x, "at").unwrap_or_default(),
                    succeeded: int(x, "ok") > 0,
                })
            })
            .collect(),
        flags: fl
            .iter()
            .filter_map(|x| {
                Some(FeatureFlag {
                    flag: text(x, "flag")?,
                    users: int(x, "u"),
                    share: (user_days > 0)
                        .then(|| (int(x, "used") as f64 / user_days as f64).min(1.0)),
                    success_users: int(x, "s"),
                    success_rate: succ.as_ref().and_then(|_| rate(x)),
                })
            })
            .collect(),
        definition: def,
    }))
}
