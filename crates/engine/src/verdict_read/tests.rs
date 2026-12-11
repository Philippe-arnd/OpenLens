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
    assert_eq!(
        next.as_ref().and_then(|k| k.previous_release.as_deref()),
        Some("v2")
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
