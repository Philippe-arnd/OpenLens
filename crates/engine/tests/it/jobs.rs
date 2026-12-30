//! Job check-ins (#609, D-086): the schedule learned from hourly, daily
//! and irregular jobs; a run missed on the schedule a job declared alerts
//! once and closes on the next check-in, one missed on a learned schedule
//! or a slower one only with a rule (#1143); failed runs; `expectEvery`; a
//! removed job's incident closes quietly; the availability switch
//! (a failed run's time counts as down, D-145).

use openlens_engine::commands::alerts::{self, ProjectInput};
use openlens_engine::commands::jobs::{
    self, AvailabilityInput, CheckInInput, RemoveInput, alert_pass_at, learned_gap, record,
};
use openlens_engine::commands::{Caller, Command, Host};
use openlens_meta::jobs::JobRun;

use crate::alert_rules::{set, tick, view};
use crate::maintenance::TestHost;

/// Runs from `start`, each gap after the one before.
fn runs(start: i64, gaps: &[i64]) -> Vec<JobRun> {
    let mut at = start;
    let mut out = vec![JobRun {
        at,
        ok: true,
        ms: None,
    }];
    for g in gaps {
        at += g;
        out.push(JobRun {
            at,
            ok: true,
            ms: None,
        });
    }
    out
}

fn input(slug: &str) -> CheckInInput {
    CheckInInput {
        slug: slug.into(),
        ..CheckInInput::default()
    }
}

fn open(h: &TestHost, project: &str, rule: &str) -> bool {
    h.meta().open_incident(project, rule).unwrap().is_some()
}

#[test]
fn the_schedule_is_learned_from_hourly_daily_and_irregular_jobs() {
    let t0 = 1_800_000_000;
    // Hourly, a few seconds late or early each time.
    let hourly = learned_gap(&runs(t0, &[3610, 3590, 3605, 3600, 3595])).unwrap();
    assert!((3500..=3700).contains(&hourly), "{hourly}");
    // Daily, minutes of jitter.
    let daily = learned_gap(&runs(t0, &[86_700, 86_100, 86_400, 86_520])).unwrap();
    assert!((85_800..=87_000).contains(&daily), "{daily}");
    // Irregular: a weekend pause and a manual rerun do not move it.
    let gaps = [3600, 3600, 2 * 86_400, 3600, 300];
    let irregular = learned_gap(&runs(t0, &gaps)).unwrap();
    let mean = gaps.iter().sum::<i64>() / gaps.len() as i64;
    assert!(irregular < mean, "the median, not the mean");
    assert!(irregular > 300 && irregular <= 3600, "{irregular}");
    // Too few check-ins: still learning.
    assert!(learned_gap(&runs(t0, &[3600, 3600])).is_none());
}

#[tokio::test]
async fn a_missed_declared_run_alerts_once_and_closes_on_the_next_check_in() {
    let (h, p) = TestHost::new();
    let t0 = chrono::Utc::now().timestamp() - 20 * 3600;
    let hourly = CheckInInput {
        expect_every: Some(3600),
        ..input("hourly")
    };
    for k in 0..5 {
        record(h.meta(), &p.id, &hourly, t0 + k * 3600).unwrap();
    }
    let last = t0 + 4 * 3600;
    let rule = "job:hourly:missed";
    alert_pass_at(&h, &p, last + 1800).await;
    assert!(!open(&h, &p.id, rule), "half an hour late is not missed");
    let late = last + 3600 + 1900;
    alert_pass_at(&h, &p, late).await;
    assert!(open(&h, &p.id, rule));
    alert_pass_at(&h, &p, late + 60).await;
    alert_pass_at(&h, &p, late + 2 * 3600).await;
    alert_pass_at(&h, &p, late + 5 * 3600).await;
    let sent = h.sent();
    assert_eq!(sent.len(), 1, "announced once, never reminded: {sent:?}");
    assert!(sent[0].0.contains("did not run") && sent[0].1.contains("hourly"));
    let back = late + 5 * 3600 + 30;
    record(h.meta(), &p.id, &input("hourly"), back).unwrap();
    alert_pass_at(&h, &p, back + 10).await;
    assert!(!open(&h, &p.id, rule), "the next check-in closes it");
    assert_eq!(h.sent().len(), 2, "and says so once");
}

#[tokio::test]
async fn a_failed_run_alerts_and_a_good_one_closes_it() {
    let (h, p) = TestHost::new();
    let t = chrono::Utc::now().timestamp() - 3600;
    let failed = CheckInInput {
        status: Some("error".into()),
        ..input("backup")
    };
    record(h.meta(), &p.id, &failed, t).unwrap();
    alert_pass_at(&h, &p, t + 10).await;
    alert_pass_at(&h, &p, t + 70).await;
    let sent = h.sent();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].0.contains("failed"));
    record(h.meta(), &p.id, &input("backup"), t + 600).unwrap();
    alert_pass_at(&h, &p, t + 610).await;
    assert!(!open(&h, &p.id, "job:backup:failed"));
    assert_eq!(h.meta().incidents(&p.id, 0).unwrap().len(), 1);
}

#[tokio::test]
async fn a_run_late_on_a_learned_schedule_alerts_only_with_a_rule() {
    let (h, p) = TestHost::new();
    let t0 = chrono::Utc::now() - chrono::Duration::hours(20);
    for k in 0..5 {
        let at = (t0 + chrono::Duration::hours(k)).timestamp();
        record(h.meta(), &p.id, &input("hourly"), at).unwrap();
    }
    let late = t0 + chrono::Duration::hours(6);
    alert_pass_at(&h, &p, late.timestamp()).await;
    let listed = jobs::list(h.meta(), &p.id, late.timestamp()).unwrap();
    // The page gives the last check-in and the usual gap, with no word.
    let job = &listed.jobs[0];
    assert_eq!((job.state, job.missed, job.due_by), ("ok", false, None));
    assert_eq!(job.every, Some(3600));
    let last = (t0 + chrono::Duration::hours(4)).timestamp();
    assert_eq!(job.last_at, Some(last));
    assert!(h.meta().incidents(&p.id, 0).unwrap().is_empty());
    let rule = serde_json::json!({"measure": "job_gap", "value": 150});
    set(&h, &p, "late", rule).await.unwrap();
    tick(&h, &p, late).await;
    let sent = h.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].1.contains("200% on hourly"), "{sent:?}");
    // It would have fired once over the check-ins kept.
    let r = replay(&h, &p, "late", late).await;
    assert_eq!((r.times, r.checked), (1, 2), "{r:?}");
    assert_eq!(
        r.firings[0].start,
        (t0 + chrono::Duration::minutes(330)).timestamp()
    );
    // A job that declared its schedule alerts by itself: the rule on any
    // job leaves it out.
    let declared = CheckInInput {
        expect_every: Some(3600),
        ..input("hourly")
    };
    record(h.meta(), &p.id, &declared, late.timestamp()).unwrap();
    tick(&h, &p, late + chrono::Duration::hours(3)).await;
    assert!(!open(&h, &p.id, "rule:late"));
}

/// The stored rule `key` over the past.
async fn replay(
    h: &TestHost,
    p: &openlens_meta::Project,
    key: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> openlens_engine::rules::replay::Replay {
    let rule = view(h, p, key).await.rule;
    openlens_engine::rules::replay::replay(h, p, &rule, chrono_tz::Tz::UTC, now).await
}

#[tokio::test]
async fn a_run_twice_its_usual_time_alerts_only_with_a_rule() {
    let (h, p) = TestHost::new();
    let t0 = chrono::Utc::now().timestamp() - 10 * 3600;
    let timed = |ms| CheckInInput {
        ms: Some(ms),
        ..input("export")
    };
    for k in 0..4 {
        record(h.meta(), &p.id, &timed(1000 + k * 10), t0 + k * 3600).unwrap();
    }
    record(h.meta(), &p.id, &timed(1800), t0 + 4 * 3600).unwrap();
    let now = t0 + 4 * 3600 + 10;
    let listed = jobs::list(h.meta(), &p.id, now).unwrap();
    assert_eq!(listed.jobs[0].state, "ok");
    record(h.meta(), &p.id, &timed(2600), t0 + 5 * 3600).unwrap();
    let now = t0 + 5 * 3600 + 10;
    // Both durations, and no word on the last one.
    let listed = jobs::list(h.meta(), &p.id, now).unwrap();
    let job = &listed.jobs[0];
    assert_eq!((job.state, job.last_ms), ("ok", Some(2600)));
    assert!(
        job.usual_ms.is_some_and(|u| (1000..=1100).contains(&u)),
        "{job:?}"
    );
    alert_pass_at(&h, &p, now).await;
    assert!(h.meta().incidents(&p.id, 0).unwrap().is_empty());
    let rule = serde_json::json!({"measure": "job_time", "subject": "export", "value": 200});
    set(&h, &p, "slow", rule).await.unwrap();
    let at = |t| chrono::DateTime::from_timestamp(t, 0).unwrap();
    tick(&h, &p, at(now)).await;
    tick(&h, &p, at(now + 60)).await;
    let sent = h.sent();
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0].0.contains("Last run of export above 200%"),
        "{sent:?}"
    );
    record(h.meta(), &p.id, &timed(1000), t0 + 6 * 3600).unwrap();
    tick(&h, &p, at(t0 + 6 * 3600 + 10)).await;
    assert!(!open(&h, &p.id, "rule:slow"));
}

/// Two slow runs in a row are one alert, as live, and the rule's wait and
/// its minimum of runs count.
#[tokio::test]
async fn the_replay_of_a_slow_job_counts_what_would_be_announced() {
    let (h, p) = TestHost::new();
    let t0 = chrono::Utc::now().timestamp() - 10 * 3600;
    for (k, ms) in [1000, 1010, 1020, 1030, 1000, 2600, 2600, 1000]
        .into_iter()
        .enumerate()
    {
        let run = CheckInInput {
            ms: Some(ms),
            ..input("export")
        };
        record(h.meta(), &p.id, &run, t0 + k as i64 * 3600).unwrap();
    }
    let now = chrono::DateTime::from_timestamp(t0 + 8 * 3600, 0).unwrap();
    let rule = serde_json::json!({"measure": "job_time", "subject": "export", "value": 200});
    set(&h, &p, "slow", rule).await.unwrap();
    let r = replay(&h, &p, "slow", now).await;
    assert_eq!(r.times, 1, "{r:?}");
    let (start, end) = (t0 + 5 * 3600, t0 + 7 * 3600);
    assert_eq!((r.firings[0].start, r.firings[0].end), (start, Some(end)));
    for (fields, times) in [
        (serde_json::json!({"wait_minutes": 90}), 1),
        (serde_json::json!({"wait_minutes": 150}), 0),
        (serde_json::json!({"wait_minutes": 0, "min_sample": 8}), 0),
    ] {
        set(&h, &p, "slow", fields).await.unwrap();
        let r = replay(&h, &p, "slow", now).await;
        assert_eq!(r.times, times, "{r:?}");
    }
}

#[tokio::test]
async fn a_declared_gap_is_watched_from_the_first_check_in() {
    let (h, p) = TestHost::new();
    let t = chrono::Utc::now().timestamp() - 3600;
    let declared = CheckInInput {
        expect_every: Some(600),
        ..input("sync")
    };
    record(h.meta(), &p.id, &declared, t).unwrap();
    let before = jobs::list(h.meta(), &p.id, t + 800).unwrap();
    assert_eq!(before.jobs[0].state, "ok");
    assert!(before.jobs[0].declared);
    let after = jobs::list(h.meta(), &p.id, t + 1000).unwrap();
    assert_eq!(after.jobs[0].state, "missed");
    // A gap out of bounds is refused.
    let bad = CheckInInput {
        expect_every: Some(5),
        ..input("sync")
    };
    assert!(record(h.meta(), &p.id, &bad, t + 10).is_err());
}

#[tokio::test]
async fn a_removed_job_closes_its_incident_without_a_message() {
    let (h, p) = TestHost::new();
    let t = chrono::Utc::now().timestamp() - 3600;
    let failed = CheckInInput {
        status: Some("error".into()),
        ..input("old-job")
    };
    record(h.meta(), &p.id, &failed, t).unwrap();
    alert_pass_at(&h, &p, t + 10).await;
    alert_pass_at(&h, &p, t + 70).await;
    assert_eq!(h.sent().len(), 1);
    let remove = RemoveInput {
        project: p.id.clone(),
        slug: "old-job".into(),
    };
    jobs::Remove::run(&h, &Caller::default(), remove)
        .await
        .unwrap();
    assert!(!open(&h, &p.id, "job:old-job:failed"));
    assert_eq!(h.sent().len(), 1, "no 'back' message for a removed job");
    assert!(
        jobs::list(h.meta(), &p.id, t + 100)
            .unwrap()
            .jobs
            .is_empty()
    );
}

/// The Uptime page's availability over the last 24 hours (the tile).
async fn day_share(h: &TestHost, project: &str) -> Option<f64> {
    let input = ProjectInput {
        project: project.to_owned(),
    };
    alerts::GetUptime::run(h, &Caller::default(), input)
        .await
        .unwrap()
        .avail
        .0
}

#[tokio::test]
async fn jobs_count_as_down_time_only_when_switched_on() {
    let (h, p) = TestHost::new();
    let m = h.meta();
    let now = chrono::Utc::now().timestamp();
    // The probe saw the app up all day.
    let mut t = now - 86_400;
    while t <= now {
        m.record_check(&p.id, t, true, Some(200), Some(40), None)
            .unwrap();
        t += 60;
    }
    // A run failed two hours ago; the next one, an hour later, was good.
    let failed = CheckInInput {
        status: Some("error".into()),
        ..input("backup")
    };
    let start = now - 2 * 3600;
    record(m, &p.id, &failed, start).unwrap();
    alert_pass_at(&h, &p, start + 10).await;
    record(m, &p.id, &input("backup"), start + 3600).unwrap();
    alert_pass_at(&h, &p, start + 3610).await;
    assert!(!open(&h, &p.id, "job:backup:failed"));
    let off = day_share(&h, &p.id).await.unwrap();
    assert!(off >= 1.0, "off by default: {off}");
    let on = AvailabilityInput {
        project: p.id.clone(),
        on: true,
    };
    jobs::SetAvailability::run(&h, &Caller::default(), on)
        .await
        .unwrap();
    let a = day_share(&h, &p.id).await.unwrap();
    assert!(a < off, "the failed hour counts as down: {a}");
    assert!(a > 0.9, "one hour of a day: {a}");
}
