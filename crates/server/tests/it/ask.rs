//! Ask: every call to the model is paid for, so every one is counted in the
//! project's day.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::sync::Semaphore;

use super::*;

/// A model that gives its answers in turn, each once `go` lets it.
struct Model {
    base: String,
    asked: Arc<AtomicUsize>,
    /// The last question it got, as sent.
    last: Arc<Mutex<String>>,
    go: Arc<Semaphore>,
}

async fn model(answers: Vec<(StatusCode, serde_json::Value)>) -> Model {
    let (asked, go) = (Arc::new(AtomicUsize::new(0)), Arc::new(Semaphore::new(0)));
    let last = Arc::new(Mutex::new(String::new()));
    let (count, gate, got) = (asked.clone(), go.clone(), last.clone());
    let answer = move |body: axum::body::Bytes| {
        *got.lock().unwrap() = String::from_utf8_lossy(&body).into_owned();
        let n = count.fetch_add(1, Ordering::SeqCst);
        let (status, said) = answers[n].clone();
        let gate = gate.clone();
        async move {
            gate.acquire().await.unwrap().forget();
            (status, axum::Json(said))
        }
    };
    let app = axum::Router::new().route("/v1/chat/completions", axum::routing::post(answer));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    Model {
        base,
        asked,
        last,
        go,
    }
}

fn says(text: &str, tokens: i64) -> (StatusCode, serde_json::Value) {
    let said = serde_json::json!({
        "choices": [{ "finish_reason": "stop", "message": { "content": text } }],
        "usage": { "prompt_tokens": tokens - 1, "completion_tokens": 1 },
    });
    (StatusCode::OK, said)
}

fn looks_up_the_goals(tokens: i64) -> (StatusCode, serde_json::Value) {
    let call = serde_json::json!({
        "id": "c1", "type": "function", "function": { "name": "goals", "arguments": "{}" },
    });
    let said = serde_json::json!({
        "choices": [{ "finish_reason": "tool_calls", "message": { "tool_calls": [call] } }],
        "usage": { "prompt_tokens": tokens - 1, "completion_tokens": 1 },
    });
    (StatusCode::OK, said)
}

/// The owner's cookie, once Ask uses `m`.
async fn ask_with(h: &Harness, m: &Model) -> String {
    let owner = login_cookie(h).await;
    let form = format!(
        "action=save&preset=custom&provider=openai-compatible&base_url={}&model=m1",
        m.base
    );
    let (s, page) = post_form_body(h, "/settings/ai", &owner, &form).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    owner
}

/// The tokens counted today.
fn counted(h: &Harness) -> i64 {
    let stored = h.state.meta.project_setting("default", "ask_usage");
    let day: Option<(String, i64)> = stored
        .unwrap()
        .map(|kept| serde_json::from_str(&kept).unwrap());
    day.map_or(0, |(_, tokens)| tokens)
}

const QUESTION: &str = "question=how+many+users";

#[tokio::test]
async fn an_answer_that_comes_after_its_page_is_gone_is_counted() {
    let h = harness();
    let m = model(vec![says("Ten.", 40)]).await;
    let owner = ask_with(&h, &m).await;
    let asked = async {
        while m.asked.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    // The page is dropped while the model thinks, as at its deadline.
    tokio::select! {
        s = post_form(&h, "/p/default/ask", &owner, QUESTION) => panic!("answered: {s}"),
        () = asked => {}
    }
    assert_eq!(counted(&h), 0);
    m.go.add_permits(1);
    let soon = std::time::Instant::now() + Duration::from_secs(30);
    while counted(&h) == 0 && std::time::Instant::now() < soon {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(counted(&h), 40);
}

#[tokio::test]
async fn each_call_of_a_question_is_counted_once_even_when_the_next_one_fails() {
    let down = (StatusCode::BAD_GATEWAY, serde_json::json!({}));
    for (last, status, total) in [
        (says("Ten.", 12), StatusCode::SEE_OTHER, 42),
        (down, StatusCode::BAD_REQUEST, 30),
    ] {
        let h = harness();
        let m = model(vec![looks_up_the_goals(30), last]).await;
        m.go.add_permits(2);
        let owner = ask_with(&h, &m).await;
        let s = post_form(&h, "/p/default/ask", &owner, QUESTION).await;
        assert_eq!(s, status);
        assert_eq!(counted(&h), total);
        // The turn still says what the whole question took.
        let log = h.state.meta.audit_log(50).unwrap();
        let said = log.iter().find(|e| e.3 == "ask.question");
        let whole = (s == StatusCode::SEE_OTHER).then(|| format!("{total} tokens"));
        assert_eq!(said.map(|e| e.4.clone()), whole);
    }
}

/// With anonymous users, the model is told how to count people over several
/// days as the board does (D-322); without them, nothing about it.
#[tokio::test]
async fn the_model_knows_that_an_anonymous_user_has_a_key_for_each_day() {
    for (id, told) in [("$cookieless", false), ("$cookieless_user", true)] {
        let h = harness();
        openlens_server::identity::backfill(&h.state, "default")
            .await
            .unwrap();
        let view = serde_json::json!({"event": "$pageview", "distinct_id": id,
            "session_id": "$cookieless", "properties": {"$pathname": "/"}});
        let body = serde_json::json!({ "key": h.key, "batch": [view] }).to_string();
        let (s, v) = post(&h, "/capture", body.into_bytes(), false).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        openlens_server::flush_now(&h.state).unwrap();
        let m = model(vec![says("Ten.", 12)]).await;
        m.go.add_permits(1);
        let owner = ask_with(&h, &m).await;
        let s = post_form(&h, "/p/default/ask", &owner, QUESTION).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        let asked = m.last.lock().unwrap().clone();
        assert!(asked.contains("MAU 1"), "{asked}");
        assert_eq!(asked.contains("another user_key every UTC day"), told);
    }
}

/// The model calls these tools, each with its arguments.
fn calls(all: &[(&str, serde_json::Value)]) -> (StatusCode, serde_json::Value) {
    let calls: Vec<serde_json::Value> = all
        .iter()
        .enumerate()
        .map(|(i, (name, args))| {
            serde_json::json!({ "id": format!("c{i}"), "type": "function",
                "function": { "name": name, "arguments": args.to_string() } })
        })
        .collect();
    let said = serde_json::json!({
        "choices": [{ "finish_reason": "tool_calls", "message": { "tool_calls": calls } }],
        "usage": { "prompt_tokens": 9, "completion_tokens": 1 },
    });
    (StatusCode::OK, said)
}

/// The changes the page offers to apply, by their token.
fn offered(page: &str) -> Vec<String> {
    page.split("name=\"token\" value=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next().map(str::to_owned))
        .collect()
}

async fn put_flag(h: &Harness, key: &str, rollout: u8) {
    let flag = serde_json::json!({ "key": key, "enabled": true, "rollout": rollout });
    let uri = format!("/api/projects/default/flags/{key}");
    let (s, v) = crate::team::api_as(h, "PUT", &uri, "adm_test", &flag.to_string()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// The rollout of a flag as it is stored.
fn rollout(h: &Harness, key: &str) -> u64 {
    let all = h.state.meta.flags("default").unwrap();
    all.iter()
        .map(|f| serde_json::from_str::<serde_json::Value>(f).unwrap())
        .find(|f| f["key"] == key)
        .and_then(|f| f["rollout"].as_u64())
        .unwrap()
}

/// The proposal was read at 10%: confirmed later, it does not undo what
/// somebody did to the flag meanwhile (D-351).
#[tokio::test]
async fn a_proposal_on_a_flag_that_changed_since_is_refused() {
    let h = harness();
    put_flag(&h, "editor", 10).await;
    let propose = serde_json::json!({ "key": "editor", "rollout": 100 });
    let m = model(vec![calls(&[("propose_flag", propose)]), says("Done.", 5)]).await;
    m.go.add_permits(2);
    let owner = ask_with(&h, &m).await;
    let s = post_form(&h, "/p/default/ask", &owner, QUESTION).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let page = body_text(get(&h, "/p/default/ask", Some(&owner), false).await).await;
    let tokens = offered(&page);
    assert_eq!(tokens.len(), 1, "{page}");

    put_flag(&h, "editor", 0).await;
    let confirm = format!("token={}", tokens[0]);
    let s = post_form(&h, "/p/default/ask/confirm", &owner, &confirm).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(rollout(&h, "editor"), 0, "their change stays");
    let page = body_text(get(&h, "/p/default/ask", Some(&owner), false).await).await;
    assert!(
        page.contains("The flag changed since you read it"),
        "{page}"
    );
    assert!(page.contains("Ask again"), "{page}");
}

/// Two changes proposed in one question are both there to confirm, each on
/// its own (#1277).
#[tokio::test]
async fn every_change_a_question_proposes_can_be_confirmed() {
    let h = harness();
    put_flag(&h, "editor", 10).await;
    put_flag(&h, "search", 10).await;
    let propose = |key: &str| {
        let args = serde_json::json!({ "key": key, "rollout": 100 });
        ("propose_flag", args)
    };
    // The same one twice is offered once.
    let both = calls(&[propose("editor"), propose("search"), propose("editor")]);
    let m = model(vec![both, says("Done.", 5)]).await;
    m.go.add_permits(2);
    let owner = ask_with(&h, &m).await;
    let s = post_form(&h, "/p/default/ask", &owner, QUESTION).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let page = body_text(get(&h, "/p/default/ask", Some(&owner), false).await).await;
    let tokens = offered(&page);
    assert_eq!(tokens.len(), 2, "{page}");

    for (token, left, now) in [(&tokens[0], 1, (100, 10)), (&tokens[1], 0, (100, 100))] {
        let confirm = format!("token={token}");
        let s = post_form(&h, "/p/default/ask/confirm", &owner, &confirm).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        assert_eq!((rollout(&h, "editor"), rollout(&h, "search")), now);
        let page = body_text(get(&h, "/p/default/ask", Some(&owner), false).await).await;
        assert_eq!(offered(&page).len(), left, "{page}");
    }
    let page = body_text(get(&h, "/p/default/ask", Some(&owner), false).await).await;
    assert_eq!(page.matches("✓ Applied").count(), 2, "{page}");
}

/// *No thanks* removes one change and its token; the other of the same
/// question still waits, also for somebody else's token (#1436).
#[tokio::test]
async fn no_thanks_removes_one_proposal_and_only_its_own() {
    let h = harness();
    put_flag(&h, "editor", 10).await;
    put_flag(&h, "search", 10).await;
    let propose = |key: &str| {
        let args = serde_json::json!({ "key": key, "rollout": 100 });
        ("propose_flag", args)
    };
    let both = calls(&[propose("editor"), propose("search")]);
    let m = model(vec![both, says("Done.", 5)]).await;
    m.go.add_permits(2);
    let owner = ask_with(&h, &m).await;
    let s = post_form(&h, "/p/default/ask", &owner, QUESTION).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let page = body_text(get(&h, "/p/default/ask", Some(&owner), false).await).await;
    let said = "Flag editor: on for 10% of people → on for 100% of people";
    assert!(page.contains(said), "{page}");
    let tokens = offered(&page);
    assert_eq!(tokens.len(), 2, "{page}");
    assert_eq!((rollout(&h, "editor"), rollout(&h, "search")), (10, 10));

    let other = serde_json::json!({
        "email": format!("ben{}example.com", '\u{40}'), "role": "admin", "projects": ["default"],
    });
    let other = invite(&h, other).await;
    for action in ["decline", "confirm"] {
        let uri = format!("/p/default/ask/{action}");
        let s = post_form(&h, &uri, &other, &format!("token={}", tokens[1])).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{action} by somebody else");
    }

    let first = format!("token={}", tokens[0]);
    let s = post_form(&h, "/p/default/ask/decline", &owner, &first).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let page = body_text(get(&h, "/p/default/ask", Some(&owner), false).await).await;
    assert_eq!(offered(&page), tokens[1..], "{page}");
    for action in ["confirm", "decline"] {
        let uri = format!("/p/default/ask/{action}");
        let s = post_form(&h, &uri, &owner, &first).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{action}: it ended");
    }
    assert_eq!(rollout(&h, "editor"), 10);

    let second = format!("token={}", tokens[1]);
    let s = post_form(&h, "/p/default/ask/confirm", &owner, &second).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    assert_eq!((rollout(&h, "editor"), rollout(&h, "search")), (10, 100));
}

/// A goal is proposed in words, and names the one already set on its
/// measure; nothing is set before the click (#1436).
#[tokio::test]
async fn a_proposed_goal_names_the_one_already_set() {
    let h = harness();
    let set = serde_json::json!([{
        "id": "g1", "kpi": "task_completion", "target": 0.8, "up": true,
        "deadline": "2099-01-31", "baseline": 0.7, "created": "2026-01-01",
    }])
    .to_string();
    let meta = &h.state.meta;
    meta.set_project_setting("default", "goals", &set).unwrap();
    let goal = serde_json::json!({
        "kpi": "task_completion", "target": 0.84, "deadline": "2099-03-31",
    });
    let m = model(vec![calls(&[("propose_goal", goal)]), says("Done.", 5)]).await;
    m.go.add_permits(2);
    let owner = ask_with(&h, &m).await;
    let s = post_form(&h, "/p/default/ask", &owner, QUESTION).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let page = body_text(get(&h, "/p/default/ask", Some(&owner), false).await).await;
    for said in [
        "Goal: Finished, 84% or more by 31 March 2099",
        "adds a goal and replaces none",
        "Finished, 80% or more by 31 January 2099",
        "Set the goal",
    ] {
        assert!(page.contains(said), "{said}: {page}");
    }
    let now = meta.project_setting("default", "goals").unwrap();
    assert_eq!(now.as_deref(), Some(set.as_str()), "nothing changed");
}

/// The turns kept for everybody who asked in the project.
fn kept(h: &Harness) -> Vec<serde_json::Value> {
    let turns = std::cell::RefCell::new(Vec::new());
    let read = |stored: &str| {
        let all: Vec<serde_json::Value> = serde_json::from_str(stored).unwrap();
        turns.borrow_mut().extend(all);
        false
    };
    let meta = &h.state.meta;
    meta.delete_project_settings("default", "ask:", read)
        .unwrap();
    turns.into_inner()
}

/// The model names the facts it used; the numbers and the words are those
/// that the server read, and an invented id is nothing (D-430).
#[tokio::test]
async fn the_facts_of_an_answer_are_the_servers() {
    let h = harness();
    let (s, v) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    openlens_server::flush_now(&h.state).unwrap();
    let query = "SELECT count(*) AS n FROM events";
    let looks = calls(&[
        ("kpi", serde_json::json!({})),
        ("sql", serde_json::json!({ "query": query })),
    ]);
    let said =
        "4,000 people came.\n\n? Who?\nFACTS: f1, f99 (4,000 people), f1\nLIMIT: One day only.";
    let m = model(vec![looks, says(said, 5), says("Yes.", 5)]).await;
    m.go.add_permits(3);
    let owner = ask_with(&h, &m).await;
    for question in [QUESTION, "question=really"] {
        let s = post_form(&h, "/p/default/ask", &owner, question).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
    }
    let turns = kept(&h);
    let (first, second) = (&turns[0], &turns[1]);
    assert_eq!(first["answer"], "4,000 people came.\n\n? Who?");
    assert_eq!(first["limit"], "One day only.");
    let facts = first["facts"].as_array().unwrap();
    assert_eq!(facts.len(), 1, "{first}");
    assert_eq!(facts[0]["value"], "1");
    assert_eq!(facts[0]["text"], "person used the app");
    let link = facts[0]["link"].as_str().unwrap();
    let page = get(&h, link, Some(&owner), false).await;
    assert_eq!(page.status(), StatusCode::OK, "{link}");

    // The next question starts without them, and says nothing of its limit.
    assert!(second["facts"].is_null(), "{second}");
    assert!(!second["limit"].as_str().unwrap().is_empty());
    let sent = m.last.lock().unwrap().clone();
    assert!(sent.contains("4,000 people came."), "{sent}");
    assert!(!sent.contains("f99"), "{sent}");
}

/// The three lookups of a curve, a page and the feedback give the model
/// numbers and names of the app; one that fails says so, and has no fact
/// (#1435).
#[tokio::test]
async fn no_text_of_a_user_and_no_id_is_sent_and_the_curve_is_kept() {
    let mut h = harness();
    super::voice::put_map(
        &h,
        "features:\n  - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n",
    )
    .await;
    let at = (chrono::Utc::now() - chrono::Duration::days(2)).to_rfc3339();
    let event = |i: usize, name: &str, props: serde_json::Value| {
        serde_json::json!({ "event": name, "distinct_id": format!("planted-user-{i}"),
            "session_id": format!("planted-session-{i}"), "timestamp": at, "properties": props })
    };
    let mut all = Vec::new();
    for i in 0..6 {
        let on = |more: &str| {
            let mut props = serde_json::json!({ "$pathname": "/export", "$tag": "button" });
            props["$text"] = more.into();
            props
        };
        all.push(event(i, "$identify", serde_json::json!({})));
        all.push(event(i, "$pageview", on("")));
        all.push(event(i, "$click", on("Start")));
        if i == 0 {
            all.push(event(i, "$click", on("Planted Name")));
        }
        let said =
            serde_json::json!({ "$text": "planted words", "$about": "export", "$rating": 2 });
        all.push(event(i, "$feedback", said));
    }
    super::voice::capture(&h, all).await;
    let looks = calls(&[
        ("trend", serde_json::json!({ "feature": "export" })),
        ("trend", serde_json::json!({ "measure": "sessions" })),
        ("page", serde_json::json!({ "path": "/export" })),
        ("feedback", serde_json::json!({})),
    ]);
    let again = calls(&[("page", serde_json::json!({ "path": "/export" }))]);
    let said = "Six people.\nFACTS: f1, f3\nLIMIT: Few people.";
    let m = model(vec![looks, says(said, 5), again, says(said, 5)]).await;
    m.go.add_permits(4);
    let owner = ask_with(&h, &m).await;
    let s = post_form(&h, "/p/default/ask", &owner, QUESTION).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let sent = m.last.lock().unwrap().clone();
    for given in [
        "people used Export",
        "clicks on Start",
        "about Export",
        "rated 2 of 5",
    ] {
        assert!(sent.contains(given), "{given}: {sent}");
    }
    for hidden in ["planted", "Planted"] {
        assert!(!sent.contains(hidden), "{sent}");
    }
    let turn = &kept(&h)[0];
    let chart = &turn["chart"];
    let now = chart["now"].as_array().unwrap();
    assert!(now.iter().any(|v| v.as_f64() == Some(6.0)), "{chart}");
    // Nobody came before: there is no second curve.
    assert_eq!(chart["before"].as_array().unwrap().len(), 0, "{chart}");
    assert!(
        chart["title"].as_str().unwrap().contains("Export"),
        "{chart}"
    );

    h.state.query = h.state.query.failing_for_tests(&["'$click'"]);
    let s = post_form(&h, "/p/default/ask", &owner, "question=again").await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let sent = m.last.lock().unwrap().clone();
    assert!(sent.contains("could not be read"), "{sent}");
    let turn = &kept(&h)[1];
    assert!(turn["facts"].is_null() && turn["chart"].is_null(), "{turn}");
}
