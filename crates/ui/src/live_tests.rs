use super::*;
use openlens_engine::commands::alerts::{Status, UptimeIncident};
use openlens_engine::{FeatureErrors, LiveToday};

fn p() -> ProjectInfo<'static> {
    ProjectInfo {
        id: "d",
        name: "D",
        key: "k",
    }
}

fn f() -> Filters {
    Filters {
        environment: "production".into(),
        tz: "UTC".into(),
        ..Filters::default()
    }
}

fn ev(event: &str, path: &str) -> EventRow {
    EventRow {
        timestamp: "2026-11-26 07:54:00".into(),
        uuid: "e1".into(),
        event: event.into(),
        distinct_id: "u1".into(),
        role: None,
        path: Some(path.into()),
        feature: None,
        release: None,
        session_id: None,
        browser: None,
    }
}

/// The checks of an app in `state`, which answered `ms`.
fn uptime(state: &'static str, ms: Option<i64>) -> Uptime {
    Uptime {
        status: Status {
            state,
            since: None,
            open: Vec::new(),
            maintenance: Vec::new(),
            failing_channels: Vec::new(),
            last_event: None,
            stopped_alerts: 0,
        },
        url: ms.map(|_| "https://shop.example".into()),
        avail: (None, None),
        windows: Vec::new(),
        maintenance_left_out: (0, 0),
        maintenance: Vec::new(),
        ms: (ms, ms),
        incidents: Vec::new(),
        last: ms
            .map(|ms| (1_800_000_000, true, Some(200), Some(ms), None))
            .into_iter()
            .collect(),
        unread: Vec::new(),
    }
}

fn page(l: &Live, u: &Uptime, more: bool) -> String {
    let view = LiveView {
        live: l,
        uptime: u,
        bar: &Board::default(),
        names: &BTreeMap::from([("search".to_owned(), "Search".to_owned())]),
        people: &Default::default(),
        more,
    };
    render(live(&p(), &f(), &view))
}

fn busy() -> Live {
    Live {
        users_5m: 1,
        users_30m: 1,
        all_visitors_5m: 3,
        all_visitors_30m: 7,
        minutes: vec![
            LiveMinute {
                start: 60,
                users: 1,
                all_visitors: 4,
                over: true,
            },
            LiveMinute {
                start: 120,
                users: 0,
                all_visitors: 2,
                over: false,
            },
        ],
        today: Some(LiveToday {
            day: "2026-11-26".into(),
            users: 5,
            all_visitors: 41,
        }),
        features: vec![("search".into(), 1, 6)],
        releases: vec![("v2.4".into(), 1, 7)],
        pages: vec![("/a<b>".into(), 1, 7)],
        events: vec![ev("$pageview", "/")],
        ..Live::default()
    }
}

/// Nobody: the page says since when, and the three checks stay.
#[test]
fn a_quiet_live_page_shows_one_explained_empty_state() {
    let quiet = Live {
        events: vec![ev("$pageview", "/")],
        ..Live::default()
    };
    let up = uptime("up", Some(180));
    let html = page(&quiet, &up, false);
    assert_eq!(html.matches("Nobody since").count(), 1);
    assert!(html.contains("live-dot off"));
    assert!(
        html.contains("Nobody since 26 Nov 2026 at 07:54"),
        "the reason says since when: {html}"
    );
    assert!(html.contains("/p/d/settings/install"));
    for check in [
        "The app answers",
        "in 180 ms",
        "No session with an error",
        "No alert is open",
    ] {
        assert!(html.contains(check), "{check} stays: {html}");
    }
    assert!(
        !html.contains("style=")
            && !crate::palette_script::without_palette(&html).contains("<script")
    );
    // Traffic: the number, and the dot is on.
    let html = page(&busy(), &up, false);
    assert!(!html.contains("Nobody since") && !html.contains("live-dot off"));
    assert!(html.contains("class=\"live-dot\""));
    assert!(html.contains("<strong>3</strong> people in the last 5 minutes"));
    assert!(html.contains("41 today (5 logged in)"), "{html}");
    // Only visitors, no user: people are there (#1168).
    let visitors = Live {
        all_visitors_30m: 2,
        ..Live::default()
    };
    let html = page(&visitors, &up, false);
    assert!(!html.contains("Nobody since") && html.contains("today cannot be counted now"));
}

/// Without an address, or when the checks cannot be read, the first check
/// says so; it is never fine by default, and the errors stay.
#[test]
fn a_check_that_nobody_can_read_is_not_fine() {
    let none = page(&busy(), &uptime("off", None), false);
    assert!(none.contains("Nobody asks the app whether it answers"));
    assert!(none.contains("/p/d/settings#project") && !none.contains("The app answers"));

    // Nobody knows whether an outage is open: not "the app answers" either.
    let mut lost = uptime("up", Some(180));
    lost.unread = vec!["incidents"];
    let html = page(&busy(), &lost, false);
    assert!(html.contains("The checks of the app cannot be read now"));
    assert!(html.contains("The open alerts cannot be read now"));
    assert!(html.contains("No session with an error"));
    assert!(!html.contains("The app answers") && !html.contains("No alert is open"));
    lost.unread = vec!["checks"];
    let html = page(&busy(), &lost, false);
    assert!(!html.contains("The app answers") && html.contains("No alert is open"));

    let mut failed = uptime("up", Some(180));
    failed.last = vec![(1_800_000_000, false, Some(502), Some(90), None)];
    let html = page(&busy(), &failed, false);
    assert!(html.contains("The last check got no good answer"));
    assert!(!html.contains("The app answers"));
}

/// The app is up since the end of its last outage; an open alert is not a
/// date of that kind.
#[test]
fn up_since_comes_from_the_last_outage() {
    let mut u = uptime("up", Some(180));
    let outage = |rule: &str, end| UptimeIncident {
        rule: rule.into(),
        start: end - 600,
        end: Some(end),
        minutes: 10,
        cause: "no answer".into(),
        planned: false,
    };
    // 2026-11-26 07:54 UTC, and an alert closed later.
    u.incidents = vec![
        outage("rule:orders", 1_795_680_000),
        outage("down", 1_795_679_640),
    ];
    assert_eq!(u.up_since(), Some(1_795_679_640));
    u.status.state = "down";
    assert_eq!(u.up_since(), None, "it is down now");
}

/// An alert of a rule opens the rule, any other opens Uptime.
#[test]
fn an_open_alert_leads_to_what_opened_it() {
    let mut u = uptime("up", Some(180));
    u.status.open = vec![
        ("rule:new-error:ab12".into(), 0, "<i>boom</i>".into()),
        ("cert".into(), 0, "It ends soon".into()),
    ];
    let html = page(&busy(), &u, false);
    assert!(html.contains("2 alerts are open"));
    assert!(
        html.contains("href=\"/p/d/rules#rule-new-error\""),
        "{html}"
    );
    assert!(html.contains("<a href=\"/p/d/uptime\">It ends soon</a>"));
    assert!(!html.contains("<i>boom"), "a cause is a value");
}

#[test]
fn errors_say_on_which_feature() {
    let on = |feature: Option<&str>, sessions| FeatureErrors {
        feature: feature.map(str::to_owned),
        errors: sessions,
        sessions,
    };
    let mut l = busy();
    l.errors_30m = 4;
    l.error_sessions_30m = 3;
    l.errors_by_feature = vec![on(Some("checkout"), 3)];
    let html = page(&l, &uptime("up", Some(180)), false);
    assert!(html.contains("3 sessions with an error"));
    assert!(html.contains("all on <a href=\"/p/d/features/checkout\">"));
    l.errors_by_feature.push(on(None, 1));
    let html = page(&l, &uptime("up", Some(180)), false);
    assert!(!html.contains("all on") && html.contains("1 on no feature"));
}

/// The events are sentences, and what an app sends stays a value.
#[test]
fn the_latest_events_are_sentences() {
    let mut l = busy();
    l.events = vec![
        ev("$pageview", "/a<script>"),
        ev("$error", "/pay"),
        ev("order <b>", "/pay"),
    ];
    let html = page(&l, &uptime("up", Some(180)), false);
    assert!(html.contains("Opened <code>/a&lt;script&gt;</code>"));
    assert!(html.contains("Met an error on <code>/pay</code>"));
    assert!(html.contains("Sent <code>order &lt;b&gt;</code>"));
}

/// *Roles and pages* is a link with its state in the address: the page
/// loads again every 10 seconds.
#[test]
fn the_fold_is_in_the_address() {
    let closed = page(&busy(), &uptime("up", Some(180)), false);
    assert!(closed.contains("live?more=1&amp;env=production#more"));
    assert!(closed.contains("aria-expanded=\"false\"") && !closed.contains("/a&lt;b&gt;"));
    let open = page(&busy(), &uptime("up", Some(180)), true);
    assert!(open.contains("aria-expanded=\"true\"") && open.contains("/a&lt;b&gt;"));
    assert!(open.contains("href=\"/p/d/live?env=production#more\""));
}
