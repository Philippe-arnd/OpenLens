//! Sending on alert channels (#800, D-128): one message on one webhook or
//! ntfy topic, in the formats alerts always had, and the delivery to
//! every channel that serves a project, each attempt in the channel's log.
//!
//! A 5xx or no answer (a timeout, a refused connection) is tried again
//! after 1 then 4 minutes (`RETRY_AFTER`), in the background; a 4xx is
//! not. At most [`MAX_PENDING`] channels wait for a retry at once, and a
//! restart drops the waiting retries (the log shows the last attempt).
//! No answer, error or log line carries a channel's target: only its
//! masked form.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use openlens_engine::commands::alert_channels::{
    self as ch, Attempt, MAX_EXCERPT, Message, NTFY, RETRY_AFTER,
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
/// `spawn_blocking`).
fn send_blocking(c: &AlertChannel, msg: &Message) -> Attempt {
    let agent = crate::icon::public_agent("OpenLens alerts", 10, false);
    let sent = if c.kind == NTFY {
        let url = if c.target.starts_with("https://") {
            c.target.clone()
        } else {
            format!("https://ntfy.sh/{}", c.target)
        };
        let prio = if msg.resolved { "default" } else { "high" };
        agent
            .post(&url)
            .header("Title", &msg.title)
            .header("Priority", prio)
            .send(msg.body.as_bytes())
    } else {
        let text = format!("{}\n{}", msg.title, msg.body);
        let state = if msg.resolved { "resolved" } else { "open" };
        agent.post(&c.target).send_json(serde_json::json!({
            "text": text, "content": text,
            "project": msg.project, "rule": msg.rule, "state": state,
        }))
    };
    match sent {
        Ok(mut r) => {
            let status = r.status().as_u16();
            let body = r
                .body_mut()
                .with_config()
                .limit(MAX_ANSWER)
                .read_to_vec()
                .unwrap_or_default();
            Attempt {
                status: Some(status),
                error: (status >= 300).then(|| format!("HTTP {status}")),
                excerpt: excerpt(&String::from_utf8_lossy(&body)),
            }
        }
        Err(e) => Attempt {
            status: None,
            error: Some(ch::scrub(&e.to_string(), &c.target)),
            excerpt: None,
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

/// Try again in the background, after each of `RETRY_AFTER`, while the
/// failure is a 5xx or no answer and the channel still exists. Whether a
/// retry was planned (not when [`MAX_PENDING`] already wait).
fn retry(state: &AppState, c: &AlertChannel, msg: &Message) -> bool {
    if PENDING.fetch_add(1, Ordering::SeqCst) >= MAX_PENDING {
        PENDING.fetch_sub(1, Ordering::SeqCst);
        return false;
    }
    let (state, id, msg) = (state.clone(), c.id, msg.clone());
    tokio::spawn(async move {
        let mut attempt = 1;
        for wait in RETRY_AFTER {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            // Removed or changed meanwhile: its current target, or nothing.
            let Some(now) = state.meta.alert_channel(id).ok().flatten() else {
                break;
            };
            attempt += 1;
            let got = send(now, msg.clone()).await;
            ch::record(&state.meta, id, &msg, attempt, &got);
            if !got.transient() {
                break;
            }
        }
        PENDING.fetch_sub(1, Ordering::SeqCst);
    });
    true
}

/// The message on every channel that serves its project (its own and the
/// inherited ones), each attempt recorded in the channel's log.
pub(crate) async fn deliver(state: &AppState, msg: &Message) -> Vec<Delivery> {
    let mut out = Vec::new();
    for c in ch::effective(&state.meta, &msg.project) {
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
