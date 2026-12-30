//! What the tests and the tools ask of a running server.

use super::*;

/// Run one alert pass now (tests and tools; the server runs it every
/// minute by itself).
#[doc(hidden)]
pub async fn alert_tick(state: &AppState, minute: u64) {
    alerts::tick(state, minute).await;
}

/// Send the weekly digest to `to` through the mail server at `url`, as the
/// background job does at `now` (tests).
#[doc(hidden)]
pub async fn digest_for_tests(
    state: &AppState,
    url: &str,
    to: &[String],
    now: chrono::DateTime<chrono::Utc>,
) {
    let mail = digest::Mail {
        url: url.to_owned(),
        to: to.to_vec(),
        // As `OPENLENS_DIGEST_FROM`, when nobody is in the list.
        from: to
            .first()
            .cloned()
            .unwrap_or_else(|| "openlens\u{40}example.com".to_owned()),
    };
    Box::pin(digest::send_week(state, &mail, now)).await;
}

/// Email a login link to `to` through the mail server at `url`, as the sign-in
/// page of the server at `base` does (tests).
#[doc(hidden)]
pub async fn login_email_for_tests(state: &AppState, url: &str, base: &str, to: &str) {
    let from = "openlens\u{40}example.com".to_owned();
    let by = (url.to_owned(), from, base.to_owned());
    web::send_login_link(state, by, to.to_owned()).await;
}

/// Email a test alert about `project` to `to` through the mail server at
/// `url`, as an alert does (tests): why it was not sent.
#[doc(hidden)]
pub async fn alert_email_for_tests(
    state: &AppState,
    url: &str,
    to: &[String],
    project: &str,
) -> Result<(), String> {
    let msg = openlens_engine::commands::alert_channels::Message {
        project: project.to_owned(),
        title: "Test".to_owned(),
        body: "Test".to_owned(),
        rule: "test".to_owned(),
        resolved: false,
        pass: openlens_engine::commands::alert_channels::Pass::default(),
    };
    let from = to.first().cloned().unwrap_or_default();
    alerts::send_email(state, url, &from, to, &msg).await
}

/// Run the start-up step of #1143 now (tests): whether it is done.
#[doc(hidden)]
pub async fn stop_judged_alerts(state: &AppState) -> bool {
    alerts::stop_judged(state).await
}

/// Make `reach` say whether the server has a network (tests).
#[doc(hidden)]
pub fn network_for_tests(state: &mut AppState, reach: fn() -> bool) {
    state.caches = Arc::new(cache::Caches {
        network: network::Network::asking(reach),
        ..cache::Caches::default()
    });
}

/// Make `ask` answer the uptime checks (`(ok, status, ms, error)` for an
/// address), on a server that always has a network (tests).
#[doc(hidden)]
pub fn probe_for_tests(state: &mut AppState, ask: fn(&str) -> probes::Found) {
    state.caches = Arc::new(cache::Caches {
        probes: probes::Probes::asking(ask),
        network: network::Network::asking(|| true),
        ..cache::Caches::default()
    });
}

/// Run one feedback themes pass now (tests; the server runs it every 10
/// minutes by itself).
#[doc(hidden)]
pub async fn feedback_themes_now(state: &AppState) {
    feedback_themes::pass(state).await;
}

/// Read the new recordings now (tests; the server does it every 10 minutes
/// by itself).
#[doc(hidden)]
pub async fn read_replays_now(state: &AppState) {
    replay_reading::pass(state, &mut replay_reading::Tried::new()).await;
}

/// Read the follow-up questions' cohorts now (tests; the server does it
/// every 10 minutes by itself).
#[doc(hidden)]
pub async fn cohorts_now(state: &AppState) {
    cohorts::pass(state).await;
}

/// Stop the per-client rate-limit buckets from refilling, so a test sees
/// the burst run out whatever the machine's speed (#595).
#[doc(hidden)]
pub fn freeze_client_rate_limits(state: &AppState) {
    if let Ok(mut b) = state.caches.ip_buckets.lock() {
        b.freeze();
    }
}

/// A project's flags (tests and tools).
#[doc(hidden)]
pub async fn flags_for_tests(state: &AppState, project: &str) -> Vec<openlens_flags::Flag> {
    flags::read(state, project).await.unwrap_or_default()
}
