//! The board's rolling window (#1030, D-161) on stored events: it reads
//! the period blocks over the last 7 × 24 hours and compares them
//! with those before, whatever the releases, which are markers on
//! it; one release stays readable with `since` (D-060). Every other
//! caller keeps the fixed windows.

use super::*;
use openlens_engine::Window;

fn ev(n: usize, release: Option<&str>, user: usize, hours_ago: i64) -> Event {
    ev_at(n, release, user, Utc::now() - Duration::hours(hours_ago))
}

fn ev_at(n: usize, release: Option<&str>, user: usize, ts: chrono::DateTime<Utc>) -> Event {
    // One session per user and instant, named from the event's own time
    // rather than from how long ago it was when the row was built (#693).
    Event {
        uuid: format!("w-{n}"),
        project: "p".into(),
        event: "$pageview".into(),
        distinct_id: format!("u{user}"),
        session_id: Some(format!("s{user}-{}", ts.timestamp())),
        timestamp: ts,
        received_at: ts,
        url: None,
        path: Some("/".into()),
        feature: None,
        role: None,
        account: None,
        plan: None,
        environment: "production".into(),
        release: release.map(Into::into),
        flags: None,
        properties: "{}".into(),
    }
}

fn store(rows: &[(Option<&str>, std::ops::Range<usize>, i64)]) -> (tempfile::TempDir, QueryEngine) {
    let now = Utc::now();
    let at: Vec<_> = rows
        .iter()
        .map(|(r, users, h)| (*r, users.clone(), now - Duration::hours(*h)))
        .collect();
    store_at(&at)
}

fn store_at(
    rows: &[(Option<&str>, std::ops::Range<usize>, chrono::DateTime<Utc>)],
) -> (tempfile::TempDir, QueryEngine) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut evs = Vec::new();
    for (release, users, ts) in rows {
        for u in users.clone() {
            let n = evs.len();
            evs.push(ev_at(n, *release, u, *ts));
        }
    }
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    (dir, q)
}

/// The users of the period before the window.
fn before(w: &openlens_engine::BoardWindow) -> i64 {
    w.previous.as_ref().unwrap().users
}

/// The last 7 × 24 hours.
fn rolling() -> Filters {
    Filters {
        window: Window::Rolling,
        ..Filters::default()
    }
}

/// The rolling window is the last 7 days whether the current release is
/// an hour or three days old (#1030); `since` still reads one release.
#[tokio::test]
async fn the_rolling_window_is_the_last_7_days_whatever_the_current_release() {
    // v1 for weeks, then v2 about three days ago, which now has all the
    // traffic. Every event is at noon UTC sharp, counted from yesterday's
    // noon, so none sits near a day boundary whatever the hour the test
    // runs at.
    let now = Utc::now();
    let noon = (now.date_naive() - Duration::days(1))
        .and_hms_opt(12, 0, 0)
        .unwrap()
        .and_utc();
    let (_d, q) = store_at(&[
        (Some("v1"), 0..4, noon - Duration::days(19)),
        (Some("v1"), 0..2, noon - Duration::days(4)),
        (Some("v2"), 0..4, noon - Duration::days(2)),
        (Some("v2"), 0..4, noon),
    ]);
    let b = board(&q, "p", &rolling(), None).await.unwrap();
    let w = b.window.as_ref().unwrap();
    assert!(w.release.is_none(), "no release anchors the window");
    assert_eq!(w.days, 7);
    assert_eq!(w.label, "Last 7 days");
    // v1's sessions of five days ago are in it, as in the fixed 7 days.
    let fixed = board(&q, "p", &Filters::default(), None).await.unwrap();
    assert!(fixed.window.is_none(), "fixed windows by default");
    assert_eq!(b.sessions.count, fixed.sessions.count);
    assert!(
        b.sessions_7d.is_none(),
        "the portfolio's week is the window"
    );
    // v2 went out in the window and is its marker; v1 came before it.
    let marked: Vec<&str> = w
        .releases_in_window
        .iter()
        .map(|m| m.release.as_str())
        .collect();
    assert_eq!(marked, ["v2"], "{:?}", w.releases_in_window);
    // The KPIs with their own windows do not move.
    assert_eq!(b.users.mau, fixed.users.mau);
    assert_eq!(b.users.known, fixed.users.known);

    // v3 an hour ago: the window does not shrink to that hour.
    let (_d3, q3) = store_at(&[
        (Some("v1"), 0..4, noon - Duration::days(19)),
        (Some("v1"), 0..2, noon - Duration::days(4)),
        (Some("v2"), 0..4, noon - Duration::days(2)),
        (Some("v2"), 0..4, noon),
        (Some("v3"), 0..4, now - Duration::hours(1)),
    ]);
    let fresh = board(&q3, "p", &rolling(), None).await.unwrap();
    let fw = fresh.window.as_ref().unwrap();
    assert_eq!(fw.days, w.days);
    assert!(fresh.sessions.count > b.sessions.count, "v3's on top");

    // `since` still reads one release: v2's, narrower than the 7 days.
    let on_v2 = Filters {
        window: Window::Since {
            release: "v2".into(),
        },
        ..Filters::default()
    };
    let one = board(&q, "p", &on_v2, None).await.unwrap();
    let ow = one.window.as_ref().unwrap();
    assert_eq!(ow.release.as_deref(), Some("v2"));
    assert!(ow.label.starts_with("Since v2 ("), "{}", ow.label);
    assert!(ow.days < w.days);
    assert!(one.sessions.count < b.sessions.count);
    // The same length before it holds v1's last two users only.
    assert!(ow.current.users > before(ow));
    assert!(before(ow) > 0);
    // A board filtered on one release already reads that release.
    let on_v1 = Filters {
        release: Some("v1".into()),
        ..rolling()
    };
    assert!(board(&q, "p", &on_v1, None).await.unwrap().window.is_none());
}

#[tokio::test]
async fn without_a_release_the_window_is_still_7_days_against_the_7_before() {
    let (_d, q) = store(&[(None, 0..3, 10 * 24), (None, 0..2, 2 * 24)]);
    let b = board(&q, "p", &rolling(), None).await.unwrap();
    let w = b.window.as_ref().unwrap();
    assert!(w.release.is_none());
    assert_eq!(w.days, 7);
    assert!(w.releases_in_window.is_empty());
    assert!(before(w) > w.current.users, "three users then two");
    assert!(w.current.users > 0);
}

#[tokio::test]
async fn a_date_range_or_a_past_release_narrows_the_period_blocks() {
    // v1 three weeks ago, v2 for the last two days.
    let (_d, q) = store(&[(Some("v1"), 0..3, 20 * 24), (Some("v2"), 0..2, 2 * 24)]);
    let today = Utc::now().date_naive();
    let range = Filters {
        window: Window::Range {
            from: today - Duration::days(21),
            to: today - Duration::days(10),
        },
        ..Filters::default()
    };
    let b = board(&q, "p", &range, None).await.unwrap();
    let w = b.window.as_ref().unwrap();
    assert_eq!(w.days, 12);
    assert!(w.label.starts_with("From "), "{}", w.label);
    assert!(w.until.is_some(), "a range in the past has an end");
    assert!(w.current.users > before(w), "v1's users, none before");
    assert_eq!(b.sessions.count, w.current.sessions.count);
    let recent = Filters {
        window: Window::Range {
            from: today - Duration::days(3),
            to: today,
        },
        ..Filters::default()
    };
    let r = board(&q, "p", &recent, None).await.unwrap();
    assert!(
        r.sessions.count < b.sessions.count,
        "two sessions, not three"
    );
    let picker = &r.window.as_ref().unwrap().releases;
    assert!(picker.contains(&"v1".to_owned()), "{picker:?}");
    // A past release ends where the next one starts.
    let on_v1 = Filters {
        window: Window::Since {
            release: "v1".into(),
        },
        ..Filters::default()
    };
    let p = board(&q, "p", &on_v1, None).await.unwrap();
    let pw = p.window.as_ref().unwrap();
    assert!(pw.label.starts_with("During v1"), "{}", pw.label);
    assert!(pw.until.is_some());
    // A range in the future is refused.
    let ahead = Filters {
        window: Window::Range {
            from: today,
            to: today + Duration::days(2),
        },
        ..Filters::default()
    };
    assert!(board(&q, "p", &ahead, None).await.is_err());
}

/// A range before today handed its period blocks back reads them from
/// there, not from the days, and still reads the blocks that end now
/// (#516, D-064).
#[tokio::test]
async fn a_past_range_reuses_its_kept_period_blocks() {
    let (dir, q) = store(&[(None, 0..3, 10 * 24)]);
    let today = Utc::now().date_naive();
    let range = Filters {
        window: Window::Range {
            from: today - Duration::days(12),
            to: today - Duration::days(1),
        },
        ..Filters::default()
    };
    let first = board(&q, "p", &range, None).await.unwrap();
    let kept = openlens_engine::PeriodBlocks::of(&first);
    // Late events on a day of the range, from new people.
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let late: Vec<Event> = (10..14).map(|u| ev(1000 + u, None, u, 5 * 24)).collect();
    w.append(&late).unwrap();
    w.flush().unwrap();
    let fresh = board(&q, "p", &range, None).await.unwrap();
    assert!(fresh.sessions.count > first.sessions.count);
    let long = openlens_engine::Long::of(&q, "p", &range, None).await;
    // Neither the server's requests nor what the browsers reported of them
    // are read again (D-480): their queries would fail here.
    let unread =
        q.failing_for_tests(&["AS route, sum(", "event = '$pageview' AND path IS NOT NULL"]);
    let reused = openlens_engine::board_reusing(&unread, "p", &range, None, Some(&kept), &long)
        .await
        .unwrap();
    assert!(reused.unread.is_empty(), "{:?}", reused.unread);
    assert_eq!(reused.server, first.server);
    assert_eq!(reused.capture_coverage, first.capture_coverage);
    assert_eq!(reused.sessions.count, first.sessions.count, "kept");
    assert_eq!(reused.dau_series, first.dau_series);
    // MAU ends now: it is read again.
    assert_eq!(reused.users.mau, fresh.users.mau);
    assert!(reused.users.mau > first.users.mau);
}

/// The recorded visits of the Heatmap page are looked for in the days of its
/// clicks, not always in the last 30 (#1519).
#[tokio::test]
async fn the_visits_of_a_page_are_those_of_the_period() {
    let (_dir, q) = store(&[
        (None, 0..1, 2 * 24),
        (None, 1..2, 10 * 24),
        (None, 2..3, 40 * 24),
    ]);
    let src = openlens_engine::source(None);
    let visits = async |window| {
        let f = Filters {
            window,
            ..Filters::default()
        };
        openlens_engine::sessions_on_path(&q, "p", &src, &f, "/")
            .await
            .unwrap()
    };
    let today = Utc::now().date_naive();
    let days = |from, to| Window::Range {
        from: today - Duration::days(from),
        to: today - Duration::days(to),
    };
    let of = async |window, user: &str| {
        let all = visits(window).await;
        assert_eq!(all.len(), 1, "{all:?}");
        assert!(all[0].starts_with(user), "{all:?}");
    };
    of(days(12, 8), "s1-").await;
    of(days(42, 38), "s2-").await;
    assert_eq!(visits(Window::Fixed).await.len(), 2, "the last 30 days");
}

#[tokio::test]
async fn the_portfolio_reads_the_last_7_days_right_after_a_release() {
    // An app in regular use on v1 over the last days, then v2 deployed an
    // hour ago with one visit so far (#953): the board's window and the
    // portfolio's Outcomes both hold the week's users and sessions
    // (D-161, D-149), not v2's one visit.
    let (_d, q) = store(&[
        (Some("v1"), 0..8, 3 * 24),
        (Some("v1"), 0..4, 2 * 24),
        (Some("v2"), 0..1, 1),
    ]);
    let b = board(&q, "p", &rolling(), None).await.unwrap();
    let w = b.window.as_ref().unwrap();
    assert!(w.release.is_none());
    assert!(w.current.users > 1, "{}", w.current.users);
    let o = openlens_engine::commands::portfolio::Outcomes::of(&b);
    assert!(o.reach > 1, "{o:?}");
    assert_eq!(o.sessions, b.sessions.count, "the same 7 days");
    assert!(o.value.is_some() && o.quality.is_some(), "{o:?}");
    assert!(o.not_enough_data.is_none());
    assert_eq!(
        o.window,
        openlens_engine::commands::portfolio::OUTCOMES_WINDOW
    );
}

#[tokio::test]
async fn a_week_without_sessions_says_so_instead_of_zero() {
    let outcomes = async |hours: i64| {
        let (_d, q) = store(&[(Some("v1"), 0..2, hours)]);
        let b = board(&q, "p", &rolling(), None).await.unwrap();
        openlens_engine::commands::portfolio::Outcomes::of(&b)
    };
    // No session in the 7 days: no number, and why.
    let o = outcomes(10 * 24).await;
    assert!(o.value.is_none() && o.quality.is_none(), "{o:?}");
    assert!(
        o.not_enough_data
            .as_deref()
            .is_some_and(|why| why.contains("no session")),
        "{o:?}"
    );
    // Two sessions are a number, beside how many they are (D-212).
    let o = outcomes(2 * 24).await;
    assert_eq!((o.reach, o.sessions), (2, 2), "{o:?}");
    assert!(o.value.is_some() && o.quality.is_some(), "{o:?}");
    assert!(o.not_enough_data.is_none(), "{o:?}");
}
