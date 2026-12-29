//! The app's rhythm (#1098, D-226): how often people come back, learnt
//! from the days they use the app, for the app and for each feature.
//!
//! It is a measure (D-200): it tells which windows fit the app, and
//! changes neither *active*, nor churn, nor the board's windows by itself.
//!
//! **How it is learnt.** A person who used the app on three days or more
//! has an interval: the mean number of days between two active days. The
//! app's interval is the median of these, one vote per person, with its
//! 95% range from the order of the values, which supposes no shape. Its
//! rhythm is the nearest of a day, a week and a month. It is learnt only
//! when both ends of the range give the same one.

use std::collections::BTreeMap;
use std::time::Duration;

use chrono::Utc;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::person_days::PersonDays;
use crate::{Filters, Result, float, int, text};

/// A row of a query's answer.
type Row = Map<String, Value>;

/// The days read.
pub const DAYS: i64 = 90;
/// Active days a person needs to have an interval: two gaps, so that one
/// return by chance is not a rhythm.
pub const MIN_ACTIVE_DAYS: i64 = 3;
/// People needed for the median to have a 95% range at all: with five
/// values, even the smallest and the largest hold it only 94% of the time.
pub const MIN_PEOPLE: i64 = 6;
/// Features listed at most, the most used first.
const MAX_FEATURES: usize = 100;

/// How often something is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cadence {
    /// About every day (working days included).
    Daily,
    /// About every week.
    Weekly,
    /// About every month, or less often.
    Monthly,
}

impl Cadence {
    /// The nearest rhythm to an interval of `days`, by ratio: the limits
    /// are the geometric means of 1 and 7 days, and of 7 and 30.
    #[must_use]
    pub fn nearest(days: f64) -> Self {
        if days * days < 7.0 {
            Self::Daily
        } else if days * days < 7.0 * 30.0 {
            Self::Weekly
        } else {
            Self::Monthly
        }
    }

    /// The word, as a feature's `cadence` in the map writes it.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
        }
    }

    /// The period that fits this rhythm, in days: a week for a daily app,
    /// four weeks for a weekly one, twelve for a monthly one. Whole
    /// weeks, so every period holds the same weekdays.
    #[must_use]
    pub fn period_days(self) -> i64 {
        match self {
            Self::Daily => 7,
            Self::Weekly => 28,
            Self::Monthly => 84,
        }
    }
}

/// How often people come back, with its uncertainty.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Interval {
    /// People who used it in the days read.
    pub used_by: i64,
    /// Of them, those active on [`MIN_ACTIVE_DAYS`] days or more: the
    /// sample.
    pub sample: i64,
    /// The median, over the sample, of the mean days between two active
    /// days; none under [`MIN_PEOPLE`] people.
    pub median_days: Option<f64>,
    /// The low end of its 95% range.
    pub low: Option<f64>,
    /// The high end of its 95% range.
    pub high: Option<f64>,
    /// The rhythm, when the whole range gives the same one.
    pub rhythm: Option<Cadence>,
    /// Why there is no rhythm, when there is none.
    pub why: Option<String>,
}

impl Interval {
    /// From the people who used it, the sample, and the median with its
    /// range.
    #[must_use]
    pub fn new(used_by: i64, sample: i64, median: f64, low: f64, high: f64) -> Self {
        let mut out = Self {
            used_by,
            sample,
            ..Self::default()
        };
        if sample < MIN_PEOPLE {
            out.why = Some(format!(
                "Not enough data: {sample} of {used_by} people used it on \
                 {MIN_ACTIVE_DAYS} days or more, and {MIN_PEOPLE} are needed."
            ));
            return out;
        }
        out.median_days = Some(median);
        out.low = Some(low);
        out.high = Some(high);
        let (a, b) = (Cadence::nearest(low), Cadence::nearest(high));
        if a == b {
            out.rhythm = Some(a);
        } else {
            out.why = Some(format!(
                "Too uncertain: the range goes from {} to {}.",
                a.word(),
                b.word()
            ));
        }
        out
    }
}

/// The rhythm of one feature.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeatureRhythm {
    /// Feature key.
    pub key: String,
    /// Its name in the feature map.
    pub name: Option<String>,
    /// The `cadence` the map declares, if any.
    pub declared: Option<String>,
    /// Whether the rhythm differs from the declared one. None when either
    /// is unknown, or when the map says `occasional`, which names no
    /// interval.
    pub differs: Option<bool>,
    /// How often its people come back to it.
    #[serde(flatten)]
    pub interval: Interval,
}

/// The windows that fit a rhythm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Windows {
    /// The rhythm they fit. `daily`, today's windows, when none is learnt.
    pub fits: Cadence,
    /// Whether that rhythm was learnt from the app.
    pub learnt: bool,
    /// Days in which one active day makes a person active, and the length
    /// of a period compared with the one before.
    pub period_days: i64,
    /// Days without use after which a person counts as gone: the map's
    /// `churn_after_days` when it sets one, else two periods.
    pub churn_after_days: i64,
    /// Days of a retention cohort.
    pub cohort_days: i64,
}

impl Windows {
    /// For the app's interval, with the map's own `churn_after_days`.
    #[must_use]
    pub fn of(app: &Interval, churn: Option<u32>) -> Self {
        let fits = app.rhythm.unwrap_or(Cadence::Daily);
        let period = fits.period_days();
        Self {
            fits,
            learnt: app.rhythm.is_some(),
            period_days: period,
            churn_after_days: churn.map_or(2 * period, i64::from),
            cohort_days: match fits {
                Cadence::Daily => 7,
                Cadence::Weekly | Cadence::Monthly => 28,
            },
        }
    }
}

/// `churn_after_days` as every churn number reads it now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ChurnInForce {
    /// Days without use.
    pub days: i64,
    /// Set in the feature map; false: the default.
    pub set: bool,
}

/// What `use.rhythm` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rhythm {
    /// The environment read.
    pub environment: String,
    /// The days read.
    pub days: i64,
    /// How often people come back to the app.
    pub app: Interval,
    /// The windows that fit it. A proposal: no number changes by itself.
    pub windows: Windows,
    /// The churn window every number uses now.
    pub churn_in_force: ChurnInForce,
    /// The same per feature, the most used first (100 at most).
    pub features: Vec<FeatureRhythm>,
    /// Closed days that could not be counted (D-070).
    pub unavailable_days: Vec<String>,
    /// The result in a sentence.
    pub note: String,
}

/// The rhythm of `project` with the filters `f`, and of each feature when
/// `features` is set. `map` is the map in force with its version.
///
/// On the server, it is given again for [`SHARED`].
///
/// # Errors
/// A filter is refused, or the days cannot be read.
pub async fn read(
    q: &QueryEngine,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    f: &Filters,
    features: bool,
) -> Result<Rhythm> {
    if !q.keeps_long() {
        return read_now(q, project, map, f, features).await;
    }
    // The first person identified changes who is a user (D-191).
    let anyone = crate::any_person(q, project).await?;
    let key = format!("{f:?} {:?} {features} {anyone}", map.map(|(_, v)| v));
    let now = Box::pin(read_now(q, project, map, f, features));
    let kept = q.kept().get(project, "rhythm", key, |_| SHARED, now);
    Ok(kept.await?.value)
}

/// For how long a rhythm is given again: the Retention page shows it, and
/// the shape of use beside it takes its period from it. A number less than a
/// minute old needs no date (D-266).
const SHARED: Duration = Duration::from_secs(60);

/// [`read`], from the stored days.
async fn read_now(
    q: &QueryEngine,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    f: &Filters,
    features: bool,
) -> Result<Rhythm> {
    let q = &q.with_params(&f.params()?);
    let days = PersonDays::open(q, project, map, Utc::now(), DAYS).await?;
    let sql = intervals_sql(&days.rows(f, DAYS)?, features);
    let mut found = intervals(&q.sql(project, &sql).await?.rows);
    let app = match found.iter().position(|(k, _)| k.is_none()) {
        Some(i) => found.swap_remove(i).1,
        None => Interval::new(0, 0, 0.0, 0.0, 0.0),
    };
    let mut rows: Vec<FeatureRhythm> = found
        .into_iter()
        .filter_map(|(k, interval)| Some(feature(k?, interval, map.map(|(m, _)| m))))
        .collect();
    rows.sort_by(|a, b| {
        b.interval
            .used_by
            .cmp(&a.interval.used_by)
            .then_with(|| a.key.cmp(&b.key))
    });
    rows.truncate(MAX_FEATURES);
    let set = map.and_then(|(m, _)| m.churn_after_days);
    let windows = Windows::of(&app, set);
    let note = note(&app, &windows);
    Ok(Rhythm {
        environment: f.environment.clone(),
        days: DAYS,
        app,
        windows,
        churn_in_force: ChurnInForce {
            days: map.map_or(
                i64::from(openlens_featuremap::DEFAULT_CHURN_DAYS),
                |(m, _)| i64::from(m.churn_days()),
            ),
            set: set.is_some(),
        },
        features: rows,
        unavailable_days: days.unavailable,
        note,
    })
}

/// One feature's rhythm beside what the map declares.
fn feature(key: String, interval: Interval, map: Option<&FeatureMap>) -> FeatureRhythm {
    let def = map.and_then(|m| m.features.iter().find(|x| x.key == key));
    let declared = def.and_then(|d| d.cadence.clone());
    let differs = match (interval.rhythm, declared.as_deref()) {
        (Some(r), Some(d)) if d != "occasional" => Some(r.word() != d),
        _ => None,
    };
    FeatureRhythm {
        name: def.map(|d| d.name.clone()),
        key,
        declared,
        differs,
        interval,
    }
}

/// The result in a sentence.
fn note(app: &Interval, w: &Windows) -> String {
    match (app.rhythm, app.median_days, app.low, app.high) {
        (Some(r), Some(m), Some(low), Some(high)) => format!(
            "People come back about every {m:.1} days ({low:.1} to {high:.1}, {} people): \
             a {} rhythm. A period of {} days fits it. No number changes by itself.",
            app.sample,
            r.word(),
            w.period_days
        ),
        _ => format!(
            "The rhythm is not known. {} The usual windows apply: {} days against the {} before.",
            app.why.as_deref().unwrap_or_default(),
            w.period_days,
            w.period_days
        ),
    }
}

/// One to five rows per thing used: the app (`k` empty) and, with
/// `features`, each feature (`k` is `=` and its key), over the `rows` of
/// [`PersonDays::rows`]. `used_by` people used it; `n` have an interval, in
/// order from the shortest. A row is an interval `gap` with the ranks that
/// share it, after `below` and up to `upto`: those of the middle and the
/// ranks `lo` and `n + 1 - lo`, which hold the median 95% of the time. One
/// row with no `gap` stands for the people without an interval. `lo` is
/// rounded down, so the range is never too narrow.
///
/// Each step reads the one before once: `DataFusion` computes a `WITH` table
/// again wherever it is named, and these are 90 days of people.
fn intervals_sql(rows: &str, features: bool) -> String {
    let things = if features {
        "unnest(make_array(CAST('' AS VARCHAR), CAST('=' || feature AS VARCHAR)))"
    } else {
        "''"
    };
    format!(
        "WITH x AS (SELECT {things} AS k, distinct_id, day FROM ({rows}) d), \
         u AS (SELECT k, distinct_id, count(DISTINCT day) AS days, min(day) AS a, max(day) AS b \
               FROM x WHERE k IS NOT NULL GROUP BY k, distinct_id), \
         g AS (SELECT k, CASE WHEN days >= {MIN_ACTIVE_DAYS} \
                 THEN CAST(b - a AS DOUBLE) / CAST(days - 1 AS DOUBLE) END AS gap FROM u), \
         h AS (SELECT k, gap, count(*) AS people, count(gap) AS timed FROM g GROUP BY k, gap), \
         r AS (SELECT k, gap, timed, \
                 CAST(sum(people) OVER (PARTITION BY k) AS BIGINT) AS used_by, \
                 CAST(sum(timed) OVER (PARTITION BY k) AS BIGINT) AS n, \
                 CAST(sum(timed) OVER (PARTITION BY k ORDER BY gap NULLS FIRST \
                   ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW) AS BIGINT) AS upto FROM h), \
         c AS (SELECT k, gap, used_by, n, upto - timed AS below, upto, \
                 greatest(CAST(floor(CAST(n AS DOUBLE) / 2.0 - 0.98 * sqrt(CAST(n AS DOUBLE))) AS BIGINT), 1) AS lo, \
                 dense_rank() OVER (ORDER BY used_by DESC, k) AS place FROM r) \
         SELECT k, used_by, gap, below, upto, n, lo FROM c \
         WHERE place <= {kept} AND (gap IS NULL OR (below < lo AND lo <= upto) \
            OR (below < n + 1 - lo AND n + 1 - lo <= upto) \
            OR (below < (n + 1) / 2 AND (n + 1) / 2 <= upto) \
            OR (below < n / 2 + 1 AND n / 2 + 1 <= upto))",
        // The app itself, which no feature has more people than.
        kept = MAX_FEATURES + 1,
    )
}

/// The rows of [`intervals_sql`], one interval per thing used: the app's
/// has no key.
fn intervals(rows: &[Row]) -> Vec<(Option<String>, Interval)> {
    let mut by: BTreeMap<String, Vec<&Row>> = BTreeMap::new();
    for r in rows {
        if let Some(k) = text(r, "k") {
            by.entry(k).or_default().push(r);
        }
    }
    by.into_iter()
        .filter_map(|(k, rs)| {
            let head = rs.first()?;
            let (n, lo) = (int(head, "n"), int(head, "lo"));
            let at = |rank: i64| {
                rs.iter()
                    .find(|r| int(r, "below") < rank && rank <= int(r, "upto"))
                    .map_or(0.0, |r| float(r, "gap"))
            };
            let median = f64::midpoint(at((n + 1) / 2), at(n / 2 + 1));
            let i = Interval::new(int(head, "used_by"), n, median, at(lo), at(n + 1 - lo));
            Some((k.strip_prefix('=').map(str::to_owned), i))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn working_days_read_daily_and_a_report_a_month_reads_monthly() {
        // Five days a week: 7 days over 5 uses.
        assert_eq!(Cadence::nearest(1.4), Cadence::Daily);
        assert_eq!(Cadence::nearest(7.0), Cadence::Weekly);
        assert_eq!(Cadence::nearest(30.0), Cadence::Monthly);
        assert!(Cadence::Daily.period_days() < Cadence::Weekly.period_days());
        assert!(Cadence::Weekly.period_days() < Cadence::Monthly.period_days());
    }

    #[test]
    fn a_rhythm_needs_people_and_one_answer_over_its_whole_range() {
        let clear = Interval::new(20, MIN_PEOPLE, 7.0, 6.0, 8.0);
        assert_eq!(clear.rhythm, Some(Cadence::Weekly));
        assert!(clear.why.is_none());
        let few = Interval::new(20, MIN_PEOPLE - 1, 7.0, 6.0, 8.0);
        assert!(few.rhythm.is_none() && few.median_days.is_none() && few.why.is_some());
        // Daily at one end and weekly at the other: the numbers show, the
        // rhythm does not.
        let wide = Interval::new(20, 12, 3.0, 1.2, 7.0);
        assert!(wide.rhythm.is_none() && wide.median_days.is_some() && wide.why.is_some());
    }

    #[test]
    fn unknown_keeps_todays_windows_and_the_owner_overrides_churn() {
        let weekly = Interval::new(20, 12, 7.0, 6.0, 8.0);
        let unknown = Interval::new(3, 2, 7.0, 6.0, 8.0);
        let today = Windows::of(&unknown, None);
        assert!(!today.learnt);
        assert_eq!(
            today.churn_after_days,
            i64::from(openlens_featuremap::DEFAULT_CHURN_DAYS)
        );
        let fits = Windows::of(&weekly, None);
        assert!(fits.learnt && fits.period_days > today.period_days);
        assert!(fits.churn_after_days > today.churn_after_days);
        assert_eq!(Windows::of(&weekly, Some(45)).churn_after_days, 45);
        assert!(note(&unknown, &today).contains("not known"));
    }

    #[test]
    fn a_declared_cadence_is_compared_with_the_learnt_one() {
        let map = openlens_featuremap::parse(
            "features:\n  - key: a\n    name: A\n    cadence: daily\n  - key: b\n    name: B\n    cadence: weekly\n  - key: c\n    name: C\n    cadence: occasional\n",
        )
        .map
        .unwrap_or_default();
        let weekly = || Interval::new(20, 12, 7.0, 6.0, 8.0);
        let differs = |k: &str| feature(k.to_owned(), weekly(), Some(&map)).differs;
        assert_eq!(differs("a"), Some(true));
        assert_eq!(differs("b"), Some(false));
        assert_eq!(differs("c"), None);
        assert_eq!(differs("undeclared"), None);
    }
}
