//! The low-confidence verdict (#952, D-151): what a handful of sessions
//! can show against the release before, when there are too few for the
//! tests of [`super::compare`].

use super::{LOW_CONFIDENCE_MIN, MIN_FEATURE_DROP, Side, VITALS, pct, rating_rank};
use crate::vitals;

/// How few sessions a low-confidence verdict rests on.
pub(super) fn few(c: &Side, p: &Side, solo: bool) -> String {
    format!(
        "Low confidence: {} sessions by {} users on {}, {} sessions on {} ({}).",
        c.sessions,
        c.users,
        c.release,
        p.sessions,
        p.release,
        super::solo::needed(solo)
    )
}

pub(super) fn low_reasons(c: &Side, mut low: Vec<String>, solo: bool) -> Vec<String> {
    low.push(format!(
        "Low confidence: {} sessions by {} users on {} ({}).",
        c.sessions,
        c.users,
        c.release,
        super::solo::needed(solo)
    ));
    low
}

/// What got worse than on `p`, read on too few sessions to test (#952,
/// D-151), the worst first: every error group first seen in the release
/// (one user is enough), a Web Vital whose p75 rating dropped, and a value
/// number (task completion, else the share of sessions with a completed
/// task, D-165) lower by [`MIN_FEATURE_DROP`] or more, the last two with
/// [`LOW_CONFIDENCE_MIN`] measurements per side.
/// Nothing is tested: the verdict says it is low confidence.
#[must_use]
pub fn low_confidence(c: &Side, p: &Side) -> Vec<String> {
    let mut out: Vec<String> = c
        .new_errors
        .iter()
        .map(|e| {
            format!(
                "New {}error: {} ({} users, {} times){}",
                if e.server { "server " } else { "" },
                e.sample,
                e.users,
                e.count,
                super::batch::first_in(c, &e.release)
            )
        })
        .collect();
    for name in VITALS {
        let (Some(cv), Some(pv)) = (c.vital(name), p.vital(name)) else {
            continue;
        };
        if cv.samples >= LOW_CONFIDENCE_MIN
            && pv.samples >= LOW_CONFIDENCE_MIN
            && rating_rank(name, cv.p75) > rating_rank(name, pv.p75)
        {
            out.push(format!(
                "{name} p75: {} → {} ({})",
                vitals::show(name, pv.p75),
                vitals::show(name, cv.p75),
                vitals::rating(name, cv.p75)
            ));
        }
    }
    let (cv, pv) = (c.value(), p.value());
    if let (Some(cr), Some(pr)) = (cv.rate, pv.rate)
        && cv.started >= LOW_CONFIDENCE_MIN
        && pv.started >= LOW_CONFIDENCE_MIN
        && pr - cr >= MIN_FEATURE_DROP
    {
        out.push(format!("{}: {} → {}", cv.label(), pct(pr), pct(cr)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{NewError, Verdict, VitalP75, compare};
    use super::*;

    fn side(release: &str, users: i64, sessions: i64, bad: i64) -> Side {
        Side {
            release: release.into(),
            users,
            sessions,
            bounced: sessions / 4,
            error_sessions: bad,
            task_sessions: sessions / 2,
            tasks: sessions,
            avg_secs: 60.0,
            ..Side::default()
        }
    }

    /// A small app (#952, D-151): one user who meets a new error group is
    /// a regression with low confidence, at once; the same release
    /// without it is not flagged, and waits until it is a day old.
    #[test]
    fn one_user_meeting_a_new_error_is_a_low_confidence_regression() {
        let prev = side("v1", 1, 4, 0);
        let quiet = side("v2", 1, 4, 0);
        let mut broken = quiet.clone();
        broken.new_errors.push(NewError {
            fingerprint: "TypeError: x @ app.js".into(),
            sample: "TypeError: x".into(),
            users: 1,
            count: 1,
            server: false,
            release: String::new(),
        });
        for age in [2, 30] {
            let r = compare("production", &broken, Some(&prev), age, &[]);
            assert_eq!(r.verdict, Some(Verdict::RegressedLowConfidence), "{age} h");
            assert!(r.reasons.iter().any(|x| x.contains("TypeError")));
            let r = compare("production", &quiet, Some(&prev), age, &[]);
            assert!(
                r.verdict
                    .is_none_or(|v| v == Verdict::NoRegressionSeenLowConfidence),
                "{age} h: {:?}",
                r.verdict
            );
        }
        assert_eq!(
            compare("production", &quiet, Some(&prev), 2, &[]).verdict,
            None
        );
        // A Web Vital rated worse on a few samples is flagged too.
        let lcp = |p75: f64| VitalP75 {
            name: "LCP".into(),
            p75,
            samples: LOW_CONFIDENCE_MIN,
        };
        let (mut before, mut slow) = (prev.clone(), quiet.clone());
        before.vitals.push(lcp(1_000.0));
        slow.vitals.push(lcp(6_000.0));
        let r = compare("production", &slow, Some(&before), 30, &[]);
        assert_eq!(r.verdict, Some(Verdict::RegressedLowConfidence));
        // With no release at all before it, nothing is compared.
        let r = compare("production", &broken, None, 30, &[]);
        assert_ne!(r.verdict, Some(Verdict::RegressedLowConfidence));
    }
}
