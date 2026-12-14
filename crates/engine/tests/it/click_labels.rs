//! Clicks named by their element, not by the feature their page's route
//! gives them (#988, D-158).

use super::*;

/// On a page a route gives to `board`, clicks on buttons with no
/// `data-feature` are named by their author label, else their text, else
/// their tag, with `board` as their feature; a click whose element names
/// a feature keeps it as its label.
#[tokio::test]
async fn route_fallback_clicks_are_named_by_their_element() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let rows: [(&str, Option<&str>, &str, usize); 5] = [
        ("$pageview", None, "{}", 1),
        (
            "$click",
            None,
            r#"{"$tag":"button","$label":"Delete task"}"#,
            6,
        ),
        ("$click", None, r#"{"$tag":"button"}"#, 4),
        ("$click", None, r#"{"$tag":"a","$text":"Help"}"#, 3),
        (
            "$click",
            Some("save"),
            r#"{"$tag":"button","$label":"Save the card","$text":"Save"}"#,
            2,
        ),
    ];
    let mut evs = Vec::new();
    for (i, (name, feature, props, times)) in rows.iter().enumerate() {
        for k in 0..*times {
            let e = E {
                user: "ann",
                role: "member",
                session: "s1",
                event: name,
                mins_ago: 30 - (i * 6 + k) as i64,
                feature: *feature,
                release: "v1",
                props,
            };
            let mut ev = mk(&e, i * 10 + k);
            ev.path = Some("/app".into());
            evs.push(ev);
        }
    }
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let map = parse(
        "features:\n  - key: board\n    name: Board\n    entry: { routes: ['/app'] }\n  - key: save\n    name: Save\n    entry: { selectors: ['[data-feature=\"save\"]'] }\n",
    )
    .map
    .unwrap();
    let pages = openlens_engine::pages(
        &q,
        "p",
        &openlens_engine::source(Some(&map)),
        &Filters::default(),
        None,
    )
    .await
    .unwrap();
    let spots = &pages[0].hotspots;
    let named = |label: &str| spots.iter().find(|h| h.label == label);
    assert!(
        spots.iter().all(|h| h.label != "board"),
        "a page's feature names no element: {spots:?}"
    );
    for label in ["Delete task", "button", "Help"] {
        let h = named(label).unwrap_or_else(|| panic!("{label} missing: {spots:?}"));
        assert_eq!(h.feature.as_deref(), Some("board"), "{h:?}");
    }
    assert!(named("Delete task").unwrap().clicks > named("button").unwrap().clicks);
    let save = named("save").unwrap_or_else(|| panic!("{spots:?}"));
    assert_eq!(save.feature.as_deref(), Some("save"));

    // Without a map, nothing falls back: the same author labels name the
    // clicks.
    let plain = openlens_engine::pages(
        &q,
        "p",
        &openlens_engine::source(None),
        &Filters::default(),
        None,
    )
    .await
    .unwrap();
    let spots = &plain[0].hotspots;
    assert!(
        spots
            .iter()
            .any(|h| h.label == "Delete task" && h.feature.is_none())
    );
}
