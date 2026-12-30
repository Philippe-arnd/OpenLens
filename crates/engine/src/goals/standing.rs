//! How a value stands against a number the owner chose (D-376): a goal's
//! target, or what somebody expected of a change. Every page takes its
//! colour from [`standing`], and none writes its own rule.
//!
//! It compares, and judges nothing (D-200, D-253): the target is the
//! owner's. A share counts once its 95% range leaves the target out. A count
//! is exact, so its value decides. An average, a percentile or an amount has
//! no range here, so nothing is said of it.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::{Goal, Weekly, kpi_info, retention_newest};
use crate::ranges::Range;
use crate::{Aside, Board, FullBoard};

/// How a value stands against a target.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// Nothing to say: no value, or no range for a value that is not exact.
    #[default]
    None,
    /// On the side of the target that the owner wants.
    Better,
    /// The 95% range contains the target: too close to call.
    Close,
    /// On the other side.
    Worse,
}

impl Standing {
    /// Its key, as the API writes it.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Better => "better",
            Self::Close => "close",
            Self::Worse => "worse",
        }
    }

    /// Plain words; empty when there is nothing to say.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Better => "better than the goal",
            Self::Close => "too close to call",
            Self::Worse => "worse than the goal",
        }
    }
}

/// How sure a value is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spread {
    /// Its range is not known: an average, a percentile, an amount.
    #[default]
    Unknown,
    /// Everything was counted: a number of people.
    Exact,
    /// Its 95% range.
    Range(Range),
}

impl Spread {
    /// The 95% range, when there is one.
    #[must_use]
    pub fn range(self) -> Option<Range> {
        match self {
            Self::Range(r) => Some(r),
            Self::Unknown | Self::Exact => None,
        }
    }
}

/// What a KPI's value is made from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Behind {
    /// How sure it is.
    pub spread: Spread,
    /// What a share is out of; none when it is not a share, or not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<i64>,
}

impl Behind {
    /// Of a number of people.
    pub(super) const EXACT: Self = Self {
        spread: Spread::Exact,
        n: None,
    };

    /// Of the share of visits that did well.
    pub(super) fn visits(v: &crate::performance::Visits) -> Self {
        Self::share(v.share_range, v.visits)
    }

    /// Of a share out of `n`, with its 95% range.
    fn share(range: Option<Range>, n: i64) -> Self {
        range.map_or_else(Self::default, |r| Self {
            spread: Spread::Range(r),
            n: Some(n),
        })
    }
}

/// Whether `value` is at `target` or past it, in the direction wanted.
#[must_use]
pub fn reached(value: f64, target: f64, up: bool) -> bool {
    if up { value >= target } else { value <= target }
}

/// What a goal wants, in words: `8% or less`, `120 or more`.
#[must_use]
pub fn wanted(target: f64, up: bool, share: bool) -> String {
    let target = if share {
        crate::shares::limit(target)
    } else {
        let two = format!("{target:.2}");
        two.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    format!("{target} or {}", if up { "more" } else { "less" })
}

/// How `value` stands against `target`, where higher is better with `up`.
/// A target at one end of the range is inside it.
#[must_use]
pub fn standing(value: Option<f64>, spread: Spread, target: f64, up: bool) -> Standing {
    let Some(v) = value.filter(|v| v.is_finite()) else {
        return Standing::None;
    };
    let better = match spread {
        Spread::Unknown => return Standing::None,
        Spread::Exact => reached(v, target, up),
        Spread::Range(r) if r.low <= target && target <= r.high => return Standing::Close,
        Spread::Range(r) => (r.low > target) == up,
    };
    if better {
        Standing::Better
    } else {
        Standing::Worse
    }
}

/// The goal that gives `kpi` its colour: the open one with the nearest
/// deadline, else the last one that ended.
#[must_use]
pub fn goal_of<'a>(goals: &'a [Goal], kpi: &str, today: NaiveDate) -> Option<&'a Goal> {
    let today = today.format("%Y-%m-%d").to_string();
    // A goal in releases runs until they are out, whatever the day reckoned.
    let runs = |g: &Goal| g.open() && (g.releases.is_some() || g.deadline >= today);
    let of_kpi = || goals.iter().filter(move |g| g.kpi == kpi);
    of_kpi()
        .filter(|g| runs(g))
        .min_by(|a, b| a.deadline.cmp(&b.deadline))
        .or_else(|| of_kpi().max_by(|a, b| a.deadline.cmp(&b.deadline)))
}

/// The value of `kpi` on the home part of the board, or on its blocks read
/// `aside`; none for a KPI that is on neither.
pub(super) fn home_value(b: &Board, aside: Option<&Aside>, kpi: &str) -> Option<f64> {
    match kpi {
        "error_rate" => Some(b.sessions.error_rate),
        "bounce_rate" => Some(b.sessions.bounce_rate),
        "avg_secs" => Some(b.sessions.avg_secs),
        // Task completion (D-165) only: a map without success events has
        // no task started, and its share of sessions is not this KPI.
        "task_completion" => b
            .sessions
            .value
            .rate
            .filter(|_| b.sessions.value.completion),
        "stickiness" => Some(b.users.stickiness),
        "dau" => Some(b.users.dau as f64),
        "mau" => Some(b.users.mau as f64),
        "churn" => b.churn.as_ref()?.churn_rate,
        // Over the days that the board shows. A board with fixed windows has
        // others than Home, and a goal is on those of Home (D-388).
        "performance" => {
            b.window.as_ref()?;
            b.performance.as_ref()?.now.share
        }
        "active_people" => Some(b.window.as_ref()?.current.users as f64),
        "paid_conversion" => aside?
            .plans
            .as_ref()
            .and_then(|p| p.conversion.as_ref())
            .map(crate::plans::Conversion::rate),
        "signup_rate" => super::signup_rate(aside?),
        "lcp_p75" | "inp_p75" | "cls_p75" => {
            let name = kpi.get(..3).unwrap_or("").to_uppercase();
            b.vitals.iter().find(|v| v.name == name).map(|v| v.p75)
        }
        k => feature(b, k)?.success_rate,
    }
}

/// The feature that the KPI `success:<feature>` is about.
fn feature<'a>(b: &'a Board, kpi: &str) -> Option<&'a crate::FeatureUse> {
    let key = kpi.strip_prefix("success:")?;
    b.features.iter().find(|x| x.key == key)
}

/// What [`home_value`] is made from.
pub(super) fn home_behind(b: &Board, aside: Option<&Aside>, kpi: &str) -> Behind {
    let s = &b.sessions;
    match kpi {
        "dau" | "mau" | "active_people" => Behind::EXACT,
        "churn" => b.churn.as_ref().map_or_else(Behind::default, |c| {
            Behind::share(c.churn_rate_range, c.active_at_start)
        }),
        "performance" => b
            .performance
            .as_ref()
            .map_or_else(Behind::default, |p| Behind::visits(&p.now)),
        "error_rate" => Behind::share(s.error_rate_range, s.count),
        "bounce_rate" => Behind::share(s.bounce_rate_range, s.count),
        "task_completion" => Behind::share(s.value.rate_range, s.value.started),
        "stickiness" => Behind {
            spread: b
                .users
                .stickiness_range
                .map_or(Spread::Unknown, Spread::Range),
            n: None,
        },
        "paid_conversion" => aside
            .and_then(|a| a.plans.as_ref())
            .and_then(|p| p.conversion.as_ref())
            .map_or_else(Behind::default, |c| {
                Behind::share(Range::of(c.converted, c.free_users), c.free_users)
            }),
        "signup_rate" => aside
            .and_then(|a| a.lifecycle.as_ref())
            .and_then(|l| l.total.visitor_rate.as_ref())
            .map_or_else(Behind::default, |r| {
                let n = r.visitors + r.linked_accounts;
                Behind::share(Range::of(r.linked_accounts, n), n)
            }),
        k => feature(b, k)
            .and_then(|f| Some((f.success_rate?, f.success_of)))
            .map_or_else(Behind::default, |(rate, n)| {
                Behind::share(Range::of_share(rate, n), n)
            }),
    }
}

/// What the value of [`super::kpi_values_with`] is made from. A value that
/// comes from the last week of a series has no known total, so no range.
#[must_use]
pub fn behind(b: &FullBoard, w: &Weekly, kpi: &str) -> Behind {
    if let Some(found) = super::home::behind(b, w, kpi) {
        return found;
    }
    let aside = Some(&b.aside);
    if home_value(b, aside, kpi).is_some() {
        return home_behind(b, aside, kpi);
    }
    let counted = if kpi == "weekly_retention" {
        retention_newest(b)
    } else if let Some(f) = kpi.strip_prefix("feature_adoption:") {
        w.adoption_now.get(f).map(|share| (*share, w.adoption_of))
    } else {
        crate::not_great::now(&w.not_great, kpi)
    };
    counted.map_or_else(Behind::default, |(share, n)| {
        Behind::share(Range::of_share(share, n), n)
    })
}

/// A measure of the board against its goal.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GoalStanding {
    /// KPI key.
    pub kpi: String,
    /// KPI label.
    pub label: String,
    /// The goal's id.
    pub goal: String,
    /// The value on the board.
    pub value: f64,
    /// Its 95% range; none for a count, and for what has no range.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<Range>,
    /// The goal's target.
    pub target: f64,
    /// Higher is better.
    pub higher_is_better: bool,
    /// The goal's last day (YYYY-MM-DD).
    pub deadline: String,
    /// How the value stands against the target.
    pub standing: Standing,
}

/// The measures of `b`, and of its blocks read `aside`, that have a goal
/// among `goals`, each against the one [`goal_of`] gives. The value is the
/// one on the board, over its window.
#[must_use]
pub fn standings(
    b: &Board,
    aside: Option<&Aside>,
    goals: &[Goal],
    today: NaiveDate,
) -> Vec<GoalStanding> {
    let kpis: std::collections::BTreeSet<&str> = goals.iter().map(|g| g.kpi.as_str()).collect();
    kpis.into_iter()
        .filter_map(|kpi| {
            let (goal, value) = (goal_of(goals, kpi, today)?, home_value(b, aside, kpi)?);
            let spread = home_behind(b, aside, kpi).spread;
            Some(GoalStanding {
                kpi: kpi.to_owned(),
                label: kpi_info(kpi).0,
                goal: goal.id.clone(),
                value,
                range: spread.range(),
                target: goal.target,
                higher_is_better: goal.up,
                deadline: goal.deadline.clone(),
                standing: standing(Some(value), spread, goal.target, goal.up),
            })
        })
        .collect()
}

impl Board {
    /// The measure `kpi` against its goal; none without a goal on it.
    #[must_use]
    pub fn against_goal(&self, kpi: &str) -> Option<&GoalStanding> {
        self.goal_standings.iter().find(|g| g.kpi == kpi)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(k: i64, n: i64) -> (Option<f64>, Spread) {
        let range = Range::of(k, n).unwrap();
        (Some(k as f64 / n as f64), Spread::Range(range))
    }

    /// Moving the value across the target turns worse into better, for a
    /// goal in either direction, and never through a jump: a range that
    /// holds the target is too close to call.
    #[test]
    fn a_share_crosses_its_target_through_too_close() {
        for up in [true, false] {
            let mut seen: Vec<Standing> = (0..=200)
                .map(|k| {
                    let (v, spread) = share(k, 200);
                    let got = standing(v, spread, 0.4, up);
                    let r = spread.range().unwrap();
                    assert_eq!(got == Standing::Close, r.low <= 0.4 && 0.4 <= r.high);
                    got
                })
                .collect();
            seen.dedup();
            let mut want = [Standing::Worse, Standing::Close, Standing::Better];
            if !up {
                want.reverse();
            }
            assert_eq!(seen, want, "higher is better: {up}");
        }
    }

    #[test]
    fn a_target_at_one_end_of_the_range_is_inside_it() {
        let (v, spread) = share(30, 100);
        let r = spread.range().unwrap();
        for up in [true, false] {
            assert_eq!(standing(v, spread, r.low, up), Standing::Close);
            assert_eq!(standing(v, spread, r.high, up), Standing::Close);
        }
    }

    /// A count is exact; an average or a percentile is not, and nothing is
    /// said of it, nor of a measure without a value.
    #[test]
    fn only_a_count_is_read_without_a_range() {
        assert_eq!(
            standing(Some(12.0), Spread::Exact, 10.0, true),
            Standing::Better
        );
        assert_eq!(
            standing(Some(12.0), Spread::Exact, 10.0, false),
            Standing::Worse
        );
        assert_eq!(
            standing(Some(12.0), Spread::Unknown, 10.0, true),
            Standing::None
        );
        assert_eq!(standing(None, Spread::Exact, 10.0, true), Standing::None);
    }

    #[test]
    fn a_target_says_the_way_it_goes() {
        assert_eq!(wanted(0.08, false, true), "8% or less");
        assert_eq!(wanted(0.925, true, true), "92.5% or more");
        assert_eq!(wanted(120.0, true, false), "120 or more");
        assert_eq!(wanted(0.1, false, false), "0.1 or less");
    }

    fn goal(id: &str, kpi: &str, deadline: &str) -> Goal {
        serde_json::from_value(serde_json::json!({
            "id": id, "kpi": kpi, "target": 0.03, "up": false, "deadline": deadline,
            "baseline": 0.1, "created": "2026-01-01",
        }))
        .unwrap()
    }

    #[test]
    fn the_nearest_open_goal_gives_the_colour_then_the_last_ended() {
        let today = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
        let mut all = vec![
            goal("old", "error_rate", "2026-02-01"),
            goal("ended", "error_rate", "2026-05-31"),
        ];
        let id = |all: &[Goal]| goal_of(all, "error_rate", today).map(|g| g.id.clone());
        assert_eq!(id(&all).as_deref(), Some("ended"));
        all.push(goal("far", "error_rate", "2026-12-01"));
        all.push(goal("near", "error_rate", "2026-06-01"));
        assert_eq!(id(&all).as_deref(), Some("near"));
        assert!(goal_of(&all, "bounce_rate", today).is_none());
    }

    /// A measure without a goal says nothing, and the answer carries no
    /// verdict.
    #[test]
    fn the_board_says_how_its_measures_stand() {
        let today = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
        let mut b = Board::default();
        b.sessions.count = 1_000;
        b.sessions.error_rate = 0.2;
        b.sessions.error_rate_range = Range::of(200, 1_000);
        assert!(standings(&b, None, &[], today).is_empty());
        b.goal_standings = standings(&b, None, &[goal("g", "error_rate", "2026-12-01")], today);
        let of = |kpi| b.against_goal(kpi).map(|g| g.standing);
        assert_eq!(of("error_rate"), Some(Standing::Worse));
        assert_eq!(of("bounce_rate"), None);
        let json = serde_json::to_string(&b.goal_standings).unwrap();
        assert!(json.contains("\"standing\":\"worse\""), "{json}");
        assert!(!json.contains("good") && !json.contains("bad"), "{json}");
    }
}
