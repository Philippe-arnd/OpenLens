//! What a reader's filters change: the team's own users, the time zone and
//! the environment.

use chrono::{Duration, Utc};
use openlens_engine::{Filters, board};
use openlens_query::{Limits, QueryEngine};
use openlens_storage::{FlushPolicy, Writer};

use super::{E, mk};

/// The team's own users (`identify(id, { internal: true })`) are left out
/// of the board unless asked for.
#[tokio::test]
async fn internal_users_are_left_out_unless_included() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let e = |user, event, props| E {
        user,
        role: "member",
        session: user,
        event,
        mins_ago: 10,
        feature: None,
        release: "v1",
        props,
    };
    let rows = [
        e("customer", "$identify", "{}"),
        e("customer", "$pageview", "{}"),
        e("dev", "$identify", r#"{"$internal":true}"#),
        e("dev", "$pageview", r#"{"$internal":true}"#),
    ];
    let evs: Vec<_> = rows.iter().enumerate().map(|(i, e)| mk(e, i)).collect();
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let b = board(&q, "p", &Filters::default(), None).await.unwrap();
    assert_eq!(b.users.mau, 1, "the team is left out by default");
    let all = Filters {
        internal: true,
        ..Filters::default()
    };
    let b = board(&q, "p", &all, None).await.unwrap();
    assert_eq!(b.users.mau, 2);
}

/// Days are the reader's days (D-137): an event at 00:30 UTC belongs to the
/// day before in Los Angeles.
#[tokio::test]
async fn days_follow_the_readers_time_zone() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let now = Utc::now();
    let mut at = now.date_naive().and_hms_opt(0, 30, 0).unwrap().and_utc();
    if at > now {
        at -= Duration::days(1);
    }
    let e = E {
        user: "tz",
        role: "member",
        session: "tz",
        event: "$pageview",
        mins_ago: (now - at).num_minutes(),
        feature: None,
        release: "v1",
        props: "{}",
    };
    w.append(&[mk(&e, 0)]).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let day = |tz: &str| Filters {
        tz: tz.into(),
        ..Filters::default()
    };
    let utc = board(&q, "p", &day("UTC"), None).await.unwrap();
    let la = board(&q, "p", &day("America/Los_Angeles"), None)
        .await
        .unwrap();
    let paris = board(&q, "p", &day("Europe/Paris"), None).await.unwrap();
    let d = |b: &openlens_engine::Board| {
        b.dau_series
            .iter()
            .map(|(d, _)| d.clone())
            .collect::<Vec<_>>()
    };
    let utc_day = at.date_naive();
    assert_eq!(d(&utc), vec![utc_day.to_string()]);
    assert_eq!(d(&la), vec![(utc_day - Duration::days(1)).to_string()]);
    assert_eq!(d(&paris), vec![utc_day.to_string()]);
    // A name that is not a time zone is refused, not interpolated.
    assert!(board(&q, "p", &day("x'; DROP"), None).await.is_err());
}

/// By environment, the breakdown drops the environment filter and shows
/// every environment side by side (regression: #310 bound it as `$env`).
#[tokio::test]
async fn breakdown_by_environment_shows_every_environment() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let e = E {
        user: "u1",
        role: "admin",
        session: "s1",
        event: "$pageview",
        mins_ago: 5,
        feature: None,
        release: "1.0",
        props: "{}",
    };
    let mut staging = mk(&e, 1);
    staging.environment = "staging".into();
    w.append(&[mk(&e, 0), staging]).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let rows = openlens_engine::breakdown(&q, "p", None, &Filters::default(), "environment")
        .await
        .unwrap();
    let mut envs: Vec<Option<String>> = rows.into_iter().map(|r| r.value).collect();
    envs.sort();
    assert_eq!(envs, [Some("production".into()), Some("staging".into())]);
}
