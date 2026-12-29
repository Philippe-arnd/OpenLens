//! Routes and event names of a map: what a push refuses, what a stored map
//! may still hold, and one meaning for a pattern everywhere.

use openlens_featuremap::{
    Entry, Feature, FeatureMap, MAX_STEPS, Resolver, parse, route_regex, stored,
};

fn with_routes(routes: &[&str]) -> FeatureMap {
    FeatureMap {
        version: 1,
        features: vec![Feature {
            key: "f".into(),
            name: "F".into(),
            success: Some("done".into()),
            entry: Entry {
                routes: routes.iter().map(|r| (*r).to_owned()).collect(),
                ..Entry::default()
            },
            ..Feature::default()
        }],
        ..FeatureMap::default()
    }
}

/// Every path of up to `depth` of these segments, each after a `/`.
fn paths_of(segments: &[&str], depth: usize) -> Vec<String> {
    let mut all = Vec::new();
    let mut longest = vec![String::new()];
    for _ in 0..depth {
        longest = longest
            .iter()
            .flat_map(|head| segments.iter().map(move |s| format!("{head}/{s}")))
            .collect();
        all.extend(longest.iter().cloned());
    }
    all
}

#[test]
fn one_path_is_read_as_the_queries_read_every_path() {
    let mut paths = paths_of(&["", "orgs", "1", "settings"], 4);
    paths.extend(["", "orgs", "orgs/1"].map(String::from));
    let mut routes = paths_of(&["orgs", "settings", "*", ":id"], 3);
    routes.extend(["/", "/orgs/", "/orgs/*/"].map(String::from));
    for route in &routes {
        let map = with_routes(&[route.as_str()]);
        let regex = regex::Regex::new(&route_regex(route)).unwrap();
        for path in &paths {
            assert_eq!(
                map.feature_for_path(path).is_some(),
                regex.is_match(path),
                "{route} on {path:?}"
            );
        }
    }
    let map = with_routes(&["/orgs/*/settings"]);
    assert_eq!(map.feature_for_path("/orgs/1/settings"), Some("f"));
    assert_eq!(map.feature_for_path("/orgs/1/billing"), None);
    assert_eq!(with_routes(&["/docs/*"]).feature_for_path("/docs"), None);
}

#[test]
fn a_route_of_any_character_compiles_and_matches_itself() {
    let ascii: String = ('!'..='~').filter(|c| !"/*:'\\".contains(*c)).collect();
    let routes = ["/équipe/:id", "/日本/語", "/a<b>c", ascii.as_str()];
    let routes: Vec<String> = routes
        .iter()
        .map(|r| format!("/{}", r.trim_start_matches('/')))
        .collect();
    let refs: Vec<&str> = routes.iter().map(String::as_str).collect();
    let map = with_routes(&refs);
    let resolver = Resolver::new(&map).expect("every pattern compiles");
    for path in ["/équipe/7", "/日本/語", "/a<b>c", routes[3].as_str()] {
        assert_eq!(
            resolver.feature(None, Some(path), None),
            Some("f"),
            "{path}"
        );
        assert_eq!(map.feature_for_path(path), Some("f"), "{path}");
    }
    assert_eq!(resolver.feature(None, Some("/equipe/7"), None), None);
    // A browser sends the encoded path: the push says what to add.
    let p = parse(
        "features:\n  - key: a\n    name: A\n    success: x\n    entry: {routes: ['/équipe']}\n",
    );
    assert!(p.map.is_some(), "{:?}", p.issues);
    assert!(
        p.issues.iter().any(|i| i.level == "warning"
            && i.path == "features[0].entry.routes[0]"
            && i.message.contains("`/%C3%A9quipe`")),
        "{:?}",
        p.issues
    );
    let both = parse(
        "features:\n  - key: a\n    name: A\n    success: x\n    entry: {routes: ['/équipe', '/%C3%A9quipe']}\n",
    );
    assert!(both.issues.iter().all(|i| !i.path.contains("routes")));
}

/// What a push refuses and a stored map may hold: `(map, path of the error)`.
fn refused() -> Vec<(String, &'static str)> {
    let base = "features:\n  - key: a\n    name: A\n    entry: {routes: ['/a']}\n";
    let many: Vec<String> = (0..=MAX_STEPS).map(|i| format!("s{i}")).collect();
    vec![
        (
            base.replace("/a", "/files/*.pdf"),
            "features[0].entry.routes[0]",
        ),
        (
            base.replace("/a", "/blog/post-*"),
            "features[0].entry.routes[0]",
        ),
        (
            format!("churn_event: \"cancelled \"\n{base}"),
            "churn_event",
        ),
        (
            format!("churn_event: \"can\\u0001celled\"\n{base}"),
            "churn_event",
        ),
        (
            format!("{base}    success: \" saved\"\n"),
            "features[0].success",
        ),
        (
            format!("{base}    steps: [ok, \"open \"]\n"),
            "features[0].steps[1]",
        ),
        (
            format!("{base}    steps: [\"op\\u0001en\"]\n"),
            "features[0].steps[0]",
        ),
        (
            format!("{base}    steps: [{}]\n", many.join(", ")),
            "features[0].steps",
        ),
    ]
}

#[test]
fn a_map_that_would_silently_match_nothing_is_refused() {
    for (yaml, path) in refused() {
        let p = parse(&yaml);
        assert!(p.map.is_none(), "accepted: {yaml}");
        assert!(
            p.issues
                .iter()
                .any(|i| i.level == "error" && i.path == path),
            "{yaml}: {:?}",
            p.issues
        );
    }
    let ok = parse(
        "churn_event: cancelled\nfeatures:\n  - key: a\n    name: A\n    success: saved\n    steps: [open, fill]\n    entry: {routes: ['/a/*', '/*', '/b/:id', '/c/*/d']}\n",
    );
    assert!(ok.map.is_some(), "{:?}", ok.issues);
}

#[test]
fn a_map_stored_before_a_check_still_reads() {
    for (yaml, _) in refused() {
        let m = stored(&yaml).expect("still read");
        assert_eq!(m.features.len(), 1, "{yaml}");
        assert!(Resolver::new(&m).is_some(), "{yaml}");
        assert!(m.feature_sql().contains("regexp_like"), "{yaml}");
    }
    assert!(stored("not a map").is_none());
}
