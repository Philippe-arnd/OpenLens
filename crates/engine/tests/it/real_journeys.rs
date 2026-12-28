//! The journeys people really take, exported as a test spec (#1093,
//! D-248).

use super::*;
use openlens_engine::real_journeys::{COVER, export};

const NOTES_MAP: &str = include_str!("../../../../examples/notes-ssr/openlens.features.yaml");
const NOTES_SPEC: &str = include_str!("../../../../examples/notes-ssr/e2e/journeys.json");

/// `(event, own feature, path, properties)`.
type Moment<'a> = (&'a str, Option<&'a str>, &'a str, &'a str);

/// One session of `user`, its moments a minute apart.
fn session(evs: &mut Vec<Event>, user: &str, env: &str, moments: &[Moment<'_>]) {
    for (i, (event, feature, path, props)) in moments.iter().enumerate() {
        let id = format!("s-{user}");
        let e = E {
            user,
            role: "member",
            session: &id,
            event,
            mins_ago: 100 - i as i64,
            feature: *feature,
            release: "v1",
            props,
        };
        let mut ev = mk(&e, i);
        ev.path = Some((*path).into());
        ev.environment = env.into();
        evs.push(ev);
    }
}

fn stored(evs: &[Event]) -> (tempfile::TempDir, QueryEngine) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    (dir, q)
}

/// What the Notes example sends when people use it gives the spec its
/// test runs on (`examples/notes-ssr/e2e`): the format and the example
/// cannot drift apart.
#[tokio::test]
async fn the_notes_example_is_tested_on_a_spec_the_export_gives() {
    let write: &[Moment<'_>] = &[
        ("$pageview", None, "/", "{}"),
        ("$click", Some("write-note"), "/", "{}"),
        ("$pageview", None, "/notes/new", "{}"),
        ("$click", Some("write-note"), "/notes/new", "{}"),
        ("$pageview", None, "/", "{}"),
        ("note_saved", None, "/", "{}"),
    ];
    // Back to the notes without saving.
    let leave: &[Moment<'_>] = &[
        ("$pageview", None, "/", "{}"),
        ("$pageview", None, "/notes/new", "{}"),
        ("$pageview", None, "/", "{}"),
    ];
    let search: &[Moment<'_>] = &[
        ("$pageview", None, "/", "{}"),
        ("$click", Some("search"), "/", "{}"),
        ("$pageview", None, "/search", "{}"),
        ("$click", Some("search"), "/search", "{}"),
        ("$pageview", None, "/search", "{}"),
        ("search_done", None, "/search", r#"{"hits":2}"#),
    ];
    let mut evs = Vec::new();
    for i in 0..13 {
        let moments = match i {
            0..=5 => write,
            6..=7 => leave,
            _ => search,
        };
        session(&mut evs, &format!("u{i}"), "production", moments);
    }
    let (_d, q) = stored(&evs);
    let map = parse(NOTES_MAP).map.unwrap();
    let out = export(&q, "p", Some(&map), &Filters::default())
        .await
        .unwrap();
    let got = serde_json::to_value(&out).unwrap();
    let want: serde_json::Value = serde_json::from_str(NOTES_SPEC).unwrap();
    for key in ["version", "environment", "days", "sessions", "sampled"] {
        assert_eq!(got[key], want[key], "{key}: {got}");
    }
    assert_eq!(got["notes"], want["notes"], "{got}");
    for (g, w) in out
        .successes
        .iter()
        .zip(want["successes"].as_array().unwrap())
    {
        assert_eq!(g.event, w["event"], "{g:?}");
        assert_eq!(g.sessions, w["sessions"], "{g:?}");
        assert!(g.covered >= COVER, "{g:?}");
        assert_eq!(g.paths.len(), 1, "{g:?}");
        let (p, w) = (serde_json::to_value(&g.paths[0]).unwrap(), &w["paths"][0]);
        for key in ["id", "sessions", "followed", "succeeded", "steps"] {
            assert_eq!(p[key], w[key], "{key}: {p}");
        }
    }
    assert_eq!(out.successes.len(), 2);
}

const MAP: &str = "features:\n  - key: order\n    name: Order\n    success: paid\n    entry: { routes: ['/orders/:id/pay'] }\n";

/// Whatever the events hold, the spec holds only names the authors gave,
/// and only what three people did. Other environments stay out.
#[tokio::test]
async fn the_spec_holds_no_personal_data() {
    let mut evs = Vec::new();
    for i in 0..4 {
        let (user, path) = (format!("jane{i}@example.org"), format!("/orders/A-{i}/pay"));
        let order = path.as_str();
        let label = format!(r#"{{"$tag":"a","$label":"Plan of Jane {i}"}}"#);
        let env = if i == 3 { "staging" } else { "production" };
        session(
            &mut evs,
            &user,
            env,
            &[
                ("$pageview", None, "/team/jane-doe", "{}"),
                ("$click", None, "/team/jane-doe", label.as_str()),
                (
                    "$click",
                    None,
                    "/team/jane-doe",
                    r#"{"$tag":"a","$text":"Jane Doe","$id":"row-jane","$href":"/u/jane"}"#,
                ),
                ("$pageview", None, order, "{}"),
                (
                    "$click",
                    None,
                    order,
                    r#"{"$tag":"button","$label":"Pay now","$text":"Pay 40 for Jane"}"#,
                ),
                ("paid", None, order, r#"{"amount":40}"#),
            ],
        );
    }
    // A server sends one without a session.
    let mut alone = evs.last().unwrap().clone();
    alone.uuid = "server-1".into();
    alone.session_id = None;
    alone.environment = "production".into();
    evs.push(alone);
    let (_d, q) = stored(&evs);
    let map = parse(MAP).map.unwrap();
    let out = export(&q, "p", Some(&map), &Filters::default())
        .await
        .unwrap();
    assert_eq!(out.sessions, 3, "{out:?}");
    let s = &out.successes[0];
    assert_eq!((s.sessions, s.without_session), (3, 1), "{s:?}");
    let steps = &s.paths[0].steps;
    let pages: Vec<&str> = steps.iter().map(|s| s.page.as_str()).collect();
    assert_eq!(pages, ["/:id/:id", "/orders/:id/pay"]);
    assert_eq!(steps[1].feature.as_deref(), Some("order"));
    assert!(steps[0].clicks.is_empty(), "{steps:?}");
    assert_eq!(steps[0].unnamed_clicks, 3);
    assert_eq!(steps[1].clicks[0].label.as_deref(), Some("Pay now"));
    let told = serde_json::to_string(&out).unwrap().to_lowercase();
    for private in ["jane", "a-1", "row-", "/u/", "amount"] {
        assert!(!told.contains(private), "{private}: {told}");
    }
}

#[tokio::test]
async fn without_a_success_event_the_spec_says_why_it_is_empty() {
    let (_d, q) = dataset();
    let out = export(&q, "p", None, &Filters::default()).await.unwrap();
    assert!(out.successes.is_empty());
    assert_eq!(out.notes.len(), 1, "{:?}", out.notes);
}
