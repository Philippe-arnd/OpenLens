//! The replay list, the player and its assets. Moved out of web.rs as is (#307).

use super::*;

use openlens_engine::commands::Command as _;

// The replay player (rrweb Replayer, MIT) and its stylesheet.
use openlens_ui::{PLAYER_CSS, PLAYER_JS};

/// The player at its old, unhashed URL, kept for a page loaded before
/// #675: a short cache, since its content changes with each release.
pub(super) async fn player_js() -> Response {
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "public, max-age=3600"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        PLAYER_JS,
    )
        .into_response()
}

/// The player stylesheet at its old, unhashed URL (see [`player_js`]).
pub(super) async fn player_css() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        PLAYER_CSS,
    )
        .into_response()
}

/// The player or its stylesheet at its content-hashed URL (#675), cached
/// for a year: a new release links new names. Only the current names
/// answer.
pub(super) async fn player_hashed(Path(file): Path<String>) -> Response {
    let (kind, body) = if file == openlens_ui::player_js_file() {
        ("application/javascript; charset=utf-8", PLAYER_JS)
    } else if file == openlens_ui::player_css_file() {
        ("text/css; charset=utf-8", PLAYER_CSS)
    } else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
        .into_response()
}

/// What the player's address asks.
#[derive(Deserialize)]
pub(super) struct ReplayQuery {
    at: Option<String>,
    /// Playback position to open at, milliseconds (comment links).
    t: Option<u64>,
}

/// What the address of the list asks.
#[derive(Deserialize)]
pub(super) struct ListQuery {
    #[serde(flatten)]
    f: FilterQuery,
    /// Only this person's.
    u: Option<String>,
    search: Option<String>,
    /// `troubled`, `errors` or `all`.
    show: Option<String>,
    /// List order: `active` for most active first (#404).
    sort: Option<String>,
    /// List filter: more than this many minutes of active time (#404).
    active: Option<String>,
    cursor: Option<String>,
}

/// Recordings of the page before *Show more*.
const LINES: usize = 25;

/// `GET /p/{id}/replays` (#1390): `replays.list`. It opens on the sessions
/// where something went wrong; on all of them when there is none, or when the
/// address chooses in another way.
pub(super) async fn replays_page(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<ListQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let f = q.f.filters(&auth::tz_for(&state, &headers));
    let shell = openlens_ui::waiting_shell(
        "Replays",
        &openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        },
        "Listing the recordings…",
        None,
        &openlens_ui::ShellFilters {
            filters: &f,
            path: "/replays",
            page: &[],
            with_period: false,
        },
    );
    crate::streamed::page(shell, replays_content(state, p, f, q)).await
}

async fn replays_content(
    state: AppState,
    p: openlens_meta::Project,
    f: openlens_engine::Filters,
    q: ListQuery,
) -> Response {
    use openlens_engine::commands::replays::{List, ListInput};
    let given = |v: Option<String>| v.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    let who = given(q.u);
    let search = given(q.search);
    let show = given(q.show);
    let cursor = given(q.cursor);
    let view = openlens_replay::View::from_query(q.sort.as_deref(), q.active.as_deref());
    let map = crate::load_map(&state, &p.id).await;
    let (b, rate) = tokio::join!(
        openlens_engine::filter_options(&state.query, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        crate::replay::rate(&state, &p.id, "UTC")
    );
    let mut b = match b {
        Ok(b) => b,
        Err(e) => return refused(StatusCode::BAD_REQUEST, &e.to_string()),
    };
    crate::environments::offer(&state, &p.id, &mut b, &f.environment).await;
    // With one environment, every recording is its own: nothing to look up.
    let several = b.environments.iter().any(|e| *e != f.environment);
    let chosen = show.is_some() || who.is_some() || view != openlens_replay::View::default();
    let first = if chosen { None } else { Some("troubled") };
    let input = ListInput {
        project: p.id.clone(),
        show: show.clone().or(first.map(str::to_owned)),
        search: search.clone(),
        person: who.clone(),
        active: Some(view.min_active_secs / 60),
        sort: view.by_active.then(|| "active".to_owned()),
        environment: several.then(|| f.environment.clone()),
        limit: Some(LINES),
        cursor: cursor.clone(),
        ..ListInput::default()
    };
    let caller = openlens_engine::commands::Caller::default();
    let mut read = List::run(&state, &caller, input.clone()).await;
    // Nothing went wrong anywhere: the list is that of all of them.
    if first.is_some() && matches!(&read, Ok(r) if r.counts.troubled == 0 && r.counts.all > 0) {
        let all = ListInput {
            show: None,
            ..input
        };
        read = List::run(&state, &caller, all).await;
    }
    let read = match read {
        Ok(r) => r,
        Err(openlens_engine::commands::Error::Invalid(e)) => {
            return refused(StatusCode::BAD_REQUEST, &e);
        }
        Err(err) => {
            tracing::warn!(project = %p.id, %err, "recordings not listed");
            return cannot_read();
        }
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let view = openlens_ui::ReplaysView {
        read: &read,
        show: show.as_deref(),
        who: who.as_deref(),
        search: search.as_deref().unwrap_or_default(),
        view,
        older: cursor.is_some(),
        rate: &rate,
    };
    html(StatusCode::OK, openlens_ui::replays(&info, &b, &f, &view))
}

fn refused(status: StatusCode, why: &str) -> Response {
    html(status, openlens_ui::message("Can't show that", why))
}

/// A failed read is not "no recording".
fn cannot_read() -> Response {
    html(
        StatusCode::INTERNAL_SERVER_ERROR,
        openlens_ui::message("Can't show that", "Recordings cannot be read right now."),
    )
}

/// The player page is the only dashboard page that runs a script: its own
/// (`script-src 'self'`). Recorded pages are rebuilt in rrweb's sandboxed
/// iframe (no scripts). A recording comes from the browser with the public
/// project key, so anyone can forge one: its images, styles, fonts and media
/// load only from this server or inline (`data:`, `blob:`), never from
/// another host, so a replay cannot reveal the analyst's address or viewing
/// time to a stranger (D-143). Recorded pages show without their remote
/// images and web fonts.
pub(super) fn player_csp(mut r: Response) -> Response {
    r.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; script-src 'self'; connect-src 'self'; style-src 'self' 'unsafe-inline' data: blob:; img-src 'self' data: blob:; font-src 'self' data: blob:; media-src 'self' data: blob:; frame-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
        ),
    );
    r
}

pub(super) async fn player_page(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, session)): Path<(String, String)>,
    Query(q): Query<ReplayQuery>,
    Query(c): Query<crate::explore::ConfirmQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let not_found = || {
        html(
            StatusCode::NOT_FOUND,
            openlens_ui::message(
                "No recording",
                "This session has no recording (replay was off, consent was not given, or it was not kept).",
            ),
        )
    };
    if !openlens_replay::valid_id(&session) {
        return not_found();
    }
    let root = state.data_dir.clone();
    let (pid, sid) = (p.id.clone(), session.clone());
    // The latest ones, and this one however old it is.
    let recordings = tokio::task::spawn_blocking(move || {
        let mut found = openlens_replay::list(&root, &pid, None)?;
        if !found.iter().any(|r| r.session_id == sid) {
            found.extend(openlens_replay::one(&root, &pid, &sid)?);
        }
        Ok::<_, openlens_replay::Error>(found)
    })
    .await;
    let Ok(Ok(recordings)) = recordings else {
        return cannot_read();
    };
    if !recordings.iter().any(|r| r.session_id == session) {
        return not_found();
    }
    let at = q.at.filter(|a| {
        a.len() <= 40
            && a.chars()
                .all(|c| c.is_ascii_digit() || " -:.TZ".contains(c))
    });
    let viewer = auth::viewer(&state, &headers);
    let meta = state.meta.clone();
    let (pid, sid) = (p.id.clone(), session.clone());
    // What happened (#1061): the session digest, computed on read
    // (D-154); the page still plays the recording when it fails.
    let input = openlens_engine::commands::replays::DigestInput {
        project: p.id.clone(),
        session: session.clone(),
        from: None,
        to: None,
    };
    let caller = openlens_engine::commands::Caller::default();
    let (comments, digest) = tokio::join!(
        tokio::task::spawn_blocking(move || meta.replay_comments(&pid, &sid)),
        openlens_engine::commands::replays::Digest::run(&state, &caller, input)
    );
    let comments = comments.ok().and_then(Result::ok);
    // Only the engine's curated refusals reach the reader; the rest (store
    // and query internals) goes to the log.
    let why = match &digest {
        Err(openlens_engine::commands::Error::Invalid(m)) => m.clone(),
        Err(e) => {
            tracing::warn!(err = %e, "replay digest failed");
            "it cannot be computed right now.".to_owned()
        }
        Ok(_) => String::new(),
    };
    let tz = auth::tz_for(&state, &headers);
    let me = viewer.as_ref().map(|v| (v.id.as_str(), v.admin));
    let pending = c.pending();
    player_csp(html(
        StatusCode::OK,
        openlens_ui::player(
            &info,
            &session,
            at.as_deref(),
            q.t,
            comments.as_deref(),
            openlens_ui::RowActions {
                me,
                pending: pending.as_ref(),
            },
            &openlens_ui::ReplayView {
                recordings: &recordings,
                digest: digest.as_ref().map_err(|_| why.as_str()),
                tz: &tz,
            },
        ),
    ))
}

pub(super) async fn replay_events(
    _: crate::access::SessionData,
    State(state): State<AppState>,
    Path((id, session)): Path<(String, String)>,
) -> Response {
    match crate::replay::load(&state, id, session).await {
        Ok(Some(recording)) => (
            [
                (header::CONTENT_TYPE, "application/json"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            events_body(&recording.events, recording.cut),
        )
            .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// What the player reads: the events, and whether they are only the
/// beginning of a recording too large to be given whole.
fn events_body(events: &str, cut: bool) -> String {
    let cut = if cut { "\"truncated\":true," } else { "" };
    format!("{{{cut}\"events\":{events}}}")
}

/// The session's OpenLens events (page views, clicks, submits, errors,
/// success and custom events), for the markers on the player's timeline.
pub(super) async fn replay_timeline(
    _: crate::access::SessionData,
    State(state): State<AppState>,
    Path((id, session)): Path<(String, String)>,
) -> Response {
    if !openlens_replay::valid_id(&session) || project(&state, id.clone()).await.is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    match openlens_engine::reads::session_markers(&state.query, &id, &session).await {
        Ok(rows) => (
            [(header::CACHE_CONTROL, "no-store")],
            Json(json!({ "events": rows })),
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
pub(super) struct WatchQuery {
    churned_at: String,
    /// The filters of the Churn page the link is on.
    #[serde(flatten)]
    filters: FilterQuery,
}

/// From a churn-point card: open the replay of the latest recorded session
/// of a user who churned at that place, at the moment they left.
pub(super) async fn watch_churned(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<WatchQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let map = crate::load_map(&state, &p.id).await;
    let f = q.filters.filters(&auth::tz_for(&state, &headers));
    let (sessions, recorded) = tokio::join!(
        openlens_engine::churned_sessions(
            &state.query,
            &p.id,
            map.as_ref().map(|(m, _)| m),
            &f,
            &q.churned_at
        ),
        {
            let root = state.data_dir.clone();
            let pid = p.id.clone();
            tokio::task::spawn_blocking(move || openlens_replay::list_all(&root, &pid))
        }
    );
    // What could not be read is not a session without a recording.
    let unread = |what: &str, err: &str| {
        tracing::warn!(project = %p.id, %err, "{what} not read");
        html(
            StatusCode::SERVICE_UNAVAILABLE,
            openlens_ui::message(&format!("The {what} could not be read now"), err),
        )
    };
    let recorded: std::collections::HashSet<String> = match recorded {
        Ok(Ok(l)) => l.into_iter().map(|r| r.session_id).collect(),
        Ok(Err(e)) => return unread("recordings", &e.to_string()),
        Err(e) => return unread("recordings", &e.to_string()),
    };
    let sessions = match sessions {
        Ok(s) => s,
        Err(e) => return unread("sessions", &e.to_string()),
    };
    let hit = sessions.into_iter().find(|(s, _)| recorded.contains(s));
    match hit {
        Some((s, ts)) => Redirect::to(&format!(
            "/p/{}/replays/{s}?at={}",
            p.id,
            openlens_ui::url_enc(&ts)
        ))
        .into_response(),
        None => html(
            StatusCode::OK,
            openlens_ui::message(
                "No recording yet",
                "None of the sessions that churned there was recorded. Replays fill in as new sessions come in.",
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    #[test]
    fn the_player_is_told_when_it_has_only_the_beginning() {
        let body = |cut| -> serde_json::Value {
            serde_json::from_str(&super::events_body(r#"[{"type":4}]"#, cut)).unwrap()
        };
        assert_eq!(body(true)["truncated"], true);
        assert!(body(false).get("truncated").is_none());
        assert_eq!(body(true)["events"], body(false)["events"]);
    }
}
