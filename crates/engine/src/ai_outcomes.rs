//! What becomes of an AI feature's answers (#1101, D-221): how often people
//! accept them, edit them, reject them, ask again or give up, whether the
//! feature's success event follows, and the same per prompt version and
//! per model, the newest compared with the one before.
//!
//! The app says it with `$ai_outcome` events ([`openlens_event::ai`]),
//! never with the content. Numbers only (D-200): each share comes with its
//! sample and its 95 % range, each difference with its own; whether it
//! matters is the reader's call.
//!
//! One *answer* is one `$interaction` id, or one event without an id. Its
//! outcome is the last one that is not `shown`. The shares are over the
//! answers with an outcome; those only shown are counted apart, since an
//! app may not say when an answer was ignored.

use std::collections::BTreeMap;

use openlens_event::ai::{ACTED, INTERACTION, MODEL, OUTCOME, PROMPT_VERSION, SHOWN};
use openlens_event::feedback::ABOUT;
use openlens_event::names::AI_OUTCOME;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::{Filters, Result, int, lit, text};

/// Longest period read, in days.
pub const MAX_DAYS: i64 = 90;
/// The period, in days, when none is asked for.
pub const DEFAULT_DAYS: i64 = 30;
/// Features listed, the most answers first.
pub const MAX_FEATURES: usize = 50;
/// Versions listed per feature, the newest first.
pub const MAX_ARMS: usize = 10;
/// Most (feature, prompt, model, outcome) rows read, the newest first.
const MAX_ROWS: usize = 5_000;

/// A share of the answers, with its 95 % range (Wilson).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Share {
    /// Answers counted in it.
    pub count: i64,
    /// Answers it is a share of.
    pub of: i64,
    /// `count` / `of`; none without an answer.
    pub share: Option<f64>,
    /// The low end of its range.
    pub low: Option<f64>,
    /// The high end of its range.
    pub high: Option<f64>,
}

impl Share {
    fn new(count: i64, of: i64) -> Self {
        let range = crate::stats::wilson(count, of);
        Self {
            count,
            of,
            share: (of > 0).then_some(count as f64 / of as f64),
            low: range.map(|r| r.0),
            high: range.map(|r| r.1),
        }
    }
}

/// What became of a set of answers.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Rates {
    /// Answers with an outcome: what the shares are taken of.
    pub answers: i64,
    /// Answers shown, with no outcome since.
    pub only_shown: i64,
    /// Taken as they were.
    pub accepted: Share,
    /// Taken, then changed.
    pub edited: Share,
    /// Turned down.
    pub rejected: Share,
    /// Asked again.
    pub retried: Share,
    /// Left without a decision.
    pub abandoned: Share,
    /// Followed by the feature's success event in the same session: over
    /// the answers with a session. None when the map declares no success
    /// event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub success: Option<Share>,
}

impl Rates {
    /// Each share with its name, in the order they are shown.
    #[must_use]
    pub fn all(&self) -> Vec<(&'static str, &Share)> {
        let mut out = vec![
            ("accepted", &self.accepted),
            ("edited", &self.edited),
            ("rejected", &self.rejected),
            ("retried", &self.retried),
            ("abandoned", &self.abandoned),
        ];
        out.extend(self.success.as_ref().map(|s| ("success", s)));
        out
    }
}

/// The answers of one prompt version, or of one model.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Arm {
    /// Its label, as the app names it.
    pub version: String,
    /// Its first answer in the period (UTC, `YYYY-MM-DDTHH:MM:SS`).
    pub since: String,
    /// What became of its answers.
    pub rates: Rates,
}

/// How one share differs between two versions.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    /// The share: `accepted`, `edited`, `rejected`, `retried`, `abandoned`
    /// or `success`.
    pub measure: &'static str,
    /// The version before.
    pub before: Share,
    /// The newest version.
    pub now: Share,
    /// `now` − `before`; none when either has no answer.
    pub difference: Option<f64>,
    /// The low end of the difference's 95 % range.
    pub low: Option<f64>,
    /// The high end of the difference's 95 % range.
    pub high: Option<f64>,
}

/// The newest version against the one before.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparison {
    /// What differs: `prompt_version` or `model`.
    pub by: &'static str,
    /// The newest version (the last to give a first answer).
    pub version: String,
    /// The version before it.
    pub before: String,
    /// Each share, compared.
    pub changes: Vec<Change>,
}

/// One AI feature.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct AiFeature {
    /// Its current key; none: the events named no feature and came from no
    /// feature's page.
    pub feature: Option<String>,
    /// Its success event, when the map declares one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub success_event: Option<String>,
    /// What became of its answers.
    pub rates: Rates,
    /// The same per prompt version, the newest first.
    pub prompt_versions: Vec<Arm>,
    /// The same per model, the newest first.
    pub models: Vec<Arm>,
    /// The newest prompt version, and the newest model, each against the
    /// one before.
    pub comparisons: Vec<Comparison>,
}

/// The AI features over a period.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AiOutcomes {
    /// Days read.
    pub days: i64,
    /// Environment read.
    pub environment: String,
    /// The AI features, the most answers first; empty when the app sends
    /// no `$ai_outcome`.
    pub features: Vec<AiFeature>,
    /// Some rows were left out: too many versions or features.
    pub truncated: bool,
}

/// The difference between two shares, `now` − `before`, with its 95 % range:
/// Newcombe's hybrid of the two Wilson intervals, which stays honest with
/// few answers and near 0 or 1. None when a side has no answer.
#[must_use]
pub fn difference(now: (i64, i64), before: (i64, i64)) -> Option<(f64, f64, f64)> {
    let (l1, u1) = crate::stats::wilson(now.0, now.1)?;
    let (l2, u2) = crate::stats::wilson(before.0, before.1)?;
    let p1 = now.0 as f64 / now.1 as f64;
    let p2 = before.0 as f64 / before.1 as f64;
    let d = p1 - p2;
    Some((
        d,
        (d - (p1 - l1).hypot(u2 - p2)).max(-1.0),
        (d + (u1 - p1).hypot(p2 - l2)).min(1.0),
    ))
}

/// Answers of one (feature, prompt version, model, outcome).
#[derive(Debug, Clone, Default)]
struct Row {
    prompt: Option<String>,
    model: Option<String>,
    outcome: String,
    n: i64,
    /// Those with a session, for a feature with a success event.
    sessions: i64,
    /// Of `sessions`, those its success event followed.
    followed: i64,
    since: String,
}

/// Answers counted together.
#[derive(Debug, Clone, Default)]
struct Tally {
    acted: [i64; ACTED.len()],
    shown: i64,
    sessions: i64,
    followed: i64,
    since: Option<String>,
}

impl Tally {
    fn add(&mut self, r: &Row) {
        if self.since.as_ref().is_none_or(|s| r.since < *s) {
            self.since = Some(r.since.clone());
        }
        if let Some(slot) = ACTED
            .iter()
            .position(|o| *o == r.outcome)
            .and_then(|i| self.acted.get_mut(i))
        {
            *slot += r.n;
            self.sessions += r.sessions;
            self.followed += r.followed;
        } else {
            self.shown += r.n;
        }
    }

    fn rates(&self, success: bool) -> Rates {
        let answers: i64 = self.acted.iter().sum();
        let [accepted, edited, rejected, retried, abandoned] =
            self.acted.map(|n| Share::new(n, answers));
        Rates {
            answers,
            only_shown: self.shown,
            accepted,
            edited,
            rejected,
            retried,
            abandoned,
            success: success.then(|| Share::new(self.followed, self.sessions)),
        }
    }
}

/// The versions of `rows` named by `of`, the newest first: the one whose
/// first answer came last.
fn arms(rows: &[Row], success: bool, of: impl Fn(&Row) -> Option<&String>) -> Vec<Arm> {
    let mut by: BTreeMap<&String, Tally> = BTreeMap::new();
    for r in rows {
        if let Some(v) = of(r) {
            by.entry(v).or_default().add(r);
        }
    }
    let mut out: Vec<Arm> = by
        .into_iter()
        .map(|(v, t)| Arm {
            version: v.clone(),
            rates: t.rates(success),
            since: t.since.unwrap_or_default(),
        })
        .collect();
    out.sort_by(|a, b| b.since.cmp(&a.since).then(b.version.cmp(&a.version)));
    out
}

/// The newest of `arms` against the one before; none with fewer than two.
fn compare(by: &'static str, arms: &[Arm]) -> Option<Comparison> {
    let [new, old, ..] = arms else {
        return None;
    };
    let changes = new
        .rates
        .all()
        .into_iter()
        .zip(old.rates.all())
        .map(|((measure, now), (_, before))| {
            let d = difference((now.count, now.of), (before.count, before.of));
            Change {
                measure,
                before: before.clone(),
                now: now.clone(),
                difference: d.map(|d| d.0),
                low: d.map(|d| d.1),
                high: d.map(|d| d.2),
            }
        })
        .collect();
    Some(Comparison {
        by,
        version: new.version.clone(),
        before: old.version.clone(),
        changes,
    })
}

/// One feature from its rows.
fn feature(key: Option<String>, success_event: Option<String>, rows: &[Row]) -> AiFeature {
    let success = success_event.is_some();
    let mut all = Tally::default();
    for r in rows {
        all.add(r);
    }
    let mut prompt_versions = arms(rows, success, |r| r.prompt.as_ref());
    let mut models = arms(rows, success, |r| r.model.as_ref());
    let comparisons = [
        compare("prompt_version", &prompt_versions),
        compare("model", &models),
    ]
    .into_iter()
    .flatten()
    .collect();
    prompt_versions.truncate(MAX_ARMS);
    models.truncate(MAX_ARMS);
    AiFeature {
        feature: key,
        success_event,
        rates: all.rates(success),
        prompt_versions,
        models,
        comparisons,
    }
}

/// The success event of every feature of `map`, by each key it has or had,
/// as SQL: a `CASE` over `f`, and the events' list.
fn success_sql(map: Option<&FeatureMap>) -> (String, String) {
    let (mut arms, mut events) = (String::new(), Vec::new());
    for x in map.iter().flat_map(|m| &m.features) {
        let Some(Ok(event)) = x.success.as_deref().map(lit) else {
            continue;
        };
        for k in std::iter::once(&x.key).chain(&x.renamed_from) {
            if let Ok(k) = lit(k) {
                arms.push_str(&format!(" WHEN f = {k} THEN {event}"));
            }
        }
        events.push(event);
    }
    if arms.is_empty() {
        return ("CAST(NULL AS VARCHAR)".into(), "''".into());
    }
    (format!("CASE{arms} END"), events.join(", "))
}

/// The column `f` as the feature's current key: an answer shown under a
/// former key and accepted under the new one is one answer.
fn current_sql(map: Option<&FeatureMap>) -> String {
    let Some(m) = map else {
        return "f".into();
    };
    let mut arms = String::new();
    for old in m.features.iter().flat_map(|x| &x.renamed_from) {
        if let Some(now) = m.current_key(old)
            && now != old
            && let (Ok(old), Ok(now)) = (lit(old), lit(now))
        {
            arms.push_str(&format!(" WHEN f = {old} THEN {now}"));
        }
    }
    if arms.is_empty() {
        return "f".into();
    }
    format!("CASE{arms} ELSE f END")
}

/// The AI features of `f`'s environment over the last `days` (1 to
/// [`MAX_DAYS`]): one (its current key), or all.
pub(crate) async fn outcomes(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    only: Option<&str>,
    days: i64,
) -> Result<AiOutcomes> {
    let q = q.with_params(&f.params()?);
    let (src, w) = (crate::source(map), f.clause(days)?);
    let (want, events) = success_sql(map);
    // The stored values are labels without a quote ([`openlens_event::ai`]).
    let prop = |name: &str| format!("regexp_match(properties, '\"\\{name}\":\"([^\"]+)\"')[1]");
    let sql = format!(
        "WITH o AS (SELECT coalesce({about}, feature) AS f, coalesce({id}, uuid) AS k, \
                {outcome} AS outcome, {prompt} AS prompt, {model} AS model, session_id AS sid, \
                timestamp AS t FROM {src} WHERE {w} AND event = '{AI_OUTCOME}'), \
         i AS (SELECT f, k, \
                last_value(outcome ORDER BY CASE WHEN outcome = '{SHOWN}' THEN 0 ELSE 1 END, t) AS outcome, \
                max(prompt) AS prompt, max(model) AS model, max(sid) AS sid, min(t) AS began \
                FROM (SELECT {current} AS f, k, outcome, prompt, model, sid, t FROM o) AS r \
                GROUP BY f, k), \
         d AS (SELECT f, outcome, prompt, model, sid, began, {want} AS want FROM i), \
         s AS (SELECT session_id, event, max(timestamp) AS done FROM {src} \
                WHERE {w} AND session_id IS NOT NULL AND event IN ({events}) \
                GROUP BY session_id, event) \
         SELECT d.f AS f, d.prompt AS prompt, d.model AS model, d.outcome AS outcome, count(*) AS n, \
                sum(CASE WHEN d.want IS NOT NULL AND d.sid IS NOT NULL THEN 1 ELSE 0 END) AS sessions, \
                sum(CASE WHEN s.done >= d.began THEN 1 ELSE 0 END) AS followed, \
                CAST(min(d.began) AS VARCHAR) AS since \
         FROM d LEFT JOIN s ON s.session_id = d.sid AND s.event = d.want \
         GROUP BY d.f, d.prompt, d.model, d.outcome \
         ORDER BY since DESC LIMIT {limit}",
        current = current_sql(map),
        about = prop(ABOUT),
        id = prop(INTERACTION),
        outcome = prop(OUTCOME),
        prompt = prop(PROMPT_VERSION),
        model = prop(MODEL),
        limit = MAX_ROWS + 1,
    );
    let rows = q.sql(project, &sql).await?.rows;
    let mut truncated = rows.len() > MAX_ROWS;
    let mut by: BTreeMap<Option<String>, Vec<Row>> = BTreeMap::new();
    for r in rows.iter().take(MAX_ROWS) {
        // A former key counts as the feature it was renamed to.
        let key = text(r, "f").map(|k| {
            map.and_then(|m| m.current_key(&k))
                .map_or_else(|| k.clone(), str::to_owned)
        });
        if only.is_some() && key.as_deref() != only {
            continue;
        }
        by.entry(key).or_default().push(Row {
            prompt: text(r, "prompt"),
            model: text(r, "model"),
            outcome: text(r, "outcome").unwrap_or_default(),
            n: int(r, "n"),
            sessions: int(r, "sessions"),
            followed: int(r, "followed"),
            since: text(r, "since")
                .map(|t| t.chars().take(19).collect())
                .unwrap_or_default(),
        });
    }
    let mut features: Vec<AiFeature> = by
        .into_iter()
        .map(|(key, rows)| {
            let success = map
                .iter()
                .flat_map(|m| &m.features)
                .find(|x| Some(&x.key) == key.as_ref())
                .and_then(|x| x.success.clone());
            feature(key, success, &rows)
        })
        .collect();
    features.sort_by(|a, b| {
        let size = |x: &AiFeature| x.rates.answers + x.rates.only_shown;
        size(b)
            .cmp(&size(a))
            .then_with(|| a.feature.cmp(&b.feature))
    });
    truncated |= features.len() > MAX_FEATURES;
    features.truncate(MAX_FEATURES);
    Ok(AiOutcomes {
        days,
        environment: f.environment.clone(),
        features,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(prompt: &str, outcome: &str, n: i64, since: &str) -> Row {
        Row {
            prompt: Some(prompt.into()),
            outcome: outcome.into(),
            n,
            sessions: n,
            followed: n / 2,
            since: since.into(),
            ..Row::default()
        }
    }

    #[test]
    fn a_planted_drop_in_acceptance_shows_with_its_range() {
        let rows = [
            row("v1", "accepted", 80, "2026-12-01T00:00:00"),
            row("v1", "rejected", 20, "2026-12-01T00:00:00"),
            row("v2", "accepted", 40, "2026-12-10T00:00:00"),
            row("v2", "rejected", 60, "2026-12-10T00:00:00"),
            row("v2", SHOWN, 7, "2026-12-10T00:00:00"),
        ];
        let x = feature(Some("summary".into()), None, &rows);
        assert_eq!(x.rates.answers, 200, "shown alone is no outcome");
        assert_eq!(x.rates.only_shown, 7);
        assert!(x.rates.success.is_none(), "no success event declared");
        let c = &x.comparisons[0];
        assert_eq!((c.version.as_str(), c.before.as_str()), ("v2", "v1"));
        let accepted = &c.changes[0];
        assert_eq!(accepted.measure, "accepted");
        let (d, low, high) = (
            accepted.difference.unwrap(),
            accepted.low.unwrap(),
            accepted.high.unwrap(),
        );
        assert!((d + 0.4).abs() < 1e-9, "{d}");
        assert!(low < d && d < high && high < 0.0, "{low} {high}");
        assert_eq!(x.comparisons.len(), 1, "no model was named");
    }

    #[test]
    fn the_range_of_a_difference_is_newcombes() {
        // The published example of the method: 56 of 70 against 48 of 80.
        let (d, low, high) = difference((56, 70), (48, 80)).unwrap();
        assert!((d - 0.2).abs() < 1e-9, "{d}");
        assert!((low - 0.0524).abs() < 5e-4, "{low}");
        assert!((high - 0.3339).abs() < 5e-4, "{high}");
        assert_eq!(difference((0, 0), (1, 2)), None);
        // Nothing accepted on either side: a range, not a point.
        let (d, low, high) = difference((0, 5), (0, 5)).unwrap();
        assert!(d.abs() < 1e-9 && low < 0.0 && high > 0.0);
    }

    #[test]
    fn a_success_share_is_over_the_answers_with_a_session() {
        let mut r = row("v1", "accepted", 10, "2026-12-01T00:00:00");
        r.sessions = 4;
        r.followed = 3;
        let x = feature(None, Some("note_saved".into()), &[r]);
        let s = x.rates.success.unwrap();
        assert_eq!((s.count, s.of), (3, 4));
        assert_eq!(x.rates.accepted.of, 10);
    }
}
