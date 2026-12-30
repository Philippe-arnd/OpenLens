//! What `errors.list` gives to act on a group: its browsers, the recorded
//! sessions to watch, the open next action about it, and the text for a
//! coding agent, which names nobody.

use openlens_engine::Window;
use openlens_engine::commands::errors::{List, ListInput};
use openlens_engine::commands::{Caller, Command, Host};
use openlens_engine::errors::list::ErrorList;

use super::users_rule::Mixed;
use super::*;

/// An event of `user`, `mins_ago`, with `props`.
fn event(user: &str, session: &str, event: &str, mins_ago: i64, props: &str) -> Event {
    let e = E {
        user,
        role: "member",
        session,
        event,
        mins_ago,
        feature: None,
        release: "v1",
        props,
    };
    mk(&e, 0)
}

fn error(user: &str, session: &str, message: &str, mins_ago: i64) -> Event {
    let props = serde_json::json!({"$message": message, "$source": "https://app.test/a.js:1:2"});
    event(user, session, "$error", mins_ago, &props.to_string())
}

fn visit(user: &str, session: &str, mins_ago: i64, browser: Option<&str>) -> Event {
    let props = browser.map_or_else(
        || "{}".to_owned(),
        |b| serde_json::json!({"$browser": b}).to_string(),
    );
    event(user, session, "$pageview", mins_ago, &props)
}

/// A host with `evs`, and a recording of each of `recorded`.
fn host(evs: &[Event], recorded: &[&str]) -> Mixed {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(evs).unwrap();
    w.flush().unwrap();
    for session in recorded {
        let chunk = serde_json::value::RawValue::from_string("[{\"type\":2}]".into()).unwrap();
        openlens_replay::append(dir.path(), "p", session, "ann", 0, &chunk, Utc::now()).unwrap();
    }
    let q = QueryEngine::new(dir.path(), Limits::default());
    Mixed::of(dir, q)
}

async fn listed(host: &Mixed) -> ErrorList {
    let input = ListInput {
        project: "p".into(),
        ..ListInput::default()
    };
    let list = List::run(host, &Caller::default(), input).await.unwrap();
    assert!(list.unread.is_empty(), "{:?}", list.unread);
    list
}

#[tokio::test]
async fn a_group_counts_its_sessions_per_browser() {
    let evs = [
        visit("ann", "s1", 100, Some("Firefox")),
        visit("ann", "s1", 99, Some("Firefox")),
        error("ann", "s1", "boom", 98),
        error("ann", "s1", "boom", 97),
        visit("bob", "s2", 90, Some("Firefox")),
        error("bob", "s2", "boom", 89),
        visit("cid", "s3", 80, Some("Mobile Safari")),
        error("cid", "s3", "boom", 79),
        // Its page views do not say the browser.
        visit("dan", "s4", 70, None),
        error("dan", "s4", "quiet", 69),
        // A session without an error is in no group.
        visit("eve", "s5", 60, Some("Chrome")),
    ];
    let list = listed(&host(&evs, &[])).await;
    let browsers = |message: &str| -> Vec<(Option<String>, i64)> {
        let g = list.groups.iter().find(|g| g.group.sample == message);
        let all = g.unwrap().browsers.clone().unwrap();
        all.into_iter().map(|b| (b.browser, b.sessions)).collect()
    };
    assert_eq!(
        browsers("boom"),
        [
            (Some("Firefox".to_owned()), 2),
            (Some("Mobile Safari".to_owned()), 1)
        ]
    );
    assert_eq!(browsers("quiet"), [(None, 1)]);
}

#[tokio::test]
async fn only_recorded_sessions_are_given_to_watch() {
    let mut evs = vec![error("ann", "lost", "never recorded", 10)];
    for n in 1..=6 {
        let session = format!("rec-{n}");
        evs.push(error("ann", &session, "boom", n * 100));
        evs.push(error("ann", &session, "boom", n * 100 - 5));
    }
    // The latest one was not recorded.
    let recorded = ["rec-2", "rec-3", "rec-4", "rec-5"];
    let list = listed(&host(&evs, &recorded)).await;
    let watch = |message: &str| {
        let g = list.groups.iter().find(|g| g.group.sample == message);
        g.unwrap().watch.clone()
    };
    assert!(watch("never recorded").is_empty());
    let boom = watch("boom");
    let sessions: Vec<&str> = boom.iter().map(|w| w.session.as_str()).collect();
    assert_eq!(sessions, ["rec-2", "rec-3", "rec-4"]);
    // The first time the error came in the session.
    let first = evs
        .iter()
        .find(|e| e.session_id.as_deref() == Some("rec-2"));
    let first = first
        .unwrap()
        .timestamp
        .format("%Y-%m-%dT%H:%M")
        .to_string();
    assert!(boom[0].at.starts_with(&first), "{boom:?} {first}");
}

#[tokio::test]
async fn the_text_for_an_agent_names_nobody() {
    let mut evs = vec![
        visit("person-ann", "session-ann", 100, Some("Firefox")),
        error("person-ann", "session-ann", "no order for person-ann", 98),
    ];
    for e in &mut evs {
        e.account = Some("Planted Account".into());
        e.path = Some("/orders/a81/person-ann".into());
    }
    let list = listed(&host(&evs, &["session-ann"])).await;
    let g = &list.groups[0];
    assert_eq!(g.group.last_user.as_deref(), Some("person-ann"));
    let said = &g.agent_text;
    for id in ["person-ann", "session-ann", "Planted Account", "a81"] {
        assert!(!said.contains(id), "{id} is in {said}");
    }
    for part in [
        "no order for",
        "https://app.test/a.js",
        "`v1`",
        "/orders/:id",
        "1 (times), 1 (sessions), 1 (users)",
        "/p/p/errors",
    ] {
        assert!(said.contains(part), "{part} is not in {said}");
    }
}

/// On a long period with as many groups as a list holds, the oldest days are
/// in the curve too: each point adds up to the sessions of the group.
#[tokio::test]
async fn a_long_period_keeps_its_oldest_days() {
    const DAYS: i64 = 300;
    // Letters only: the numbers of a message are masked in its group.
    let names: Vec<String> = ('a'..='t').map(|c| format!("boom {c}{c}{c}")).collect();
    let mut evs = Vec::new();
    for day in 1..=DAYS {
        for (n, name) in names.iter().enumerate() {
            evs.push(error("ann", &format!("s{day}-{n}"), name, day * 24 * 60));
        }
    }
    let today = Utc::now().date_naive();
    let input = ListInput {
        project: "p".into(),
        filters: Filters {
            window: Window::Range {
                from: today - Duration::days(DAYS),
                to: today - Duration::days(1),
            },
            ..Filters::default()
        },
        ..ListInput::default()
    };
    let list = List::run(&host(&evs, &[]), &Caller::default(), input)
        .await
        .unwrap();
    assert!(list.unread.is_empty(), "{:?}", list.unread);
    assert_eq!(list.groups.len(), names.len());
    for g in &list.groups {
        let days = g.days.as_ref().unwrap();
        assert!(days.iter().all(|n| *n > 0), "{}: {days:?}", g.group.sample);
        assert_eq!(days.iter().sum::<i64>(), DAYS, "{}", g.group.sample);
        assert_eq!(g.group.sessions, DAYS);
    }
}

/// Only an action whose subject is the group: one with its words in the
/// title is about something else.
#[tokio::test]
async fn the_open_action_about_a_group_is_told() {
    let evs = [
        error("ann", "s1", "boom", 98),
        error("ann", "s1", "other", 97),
    ];
    let host = host(&evs, &[]);
    let first = listed(&host).await;
    let boom = first.groups.iter().find(|g| g.group.sample == "boom");
    let fingerprint = &boom.unwrap().group.fingerprint;
    let tracked = |id: &str, kind: &str, subject: &str| {
        serde_json::json!({
            "id": id, "since": "2026-12-01", "approved": "2026-12-01",
            "finding": {"kind": kind, "subject": subject, "title": "Repair other",
                "evidence": [], "links": []},
        })
    };
    let stored = serde_json::json!([
        tracked("a1", "error", fingerprint),
        tracked("a2", "finding", "f-1")
    ]);
    host.meta()
        .set_project_setting("p", "actions", &stored.to_string())
        .unwrap();
    for g in listed(&host).await.groups {
        let id = g.action.map(|a| a.id);
        let about = (g.group.sample == "boom").then(|| "a1".to_owned());
        assert_eq!(id, about, "{}", g.group.sample);
    }
}
