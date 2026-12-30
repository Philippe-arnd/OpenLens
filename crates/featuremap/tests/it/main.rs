//! Integration tests for `openlens-featuremap`.

// Test helpers may unwrap: a failure here is a test failure.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod churn_window;
mod routes;

use openlens_featuremap::{
    MAX_CHANGED_FILES, MAX_EVENTS, MAX_FEATURE_EVENTS, MAX_PATHS, MAX_PROPS, MAX_REQUIRED,
    code_path_matches, features_of_file, parse, route_regex, to_yaml, touched_features, valid_prop,
};

const EXAMPLE: &str = include_str!("../../../../docs/schema/features.example.yaml");

#[test]
fn the_documented_example_is_valid() {
    let p = parse(EXAMPLE);
    assert!(p.map.is_some(), "{:?}", p.issues);
    assert!(p.issues.iter().all(|i| i.level != "error"));
}

/// `set_feature` (#524) rewrites the stored map from its parsed form: what
/// it writes must read back as the same map.
#[test]
fn a_written_map_reads_back_the_same() {
    let m = parse(EXAMPLE).map.unwrap();
    let again = parse(&to_yaml(&m).unwrap());
    assert_eq!(again.map.as_ref(), Some(&m), "{:?}", again.issues);
}

#[test]
fn roles_resolve_first_match_wins_case_insensitive_with_wildcards() {
    let m = parse("roles:\n  - key: admin\n    match: [Owner, superadmin]\n  - key: member\n    match: ['team_*', user]\n")
        .map
        .unwrap();
    assert_eq!(m.resolve_role("OWNER"), Some("admin"));
    assert_eq!(m.resolve_role("team_paris"), Some("member"));
    assert_eq!(m.resolve_role("guest"), None);
}

/// Plans (#712, D-113): matched like roles, ordered lowest first, and paid
/// only when the map says so.
#[test]
fn plans_tell_upgrades_from_downgrades_and_never_guess_paid() {
    let m = parse(
        "plans:\n  - key: free\n    match: [free, Trial]\n    paid: false\n  - key: pro\n    match: ['pro*']\n  - key: team\n    match: [team]\n",
    )
    .map
    .unwrap();
    assert_eq!(m.canonical_plan("PRO_yearly"), "pro");
    assert!(m.canonical_plan("enterprise").starts_with("unmatched:"));
    assert_eq!(m.plan_move("free", "pro"), Some(true));
    assert_eq!(m.plan_move("team", "pro_monthly"), Some(false));
    assert_eq!(m.plan_move("pro", "pro_yearly"), None, "same plan");
    assert_eq!(m.plan_move("pro", "enterprise"), None, "unknown");
    assert!(m.knows_paid() && m.plan_paid_sql().is_some());
    // A plan named `free` without `paid: false` is paid: no guessing.
    let named = parse("plans:\n  - key: free\n    match: [free]\n  - key: pro\n    match: [pro]\n")
        .map
        .unwrap();
    assert!(!named.knows_paid() && named.plan_paid_sql().is_none());
    // A free plan listed after a paid one is out of order.
    let late = parse(
        "plans:\n  - key: pro\n    match: [pro]\n  - key: free\n    match: [free]\n    paid: false\n",
    );
    assert!(late.issues.iter().any(|i| i.path == "plans[1].paid"));
}

#[test]
fn routes_match_params_and_wildcards_only_where_declared() {
    let m = parse(
        "features:\n  - key: edit\n    name: Edit\n    entry: { routes: ['/entries/:id/edit'] }\n  - key: docs\n    name: Docs\n    entry: { routes: ['/docs/*'] }\n",
    )
    .map
    .unwrap();
    assert_eq!(m.feature_for_path("/entries/42/edit"), Some("edit"));
    assert_eq!(m.feature_for_path("/entries/42"), None);
    assert_eq!(m.feature_for_path("/docs/a/b"), Some("docs"));
    assert_eq!(route_regex("/entries/:id/edit"), "^/entries/[^/]+/edit/?$");
}

#[test]
fn errors_name_the_path_and_how_to_fix_it() {
    let p = parse("features:\n  - key: Bad Key\n    name: ''\n  - key: Bad Key\n    name: x\n");
    assert!(p.map.is_none());
    let paths: Vec<_> = p
        .issues
        .iter()
        .filter(|i| i.level == "error")
        .map(|i| i.path.as_str())
        .collect();
    assert!(paths.contains(&"features[0].key"));
    assert!(paths.contains(&"features[0].name"));
    assert!(paths.contains(&"features[1].key"), "duplicate key");
    assert!(p.issues.iter().any(|i| i.message.contains("lowercase")));
}

#[test]
fn missing_success_and_roles_are_warnings_not_errors() {
    let p =
        parse("features:\n  - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n");
    assert!(p.map.is_some());
    assert!(p.issues.iter().any(|i| i.path == "roles"));
    assert!(p.issues.iter().any(|i| i.path == "features[0].success"));
}

#[test]
fn unknown_fields_and_garbage_are_refused_without_panicking() {
    assert!(parse("featurez: []").map.is_none());
    for junk in [
        "",
        "{",
        "- - -",
        "roles: 3",
        "\u{0}",
        &"a: [".repeat(10_000),
    ] {
        let _ = parse(junk);
    }
    assert!(parse(&"x".repeat(300 * 1024)).map.is_none());
}

#[test]
fn sql_expressions_quote_hostile_values() {
    let m = parse("roles:\n  - key: admin\n    match: [\"o'brien\"]\nfeatures:\n  - key: a\n    name: A\n    entry: { routes: ['/x'] }\n")
        .map
        .unwrap();
    assert!(m.role_sql().contains("'o''brien'"));
    assert!(m.feature_sql().contains("regexp_like(path, '^/x/?$')"));
}

#[test]
fn area_requires_and_renamed_from_are_validated() {
    let ok = parse(
        "features:\n  - key: write\n    name: Write\n    area: Writing\n    success: saved\n    renamed_from: [editor]\n    entry: {routes: [/write]}\n  - key: share\n    name: Share\n    area: Writing\n    requires: [write]\n    success: shared\n    entry: {routes: [/share/*]}\n",
    );
    assert!(ok.map.is_some(), "{:?}", ok.issues);
    let m = ok.map.unwrap_or_default();
    assert_eq!(m.current_key("editor"), Some("write"));
    assert_eq!(m.current_key("share"), Some("share"));
    assert_eq!(m.current_key("nope"), None);
    assert!(
        m.feature_sql()
            .starts_with("CASE WHEN feature IN ('editor') THEN 'write'")
    );
    let bad = |src: &str, path: &str| {
        let p = parse(src);
        assert!(p.map.is_none(), "{src}");
        assert!(
            p.issues.iter().any(|i| i.path.starts_with(path)),
            "{path}: {:?}",
            p.issues
        );
    };
    let base = "  - key: a\n    name: A\n    success: x\n";
    bad(
        &format!("features:\n{base}    requires: [ghost]\n"),
        "features[0].requires[0]",
    );
    bad(
        &format!("features:\n{base}    requires: [a]\n"),
        "features[0].requires[0]",
    );
    bad(
        &format!(
            "features:\n{base}    requires: [b]\n  - key: b\n    name: B\n    requires: [c]\n  - key: c\n    name: C\n    requires: [a]\n"
        ),
        "features[",
    );
    bad(
        &format!("features:\n{base}    area: \"\"\n"),
        "features[0].area",
    );
    bad(
        &format!("features:\n{base}  - key: b\n    name: B\n    renamed_from: [a]\n"),
        "features[1].renamed_from[0]",
    );
    // A chain without a loop is fine.
    let chain = parse(&format!(
        "features:\n{base}  - key: b\n    name: B\n    requires: [a]\n  - key: c\n    name: C\n    requires: [a, b]\n"
    ));
    assert!(chain.map.is_some(), "{:?}", chain.issues);
}

#[test]
fn overlapping_routes_are_all_listed() {
    let m = parse(
        "features:\n  - key: docs\n    name: Docs\n    entry: {routes: [/docs/*]}\n  - key: edit\n    name: Edit\n    entry: {routes: [/docs/:id/edit]}\n",
    )
    .map
    .unwrap_or_default();
    assert_eq!(m.features_for_path("/docs/7/edit"), vec!["docs", "edit"]);
    assert_eq!(m.features_for_path("/docs/7"), vec!["docs"]);
    assert!(m.features_for_path("/other").is_empty());
}

#[test]
fn code_path_globs_match_within_and_across_folders() {
    assert!(code_path_matches("src/export/**", "src/export/pdf.rs"));
    assert!(code_path_matches("src/export/**", "src/export/a/b/c.rs"));
    assert!(!code_path_matches("src/export/**", "src/exporter/pdf.rs"));
    // `*` stays inside one folder, `**` crosses any number (zero included).
    assert!(code_path_matches("src/*.rs", "src/main.rs"));
    assert!(!code_path_matches("src/*.rs", "src/a/main.rs"));
    assert!(code_path_matches("src/**/mod.rs", "src/mod.rs"));
    assert!(code_path_matches("src/**/mod.rs", "src/a/b/mod.rs"));
    assert!(code_path_matches("**/*.test.ts", "web/x/y.test.ts"));
    assert!(code_path_matches("app/v?/page.tsx", "app/v2/page.tsx"));
    assert!(!code_path_matches("app/v?/page.tsx", "app/v10/page.tsx"));
    // Case-sensitive, like git paths.
    assert!(!code_path_matches("src/Export/**", "src/export/pdf.rs"));
}

#[test]
fn hostile_code_paths_are_refused_with_the_feature_named() {
    let base = "features:\n  - key: export\n    name: Export\n    success: x\n    paths: ";
    for bad in [
        "['/src/**']",
        "['src/../secrets']",
        "['./src']",
        "['src//x']",
        "['src/']",
        "['']",
        "['src/a**']",
        "['src/{a,b}']",
        "['src/[ab]']",
        "['!src']",
        "['C:/x']",
        "['src\\\\x']",
        "[\"src/\\ta\"]",
    ] {
        let p = parse(&format!("{base}{bad}\n"));
        assert!(p.map.is_none(), "{bad} accepted");
        assert!(
            p.issues.iter().any(|i| i.level == "error"
                && i.path == "features[0].paths[0]"
                && i.message.contains("`export`")),
            "{bad}: {:?}",
            p.issues
        );
    }
    let long = format!("{base}['{}']\n", "a/".repeat(150));
    assert!(parse(&long).map.is_none(), "an overlong glob is refused");
    let many: Vec<String> = (0..=MAX_PATHS).map(|i| format!("'src/f{i}/**'")).collect();
    let p = parse(&format!("{base}[{}]\n", many.join(", ")));
    assert!(p.issues.iter().any(|i| i.path == "features[0].paths"));
    let ok = parse(&format!("{base}['src/export/**', 'lib/pdf?.rs']\n"));
    assert!(ok.map.is_some(), "{:?}", ok.issues);
}

#[test]
fn changed_files_name_the_features_touched_and_count_the_rest() {
    let m = parse(
        "features:\n  - key: export\n    name: Export\n    paths: [src/export/**]\n  - key: pdf\n    name: PDF\n    paths: ['src/export/pdf*.rs', src/pdf/**]\n  - key: search\n    name: Search\n    paths: [src/search/**]\n  - key: nopaths\n    name: No paths\n",
    )
    .map
    .unwrap();
    let t = touched_features(
        &m,
        &[
            "src/export/csv.rs",
            "src/export/pdf_page.rs",
            "./src/pdf/render.rs",
            "README.md",
            "docs/x.md",
        ],
    );
    let keys: Vec<&str> = t.features.iter().map(|f| f.key.as_str()).collect();
    assert_eq!(keys, ["export", "pdf"], "map order, untouched left out");
    assert_eq!(t.unmatched, 2);
    let matched = 5 - t.unmatched;
    assert!(
        t.features.iter().map(|f| f.files).sum::<usize>() > matched,
        "one file can touch several features: {t:?}"
    );
    assert_eq!(t.skipped, 0);
    assert!(t.features_with_paths < m.features.len());
    // One file at a time (#1088): its features in map order, none for a
    // file no feature claims, an empty or an overlong path.
    assert_eq!(
        features_of_file(&m, "./src/export/pdf_page.rs"),
        ["export", "pdf"]
    );
    assert_eq!(features_of_file(&m, "src/search/index.rs"), ["search"]);
    assert!(features_of_file(&m, "README.md").is_empty());
    assert!(features_of_file(&m, "").is_empty());
    assert!(features_of_file(&m, &"a/".repeat(1000)).is_empty());
}

#[test]
fn the_matcher_bounds_hostile_inputs() {
    // Star-heavy globs against long paths: the matcher backtracks to the
    // last star only, so this returns at once instead of exploding.
    let glob = "**/a*a*a*a*a*a*a*a*a*b/**/**/**/**/c";
    let file = format!("{}/x", "a".repeat(1000));
    assert!(!code_path_matches(glob, &file));
    let deep = format!("{}c/d", "a/".repeat(500));
    assert!(!code_path_matches(glob, &deep));
    // Too many and too long changed files are counted, not examined.
    let m = parse("features:\n  - key: all\n    name: All\n    paths: ['**']\n")
        .map
        .unwrap();
    let mut files: Vec<String> = vec!["x".repeat(5000), String::new()];
    files.extend((0..MAX_CHANGED_FILES + 10).map(|i| format!("f{i}")));
    let t = touched_features(&m, &files);
    assert!(t.skipped >= 12, "{t:?}");
    assert_eq!(t.skipped + t.features[0].files + t.unmatched, files.len());
    // Unvalidated globs match nothing instead of misbehaving.
    let mut bad = m.clone();
    bad.features[0].paths = vec!["../**".into(), "/**".into()];
    assert!(touched_features(&bad, &["a/b"]).features.is_empty());
}

/// App outcomes (#1077, D-171): `serves` names declared outcomes, each
/// measure is a KPI OpenLens computes, and the refusal lists the valid
/// ones; an outcome nobody serves warns, a feature serving none is only
/// information, and a map without outcomes gets neither.
#[test]
fn outcomes_name_computed_measures_and_features_serve_declared_ones() {
    let base = "features:\n  - key: write\n    name: Write\n    success: saved\n    serves: [reflect]\n  - key: export\n    name: Export\n    renamed_from: [pdf]\n";
    let with = |measure: &str| {
        parse(&format!(
            "outcomes:\n  - key: reflect\n    name: People reflect on their day\n    measure: {measure}\n{base}"
        ))
    };
    for good in [
        "weekly_retention",
        "success:write",
        "feature_adoption:export",
        "not_great",
        "not_great:export",
    ] {
        let p = with(good);
        assert!(p.map.is_some(), "{good}: {:?}", p.issues);
    }
    for bad in [
        "page_views",
        "tasks_per_session",
        "success:export",
        "success:ghost",
        "feature_adoption:ghost",
        "not_great:ghost",
    ] {
        let p = with(bad);
        assert!(p.map.is_none(), "{bad} accepted");
        assert!(
            p.issues
                .iter()
                .any(|i| i.level == "error" && i.path == "outcomes[0].measure"),
            "{bad}: {:?}",
            p.issues
        );
    }
    let unknown = with("page_views");
    assert!(
        unknown
            .issues
            .iter()
            .any(|i| i.message.contains("weekly_retention")),
        "the refusal lists the valid measures: {:?}",
        unknown.issues
    );
    let p = with("weekly_retention");
    let infos: Vec<_> = p.issues.iter().filter(|i| i.level == "info").collect();
    assert_eq!(
        infos.len(),
        1,
        "one issue for every unserved feature: {infos:?}"
    );
    assert!(infos[0].message.contains("export"));
    let m = p.map.unwrap();
    assert_eq!(m.outcomes_of("write").len(), 1);
    assert!(m.outcomes_of("pdf").is_empty(), "export serves none");
    assert_eq!(m.outcomes_measured_by("weekly_retention").len(), 1);
    // `serves` must name a declared outcome, once.
    let stray = parse(&base.replace("serves: [reflect]", "serves: [reflect, reflect]"));
    assert!(stray.map.is_none(), "no outcomes declared at all");
    let twice = parse(&format!(
        "outcomes:\n  - key: reflect\n    name: R\n    measure: dau\n{}",
        base.replace("serves: [reflect]", "serves: [reflect, reflect]")
    ));
    assert!(
        twice
            .issues
            .iter()
            .any(|i| i.path == "features[0].serves[1]")
    );
    // An outcome no feature serves is a warning, not an error.
    let lonely = parse(&format!(
        "outcomes:\n  - key: reflect\n    name: R\n    measure: dau\n  - key: share\n    name: S\n    measure: mau\n{base}"
    ));
    assert!(lonely.map.is_some(), "{:?}", lonely.issues);
    assert!(
        lonely
            .issues
            .iter()
            .any(|i| i.level == "warning" && i.path == "outcomes[1]")
    );
    // Without `outcomes:`, nothing is said about them.
    let plain = parse("features:\n  - key: a\n    name: A\n    success: x\n");
    assert!(
        plain.issues.iter().all(|i| i.level != "info"),
        "{:?}",
        plain.issues
    );
}

/// Cadence, stage and the users' words (#1080, D-172): each value is
/// checked where it is written, words go one per line into a prompt, and a
/// map without them reads back as it was.
#[test]
fn cadence_stage_and_words_are_checked_and_optional() {
    let with = |extra: &str| {
        parse(&format!(
            "features:\n  - key: report\n    name: Monthly report\n    success: sent\n{extra}"
        ))
    };
    let p = with("    cadence: monthly\n    stage: retiring\n    says: [\"my report\", invoice]\n");
    let m = p.map.as_ref().unwrap_or_else(|| panic!("{:?}", p.issues));
    let f = &m.features[0];
    assert_eq!(f.cadence.as_deref(), Some("monthly"));
    assert!(f.is_retiring() && !f.is_beta());
    assert_eq!(f.says, ["my report", "invoice"]);
    assert_eq!(parse(&to_yaml(m).unwrap()).map.as_ref(), Some(m));
    for (extra, path) in [
        ("    cadence: hourly\n", "features[0].cadence"),
        ("    stage: alpha\n", "features[0].stage"),
        ("    says: [\"\"]\n", "features[0].says[0]"),
        ("    says: [\"tab\\there\"]\n", "features[0].says[0]"),
        ("    says: [\"line\\nbreak\"]\n", "features[0].says[0]"),
        (
            "    says: [\"a phrase far longer than forty characters in all\"]\n",
            "features[0].says[0]",
        ),
        (
            "    says: [a, b, c, d, e, f, g, h, i, j, k]\n",
            "features[0].says",
        ),
    ] {
        let p = with(extra);
        assert!(p.map.is_none(), "{extra} accepted");
        assert!(
            p.issues
                .iter()
                .any(|i| i.level == "error" && i.path == path),
            "{extra}: {:?}",
            p.issues
        );
    }
    // A word said twice is a warning, case aside.
    let twice = with("    says: [Calendar, calendar]\n");
    assert!(twice.map.is_some(), "{:?}", twice.issues);
    assert!(
        twice
            .issues
            .iter()
            .any(|i| i.level == "warning" && i.path == "features[0].says[1]")
    );
    // Without them: live, no cadence, no words, and nothing written back.
    let plain = with("");
    let m = plain.map.unwrap();
    assert!(!m.features[0].is_beta() && !m.features[0].is_retiring());
    let yaml = to_yaml(&m).unwrap();
    for key in ["cadence", "stage", "says"] {
        assert!(!yaml.contains(key), "{key} written: {yaml}");
    }
}

/// #1078 (D-173): quality targets per feature, from a fixed list of
/// measures, each in its range.
#[test]
fn targets_are_checked_and_optional() {
    let with = |success: &str, extra: &str| {
        parse(&format!(
            "features:\n  - key: checkout\n    name: Checkout\n{success}{extra}"
        ))
    };
    let ok = "    success: paid\n";
    let p = with(
        ok,
        "    targets: { completion: 0.8, error_free_sessions: 0.99, lcp_p75_ms: 2500, inp_p75_ms: 200, rating: 4 }\n",
    );
    let m = p.map.as_ref().unwrap_or_else(|| panic!("{:?}", p.issues));
    let t = m.features[0].targets;
    assert_eq!(
        (t.completion, t.lcp_p75_ms, t.rating),
        (Some(0.8), Some(2500.0), Some(4.0))
    );
    assert_eq!(
        t.entries().iter().map(|(k, _)| *k).collect::<Vec<_>>(),
        [
            "completion",
            "error_free_sessions",
            "lcp_p75_ms",
            "inp_p75_ms",
            "rating"
        ]
    );
    assert_eq!(parse(&to_yaml(m).unwrap()).map.as_ref(), Some(m));
    for (success, extra, path) in [
        (
            ok,
            "    targets: { completion: 0 }\n",
            "features[0].targets.completion",
        ),
        (
            ok,
            "    targets: { completion: 1.2 }\n",
            "features[0].targets.completion",
        ),
        (
            ok,
            "    targets: { error_free_sessions: -0.5 }\n",
            "features[0].targets.error_free_sessions",
        ),
        (
            ok,
            "    targets: { lcp_p75_ms: 0 }\n",
            "features[0].targets.lcp_p75_ms",
        ),
        (
            ok,
            "    targets: { inp_p75_ms: 90000 }\n",
            "features[0].targets.inp_p75_ms",
        ),
        (
            ok,
            "    targets: { rating: 6 }\n",
            "features[0].targets.rating",
        ),
        (
            ok,
            "    targets: { rating: .nan }\n",
            "features[0].targets.rating",
        ),
        // Completion is judged on its success event.
        (
            "",
            "    targets: { completion: 0.8 }\n",
            "features[0].targets.completion",
        ),
    ] {
        let p = with(success, extra);
        assert!(p.map.is_none(), "{extra} accepted");
        assert!(
            p.issues
                .iter()
                .any(|i| i.level == "error" && i.path == path),
            "{extra}: {:?}",
            p.issues
        );
    }
    // A measure OpenLens does not compute is refused.
    assert!(
        with(ok, "    targets: { bounce_rate: 0.3 }\n")
            .map
            .is_none()
    );
    // Without them: nothing written back.
    let m = with(ok, "").map.unwrap();
    assert!(m.features[0].targets.is_empty());
    assert!(!to_yaml(&m).unwrap().contains("targets"));
}

/// #1079 (D-175): the map as the tracking plan. Each feature lists the
/// custom events it sends with their properties; a name belongs to one
/// feature, and the bounds keep map health's queries small.
#[test]
fn declared_events_are_checked_and_read_back() {
    let head = "churn_event: subscription_cancelled\nfeatures:\n";
    let write =
        "  - key: write\n    name: Write\n    steps: [open_editor]\n    success: entry_saved\n";
    let export = "  - key: export\n    name: Export\n    success: pdf_downloaded\n";
    let with = |events: &str, more: &str| parse(&format!("{head}{write}{events}{export}{more}"));
    let p = with(
        "    events:\n      - name: entry_tagged\n        props: [tag_count, source]\n        required: [tag_count, lang]\n      - name: entry_saved\n        required: [sections]\n",
        "",
    );
    let m = p.map.as_ref().unwrap_or_else(|| panic!("{:?}", p.issues));
    assert!(
        p.issues.iter().all(|i| i.level != "error"),
        "{:?}",
        p.issues
    );
    assert!(m.has_tracking_plan());
    let declared: Vec<(&str, &str)> = m
        .declared_events()
        .map(|(k, e)| (k, e.name.as_str()))
        .collect();
    assert_eq!(
        declared,
        [("write", "entry_tagged"), ("write", "entry_saved")],
        "its own success event may be listed, for its properties"
    );
    assert_eq!(
        m.features[0].events[0].all_props(),
        ["tag_count", "source", "lang"]
    );
    let known = m.known_events();
    for e in [
        "entry_tagged",
        "entry_saved",
        "open_editor",
        "pdf_downloaded",
        "subscription_cancelled",
    ] {
        assert!(known.contains(e), "{e} is declared");
    }
    assert!(!known.contains("page_printed"));
    assert_eq!(parse(&to_yaml(m).unwrap()).map.as_ref(), Some(m));

    // Without `events:`, nothing changes: no plan, nothing written back.
    let none = with("", "").map.unwrap();
    assert!(!none.has_tracking_plan());
    assert!(!to_yaml(&none).unwrap().contains("events"));

    let ev = |list: &str| format!("    events:\n{list}");
    let one = |name: &str| ev(&format!("      - name: {name}\n"));
    let many = |n: usize, prefix: &str| {
        ev(&(0..n)
            .map(|i| format!("      - name: {prefix}{i}\n"))
            .collect::<String>())
    };
    let props = |n: usize| {
        ev(&format!(
            "      - name: tagged\n        props: [{}]\n",
            (0..n)
                .map(|i| format!("p{i}"))
                .collect::<Vec<_>>()
                .join(", ")
        ))
    };
    let refused = [
        (one("'$pageview'"), "", "features[0].events[0].name"),
        (one("' tagged'"), "", "features[0].events[0].name"),
        (one("''"), "", "features[0].events[0].name"),
        (one(&"e".repeat(201)), "", "features[0].events[0].name"),
        (
            ev("      - name: tagged\n      - name: tagged\n"),
            "",
            "features[0].events[1].name",
        ),
        (
            one("tagged"),
            "    events:\n      - name: tagged\n",
            "features[1].events[0].name",
        ),
        (one("pdf_downloaded"), "", "features[0].events[0].name"),
        (
            ev("      - name: tagged\n        props: [tag count]\n"),
            "",
            "features[0].events[0].props[0]",
        ),
        (
            ev("      - name: tagged\n        required: [$lib]\n"),
            "",
            "features[0].events[0].required[0]",
        ),
        (
            ev(&format!(
                "      - name: tagged\n        props: [{}]\n",
                "p".repeat(65)
            )),
            "",
            "features[0].events[0].props[0]",
        ),
        (props(MAX_PROPS + 1), "", "features[0].events[0].props"),
        (many(MAX_FEATURE_EVENTS + 1, "e"), "", "features[0].events"),
    ];
    for (events, more, path) in &refused {
        let p = with(events, more);
        assert!(p.map.is_none(), "{events}{more} accepted");
        assert!(
            p.issues
                .iter()
                .any(|i| i.level == "error" && &i.path == path),
            "{events}{more}: {:?}",
            p.issues
        );
    }
    assert!(with(&props(MAX_PROPS), "").map.is_some());
    // An event is a name and its properties, nothing else.
    assert!(
        with(&ev("      - name: tagged\n        type: track\n"), "")
            .map
            .is_none()
    );
    // A property listed twice is said, not refused.
    let twice = with(&ev("      - name: tagged\n        props: [a, a]\n"), "");
    assert!(twice.map.is_some());
    assert!(
        twice
            .issues
            .iter()
            .any(|i| i.level == "warning" && i.path == "features[0].events[0].props[1]")
    );

    // The bounds of the whole map.
    let features = |n: usize, per: usize| {
        (0..n)
            .map(|f| {
                format!(
                    "  - key: f{f}\n    name: F{f}\n    events:\n{}",
                    (0..per)
                        .map(|i| format!("      - name: f{f}_e{i}\n"))
                        .collect::<String>()
                )
            })
            .collect::<String>()
    };
    let n = MAX_EVENTS / MAX_FEATURE_EVENTS + 1;
    let p = parse(&format!("features:\n{}", features(n, MAX_FEATURE_EVENTS)));
    assert!(p.map.is_none());
    assert!(
        p.issues.iter().any(|i| i.path == "features"),
        "{:?}",
        p.issues
    );
    assert!(
        parse(&format!(
            "features:\n{}",
            features(MAX_EVENTS / MAX_FEATURE_EVENTS, MAX_FEATURE_EVENTS)
        ))
        .map
        .is_some()
    );
    let required = (0..MAX_REQUIRED + 1)
        .map(|i| format!("      - name: e{i}\n        required: [r{i}]\n"))
        .collect::<String>();
    let p = parse(&format!(
        "features:\n  - key: a\n    name: A\n    events:\n{}",
        required
            .lines()
            .take(2 * MAX_FEATURE_EVENTS)
            .map(|l| format!("{l}\n"))
            .collect::<String>()
    ));
    assert!(p.map.is_some(), "{:?}", p.issues);
    let p = parse(&format!(
        "features:\n  - key: a\n    name: A\n    events:\n{}  - key: b\n    name: B\n    events:\n{}",
        required
            .lines()
            .take(2 * MAX_FEATURE_EVENTS)
            .map(|l| format!("{l}\n"))
            .collect::<String>(),
        required
            .lines()
            .skip(2 * MAX_FEATURE_EVENTS)
            .map(|l| format!("{l}\n"))
            .collect::<String>()
    ));
    assert!(
        p.map.is_none(),
        "{} distinct required properties",
        MAX_REQUIRED + 1
    );
    assert!(
        p.issues.iter().any(|i| i.path == "features"),
        "{:?}",
        p.issues
    );

    for ok in ["tag_count", "user.plan", "a-b", "X9"] {
        assert!(valid_prop(ok), "{ok}");
    }
    for bad in ["", "tag count", "$lib", "é", "a\"b"] {
        assert!(!valid_prop(bad), "{bad}");
    }
}

/// The help addresses (#1104): the example's are kept, one that is no
/// address is refused at its place.
#[test]
fn help_addresses_are_checked() {
    assert!(!parse(EXAMPLE).map.unwrap().help.is_empty());
    let p = parse("help: ['/help', 'our wiki']\nfeatures: []\n");
    assert!(
        p.issues.iter().any(|i| i.path == "help[1]"),
        "{:?}",
        p.issues
    );
    assert!(
        !p.issues.iter().any(|i| i.path == "help[0]"),
        "{:?}",
        p.issues
    );
}
