//! Read-only share links (#229): an admin makes a link to a project's
//! board or digest, with fixed filters, an expiry and optional embedding;
//! anyone with the link sees it without logging in. No SQL, people,
//! replays or settings are reachable from it.

use std::time::Duration;

use axum::extract::{Form, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use crate::AppState;
use crate::web::html_page;

#[derive(Deserialize)]
pub(crate) struct NewLink {
    scope: String,
    #[serde(default)]
    release: String,
    /// Days, or 0 for never.
    #[serde(default)]
    days: Option<i64>,
    /// Space- or comma-separated origins allowed to embed it.
    #[serde(default)]
    embed: String,
    /// What the link is for, for the team.
    #[serde(default)]
    note: String,
    /// The form's own random value: sent again, it makes no second link.
    #[serde(default)]
    once: String,
}

/// Origins for `frame-ancestors`: https only (http on localhost).
pub(crate) fn origins(raw: &str) -> Result<Option<String>, String> {
    let list: Vec<String> = raw
        .split([' ', ',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_end_matches('/').to_ascii_lowercase())
        .collect();
    if list.is_empty() {
        return Ok(None);
    }
    for o in &list {
        // Plain http only for the machine itself, by exact host: a prefix
        // test let `http://localhost.example.com` through (review of v0.3.0).
        let local = o.strip_prefix("http://").is_some_and(|rest| {
            let host = rest.rsplit_once(':').map_or(rest, |(h, port)| {
                if port.bytes().all(|b| b.is_ascii_digit()) {
                    h
                } else {
                    rest
                }
            });
            host == "localhost" || host == "127.0.0.1"
        });
        let ok = (o.starts_with("https://") || local)
            && crate::icon::origin(o).as_deref() == Some(o.as_str());
        if !ok {
            return Err(format!(
                "`{o}`: an origin like https://intranet.example.com (no path, no wildcard)"
            ));
        }
    }
    if list.len() > 10 {
        return Err("at most 10 origins".into());
    }
    Ok(Some(list.join(" ")))
}

/// `POST /p/{id}/settings/share` (admins).
pub(crate) async fn create(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<NewLink>,
) -> Response {
    // A refusal comes back as the Sharing tab, the dialog open with the
    // error on its field and what was typed (v3 B6).
    let typed = openlens_ui::FormErrors::new()
        .keep("share-scope", &f.scope)
        .keep("share-release", &f.release)
        .keep(
            "share-days",
            &f.days.map(|d| d.to_string()).unwrap_or_default(),
        )
        .keep("share-embed", &f.embed)
        .keep("share-note", &f.note);
    let refused = |errors: openlens_ui::FormErrors| {
        crate::settings::tab_failed(
            state.clone(),
            headers.clone(),
            id.clone(),
            openlens_ui::SettingsTab::Sharing,
            errors,
        )
    };
    let embed = match origins(&f.embed) {
        Ok(e) => e,
        Err(e) => return refused(typed.with_field("share-embed", &e)).await,
    };
    let days = f.days.unwrap_or(30);
    if !(0..=366).contains(&days) {
        return refused(typed.with_field("share-days", "Expiry: 1 to 366 days, or never.")).await;
    }
    let note = f.note.trim();
    if note.chars().count() > openlens_meta::SHARE_NOTE_MAX || note.chars().any(char::is_control) {
        let why = "A note is one line of at most 80 characters.";
        return refused(typed.with_field("share-note", why)).await;
    }
    let expires = (days > 0).then(|| chrono::Utc::now().timestamp() + days * 86400);
    let release = f.release.trim();
    let actor = crate::privacy::actor(&state, &headers);
    match state.meta.create_share_link(&openlens_meta::NewShareLink {
        project: &id,
        scope: &f.scope,
        environment: "production",
        release: (!release.is_empty()).then_some(release),
        embed: embed.as_deref(),
        expires_at: expires,
        created_by: &actor,
        note,
        once: (!f.once.is_empty()).then_some(f.once.as_str()),
    }) {
        Ok(Some((link, token))) => {
            crate::privacy::audit(
                &state,
                &headers,
                Some(&id),
                "share.create",
                &format!("{} link {}", link.scope, link.id),
            );
            let url = format!("{}/s/{token}", crate::public_url(&headers));
            // Shown on this answer only: the store keeps its hash.
            crate::settings::link_made(state, headers, id, url).await
        }
        // The page with the link, loaded again: the link exists, and it is
        // not shown a second time.
        Ok(None) => Redirect::to(&format!("/p/{id}/settings/sharing")).into_response(),
        Err(e) => refused(typed.with_form(&e.to_string())).await,
    }
}

/// `POST /p/{id}/settings/share/{lid}/revoke` (admins), once `revoke` is
/// typed in its dialog (#681).
pub(crate) async fn revoke(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, lid)): Path<(String, String)>,
    Form(f): Form<crate::explore::TypedConfirm>,
) -> Response {
    if let Some(no) = f.refused(openlens_ui::Confirm::Revoke, "revoke the link") {
        return no;
    }
    // Say so when nothing was revoked: a leaked link must never look
    // revoked while it still serves the board.
    match state.meta.revoke_share_link(&id, &lid) {
        Ok(true) => {
            state.caches.share_pages.clear();
            crate::privacy::audit(&state, &headers, Some(&id), "share.revoke", &lid);
            Redirect::to(&format!("/p/{id}/settings/sharing")).into_response()
        }
        Ok(false) => html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message(
                "Link not found",
                "No share link with this id exists in this project, so nothing was revoked.",
            ),
        ),
        Err(_) => html_page(
            StatusCode::SERVICE_UNAVAILABLE,
            openlens_ui::message(
                "Link not revoked",
                "The metadata store did not answer, so the link still works. Try again in a moment.",
            ),
        ),
    }
}

fn not_found() -> Response {
    html_page(
        StatusCode::NOT_FOUND,
        openlens_ui::message("Link not valid", "This share link expired or was revoked."),
    )
}

/// The page when something could not be read: that is not a link that
/// expired. It never says why, to someone without an account.
fn unread() -> Response {
    html_page(
        StatusCode::SERVICE_UNAVAILABLE,
        openlens_ui::message(
            "Could not be read now",
            "This shared page could not be read. Try again in a moment.",
        ),
    )
}

/// `GET /s/{token}`: the shared board or digest, no login.
pub(crate) async fn view(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
) -> Response {
    if token.len() > 80 || !token.starts_with("sh_") {
        return not_found();
    }
    let link = match state.meta.share_link(&token) {
        Ok(Some(l)) => l,
        Ok(None) => {
            tokio::time::sleep(Duration::from_millis(200)).await;
            return not_found();
        }
        Err(_) => return unread(),
    };
    let key = crate::short_hash(&token);
    // Rendered views are kept a few minutes (token hash → html), when all
    // of the page could be read.
    let cached = state.caches.share_pages.get(&key);
    let (body, whole) = match cached {
        Some(h) => (h, true),
        None => {
            let p = match state.meta.project(&link.project) {
                Ok(Some(p)) => p,
                Ok(None) => return not_found(),
                Err(_) => return unread(),
            };
            let generation = state.boards.generation(&p.id);
            let Ok(map) = crate::read_map(&state, &p.id).await else {
                return unread();
            };
            let info = openlens_ui::ProjectInfo {
                id: &p.id,
                name: &p.name,
                key: "",
            };
            let (markup, whole) = if link.scope == "digest" {
                match crate::digest::compute(&state, &p, &crate::public_url(&headers), None).await {
                    Ok((mut d, _)) => {
                        // The last full week, whatever the address
                        // says. No account names, clicked elements or feedback
                        // on a share link (#1064).
                        d.for_share();
                        let whole = !d.goals_unread && d.findings_unavailable.is_none();
                        let view = openlens_ui::DigestView {
                            digest: &d,
                            quotes: None,
                            email: openlens_ui::DigestEmail::Nothing,
                        };
                        let page = openlens_ui::render_shared(|| openlens_ui::digest(&info, &view));
                        (page, whole)
                    }
                    Err(_) => return unread(),
                }
            } else {
                let f = openlens_engine::Filters {
                    environment: link.environment.clone(),
                    release: link.release.clone(),
                    // The same days as the Home page of the project.
                    window: openlens_engine::Window::DEFAULT_PAGE,
                    ..openlens_engine::Filters::default()
                };
                let Ok(mut b) =
                    crate::boards::board(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v)))
                        .await
                else {
                    return unread();
                };
                // An open incident has a line (#1316).
                b.alerts = Some(openlens_engine::commands::alerts::status(
                    &state.meta,
                    &p.id,
                ));
                b.in_flight =
                    openlens_engine::commands::in_flight::in_flight(&state.meta, &p.id, &b);
                // The cached board carries the week's feedback (#718, #791);
                // a shared board never linked to it.
                b.feedback_week.clear();
                // Of a finding, what it concludes and when: not why, nor
                // who wrote it (#1148).
                b.share_findings();
                let whole = b.unread.is_empty()
                    && !b.in_flight.unread()
                    && b.analysed.unavailable.is_none();
                let page =
                    openlens_ui::render_shared(|| openlens_ui::board(&info, &b, &f, "", None));
                (page, whole)
            };
            let h = markup.into_string();
            if whole {
                let pages = &state.caches.share_pages;
                crate::privacy::keep(&state, &p.id, generation, pages, key, h.clone());
            }
            (h, whole)
        }
    };
    let mut r = (StatusCode::OK, axum::response::Html(body)).into_response();
    let h = r.headers_mut();
    let frame = link
        .embed
        .as_deref()
        .map_or_else(|| "'none'".to_owned(), str::to_owned);
    if let Ok(v) = HeaderValue::from_str(&format!(
        "default-src 'none'; style-src 'self'; img-src 'self' data:; form-action 'none'; frame-ancestors {frame}; base-uri 'none'"
    )) {
        h.insert(header::CONTENT_SECURITY_POLICY, v);
    }
    if link.embed.is_none() {
        h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    }
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if whole {
            "private, max-age=60"
        } else {
            "no-store"
        }),
    );
    h.insert("x-robots-tag", HeaderValue::from_static("noindex"));
    r
}

#[cfg(test)]
mod tests {
    #[test]
    fn embed_origins_are_exact_and_https() {
        assert_eq!(super::origins("").unwrap(), None);
        for bad in [
            "http://localhost.evil.com",
            "http://127.0.0.1.evil.com",
            "http://example.com",
        ] {
            assert!(super::origins(bad).is_err(), "{bad}");
        }
        assert_eq!(
            super::origins("https://intranet.example.com/, http://localhost:3000")
                .unwrap()
                .as_deref(),
            Some("https://intranet.example.com http://localhost:3000")
        );
        assert!(super::origins("http://intranet.example.com").is_err());
        assert!(super::origins("https://*.example.com").is_err());
        assert!(super::origins("https://example.com/path").is_err());
    }
}
