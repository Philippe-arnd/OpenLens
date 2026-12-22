//! The answers check of a release verdict (#1119, D-179): the share of
//! *Not great* answers to the mood check (#1083) on the release (or its
//! batch, D-162) against the release or the days before. Answers are few,
//! so the check has its own floors, whatever the sessions:
//! - under [`LOW_CONFIDENCE_MIN`] answers on either side, the release is
//!   not judged on answers, and its verdict says so;
//! - from there to [`MIN_SESSIONS`] answers, a rise of [`MIN_MOOD_RISE`]
//!   or more gives at most a low-confidence regression, never written to
//!   GitHub (D-151), at once, before the release is due: the early signal;
//! - from [`MIN_SESSIONS`] answers on each side, a rise of
//!   [`MIN_MOOD_RISE`] or more that a two-proportion test finds
//!   significant makes the release regressed.

use super::low_confidence::few;
use super::{Check, LOW_CONFIDENCE_MIN, Outcome, Side, Verdict, pct, share};
use crate::stats::{self, ALPHA, MIN_SESSIONS};

/// The kind of the answers check.
pub(super) const KIND: &str = "mood";
/// Smallest rise of the share of *Not great* answers that counts as worse.
pub const MIN_MOOD_RISE: f64 = 0.10;

/// Every answer of a side.
fn answers(s: &Side) -> i64 {
    s.mood.iter().sum()
}

/// The answers check of `c` against `p`; none when neither has an answer
/// (an app that never asked).
pub(super) fn check(c: &Side, p: &Side) -> Option<Check> {
    let (cn, pn) = (answers(c), answers(p));
    if cn == 0 && pn == 0 {
        return None;
    }
    let (cb, pb) = (share(c.mood[0], cn), share(p.mood[0], pn));
    let rose = cb - pb >= MIN_MOOD_RISE;
    let fewest = cn.min(pn);
    let (outcome, judged) = if fewest < LOW_CONFIDENCE_MIN {
        (Outcome::TooFew, false)
    } else if fewest < MIN_SESSIONS {
        // Too few for the test: a sign for a low-confidence verdict only.
        (if rose { Outcome::Worse } else { Outcome::Same }, false)
    } else {
        let significant = stats::two_proportions(cb, cn, pb, pn).is_some_and(|pv| pv < ALPHA);
        let outcome = if significant && rose {
            Outcome::Worse
        } else if significant && pb - cb >= MIN_MOOD_RISE {
            Outcome::Better
        } else {
            Outcome::Same
        };
        (outcome, true)
    };
    let note = if outcome == Outcome::TooFew {
        format!(
            "Not judged on answers: {cn} answers to the mood check on {} and {pn} before it \
             ({LOW_CONFIDENCE_MIN} needed on each side).",
            c.release
        )
    } else {
        format!(
            "Not great answers: {} of {pn} → {} of {cn}",
            pct(pb),
            pct(cb)
        )
    };
    Some(Check {
        exemplar: None,
        candidates: Vec::new(),
        kind: KIND,
        key: "not_great".into(),
        label: "Not great answers".into(),
        previous: Some(pb),
        current: cb,
        outcome,
        judged,
        note,
    })
}

/// The verdict with the answers check's floors: a rise on too few answers
/// for the test turns a release that waits, is healthy or shows no
/// regression into a low-confidence regression, and adds its reason to
/// one; too few answers to judge are said in the reasons. A judged check
/// was already counted with the others.
pub(super) fn settle(
    verdict: Option<Verdict>,
    mut reasons: Vec<String>,
    checks: &[Check],
    c: &Side,
    previous: Option<&Side>,
    solo: bool,
) -> (Option<Verdict>, Vec<String>) {
    let (Some(m), Some(p)) = (checks.iter().find(|x| x.kind == KIND), previous) else {
        return (verdict, reasons);
    };
    match (m.outcome, m.judged, verdict) {
        (
            Outcome::Worse,
            false,
            None | Some(Verdict::Healthy | Verdict::NoRegressionSeenLowConfidence),
        ) => {
            let mut low = vec![
                m.note.clone(),
                format!(
                    "Low confidence: {} answers to the mood check on {} and {} before it \
                     ({MIN_SESSIONS} needed on each side).",
                    answers(c),
                    c.release,
                    answers(p)
                ),
            ];
            if verdict == Some(Verdict::NoRegressionSeenLowConfidence) {
                low.push(few(c, p, solo));
            }
            (Some(Verdict::RegressedLowConfidence), low)
        }
        (Outcome::Worse, false, Some(Verdict::RegressedLowConfidence)) => {
            reasons.insert(0, m.note.clone());
            (verdict, reasons)
        }
        (Outcome::TooFew, _, Some(_)) => {
            reasons.push(m.note.clone());
            (verdict, reasons)
        }
        _ => (verdict, reasons),
    }
}

#[cfg(test)]
mod tests {
    use super::super::compare;
    use super::*;

    /// A release with enough sessions for every test, and `mood` answers.
    fn side(release: &str, mood: [i64; 3]) -> Side {
        Side {
            release: release.into(),
            users: 100,
            sessions: 400,
            bounced: 100,
            error_sessions: 4,
            task_sessions: 200,
            tasks: 400,
            avg_secs: 60.0,
            mood,
            ..Side::default()
        }
    }

    fn mood_check(r: &super::super::Report) -> Option<&Check> {
        r.checks.iter().find(|x| x.kind == KIND)
    }

    #[test]
    fn a_rise_on_a_few_answers_is_a_low_confidence_regression_at_once() {
        let (before, unhappy) = (side("v1", [2, 8, 10]), side("v2", [6, 4, 2]));
        for age in [2, 30] {
            let r = compare("production", &unhappy, Some(&before), age, &[]);
            assert_eq!(r.verdict, Some(Verdict::RegressedLowConfidence), "{age} h");
            assert!(
                r.reasons[0].contains("Not great answers"),
                "{:?}",
                r.reasons
            );
            assert!(
                r.reasons
                    .iter()
                    .any(|x| x.contains("Low confidence: 12 answers"))
            );
            // Never written to GitHub (D-151).
            assert!(crate::release_write::Judged::of(&r).is_none());
        }
        // The same answers on both: nothing to say.
        let r = compare(
            "production",
            &side("v2", [2, 8, 10]),
            Some(&before),
            30,
            &[],
        );
        assert_eq!(r.verdict, Some(Verdict::Healthy), "{:?}", r.reasons);
        // A release too small for the tests, with no other sign, too.
        let mut small = side("v2", [6, 4, 2]);
        (small.users, small.sessions, small.bounced) = (4, 12, 3);
        (small.error_sessions, small.task_sessions, small.tasks) = (0, 6, 12);
        let r = compare("production", &small, Some(&before), 30, &[]);
        assert_eq!(
            r.verdict,
            Some(Verdict::RegressedLowConfidence),
            "{:?}",
            r.reasons
        );
        assert!(
            r.reasons.iter().any(|x| x.contains("sessions")),
            "{:?}",
            r.reasons
        );
    }

    #[test]
    fn thirty_answers_a_side_judge_a_rise_of_ten_points_that_is_significant() {
        let before = side("v1", [3, 10, 37]);
        let r = compare(
            "production",
            &side("v2", [15, 15, 20]),
            Some(&before),
            30,
            &[],
        );
        assert_eq!(r.verdict, Some(Verdict::Regressed), "{:?}", r.reasons);
        let m = mood_check(&r).unwrap();
        assert!(m.judged && m.outcome == Outcome::Worse, "{m:?}");
        // Significant, but under 10 points: not worse.
        let before = side("v1", [100, 300, 600]);
        let r = compare(
            "production",
            &side("v2", [180, 300, 520]),
            Some(&before),
            30,
            &[],
        );
        assert_eq!(mood_check(&r).map(|m| m.outcome), Some(Outcome::Same));
        assert_eq!(r.verdict, Some(Verdict::Healthy), "{:?}", r.reasons);
        // Fewer Not great beyond chance: better, said with the rest.
        let r = compare(
            "production",
            &side("v2", [3, 10, 37]),
            Some(&side("v1", [15, 15, 20])),
            30,
            &[],
        );
        assert_eq!(mood_check(&r).map(|m| m.outcome), Some(Outcome::Better));
        assert!(r.reasons.iter().any(|x| x.starts_with("Better: Not great")));
    }

    #[test]
    fn too_few_answers_are_never_judged_and_the_verdict_says_so() {
        let r = compare(
            "production",
            &side("v2", [2, 0, 0]),
            Some(&side("v1", [0, 5, 5])),
            30,
            &[],
        );
        assert_eq!(r.verdict, Some(Verdict::Healthy), "{:?}", r.reasons);
        let m = mood_check(&r).unwrap();
        assert!(!m.judged && m.outcome == Outcome::TooFew, "{m:?}");
        assert!(
            r.reasons
                .iter()
                .any(|x| x.starts_with("Not judged on answers: 2 answers"))
        );
        // An app that never asked: no check at all.
        let r = compare(
            "production",
            &side("v2", [0; 3]),
            Some(&side("v1", [0; 3])),
            30,
            &[],
        );
        assert!(mood_check(&r).is_none());
    }

    #[test]
    fn a_batch_sums_its_answers() {
        let both = super::super::merge(vec![side("v2", [1, 1, 0]), side("v3", [2, 0, 1])]);
        assert_eq!(both.mood, [3, 1, 1]);
    }
}
