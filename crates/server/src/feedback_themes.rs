//! Feedback themes (#1127, D-184). Once a day, while a project admin has
//! them on and a model is set (Administration → AI), each feature's new texts go
//! to the configured fast model, which groups them into themes. The
//! engine writes the prompt and checks the answer, whole or not at all
//! ([`openlens_engine::feedback_themes`]).
//!
//! The pass shares Ask's daily token budget and stops at half of it, so
//! Ask keeps room. The last body sent is kept in memory for the admins
//! (`GET /p/{id}/feedback/sent`) for 24 hours, and dropped when a person
//! is erased. A person signed in turns the themes on, never a token:
//! sending texts to a model is a person's decision.

use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::Form;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use openlens_engine::feedback_themes::{self as themes, Status, Store, Text};
use serde::Deserialize;
use serde_json::json;

use crate::ask::usage;
use crate::llm::{self, Msg};
use crate::{AppState, auth};

/// Features grouped in one pass at most, the most new texts first.
const MAX_FEATURES: usize = 8;
/// Longest error of the model kept for the admins, in characters.
const MAX_ERROR: usize = 200;

/// Run [`pass`] every 10 minutes, the first a minute after start.
pub(crate) fn spawn(state: AppState) {
    tokio::spawn(async move {
        let first = tokio::time::Instant::now() + Duration::from_secs(60);
        let mut t = tokio::time::interval_at(first, Duration::from_secs(600));
        t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            t.tick().await;
            crate::rounds::caught("feedback themes", pass(&state)).await;
        }
    });
}

/// One pass over every project whose themes are on and were not grouped
/// today. Without a model nothing is sent, and the themes there are still
/// lose what was erased.
pub(crate) async fn pass(state: &AppState) {
    let cfg = llm::config(state);
    let Ok(projects) = state.meta.projects() else {
        return;
    };
    for p in projects {
        if themes::is_on(&state.meta, &p.id) {
            project(state, cfg.as_ref(), &p.id).await;
        }
    }
}

/// Group one project's new texts, once a day: production's texts of the
/// last 90 days, one request per feature with 10 texts or more and texts
/// never sent; none without a model.
async fn project(state: &AppState, cfg: Option<&llm::Config>, id: &str) {
    let now = chrono::Utc::now();
    let today = now.format("%Y-%m-%d").to_string();
    let mut store = match themes::read(&state.meta, id) {
        Ok(s) => s,
        Err(err) => {
            // Read again at the next tick: from an empty one, every text
            // would be sent again and the themes there replaced.
            tracing::warn!(project = id, %err, "feedback themes: the themes could not be read");
            return;
        }
    };
    if store.day == today || (cfg.is_none() && store.features.is_empty()) {
        return;
    }
    // Before the texts are read: an erasure from here on may concern them.
    let erasures = state.caches.themes_erasures.load(Ordering::SeqCst);
    let map = crate::load_map(state, id).await.map(|(m, _)| m);
    let f = openlens_engine::Filters {
        environment: openlens_engine::releases::PRODUCTION.to_owned(),
        ..openlens_engine::Filters::default()
    };
    let (texts, capped) = match themes::texts(&state.query, id, map.as_ref(), &f).await {
        Ok(t) => t,
        Err(err) => {
            // Read again at the next tick.
            tracing::warn!(project = id, %err, "feedback themes: texts not read");
            // An erasure takes the day away ([`reset`]): a theme may hold a
            // text of that person, and nothing can tell now (D-326).
            if store.day.is_empty() && !store.features.is_empty() {
                store.features.clear();
                finish(state, id, &store, erasures);
            }
            return;
        }
    };
    store.day = today;
    store.note = None;
    if capped {
        // A theme stays only while each of its texts is seen to be there:
        // past the limit, one that was erased looks like one not read.
        store.features.clear();
        store.note = Some(format!(
            "More than {} feedbacks in 90 days: nothing is grouped, and no theme is kept.",
            openlens_engine::feedback::MAX_ROWS
        ));
        finish(state, id, &store, erasures);
        return;
    }
    let oldest = (now - chrono::Duration::days(openlens_engine::feedback::MAX_DAYS))
        .format("%Y-%m-%d")
        .to_string();
    store.features.retain(|k, _| texts.contains_key(k));
    let mut todo: Vec<(String, Vec<Text>)> = Vec::new();
    for (k, list) in &texts {
        let ft = store.features.entry(k.clone()).or_default();
        let new = themes::prepare(ft, list, &oldest);
        if list.len() >= themes::MIN_TEXTS && !new.is_empty() {
            todo.push((k.clone(), new));
        }
    }
    let Some(cfg) = cfg else {
        finish(state, id, &store, erasures);
        return;
    };
    todo.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    let mut notes: Vec<String> = Vec::new();
    if todo.len() > MAX_FEATURES {
        notes.push(format!(
            "{} features wait for the next pass.",
            todo.len() - MAX_FEATURES
        ));
    }
    for (k, sent) in todo.into_iter().take(MAX_FEATURES) {
        if state.caches.themes_erasures.load(Ordering::SeqCst) != erasures
            || !themes::is_on(&state.meta, id)
        {
            // These texts may be a person's who was erased since. And off
            // means that nothing more is sent.
            break;
        }
        match usage::usage(state, id) {
            Ok(used) if used < usage::budget() / 2 => {}
            Ok(_) => {
                notes.push(
                    "Half of the day's AI budget is spent: the rest waits for the next pass."
                        .into(),
                );
                break;
            }
            Err(err) => {
                notes.push(format!("{err} The rest waits for the next pass."));
                break;
            }
        }
        let name = map
            .as_ref()
            .and_then(|m| m.features.iter().find(|x| x.key == k))
            .map_or(k.as_str(), |x| x.name.as_str());
        let Some(ft) = store.features.get_mut(&k) else {
            continue;
        };
        let (task, data) = themes::prompt(name, ft, &sent);
        let body = llm::body(
            cfg,
            &cfg.fast_model,
            themes::SYSTEM,
            &task,
            &[Msg::User(data)],
            &[],
        );
        state
            .caches
            .themes_last_sent
            .insert(id.to_owned(), body.clone());
        let c = cfg.clone();
        match tokio::task::spawn_blocking(move || llm::send(&c, &body, llm::BACKGROUND)).await {
            Ok(Ok(reply)) => {
                usage::add_usage(state, id, reply.input_tokens + reply.output_tokens);
                if let Some(s) = reply.stopped {
                    notes.push(format!("{name}: {}.", s.said()));
                } else if let Err(why) = themes::apply(ft, &reply.text, &sent) {
                    notes.push(format!("{name}: the model's answer was refused, {why}."));
                }
            }
            Ok(Err(err)) => {
                let err: String = err.chars().take(MAX_ERROR).collect();
                notes.push(format!("The model could not be reached: {err}"));
                break;
            }
            Err(err) => {
                tracing::warn!(project = id, %err, "feedback themes: request crashed");
                break;
            }
        }
    }
    store.note = (!notes.is_empty()).then(|| notes.join(" "));
    finish(state, id, &store, erasures);
}

/// Store a pass's themes, unless the switch was turned off meanwhile:
/// off removed them, and they must not come back. When a person was erased
/// since the pass counted `erasures`, it counts as not run: the next one
/// reads the texts again.
fn finish(state: &AppState, id: &str, store: &Store, erasures: u64) {
    if !themes::is_on(&state.meta, id) {
        return;
    }
    if let Err(err) = themes::save(&state.meta, id, store) {
        tracing::warn!(project = id, %err, "feedback themes not stored");
    }
    // Once stored: an erasure after this check resets what it finds.
    if state.caches.themes_erasures.load(Ordering::SeqCst) != erasures {
        reset(state, id);
    }
}

/// A person was erased: drop what was last sent, and run the next pass
/// within 10 minutes, so a theme that lost one of their texts goes and
/// its name with it. Every theme goes when the pass cannot read all the
/// texts (D-326).
pub(crate) fn forgotten(state: &AppState, project: &str) {
    // A pass waiting for the model now stops, and resets itself.
    state.caches.themes_erasures.fetch_add(1, Ordering::SeqCst);
    reset(state, project);
}

/// Drop what was last sent, and let the next pass run today.
fn reset(state: &AppState, project: &str) {
    state.caches.themes_last_sent.remove(&project.to_owned());
    let mut s = match themes::read(&state.meta, project) {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!(project, %err, "feedback themes not reset after an erasure");
            return;
        }
    };
    if !s.day.is_empty() && themes::is_on(&state.meta, project) {
        s.day.clear();
        if let Err(err) = themes::save(&state.meta, project, &s) {
            tracing::warn!(project, %err, "feedback themes not reset after an erasure");
        }
    }
}

/// The switch and the last pass, as an admin sees them.
pub(crate) fn status(state: &AppState, project: &str) -> Status {
    let (Ok(on), Ok(s)) = (
        themes::switched(&state.meta, project),
        themes::read(&state.meta, project),
    ) else {
        return Status {
            unread: true,
            ..Status::default()
        };
    };
    Status {
        on,
        model: llm::config(state).map(|c| c.fast_model),
        day: s.day,
        note: s.note,
        unread: false,
    }
}

#[derive(Deserialize)]
pub(crate) struct SwitchForm {
    #[serde(default)]
    on: Option<String>,
    /// `ai`: posted from the AI page, which it returns to (#1426).
    #[serde(default)]
    back: String,
}

/// `POST /p/{id}/feedback/themes` (admins): turn the themes on (`on=on`,
/// a person signed in only) or off, which removes them. Audited.
pub(crate) async fn switch(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<SwitchForm>,
) -> Response {
    let on = f.on.as_deref() == Some("on");
    if on && auth::viewer(&state, &headers).is_none() {
        return crate::apierr::json(
            StatusCode::FORBIDDEN,
            "a person signed in turns the feedback themes on, not a token",
        );
    }
    if let Err(err) = themes::set(&state.meta, &id, on) {
        tracing::warn!(project = id, %err, "feedback themes switch not stored");
        return crate::web::html_page(
            StatusCode::INTERNAL_SERVER_ERROR,
            openlens_ui::message(
                "Not saved",
                &format!("The feedback themes could not be changed: {err}. Try again."),
            ),
        );
    }
    if !on {
        state.caches.themes_last_sent.remove(&id);
    }
    crate::privacy::audit(
        &state,
        &headers,
        Some(&id),
        "feedback.themes",
        if on { "on" } else { "off" },
    );
    if f.back == "ai" {
        return Redirect::to("/settings/ai?edit=themes#line-themes").into_response();
    }
    Redirect::to(&format!("/p/{id}/feedback")).into_response()
}

/// `GET /p/{id}/feedback/sent` (admins): the last body sent to the model
/// for this project, as JSON.
pub(crate) async fn sent(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let body = state
        .caches
        .themes_last_sent
        .get(&id)
        .unwrap_or_else(|| json!({ "note": "nothing sent in the last 24 hours" }));
    let mut r = serde_json::to_string_pretty(&body)
        .unwrap_or_default()
        .into_response();
    r.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("application/json; charset=utf-8"),
    );
    r
}
