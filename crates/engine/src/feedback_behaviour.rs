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
//! A theme is compared from [`MIN_PEOPLE`] people who used the feature;
//! with fewer, it says so. A gap is *clear* under the floors and the false
//! discovery control of what unhappy sessions have in common (D-181):
//! - [`MIN_GROUP`] people on each side;
//! - [`MIN_MET`] people it happened to, on the side where it is more common;
//! - a gap of [`MIN_GAP`] at least;
//! - every measure of the report held as one family at a 5% false
//!   discovery rate.
//!
//! Only the callers who read the themes get it (D-184). Nothing is stored.

use std::collections::{BTreeMap, BTreeSet};

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::feedback::{FeedbackGroup, FeedbackItem};
use crate::feedback_themes::Store;
use crate::insights::MIN_GROUP;
use crate::stats::{FDR, discovered, fdr_cutoff, two_proportions_from};
use crate::unhappy::{MIN_GAP, MIN_MET};
use crate::{Filters, Result, int, text};

/// People who used the feature a theme needs before it is compared
/// (#1086, question 4).
pub const MIN_PEOPLE: i64 = 5;
/// Most users of a feature read: a feature with more is not compared.
pub const MAX_USERS: usize = 50_000;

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
    /// The gap passes the floors and the false discovery control (D-181).
    pub clear: bool,
}

/// How a theme's people behaved (#1128).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Behaviour {
    /// The theme's people over the period (those with a known id).
    pub people: i64,
    /// Of them, those who used the feature: those compared.
    pub users: i64,
    /// The feature's other users over the period.
    pub others: i64,
    /// The churn window `left` is measured over, in days, when it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_after_days: Option<i64>,
    /// Each measure; none under [`MIN_PEOPLE`] users.
    pub measures: Vec<Compared>,
    /// Why there is no comparison, or no clear gap.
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
              FROM {src} WHERE {w} AND feature = {k} AND {server} GROUP BY distinct_id), \
         s AS (SELECT distinct_id, max(timestamp) AS seen FROM events WHERE {w} \
               AND distinct_id IN (SELECT distinct_id FROM u) GROUP BY distinct_id) \
         SELECT u.distinct_id AS who, u.ok, u.err, u.rage, {gone} AS gone \
         FROM u LEFT JOIN s ON u.distinct_id = s.distinct_id LIMIT {limit}",
        server = crate::NOT_SERVER,
        limit = MAX_USERS + 1,
    );
    let rows = q.with_params(&params).sql(project, &sql).await?.rows;
    if rows.len() > MAX_USERS {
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
/// `users` on each of `measures`; and the tests to run, as the index of a
/// measure and its p-value. `users` none: the feature has too many.
pub(crate) fn behaviour(
    people: &BTreeSet<&str>,
    users: Option<&BTreeMap<String, Did>>,
    measures: &[Measure],
) -> (Behaviour, Vec<(usize, f64)>) {
    let mut b = Behaviour {
        people: people.len() as i64,
        ..Behaviour::default()
    };
    if b.people < MIN_PEOPLE {
        b.why = Some(format!(
            "Fewer than {MIN_PEOPLE} people wrote in this theme over the period: no comparison."
        ));
        return (b, Vec::new());
    }
    let Some(users) = users else {
        b.why = Some(format!(
            "The feature has more than {MAX_USERS} users over the period: no comparison."
        ));
        return (b, Vec::new());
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
            "Only {} of its {} people used the feature over the period: no comparison.",
            b.users, b.people
        ));
        return (b, Vec::new());
    }
    let mut tests = Vec::new();
    for m in measures {
        let hit = |v: &[Did]| v.iter().filter(|d| d.has(*m)).count() as i64;
        let (theme, others) = ((hit(&mine), b.users), (hit(&rest), b.others));
        if theme.0 + others.0 >= MIN_MET
            && let Some(p) =
                two_proportions_from(MIN_GROUP, share(theme), theme.1, share(others), others.1)
        {
            tests.push((b.measures.len(), p));
        }
        b.measures.push(Compared {
            measure: *m,
            theme,
            others,
            clear: false,
        });
    }
    (b, tests)
}

/// Whether a tested measure's gap is clear at the family's cutoff `cut`.
fn clear(c: &Compared, cut: Option<f64>, p: f64) -> bool {
    let (a, o) = (share(c.theme), share(c.others));
    let more = if a >= o { c.theme.0 } else { c.others.0 };
    discovered(cut, p) && (a - o).abs() >= MIN_GAP - 1e-9 && more >= MIN_MET
}

/// Why no measure of `b` is clear, when it has some.
fn unclear(b: &Behaviour) -> Option<String> {
    if b.why.is_some() || b.measures.is_empty() || b.measures.iter().any(|c| c.clear) {
        return b.why.clone();
    }
    Some(if b.users < MIN_GROUP || b.others < MIN_GROUP {
        format!("Each side needs {MIN_GROUP} people before a gap is called clear.")
    } else {
        "No gap is clear yet.".to_owned()
    })
}

/// Give each theme of `groups` its people's behaviour over the period
/// (`days`): `held`, each group's texts of the period; `store`, the
/// themes. Every measure of the report is one family. A feature that
/// cannot be read says so on its themes.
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
    let churn = i64::from(map.churn_days());
    let left_before = (days > churn).then(|| {
        (chrono::Utc::now() - chrono::Duration::days(churn))
            .format("%Y-%m-%dT%H:%M:%S%.6fZ")
            .to_string()
    });
    // (group, theme, measure, p-value): one family.
    let mut tests: Vec<(usize, usize, usize, f64)> = Vec::new();
    for (gi, g) in groups.iter_mut().enumerate() {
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
        for (ti, (t, p)) in g.themes.iter_mut().zip(&people).enumerate() {
            let (mut b, found) = behaviour(p, users.as_ref(), &measures);
            if !b.measures.is_empty() {
                b.left_after_days = left_before.is_some().then_some(churn);
            }
            tests.extend(found.into_iter().map(|(mi, pv)| (gi, ti, mi, pv)));
            t.behaviour = Some(b);
        }
    }
    let ps: Vec<f64> = tests.iter().map(|t| t.3).collect();
    let cut = fdr_cutoff(&ps, FDR);
    for (gi, ti, mi, p) in tests {
        if let Some(c) = groups
            .get_mut(gi)
            .and_then(|g| g.themes.get_mut(ti))
            .and_then(|t| t.behaviour.as_mut())
            .and_then(|b| b.measures.get_mut(mi))
        {
            c.clear = clear(c, cut, p);
        }
    }
    for t in groups.iter_mut().flat_map(|g| g.themes.iter_mut()) {
        if let Some(b) = t.behaviour.as_mut() {
            b.why = unclear(b);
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

    #[test]
    fn a_themes_people_who_fail_more_often_show_a_clear_gap_with_both_rates_and_sizes() {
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
        let ids: Vec<String> = (0..12).map(|i| format!("t{i}")).collect();
        let people: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
        let (mut b, tests) = behaviour(&people, Some(&all), &ALL);
        assert_eq!((b.people, b.users, b.others), (12, 12, 20));
        assert_eq!(b.measures[0].theme, (0, 12));
        assert_eq!(b.measures[0].others, (20, 20));
        // Errors and rage clicks: nobody met them, nothing to test.
        assert_eq!(tests.len(), 1);
        let ps: Vec<f64> = tests.iter().map(|t| t.1).collect();
        let cut = fdr_cutoff(&ps, FDR);
        b.measures[0].clear = clear(&b.measures[0], cut, tests[0].1);
        assert!(b.measures[0].clear);
        assert_eq!(unclear(&b), None);
    }

    #[test]
    fn a_small_theme_says_why_it_is_not_compared_or_not_called() {
        let all = users(30, "u", Did::default());
        let four: BTreeSet<&str> = ["u0", "u1", "u2", "u3"].into_iter().collect();
        let (b, tests) = behaviour(&four, Some(&all), &ALL);
        assert!(b.measures.is_empty() && tests.is_empty());
        assert!(
            b.why
                .as_deref()
                .unwrap_or("")
                .contains("Fewer than 5 people")
        );
        // Five people wrote, but only two used the feature.
        let away: BTreeSet<&str> = ["u0", "u1", "x2", "x3", "x4"].into_iter().collect();
        let (b, _) = behaviour(&away, Some(&all), &ALL);
        assert!(
            b.why
                .as_deref()
                .unwrap_or("")
                .contains("Only 2 of its 5 people")
        );
        // Six people: rates shown, no gap called under 8 per side.
        let six: BTreeSet<&str> = ["u0", "u1", "u2", "u3", "u4", "u5"].into_iter().collect();
        let (b, tests) = behaviour(&six, Some(&all), &ALL);
        assert_eq!((b.measures.len(), tests.len()), (3, 0));
        assert!(unclear(&b).unwrap_or_default().contains("needs 8 people"));
        // Too many users to read.
        let (b, _) = behaviour(&six, None, &ALL);
        assert!(b.why.as_deref().unwrap_or("").contains("more than"));
    }
}
