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

use chrono::Utc;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::person_days::PersonDays;
use crate::{Filters, Result, spans};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cadence {
    /// About every day (working days included).
    Daily,
    /// About every week.
    Weekly,
    /// About every month, or less often.
    Monthly,
}

/// Every rhythm, the shortest first.
pub(crate) const CADENCES: [Cadence; 3] = [Cadence::Daily, Cadence::Weekly, Cadence::Monthly];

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
    /// Of `used_by` people. `gaps` holds the mean days between two active
    /// days of the sample, each with how many people have it, in any order.
    ///
    /// The range goes from the rank `lo` to the rank `n + 1 - lo`, which
    /// hold the median 95% of the time. `lo` is rounded down, so the range is
    /// never too narrow.
    pub(crate) fn of(used_by: i64, mut gaps: Vec<(f64, i64)>) -> Self {
        gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
        let n: i64 = gaps.iter().map(|(_, people)| people).sum();
        // The gap of the person at this rank, from 1.
        let at = |rank: i64| {
            let mut upto = 0_i64;
            let found = gaps.iter().find(|(_, people)| {
                upto += people;
                rank <= upto
            });
            found.map_or(0.0, |(gap, _)| *gap)
        };
        let half = n as f64 / 2.0 - 0.98 * (n as f64).sqrt();
        let lo = (half.floor() as i64).max(1);
        let median = f64::midpoint(at((n + 1) / 2), at(n / 2 + 1));
        Self::new(used_by, n, median, at(lo), at(n + 1 - lo))
    }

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
    /// Closed days that could not be counted per feature: their events are
    /// gone, and they were rolled up with another feature map (D-070, D-328).
    pub unavailable_days: Vec<String>,
    /// Of them, those that count for nobody, the app included: an old
    /// version rolled them up without the time people were active (D-148).
    pub uncounted_days: Vec<String>,
    /// The result in a sentence.
    pub note: String,
}

/// The rhythm of `project` with the filters `f`, and of each feature when
/// `features` is set. `map` is the map in force with its version.
///
/// Both come from the scans that the other blocks of People › Retention
/// share for a minute (D-328).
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
    let people = spans::people(q, project, map.map(|(m, _)| m), f, spans::BACK).await?;
    let (app, windows) = fits(&people, map.map(|(m, _)| m));
    let mut note = note(&app, &windows);
    let mut rows = Vec::new();
    let unavailable_days = if features {
        let used = spans::features(q, project, map, f).await?;
        rows.extend(
            used.of
                .iter()
                .map(|(k, of)| feature(k.clone(), of.interval(), map.map(|(m, _)| m))),
        );
        if used.of.too_many {
            note.push_str(&too_many("features"));
        }
        used.unavailable.clone()
    } else {
        let days = PersonDays::open(q, project, map, Utc::now(), DAYS).await?;
        days.unavailable
    };
    rows.sort_by(|a, b| {
        b.interval
            .used_by
            .cmp(&a.interval.used_by)
            .then_with(|| a.key.cmp(&b.key))
    });
    rows.truncate(MAX_FEATURES);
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
            set: map.is_some_and(|(m, _)| m.churn_after_days.is_some()),
        },
        features: rows,
        unavailable_days,
        uncounted_days: people.uncounted(DAYS),
        note,
    })
}

/// How often people come back to the app, and the windows that fit.
pub(crate) async fn of_app(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
) -> Result<(Interval, Windows)> {
    let people = spans::people(q, project, map, f, spans::BACK).await?;
    Ok(fits(&people, map))
}

fn fits(people: &spans::People, map: Option<&FeatureMap>) -> (Interval, Windows) {
    let app = people.all.interval();
    let windows = Windows::of(&app, map.and_then(|m| m.churn_after_days));
    (app, windows)
}

/// Why no `things` are listed, after another sentence.
pub(crate) fn too_many(things: &str) -> String {
    format!(
        " The {things} are not listed: the app sends more than {} of them.",
        spans::MOST
    )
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
