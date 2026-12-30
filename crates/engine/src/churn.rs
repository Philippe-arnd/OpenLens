//! Churn as one section (#247), around the PM's questions: how many am I
//! losing, after how long, at which moment, with what friction, and who is
//! quiet now. A user has churned after `churn_after_days` without an
//! event (docs/kpis.md), or at once when they send the map's
//! `churn_event` (an explicit cancel, #269). Last 90 days, identified users.
//!
//! Part 2 (#269): why they leave (features adopted early by those who
//! stay, friction on the last day, the release they arrived on, survival
//! by role), and what brought back the users who returned.
//!
//! What is about now is counted when asked. What reads every event of 90
//! days covers the days that are over and is kept for a day (D-390).
//!
//! No rule says who is at risk nor why people leave (D-217): the caller
//! filters the quiet users by idle time and drop, and `comparisons` gives
//! what differs between those who left and those who stayed, each with
//! both sizes, the difference and its interval.

use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::candidates::{self, Candidate};
use crate::{INTERACTION, text};

mod daily;
mod light;
mod line;
mod people;
mod stay;
mod whole;
pub(crate) use daily::with_days;
pub use daily::{ChurnDay, Daily, LastPlace, State, count_days};
pub(crate) use line::{Reads, line};
pub use people::churned_sessions;
pub use stay::{Stay, stay};
pub use whole::{churn, churn_at_once, count_reasons, quiet_people};

/// Quiet users listed at most.
pub const MAX_QUIET: usize = 100;
/// Comparisons listed at most.
pub const MAX_COMPARISONS: usize = 20;

/// Which users who have not churned to list: those that pass every limit
/// given.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quiet {
    /// Without activity for this many days or more.
    #[serde(default)]
    pub idle_days: Option<i64>,
    /// Active on fewer days in the last window than in the one before, by
    /// this many days or more.
    #[serde(default)]
    pub min_drop: Option<i64>,
}

impl Quiet {
    /// Refuse a limit nothing can meet.
    ///
    /// # Errors
    /// What to fix, in words.
    pub fn check(&self) -> std::result::Result<(), String> {
        for (name, v) in [("idle_days", self.idle_days), ("min_drop", self.min_drop)] {
            if v.is_some_and(|d| !(0..=90).contains(&d)) {
                return Err(format!("{name} must be between 0 and 90 days"));
            }
        }
        Ok(())
    }
}

/// A user who has not churned, with how long they have been quiet and how
/// their activity moved.
#[derive(Debug, Clone, Serialize)]
pub struct QuietUser {
    /// User id.
    pub distinct_id: String,
    /// Raw role, if any.
    pub role: Option<String>,
    /// Last active day (YYYY-MM-DD).
    pub last_day: String,
    /// Days since then.
    pub idle_days: i64,
    /// Active days in the last window vs the one before.
    pub recent_days: i64,
    /// Active days in the window before.
    pub before_days: i64,
}

/// The churn section's numbers.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ChurnReport {
    /// The churn window used (days).
    pub window: i64,
    /// A window suggested by the data (the 90th percentile of gaps between
    /// active days, rounded to 7, 14, 21, 30, 45 or 60).
    pub suggested: Option<i64>,
    /// The gaps between active days it rests on.
    pub suggested_from: i64,
    /// Users active at the start of the last window.
    pub active_at_start: i64,
    /// Of them, churned since.
    pub churned_recent: i64,
    /// New users in the last window.
    pub new_recent: i64,
    /// Users who churned and came back in the last 30 days.
    pub resurrected: i64,
    /// (week start YYYY-MM-DD, users whose last active day fell that week
    /// and who have churned), oldest first.
    pub by_week: Vec<(String, i64)>,
    /// Users whose first visit ever is in the window. Only they are followed
    /// from the start, so `survival`, `median_days`, `leave_week`, `lift`,
    /// `by_release` and `by_role` are about them (D-275).
    pub arrived: i64,
    /// Survival: (days since first visit, share still active), Kaplan–Meier.
    /// Its last point is at `followed_days`.
    pub survival: Vec<(i64, f64)>,
    /// The longest time that one of them was followed, in days since their
    /// first visit: until now, or until they left. Nothing is known of the
    /// days after it. None when nobody arrived.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub followed_days: Option<i64>,
    /// Median lifetime in days, when the curve crosses one half.
    pub median_days: Option<i64>,
    /// Churned users by week of life at departure (0 = first week).
    pub leave_week: Vec<(i64, i64)>,
    /// Last place before leaving: (feature or page, churned users, share
    /// of churned users, share of retained users' last place).
    pub last_place: Vec<(String, i64, f64, f64)>,
    /// Share of churned users with an error in their last active day, and
    /// the same for retained users.
    pub errors_at_end: (f64, f64),
    /// The users who have not churned and pass `quiet_filter`, the longest
    /// without activity first, at most [`MAX_QUIET`].
    pub quiet: Vec<QuietUser>,
    /// How many pass it, listed or not.
    pub quiet_matched: i64,
    /// The limits the caller gave.
    pub quiet_filter: Quiet,
    /// Users counted.
    pub users: i64,
    /// Features adopted in the first 14 days of life, with the churn of
    /// adopters and non-adopters (correlation, not cause), most adopters first.
    pub lift: Vec<Lift>,
    /// Friction on the last active day: (kind, share of churned users,
    /// share of retained users). Failed requests leave out those the
    /// visitor interrupted, given apart as [`INTERRUPTED_KIND`] (#971).
    pub friction: Vec<(String, f64, f64)>,
    /// Churn by the release users arrived on: (release, users, churned share).
    pub by_release: Vec<(String, i64, f64)>,
    /// Survival by role: (role, users, share still active 30 days after
    /// their first visit). No share for a role that nobody was followed in
    /// for 30 days.
    pub by_role: Vec<(String, i64, Option<f64>)>,
    /// Users who sent the map's `churn_event` (counted as churned).
    pub cancelled: i64,
    /// What differs between the users who left and those who stayed: the
    /// features tried early, the friction of the last day, the last place,
    /// the release of arrival. The least likely by chance first, at most
    /// [`MAX_COMPARISONS`]. Correlations, never causes.
    pub comparisons: Vec<Candidate>,
    /// How many were compared, listed or not: the more comparisons, the
    /// more of them look large by chance.
    pub compared: usize,
    /// Users who came back after churning, last 30 days.
    pub winback: WinBack,
    /// The last day (UTC) that `last_place`, `errors_at_end`, `lift`,
    /// `friction`, `by_release`, `comparisons`, `compared` and `winback`
    /// cover (D-390). The other numbers go up to now.
    pub counted_to: Option<String>,
    /// These fields are still being counted, so they are empty: only a page
    /// that does not wait for them has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counting: Option<Counting>,
    /// The churn rate of each day that is over, as on the board (D-375).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daily: Option<Daily>,
}

/// What a page is told instead of numbers that are not there yet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counting {
    /// Since when they are being counted; none when that has not started.
    pub since: Option<chrono::DateTime<chrono::Utc>>,
}

/// One feature's link with staying (#269).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Lift {
    /// Feature key.
    pub feature: String,
    /// Users who used it in their first 14 days.
    pub adopters: i64,
    /// Users who did not.
    pub non_adopters: i64,
    /// Churned share of adopters.
    pub churn_adopters: f64,
    /// Churned share of non-adopters.
    pub churn_non: f64,
}

/// What brought churned users back (#269).
#[derive(Debug, Clone, Default, Serialize)]
pub struct WinBack {
    /// Users back in the last 30 days after a gap longer than the window.
    pub users: i64,
    /// (release on the day they returned, users).
    pub by_release: Vec<(String, i64)>,
    /// (first feature used on the day they returned, users).
    pub by_feature: Vec<(String, i64)>,
    /// Mean active days since they returned.
    pub mean_active_days: f64,
}

/// The days since their first visit at which the share of the users still
/// active is given.
const SURVIVAL_AT: [i64; 11] = [0, 1, 2, 3, 7, 14, 21, 30, 45, 60, 75];

/// The days of the window that are read whole. Only a first visit on one of
/// them is followed from the start: someone who was there before is no new
/// user, and how long they stay is not known (D-275).
pub(crate) const WHOLE_DAYS: i64 = 89;

/// Days of life in which adoption is measured.
const EARLY_DAYS: i64 = 14;
/// The friction of requests the visitor interrupted (#971): the page was
/// hidden during the request, or it was aborted. Shown apart from failed
/// requests, and not compared.
pub const INTERRUPTED_KIND: &str = "Requests interrupted by the visitor";

/// Per feature, the churn of its early adopters and of the others (pure).
/// `adopters`: (feature, its early adopters, of them churned); `eligible`:
/// the users who arrived in the window 14 days ago or more, and of them the
/// churned.
#[must_use]
pub fn lift(adopters: &[(String, i64, i64)], eligible: (i64, i64)) -> Vec<Lift> {
    let mut out: Vec<Lift> = adopters
        .iter()
        .filter_map(|(feature, a, ac)| {
            let (n, nc) = (eligible.0 - a, eligible.1 - ac);
            (*a > 0 && n > 0).then(|| Lift {
                feature: feature.clone(),
                adopters: *a,
                non_adopters: n,
                churn_adopters: *ac as f64 / *a as f64,
                churn_non: nc as f64 / n as f64,
            })
        })
        .collect();
    out.sort_by(|x, y| {
        y.adopters
            .cmp(&x.adopters)
            .then((y.churn_non - y.churn_adopters).total_cmp(&(x.churn_non - x.churn_adopters)))
            .then(x.feature.cmp(&y.feature))
    });
    out.truncate(10);
    out
}

/// What differs between the users who left and those who stayed, from the
/// report's parts, the least likely by chance first (pure). `friction`:
/// churned and retained users whose last day was read; `places`: the same
/// for the last place; `arrived`: users with a release of arrival and,
/// of them, those who churned.
fn comparisons(
    r: &ChurnReport,
    friction: (i64, i64),
    places: (i64, i64),
    arrived: (i64, i64),
) -> Vec<Candidate> {
    let of = |share: f64, n: i64| (share * n as f64).round() as i64;
    let mut out = Vec::new();
    for l in &r.lift {
        out.extend(Candidate::shares(
            "feature",
            l.feature.as_str(),
            "Churned",
            (
                "did not use it in their first 14 days",
                of(l.churn_non, l.non_adopters),
                l.non_adopters,
            ),
            (
                "used it in their first 14 days",
                of(l.churn_adopters, l.adopters),
                l.adopters,
            ),
        ));
    }
    for (kind, c, k) in &r.friction {
        // Shown apart, never compared: the visitor stopped those requests.
        if kind == INTERRUPTED_KIND {
            continue;
        }
        let (nc, nk) = if kind == "Errors" { places } else { friction };
        out.extend(Candidate::shares(
            "friction",
            kind.as_str(),
            "Met it on their last active day",
            ("churned", of(*c, nc), nc),
            ("stayed", of(*k, nk), nk),
        ));
    }
    for (place, n, _, base) in &r.last_place {
        out.extend(Candidate::shares(
            "place",
            place.as_str(),
            "Last seen there",
            ("churned", *n, places.0),
            ("stayed", of(*base, places.1), places.1),
        ));
    }
    for (rel, n, share) in &r.by_release {
        let gone = of(*share, *n);
        out.extend(Candidate::shares(
            "release",
            rel.as_str(),
            "Churned",
            ("arrived on it", gone, *n),
            ("arrived on another", arrived.1 - gone, arrived.0 - n),
        ));
    }
    candidates::sort_by_p(&mut out);
    out
}

fn day(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()
}

/// Kaplan–Meier survival from (lifetime in days, churned?) pairs, at the
/// given days.
#[must_use]
pub fn survival(lives: &[(i64, bool)], at: &[i64]) -> Vec<(i64, f64)> {
    let mut times: Vec<i64> = lives.iter().filter(|l| l.1).map(|l| l.0).collect();
    times.sort_unstable();
    times.dedup();
    let mut s = 1.0;
    let mut curve: Vec<(i64, f64)> = vec![(0, 1.0)];
    for t in times {
        let at_risk = lives.iter().filter(|l| l.0 >= t).count() as f64;
        let died = lives.iter().filter(|l| l.1 && l.0 == t).count() as f64;
        if at_risk > 0.0 {
            s *= 1.0 - died / at_risk;
        }
        curve.push((t, s));
    }
    at.iter()
        .map(|&d| {
            let v = curve
                .iter()
                .rev()
                .find(|(t, _)| *t <= d)
                .map_or(1.0, |c| c.1);
            (d, v)
        })
        .collect()
}

/// How long someone was followed, in days since their first visit: until
/// they left, or until now. `days` is the time between their first and their
/// last visit, `since` the time since that one.
pub(crate) fn followed(days: i64, since: i64, gone: bool) -> i64 {
    (if gone { days } else { days + since }).max(0)
}

/// The survival curve of `lives`, up to the longest time that someone was
/// `followed`: after it, the share would only look unchanged.
fn curve(lives: &[(i64, bool)], followed: Option<i64>) -> Vec<(i64, f64)> {
    let Some(end) = followed else {
        return Vec::new();
    };
    let mut at: Vec<i64> = SURVIVAL_AT.into_iter().filter(|d| *d < end).collect();
    at.push(end);
    survival(lives, &at)
}

/// The churn numbers of the board's Retention tile (#616): the churn
/// rate and the median lifetime, read with the same users query and the
/// same rules as [`churn`], so the board and the Churn page agree.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ChurnLine {
    /// The churn window used (days).
    pub window: i64,
    /// Users active at the start of the last window.
    pub active_at_start: i64,
    /// Of them, churned since.
    pub churned_recent: i64,
    /// Median lifetime in days (Kaplan–Meier) of the users who arrived in
    /// the window, when the curve crosses one half.
    pub median_days: Option<i64>,
    /// The churn rate, `churned_recent` over `active_at_start`.
    pub churn_rate: Option<f64>,
    /// Its 95% range (#1097, D-240).
    pub churn_rate_range: Option<crate::ranges::Range>,
    /// The rate of each day that is over, and where people were last seen
    /// (D-375); none when only the numbers above were asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daily: Option<Daily>,
}

impl ChurnLine {
    /// The churn rate (docs/kpis.md): churned ÷ active at the start; none
    /// when nobody was active at the start.
    #[must_use]
    pub fn rate(&self) -> Option<f64> {
        (self.active_at_start > 0)
            .then_some(self.churned_recent as f64 / self.active_at_start as f64)
    }
}

/// One row per person of `ident` (the condition on `distinct_id`: [`crate::USER`],
/// or `true` for one known person) over the window `w`: `distinct_id`,
/// `role`, `first` and `last` (interactions only), and the active days in
/// the last churn window `c` (`recent`) and in the one before (`before`).
pub(crate) fn users_sql(src: &str, w: &str, ident: &str, c: i64) -> String {
    format!(
        "SELECT distinct_id, max(role) AS role, CAST(min(timestamp) AS VARCHAR) AS first, \
         CAST(max(timestamp) AS VARCHAR) AS last, \
         count(DISTINCT CASE WHEN timestamp >= now() - INTERVAL '{c} days' THEN date END) AS recent, \
         count(DISTINCT CASE WHEN timestamp < now() - INTERVAL '{c} days' \
               AND timestamp >= now() - INTERVAL '{c2} days' THEN date END) AS before \
         FROM {src} WHERE {w} AND {ident} AND {INTERACTION} GROUP BY distinct_id",
        c2 = 2 * c
    )
}

/// How long a user of [`users_sql`] has been quiet, and whether they
/// churned.
pub(crate) struct Life {
    pub idle: i64,
    pub gone: bool,
}

/// The user of a [`users_sql`] row, `today`, with the churn window `c`:
/// gone after more days than it without activity, or at once when they
/// `cancelled`.
pub(crate) fn life(
    r: &Map<String, Value>,
    today: NaiveDate,
    c: i64,
    cancelled: bool,
) -> Option<Life> {
    let last = text(r, "last").as_deref().and_then(day)?;
    let idle = (today - last).num_days();
    Some(Life {
        idle,
        gone: idle > c || cancelled,
    })
}

/// The first day the Kaplan–Meier curve of `lives` falls under one half.
fn median_days(lives: &[(i64, bool)]) -> Option<i64> {
    let fine: Vec<i64> = (0..=90).collect();
    survival(lives, &fine)
        .into_iter()
        .find(|(_, s)| *s < 0.5)
        .map(|(d, _)| d)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    #[test]
    fn early_adopters_who_stay_rank_their_feature_first() {
        // 40 users seen for long enough, half of them gone. Those who took
        // `share` early stayed; half of the others took `edit` early.
        let l = lift(
            &[
                ("edit".into(), 20, 10),
                ("share".into(), 20, 0),
                ("home".into(), 40, 20),
            ],
            (40, 20),
        );
        assert!(l.iter().all(|x| x.feature != "home"), "nobody to compare");
        assert_eq!(l[0].feature, "share");
        assert_eq!((l[0].adopters, l[0].non_adopters), (20, 20));
        assert!((l[0].churn_non - 1.0).abs() < 1e-9 && l[0].churn_adopters < 1e-9);
        let edit = l.iter().find(|x| x.feature == "edit").unwrap_or(&l[0]);
        assert!(
            (edit.churn_non - edit.churn_adopters).abs() < 1e-9,
            "no lift for edit"
        );
        let r = ChurnReport {
            lift: l,
            friction: vec![
                ("Rage clicks".into(), 0.4, 0.1),
                ("Errors".into(), 0.1, 0.1),
                (INTERRUPTED_KIND.into(), 0.9, 0.0),
            ],
            last_place: vec![("billing".into(), 3, 0.15, 0.05)],
            by_release: vec![("v2".into(), 4, 0.75)],
            ..ChurnReport::default()
        };
        // Every comparison is kept, however small (D-217), but the
        // requests the visitor stopped.
        let all = comparisons(&r, (20, 20), (20, 20), (40, 20));
        assert_eq!(all.len(), 6, "{all:?}");
        assert_eq!((all[0].kind, all[0].subject.as_str()), ("feature", "share"));
        assert_eq!((all[0].a.n, all[0].b.n), (20, 20));
        assert!(all[0].difference.is_some_and(|d| (d - 1.0).abs() < 1e-9));
        assert_eq!(
            (all[1].kind, all[1].subject.as_str()),
            ("friction", "Rage clicks")
        );
        let v2 = all.iter().find(|c| c.subject == "v2").expect("v2");
        // 3 of the 4 who arrived on it left, 17 of the 36 others.
        assert_eq!((v2.a.n, v2.b.n), (4, 36));
        assert!((v2.b.value - 17.0 / 36.0).abs() < 1e-9, "{v2:?}");
        assert!(v2.interval.is_some_and(|(lo, hi)| lo < 0.0 && hi > 0.5));
    }

    #[test]
    fn a_limit_nobody_can_meet_is_refused() {
        let idle = |d| Quiet {
            idle_days: Some(d),
            min_drop: None,
        };
        assert!(idle(8).check().is_ok() && idle(-1).check().is_err());
    }

    #[test]
    fn kaplan_meier_counts_recent_users_correctly() {
        // Two churned at day 5 and 10; two still active (censored) at day 3 and 20.
        let lives = [(5, true), (10, true), (3, false), (20, false)];
        let s = survival(&lives, &[0, 4, 5, 10, 30]);
        assert_eq!(s[0], (0, 1.0));
        assert!((s[1].1 - 1.0).abs() < 1e-9);
        // At day 5: 3 at risk (3 is censored before), 1 dies → 2/3.
        assert!((s[2].1 - 2.0 / 3.0).abs() < 1e-9);
        // At day 10: 2 at risk, 1 dies → 2/3 × 1/2.
        assert!((s[3].1 - 1.0 / 3.0).abs() < 1e-9);
        assert!((s[4].1 - 1.0 / 3.0).abs() < 1e-9);
        assert_eq!(survival(&[], &[7]), vec![(7, 1.0)]);
    }

    /// An app of 20 days knows nothing of the day 30.
    #[test]
    fn the_curve_stops_with_the_longest_time_followed() {
        // Gone after 5 days, or last seen 3 days ago, 17 days after the first.
        let of = [followed(5, 15, true), followed(17, 3, false)];
        assert_eq!(of, [5, 20]);
        let lives = [(5, true), (17, false)];
        let days = |end| {
            let c = curve(&lives, end);
            c.into_iter().map(|p| p.0).collect::<Vec<_>>()
        };
        assert_eq!(days(Some(20)), [0, 1, 2, 3, 7, 14, 20]);
        assert_eq!(days(Some(7)), [0, 1, 2, 3, 7], "no day twice");
        assert_eq!(days(Some(0)), [0]);
        assert!(days(None).is_empty());
        assert_eq!(curve(&lives, Some(20)).last(), Some(&(20, 0.5)));
    }
}
