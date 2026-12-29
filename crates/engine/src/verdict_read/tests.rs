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

/// The board's comparison kept for a while (#748) is the one computed now
/// on the same data; while it is kept, new data does not move it, and the
/// report (read now) sees that data at once.
#[tokio::test]
async fn the_kept_comparison_is_the_one_computed_now() {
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

    let kept = compare_latest(&q, "p", scope, &r.releases, now)
        .await
        .unwrap();
    let judged = compare_latest_now(&q, "p", scope, &r.releases, now)
        .await
        .unwrap();
    assert!(kept.as_ref().is_some_and(|k| k.release == "v2"), "{kept:?}");
    assert_eq!(json(&kept), json(&judged));

    // A second error group lands in v2.
    w.append(&events("v2", 29, Some("RangeError: y is too large"), "b"))
        .unwrap();
    w.flush().unwrap();
    let again = compare_latest(&q, "p", scope, &r.releases, now)
        .await
        .unwrap();
    assert_eq!(json(&again), json(&kept), "the comparison is the one kept");
    let fresh = compare_latest_now(&q, "p", scope, &r.releases, now)
        .await
        .unwrap();
    let new_errors = |x: &Option<Report>| x.as_ref().map_or(0, |r| r.current.new_errors.len());
    assert!(new_errors(&fresh) > new_errors(&kept), "{fresh:?}");

    // Another day is another key: read now, with the new group.
    let tomorrow = now + chrono::Duration::days(1);
    let next = compare_latest(&q, "p", scope, &r.releases, tomorrow)
        .await
        .unwrap();
    let next_now = compare_latest_now(&q, "p", scope, &r.releases, tomorrow)
        .await
        .unwrap();
    assert_eq!(json(&next), json(&next_now));
    assert!(new_errors(&next) > new_errors(&kept));
}

/// The first event of an old release is the first one within the days read,
/// which move on: the kept comparison is not made again for that.
#[tokio::test]
async fn the_comparison_is_kept_while_the_days_read_move_on() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut first = events("v1", 72, None, "a");
    first.extend(events("v2", 30, None, "a"));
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
    let now = Utc::now();
    let key = |of: &str, minutes: i64| {
        let mut all = r.releases.clone();
        let moved = all.iter_mut().find(|r| r.release == of).unwrap();
        let first = crate::board_window::parse_local(&moved.first_seen, "UTC").unwrap();
        let first = first + chrono::Duration::minutes(minutes);
        moved.first_seen = first.format("%Y-%m-%d %H:%M").to_string();
        latest_key(&scope, &all, now).unwrap()
    };
    assert_eq!(key("v1", 0), key("v1", 1));
    assert_ne!(key("v2", 0), key("v2", 1), "the days before it are others");
}

/// The board's comparison of production at `now`, from the releases stored.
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
    compare_latest(q, "p", scope, &r.releases, now)
        .await
        .unwrap()
}

/// A new release is another key (#748): the board compares it at
/// once, within the same day, instead of showing what was kept for the
/// release before.
#[tokio::test]
async fn a_new_release_is_compared_at_once() {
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
    let s = sides(&q, "p", "production", None, (Utc::now(), 2), ("v1", &[]))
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

/// `release` of `events` compared with `against` at `now`; `touched` are
/// the features each release changed.
async fn compared(
    events: &[Event],
    now: DateTime<Utc>,
    release: &str,
    against: &Against,
    touched: &HashMap<String, Vec<String>>,
) -> Option<Report> {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(events).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let r = crate::releases::releases(&q, "p", "UTC", Some("production"), &[], &[])
        .await
        .unwrap();
    let scope = Scope {
        environment: "production",
        tz: &r.timezone,
        map: None,
        goals: &[],
        touched,
    };
    compare_release(&q, "p", scope, &r.releases, release, against, now)
        .await
        .unwrap()
}

/// v0 for a day two weeks ago, v1 three days ago, v2 an hour ago with 3
/// sessions, one of them with an error.
fn three_releases(now: DateTime<Utc>) -> Vec<Event> {
    let ago = |hours: i64| now - Duration::hours(hours);
    let mut all = sessions("v0", ago(14 * 24), 50, ("a", 10), ("RangeError: old", 5));
    all.extend(sessions(
        "v1",
        ago(72),
        60,
        ("a", 12),
        ("RangeError: old", 3),
    ));
    all.extend(sessions("v2", ago(1), 3, ("a", 3), ("TypeError: new", 1)));
    all
}

fn check<'a>(r: &'a Report, key: &str) -> &'a verdict::Check {
    r.checks.iter().find(|c| c.key == key).unwrap()
}

/// #1145: three sessions give the numbers, with the wide interval that
/// says how little they show; no word, whatever the numbers.
#[tokio::test]
async fn three_sessions_are_numbers_with_a_wide_interval_and_no_word() {
    let now = Utc::now();
    let r = compared(
        &three_releases(now),
        now,
        "v2",
        &Against::default(),
        &HashMap::new(),
    )
    .await
    .unwrap();
    assert!(r.verdict.is_none() && r.finding.is_none());
    assert_eq!(r.reasons, [verdict::NOT_ANALYSED]);
    let errors = check(&r, "error_rate");
    assert_eq!((errors.n, errors.n_previous), (Some(3), Some(60)));
    let (lo, hi) = errors.interval.unwrap();
    assert!(hi - lo > 0.5, "{errors:?}");
    assert!(lo < errors.difference.unwrap() && errors.difference.unwrap() < hi);
    // Its new error group, listed with its count.
    assert!(r.checks.iter().any(|c| c.kind == "errors"), "{r:?}");
    let base = r.baseline.unwrap();
    assert_eq!((base.days, base.sessions), (BASELINE_DAYS, 60));
}

/// #1145: the caller chooses what to compare with, and the report says
/// what it was and which releases changed what since.
#[tokio::test]
async fn the_caller_chooses_the_days_or_the_release_compared_with() {
    let now = Utc::now();
    let all = three_releases(now);
    let touched = HashMap::from([
        ("v1".to_owned(), vec!["export".to_owned()]),
        (
            "v2".to_owned(),
            vec!["export".to_owned(), "billing".to_owned()],
        ),
    ]);
    let of = async |against: Against| compared(&all, now, "v2", &against, &touched).await;
    let month = of(Against::Days(28)).await.unwrap();
    let base = month.baseline.clone().unwrap();
    assert_eq!((base.days, base.sessions, &base.release), (28, 110, &None));
    assert_eq!(
        month.previous_release.as_deref(),
        Some("the 28 days before")
    );
    assert_eq!(
        month.touched_by.get("export").cloned().unwrap_or_default(),
        ["v1", "v2"]
    );
    assert_eq!(
        month.touched_by.get("billing").cloned().unwrap_or_default(),
        ["v2"]
    );
    let v0 = of(Against::Release("v0".into())).await.unwrap();
    let base = v0.baseline.clone().unwrap();
    assert_eq!((base.sessions, base.release.as_deref()), (50, Some("v0")));
    assert_eq!(v0.previous_release.as_deref(), Some("v0"));
    // A release nobody ran: nothing to compare.
    assert!(of(Against::Release("v9".into())).await.is_none());
    // The first release: its numbers alone.
    let first = compared(&all, now, "v0", &Against::default(), &touched)
        .await
        .unwrap();
    assert!(first.previous.is_none() && check(&first, "error_rate").previous.is_none());
}

/// A session still open may complete its task yet: it is not counted for
/// it, on either side of the comparison, and stays among the sessions.
#[tokio::test]
async fn a_task_still_open_is_not_counted_as_not_completed() {
    let map = openlens_featuremap::parse(
        "features:\n  - key: pay\n    name: Pay\n    success: paid\n    entry: { routes: ['/pay'] }\n",
    )
    .map
    .unwrap();
    let now = Utc::now();
    let mut all = sessions("v2", now - Duration::hours(2), 3, ("a", 3), ("", 0));
    for e in all.iter_mut().filter(|e| e.event == "$click") {
        e.event = "paid".into();
    }
    let open = now - Duration::minutes(5);
    all.extend(sessions("v2", open, 2, ("b", 2), ("", 0)));
    for e in &mut all {
        e.path = Some("/pay".into());
    }
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(&all).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let map = Some((&map, 1));
    let of_release = sides(&q, "p", "production", map, (now, 2), ("v2", &[]))
        .await
        .unwrap();
    let days = (now - Duration::days(1), now);
    let of_days = period::read(&q, "p", "production", map, now, days)
        .await
        .unwrap();
    for side in [of_release.get("v2").unwrap(), &of_days] {
        assert_eq!(side.sessions, 5, "{side:?}");
        let pay = side.features.iter().find(|f| f.feature == "pay").unwrap();
        assert_eq!((pay.sessions, pay.succeeded), (3, 3), "{side:?}");
    }
    // Without a success event, the share with a completed task leaves the
    // open sessions out too, and only that share (D-252).
    let of_release = sides(&q, "p", "production", None, (now, 2), ("v2", &[]))
        .await
        .unwrap();
    let of_days = period::read(&q, "p", "production", None, now, days)
        .await
        .unwrap();
    for side in [of_release.get("v2").unwrap(), &of_days] {
        assert_eq!((side.sessions, side.value().started), (5, 3), "{side:?}");
    }
}

/// A release that just came out keeps its routes, its hosts and its new
/// errors beside older and busier releases, however many they are.
#[tokio::test]
async fn busier_releases_never_hide_what_a_new_one_does() {
    let busy = ["alpha", "beta", "gamma", "delta"];
    let words = [
        "login", "search", "export", "upload", "invite", "settings", "billing", "report",
    ];
    let mut all = Vec::new();
    let mut add = |release: &str, word: &str, count: i64, users: &[&str]| {
        let mut event = |user: &str, name: &str, props: serde_json::Value| {
            let mut e = crate::whole::tests::event(user, release, name);
            e.uuid = format!("{release}-{word}-{user}-{name}");
            e.release = Some(release.into());
            e.properties = props.to_string();
            all.push(e);
        };
        let mut props = serde_json::json!({
            "http.request.method": "GET", "http.response.status_code": 200,
            "count": count, "sum": 1, "max": 0.05, "bucket_counts": [count],
        });
        props["http.route"] = format!("/api/{word}").into();
        event("$server", "$request_stats", props.clone());
        props["server.address"] = format!("{word}.example.com").into();
        event("$server", "$client_stats", props);
        for user in users {
            let message = format!("{release} {word} failed");
            event(user, "$error", serde_json::json!({ "$message": message }));
        }
    };
    for release in busy {
        for word in words {
            add(release, word, 1_000, &["ann", "bob"]);
        }
    }
    add("omega", "login", 3, &["ann"]);
    let (_dir, q) = crate::whole::tests::engine(&all, 20);
    for others in [&busy[..1], &busy[..]] {
        let compared = ("omega", others);
        let s = sides(&q, "p", "production", None, (Utc::now(), 2), compared)
            .await
            .unwrap();
        let new = s.get("omega").unwrap();
        assert_eq!((new.routes.len(), new.dependencies.len()), (1, 1));
        assert_eq!(new.routes[0].requests, 3);
        // The busiest of each of the others are there too.
        assert!(others.iter().all(|r| !s[*r].routes.is_empty()), "{s:?}");
    }
    let compared = ("omega", &busy[..1]);
    let s = sides(&q, "p", "production", None, (Utc::now(), 2), compared)
        .await
        .unwrap();
    assert_eq!(s["omega"].new_errors.len(), 1);
    assert_eq!(s["alpha"].new_errors.len(), words.len());
}
