//! The default period of a page (D-373): the last 28 whole days against
//! the 28 before, with today apart.

use super::*;
use openlens_engine::Window;

/// Noon UTC, `days` days before today.
pub(super) fn noon(days: i64) -> chrono::DateTime<Utc> {
    (Utc::now().date_naive() - Duration::days(days))
        .and_hms_opt(12, 0, 0)
        .unwrap()
        .and_utc()
}

/// One event of `user` at `ts`, on `search`, in a session of its own.
pub(super) fn ev(user: &str, event: &str, ts: chrono::DateTime<Utc>, properties: &str) -> Event {
    Event {
        uuid: format!("{user}-{event}-{}", ts.timestamp()),
        project: "p".into(),
        event: event.into(),
        distinct_id: user.into(),
        session_id: Some(format!("{user}-{}", ts.timestamp())),
        timestamp: ts,
        received_at: ts,
        url: None,
        path: Some("/".into()),
        feature: Some("search".into()),
        role: None,
        account: None,
        plan: None,
        environment: "production".into(),
        release: Some("v1".into()),
        flags: None,
        properties: properties.into(),
    }
}

pub(super) fn store(evs: &[Event]) -> (tempfile::TempDir, QueryEngine) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    (dir, q)
}

pub(super) fn on(window: Window) -> Filters {
    Filters {
        window,
        ..Filters::default()
    }
}

/// Views and answers over ten weeks, none today. Both people sign in the
/// first time they come.
fn weeks() -> Vec<Event> {
    let mut evs = vec![
        ev("ann", "$identify", noon(60), "{}"),
        ev("bob", "$identify", noon(10), "{}"),
    ];
    for (user, days) in [
        ("ann", 60),
        ("ann", 40),
        ("ann", 20),
        ("bob", 10),
        ("ann", 3),
    ] {
        evs.push(ev(user, "$pageview", noon(days), "{}"));
        let level = if user == "ann" { 3 } else { 1 };
        let answer = format!(r#"{{"$level":{level}}}"#);
        evs.push(ev(user, "$mood", noon(days), &answer));
    }
    evs
}

#[tokio::test]
async fn an_event_of_today_changes_today_and_no_number_of_the_period() {
    let mut evs = weeks();
    let (_before, q) = store(&evs);
    let quiet = board(&q, "p", &on(Window::DEFAULT_PAGE), None)
        .await
        .unwrap();
    let w = quiet.window.as_ref().unwrap();
    assert_eq!((w.label.as_str(), w.days), ("Last 28 days", 28));
    assert!(w.until.is_some(), "it ends as today starts");
    // Two people in the last 28 days, one of them in the 28 before.
    let before = w.previous.as_ref().unwrap();
    assert_eq!((w.current.users, before.users), (2, 1));
    let curves = quiet.curves.as_ref().unwrap();
    assert_eq!((curves.current().len(), curves.previous().len()), (28, 28));
    let yesterday = noon(1).date_naive().to_string();
    assert_eq!(curves.series.last().unwrap().day, yesterday);
    let life = quiet.aside.lifecycle.as_ref().unwrap();
    assert!(life.total.retention.is_some(), "as in a window until now");

    // Just after midnight, so it is in the past at any hour.
    let start = noon(0) - Duration::hours(12);
    evs.push(ev("cleo", "$identify", start, "{}"));
    evs.push(ev("cleo", "$pageview", start, "{}"));
    let (_after, q) = store(&evs);
    let busy = board(&q, "p", &on(Window::DEFAULT_PAGE), None)
        .await
        .unwrap();
    let today = |b: &openlens_engine::FullBoard| b.today.clone().unwrap().users;
    assert_eq!((today(&quiet), today(&busy)), (0, 1));
    let period = |b: &openlens_engine::FullBoard| {
        serde_json::json!([
            b.window,
            b.sessions,
            b.features,
            b.curves,
            b.aside.mood,
            b.roles
        ])
    };
    assert_eq!(period(&quiet), period(&busy));
    // The rolling hours do count it, and have no today of their own.
    let rolling = board(&q, "p", &on(Window::Rolling), None).await.unwrap();
    assert!(rolling.sessions.count > 0 && rolling.today.is_none());
}

/// The portfolio reads a week, whatever the board's period (D-149).
#[tokio::test]
async fn the_portfolio_keeps_its_7_days() {
    let (_d, q) = store(&weeks());
    let month = board(&q, "p", &on(Window::DEFAULT_PAGE), None)
        .await
        .unwrap();
    let week = board(&q, "p", &on(Window::Rolling), None).await.unwrap();
    let of_a_week = serde_json::json!([week.sessions, week.aside.mood]);
    assert_eq!(
        serde_json::json!([month.sessions_7d, month.mood_7d]),
        of_a_week
    );
    assert_ne!(
        serde_json::json!([month.sessions, month.aside.mood]),
        of_a_week,
        "28 days of them"
    );
}

#[tokio::test]
async fn data_younger_than_the_period_are_not_compared() {
    let (_d, q) = store(&[
        ev("ann", "$pageview", noon(9), "{}"),
        ev("bob", "$pageview", noon(2), "{}"),
    ]);
    let b = board(&q, "p", &on(Window::DEFAULT_PAGE), None)
        .await
        .unwrap();
    let w = b.window.as_ref().unwrap();
    assert_eq!(w.label, format!("Since {}", noon(9).date_naive()));
    assert_eq!((w.days, w.current.users), (9, 2));
    let json = serde_json::to_value(w).unwrap();
    assert!(json.get("previous").is_none(), "absent, not zero: {json}");
    let curves = b.curves.as_ref().unwrap();
    assert_eq!((curves.current().len(), curves.previous().len()), (9, 0));
    // Seven days are there, and the seven before them are not.
    let week = board(&q, "p", &on(Window::Whole { days: 7 }), None)
        .await
        .unwrap();
    let w = week.window.as_ref().unwrap();
    assert_eq!((w.label.as_str(), w.current.users), ("Last 7 days", 1));
    assert!(w.previous.is_none());

    // The first day of a project: today is all there is.
    let start = noon(0) - Duration::hours(12);
    let (_d, q) = store(&[ev("ann", "$pageview", start, "{}")]);
    let b = board(&q, "p", &on(Window::DEFAULT_PAGE), None)
        .await
        .unwrap();
    let w = b.window.as_ref().unwrap();
    assert_eq!((w.label.as_str(), w.current.users), ("Today so far", 1));
    assert!(w.until.is_none() && w.previous.is_none());
}

/// In a zone off UTC the first day is the zone's, from the first moment.
#[tokio::test]
async fn the_first_day_is_the_readers() {
    // 23:00 UTC is already the next day in Tokyo.
    let late = noon(5) + Duration::hours(11);
    let (dir, q) = store(&[ev("ann", "$pageview", late, "{}")]);
    let tokyo = Filters {
        tz: "Asia/Tokyo".into(),
        ..on(Window::DEFAULT_PAGE)
    };
    let since = async |days: i64| {
        let b = board(&q, "p", &tokyo, None).await.unwrap();
        let w = b.window.as_ref().unwrap();
        assert_eq!(w.label, format!("Since {}", noon(days).date_naive()));
        assert_eq!(w.current.users, 1);
    };
    // Before it is rolled up, only its UTC day is known.
    since(5).await;
    let day = late.date_naive();
    let features = openlens_engine::rollups::day_features(None);
    let named = day.to_string();
    let tables = q.rollup_day("p", &named, None, &features);
    let tables = tables.await.unwrap();
    let erased = openlens_storage::rollup::erasures(dir.path(), "p");
    assert!(openlens_storage::rollup::write(dir.path(), "p", day, erased, &tables).unwrap());
    since(4).await;
}

fn error(message: &str, ts: chrono::DateTime<Utc>) -> Event {
    let props = serde_json::json!({ "$message": message, "$source": "/app.js:1:2" });
    let mut e = ev("ann", "$error", ts, &props.to_string());
    e.uuid = format!("{message}-{}", ts.timestamp());
    e
}

/// The Errors page and the board read the same days for the same filters,
/// and refuse the same periods with the same words.
#[tokio::test]
async fn errors_read_the_days_of_the_board() {
    let start = noon(0) - Duration::hours(12);
    let mut evs = weeks();
    evs.extend([
        error("before both", noon(70)),
        error("the period before", noon(40)),
        error("in the period", noon(10)),
        error("of today", start),
    ]);
    let (_d, q) = store(&evs);
    let src = openlens_engine::source(None);
    let report = async |f: &Filters| {
        openlens_engine::errors_report(&q, "p", &src, f, openlens_engine::Origin::All).await
    };
    let said = |r: &openlens_engine::ErrorsReport| {
        let mut all: Vec<String> = r.groups.iter().map(|g| g.sample.clone()).collect();
        all.sort();
        all
    };
    let day = |n: i64| noon(n).date_naive();
    let windows = [
        Window::DEFAULT_PAGE,
        Window::Whole { days: 7 },
        Window::Range {
            from: day(45),
            to: day(30),
        },
        Window::Range {
            from: day(12),
            to: day(0),
        },
        Window::Since {
            release: "v1".into(),
        },
    ];
    for tz in ["UTC", "Asia/Tokyo"] {
        for window in windows.clone() {
            // A range ends on the reader's today at the latest, and that of
            // Tokyo is never before the one of UTC.
            let f = Filters {
                tz: tz.into(),
                ..on(window)
            };
            let b = board(&q, "p", &f, None).await.unwrap();
            let (w, r) = (b.window.as_ref().unwrap(), report(&f).await.unwrap());
            assert_eq!(
                (&r.period.since, &r.period.until, r.period.days),
                (&w.since, &w.until, w.days),
                "{f:?}"
            );
            assert_eq!(r.period.label, w.label);
        }
    }

    let month = report(&on(Window::DEFAULT_PAGE)).await.unwrap();
    assert_eq!(said(&month), ["in the period"]);
    assert_eq!(
        (month.period.from, month.period.to),
        (day(28).to_string(), day(1).to_string())
    );
    let past = report(&on(windows[2].clone())).await.unwrap();
    assert_eq!(said(&past), ["the period before"]);
    let today = Window::Range {
        from: day(0),
        to: day(0),
    };
    assert_eq!(said(&report(&on(today)).await.unwrap()), ["of today"]);
    // What asks for no period keeps its 30 days until now.
    let kept = report(&Filters::default()).await.unwrap();
    assert_eq!(said(&kept), ["in the period", "of today"]);

    for (from, to) in [(5, 9), (500, 20), (3, -3)] {
        let f = on(Window::Range {
            from: day(from),
            to: day(to),
        });
        let refused = board(&q, "p", &f, None).await.err().unwrap().to_string();
        let same = report(&f).await.err().unwrap().to_string();
        assert_eq!(same, refused);
    }
}
