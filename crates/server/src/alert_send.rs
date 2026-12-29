//! Sending on alert channels (#800, D-128): one message on one webhook or
//! ntfy topic, in the channel's format (built by the engine:
//! `alert_channels::formats`), and the delivery to
//! every channel that serves a project, each attempt in the channel's log.
//!
//! A 5xx or no answer (a timeout, a refused connection) is tried again
//! after 1 then 4 minutes (`RETRY_AFTER`), in the background; a 4xx is
//! not. At most [`MAX_PENDING`] channels wait for a retry at once, and a
//! restart drops the waiting retries (the log shows the last attempt), as
//! does the end of the incident for the message that announced it.
//! No answer, error or log line carries a channel's target: only its
//! masked form.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use openlens_engine::commands::alert_channels::{
    self as ch, Attempt, MAX_EXCERPT, Message, RETRY_AFTER,
};
use openlens_engine::commands::alerts::Delivery;
use openlens_meta::AlertChannel;

use crate::AppState;

/// Channels waiting for a retry at most.
const MAX_PENDING: usize = 100;
static PENDING: AtomicUsize = AtomicUsize::new(0);

/// The bytes of an answer read, at most.
const MAX_ANSWER: u64 = 16 * 1024;

/// The start of an answer, on one line.
fn excerpt(body: &str) -> Option<String> {
    let one_line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    (!one_line.is_empty()).then(|| one_line.chars().take(MAX_EXCERPT).collect())
}

/// One message on one channel, once (blocking: run it on
/// `spawn_blocking`), in the channel's format: the engine builds the
/// request, this only sends it.
fn send_blocking(c: &AlertChannel, msg: &Message) -> Attempt {
    let out = match ch::formats::build(c, msg, chrono::Utc::now()) {
        Ok(o) => o,
        Err(e) => {
            return Attempt {
                error: Some(e),
                local: true,
                ..Attempt::default()
            };
        }
    };
    let agent = crate::icon::public_agent("OpenLens alerts", 10, false);
    let mut req = agent.post(&out.url);
    for (name, value) in &out.headers {
        req = req.header(name.as_str(), value.as_str());
    }
    match req.send(&out.body[..]) {
        Ok(mut r) => {
            let status = r.status().as_u16();
            let body = r
                .body_mut()
                .with_config()
                .limit(MAX_ANSWER)
                .read_to_vec()
                .unwrap_or_default();
            let answer = ch::scrub_channel(&String::from_utf8_lossy(&body), c);
            Attempt {
                status: Some(status),
                error: (status >= 300).then(|| format!("HTTP {status}")),
                excerpt: excerpt(&answer),
                local: false,
            }
        }
        Err(e) => Attempt {
            status: None,
            error: Some(ch::scrub_channel(&e.to_string(), c)),
            excerpt: None,
            local: false,
        },
    }
}

/// One message on one channel, once.
pub(crate) async fn send(c: AlertChannel, msg: Message) -> Attempt {
    tokio::task::spawn_blocking(move || send_blocking(&c, &msg))
        .await
        .unwrap_or_else(|_| Attempt {
            error: Some("the send crashed".into()),
            ..Attempt::default()
        })
}

/// Try again after each of `waits` (seconds), while the failure is a 5xx or
/// no answer, the channel still exists and the message still holds: one
/// that says a problem started is dropped once its incident is over, or it
/// would arrive after the end and open it again.
async fn try_again(state: &AppState, id: i64, msg: &Message, waits: [u64; 2]) {
    let mut attempt = 1;
    for wait in waits {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        let over = !msg.resolved
            && state
                .meta
                .incident_over(&msg.project, &msg.rule)
                .unwrap_or(false);
        if over {
            break;
        }
        // Removed or changed meanwhile: its current target, or nothing.
        let Some(now) = state.meta.alert_channel(id).ok().flatten() else {
            break;
        };
        attempt += 1;
        let got = send(now, msg.clone()).await;
        ch::record(&state.meta, id, msg, attempt, &got);
        if !got.transient() {
            break;
        }
    }
}

/// [`try_again`] in the background, after each of `RETRY_AFTER`. Whether a
/// retry was planned (not when [`MAX_PENDING`] already wait).
fn retry(state: &AppState, c: &AlertChannel, msg: &Message) -> bool {
    if PENDING.fetch_add(1, Ordering::SeqCst) >= MAX_PENDING {
        PENDING.fetch_sub(1, Ordering::SeqCst);
        return false;
    }
    let (state, id, msg) = (state.clone(), c.id, msg.clone());
    tokio::spawn(async move {
        try_again(&state, id, &msg, RETRY_AFTER).await;
        PENDING.fetch_sub(1, Ordering::SeqCst);
    });
    true
}

/// The message on every channel that serves its project (its own and the
/// inherited ones) and whose routing takes it (#800), each attempt
/// recorded in the channel's log.
pub(crate) async fn deliver(state: &AppState, msg: &Message) -> Vec<Delivery> {
    let mut out = Vec::new();
    for c in ch::routing::routed(&state.meta, msg) {
        let got = send(c.clone(), msg.clone()).await;
        ch::record(&state.meta, c.id, msg, 1, &got);
        let retrying = got.transient() && retry(state, &c, msg);
        if let Some(e) = &got.error {
            tracing::warn!(project = %msg.project, channel = c.id, %e, retrying, "alert not delivered");
        }
        out.push(Delivery {
            channel: c.kind.clone(),
            error: got.error,
            target: Some((c.id, ch::mask(&c.target))),
            status: got.status,
            retrying,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[tokio::test]
    async fn a_retry_never_announces_an_incident_that_is_over() {
        let dir = tempfile::tempdir().unwrap();
        let (writer, _) =
            openlens_storage::Writer::open(dir.path(), openlens_storage::FlushPolicy::default())
                .unwrap();
        let state = AppState {
            meta: Arc::new(openlens_meta::Meta::in_memory().unwrap()),
            writer: Arc::new(Mutex::new(writer)),
            query: openlens_query::QueryEngine::new(dir.path(), openlens_query::Limits::default()),
            data_dir: dir.path().to_path_buf(),
            admin_token_hash: "x".into(),
            session_key: "k".into(),
            boards: Default::default(),
            flushing: Default::default(),
            metrics: Default::default(),
            disk_space: crate::disk_space,
            session_gen: Default::default(),
            caches: Default::default(),
        };
        let m = &state.meta;
        let project = m.create_project("shop", None).unwrap().id;
        // A private address: refused without a request, so always no answer.
        let id = m
            .add_alert_channel(&AlertChannel {
                id: 0,
                project: project.clone(),
                kind: ch::WEBHOOK.into(),
                target: "https://127.0.0.1/hook".into(),
                label: String::new(),
                created_at: 0,
                config: String::new(),
            })
            .unwrap();
        let msg = |rule: &str, resolved| Message {
            project: project.clone(),
            title: "shop".into(),
            rule: rule.into(),
            resolved,
            ..Message::default()
        };
        let tries = || m.alert_deliveries(id).unwrap().len();
        let down = m.start_incident(&project, "down", 100, "HTTP 503").unwrap();
        try_again(&state, id, &msg("down", false), [0, 0]).await;
        assert_eq!(tries(), 2, "still down: tried again");
        m.end_incident(down, 200).unwrap();
        try_again(&state, id, &msg("down", false), [0, 0]).await;
        assert_eq!(tries(), 2, "over: not announced any more");
        try_again(&state, id, &msg("down", true), [0, 0]).await;
        assert_eq!(tries(), 4, "its end still is");
        // A new error is announced and closed at once.
        let new = m.start_incident(&project, "rule:a:b", 300, "boom").unwrap();
        m.end_incident(new, 300).unwrap();
        try_again(&state, id, &msg("rule:a:b", false), [0, 0]).await;
        assert_eq!(tries(), 6);
    }
}
