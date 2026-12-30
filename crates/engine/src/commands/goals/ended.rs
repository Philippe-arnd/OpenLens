//! Goals whose time is over (D-381): the hourly pass writes the value of
//! their last day once, and they are kept apart from then on. They are not
//! measured again, and a missed one is still to be decided on.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use openlens_meta::Meta;

use super::hourly::{last_pass, measured, ranges};
use super::store::{GOALS, edit};
use super::{Error, Evaluated, GoalRow, Host, goal_row};
use crate::goals::{self, Behind, Ended, Goal, Status};

/// Ended goals a project keeps; the oldest leaves first.
pub(super) const KEPT: usize = 100;

/// A goal that ended, as it did: nothing of it is measured now.
pub(super) fn past_row(g: Goal, today: NaiveDate) -> GoalRow {
    let ended = g.ended.clone().unwrap_or_default();
    let st = ended.status();
    GoalRow {
        status: st.label().to_owned(),
        state: st,
        good: st == Status::Reached,
        bad: st == Status::Missed,
        projected: None,
        guards: Vec::new(),
        ..goal_row(g, today, &|_| (ended.value, Vec::new()), &|_| ended.behind)
    }
}

/// The days production's releases were first seen, when one of `rows` is
/// counted in releases; none when they could not be read.
async fn release_days<H: Host>(host: &H, p: &str, rows: &[GoalRow]) -> Option<Vec<NaiveDate>> {
    if rows.iter().all(|r| r.goal.releases.is_none()) {
        return None;
    }
    let all = crate::board_filters::releases_seen(host.query(), p)
        .await
        .ok()?;
    let day = |d: &str| NaiveDate::parse_from_str(d.get(..10)?, "%Y-%m-%d").ok();
    Some(all.iter().filter_map(|r| day(&r.first_seen)).collect())
}

/// What the pass before this one measured, and when.
#[derive(Default)]
pub(super) struct Before {
    day: String,
    values: BTreeMap<String, f64>,
    behind: BTreeMap<String, Behind>,
}

impl Before {
    pub(super) fn read(meta: &Meta, project: &str) -> Result<Self, Error> {
        let day = last_pass(meta, project)?["day"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let (rows, _) = measured(meta, project)?;
        Ok(Self {
            day,
            values: rows
                .into_iter()
                .filter_map(|(id, v, _)| Some((id, v?)))
                .collect(),
            behind: ranges(meta, project)?,
        })
    }
}

/// How the goal of `r` ended, when `last` was its last day (pure). The first
/// day after it, its value is the one just read; later, the one that the
/// last pass of that day left. Without either on that first day, nothing
/// yet: the next pass tries again. After it, the value is said not to be
/// read, rather than one of another day.
pub(super) fn how(
    r: &GoalRow,
    last: NaiveDate,
    today: NaiveDate,
    before: &Before,
) -> Option<Ended> {
    if last >= today {
        return None;
    }
    let day = last.format("%Y-%m-%d").to_string();
    let first = last.succ_opt() == Some(today);
    let left = || {
        let v = before
            .values
            .get(&r.goal.id)
            .filter(|_| before.day == day)?;
        let behind = before.behind.get(&r.goal.id).copied();
        Some((*v, behind.unwrap_or_default()))
    };
    let read = r.current.filter(|_| first).map(|v| (v, r.behind));
    let known = read.or_else(left);
    if known.is_none() && first {
        return None;
    }
    let (value, behind) = known.unzip();
    Some(Ended {
        day,
        value,
        behind: behind.unwrap_or_default(),
        reached: value.map(|v| goals::reached(v, r.goal.target, r.goal.up)),
    })
}

/// End the goals of `ev` whose time is over, and move them to its past
/// ones. One that a person changed meanwhile is left as it is.
///
/// # Errors
/// The goals, or what the last pass left, cannot be read or stored: the next
/// pass tries again.
pub(super) async fn close<H: Host>(host: &H, p: &str, ev: &mut Evaluated) -> Result<(), Error> {
    let today = chrono::Utc::now().date_naive();
    let days = release_days(host, p, &ev.rows).await;
    let over = |r: &GoalRow| r.goal.last_day(days.as_deref(), today);
    if !ev
        .rows
        .iter()
        .any(|r| over(r).is_some_and(|last| last < today))
    {
        return Ok(());
    }
    let before = Before::read(host.meta(), p)?;
    let ends: Vec<(Goal, Ended)> = ev
        .rows
        .iter()
        .filter_map(|r| Some((r.goal.clone(), how(r, over(r)?, today, &before)?)))
        .collect();
    store(host.meta(), p, ev, ends, today)
}

/// Store how goals ended, once each.
pub(super) fn store(
    meta: &Meta,
    p: &str,
    ev: &mut Evaluated,
    ends: Vec<(Goal, Ended)>,
    today: NaiveDate,
) -> Result<(), Error> {
    if ends.is_empty() {
        return Ok(());
    }
    let ended: Vec<Goal> = edit(meta, p, GOALS, |all: &mut Vec<Goal>| {
        let mut done = Vec::new();
        for (as_read, how) in ends {
            if let Some(g) = all.iter_mut().find(|g| **g == as_read) {
                g.ended = Some(how);
                done.push(g.clone());
            }
        }
        keep_latest(all);
        Ok(done)
    })?;
    let mut rows = std::mem::take(&mut ev.rows);
    rows.retain(|r| ended.iter().all(|g| g.id != r.goal.id));
    ev.rows = rows;
    ev.past
        .extend(ended.into_iter().map(|g| past_row(g, today)));
    Ok(())
}

/// Leave out the oldest ended goals past [`KEPT`].
fn keep_latest(all: &mut Vec<Goal>) {
    let mut days: Vec<(String, String)> = all
        .iter()
        .filter_map(|g| Some((g.ended.as_ref()?.day.clone(), g.id.clone())))
        .collect();
    days.sort();
    let extra = days.len().saturating_sub(KEPT);
    let gone: Vec<String> = days.into_iter().take(extra).map(|d| d.1).collect();
    all.retain(|g| !gone.contains(&g.id));
}

#[cfg(test)]
#[path = "ended_tests.rs"]
mod tests;
