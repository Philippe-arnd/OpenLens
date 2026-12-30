//! The day an older release took over from a newer one (#1380): what the
//! timeline shows of a rollback.

use std::collections::BTreeMap;

use super::{Daily, Releases, State};

/// A release that was rolled back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rollback {
    /// The release that was rolled back.
    pub release: String,
    /// The older one that took over.
    pub back_to: String,
    /// The first day most people were on the older one again
    /// (`YYYY-MM-DD`, in the zone the releases were read in).
    pub day: String,
}

/// The release with more than half of the visitors of each day that has one,
/// the oldest day first.
fn holders(daily: &[Daily]) -> Vec<(&str, &str)> {
    let mut days: BTreeMap<&str, Vec<&Daily>> = BTreeMap::new();
    for d in daily {
        days.entry(&d.day).or_default().push(d);
    }
    days.into_iter()
        .filter_map(|(day, all)| {
            let total: i64 = all.iter().map(|d| d.visitors).sum();
            let most = all.into_iter().find(|d| d.visitors * 2 > total)?;
            Some((day, most.release.as_str()))
        })
        .collect()
}

/// The rollbacks of `environment` in `r`: its releases whose state is rolled
/// back, with the day an older one took over. One that no day of the traffic
/// shows is left out.
#[must_use]
pub fn rollbacks(r: &Releases, environment: &str) -> Vec<Rollback> {
    let ours: Vec<_> = r
        .releases
        .iter()
        .filter(|x| x.environment == environment)
        .collect();
    let daily = r.daily.get(environment).map(Vec::as_slice);
    let holders = holders(daily.unwrap_or_default());
    // The newest release is listed first.
    let place = |name: &str| ours.iter().position(|x| x.release == name);
    ours.iter()
        .enumerate()
        .filter(|(_, x)| x.state == State::RolledBack)
        .filter_map(|(at, x)| {
            let last = holders.iter().rposition(|(_, h)| *h == x.release)?;
            let (day, older) = holders
                .iter()
                .skip(last + 1)
                .find(|(_, h)| place(h).is_some_and(|other| other > at))?;
            Some(Rollback {
                release: x.release.clone(),
                back_to: (*older).to_owned(),
                day: (*day).to_owned(),
            })
        })
        .collect()
}
