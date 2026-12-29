#![allow(clippy::unwrap_used, clippy::field_reassign_with_default)]
use super::*;

const MAP: &str = "features:
  - key: docs
    name: Docs
    area: Reading
    success: doc_read
    entry: {routes: ['/docs/*']}
  - key: edit
    name: Edit
    area: Writing
    success: doc_saved
    entry: {routes: ['/docs/:id/edit']}
  - key: share
    name: Share
    area: Writing
    success: shared
    requires: [edit]
    entry: {routes: ['/share']}
  - key: old
    name: Old thing
    success: old_done
    entry: {routes: ['/old']}
";

fn usage() -> Usage {
    let mut u = Usage::default();
    u.by_feature = vec![
        (Some("docs".into()), true, 500, 40),
        (Some("edit".into()), true, 300, 5),
        (Some("share".into()), true, 100, 25),
        (Some("old".into()), false, 12, 3),
        (None, true, 200, 20),
    ];
    u.success = vec![("docs".into(), true, 40), ("share".into(), true, 10)];
    u.paths = vec![
        ("/docs/1".into(), 400, true),
        ("/docs/1/edit".into(), 250, true),
        ("/billing/42".into(), 150, false),
        ("/billing/43".into(), 50, false),
        ("/share".into(), 150, true),
    ];
    u.tagged = vec![("export".into(), 30), ("edit".into(), 10)];
    u.both = vec![("share".into(), "edit".into(), 5)];
    u.areas = HashMap::from([("Reading".to_owned(), 40), ("Writing".to_owned(), 25)]);
    u
}

#[test]
fn planted_defects_are_all_found_with_fixes() {
    let m = openlens_featuremap::parse(MAP).map.unwrap();
    let h = assess(&m, &usage());
    let kinds: Vec<(&str, Option<&str>)> = h
        .findings
        .iter()
        .map(|f| (f.kind, f.feature.as_deref()))
        .collect();
    for want in [
        ("coverage", None),
        ("overlap", Some("edit")),
        ("dead", Some("old")),
        ("success_never", Some("edit")),
        ("success_always", Some("docs")),
        ("undeclared", Some("export")),
        ("requires", Some("share")),
    ] {
        assert!(kinds.contains(&want), "{want:?} missing from {kinds:?}");
    }
    assert!(h.findings.iter().all(|f| f.fix.is_some()));
    // `/billing/:id` is 20% of all, with its numbers.
    let billing = h.findings.iter().find(|f| f.kind == "coverage").unwrap();
    let n = &billing.numbers;
    assert_eq!((n.n, n.of, n.share), (200, Some(1000), Some(0.2)));
    assert!(billing.fix.as_deref().unwrap().contains("/billing/:id"));
    assert!((h.coverage - 0.8).abs() < 1e-9);
    assert!(h.warnings > 0 && h.warnings <= h.findings.len());
    // A step skipped, or a success everyone reaches, contradicts nothing:
    // the numbers are given, and the reader decides (D-253).
    for (kind, n, of) in [("requires", 20, 25), ("success_always", 40, 40)] {
        let f = h.findings.iter().find(|f| f.kind == kind).unwrap();
        assert_eq!((f.level, f.numbers.n, f.numbers.of), ("info", n, Some(of)));
    }
    let share = &h.ladder[0];
    assert_eq!((share.from_users, share.reached, share.skipped), (5, 5, 20));
    // Five of five is 100%, and far from sure (#1097).
    assert_eq!(share.reached_rate, Some(1.0));
    assert!(share.reached_rate_range.unwrap().low < h.coverage_range.unwrap().low);
    let writing = h.areas.iter().find(|a| a.area == "Writing").unwrap();
    assert_eq!(
        (writing.features, writing.uses, writing.users),
        (2, 400, 25)
    );
    let old = h.features.iter().find(|f| f.key == "old").unwrap();
    assert_eq!((old.status, old.prev_uses), ("dead", 12));
}

/// More addresses than the list holds: the share covered is of them all.
#[test]
fn coverage_is_of_every_page_and_click_when_the_list_was_cut() {
    let m = openlens_featuremap::parse(MAP).map.unwrap();
    let mut u = usage();
    u.interactions = Some((4000, 1000));
    let h = assess(&m, &u);
    assert_eq!(h.interactions, 4000);
    assert!((h.coverage - 0.25).abs() < 1e-9, "{}", h.coverage);
    let billing = h.findings.iter().find(|f| f.kind == "coverage").unwrap();
    assert_eq!(billing.numbers.of, Some(4000));
}

/// No limit hides a number (D-253): the same defects on a handful of uses
/// are listed too, and no finding is worse than a warning.
#[test]
fn a_small_app_gets_the_same_findings_as_a_busy_one() {
    let m = openlens_featuremap::parse(MAP).map.unwrap();
    let mut u = Usage::default();
    u.by_feature = vec![
        (Some("docs".into()), true, 5, 2),
        (Some("share".into()), true, 3, 2),
    ];
    u.success = vec![("docs".into(), true, 2), ("share".into(), true, 1)];
    u.paths = vec![
        ("/docs/1".into(), 999, true),
        ("/billing/42".into(), 1, false),
    ];
    u.both = vec![("share".into(), "edit".into(), 1)];
    let h = assess(&m, &u);
    let found = |kind: &str| h.findings.iter().find(|f| f.kind == kind).cloned();
    let unclaimed = found("coverage").unwrap();
    assert_eq!((unclaimed.level, unclaimed.numbers.n), ("warning", 1));
    assert!(unclaimed.numbers.share_range.is_some());
    assert_eq!(found("requires").unwrap().numbers.of, Some(2));
    assert_eq!(found("success_always").unwrap().numbers.of, Some(2));
    assert!(
        h.findings
            .iter()
            .all(|f| matches!(f.level, "warning" | "info"))
    );
    assert!(h.features.iter().all(|f| f.status != "low_sample"));
}

/// The list is bounded, and says what it leaves out.
#[test]
fn a_long_list_of_unclaimed_routes_says_how_many_are_left_out() {
    let m = openlens_featuremap::parse(MAP).map.unwrap();
    let mut u = usage();
    for i in 0..30 {
        let name = char::from(b'a' + (i % 26) as u8);
        u.paths.push((format!("/more-{name}{i}"), 1, false));
    }
    let h = assess(&m, &u);
    let listed = h.findings.iter().filter(|f| f.kind == "coverage").count();
    assert_eq!(listed + h.findings_left_out, 31);
    assert!(h.warnings > h.findings.len());
}

#[test]
fn a_clean_map_has_nothing_to_report() {
    let m = openlens_featuremap::parse(
        "features:\n  - key: a\n    name: A\n    success: done\n    entry: {routes: ['/a']}\n",
    )
    .map
    .unwrap();
    let mut u = Usage::default();
    u.by_feature = vec![(Some("a".into()), true, 100, 30)];
    u.success = vec![("a".into(), true, 12)];
    u.paths = vec![("/a".into(), 100, true)];
    let h = assess(&m, &u);
    assert_eq!((h.warnings, h.coverage), (0, 1.0), "{:?}", h.findings);
    assert!(h.findings.is_empty(), "{:?}", h.findings);
    assert!(h.areas.is_empty());
    assert_eq!(h.features[0].success_rate(), Some(0.4));
    // The rate is served with its range (#1097).
    assert_eq!(h.features[0].success_rate, Some(0.4));
    let r = h.features[0].success_rate_range.unwrap();
    assert!(r.low < 0.4 && 0.4 < r.high, "{r:?}");
}

/// The addresses of a page are grouped the same way in SQL and in Rust.
#[tokio::test]
async fn a_route_reads_the_same_in_sql() {
    let id = "0f8fad5b-d9cb-469f-a165-70867728950e";
    let paths = [
        "/",
        "/billing/42/invoices/",
        "/a/12/34",
        "/a//b",
        "/42",
        "/v2/orders",
        "/deadbeef",
        &format!("/d/{id}//"),
        &format!("/{id}/edit"),
    ];
    let mut events: Vec<_> = paths
        .iter()
        .map(|p| {
            let mut e = crate::whole::tests::event("u", p, "$pageview");
            e.path = Some((*p).to_owned());
            e
        })
        .collect();
    events.push(crate::whole::tests::event("u", "none", "$pageview"));
    let (_dir, q) = crate::whole::tests::engine(&events, 100);
    let sql = format!("SELECT path, {ROUTE_SQL} AS route FROM events");
    let rows = q.sql("p", &sql).await.unwrap().rows;
    assert_eq!(rows.len(), events.len());
    for r in &rows {
        let path = crate::text(r, "path");
        assert_eq!(crate::text(r, "route"), path.as_deref().map(route_for));
    }
}

#[test]
fn routes_and_keys_are_suggested_from_paths() {
    assert_eq!(route_for("/billing/42/invoices/"), "/billing/:id/invoices");
    assert_eq!(
        route_for("/d/0f8fad5b-d9cb-469f-a165-70867728950e"),
        "/d/:id"
    );
    assert_eq!(route_for("/"), "/");
    assert_eq!(key_for("/billing/:id/invoices"), "billing-invoices");
    assert_eq!(key_for("/"), "home");
}

/// #988: clicks on elements with no `data-feature` that a route gives to
/// a feature are listed with their author labels, as information: the
/// warnings and the feature's status do not move.
#[test]
fn clicks_that_fall_back_to_their_page_feature_are_listed_as_information() {
    let m = openlens_featuremap::parse(MAP).map.unwrap();
    let before = assess(&m, &usage());
    let mut u = usage();
    u.fallback = vec![
        ("docs".into(), Some("Delete task".into()), 40),
        ("docs".into(), Some("Archive".into()), 12),
        ("docs".into(), None, 8),
        ("share".into(), Some("Copy link".into()), 2),
    ];
    let h = assess(&m, &u);
    let hints: Vec<&Finding> = h.findings.iter().filter(|f| f.kind == "fallback").collect();
    let clicks: Vec<(Option<&str>, i64)> = hints
        .iter()
        .map(|f| (f.feature.as_deref(), f.numbers.n))
        .collect();
    assert_eq!(
        clicks,
        [(Some("docs"), 60), (Some("share"), 2)],
        "however few, the most clicked first: {hints:?}"
    );
    let docs = hints[0];
    assert_eq!(docs.feature.as_deref(), Some("docs"));
    assert!(
        docs.message.contains("60") && docs.message.contains("`docs`"),
        "{}",
        docs.message
    );
    let (del, arch) = (
        docs.evidence.find("\"Delete task\"").unwrap(),
        docs.evidence.find("\"Archive\"").unwrap(),
    );
    assert!(del < arch, "most clicked first: {}", docs.evidence);
    assert!(
        docs.evidence.contains("without a label"),
        "{}",
        docs.evidence
    );
    assert_eq!(h.warnings, before.warnings);
    let status = |h: &MapHealth| {
        h.features
            .iter()
            .find(|f| f.key == "docs")
            .map(|f| f.status)
    };
    assert_eq!(status(&h), status(&before));
    // Information comes after every warning.
    let first_info = h.findings.iter().position(|f| f.level == "info").unwrap();
    assert!(h.findings[first_info..].iter().all(|f| f.level == "info"));
}

/// #999: a `server:` route several features claim is an `info` finding
/// that names all of them, the most used first, and lowers nothing.
#[test]
fn a_server_route_several_features_claim_is_listed_as_information() {
    let m = openlens_featuremap::parse(
        "features:\n  - key: reopen\n    name: Reopen\n    server: ['PUT /api/tasks/:id']\n  - key: complete\n    name: Complete\n    server: ['put  /api/tasks/:id', 'POST /api/done']\n",
    )
    .map
    .unwrap();
    let mut u = Usage::default();
    u.by_feature = vec![
        (Some("reopen".into()), true, 2, 1),
        (Some("complete".into()), true, 300, 30),
    ];
    let h = assess(&m, &u);
    let shared: Vec<&Finding> = h
        .findings
        .iter()
        .filter(|f| f.kind == "shared_route")
        .collect();
    assert_eq!(shared.len(), 1, "{:?}", h.findings);
    let f = shared[0];
    assert_eq!(f.level, "info");
    assert_eq!(f.feature.as_deref(), Some("complete"), "the most used");
    assert!(f.message.contains("PUT /api/tasks/:id"), "{}", f.message);
    let (c, r) = (
        f.message.find("`complete`").unwrap(),
        f.message.find("`reopen`").unwrap(),
    );
    assert!(c < r, "most used first: {}", f.message);
    assert!(h.findings.iter().all(|f| f.kind != "overlap"));
    let apart = openlens_featuremap::parse(
        "features:\n  - key: reopen\n    name: Reopen\n    server: ['PUT /api/tasks/:id/reopen']\n  - key: complete\n    name: Complete\n    server: ['PUT /api/tasks/:id', 'POST /api/done']\n",
    )
    .map
    .unwrap();
    let apart = assess(&apart, &u);
    assert!(apart.findings.iter().all(|f| f.kind != "shared_route"));
    assert_eq!(apart.warnings, h.warnings, "information only");
}

/// A solo audience (#1002, D-160): a feature the one person never used is
/// `low_sample` with a note, not `dead`, and no relation claims a lift or
/// a value: not enough people to tell.
#[test]
fn a_solo_audience_has_no_dead_feature_and_no_relation_claim() {
    let m = openlens_featuremap::parse(MAP).map.unwrap();
    let mut u = usage();
    let pair = crate::relations::Pair {
        both: 30,
        x_first: 30,
        ..crate::relations::Pair::default()
    };
    u.relations = Some(crate::relations::Counts {
        sessions: 60,
        features: [("docs".to_owned(), (40, 20)), ("edit".to_owned(), (30, 10))]
            .into_iter()
            .collect(),
        pairs: [(("docs".to_owned(), "edit".to_owned()), pair)]
            .into_iter()
            .collect(),
    });
    let normal = assess(&m, &u);
    u.audience = crate::audience::Audience::Solo;
    let solo = assess(&m, &u);
    let old = |h: &MapHealth| h.features.iter().find(|f| f.key == "old").cloned().unwrap();
    assert_eq!(old(&normal).status, "dead");
    assert_eq!(old(&solo).status, "low_sample");
    assert!(
        old(&solo)
            .note
            .is_some_and(|n| n.contains("not enough people"))
    );
    assert!(solo.findings.iter().all(|f| f.kind != "dead"));
    assert!(solo.audience_note.is_some() && normal.audience_note.is_none());
    let rel = |h: &MapHealth| h.relations.first().cloned().unwrap();
    assert!(rel(&normal).lift.is_some() && rel(&solo).lift.is_none());
    assert!(rel(&solo).difference.is_none() && rel(&solo).p.is_none());
    assert_eq!(rel(&solo).together, rel(&normal).together, "counts kept");
}

/// What the map says of a feature nobody used (#1080, D-172): retiring,
/// nothing; occasional, or monthly after a month with use, information
/// and the status `quiet`; monthly with no use in either window, or any
/// other cadence, `dead` as before.
#[test]
fn a_quiet_spell_the_map_expects_is_no_warning() {
    let with = |extra: &str| {
        let map = MAP.replace(
            "  - key: old\n    name: Old thing\n",
            &format!("  - key: old\n    name: Old thing\n{extra}"),
        );
        openlens_featuremap::parse(&map).map.unwrap()
    };
    let dead = |h: &MapHealth| {
        h.findings
            .iter()
            .find(|f| f.kind == "dead")
            .map(|f| f.level)
    };
    let status = |h: &MapHealth| h.features.iter().find(|f| f.key == "old").map(|f| f.status);
    let before = assess(&with(""), &usage());
    assert_eq!(
        (dead(&before), status(&before)),
        (Some("warning"), Some("dead"))
    );
    let retiring = assess(&with("    stage: retiring\n"), &usage());
    assert_eq!((dead(&retiring), status(&retiring)), (None, Some("quiet")));
    assert_eq!(retiring.warnings + 1, before.warnings, "one warning fewer");
    for cadence in ["occasional", "monthly"] {
        let h = assess(&with(&format!("    cadence: {cadence}\n")), &usage());
        assert_eq!(
            (dead(&h), status(&h)),
            (Some("info"), Some("quiet")),
            "{cadence}"
        );
        assert_eq!(h.warnings, retiring.warnings, "{cadence}: information only");
    }
    // Monthly with no use in either window, or weekly: dead, as before.
    let mut none = usage();
    none.by_feature
        .retain(|(k, _, _, _)| k.as_deref() != Some("old"));
    let h = assess(&with("    cadence: monthly\n"), &none);
    assert_eq!((dead(&h), status(&h)), (Some("warning"), Some("dead")));
    let h = assess(&with("    cadence: weekly\n"), &usage());
    assert_eq!(dead(&h), Some("warning"));
}
