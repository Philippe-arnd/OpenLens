//! How long before the disk budget is used up (#1413): the pace of the
//! last measured days, carried on. A measure, never an alert (D-421).

use chrono::NaiveDate;
use openlens_meta::SelfUsageDay;
use serde::Serialize;

/// Measured days the pace is read from, at most.
pub const PACE_DAYS: usize = 28;

/// The room left on the disk, and for how long at the pace measured.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Room {
    /// Bytes under the data directory now.
    pub used_bytes: Option<u64>,
    /// What OpenLens may use in all.
    pub budget_bytes: Option<u64>,
    /// Bytes more a day: the median of the changes between two measured
    /// days. Zero or less when the data does not grow.
    pub bytes_per_day: Option<i64>,
    /// Measured days the pace is read from.
    pub days_measured: usize,
    /// Whole days before the budget is used up; 0 when it is already.
    pub days_left: Option<u64>,
    /// Why there is no number of days.
    pub reason: Option<String>,
}

/// The room left. `history` has one row a day, oldest first; `unknown` says
/// why the disk or its budget could not be read, when it could not.
#[must_use]
pub fn room(
    used: Option<u64>,
    budget: Option<u64>,
    history: &[SelfUsageDay],
    unknown: &str,
) -> Room {
    let (pace, days_measured) = pace(history);
    let base = Room {
        used_bytes: used,
        budget_bytes: budget,
        bytes_per_day: pace,
        days_measured,
        days_left: None,
        reason: None,
    };
    let because = |why: &str| Some(why.to_owned());
    let (Some(used), Some(budget)) = (used, budget) else {
        return Room {
            reason: because(unknown),
            ..base
        };
    };
    if used >= budget {
        return Room {
            days_left: Some(0),
            ..base
        };
    }
    match pace.map(u64::try_from) {
        None => Room {
            reason: because("the disk was measured on fewer than 2 days"),
            ..base
        },
        Some(Err(_) | Ok(0)) => Room {
            reason: because("the data is not growing"),
            ..base
        },
        Some(Ok(more)) => Room {
            days_left: Some((budget - used) / more),
            ..base
        },
    }
}

/// The median of the daily changes over the last [`PACE_DAYS`] measured
/// days, and how many days were measured. A change over several days, some
/// of them not measured, is divided by them.
fn pace(history: &[SelfUsageDay]) -> (Option<i64>, usize) {
    let measured: Vec<(NaiveDate, i64)> = history
        .iter()
        .filter_map(|d| Some((d.day.parse().ok()?, d.data_bytes?)))
        .collect();
    let last = &measured[measured.len().saturating_sub(PACE_DAYS)..];
    let mut changes: Vec<f64> = last
        .windows(2)
        .filter_map(|w| {
            let [(from, before), (to, after)] = w else {
                return None;
            };
            let days = to.signed_duration_since(*from).num_days();
            (days > 0).then(|| after.saturating_sub(*before) as f64 / days as f64)
        })
        .collect();
    changes.sort_by(f64::total_cmp);
    let mid = changes.len() / 2;
    let median = match changes.get(mid) {
        None => None,
        Some(high) if changes.len() % 2 == 1 => Some(*high),
        Some(high) => mid
            .checked_sub(1)
            .and_then(|i| changes.get(i))
            .map(|low| low.midpoint(*high)),
    };
    (median.map(|m| m.round() as i64), last.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: NaiveDate = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();

    /// One row per `(day, bytes)`, the days counted from [`START`].
    fn history(rows: &[(u64, Option<i64>)]) -> Vec<SelfUsageDay> {
        rows.iter()
            .map(|(day, data_bytes)| SelfUsageDay {
                day: (START + chrono::Days::new(*day)).to_string(),
                samples: 1,
                rss_min_bytes: None,
                rss_mean_bytes: None,
                rss_max_bytes: None,
                data_bytes: *data_bytes,
                restarts: 0,
            })
            .collect()
    }

    /// `days` days that each add `step`.
    fn steady(days: u64, step: i64) -> Vec<(u64, Option<i64>)> {
        (0..days)
            .map(|d| (d, Some(1_000 + step * i64::try_from(d).unwrap())))
            .collect()
    }

    fn left(rows: &[(u64, Option<i64>)]) -> Room {
        room(Some(2_000), Some(3_000), &history(rows), "no disk")
    }

    #[test]
    fn the_days_left_are_the_room_at_the_pace_of_the_days() {
        let r = left(&steady(10, 100));
        assert_eq!((r.bytes_per_day, r.days_measured), (Some(100), 10));
        assert_eq!((r.days_left, r.reason), (Some(10), None));
    }

    #[test]
    fn one_large_change_does_not_move_the_answer() {
        let usual = left(&steady(10, 100));
        // A backup that stays, and an upgrade copy that goes the next day.
        let mut backup = steady(10, 100);
        for row in &mut backup[5..] {
            row.1 = row.1.map(|b| b + 1_000_000);
        }
        let mut copy = steady(10, 100);
        copy[5].1 = copy[5].1.map(|b| b + 1_000_000);
        assert_eq!(left(&backup), usual);
        assert_eq!(left(&copy), usual);
    }

    #[test]
    fn a_day_that_was_not_measured_is_not_a_day_without_growth() {
        let mut rows = steady(9, 100);
        for d in [1, 2, 4, 5, 7] {
            rows[d].1 = None;
        }
        rows.remove(4);
        let r = left(&rows);
        assert_eq!((r.bytes_per_day, r.days_measured), (Some(100), 4));
    }

    #[test]
    fn only_the_last_measured_days_count() {
        // Fast at first, then slow for as long as the pace is read.
        let slow = u64::try_from(PACE_DAYS).unwrap();
        let mut rows: Vec<_> = (0..60)
            .map(|d| (d, Some(i64::try_from(d).unwrap() * 900)))
            .collect();
        rows.extend((0..slow).map(|d| (60 + d, Some(60_000 + i64::try_from(d).unwrap() * 10))));
        let r = left(&rows);
        assert_eq!((r.bytes_per_day, r.days_measured), (Some(10), PACE_DAYS));
    }

    #[test]
    fn without_a_number_the_reason_is_said() {
        for rows in [&[][..], &[(0, Some(5))], &[(0, Some(5)), (1, None)]] {
            let r = left(rows);
            assert!(r.days_left.is_none() && r.bytes_per_day.is_none());
            assert!(r.reason.is_some_and(|w| w.contains("fewer than 2 days")));
        }
        for step in [0, -100] {
            let r = left(&steady(5, step));
            assert_eq!((r.days_left, r.bytes_per_day), (None, Some(step)));
            assert!(r.reason.is_some_and(|w| w.contains("not growing")));
        }
        let rows = history(&steady(5, 100));
        for (used, budget) in [(None, Some(1)), (Some(1), None), (None, None)] {
            let r = room(used, budget, &rows, "no disk");
            assert_eq!((r.days_left, r.reason.as_deref()), (None, Some("no disk")));
        }
    }

    #[test]
    fn over_the_budget_there_is_no_day_left() {
        for used in [3_000, 4_000] {
            for rows in [steady(5, 100), steady(5, -1), Vec::new()] {
                let r = room(Some(used), Some(3_000), &history(&rows), "");
                assert_eq!((r.days_left, r.reason), (Some(0), None));
            }
        }
    }
}
