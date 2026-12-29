//! How each feedback theme's people behave against the feature's other
//! users (#1128, D-185).
//!
//! A theme's people are those who wrote its texts over the period, when
//! their id is known (a recorded text without one counts no one). They are
//! compared with the feature's other users of the period on what each
//! person did at least once: completed the feature's success event (when
//! the map declares one), met an error on it, rage-clicked on it. They are
//! also compared on whether they have been quiet across the app for the
//! churn window since (`churn_after_days`), measured only when the period
//! is longer than that window.
//!
//! Each measure gives both counts, the difference of the two shares, its
//! 95% interval and its p-value. Nothing says that a gap matters: the
//! reader decides (D-200, D-253). [`Family`] counts the comparisons of the
//! report, with the false discovery cutoff (D-109), as information.
//!
//! The one floor protects people: under [`MIN_PEOPLE`] people on a side,
//! a share would tell what a person did, so there is no comparison and
//! `why` says so.
//!
//! Only the callers who read the themes get it (D-184). Nothing is stored.

use std::collections::{BTreeMap, BTreeSet};

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::candidates::Family;
use crate::feedback::{FeedbackGroup, FeedbackItem};
use crate::feedback_themes::Store;
use crate::stats::{self, FDR};
use crate::{Filters, Result, USER, int, text};

/// The fewest people on a side for a comparison: what fewer did is not
/// told (D-178, D-253).
pub const MIN_PEOPLE: i64 = crate::accounts::MIN_USERS;
/// Most users of a feature read, the rows the query engine returns: a
/// feature with more is not compared, never read in part.
pub const MAX_USERS: usize = 10_000;

/// What is compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    /// Completed the feature's success event at least once.
    Succeeded,
    /// Met an error on the feature.
    Errors,
    /// Rage-clicked on the feature.
    RageClicks,
    /// Quiet across the app for the churn window since their last event.
    Left,
}

/// One measure: the theme's people against the feature's other users.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Compared {
    /// What is measured.
    pub measure: Measure,
    /// The theme's people it happened to, and those compared.
    pub theme: (i64, i64),
    /// The other users it happened to, and those compared.
    pub others: (i64, i64),
    /// The theme's share less the others', from -1 to 1.
    pub difference: f64,
    /// The 95% interval of the difference.
    pub interval: Option<(f64, f64)>,
    /// How likely a difference this large is by chance alone (two-sided);
    /// none when it happened to everyone, or to no one.
    pub p: Option<f64>,
}

impl Compared {
    /// `theme` against `others`, each the people it happened to and those
    /// compared.
    #[must_use]
    pub fn of(measure: Measure, theme: (i64, i64), others: (i64, i64)) -> Self {
        let (a, b) = (share(theme), share(others));
        Self {
            measure,
            theme,
            others,
            difference: a - b,
            interval: stats::difference(theme.0, theme.1, others.0, others.1),
            p: stats::two_proportions(a, theme.1, b, others.1),
        }
    }
}

/// How a theme's people behaved (#1128).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Behaviour {
    /// The theme's people over the period (those with a known id).
    pub people: i64,
    /// Of them, the users of the feature (D-191: a visitor is none once the
    /// app says who its people are): those compared.
    pub users: i64,
    /// The feature's other users over the period.
    pub others: i64,
    /// The churn window `left` is measured over, in days, when it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_after_days: Option<i64>,
    /// Each measure; none under [`MIN_PEOPLE`] people on a side.
    pub measures: Vec<Compared>,
    /// Why there is no comparison.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// What one user did over the period.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Did {
    pub succeeded: bool,
    pub errors: bool,
    pub rage: bool,
    pub left: bool,
}

impl Did {
    fn has(self, m: Measure) -> bool {
        match m {
            Measure::Succeeded => self.succeeded,
            Measure::Errors => self.errors,
            Measure::RageClicks => self.rage,
            Measure::Left => self.left,
        }
    }
}

/// `hit` of `n`, as a share; 0 for none.
fn share((hit, n): (i64, i64)) -> f64 {
    hit as f64 / n.max(1) as f64
}

/// Each user of `key` over `days` in `f`'s environment and what they did;
/// none when the feature has more than [`MAX_USERS`]. `left_before` (an
/// instant): a user whose last event in the app came before it has left.
#[allow(clippy::too_many_arguments)]
async fn did(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    key: &str,
    success: Option<&str>,
    days: i64,
    left_before: Option<&str>,
) -> Result<Option<BTreeMap<String, Did>>> {
    let w = f.clause(days)?;
    let mut params = f.params()?;
    let k = crate::bind(&mut params, key)?;
    let ok = match success {
        Some(e) => format!(
            "max(CASE WHEN event = {} THEN 1 ELSE 0 END)",
            crate::bind(&mut params, e)?
        ),
        None => "0".to_owned(),
    };
    let gone = match left_before {
        Some(t) => format!("CASE WHEN s.seen < CAST('{t}' AS TIMESTAMP) THEN 1 ELSE 0 END"),
        None => "0".to_owned(),
    };
    let sql = format!(
        "WITH u AS (SELECT distinct_id, {ok} AS ok, \
                max(CASE WHEN event = '$error' THEN 1 ELSE 0 END) AS err, \
                max(CASE WHEN event = '$click' AND properties LIKE '%\"$rage\":true%' THEN 1 ELSE 0 END) AS rage \
              FROM {src} WHERE {w} AND feature = {k} AND {USER}{lasting} GROUP BY distinct_id), \
         s AS (SELECT distinct_id, max(timestamp) AS seen FROM events WHERE {w} \
               AND distinct_id IN (SELECT distinct_id FROM u) GROUP BY distinct_id) \
         SELECT u.distinct_id AS who, u.ok, u.err, u.rage, {gone} AS gone \
         FROM u LEFT JOIN s ON u.distinct_id = s.distinct_id LIMIT {limit}",
        lasting = crate::population::lasting(q.daily(project).await?),
        limit = MAX_USERS + 1,
    );
    let read = q.with_params(&params).sql(project, &sql).await?;
    let rows = read.rows;
    if read.truncated || rows.len() > MAX_USERS {
        return Ok(None);
    }
    Ok(Some(
        rows.iter()
            .filter_map(|r| {
                Some((
                    text(r, "who")?,
                    Did {
                        succeeded: int(r, "ok") > 0,
                        errors: int(r, "err") > 0,
                        rage: int(r, "rage") > 0,
                        left: int(r, "gone") > 0,
                    },
                ))
            })
            .collect(),
    ))
}

/// A theme's people (`people`, their ids) against the other users of
/// `users` on each of `measures`. `users` none: the feature has too many.
pub(crate) fn behaviour(
    people: &BTreeSet<&str>,
    users: Option<&BTreeMap<String, Did>>,
    measures: &[Measure],
) -> Behaviour {
    let mut b = Behaviour {
        people: people.len() as i64,
        ..Behaviour::default()
    };
    if b.people < MIN_PEOPLE {
        b.why = Some(format!(
            "Fewer than {MIN_PEOPLE} people wrote in this theme over the period: no comparison."
        ));
        return b;
    }
    let Some(users) = users else {
        b.why = Some(format!(
            "The feature has more than {MAX_USERS} users over the period: no comparison."
        ));
        return b;
    };
    let mine: Vec<Did> = people
        .iter()
        .filter_map(|id| users.get(*id).copied())
        .collect();
    let rest: Vec<Did> = users
        .iter()
        .filter(|(id, _)| !people.contains(id.as_str()))
        .map(|(_, d)| *d)
        .collect();
    b.users = mine.len() as i64;
    b.others = rest.len() as i64;
    if b.users < MIN_PEOPLE {
        b.why = Some(format!(
            "Only {} of its {} people are users of the feature over the period: no comparison.",
            b.users, b.people
        ));
        return b;
    }
    if b.others < MIN_PEOPLE {
        b.why = Some(format!(
            "Fewer than {MIN_PEOPLE} other people used the feature over the period: no comparison."
        ));
        return b;
    }
    b.measures = measures
        .iter()
        .map(|m| {
            let hit = |v: &[Did]| v.iter().filter(|d| d.has(*m)).count() as i64;
            Compared::of(*m, (hit(&mine), b.users), (hit(&rest), b.others))
        })
        .collect();
    b
}

/// The comparisons of the report's themes, as one family of tests; none
/// when there is no comparison.
#[must_use]
pub fn family(groups: &[FeedbackGroup]) -> Option<Family> {
    let all: Vec<&Compared> = groups
        .iter()
        .flat_map(|g| &g.themes)
        .filter_map(|t| t.behaviour.as_ref())
        .flat_map(|b| &b.measures)
        .collect();
    let ps: Vec<f64> = all.iter().filter_map(|c| c.p).collect();
    (!all.is_empty()).then(|| Family {
        kind: "theme",
        compared: all.len(),
        tested: ps.len(),
        false_discovery_cutoff: stats::fdr_cutoff(&ps, FDR),
    })
}

/// Give each theme of `groups` its people's behaviour over the period
/// (`days`): `held`, each group's texts of the period; `store`, the
/// themes. A feature that cannot be read says so on its themes.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn fill(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    days: i64,
    groups: &mut [FeedbackGroup],
    held: &BTreeMap<Option<String>, Vec<FeedbackItem>>,
    store: &Store,
) {
    let Some(map) = map else {
        return;
    };
    let src = crate::source(Some(map));
    // What somebody did over the period follows them: not somebody whose id
    // changes every day (D-322). Unknown, the read below fails as well.
    let daily = q.daily(project).await.unwrap_or_default();
    let churn = i64::from(map.churn_days());
    let left_before = (days > churn).then(|| {
        (chrono::Utc::now() - chrono::Duration::days(churn))
            .format("%Y-%m-%dT%H:%M:%S%.6fZ")
            .to_string()
    });
    for g in groups.iter_mut() {
        let Some(k) = g.feature.clone() else {
            continue;
        };
        let (Some(ft), Some(items)) = (store.features.get(&k), held.get(&g.feature)) else {
            continue;
        };
        // Each theme's people over the period.
        let people: Vec<BTreeSet<&str>> = g
            .themes
            .iter()
            .map(|t| {
                let refs: BTreeSet<&str> = ft
                    .themes
                    .iter()
                    .find(|x| x.id == t.id)
                    .map(|x| x.texts.iter().map(|r| r.uuid.as_str()).collect())
                    .unwrap_or_default();
                items
                    .iter()
                    .filter(|i| refs.contains(i.uuid.as_str()) && !i.distinct_id.is_empty())
                    .map(|i| i.distinct_id.as_str())
                    .filter(|id| !daily.on() || !openlens_event::daily_id::is_daily(id))
                    .collect()
            })
            .collect();
        let success = map
            .features
            .iter()
            .find(|x| x.key == k)
            .and_then(|x| x.success.as_deref());
        let mut measures = Vec::new();
        if success.is_some() {
            measures.push(Measure::Succeeded);
        }
        measures.extend([Measure::Errors, Measure::RageClicks]);
        if left_before.is_some() {
            measures.push(Measure::Left);
        }
        let users = if people.iter().any(|p| p.len() as i64 >= MIN_PEOPLE) {
            match did(
                q,
                project,
                &src,
                f,
                &k,
                success,
                days,
                left_before.as_deref(),
            )
            .await
            {
                Ok(u) => u,
                Err(_) => {
                    for t in &mut g.themes {
                        t.behaviour = Some(Behaviour {
                            why: Some("Their behaviour could not be read right now.".into()),
                            ..Behaviour::default()
                        });
                    }
                    continue;
                }
            }
        } else {
            Some(BTreeMap::new())
        };
        for (t, p) in g.themes.iter_mut().zip(&people) {
            let mut b = behaviour(p, users.as_ref(), &measures);
            if !b.measures.is_empty() {
                b.left_after_days = left_before.is_some().then_some(churn);
            }
            t.behaviour = Some(b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn users(n: usize, prefix: &str, did: Did) -> BTreeMap<String, Did> {
        (0..n).map(|i| (format!("{prefix}{i}"), did)).collect()
    }

    const ALL: [Measure; 3] = [Measure::Succeeded, Measure::Errors, Measure::RageClicks];

    /// People named `<prefix>0` to `<prefix>n`.
    fn ids(n: usize, prefix: &str) -> Vec<String> {
        (0..n).map(|i| format!("{prefix}{i}")).collect()
    }

    #[test]
    fn a_themes_people_who_fail_more_often_are_compared_in_numbers() {
        // 12 people of the theme never complete the task; 20 others all do.
        let mut all = users(12, "t", Did::default());
        all.extend(users(
            20,
            "o",
            Did {
                succeeded: true,
                ..Did::default()
            },
        ));
        let ids = ids(12, "t");
        let people: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
        let b = behaviour(&people, Some(&all), &ALL);
        assert_eq!((b.people, b.users, b.others), (12, 12, 20));
        let done = &b.measures[0];
        assert_eq!((done.theme, done.others), ((0, 12), (20, 20)));
        assert!((done.difference + 1.0).abs() < 1e-9);
        assert!(done.interval.is_some_and(|(_, high)| high < 0.0));
        assert!(done.p.is_some_and(|p| p < 0.01));
        // Errors and rage clicks: nobody met them, no difference and
        // nothing to test, and the comparison is still there.
        let errors = &b.measures[1];
        assert!(errors.difference == 0.0 && errors.p.is_none());
        assert_eq!(b.why, None);
    }

    /// The floor protects people, and nothing else hides a comparison: a
    /// handful of people get theirs, with the wide interval they deserve.
    #[test]
    fn a_few_people_are_compared_and_fewer_than_three_are_not() {
        let all = users(30, "u", Did::default());
        let why = |b: &Behaviour| b.why.clone().unwrap_or_default();
        let two: BTreeSet<&str> = ["u0", "u1"].into_iter().collect();
        let b = behaviour(&two, Some(&all), &ALL);
        assert!(b.measures.is_empty() && why(&b).contains("Fewer than 3 people"));
        // Four people wrote, but only two used the feature.
        let away: BTreeSet<&str> = ["u0", "u1", "x2", "x3"].into_iter().collect();
        let b = behaviour(&away, Some(&all), &ALL);
        assert!(b.measures.is_empty() && why(&b).contains("Only 2 of its 4 people"));
        // Two other users only: their share would say what each one did.
        let few = users(5, "u", Did::default());
        let three: BTreeSet<&str> = ["u0", "u1", "u2"].into_iter().collect();
        let b = behaviour(&three, Some(&few), &ALL);
        assert!(b.measures.is_empty() && why(&b).contains("other people"));
        let mut mixed = all.clone();
        for (id, d) in &mut mixed {
            d.errors = matches!(id.as_str(), "u0" | "u1" | "u5");
        }
        let b = behaviour(&three, Some(&mixed), &ALL);
        assert_eq!((b.measures.len(), b.why.clone()), (3, None));
        let errors = &b.measures[1];
        assert_eq!((errors.theme, errors.others), ((2, 3), (1, 27)));
        assert!(errors.interval.is_some_and(|(low, high)| high - low > 0.4));
        // Too many users to read.
        let b = behaviour(&three, None, &ALL);
        assert!(why(&b).contains("more than"));
    }

    /// The feature's users are counted as everywhere (D-191): once somebody
    /// is identified, a visitor is not one of them.
    #[tokio::test]
    async fn a_visitor_is_not_one_of_the_features_other_users() {
        use openlens_storage::{FlushPolicy, Writer};
        let ts = chrono::Utc::now() - chrono::Duration::days(1);
        let ev = |event: &str, who: &str| openlens_event::Event {
            uuid: format!("{event}-{who}"),
            project: "p".into(),
            event: event.into(),
            distinct_id: who.into(),
            session_id: Some(format!("s-{who}")),
            timestamp: ts,
            received_at: ts,
            url: None,
            path: Some("/export".into()),
            feature: Some("export".into()),
            role: None,
            account: None,
            plan: None,
            environment: "production".into(),
            release: None,
            flags: None,
            properties: "{}".into(),
        };
        let mut all: Vec<_> = ["ann", "bob", "visitor", "$server"]
            .map(|who| ev("$pageview", who))
            .into();
        let read = async |all: &[openlens_event::Event]| {
            let dir = tempfile::tempdir().unwrap();
            let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
            w.append(all).unwrap();
            w.flush().unwrap();
            let q = QueryEngine::new(dir.path(), openlens_query::Limits::default());
            let f = Filters::default();
            let users = did(&q, "p", "events", &f, "export", None, 30, None).await;
            users.unwrap().unwrap().into_keys().collect::<Vec<_>>()
        };
        // Nobody is identified: every visitor is a user.
        assert_eq!(read(&all).await, ["ann", "bob", "visitor"]);
        all.extend(["ann", "bob"].map(|who| ev("$identify", who)));
        assert_eq!(read(&all).await, ["ann", "bob"]);
    }
}
