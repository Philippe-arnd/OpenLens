//! The two measures of jobs (#1143): how late a job is, and how long its
//! last run took, both against what is usual for it. The figures are those
//! the Jobs card shows ([`crate::commands::jobs`]); what is too late or too
//! slow is the rule's value.

use chrono::{DateTime, Utc};
use openlens_meta::Meta;
use openlens_meta::jobs::Job;

use super::pass::{Check, Outcome, judge, not_read};
use super::read::Got;
use super::{Measure, Rule};
use crate::commands::jobs::{JobState, state_of};

/// The measure of one job at `at`, in percent; none while it has no usual
/// gap or time.
pub(crate) fn share(measure: Measure, s: &JobState, at: i64) -> Option<f64> {
    let (v, usual) = match measure {
        Measure::JobGap => ((at - s.last_at?).max(0), s.every?),
        Measure::JobTime => (s.last_ms?, s.usual_ms?),
        _ => return None,
    };
    (usual > 0).then_some(v as f64 * 100.0 / usual.max(1) as f64)
}

/// The jobs the rule watches. With no job named, one that declared its
/// schedule is left out of `job_gap`: it alerts by itself when it misses
/// it.
pub(crate) fn watched<'a>(rule: &Rule, jobs: &'a [Job]) -> Vec<&'a Job> {
    jobs.iter()
        .filter(|j| match rule.subject.as_deref() {
            Some(s) => j.slug == s,
            None => rule.measure != Measure::JobGap || j.expect_every.is_none(),
        })
        .collect()
}

/// What the jobs say of the rule at `now`: the worst one counts.
pub(crate) fn check(meta: &Meta, project: &str, rule: &Rule, now: DateTime<Utc>) -> Check {
    let Ok(jobs) = meta.jobs(project) else {
        return not_read();
    };
    let at = now.timestamp();
    let floor = i64::from(rule.min_sample);
    let worst = watched(rule, &jobs)
        .into_iter()
        .filter(|j| j.runs.len() as i64 >= floor)
        .filter_map(|j| Some((share(rule.measure, &state_of(j, at), at)?, j)))
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let Some((v, job)) = worst else {
        return Check {
            outcome: Outcome::NoData,
            text: "no job with a usual gap or time to compare with".into(),
            ..Check::default()
        };
    };
    let got = Got {
        value: Some(v),
        sample: job.runs.len() as i64,
        note: Some(job.slug.clone()),
        ..Got::default()
    };
    judge(rule, &got, None)
}
