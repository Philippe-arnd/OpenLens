//! How close a rule is to its limit (#1374, D-400): one scale for every
//! measure and condition, made from the last check of the rule.
//!
//! The scale is a drawing rule, not a judgement: it starts at zero, the
//! limit always stands at [`MARK`], and a value past the end of the scale
//! stays at its end. The value is past the limit when the check said that
//! the rule fires, and only then. What is not known has no gauge, never one
//! at zero.

use chrono::{DateTime, Duration, Utc};
use openlens_query::QueryEngine;
use openlens_sqlgen::Params;
use serde::Serialize;

use super::hours::Hours;
use super::pass::{Check, Outcome, slots};
use super::read::{STATS_LATE, instant, within};
use super::words::{duration, number};
use super::{Condition, Measure, Rule, State};
use crate::routes::last_stats_sql;
use crate::{bind, text};

/// Where the limit stands on the scale: a value has room on both sides.
const MARK: f64 = 2.0 / 3.0;

/// The side of the limit on which the rule warns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Under the limit.
    Left,
    /// Past the limit.
    Right,
}

/// A value and its limit on one scale, from 0 to 1.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Gauge {
    /// The value of the last check, in words.
    pub value: String,
    /// The limit, in words.
    pub limit: String,
    /// Where the value stands.
    pub value_at: f64,
    /// Where the limit stands.
    pub limit_at: f64,
    /// The side of the limit on which the rule warns.
    pub warns: Side,
}

impl Gauge {
    fn new(v: f64, limit: f64, warns: Side, value: String, words: String) -> Self {
        let (value_at, limit_at) = if limit > 0.0 {
            ((v / limit * MARK).clamp(0.0, 1.0), MARK)
        } else {
            (if v > 0.0 { 1.0 } else { 0.0 }, 0.0)
        };
        Self {
            value,
            limit: words,
            value_at,
            limit_at,
            warns,
        }
    }
}

/// The time watched since `last`, in seconds, at `now`: what a silence rule
/// compares with its window. The night of a rule with hours does not count.
pub(crate) fn silence(rule: &Rule, last: i64, now: DateTime<Utc>) -> Option<i64> {
    // The statistics of a route are read late, and so is their silence.
    let late = if rule.measure == Measure::RouteRequests {
        STATS_LATE
    } else {
        0
    };
    let last = DateTime::from_timestamp(last, 0)? + Duration::seconds(late);
    // Something was heard in the window: the silence is no longer than it.
    let window = i64::from(rule.window_minutes) * 60;
    Some(Hours::of(rule).watched(last, now).min(window))
}

/// When the route of `rule`, a silence rule, last had statistics in its
/// window; none when that cannot be read.
pub(crate) async fn last_request(
    q: &QueryEngine,
    project: &str,
    rule: &Rule,
    now: DateTime<Utc>,
) -> Option<i64> {
    let (slot, _) = slots(rule, now)?;
    let mut params = Params::new();
    let name = bind(&mut params, rule.subject.as_deref()?).ok()?;
    let sql = last_stats_sql(&within(&[slot.back(STATS_LATE)])?, &name);
    let rows = q.with_params(&params).sql(project, &sql).await.ok()?.rows;
    instant(&text(rows.first()?, "last")?)
}

/// A change, with its sign: `+12%`.
fn percent(change: f64) -> String {
    let sign = if change > 0.0 { "+" } else { "" };
    format!("{sign}{}%", number(change))
}

/// The gauge of `rule`, which stands at `state`, from its last check.
///
/// # Errors
/// Why there is none, in words.
pub(crate) fn gauge(rule: &Rule, state: State, check: Option<&Check>) -> Result<Gauge, String> {
    match state {
        State::Active => {}
        State::Paused => return Err("paused".into()),
        State::Draft | State::Dismissed => return Err("a draft is not checked".into()),
    }
    let Some(c) = check else {
        return Err("not checked yet".into());
    };
    if !matches!(c.outcome, Outcome::Ok | Outcome::Firing) {
        return Err(c.text.clone());
    }
    let unknown = || "the last check did not keep the figure".to_owned();
    if rule.condition == Condition::Nothing {
        let window = i64::from(rule.window_minutes) * 60;
        let limit = duration(rule.window_minutes);
        let (secs, words) = if c.outcome == Outcome::Firing {
            // Nothing in the whole window: when it began is not read.
            (window.saturating_mul(2), format!("{limit} or more"))
        } else {
            let secs = c.silence.ok_or_else(unknown)?;
            let minutes = u32::try_from(secs / 60).unwrap_or(0);
            (secs, duration(minutes))
        };
        let (v, of) = (secs as f64, window as f64);
        return Ok(Gauge::new(v, of, Side::Right, words, limit));
    }
    let limit = rule.value.ok_or("no value yet")?;
    if rule.condition.compares() {
        let change = c.change.ok_or_else(unknown)?;
        let falls = rule.condition == Condition::Falls;
        let sign = if falls { -1.0 } else { 1.0 };
        return Ok(Gauge::new(
            change * sign,
            limit,
            Side::Right,
            percent(change),
            percent(limit * sign),
        ));
    }
    // A budget already spent, or without any down time, has no figure: its
    // check says it in words.
    let v = c.value.ok_or_else(|| c.text.clone())?;
    let subject = rule.subject.as_deref();
    let warns = if rule.condition == Condition::Below {
        Side::Left
    } else {
        Side::Right
    };
    Ok(Gauge::new(
        v,
        limit,
        warns,
        rule.measure.read(v, Some(limit), subject),
        rule.measure.show(limit, subject),
    ))
}

#[cfg(test)]
mod tests {
    use super::super::pass::judge;
    use super::super::read::Got;
    use super::*;

    fn rule(measure: Measure, condition: Condition, value: f64) -> Rule {
        Rule {
            state: State::Active,
            measure,
            condition,
            value: (condition != Condition::Nothing).then_some(value),
            ..Rule::default()
        }
    }

    fn got(value: f64) -> Got {
        Got {
            value: Some(value),
            sample: 100,
            ..Got::default()
        }
    }

    /// The value is on the side that warns.
    fn past(g: &Gauge) -> bool {
        match g.warns {
            Side::Left => g.value_at < g.limit_at,
            Side::Right => g.value_at > g.limit_at,
        }
    }

    #[test]
    fn the_value_is_past_the_mark_if_and_only_if_the_rule_fires() {
        use Condition::{Above, Below, Falls, Rises};
        for (measure, condition, limit) in [
            (Measure::ErrorSessions, Above, 5.0),
            (Measure::Events, Above, 0.0),
            (Measure::RouteP95, Above, 40.0),
            (Measure::Completion, Below, 80.0),
            (Measure::Rating, Below, 3.5),
            (Measure::Events, Rises, 50.0),
            (Measure::Events, Falls, 50.0),
        ] {
            let r = rule(measure, condition, limit);
            let mut seen = [false; 2];
            for v in [0.0, 2.0, 3.4, 3.5, 5.0, 5.1, 40.0, 41.0, 79.9, 80.0, 99.0] {
                let base = condition.compares().then(|| got(40.0));
                let c = judge(&r, &got(v), base.as_ref());
                let g = gauge(&r, State::Active, Some(&c)).unwrap();
                let fires = c.outcome == Outcome::Firing;
                assert_eq!(past(&g), fires, "{measure:?} {condition:?} {v}: {g:?}");
                for at in [g.value_at, g.limit_at] {
                    assert!((0.0..=1.0).contains(&at), "{g:?}");
                }
                seen[usize::from(fires)] = true;
            }
            assert_eq!(seen, [true; 2], "{measure:?} {condition:?}: both sides");
        }
    }

    #[test]
    fn a_silence_is_the_time_watched_since_the_last_event() {
        let r = Rule {
            window_minutes: 120,
            from_hour: Some(8),
            to_hour: Some(19),
            tz: Some("UTC".into()),
            ..rule(Measure::Events, Condition::Nothing, 0.0)
        };
        let t = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
        // Half an hour in the evening and one in the morning: the night
        // does not count.
        let now = t("2026-05-12T08:30:00Z");
        let quiet = silence(&r, t("2026-05-11T18:30:00Z").timestamp(), now);
        assert_eq!(quiet, Some(3600));
        let c = Check {
            outcome: Outcome::Ok,
            silence: quiet,
            ..Check::default()
        };
        let g = gauge(&r, State::Active, Some(&c)).unwrap();
        assert!(!past(&g) && g.value_at > 0.0, "{g:?}");
        assert_eq!((g.value.as_str(), g.limit.as_str()), ("1 h", "2 h"));
        let c = Check {
            outcome: Outcome::Firing,
            ..Check::default()
        };
        assert!(past(&gauge(&r, State::Active, Some(&c)).unwrap()));
        // A check of before this figure was kept: not known, so not drawn.
        let c = Check::default();
        assert!(gauge(&r, State::Active, Some(&c)).is_err());
    }

    #[test]
    fn what_is_not_known_has_a_reason_and_no_gauge() {
        let r = rule(Measure::ErrorSessions, Condition::Above, 5.0);
        let ok = judge(&r, &got(1.0), None);
        assert!(gauge(&r, State::Active, Some(&ok)).is_ok());
        let none = |state, c: Option<&Check>| gauge(&r, state, c).unwrap_err();
        assert!(none(State::Paused, Some(&ok)).contains("paused"));
        assert!(!none(State::Draft, Some(&ok)).is_empty());
        assert!(none(State::Active, None).contains("not checked"));
        for outcome in [
            Outcome::SmallSample,
            Outcome::NoData,
            Outcome::OutsideHours,
            Outcome::NotRead,
            Outcome::NotHeard,
        ] {
            let c = Check {
                outcome,
                value: Some(9.0),
                text: "the reason".into(),
                ..Check::default()
            };
            assert_eq!(none(State::Active, Some(&c)), "the reason", "{outcome:?}");
        }
    }
}
