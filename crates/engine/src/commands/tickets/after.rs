//! What the measure of a shipped change is since its release (D-386), read
//! once a day and stored with the ticket, so the history opens without
//! reading an event (`actions.history`).
//!
//! A share of sessions, tasks or answers is counted as `tickets.measure`
//! counts it, one closed day at a time, and each day is added once. Any
//! other measure cannot be added up from one day to the next: its last value
//! is kept, as the Goals page gives it.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use chrono::{Duration, NaiveDate, Utc};
use openlens_featuremap::FeatureMap;
use openlens_meta::{Meta, Project};
use serde::{Deserialize, Serialize};

use super::learning::edit;
use super::measure::shipped;
use super::plan::share_of;
use super::{Error, Ticket, read};
use crate::commands::actions::{self, Expected, Tracked};
use crate::commands::{Host, goals};
use crate::evidence::{self, Days, MAX_DAYS, OLDEST_DAYS, Scope};
use crate::ranges::Range;
use crate::{EngineError, Filters};

/// Tickets counted in one pass at most: the others wait for the next hour.
const READS: usize = 10;

/// What was found of a measure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Found {
    /// A share: how many had it, out of how many, over all the days.
    Counted {
        /// Sessions, tasks or answers that had it.
        count: i64,
        /// All of them.
        total: i64,
    },
    /// Any other measure: its value on the last day.
    Last {
        /// The value; none when there is nothing to make it from.
        value: Option<f64>,
        /// Its 95% range, when it has one.
        #[serde(default)]
        range: Option<Range>,
    },
}

/// The measure of a change since its release.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct After {
    /// The KPI read.
    pub metric: String,
    /// The first day: the one after the release.
    pub from: NaiveDate,
    /// The last day read.
    pub to: NaiveDate,
    /// What was read.
    #[serde(flatten)]
    pub found: Found,
    /// What the proposal expected, kept here since a proposal does not stay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<Expected>,
}

impl After {
    /// The value and its 95% range.
    #[must_use]
    pub fn now(&self) -> (Option<f64>, Option<Range>) {
        match self.found {
            Found::Counted { count, total } => (
                (total > 0).then_some(count as f64 / total as f64),
                Range::of(count, total),
            ),
            Found::Last { value, range } => (value, range),
        }
    }
}

/// The first day after the release that shipped `t`.
fn first_day(t: &Ticket) -> Option<NaiveDate> {
    shipped(t).1?.succ_opt()
}

/// What is stored of `t` for the release that shipped it: a ticket that
/// another release ships starts again.
pub(in crate::commands) fn known(t: &Ticket) -> Option<&After> {
    let first = first_day(t)?;
    t.after.as_ref().filter(|a| a.from == first)
}

/// The KPI that says what the change of `t` did, and what the proposal
/// expected of it: the one that was expected, else the ticket's own.
pub(in crate::commands) fn followed(
    t: &Ticket,
    proposed: Option<&Expected>,
) -> Option<(String, Option<Expected>)> {
    if let Some(a) = known(t) {
        return Some((a.metric.clone(), a.expected.clone()));
    }
    if let Some(e) = proposed {
        return Some((e.metric.clone(), Some(e.clone())));
    }
    // Tickets on tasks per session read completion (D-165).
    let own = match t.metric.as_deref()? {
        "tasks_per_session" => "task_completion",
        m => m,
    };
    Some((own.to_owned(), None))
}

/// The days to read for `t` until `closed`, the last closed day: 90 at most,
/// and none from the day somebody concluded on it.
fn window(t: &Ticket, closed: NaiveDate) -> Option<Days> {
    let from = first_day(t)?;
    let concluded = t
        .concluded
        .as_ref()
        .and_then(|c| c.at.as_deref()?.get(..10))
        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        .and_then(|d| d.pred_opt());
    let last = from + Duration::days(MAX_DAYS - 1);
    let to = closed.min(last).min(concluded.unwrap_or(last));
    (from <= to).then_some(Days { from, to })
}

/// How many days the value of a KPI that is no share of sessions covers: it
/// is about the change once they are all after the release.
fn covers(metric: &str) -> i64 {
    match metric {
        "dau" => 1,
        "mau" | "stickiness" => 30,
        _ => 7,
    }
}

/// A ticket whose stored numbers are behind.
struct Owed {
    ticket: Ticket,
    metric: String,
    expected: Option<Expected>,
    /// All its days until now.
    window: Days,
    /// Those not read yet.
    days: Days,
}

/// The tickets of `all` with a day to read (pure).
fn owed(all: &[Ticket], tracked: &[Tracked], closed: NaiveDate) -> Vec<Owed> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for t in all.iter().rev() {
        // The proposal stored is about the last ticket of an action.
        let last = seen.insert(t.fp.as_str());
        let proposed = tracked
            .iter()
            .find(|a| last && a.id == t.fp)
            .and_then(|a| a.proposed.as_ref()?.expected.as_ref());
        let (Some(window), Some((metric, expected))) = (window(t, closed), followed(t, proposed))
        else {
            continue;
        };
        let from = known(t).map_or(window.from, |a| a.to + Duration::days(1));
        if from > window.to {
            continue;
        }
        out.push(Owed {
            ticket: t.clone(),
            metric,
            expected,
            window,
            days: Days {
                from,
                to: window.to,
            },
        });
    }
    // The latest release first: one that can never be read keeps no other
    // from being read.
    out.sort_by_key(|o| Reverse(o.days.from));
    out
}

/// What `metric` counts over `days`, as `tickets.measure` does: how many had
/// it, out of how many; none for a KPI that is no such share.
async fn counted<H: Host>(
    host: &H,
    project: &str,
    map: Option<&FeatureMap>,
    metric: &str,
    days: Days,
) -> crate::Result<Option<(i64, i64)>> {
    let Some((measure, feature)) = share_of(metric) else {
        return Ok(None);
    };
    let f = Filters::default();
    let q = host.query().patient();
    let scope = Scope {
        q: &q,
        project,
        map,
        f: &f,
        measure,
        feature: feature.map(|k| map.and_then(|m| m.current_key(k)).unwrap_or(k)),
    };
    let units = evidence::units(&scope, days.from, "false", None)?;
    let side = format!("CASE WHEN {} THEN 1 END", days.holds("d"));
    let q = q.with_params(&f.params()?);
    let read = evidence::per_day(&q, project, &units, &side).await?;
    let sum = |of: fn(&evidence::DayCount) -> f64| read.iter().map(of).sum::<f64>() as i64;
    Ok(Some((sum(|d| d.k), sum(|d| d.n))))
}

/// Store `after` with `t`, unless something else was stored meanwhile: a day
/// is never added twice.
fn store(meta: &Meta, project: &str, t: &Ticket, after: After) -> Result<(), Error> {
    edit(meta, project, |all| {
        let same = |x: &&mut Ticket| {
            x.fp == t.fp
                && x.created == t.created
                && x.issue == t.issue
                && x.shipped_in == t.shipped_in
                && x.after == t.after
        };
        if let Some(x) = all.iter_mut().rfind(same) {
            x.after = Some(after);
        }
        Ok(())
    })
    .map_err(Error::Storage)
}

/// Read what the shipped tickets of `p` miss until the last closed day, a
/// few at a time: a schedule, not a command (the server's hourly job calls
/// it). It reads nothing for a ticket that is up to date, so a day is read
/// once, whatever the number of passes. It concludes nothing.
///
/// # Errors
/// The tickets cannot be read or stored, or the first of the reads that
/// failed: each is tried again at the next pass.
pub async fn results<H: Host>(host: &H, p: &Project) -> Result<(), Error> {
    let meta = host.meta();
    let closed = openlens_query::last_closed(Utc::now());
    let all = read(meta, &p.id)?;
    if !all.iter().any(|t| t.shipped_in.is_some()) {
        return Ok(());
    }
    let owed = owed(&all, &actions::read(meta, &p.id)?, closed);
    if owed.is_empty() {
        return Ok(());
    }
    let (shares, others): (Vec<Owed>, Vec<Owed>) = owed
        .into_iter()
        .partition(|o| share_of(&o.metric).is_some());
    let map = host.feature_map(&p.id).await;
    let map = map.as_ref().map(|(m, v)| (m, *v));
    let mut failed = None;
    let oldest = Utc::now().date_naive() - Duration::days(OLDEST_DAYS);
    let mut reads = 0;
    for o in shares.iter().filter(|o| o.window.from >= oldest) {
        if reads == READS {
            break;
        }
        let read = counted(host, &p.id, map.map(|m| m.0), &o.metric, o.days);
        let (k, n) = match Box::pin(read).await {
            Ok(Some(c)) => c,
            // The feature left the map, or lost its success event.
            Ok(None) | Err(EngineError::InvalidFilter(_)) => continue,
            Err(e) => {
                reads += 1;
                failed.get_or_insert(Error::Unavailable(e.to_string()));
                continue;
            }
        };
        reads += 1;
        let (count, total) = match known(&o.ticket).map(|a| &a.found) {
            Some(Found::Counted { count, total }) => (count + k, total + n),
            _ => (k, n),
        };
        store(
            meta,
            &p.id,
            &o.ticket,
            o.with(Found::Counted { count, total }),
        )?;
    }
    // The value now is about today: nothing is read for days that are over.
    let now: Vec<&Owed> = others
        .iter()
        .filter(|o| o.window.to == closed && o.window.count() >= covers(&o.metric))
        .collect();
    if !now.is_empty() {
        let kpis: BTreeSet<String> = now.iter().map(|o| o.metric.clone()).collect();
        let values = Box::pin(goals::values(host, &p.id, map, kpis)).await?;
        for o in now {
            let (value, range) = values.get(&o.metric).copied().unwrap_or_default();
            store(meta, &p.id, &o.ticket, o.with(Found::Last { value, range }))?;
        }
    }
    failed.map_or(Ok(()), Err)
}

impl Owed {
    /// What is stored once `found` was read.
    fn with(&self, found: Found) -> After {
        After {
            metric: self.metric.clone(),
            from: self.window.from,
            to: self.window.to,
            found,
            expected: self.expected.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn ticket(more: &serde_json::Value) -> Ticket {
        let mut t = serde_json::json!({"fp": "f", "kind": "error", "subject": "s",
            "title": "t", "metric": "error_rate", "created": "2026-11-01",
            "shipped_in": "v2|2026-11-10"});
        for (k, v) in more.as_object().unwrap() {
            t[k] = v.clone();
        }
        serde_json::from_value(t).unwrap()
    }

    #[test]
    fn the_days_start_after_the_release_and_end_at_90_or_at_the_conclusion() {
        let days = |t: &Ticket, closed: &str| {
            window(t, d(closed)).map(|w| (w.from.to_string(), w.to.to_string()))
        };
        let of = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        let t = ticket(&serde_json::json!({}));
        assert_eq!(days(&t, "2026-11-10"), None);
        assert_eq!(days(&t, "2026-11-11"), of("2026-11-11", "2026-11-11"));
        let long = window(&t, d("2027-11-11")).unwrap();
        assert_eq!(long.count(), MAX_DAYS);
        let concluded = |at: &str| {
            ticket(&serde_json::json!({"outcome": ["improved", "r"],
                "concluded": {"by": "agent", "at": at}}))
        };
        let t = concluded("2026-11-20T10:00:00+00:00");
        assert_eq!(days(&t, "2026-12-20"), of("2026-11-11", "2026-11-19"));
        let t = concluded("2026-11-11T10:00:00+00:00");
        assert_eq!(days(&t, "2026-12-20"), None);
        let open = ticket(&serde_json::json!({"shipped_in": null}));
        assert_eq!(days(&open, "2026-12-20"), None);
    }

    #[test]
    fn a_ticket_up_to_date_owes_nothing_and_a_new_release_starts_again() {
        let closed = d("2026-11-20");
        let after = |to: &str| {
            serde_json::json!({"metric": "error_rate", "from": "2026-11-11", "to": to,
                "count": 1, "total": 10})
        };
        let owes = |t: Ticket| {
            let all = owed(&[t], &[], closed);
            all.first().map(|o| o.days.from.to_string())
        };
        let t = |more| ticket(&more);
        assert_eq!(
            owes(t(serde_json::json!({"after": after("2026-11-20")}))),
            None
        );
        assert_eq!(
            owes(t(serde_json::json!({"after": after("2026-11-18")}))).as_deref(),
            Some("2026-11-19")
        );
        let again = serde_json::json!({"after": after("2026-11-20"),
            "shipped_in": "v3|2026-11-15"});
        assert_eq!(owes(t(again)).as_deref(), Some("2026-11-16"));
    }

    #[test]
    fn what_is_stored_reads_back() {
        let of = |found: Found| After {
            metric: "error_rate".into(),
            from: d("2026-11-11"),
            to: d("2026-11-12"),
            found,
            expected: None,
        };
        for a in [
            of(Found::Counted { count: 3, total: 9 }),
            of(Found::Last {
                value: Some(0.5),
                range: Range::of(1, 2),
            }),
            of(Found::Last {
                value: None,
                range: None,
            }),
        ] {
            let json = serde_json::to_string(&a).unwrap();
            assert_eq!(serde_json::from_str::<After>(&json).unwrap(), a, "{json}");
        }
        let none = of(Found::Counted { count: 0, total: 0 });
        assert_eq!(none.now(), (None, None));
    }
}
