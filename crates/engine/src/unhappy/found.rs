//! What the *Not great* sessions met more or less often than the others,
//! as candidates (#1149, D-218): everything compared, with both sizes and
//! the uncertainty, and none of the cards' limits.
//!
//! One floor stays, for the people who answered: nothing is compared with
//! fewer than [`MIN_PEOPLE`] people on a side, and example sessions are
//! given only when that many *Not great* people met the thing, so an
//! answer is never tied to one person (D-178).

use std::collections::BTreeSet;

use super::{Answered, DAYS, EXAMPLES, Readiness, Sample};
use crate::candidates::Candidate;
use crate::mood_score::MIN_PEOPLE;

/// The answered sessions of one side, all of them and the recorded ones.
struct Side<'a> {
    all: BTreeSet<&'a str>,
    recorded: BTreeSet<&'a str>,
}

fn side(s: &Sample, not_great: bool) -> Side<'_> {
    let all: BTreeSet<&str> = s
        .answered
        .iter()
        .filter(|a| a.not_great == not_great)
        .map(|a| a.session.as_str())
        .collect();
    let recorded = all
        .iter()
        .copied()
        .filter(|id| s.recorded.contains(*id))
        .collect();
    Side { all, recorded }
}

/// Everything the two groups met before answering, compared; and what it
/// rests on. The subject is the one `ticket_draft` takes after
/// `unhappy:`.
#[must_use]
pub(crate) fn candidates(s: &Sample) -> (Vec<Candidate>, Readiness) {
    let (sad, others) = (side(s, true), side(s, false));
    let mut ready = Readiness {
        not_great: sad.all.len() as i64,
        others: others.all.len() as i64,
        recorded_not_great: sad.recorded.len() as i64,
        recorded_others: others.recorded.len() as i64,
        needed: MIN_PEOPLE,
        compared: 0,
        why: None,
    };
    if ready.not_great < MIN_PEOPLE || ready.others < MIN_PEOPLE {
        ready.why = Some(format!(
            "Over the last {DAYS} days, {} answered Not great and {} Okay or Great. An answer is \
             never tied to one or two people: each side needs {MIN_PEOPLE}.",
            ready.not_great, ready.others
        ));
        return (Vec::new(), ready);
    }
    // The latest recorded *Not great* sessions first, for the examples.
    let mut latest: Vec<&Answered> = s
        .answered
        .iter()
        .filter(|a| a.not_great && s.recorded.contains(&a.session))
        .collect();
    latest.sort_by(|x, y| y.at_ms.cmp(&x.at_ms).then(x.session.cmp(&y.session)));

    let mut out = Vec::new();
    for (subject, m) in &s.met {
        let (a, b) = if m.recorded {
            (&sad.recorded, &others.recorded)
        } else {
            (&sad.all, &others.all)
        };
        let (na, nb) = (a.len() as i64, b.len() as i64);
        if na < MIN_PEOPLE || nb < MIN_PEOPLE {
            continue;
        }
        let met =
            |set: &BTreeSet<&str>| set.iter().filter(|id| m.sessions.contains(**id)).count() as i64;
        let hit = met(a);
        let Some(mut c) = Candidate::shares(
            "unhappy",
            subject.clone(),
            format!("{} before answering", m.name),
            ("people whose latest answer was Not great", hit, na),
            ("people who answered Okay or Great", met(b), nb),
        ) else {
            continue;
        };
        if hit >= MIN_PEOPLE {
            c.sessions = latest
                .iter()
                .filter(|a| m.sessions.contains(&a.session))
                .take(EXAMPLES)
                .map(|a| a.session.clone())
                .collect();
        }
        out.push(c);
    }
    ready.compared = out.len();
    (out, ready)
}

#[cfg(test)]
mod tests {
    use super::super::Met;
    use super::*;

    /// `sad` *Not great* and `fine` other people, all recorded; the first
    /// `hit` and `other` of each met the same friction.
    fn sample(sad: usize, fine: usize, hit: usize, other: usize) -> Sample {
        let mut s = Sample::default();
        let mut m = Met {
            name: "Dead clicks on /notes".into(),
            recorded: true,
            sessions: BTreeSet::new(),
        };
        for (prefix, n, not_great, met) in [("sad", sad, true, hit), ("fine", fine, false, other)] {
            for i in 0..n {
                let session = format!("{prefix}-{i}");
                if i < met {
                    m.sessions.insert(session.clone());
                }
                s.recorded.insert(session.clone());
                s.answered.push(Answered {
                    session,
                    not_great,
                    at_ms: i as i64,
                    first_ms: 0,
                });
            }
        }
        s.met.insert("friction:dead_click:/notes".into(), m);
        s
    }

    #[test]
    fn everything_met_is_compared_with_both_sizes_and_the_uncertainty() {
        let (all, r) = candidates(&sample(10, 12, 8, 1));
        assert_eq!((r.compared, r.why), (1, None));
        assert_eq!(all.len(), 1, "{all:?}");
        for c in &all {
            assert_eq!((c.a.n, c.b.n), (10, 12));
            assert!(c.interval.is_some() && c.p.is_some_and(|p| p < 0.01));
            assert_eq!(c.sessions.len(), EXAMPLES);
        }
        // A gap no card would show is a candidate too, and one person's
        // session is never its example.
        let (all, _) = candidates(&sample(5, 5, 1, 1));
        assert!(all.iter().all(|c| c.difference == Some(0.0)), "{all:?}");
        assert!(all.iter().all(|c| c.sessions.is_empty()), "{all:?}");
        assert_eq!(all.len(), 1);
    }

    #[test]
    fn under_three_people_on_a_side_nothing_is_compared_and_it_says_why() {
        let (all, r) = candidates(&sample(2, 12, 2, 0));
        assert!(all.is_empty());
        assert_eq!((r.not_great, r.others, r.needed), (2, 12, 3));
        assert!(r.why.is_some_and(|w| w.contains("each side needs 3")));
    }
}
