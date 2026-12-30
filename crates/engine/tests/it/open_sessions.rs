//! A session still open counts for no task yet (D-252): it stays in the
//! sessions and the errors of the board, and joins its completion 30
//! minutes after its last event. The same on the board, its curves, its
//! releases, the flags, the goals, the portfolio and the agents' sessions.

use openlens_engine::agent_visitors::AGENT_ENVIRONMENT;
use openlens_engine::commands::portfolio::Outcomes;
use openlens_engine::goals::kpi_values;
use openlens_engine::{Filters, FullBoard, TaskValue, board};
use openlens_event::Event;
use openlens_featuremap::parse;

use super::lifecycle::{ev, store};

/// Four sessions that are over: three used the checkout and two paid. Three
/// more are still on it, one of them met an error. All carry a flag; an
/// agent made the same ones beside them.
fn events() -> Vec<Event> {
    let mut evs = Vec::new();
    for i in 0..4 {
        let (u, s) = (format!("over{i}"), format!("s-over{i}"));
        let path = if i < 3 { "/checkout" } else { "/" };
        evs.push(ev(&u, "$pageview", &s, 60, path, "{}"));
        if i < 2 {
            evs.push(ev(&u, "paid", &s, 58, path, "{}"));
        }
    }
    for i in 0..3 {
        let (u, s) = (format!("open{i}"), format!("s-open{i}"));
        evs.push(ev(&u, "$pageview", &s, 45, "/checkout", "{}"));
        evs.push(ev(&u, "$pageview", &s, 5, "/checkout", "{}"));
    }
    evs.push(ev("open0", "$error", "s-open0", 4, "/checkout", "{}"));
    for e in &mut evs {
        e.flags = Some("beta".into());
    }
    let agents: Vec<Event> = evs
        .iter()
        .map(|e| Event {
            uuid: format!("agent-{}", e.uuid),
            session_id: e.session_id.as_ref().map(|s| format!("agent-{s}")),
            environment: AGENT_ENVIRONMENT.into(),
            properties: r#"{"$agent":"unknown","$agent_by":"automation"}"#.into(),
            ..e.clone()
        })
        .collect();
    evs.extend(agents);
    evs
}

/// The value everywhere the board gives one, by name.
fn values(b: &FullBoard) -> Vec<(&'static str, i64, i64)> {
    let of = |name, v: TaskValue| (name, v.started, v.completed);
    let days = &b.curves.as_ref().unwrap().series;
    let agents = b.aside.agent_visitors.as_ref().unwrap();
    vec![
        of("board", b.sessions.value),
        (
            "curves",
            days.iter().map(|d| d.value.started).sum(),
            days.iter().map(|d| d.value.completed).sum(),
        ),
        of("release", b.detail.releases[0].value),
        of("flag", b.aside.flag_cohorts[0].with.value),
        of("agents", agents.value),
    ]
}

/// Every session is still counted where no task is asked about.
fn all_sessions(b: &FullBoard) {
    assert_eq!(b.sessions.count, 7);
    assert_eq!(b.detail.releases[0].sessions, 7);
    assert_eq!(b.aside.flag_cohorts[0].with.sessions, 7);
    assert_eq!(b.aside.agent_visitors.as_ref().unwrap().sessions, 7);
    for rate in [
        b.sessions.error_rate,
        b.detail.releases[0].error_rate,
        b.aside.flag_cohorts[0].with.error_rate,
    ] {
        assert!((rate - 1.0 / 7.0).abs() < 1e-9, "{rate}");
    }
}

#[tokio::test]
async fn an_open_session_is_in_no_task_completion() {
    let map = parse(
        "features:\n  - key: checkout\n    name: Checkout\n    entry: { routes: ['/checkout'] }\n    success: paid\n",
    )
    .map
    .unwrap();
    let (_dir, q) = store(&events());
    let b = board(&q, "p", &Filters::default(), Some((&map, 1)))
        .await
        .unwrap();
    for (surface, started, completed) in values(&b) {
        assert_eq!((started, completed), (3, 2), "{surface}");
    }
    all_sessions(&b);
    let rate = b.sessions.value.rate;
    assert!(b.sessions.value.completion && rate.is_some());
    assert_eq!(Outcomes::of(&b).value, rate, "the portfolio");
    assert_eq!(kpi_values(&b, "task_completion").0, rate, "a goal");
}

/// Without a success event, only the share of sessions with a completed
/// task leaves the open ones out.
#[tokio::test]
async fn an_open_session_is_not_in_the_share_with_a_completed_task() {
    let map = parse(
        "features:\n  - key: checkout\n    name: Checkout\n    entry: { routes: ['/checkout'] }\n",
    )
    .map
    .unwrap();
    let (_dir, q) = store(&events());
    let b = board(&q, "p", &Filters::default(), Some((&map, 1)))
        .await
        .unwrap();
    assert!(!b.sessions.value.completion);
    for (surface, started, completed) in values(&b) {
        assert_eq!((started, completed), (4, 3), "{surface}");
    }
    all_sessions(&b);
}
