//! Sessions by agents (#1094, D-233): counted apart, with their task
//! success, and in no number about people.

use chrono::Utc;
use openlens_engine::agent_visitors::{AGENT_ENVIRONMENT, read};
use openlens_engine::{Filters, board};
use openlens_event::Event;
use openlens_featuremap::parse;

use super::lifecycle::{ev, store};

const MAP: &str = "features:
  - key: checkout
    name: Checkout
    entry: { routes: ['/checkout'] }
    success: paid
";

/// `e` as ingestion files the event of an agent found `by`.
fn agent(e: Event, name: &str, by: &str) -> Event {
    let marks = format!(r#""$agent":"{name}","$agent_by":"{by}""#);
    let rest = e.properties.trim_start_matches('{').to_owned();
    let sep = if rest == "}" { "" } else { "," };
    Event {
        environment: AGENT_ENVIRONMENT.into(),
        properties: format!("{{{marks}{sep}{rest}"),
        ..e
    }
}

fn people() -> Vec<Event> {
    (0..4)
        .flat_map(|i| {
            let (u, s) = (format!("u{i}"), format!("s{i}"));
            [
                ev(&u, "$identify", &s, 60, "/checkout", "{}"),
                ev(&u, "$pageview", &s, 59, "/checkout", "{}"),
                ev(&u, "paid", &s, 58, "/checkout", "{}"),
            ]
        })
        .collect()
}

/// A signed agent that pays, another that does not, an automated browser,
/// and a person's own session driven by their agent.
fn agents() -> Vec<Event> {
    let mut v = Vec::new();
    for (s, done) in [("a1", true), ("a2", false)] {
        v.push(agent(
            ev("x", "$pageview", s, 50, "/checkout", "{}"),
            "agent.example",
            "signature",
        ));
        if done {
            v.push(agent(
                ev("x", "paid", s, 49, "/checkout", "{}"),
                "agent.example",
                "signature",
            ));
        }
    }
    v.push(agent(
        ev("robot", "$pageview", "a3", 40, "/checkout", "{}"),
        "unknown",
        "automation",
    ));
    v.push(agent(
        ev("u0", "$pageview", "a4", 30, "/checkout", "{}"),
        "unknown",
        "claim",
    ));
    v
}

#[tokio::test]
async fn agents_are_counted_apart_and_change_no_number_about_people() {
    let map = parse(MAP).map.unwrap();
    let f = Filters::default();
    let (_d1, alone) = store(&people());
    let mut all = people();
    all.extend(agents());
    let (_d2, mixed) = store(&all);
    let a = board(&alone, "p", &f, Some((&map, 1))).await.unwrap();
    let b = board(&mixed, "p", &f, Some((&map, 1))).await.unwrap();
    assert_eq!(
        (a.users.dau, a.users.anonymous),
        (b.users.dau, b.users.anonymous)
    );
    assert_eq!(a.sessions.count, b.sessions.count);
    assert_eq!(a.sessions.value, b.sessions.value);
    assert_eq!(a.detail.releases[0].sessions, b.detail.releases[0].sessions);
    assert!(
        a.aside.agent_visitors.is_none(),
        "no block without an agent"
    );

    let v = b.aside.agent_visitors.expect("the board shows the agents");
    assert_eq!(v.sessions, 4);
    let row = |name: &str, by: &str| {
        v.agents
            .iter()
            .find(|r| r.agent == name && r.by == by)
            .unwrap_or_else(|| panic!("{name} {by}: {v:?}"))
    };
    let signed = row("agent.example", "signature");
    assert_eq!((signed.value.started, signed.value.completed), (2, 1));
    assert_eq!(row("unknown", "automation").sessions, 1);
    assert_eq!(row("unknown", "claim").sessions, 1);
    assert_eq!((v.value.started, v.value.completed), (4, 1));
}

#[tokio::test]
async fn controls_without_a_name_are_listed_with_who_clicked_them() {
    let icon = r#"{"$tag":"button","$unnamed":"nav > button.close"}"#;
    let evs = vec![
        ev("u1", "$click", "s1", 20, "/cart", icon),
        ev("u2", "$click", "s2", 19, "/cart", icon),
        agent(
            ev("x", "$click", "a1", 18, "/cart", icon),
            "unknown",
            "automation",
        ),
        ev(
            "u1",
            "$click",
            "s1",
            17,
            "/cart",
            r#"{"$tag":"button","$text":"Pay"}"#,
        ),
    ];
    let (_d, q) = store(&evs);
    let v = read(&q, "p", None, 30, Utc::now()).await.unwrap();
    assert_eq!(v.unnamed_controls.len(), 1, "{v:?}");
    let c = &v.unnamed_controls[0];
    assert_eq!(
        (c.path.as_str(), c.element.as_str()),
        ("/cart", "nav > button.close")
    );
    assert_eq!((c.clicks, c.agent_clicks, c.sessions), (3, 1, 3));
}

/// The same button of ten orders is one control to name, not ten.
#[tokio::test]
async fn a_control_is_one_whatever_the_id_in_its_address() {
    let icon = r#"{"$tag":"button","$unnamed":"nav > button.close"}"#;
    let evs: Vec<Event> = (0..10)
        .map(|i| {
            let (s, path) = (format!("s{i}"), format!("/orders/{i}"));
            ev("u1", "$click", &s, 20, &path, icon)
        })
        .collect();
    let (_d, q) = store(&evs);
    let v = read(&q, "p", None, 30, Utc::now()).await.unwrap();
    let told: Vec<_> = v
        .unnamed_controls
        .iter()
        .map(|c| (c.path.as_str(), c.clicks))
        .collect();
    assert_eq!(told, [("/orders/:id", 10)]);
}
