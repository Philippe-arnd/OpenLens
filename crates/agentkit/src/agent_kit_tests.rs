//! The agent kit (#524) on a fake API: the verify checklist, init's steps,
//! the rules block and the MCP tools, with no server.

use std::cell::RefCell;

use serde_json::{Value, json};

use crate::agent_kit::{keep_it_running, measured, proposal, release_layers, tool};
use crate::{Api, Body, verify_report};

/// Canned answers by method and path prefix (the first that matches), SQL
/// answered from its text, and every call kept.
struct Fake {
    routes: Vec<(&'static str, &'static str, u16, Value)>,
    sql: fn(&str) -> Vec<Value>,
    calls: RefCell<Vec<(String, String, Option<String>)>>,
}

impl Fake {
    fn new(
        routes: Vec<(&'static str, &'static str, u16, Value)>,
        sql: fn(&str) -> Vec<Value>,
    ) -> Self {
        Self {
            routes,
            sql,
            calls: RefCell::new(Vec::new()),
        }
    }

    fn sent(&self, method: &str, prefix: &str) -> Option<(String, Option<String>)> {
        self.calls
            .borrow()
            .iter()
            .find(|(m, p, _)| m == method && p.starts_with(prefix))
            .map(|(_, p, b)| (p.clone(), b.clone()))
    }
}

impl Api for Fake {
    fn call(&self, method: &str, path: &str, body: Option<Body>) -> Result<(u16, Value), String> {
        let text = match &body {
            Some(Body::Json(v)) => Some(v.to_string()),
            Some(Body::Text(t) | Body::Raw(t)) => Some(t.clone()),
            None => None,
        };
        self.calls
            .borrow_mut()
            .push((method.to_owned(), path.to_owned(), text));
        if path.ends_with("/sql") {
            let q = match &body {
                Some(Body::Json(v)) => v["sql"].as_str().unwrap_or_default().to_owned(),
                _ => String::new(),
            };
            let rows = (self.sql)(&q);
            // As the server says it, whose limit is 10,000 rows.
            let truncated = rows.len() >= 10_000;
            return Ok((200, json!({ "rows": rows, "truncated": truncated })));
        }
        for (m, p, status, v) in &self.routes {
            if *m == method && path.starts_with(p) {
                return Ok((*status, v.clone()));
            }
        }
        Ok((
            404,
            json!({ "code": "not_found", "message": "unknown project" }),
        ))
    }
}

fn n(v: i64) -> Vec<Value> {
    vec![json!({ "n": v })]
}

/// An app wired with every release layer.
fn wired() -> Fake {
    Fake::new(
        vec![
            (
                "GET",
                "/api/projects/app/feature-map",
                200,
                json!({ "version": 3, "yaml": "features:\n  - key: write-entry\n    name: Write\n" }),
            ),
            (
                "GET",
                "/api/projects/app/environments",
                200,
                json!({ "unclassified": [] }),
            ),
            (
                "GET",
                "/api/projects/app/releases",
                200,
                json!({
                    "releases": [
                        { "release": "v2", "environment": "production", "finding": { "conclusion": "healthy" } },
                        { "release": "v1", "environment": "production" },
                    ],
                    "deploys": [{ "status": "succeeded" }, { "status": "started" }],
                    "deploy_hook": "2026-11-20 10:00",
                }),
            ),
        ],
        |q| {
            if q.contains("$build") {
                n(12)
            } else if q.contains("'bot'") {
                n(0)
            } else if q.contains("GROUP BY") {
                Vec::new()
            } else {
                n(5)
            }
        },
    )
}

/// The checklist without the fixes, which are text.
fn layers_only(v: &Value) -> Value {
    json!(
        v.as_array()
            .unwrap()
            .iter()
            .map(|l| json!({ "layer": l["layer"], "active": l["active"], "detail": l["detail"] }))
            .collect::<Vec<_>>()
    )
}

#[test]
fn verify_lists_every_release_layer_as_active_on_a_wired_app() {
    let report = verify_report(&wired(), "app").unwrap();
    assert_eq!(report["ok"], true);
    // Not read here: unknown and why, never a figure (#1099).
    assert!(report["capture_coverage"]["share"].is_null(), "{report}");
    assert!(report["capture_coverage"]["why"].is_string(), "{report}");
    assert_eq!(
        layers_only(&report["release_layers"]),
        json!([
            { "layer": "build fingerprint seen", "active": true, "detail": 12 },
            { "layer": "deploy hook configured", "active": true, "detail": "2026-11-20 10:00" },
            { "layer": "releases recorded", "active": true, "detail": 2 },
            { "layer": "releases analysed", "active": true, "detail": 1 },
        ])
    );
}

#[test]
fn verify_gives_the_busiest_route_without_a_session_and_not_real_traffic() {
    fn probe(sql: fn(&str) -> Vec<Value>) -> Value {
        let mut fake = wired();
        fake.sql = sql;
        let report = verify_report(&fake, "app").unwrap();
        assert_eq!(report["ok"], true, "a probe is not a wiring failure");
        report["busiest_route_without_session"].clone()
    }
    let probed = probe(|q| {
        if q.contains("$request_stats") {
            vec![
                json!({ "route": "GET (unmatched)", "n": 960, "sessions": 0 }),
                json!({ "route": "GET /api/items", "n": 14, "sessions": 3 }),
            ]
        } else if q.contains("GROUP BY") {
            Vec::new()
        } else {
            n(5)
        }
    });
    assert_eq!(probed["route"], "GET (unmatched)");
    assert_eq!(
        (&probed["requests"], &probed["of"]),
        (&json!(960), &json!(974))
    );
    assert!(probed["share"].as_f64().unwrap() > 0.9);
    assert!(probed["note"].as_str().unwrap().contains("/api/health"));
    // The same volume, but people behind it (sessions): app traffic.
    let real = probe(|q| {
        if q.contains("$request_stats") {
            vec![
                json!({ "route": "GET /", "n": 960, "sessions": 40 }),
                json!({ "route": "GET /api/items", "n": 14, "sessions": 3 }),
            ]
        } else if q.contains("GROUP BY") {
            Vec::new()
        } else {
            n(5)
        }
    });
    assert!(real.is_null(), "{real}");
}

#[test]
fn verify_says_what_is_missing_without_failing_the_wiring() {
    let older = Fake::new(
        vec![
            (
                "GET",
                "/api/projects/app/feature-map",
                200,
                json!({ "version": 1, "yaml": "features: []\n" }),
            ),
            (
                "GET",
                "/api/projects/app/environments",
                200,
                json!({ "unclassified": [] }),
            ),
            (
                "GET",
                "/api/projects/app/releases",
                200,
                json!({ "releases": [{ "release": "v1" }], "deploys": [], "deploy_hook": null }),
            ),
        ],
        |q| {
            if q.contains("$build") || q.contains("'bot'") {
                n(0)
            } else {
                n(5)
            }
        },
    );
    let report = verify_report(&older, "app").unwrap();
    assert_eq!(report["ok"], true, "release layers are not wiring");
    let layers = &report["release_layers"];
    assert_eq!(
        layers_only(layers),
        json!([
            { "layer": "build fingerprint seen", "active": false, "detail": 0 },
            { "layer": "deploy hook configured", "active": false, "detail": null },
            { "layer": "releases recorded", "active": false, "detail": 0 },
            { "layer": "releases analysed", "active": false, "detail": "no release analysed yet" },
        ])
    );
    for l in layers.as_array().unwrap() {
        assert!(!l["fix"].as_str().unwrap_or_default().is_empty(), "{l}");
    }
}

/// #1236, D-332: an app that measures people anonymously on purpose is
/// wired, and nothing asks it for their id or their role. One that never
/// says that somebody signed in still gets the advice to call `identify`.
#[test]
fn verify_takes_the_anonymous_mode_for_what_it_is() {
    fn anonymous(q: &str) -> Vec<Value> {
        if q.contains("GROUP BY") {
            Vec::new()
        } else if q.contains("$identify") || q.contains("role IS NOT NULL") {
            n(0)
        } else {
            n(5)
        }
    }
    fn report(sql: fn(&str) -> Vec<Value>) -> Value {
        let mut fake = wired();
        fake.sql = sql;
        verify_report(&fake, "app").unwrap()
    }
    let on_purpose = report(anonymous);
    let checks = on_purpose["checks"].to_string();
    assert_eq!(on_purpose["ok"], true, "{checks}");
    assert!(checks.contains("measured anonymously"), "{checks}");
    assert!(!checks.contains("identify("), "{checks}");

    let forgotten = report(|q| {
        if q.contains("cku_") {
            n(0)
        } else {
            anonymous(q)
        }
    });
    let checks = forgotten["checks"].to_string();
    assert_eq!(forgotten["ok"], false, "{checks}");
    assert!(checks.contains("openlens.identify(user.id"), "{checks}");
}

/// The map of a renamed feature with a success event, and what `verify`
/// says of it when the query per feature answers `rows`.
fn verified(sql: fn(&str) -> Vec<Value>) -> Value {
    let mut fake = wired();
    let yaml = "features:\n  - key: share\n    name: Share\n    renamed_from: [export]\n    success: link_copied\n    entry: { routes: ['/share/:id'] }\n  - key: reports\n    name: Reports\n    entry: { routes: ['/reports'] }\n";
    fake.routes[0].3 = json!({ "version": 3, "yaml": yaml });
    fake.sql = sql;
    verify_report(&fake, "app").unwrap()
}

/// As the board does: a former key is its feature's, and so is its
/// success event.
#[test]
fn verify_counts_a_renamed_feature_and_its_success_event() {
    let report = verified(|q| {
        if q.contains("GROUP BY 1, 2") {
            assert!(q.contains("feature IN ('export') THEN 'share'"), "{q}");
            assert!(q.contains("event = 'link_copied' THEN 'share'"), "{q}");
            vec![
                json!({ "feature": "share", "n": 7 }),
                // Were the server to give the former key as it is.
                json!({ "feature": "export", "n": 2 }),
                json!({ "feature": "not-in-the-map", "n": 5 }),
                json!({ "path": "/share/42", "n": 3 }),
                json!({ "path": "/elsewhere", "n": 9 }),
            ]
        } else if q.contains("GROUP BY") {
            Vec::new()
        } else {
            n(5)
        }
    });
    assert_eq!(
        report["features"],
        json!([
            { "key": "share", "events_last_day": 12 },
            { "key": "reports", "events_last_day": 0 },
        ])
    );
    assert_eq!(report["features_partial"], false);
}

#[test]
fn verify_does_not_call_a_feature_unused_from_part_of_the_pages() {
    let report = verified(|q| {
        if q.contains("GROUP BY 1, 2") {
            (0..10_000)
                .map(|i| json!({ "path": format!("/share/{i}"), "n": 1 }))
                .collect()
        } else if q.contains("GROUP BY") {
            Vec::new()
        } else {
            n(5)
        }
    });
    assert_eq!(report["features_partial"], true);
    assert_eq!(report["features"][0]["events_last_day"], 10_000);
    assert!(
        report["features"][1]["events_last_day"].is_null(),
        "not known, which is not 0: {}",
        report["features"][1]
    );
    assert!(!report["note"].as_str().unwrap().contains("0 events"));
}

/// A server that takes the test events, for the linkage check (#711).
fn capturing(sql: fn(&str) -> Vec<Value>) -> Fake {
    Fake::new(
        vec![
            ("POST", "/capture", 200, json!({ "accepted": 2 })),
            (
                "GET",
                "/api/projects",
                200,
                json!({ "projects": [{ "id": "app", "key": "pk_app" }] }),
            ),
        ],
        sql,
    )
}

#[test]
fn the_linkage_check_sends_a_visit_then_an_identify_and_finds_it_on_the_person() {
    let one_host = json!([{ "host": "app.example.com", "env": "production" }]);
    let fake = capturing(|_| n(1));
    let c = crate::verify::linkage(&fake, "app", &one_host, std::time::Duration::ZERO).unwrap();
    assert_eq!(c["check"], crate::verify::LINK_CHECK);
    assert_eq!(c["ok"], true, "{c}");
    assert!(
        c["detail"]
            .as_str()
            .unwrap()
            .contains("one production host"),
        "{c}"
    );
    let (_, body) = fake.sent("POST", "/capture").unwrap();
    let body: Value = serde_json::from_str(&body.unwrap()).unwrap();
    let batch = body["batch"].as_array().unwrap();
    let anon = batch[0]["distinct_id"].as_str().unwrap();
    assert_eq!(body["key"], "pk_app");
    assert_eq!(batch[0]["event"], "$pageview");
    assert_eq!(batch[1]["properties"]["$anon_distinct_id"], anon);
    assert_ne!(batch[1]["distinct_id"], anon);
    assert_eq!(
        batch[1]["properties"]["$internal"], true,
        "the test person counts in no number"
    );

    // Not linked: a failed check that says why, and two hosts are named.
    let two_hosts = json!([
        { "host": "www.example.com", "env": "production" },
        { "host": "app.example.com", "env": "production" },
    ]);
    let unlinked = capturing(|q| if q.contains("raw_events") { n(1) } else { n(0) });
    let c =
        crate::verify::linkage(&unlinked, "app", &two_hosts, std::time::Duration::ZERO).unwrap();
    assert_eq!(c["ok"], false, "{c}");
    let detail = c["detail"].as_str().unwrap();
    assert!(
        detail.contains("not given to the person") && detail.contains("www.example.com"),
        "{c}"
    );
}

#[test]
fn release_layers_report_an_unreadable_releases_list_as_inactive() {
    let down = Fake::new(Vec::new(), |_| n(3));
    let layers = release_layers(&down, "app").unwrap();
    let layers = layers.as_array().unwrap();
    assert_eq!(layers[0]["active"], true, "the fingerprint comes from SQL");
    for l in &layers[1..] {
        assert_eq!(l["active"], false);
        assert!(l["detail"].as_str().unwrap().contains("not found"), "{l}");
    }
}

#[test]
fn init_makes_the_deploy_hook_and_lists_the_steps_that_keep_it_running() {
    let url = "https://lens.example.com/hooks/deploy/dh_abc";
    let fake = Fake::new(
        vec![(
            "POST",
            "/api/projects/app/deploy-hook",
            200,
            json!({ "url": url, "note": "Shown once." }),
        )],
        |_| Vec::new(),
    );
    let steps = keep_it_running(&fake, &json!({ "id": "app", "key": "k" }));
    let names: Vec<&str> = steps
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["step"].as_str())
        .collect();
    assert_eq!(names, ["deploy hook", "release step", "rules", "check"]);
    assert_eq!(steps[0]["url"], url);
    assert!(
        steps[1]["do"]
            .as_str()
            .unwrap()
            .contains("openlens-release")
    );
    assert!(
        steps[2]["do"]
            .as_str()
            .unwrap()
            .contains("openlens-cli rules")
    );
    assert!(steps[3]["do"].as_str().unwrap().contains("--project app"));

    // #1150: the guide served at /agents.md, the analysis guide, the
    // findings' note and this step say the same thing.
    let rules = steps[2]["do"].as_str().unwrap().to_owned();
    for (place, text) in [
        ("keep_it_running", rules),
        (
            "wire.md",
            include_str!("../../../docs/agents/wire.md").to_owned(),
        ),
        (
            "analyze.md",
            include_str!("../../../docs/agents/analyze.md").to_owned(),
        ),
        ("the note", crate::mcp_reading::note("findings").unwrap()),
    ] {
        for said in [
            "not_enough_evidence",
            "on a schedule and after each release",
        ] {
            assert!(text.contains(said), "{place} does not say `{said}`");
        }
        let wakes = text.to_lowercase();
        assert!(
            wakes.contains("nothing wakes"),
            "{place}: who starts the agent?"
        );
    }

    // A hook that cannot be made says how to make it, and shows no URL.
    let refused = Fake::new(Vec::new(), |_| Vec::new());
    let steps = keep_it_running(&refused, &json!({ "id": "app" }));
    assert!(steps[0]["url"].is_null());
    assert!(steps[0]["do"].as_str().unwrap().contains("deploy_hook"));
}

/// #799: the MCP `init` returns what `openlens-cli init` does, so an agent
/// over MCP gets the deploy hook URL (shown only then) and the steps.
#[test]
fn mcp_init_returns_the_deploy_hook_like_the_cli() {
    use openlens_mcp::Tools;
    let url = "https://lens.example.com/hooks/deploy/dh_abc";
    let fake = Fake::new(
        vec![
            (
                "POST",
                "/api/projects/app/deploy-hook",
                200,
                json!({ "url": url }),
            ),
            (
                "POST",
                "/api/projects",
                201,
                json!({ "id": "app", "key": "k" }),
            ),
        ],
        |_| Vec::new(),
    );
    let tools = crate::OpenLensTools::without_files(fake, crate::Profile::Product);
    let v = tools.call("init", &json!({ "name": "App" })).unwrap();
    assert_eq!(v["key"], "k", "the created project is still returned");
    assert_eq!(v["keep_it_running"][0]["url"], url);
    assert!(
        tools
            .client
            .sent("POST", "/api/projects/app/deploy-hook")
            .is_some()
    );
}

#[test]
fn suggested_features_turns_unclaimed_production_usage_into_entries() {
    // Findings as map health writes them (crates/engine/src/maphealth.rs, drift.rs).
    let health = json!({ "coverage": 0.7, "findings": [
        { "kind": "coverage", "level": "warning", "feature": null,
          "message": "`/billing/:id/invoices` is used but belongs to no feature",
          "evidence": "400 pages and clicks in 30 days (20% of all)",
          "fix": "# Add the route to the feature it belongs to, or declare it:\n- key: billing-invoices\n  name: billing invoices\n  entry:\n    routes: [\"/billing/:id/invoices\"]",
          "impact": 400 },
        { "kind": "overlap", "level": "warning", "feature": "b", "message": "m", "evidence": "e",
          "fix": "- key: a\n  entry:\n    routes: [<narrower routes>]", "impact": 50 },
        { "kind": "drift", "level": "warning", "feature": null,
          "message": "`/reports` is new in release `v9` and no feature claims it",
          "evidence": "30 pages and clicks in `v9` (3% of the release), none before it",
          "fix": "# A new feature of this release, or a new route of an existing one:\n- key: reports\n  name: reports\n  entry:\n    routes: [\"/reports\"]",
          "impact": 30 },
        { "kind": "undeclared", "level": "warning", "feature": "export_pdf",
          "message": "the app tags `export_pdf` (data-feature) but the map has no such feature",
          "evidence": "12 events in 30 days", "fix": "- key: export_pdf", "impact": 12 },
    ]});
    let fake = Fake::new(
        vec![("GET", "/api/projects/app/feature-map/health", 200, health)],
        |_| Vec::new(),
    );
    let v = tool(&fake, "suggested_features", &json!({ "project": "app" })).unwrap();
    let (path, _) = fake
        .sent("GET", "/api/projects/app/feature-map/health")
        .unwrap();
    assert!(path.contains("env=production"), "{path}");
    let picks = v["suggestions"].as_array().unwrap();
    let keys: Vec<&str> = picks
        .iter()
        .filter_map(|p| p["feature"]["key"].as_str())
        .collect();
    assert_eq!(keys, ["billing-invoices", "reports", "export_pdf"]);
    assert_eq!(
        picks[0]["feature"]["entry"]["routes"],
        json!(["/billing/:id/invoices"])
    );
    for p in picks {
        // Each proposal is what set_feature takes.
        serde_json::from_value::<openlens_featuremap::Feature>(p["feature"].clone()).unwrap();
    }
    assert!(
        proposal(
            &json!({ "kind": "coverage", "fix": "- key: ../x\n  entry:\n    routes: [\"/x\"]" })
        )
        .is_none()
    );
}

#[test]
fn set_feature_updates_one_entry_and_pushes_a_map_that_reads_back() {
    let stored = "version: 1\nroles:\n  - key: admin\n    match: [\"owner\"]\nfeatures:\n  - key: write-entry\n    name: Write\n    success: entry_saved\n  - key: insights\n    name: Insights\n";
    let fake = Fake::new(
        vec![
            (
                "GET",
                "/api/projects/app/feature-map",
                200,
                json!({ "version": 4, "yaml": stored }),
            ),
            (
                "PUT",
                "/api/projects/app/feature-map",
                200,
                json!({ "version": 5 }),
            ),
        ],
        |_| Vec::new(),
    );
    let args = json!({ "project": "app", "message": "route moved",
        "feature": { "key": "write-entry", "name": "Write", "entry": { "routes": ["/write"] }, "success": "entry_saved", "paths": ["src/editor/**"] } });
    let v = tool(&fake, "set_feature", &args).unwrap();
    assert_eq!(v["action"], "updated");
    let (path, body) = fake.sent("PUT", "/api/projects/app/feature-map").unwrap();
    assert!(path.contains("message=route%20moved"), "{path}");
    let pushed = openlens_featuremap::parse(&body.unwrap()).map.unwrap();
    assert_eq!(pushed.features.len(), 2, "the other entry is kept");
    assert_eq!(pushed.features[0].entry.routes, ["/write"]);
    assert_eq!(
        pushed.features[0].paths,
        ["src/editor/**"],
        "code paths are carried"
    );
    assert_eq!(pushed.roles.len(), 1);

    // No map yet: the entry starts one.
    let empty = Fake::new(
        vec![(
            "PUT",
            "/api/projects/app/feature-map",
            200,
            json!({ "version": 1 }),
        )],
        |_| Vec::new(),
    );
    let v = tool(&empty, "set_feature", &args).unwrap();
    assert_eq!(v["action"], "added");

    // Not an entry: refused before anything is sent.
    let bad = json!({ "project": "app", "feature": { "key": "x", "name": "X", "colour": "red" } });
    assert!(tool(&empty, "set_feature", &bad).is_err());
    let bad_key = json!({ "project": "app", "feature": { "key": "../x", "name": "X" } });
    assert!(tool(&empty, "set_feature", &bad_key).is_err());
}

#[test]
fn each_settled_flag_comes_with_its_page_views_and_no_verdict() {
    let v = measured(
        &[
            ("gone", "off"),
            ("draft", "off"),
            ("half", "on_for_everyone"),
        ],
        &[(0, 40), (0, 0), (150, 0)],
        200,
        &["beta"],
    );
    let flags = v["flags"].as_array().unwrap();
    assert_eq!(flags.len(), 3, "every settled flag, whatever its use: {v}");
    assert_eq!(
        (&flags[0]["recent_views"], &flags[0]["earlier_views"]),
        (&json!(0), &json!(40))
    );
    assert_eq!(flags[1]["earlier_views"], 0);
    assert_eq!(flags[2]["recent_share"], 0.75);
    assert_eq!(v["page_views"], 200);
    assert_eq!(v["in_rollout"], json!(["beta"]));
    // No page view: no share, not a share of zero.
    let quiet = measured(&[("gone", "off")], &[(0, 0)], 0, &[]);
    assert!(quiet["flags"][0]["recent_share"].is_null(), "{quiet}");
}

#[test]
fn stale_flags_measures_only_settled_flags_from_production_page_views() {
    let fake = Fake::new(
        vec![(
            "GET",
            "/api/projects/app/flags",
            200,
            json!({ "flags": [
                { "key": "old-editor", "enabled": false, "rollout": 0 },
                { "key": "new-nav", "enabled": true, "rollout": 100 },
                { "key": "beta", "enabled": true, "rollout": 100, "roles": ["admin"] },
                { "key": "ramp", "enabled": true, "rollout": 30 },
            ]}),
        )],
        |q| {
            assert!(q.contains(",old-editor,") && q.contains(",new-nav,"), "{q}");
            assert!(q.contains("environment = 'production'") && q.contains("'$pageview'"));
            vec![json!({ "n": 300, "a0": 0, "b0": 25, "a1": 299, "b1": 10 })]
        },
    );
    let v = tool(&fake, "stale_flags", &json!({ "project": "app" })).unwrap();
    let settled: Vec<&str> = v["flags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["key"].as_str())
        .collect();
    assert_eq!(settled, ["old-editor", "new-nav"]);
    assert_eq!(v["in_rollout"], json!(["beta", "ramp"]));
}

/// `verify` reports the project's one checklist (#799) and the required
/// steps that wait for the human, never the optional ones.
#[test]
fn verify_reports_the_checklist_and_the_human_steps_left() {
    let mut fake = wired();
    fake.routes.push((
        "GET",
        "/api/setup",
        200,
        json!({ "projects": [
            { "id": "other", "steps": [] },
            { "id": "app", "steps": [
                { "key": "map", "by": "agent", "required": true, "done": true, "label": "Feature map pushed" },
                { "key": "app_url", "by": "human", "required": true, "done": false, "label": "App address" },
                { "key": "s3", "by": "human", "required": false, "done": false, "label": "S3 copy" },
            ] },
        ] }),
    ));
    fake.routes.push((
        "GET",
        "/api/projects/app/kpi-report",
        200,
        json!({ "capture_coverage": { "share": 0.7, "why": null } }),
    ));
    let report = verify_report(&fake, "app").unwrap();
    // #1099: what OpenLens sees, required for nothing.
    assert_eq!(report["capture_coverage"]["share"], json!(0.7));
    assert_eq!(report["setup"]["id"], "app");
    assert_eq!(report["human_todo"], json!(["App address"]));
    assert!(fake.sent("GET", "/api/setup?project=app").is_some());
}
