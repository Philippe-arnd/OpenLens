//! #1144 (D-209): a conclusion recorded over MCP is read back with its
//! author, reason, numbers and date; a revision keeps the earlier one; a
//! read token records nothing.

use super::agent_views::over_mcp;
use super::team::api_as;
use super::*;

const PATH: &str = "/api/projects/default/findings";

async fn token(h: &Harness, scope: &str) -> String {
    let body = serde_json::json!({"scope": scope, "label": "weekly review"}).to_string();
    let (s, v) = api_as(h, "POST", "/api/tokens", "adm_test", &body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["token"].as_str().unwrap().to_owned()
}

/// Four people on release 1.0, and two accounts: one of three people, one
/// of two.
async fn traffic(h: &Harness) {
    let at = (chrono::Utc::now() - chrono::Duration::hours(2)).to_rfc3339();
    let mut events = Vec::new();
    for (who, account) in [
        ("u1", "acme"),
        ("u2", "acme"),
        ("u3", "acme"),
        ("u4", "duo"),
        ("u5", "duo"),
    ] {
        for name in ["$identify", "$pageview"] {
            events.push(serde_json::json!({
                "event": name, "distinct_id": who, "session_id": format!("s-{who}"),
                "timestamp": at,
                "properties": {"$pathname": "/", "$release": "1.0", "$environment": "production",
                    "$account": account}
            }));
        }
    }
    let body = serde_json::json!({ "key": h.key, "batch": events }).to_string();
    let (s, v) = post(h, "/capture", body.into_bytes(), false).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    openlens_server::flush_now(&h.state).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finding_recorded_over_mcp_keeps_its_numbers_and_every_version() {
    let h = harness();
    traffic(&h).await;
    let write = token(&h, "write").await;
    let f = over_mcp(
        &h,
        &write,
        "record_finding",
        serde_json::json!({
            "kind": "app", "conclusion": "problem", "priority": "high",
            "reason": "Half of the sessions leave at the first page.",
            "next_step": "Watch three replays.", "reads": ["kpis"],
            // Not the caller's to say.
            "author": "the owner", "numbers": [{"label": "made up", "value": 99}],
        }),
    )
    .await;
    let id = f["id"].as_i64().unwrap();
    assert!(
        f["author"].as_str().unwrap().contains("weekly review"),
        "{f}"
    );
    assert!(f["at"].as_str().unwrap().starts_with("20"), "{f}");
    let numbers = f["numbers"].as_array().unwrap();
    assert!(
        numbers
            .iter()
            .any(|n| n["label"] == "Sessions" && n["value"] == 5.0),
        "{f}"
    );
    assert!(!f.to_string().contains("made up"), "{f}");

    over_mcp(
        &h,
        &write,
        "record_finding",
        serde_json::json!({"id": id, "conclusion": "not_enough_evidence",
            "reason": "Only five sessions: too few to say."}),
    )
    .await;
    let list = over_mcp(&h, &write, "findings", serde_json::json!({"id": id})).await;
    let f = &list["findings"][0];
    let said: Vec<&str> = f["versions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["conclusion"].as_str())
        .collect();
    assert_eq!(said, ["problem", "not_enough_evidence"], "oldest first");
    assert_eq!(f["conclusion"], "not_enough_evidence");
    assert!(
        list["last_analysis"]["author"]
            .as_str()
            .unwrap()
            .contains("weekly review")
    );

    // Closed, it leaves the list and stays readable.
    over_mcp(
        &h,
        &write,
        "close_finding",
        serde_json::json!({"id": id, "reason": "Measured again."}),
    )
    .await;
    let (_, open) = api_as(&h, "GET", PATH, &write, "").await;
    assert_eq!(open["findings"].as_array().unwrap().len(), 0, "{open}");
    let (_, all) = api_as(&h, "GET", &format!("{PATH}?closed=true"), &write, "").await;
    assert_eq!(all["findings"][0]["closed"]["reason"], "Measured again.");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_subject_or_conclusion_is_refused_and_a_read_token_records_nothing() {
    let h = harness();
    traffic(&h).await;
    let write = token(&h, "write").await;
    let body = |kind: &str, subject: &str, conclusion: &str| {
        serde_json::json!({"kind": kind, "subject": subject, "conclusion": conclusion,
            "reason": "Compared with the week before."})
        .to_string()
    };
    let (s, v) = api_as(&h, "POST", PATH, &write, &body("release", "1.0", "superb")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v.to_string().contains("not_enough_evidence"), "{v}");
    let (s, v) = api_as(&h, "POST", PATH, &write, &body("planet", "1.0", "healthy")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v.to_string().contains("release"), "{v}");
    for (kind, subject) in [("release", "9.9"), ("ticket", "nope"), ("feature", "nope")] {
        let conclusion = "not_enough_evidence";
        let (s, v) = api_as(&h, "POST", PATH, &write, &body(kind, subject, conclusion)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{kind}: {v}");
    }

    let read = token(&h, "read").await;
    let ok = body("release", "1.0", "not_enough_evidence");
    let (s, _) = api_as(&h, "POST", PATH, &read, &ok).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = api_as(&h, "POST", PATH, &write, &ok).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let id = v["id"].as_i64().unwrap();
    for tail in ["revise", "close"] {
        let (s, _) = api_as(&h, "POST", &format!("{PATH}/{id}/{tail}"), &read, &ok).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{tail}");
    }
    let (s, v) = api_as(&h, "GET", PATH, &read, "").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["findings"][0]["versions_count"], 1, "{v}");
    // One open finding per release: the second conclusion is a revision.
    let (s, v) = api_as(&h, "POST", PATH, &write, &ok).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v.to_string().contains(&id.to_string()), "{v}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_of_two_people_is_never_named() {
    let h = harness();
    traffic(&h).await;
    let write = token(&h, "write").await;
    let body = |account: &str| {
        serde_json::json!({"kind": "account", "subject": account, "conclusion": "healthy",
            "reason": "Everyone came back this week."})
        .to_string()
    };
    let (small_status, small) = api_as(&h, "POST", PATH, &write, &body("duo")).await;
    let (_, unknown) = api_as(&h, "POST", PATH, &write, &body("nobody")).await;
    assert_eq!(small_status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(small, unknown, "a small account answers as an unknown one");
    let (s, v) = api_as(&h, "POST", PATH, &write, &body("acme")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// #1150: the path of the agent guide (docs/agents/analyze.md), over MCP:
/// read what is known, read the numbers, then record a finding with its
/// reason, the numbers and their samples.
#[tokio::test(flavor = "multi_thread")]
async fn the_method_of_the_agent_guide_ends_with_a_finding_that_holds_its_samples() {
    let h = harness();
    let ago = |hours: i64| (chrono::Utc::now() - chrono::Duration::hours(hours)).to_rfc3339();
    let mut events = Vec::new();
    for i in 0..4 {
        for (release, hours) in [("v1", 72), ("v2", 30)] {
            let (who, session) = (format!("u{i}"), format!("{release}-s{i}"));
            events.push(serde_json::json!({
                "event": "$pageview", "distinct_id": who, "session_id": session,
                "timestamp": ago(hours),
                "properties": {"$pathname": "/", "$release": release}
            }));
        }
    }
    events.push(serde_json::json!({
        "event": "$error", "distinct_id": "u0", "session_id": "v2-s0", "timestamp": ago(29),
        "properties": {"$message": "TypeError: x is undefined", "$release": "v2"}
    }));
    let body = serde_json::json!({ "key": h.key, "batch": events }).to_string();
    let (s, v) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    openlens_server::flush_now(&h.state).unwrap();
    let write = token(&h, "write").await;
    let none = serde_json::json!({});

    // Before: nobody analysed this app; its goals and rules are read.
    let known = over_mcp(&h, &write, "findings", none.clone()).await;
    assert_eq!(known["findings"].as_array().unwrap().len(), 0, "{known}");
    assert!(known["last_analysis"].is_null(), "{known}");
    for tool in ["goals", "alert_rules"] {
        over_mcp(&h, &write, tool, none.clone()).await;
    }

    // While reading: the release against the days before, with both samples.
    let release = serde_json::json!({"release": "v2"});
    let report = over_mcp(&h, &write, "release_report", release).await;
    let checks = report["checks"].as_array().unwrap();
    let errors = checks.iter().find(|c| c["key"] == "error_rate").unwrap();
    assert!(errors["interval"].is_array(), "{errors}");
    let reason = format!(
        "v2 against the 7 days before: sessions with an error {} (n {}), was {} (n {}), \
         interval {}. One of {} checks. Too few sessions to tell.",
        errors["current"],
        errors["n"],
        errors["previous"],
        errors["n_previous"],
        errors["interval"],
        checks.len()
    );

    // Concluding: not enough evidence is an answer, recorded like another.
    over_mcp(
        &h,
        &write,
        "record_finding",
        serde_json::json!({"kind": "release", "subject": "v2",
            "conclusion": "not_enough_evidence", "reason": reason,
            "next_step": "Read it again after a full week.", "reads": ["release_report"]}),
    )
    .await;

    // After: the next reader finds the reason, the numbers and the samples.
    let known = over_mcp(&h, &write, "findings", none).await;
    let f = &known["findings"][0];
    assert_eq!(f["subject"], "v2", "{f}");
    assert_eq!(f["conclusion"], "not_enough_evidence", "{f}");
    assert_eq!(f["reason"], reason.as_str(), "{f}");
    let kept = f["numbers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["label"] == errors["label"])
        .unwrap();
    assert_eq!(kept["read"], "release_report", "{kept}");
    assert_eq!(kept["value"], errors["current"], "{kept}");
    assert_eq!(
        (&kept["n"], &kept["n_before"]),
        (&errors["n"], &errors["n_previous"])
    );
    assert_eq!(kept["n"], 4, "{kept}");
    assert!(!known["last_analysis"].is_null(), "{known}");
}
