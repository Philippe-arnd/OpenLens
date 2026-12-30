//! The numbers of a card, to draw and not only to read (#1321): those a
//! finding keeps, and the value and the target of a missed goal.
//!
//! Each may carry what its change is. No fact says that a change is good or
//! bad: a recorded number does not say which way is wanted. A goal does, and
//! its fact then has the [`Standing`] of the value against the target
//! (D-376).

use serde::{Deserialize, Serialize};

use crate::commands::goals::GoalRow;
use crate::findings::Number;
use crate::goals::Standing;
use crate::ranges::{self, Range};

/// What the change of a number is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tag {
    /// Its read compares two periods, and there was nothing before.
    New,
    /// The 95% range of the change contains zero.
    NoClearChange,
    /// It changed, by [`Fact::by`].
    Change,
}

/// One number of a card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    /// The number: its label, its value, the one before and their samples.
    #[serde(flatten)]
    pub number: Number,
    /// What its change is; none for a value that is compared with nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<Tag>,
    /// The value less the one before, in the units of the number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<f64>,
    /// The 95% range of that change, for a share whose two samples are
    /// known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<Range>,
    /// How the value of a goal stands against its target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standing: Option<Standing>,
}

/// The range of the change of `n`. The metric of a ticket that did not ship
/// has for sample the sessions, whatever it measures: no range then.
fn range(n: &Number) -> Option<Range> {
    if !n.share || (n.read == "ticket" && n.days.is_none()) {
        return None;
    }
    let side = |share: f64, of: i64| ((share * of as f64).round() as i64, of);
    ranges::change(side(n.before?, n.n_before?), side(n.value, n.n?))
}

impl Fact {
    /// The fact of `number`.
    #[must_use]
    pub fn of(number: Number) -> Self {
        let range = range(&number);
        let by = number.before.map(|b| number.value - b);
        let tag = match (by, range) {
            (None, _) => number.days.is_some().then_some(Tag::New),
            (Some(_), Some(r)) if r.low <= 0.0 && r.high >= 0.0 => Some(Tag::NoClearChange),
            (Some(by), _) if by == 0.0 => Some(Tag::NoClearChange),
            (Some(_), _) => Some(Tag::Change),
        };
        Self {
            number,
            tag,
            by,
            range,
            standing: None,
        }
    }
}

/// The value of a goal beside the one it had when it was set, then its
/// target.
pub(super) fn of_goal(r: &GoalRow) -> Vec<Fact> {
    let read = format!("kpi:{}", r.goal.kpi);
    let value = r.current.map(|v| Fact {
        standing: Some(r.standing).filter(|s| *s != Standing::None),
        ..Fact::of(Number {
            before: Some(r.goal.baseline),
            n: r.behind.n,
            share: r.share,
            ..Number::of(&read, r.label.clone(), v)
        })
    });
    let target = Fact::of(Number {
        share: r.share,
        ..Number::of(
            "goal",
            format!("Target by {}", r.goal.deadline),
            r.goal.target,
        )
    });
    value.into_iter().chain([target]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(before: Option<(f64, i64)>, (value, n): (f64, i64)) -> Number {
        Number {
            before: before.map(|b| b.0),
            n_before: before.map(|b| b.1),
            n: Some(n),
            share: true,
            ..Number::of("release_report", "Sessions with errors", value)
        }
    }

    #[test]
    fn a_change_is_told_from_noise_by_its_range() {
        let clear = Fact::of(share(Some((0.04, 1_000)), (0.12, 1_000)));
        assert_eq!(clear.tag, Some(Tag::Change));
        assert!(clear.range.is_some_and(|r| r.low > 0.0), "{clear:?}");
        assert!(clear.by.is_some_and(|by| (by - 0.08).abs() < 1e-9));
        // Twice as much on 20 sessions says nothing.
        let few = Fact::of(share(Some((0.05, 20)), (0.10, 20)));
        assert_eq!(few.tag, Some(Tag::NoClearChange));
        assert_eq!(few.standing, None);
    }

    #[test]
    fn a_number_that_compares_nothing_has_no_tag() {
        let alone = Fact::of(share(None, (0.12, 1_000)));
        assert_eq!((alone.tag, alone.by, alone.range), (None, None, None));
        let periods = Fact::of(Number {
            days: Some("2026-12-10 to 2026-12-28".into()),
            ..share(None, (0.12, 1_000))
        });
        assert_eq!(periods.tag, Some(Tag::New));
    }

    #[test]
    fn a_change_without_its_samples_has_no_range() {
        let of = |before: f64, value: f64| {
            Fact::of(Number {
                before: Some(before),
                ..Number::of("release_report", "Users", value)
            })
        };
        assert_eq!(
            (of(3.0, 5.0).tag, of(3.0, 5.0).range),
            (Some(Tag::Change), None)
        );
        assert_eq!(of(3.0, 3.0).tag, Some(Tag::NoClearChange));
        // The sessions behind the metric of a ticket are not its sample.
        let ticket = Number {
            read: "ticket".into(),
            ..share(Some((0.04, 1_000)), (0.12, 1_000))
        };
        assert_eq!(Fact::of(ticket).range, None);
    }

    #[test]
    fn what_is_stored_reads_back_and_a_finding_from_before_has_none() {
        let fact = Fact::of(share(Some((0.04, 1_000)), (0.12, 1_000)));
        let json = serde_json::to_string(&fact).unwrap();
        assert_eq!(serde_json::from_str::<Fact>(&json).unwrap(), fact);
        let old: super::super::Finding = serde_json::from_str(
            r#"{"kind":"finding","subject":"1","title":"t","evidence":[],"links":[]}"#,
        )
        .unwrap();
        assert!(old.numbers.is_empty());
    }
}
