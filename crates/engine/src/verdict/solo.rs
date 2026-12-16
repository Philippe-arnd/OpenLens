//! The verdict of a solo project (#1002, D-160): with 2 identified users
//! at most over 30 days ([`crate::audience`]), a release is judged on
//! sessions alone, [`MIN_SESSIONS`] on each side, with no user minimum,
//! and its reasons say it is judged on one person's sessions. Below that
//! it is judged with low confidence, as any small release (D-151).

use super::{
    DUE_HOURS, Goal, MIN_SESSIONS, MIN_USERS, NEW_ERROR_USERS, Report, Side, Verdict, compare_for,
};
use crate::audience::Audience;

/// [`compare_for`] a normal audience: every caller but the verdicts read
/// from the data, which know the project's audience.
#[must_use]
pub fn compare(
    environment: &str,
    current: &Side,
    previous: Option<&Side>,
    age_hours: i64,
    goals: &[Goal],
) -> Report {
    compare_for(
        Audience::Normal,
        environment,
        current,
        previous,
        age_hours,
        goals,
    )
}

/// Users a new error group must hit to count: one is everyone a solo
/// project has.
pub(super) fn new_error_users(a: Audience) -> i64 {
    if a.is_solo() { 1 } else { NEW_ERROR_USERS }
}

/// What the tests need, in words.
pub(super) fn needed(solo: bool) -> String {
    if solo {
        format!("{MIN_SESSIONS} sessions on each side are needed to test, for a solo audience")
    } else {
        format!("{MIN_SESSIONS} sessions and {MIN_USERS} users are needed to test")
    }
}

/// Why there is no verdict yet.
pub(super) fn waiting(c: &Side, age_hours: i64, solo: bool) -> String {
    if solo {
        format!(
            "Waiting for {MIN_SESSIONS} sessions (solo audience: no user minimum), or \
             {DUE_HOURS} h: {} sessions, {age_hours} h so far.",
            c.sessions
        )
    } else {
        format!(
            "Waiting for {MIN_SESSIONS} sessions and {MIN_USERS} users, or {DUE_HOURS} h: \
             {} sessions, {} users, {age_hours} h so far.",
            c.sessions, c.users
        )
    }
}

/// The solo confidence of a healthy or regressed verdict, as its last
/// reason: judged on one person's sessions, not on an audience.
pub(super) fn confide(
    a: Audience,
    verdict: Option<Verdict>,
    c: &Side,
    previous: Option<&Side>,
    reasons: &mut Vec<String>,
) {
    if !a.is_solo() || !matches!(verdict, Some(Verdict::Healthy | Verdict::Regressed)) {
        return;
    }
    let before = previous.map_or_else(String::new, |p| {
        format!(", {} on {}", p.sessions, p.release)
    });
    reasons.push(format!(
        "Solo confidence: judged on one person's sessions ({} on {}{before}), not on an \
         audience: a habit of theirs can read as a change.",
        c.sessions, c.release
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(release: &str, sessions: i64, bad: i64) -> Side {
        Side {
            release: release.into(),
            users: 1,
            sessions,
            bounced: sessions / 4,
            error_sessions: bad,
            task_sessions: sessions / 2,
            tasks: sessions,
            avg_secs: 60.0,
            ..Side::default()
        }
    }

    /// One person, 30 sessions on each side: a solo project gets a verdict
    /// judged on sessions, before the release is a day old, that says so;
    /// a project with an audience gets what it got before.
    #[test]
    fn a_solo_project_is_judged_on_its_sessions() {
        let prev = side("v1", 40, 0);
        let quiet = side("v2", 30, 0);
        let solo = compare_for(Audience::Solo, "production", &quiet, Some(&prev), 2, &[]);
        assert_eq!(solo.verdict, Some(Verdict::Healthy), "{:?}", solo.reasons);
        assert_eq!(solo.audience, Audience::Solo);
        assert!(
            solo.reasons
                .iter()
                .any(|r| r.contains("one person's sessions"))
        );
        let normal = compare_for(Audience::Normal, "production", &quiet, Some(&prev), 2, &[]);
        assert_eq!(normal.verdict, None, "8 users needed: {:?}", normal.reasons);
        let old = compare("production", &quiet, Some(&prev), 2, &[]);
        assert_eq!((old.verdict, old.reasons), (normal.verdict, normal.reasons));
        // An error spike on one person's sessions is a regression.
        let broken = side("v2", 30, 20);
        let r = compare_for(Audience::Solo, "production", &broken, Some(&prev), 2, &[]);
        assert_eq!(r.verdict, Some(Verdict::Regressed), "{:?}", r.reasons);
        assert!(r.reasons.iter().any(|x| x.contains("Solo confidence")));
        // Fewer than 30 sessions on a side: low confidence, as before.
        let few = side("v2", 10, 0);
        let r = compare_for(Audience::Solo, "production", &few, Some(&prev), 30, &[]);
        assert_eq!(r.verdict, Some(Verdict::NoRegressionSeenLowConfidence));
    }
}
