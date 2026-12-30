//! The theme and the sidebar a reader chose, and the project menu that the
//! instance pages keep.

use super::*;

/// The page the user came from, as a same-origin path, else `/`. A path
/// that a browser could read as another host (`//x`, `/\x`) is refused.
fn back_to(headers: &HeaderMap) -> String {
    let base = crate::public_url(headers);
    headers
        .get(header::REFERER)
        .and_then(|v| v.to_str().ok())
        .and_then(|r| r.strip_prefix(base.as_str()))
        .filter(|p| safe_local_path(p))
        .unwrap_or("/")
        .to_owned()
}

/// A path on this server: starts with one `/`, and has no backslash or
/// control character (browsers turn `/\host` into `//host`).
fn safe_local_path(p: &str) -> bool {
    p.starts_with('/')
        && !p.starts_with("//")
        && !p.bytes().any(|b| b == b'\\' || b.is_ascii_control())
}

/// `GET /theme/{auto|light|dark}`: remember the theme (cookie, 1 year) and
/// go back to the page the user came from (same-origin paths only).
pub(super) async fn set_theme(headers: HeaderMap, Path(mode): Path<String>) -> Response {
    let mode = match mode.as_str() {
        "light" | "dark" => mode,
        _ => "auto".to_owned(),
    };
    let back = back_to(&headers);
    let cookie = format!("ol_theme={mode}; Path=/; SameSite=Lax; Max-Age=31536000");
    with_cookie(Redirect::to(&back).into_response(), &cookie)
}

/// `GET /nav/{collapsed|expanded}`: remember whether the sidebar shows only
/// icons (cookie, 1 year), then go back.
pub(super) async fn set_nav(headers: HeaderMap, Path(mode): Path<String>) -> Response {
    let mode = if mode == "collapsed" {
        "collapsed"
    } else {
        "expanded"
    };
    let back = back_to(&headers);
    let cookie = format!("ol_nav={mode}; Path=/; SameSite=Lax; Max-Age=31536000");
    with_cookie(Redirect::to(&back).into_response(), &cookie)
}

tokio::task_local! {
    /// The theme and sidebar choice of the request being served (#300).
    static PREFS: openlens_ui::Prefs;
}

/// The current request's display choices, for `openlens_ui` (a page
/// rendered outside a request gets the defaults).
pub(crate) fn current_prefs() -> openlens_ui::Prefs {
    PREFS.try_with(|p| *p).unwrap_or_default()
}

/// Read the theme and sidebar cookies once and keep them for the request,
/// so the template writes them on `<html>` (#300): no response is read
/// back or rewritten. Only known values are kept.
pub(crate) async fn theme_layer(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let prefs = {
        let cookie = |name: &str| auth::cookie(req.headers(), name);
        openlens_ui::Prefs {
            theme: match cookie("ol_theme").as_deref() {
                Some("light") => Some("light"),
                Some("dark") => Some("dark"),
                _ => None,
            },
            nav_collapsed: cookie("ol_nav").as_deref() == Some("collapsed"),
        }
    };
    PREFS.scope(prefs, next.run(req)).await
}

tokio::task_local! {
    /// The project whose menu an instance page keeps (#403).
    static NAV_PROJECT: Option<openlens_ui::NavProject>;
}

/// For `openlens_ui`: the current request's [`NAV_PROJECT`].
pub(crate) fn current_nav_project() -> Option<openlens_ui::NavProject> {
    NAV_PROJECT.try_with(Clone::clone).ok().flatten()
}

/// Instance pages keep a project menu (#403): remember the last project
/// page visited (`ol_last` cookie), and on the instance pages show that
/// project when the viewer still sees it, else their only project.
pub(crate) async fn nav_layer(
    State(state): State<AppState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let path = req.uri().path().to_owned();
    let visited = path
        .strip_prefix("/p/")
        .map(|rest| rest.split('/').next().unwrap_or(""))
        .filter(|id| openlens_replay::valid_id(id))
        .map(str::to_owned);
    let instance = [
        "/settings/about",
        "/settings/tokens",
        "/settings/ai",
        "/settings/storage",
        "/settings/alerts",
        "/settings/status-page",
        "/audit",
        "/users",
        "/me",
    ]
    .iter()
    .any(|p| path == *p || path.starts_with(&format!("{p}/")));
    let nav = if instance {
        auth::viewer(&state, req.headers()).and_then(|viewer| {
            let projects = state.meta.projects().ok()?;
            let seen: Vec<_> = projects
                .into_iter()
                .filter(|p| viewer.can_see(&p.id))
                .collect();
            let last = auth::cookie(req.headers(), "ol_last");
            let pick = seen
                .iter()
                .find(|p| last.as_deref() == Some(p.id.as_str()))
                .or_else(|| seen.first().filter(|_| seen.len() == 1))?;
            Some(openlens_ui::NavProject {
                id: pick.id.clone(),
                name: pick.name.clone(),
                key: pick.api_key.clone(),
            })
        })
    } else {
        None
    };
    let r = crate::icon::with_dir(&state, NAV_PROJECT.scope(nav, next.run(req))).await;
    match visited {
        Some(id)
            if r.status().is_success()
                && r.headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| v.starts_with("text/html")) =>
        {
            crate::icon::fetch_if_missing(&state, &id);
            with_cookie(
                r,
                &format!("ol_last={id}; Path=/; SameSite=Lax; HttpOnly; Max-Age=31536000"),
            )
        }
        _ => r,
    }
}

#[cfg(test)]
mod back_tests {
    #[test]
    fn only_local_paths_are_followed() {
        for ok in ["/", "/p/app/events?env=prod", "/p/a/replays/s1#t", "/%0d"] {
            assert!(super::safe_local_path(ok), "{ok}");
        }
        for bad in [
            "//evil.com",
            "/\\evil.com",
            "/\\/evil.com",
            "https://evil.com",
            "evil",
            "/\tx",
        ] {
            assert!(!super::safe_local_path(bad), "{bad}");
        }
    }
}
