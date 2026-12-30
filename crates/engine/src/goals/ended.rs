//! What a goal keeps once its time is over (D-381).

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::{Behind, Goal, Status};

/// Days of releases that are read: a goal counted in releases from an
/// earlier day may have some that nobody counts, so its deadline stands.
pub const RELEASE_DAYS: i64 = 89;

/// How a goal ended. Written once, and never again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Ended {
    /// Its last day (YYYY-MM-DD).
    pub day: String,
    /// The value of that day; none when it could not be read.
    pub value: Option<f64>,
    /// How sure that value is, and what a share is out of (D-376).
    #[serde(default)]
    pub behind: Behind,
    /// At the target or past it; none without a value.
    pub reached: Option<bool>,
}

impl Ended {
    /// Its status, with the words of a goal that runs (D-216).
    #[must_use]
    pub fn status(&self) -> Status {
        match self.reached {
            Some(true) => Status::Reached,
            Some(false) => Status::Missed,
            None => Status::NotMeasured,
        }
    }
}

fn day(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..10).unwrap_or(s), "%Y-%m-%d").ok()
}

impl Goal {
    /// It still runs: nobody wrote how it ended.
    #[must_use]
    pub fn open(&self) -> bool {
        self.ended.is_none()
    }

    /// Its last day: the deadline, or for a goal in releases the day the
    /// last of them went out, among the first-seen days `releases`. None
    /// when that is still to come, or when the releases could not be read.
    #[must_use]
    pub fn last_day(&self, releases: Option<&[NaiveDate]>, today: NaiveDate) -> Option<NaiveDate> {
        let deadline = day(&self.deadline);
        let Some(count) = self.releases else {
            return deadline;
        };
        let from = day(self.releases_from.as_deref().unwrap_or(&self.created))?;
        let mut out: Vec<NaiveDate> = releases?.iter().copied().filter(|d| *d > from).collect();
        out.sort_unstable();
        let last = usize::try_from(count).ok()?.checked_sub(1)?;
        out.get(last).copied().or_else(|| {
            let uncounted = (today - from).num_days() > RELEASE_DAYS;
            deadline.filter(|_| uncounted)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goal_in_releases_ends_with_the_last_of_them() {
        let d = |m, d| NaiveDate::from_ymd_opt(2026, m, d).unwrap();
        let mut g: Goal = serde_json::from_value(serde_json::json!({
            "id": "g", "kpi": "error_rate", "target": 0.03, "up": false,
            "deadline": "2026-06-20", "baseline": 0.1, "created": "2026-06-01", "releases": 2,
        }))
        .unwrap();
        let today = d(6, 25);
        // One before it was set, one after: the second is still to come,
        // even past the day that was reckoned.
        let one = [d(5, 28), d(6, 5)];
        assert_eq!(g.last_day(Some(&one), today), None);
        let two = [d(6, 24), d(6, 5), d(5, 28)];
        assert_eq!(g.last_day(Some(&two), today), Some(d(6, 24)));
        assert_eq!(g.last_day(None, today), None, "releases not read");
        // Counted from the day the number of releases changed.
        g.releases_from = Some("2026-06-10".into());
        assert_eq!(g.last_day(Some(&two), today), None);
        // Set too long ago to count them all: the day reckoned stands.
        assert_eq!(g.last_day(Some(&one), d(12, 1)), Some(d(6, 20)));
        g.releases = None;
        assert_eq!(g.last_day(None, today), Some(d(6, 20)));
    }
}
