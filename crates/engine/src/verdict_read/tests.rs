use super::*;
use openlens_event::Event;
use openlens_query::Limits;
use openlens_storage::{FlushPolicy, Writer};

/// Four users on `release` `hours` ago, each with a pageview and, when
/// `error` is given, that error.
fn events(release: &str, hours: i64, error: Option<&str>, tag: &str) -> Vec<Event> {
    let ts = Utc::now() - chrono::Duration::hours(hours);
    let mut out = Vec::new();
    for u in 0..4 {
        let ev = |event: &str, props: String| Event {
            uuid: format!("{tag}-{release}-{u}-{event}"),
            project: "p".into(),
            event: event.into(),
            distinct_id: format!("u{u}"),
            session_id: Some(format!("{release}-s{u}")),
            timestamp: ts,
            received_at: ts,
            url: None,
            path: Some("/".into()),
            feature: None,
            role: None,
            account: None,
            plan: None,
            environment: "production".into(),
            release: Some(release.into()),
            flags: None,
            properties: props,
        };
        out.push(ev("$pageview", "{}".into()));
        if let Some(m) = error {
            out.push(ev(
                "$error",
                serde_json::json!({ "$message": m }).to_string(),
            ));
        }
    }
    out
}

/// The board's verdict kept for a while (#748) is the one judged now on
/// the same data; while it is kept, new data does not move it, and the
/// Releases page (judged now) sees that data at once.
#[tokio::test]
async fn the_kept_verdict_is_the_one_judged_now() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut first = events("v1", 72, None, "a");
    first.extend(events("v2", 30, Some("TypeError: x is undefined"), "a"));
    w.append(&first).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let r = crate::releases::releases(&q, "p", "UTC", Some("production"), &[], &[])
        .await
        .unwrap();
    let touched = HashMap::new();
    let scope = Scope {
        environment: "production",
        tz: &r.timezone,
        map: None,
        goals: &[],
        touched: &touched,
    };
    let json = |x: &Option<Report>| serde_json::to_value(x).unwrap();
    let now = Utc::now();

    let kept = judge_latest(&q, "p", scope, &r.releases, now)
        .await
        .unwrap();
    let judged = judge_latest_now(&q, "p", scope, &r.releases, now)
        .await
        .unwrap();
    assert!(kept.as_ref().is_some_and(|k| k.release == "v2"), "{kept:?}");
    assert_eq!(json(&kept), json(&judged));

    // A second error group lands in v2.
    w.append(&events("v2", 29, Some("RangeError: y is too large"), "b"))
        .unwrap();
    w.flush().unwrap();
    let again = judge_latest(&q, "p", scope, &r.releases, now)
        .await
        .unwrap();
    assert_eq!(json(&again), json(&kept), "the verdict is the one kept");
    let fresh = judge_latest_now(&q, "p", scope, &r.releases, now)
        .await
        .unwrap();
    let new_errors = |x: &Option<Report>| x.as_ref().map_or(0, |r| r.current.new_errors.len());
    assert!(new_errors(&fresh) > new_errors(&kept), "{fresh:?}");

    // Another day is another key: judged now, with the new group.
    let tomorrow = now + chrono::Duration::days(1);
    let next = judge_latest(&q, "p", scope, &r.releases, tomorrow)
        .await
        .unwrap();
    let next_now = judge_latest_now(&q, "p", scope, &r.releases, tomorrow)
        .await
        .unwrap();
    assert_eq!(json(&next), json(&next_now));
    assert!(new_errors(&next) > new_errors(&kept));
}

/// The board's verdict of production at `now`, from the releases stored.
async fn latest_of(q: &QueryEngine, now: DateTime<Utc>) -> Option<Report> {
    let r = crate::releases::releases(q, "p", "UTC", Some("production"), &[], &[])
        .await
        .unwrap();
    let touched = HashMap::new();
    let scope = Scope {
        environment: "production",
        tz: &r.timezone,
        map: None,
        goals: &[],
        touched: &touched,
    };
    judge_latest(q, "p", scope, &r.releases, now).await.unwrap()
}

/// A new release is another key (#748): the board judges it at once,
/// within the same day, instead of showing the verdict kept for the
/// release before.
#[tokio::test]
async fn a_new_release_is_judged_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut first = events("v1", 72, None, "a");
    first.extend(events("v2", 30, None, "a"));
    w.append(&first).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let now = Utc::now();
    let kept = latest_of(&q, now).await;
    assert_eq!(kept.as_ref().map(|k| k.release.as_str()), Some("v2"));

    w.append(&events("v3", 2, None, "b")).unwrap();
    w.flush().unwrap();
    let next = latest_of(&q, now).await;
    assert_eq!(next.as_ref().map(|k| k.release.as_str()), Some("v3"));
    // A day after v2, v3 starts a batch of its own, compared with the
    // days before it (#1031, D-162), not with v2 alone.
    assert_eq!(
        next.as_ref()
            .and_then(|k| k.batch.as_ref())
            .map(|b| b.releases.clone()),
        Some(vec!["v3".to_owned()])
    );
    assert!(
        next.as_ref()
            .and_then(|k| k.previous_release.as_deref())
            .is_some_and(|p| p.contains("days before")),
        "{next:?}"
    );
}

/// A release's users are its identified people (#950, D-150): four ids
/// on a release, one of them identified, make one user, and its sessions
/// are all counted.
#[tokio::test]
async fn a_release_counts_identified_people_as_users() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut all = events("v1", 3, None, "a");
    let mut identify = all[0].clone();
    identify.uuid = "a-v1-0-identify".into();
    identify.event = "$identify".into();
    all.push(identify);
    w.append(&all).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let s = sides(&q, "p", "production", None, Utc::now(), 2)
        .await
        .unwrap();
    let v1 = s.get("v1").unwrap();
    assert!(v1.sessions > v1.users, "{v1:?}");
    assert_eq!(v1.users, 1, "{v1:?}");
}

/// `n` sessions of `release` from `at` on, a minute apart, by `users`
/// people named after `who` taking turns, each a page view and a click;
/// the first `errors` of them also meet `message`.
fn sessions(
    release: &str,
    at: DateTime<Utc>,
    n: usize,
    (who, users): (&str, usize),
    (message, errors): (&str, usize),
) -> Vec<Event> {
    let mut out = Vec::new();
    for i in 0..n {
        let ts = at + chrono::Duration::minutes(i64::try_from(i).unwrap_or(0));
        let user = format!("{who}{}", i % users.max(1));
        let session = format!("{release}-{who}-s{i}");
        let ev = |event: &str, props: String| Event {
            uuid: format!("{session}-{event}"),
            project: "p".into(),
            event: event.into(),
            distinct_id: user.clone(),
            session_id: Some(session.clone()),
            timestamp: ts,
            received_at: ts,
            url: None,
            path: Some("/".into()),
            feature: None,
            role: None,
            account: None,
            plan: None,
            environment: "production".into(),
            release: Some(release.into()),
            flags: None,
            properties: props,
        };
        out.push(ev("$pageview", "{}".into()));
        out.push(ev("$click", "{}".into()));
        if i < errors {
            out.push(ev(
                "$error",
                serde_json::json!({ "$message": message }).to_string(),
            ));
        }
    }
    out
}

/// Every production release of `events` judged at `now`, oldest first.
async fn judged_at(events: &[Event], now: DateTime<Utc>) -> (tempfile::TempDir, Vec<Report>) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(events).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let r = crate::releases::releases(&q, "p", "UTC", Some("production"), &[], &[])
        .await
        .unwrap();
    let touched = HashMap::new();
    let scope = Scope {
        environment: "production",
        tz: &r.timezone,
        map: None,
        goals: &[],
        touched: &touched,
    };
    let reports = judge(&q, "p", scope, &r.releases, now).await.unwrap();
    (dir, reports)
}

/// A week of steady traffic on v0, then five releases 20 minutes apart
/// with 6 sessions each by 2 people of their own; v3's first two
/// sessions meet `message` when given. v0's sessions meet an old error
/// now and then, as apps do.
fn deploys_on_every_merge(now: DateTime<Utc>, message: Option<&str>) -> Vec<Event> {
    let mut all = sessions(
        "v0",
        now - chrono::Duration::days(3),
        60,
        ("a", 12),
        ("RangeError: old", 3),
    );
    for k in 1..=5_i64 {
        let name = format!("v{k}");
        let at = now - chrono::Duration::hours(2) + chrono::Duration::minutes(20 * (k - 1));
        let errors = if k == 3 { message.map_or(0, |_| 2) } else { 0 };
        all.extend(sessions(
            &name,
            at,
            6,
            (&format!("{name}-u"), 2),
            (message.unwrap_or(""), errors),
        ));
    }
    all
}

/// A recent moment away from a week's edge: the last Wednesday noon, UTC.
/// A batch never spans two ISO weeks (#1031), so releases a few hours
/// before it are cut alike whatever day the tests run.
fn midweek() -> DateTime<Utc> {
    use chrono::Datelike;
    let now = Utc::now();
    let monday =
        now.date_naive() - chrono::Duration::days(i64::from(now.weekday().num_days_from_monday()));
    let noon = (monday + chrono::Duration::days(2))
        .and_hms_opt(12, 0, 0)
        .map_or(now, |t| t.and_utc());
    if noon > now {
        noon - chrono::Duration::days(7)
    } else {
        noon
    }
}

fn of<'a>(reports: &'a [Report], release: &str) -> &'a Report {
    reports.iter().find(|r| r.release == release).unwrap()
}

/// #1031 (a): five releases of 20 minutes with too few sessions each are
/// judged as one batch against the 7 days before the first: every one
/// carries the batch's verdict and says it was judged with the others.
#[tokio::test]
async fn short_releases_are_judged_together_against_the_week_before() {
    let now = midweek();
    let (_dir, reports) = judged_at(&deploys_on_every_merge(now, None), now).await;
    let names = ["v1", "v2", "v3", "v4", "v5"];
    let first = of(&reports, "v1");
    let batch = first.batch.clone().unwrap();
    assert_eq!(batch.releases, names, "{batch:?}");
    assert!(first.verdict.is_some(), "due together: {:?}", first.reasons);
    let one = of(&reports, "v0").current.sessions;
    assert!(first.current.sessions > 6, "summed: {:?}", first.current);
    let baseline = first.baseline.clone().unwrap();
    assert_eq!(baseline.days, crate::verdict::BASELINE_DAYS);
    assert_eq!(baseline.sessions, one, "the week before holds v0");
    for name in names {
        let r = of(&reports, name);
        assert_eq!(r.verdict, first.verdict, "{name}");
        assert_eq!(r.batch, first.batch, "{name}");
        assert!(
            r.reasons
                .iter()
                .any(|x| x.contains("Judged with 5 releases")),
            "{name}: {:?}",
            r.reasons
        );
    }
    // v0 ran three days alone: a batch of one.
    let v0 = of(&reports, "v0").batch.clone().unwrap();
    assert_eq!(v0.releases, ["v0"]);
}

/// #1031 (b): a new error group in the third release of a batch makes the
/// batch regressed, and the regression names that release.
#[tokio::test]
async fn a_new_error_in_a_batch_is_attributed_to_its_release() {
    let now = midweek();
    let (_dir, reports) = judged_at(
        &deploys_on_every_merge(now, Some("TypeError: x is undefined")),
        now,
    )
    .await;
    let r = of(&reports, "v5");
    assert_eq!(
        r.verdict,
        Some(verdict::Verdict::Regressed),
        "{:?}",
        r.reasons
    );
    let new = r.checks.iter().find(|c| c.kind == "errors").unwrap();
    assert_eq!(new.candidates, ["v3"], "{new:?}");
    assert!(
        r.reasons.iter().any(|x| x.contains("(in v3)")),
        "{:?}",
        r.reasons
    );
    let batch = r.batch.clone().unwrap();
    assert!(batch.candidates.contains(&"v3".to_owned()), "{batch:?}");
    assert_eq!(of(&reports, "v1").verdict, r.verdict, "the whole batch");
}

/// #1031 (c): a project that ships slowly sees no change: a release due on
/// its own is a batch of one, with the verdict it had against the release
/// before it.
#[tokio::test]
async fn a_long_release_is_a_batch_of_one_with_the_same_verdict() {
    let now = Utc::now();
    let mut all = sessions(
        "v1",
        now - chrono::Duration::hours(80),
        40,
        ("a", 10),
        ("", 0),
    );
    all.extend(sessions(
        "v2",
        now - chrono::Duration::hours(40),
        40,
        ("a", 10),
        ("", 0),
    ));
    let (dir, reports) = judged_at(&all, now).await;
    let v2 = of(&reports, "v2");
    assert_eq!(
        v2.batch.as_ref().map(|b| b.releases.clone()),
        Some(vec!["v2".to_owned()])
    );
    let q = QueryEngine::new(dir.path(), Limits::default());
    let per = sides(&q, "p", "production", None, now, DAYS).await.unwrap();
    let audience = crate::audience::read(&q, "p", now).await.unwrap();
    let before = verdict::compare_for(
        audience,
        "production",
        per.get("v2").unwrap(),
        per.get("v1"),
        v2.age_hours,
        &[],
    );
    assert!(before.verdict.is_some(), "{:?}", before.reasons);
    assert_eq!(
        v2.verdict, before.verdict,
        "{:?} / {:?}",
        v2.reasons, before.reasons
    );
}

/// #1031 (d): fewer than 30 sessions in the 7 days before a batch: the 28
/// days before are read instead.
#[tokio::test]
async fn a_quiet_week_before_widens_the_baseline_to_four_weeks() {
    let now = Utc::now();
    let mut all = sessions(
        "v1",
        now - chrono::Duration::days(15),
        40,
        ("a", 10),
        ("", 0),
    );
    all.extend(sessions(
        "v2",
        now - chrono::Duration::hours(30),
        40,
        ("a", 10),
        ("", 0),
    ));
    let (_dir, reports) = judged_at(&all, now).await;
    let baseline = of(&reports, "v2").baseline.clone().unwrap();
    assert_eq!(baseline.days, crate::verdict::WIDE_BASELINE_DAYS);
    assert!(
        baseline.sessions >= crate::stats::MIN_SESSIONS,
        "{baseline:?}"
    );
    // Nothing before v1 even over four weeks: it cannot be cleared.
    let v1 = of(&reports, "v1");
    assert_eq!(
        v1.verdict,
        Some(verdict::Verdict::Inconclusive),
        "{:?}",
        v1.reasons
    );
}

/// #1031 (e): a solo project (#1002, D-160) is still judged on sessions
/// alone: one person's five short releases make a batch on their sessions,
/// judged and said to be one person's.
#[tokio::test]
async fn a_solo_batch_is_judged_on_sessions_alone() {
    let now = midweek();
    let mut all = sessions(
        "v0",
        now - chrono::Duration::days(3),
        40,
        ("me", 1),
        ("", 0),
    );
    for k in 1..=5_i64 {
        let at = now - chrono::Duration::hours(2) + chrono::Duration::minutes(20 * (k - 1));
        all.extend(sessions(&format!("v{k}"), at, 6, ("me", 1), ("", 0)));
    }
    let (_dir, reports) = judged_at(&all, now).await;
    let r = of(&reports, "v5");
    assert!(r.audience.is_solo());
    assert_eq!(r.batch.as_ref().map(|b| b.releases.len()), Some(5));
    assert_eq!(
        r.verdict,
        Some(verdict::Verdict::Healthy),
        "{:?}",
        r.reasons
    );
    assert!(
        r.reasons
            .iter()
            .any(|x| x.contains("one person's sessions")),
        "{:?}",
        r.reasons
    );
}

/// #1031: the same 2 people on six short releases are 2 people, not 12.
/// Cut on summed users, the first five closed as a batch that then stayed
/// under the sample for good; cut on each person once, the six wait
/// together for more people or a day.
#[tokio::test]
async fn the_same_people_on_short_releases_are_counted_once_by_the_cut() {
    let now = midweek();
    let mut all = sessions(
        "v0",
        now - chrono::Duration::days(3),
        60,
        ("a", 12),
        ("", 0),
    );
    for k in 1..=6_i64 {
        let at = now - chrono::Duration::hours(3) + chrono::Duration::minutes(20 * (k - 1));
        all.extend(sessions(&format!("v{k}"), at, 6, ("same", 2), ("", 0)));
    }
    let (_dir, reports) = judged_at(&all, now).await;
    let batch = of(&reports, "v6").batch.clone().unwrap();
    assert_eq!(batch.releases.len(), 6, "{batch:?}");
    assert_eq!(of(&reports, "v1").batch, Some(batch));
}
