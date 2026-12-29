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
    go: Arc<Semaphore>,
}

async fn model(answers: Vec<(StatusCode, serde_json::Value)>) -> Model {
    let (asked, go) = (Arc::new(AtomicUsize::new(0)), Arc::new(Semaphore::new(0)));
    let (count, gate) = (asked.clone(), go.clone());
    let answer = move |_: axum::body::Bytes| {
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
    Model { base, asked, go }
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
