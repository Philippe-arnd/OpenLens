//! The days of a replay (#1375, D-401): the worst value of each day for the
//! rule's condition, to draw beside its limit.
//!
//! A day here is a day of the rule's zone, and a window counts for the day
//! it ends in: one that ends at midnight is of the day that is over. A day
//! on which nothing was judged has no point, never one at zero.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use serde::Serialize;

use super::pass::{Check, Outcome};
use super::{Condition, Rule};

/// The worst value of one day.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Point {
    /// The day, in the rule's zone (`2026-03-28`).
    pub day: String,
    /// The value: a change in percent for a rule that compares, minutes for
    /// a silence, else in the unit of the rule's value.
    pub value: f64,
}

/// The limit of `rule`, in the unit of its points: a fall is under zero.
pub(crate) fn limit(rule: &Rule) -> Option<f64> {
    match rule.condition {
        Condition::Nothing => Some(f64::from(rule.window_minutes)),
        Condition::Falls => rule.value.map(|v| -v),
        _ => rule.value,
    }
}

/// The value `c` was judged on; none without a verdict.
pub(crate) fn judged(rule: &Rule, c: &Check) -> Option<f64> {
    if rule.condition.compares() {
        return c.change;
    }
    match c.outcome {
        Outcome::Ok => c.value,
        // A budget already spent has no figure: no day is left of it.
        Outcome::Firing => Some(c.value.unwrap_or(0.0)),
        _ => None,
    }
}

/// The worst value of each day, as a replay sees them.
pub(crate) struct Worst {
    tz: chrono_tz::Tz,
    /// The lowest value is the worst one.
    lowest: bool,
    days: BTreeMap<NaiveDate, f64>,
}

impl Worst {
    pub(crate) fn new(rule: &Rule, tz: chrono_tz::Tz) -> Self {
        Self {
            tz,
            lowest: matches!(rule.condition, Condition::Below | Condition::Falls),
            days: BTreeMap::new(),
        }
    }

    /// The zone of the days.
    pub(crate) fn tz(&self) -> chrono_tz::Tz {
        self.tz
    }

    /// When the day that `t` is in ends.
    pub(crate) fn day_end(&self, t: DateTime<Utc>) -> DateTime<Utc> {
        let next = t.with_timezone(&self.tz).date_naive() + Duration::days(1);
        super::hours::instant(self.tz, next.and_time(NaiveTime::MIN), false)
    }

    /// The value was `v` at `t`.
    pub(crate) fn see(&mut self, t: DateTime<Utc>, v: f64) {
        let lowest = self.lowest;
        let before = t - Duration::seconds(1);
        let day = before.with_timezone(&self.tz).date_naive();
        self.days
            .entry(day)
            .and_modify(|w| *w = if lowest { w.min(v) } else { w.max(v) })
            .or_insert(v);
    }

    /// The last `most` days with a value, the oldest first.
    pub(crate) fn points(self, most: usize) -> Vec<Point> {
        let cut = self.days.len().saturating_sub(most);
        self.days
            .into_iter()
            .skip(cut)
            .map(|(day, value)| Point {
                day: day.to_string(),
                value,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn worst(condition: Condition) -> Worst {
        let rule = Rule {
            condition,
            ..Rule::default()
        };
        Worst::new(&rule, chrono_tz::Europe::Paris)
    }

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn a_window_counts_for_the_local_day_it_ends_in() {
        let mut w = worst(Condition::Above);
        // Midnight in Paris: the day before is over.
        w.see(at("2026-01-10T23:00:00Z"), 1.0);
        w.see(at("2026-01-10T23:05:00Z"), 2.0);
        let days: Vec<String> = w.points(28).into_iter().map(|p| p.day).collect();
        assert_eq!(days, ["2026-01-10", "2026-01-11"]);
    }

    #[test]
    fn the_worst_value_is_the_one_nearest_to_the_warning() {
        for (condition, value) in [
            (Condition::Above, 9.0),
            (Condition::Rises, 9.0),
            (Condition::Below, -4.0),
            (Condition::Falls, -4.0),
        ] {
            let mut w = worst(condition);
            for v in [3.0, 9.0, -4.0] {
                w.see(at("2026-01-10T12:00:00Z"), v);
            }
            assert_eq!(w.points(28)[0].value, value, "{condition:?}");
        }
    }

    #[test]
    fn the_oldest_days_go_first_and_a_change_of_clocks_loses_none() {
        let mut w = worst(Condition::Above);
        let mut t = at("2026-03-20T12:00:00Z");
        for _ in 0..30 {
            let end = w.day_end(t);
            assert!(end > t && end - t <= Duration::hours(25));
            w.see(end, 1.0);
            t = end;
        }
        let p = w.points(28);
        assert_eq!(p.len(), 28);
        assert_eq!((&*p[0].day, &*p[27].day), ("2026-03-22", "2026-04-18"));
    }
}
