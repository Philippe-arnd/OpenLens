//! Scoped API tokens: `read`, `write` or `admin`, optionally limited to
//! some projects, so the agent that wires an app does not hold the keys of
//! the whole install. The admin token keeps every right.
//!
//! An `erase` token (D-300) is apart from that order: it erases people, in
//! one project, and is refused everything else.
//!
//! The scope is checked here, once, for every `/api/…` request. A request
//! that passes gets an internal header that [`crate::auth::has_bearer`]
//! accepts, so the handlers' own bearer check stays as it is. The header
//! is removed from every incoming request first, and its value is signed
//! with the session key, so a client cannot set it. Outside `/api/` (and
//! `/metrics`, which a `read` token may scrape) it is never added: scoped
//! tokens do not open dashboard pages. A wrong token counts against the
//! client address's failure budget wherever one is read: here for the API,
//! `/metrics` and `/mcp`, and in [`page_bearer`] for the pages.

use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;

use crate::AppState;

/// The internal header that marks a request whose scoped token was checked.
pub(crate) const MARK: &str = "x-openlens-scope-checked";

/// The internal header carrying a checked token's projects (comma-separated),
/// set only next to [`MARK`], for handlers that list projects.
pub(crate) const PROJECTS: &str = "x-openlens-scope-projects";

/// The internal header carrying a checked token's id, set only next to
/// [`MARK`], so the audit log can name the token that acted (#668).
pub(crate) const TOKEN: &str = "x-openlens-scope-token";

/// The internal header carrying a checked token's owner (a user id or
/// `owner`), set only next to [`MARK`] and only for a token that has one
/// (#807).
pub(crate) const OWNER: &str = "x-openlens-scope-owner";

/// The internal header set only next to [`MARK`], for a token that only
/// erases people (D-300).
pub(crate) const ERASES: &str = "x-openlens-scope-erases";

/// Whether [`layer`] let this request through for a token that only erases
/// people: what it is told must not say whether the person was known.
pub(crate) fn only_erases(state: &AppState, headers: &axum::http::HeaderMap) -> bool {
    marked(state, headers, ERASES).is_some()
}

/// What a token that only erases people is told everywhere else.
pub(crate) const ONLY_ERASES: &str = "this token only erases people, in its one project: DELETE /api/projects/{project}/people/{id}/forget";

/// The project whose person a request erases, if that is all it does.
fn erases<'a>(method: &Method, path: &'a str) -> Option<&'a str> {
    let mut parts = path.strip_prefix("/api/projects/")?.split('/');
    let project = parts.next()?;
    let named = parts.next() == Some("people") && parts.next().is_some_and(|who| !who.is_empty());
    let whole = parts.next() == Some("forget") && parts.next().is_none();
    (*method == Method::DELETE && named && whole).then_some(project)
}

/// May `token`, made to erase people, make this request?
fn may_erase(token: &openlens_meta::ApiToken, method: &Method, path: &str) -> bool {
    // Exactly one project, even if the store says otherwise.
    matches!(token.projects.as_deref(), Some([its]) if erases(method, path) == Some(its.as_str()))
}

/// The value of the internal header `name`, when [`layer`] set it for
/// this request (it carries the valid marker); `None` otherwise.
fn marked(state: &AppState, headers: &axum::http::HeaderMap, name: &str) -> Option<String> {
    let marked = headers
        .get(MARK)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| crate::token_matches(v, &mark(state)));
    let value = headers.get(name)?.to_str().ok()?;
    marked.then(|| value.to_owned())
}

/// The id of the scoped token [`layer`] checked for this request; `None`
/// for any other request (the admin token, a session, no valid marker).
pub(crate) fn token_id(state: &AppState, headers: &axum::http::HeaderMap) -> Option<String> {
    marked(state, headers, TOKEN)
}

/// The owner of the scoped token [`layer`] checked for this request
/// (#807); `None` for any other request, or a token without owner.
pub(crate) fn token_owner(state: &AppState, headers: &axum::http::HeaderMap) -> Option<String> {
    marked(state, headers, OWNER)
}

/// Calls with no project in their path that a token limited to some
/// projects may still make; every other install-wide call needs a token
/// for every project (review of v0.3.0).
fn open_to_limited(method: &Method, path: &str) -> bool {
    // The portfolio and the digest across projects (#717) read only the
    // token's projects.
    (*method == Method::GET
        && matches!(
            path,
            "/api/projects" | "/api/openapi.json" | "/api/portfolio" | "/api/digest" | "/api/setup"
        ))
        || (*method == Method::POST && path == "/api/feature-map/validate")
}

/// The projects a checked, project-limited token may see; `None` for any
/// other request.
pub(crate) fn limited_to(state: &AppState, headers: &axum::http::HeaderMap) -> Option<Vec<String>> {
    let marked = headers.get(MARK).and_then(|v| v.to_str().ok()) == Some(mark(state).as_str());
    let list = headers.get(PROJECTS)?.to_str().ok()?;
    marked.then(|| {
        list.split(',')
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect()
    })
}

/// What a request needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Scope {
    Read,
    Write,
    Admin,
}

impl Scope {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "read" => Some(Self::Read),
            "write" => Some(Self::Write),
            "admin" => Some(Self::Admin),
            _ => None,
        }
    }
}

/// Who sets a project's GitHub repository (D-254): the token used there is
/// shared by every project.
pub(crate) const REPOSITORY_BY: &str = "only an instance admin sets the GitHub repository, since every project shares the GitHub token: file `tickets.target` as an approval request (`request_approval`), or ask an admin to set it on the Install page of the project's settings";

/// Whether `path` is a project's GitHub repository setting.
fn is_repository(path: &str) -> bool {
    path.strip_prefix("/api/projects/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(_, tail)| tail == "tickets/target")
}

/// The scope an `/api/` request needs.
pub(crate) fn required(method: &Method, path: &str) -> Scope {
    let admin_area = [
        "/api/audit",
        "/api/login-links",
        "/api/users",
        "/api/tokens",
        "/api/capacity",
        // What the S3 destination holds (#1227).
        "/api/storage",
        // The instance status page's settings (#803).
        "/api/status-page",
    ]
    .iter()
    .any(|p| path == *p || path.starts_with(&format!("{p}/")));
    let project_itself = path
        .strip_prefix("/api/projects/")
        .is_some_and(|rest| !rest.contains('/'));
    // Re-labelling rewrites stored events, like changing the rules (#484);
    // the allow-list decides what is stored at all (#485).
    let relabel = *method == Method::POST
        && path
            .strip_prefix("/api/projects/")
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(_, tail)| tail == "environments" || tail == "environments/allow");
    // Creating a project is a `write` (#776): a coding agent wires an app
    // with the agent token, never the admin token. A project-limited token
    // is still refused it (`/api/projects` is not in `open_to_limited`),
    // unless it is an App maintainer's (#844).
    // The instance's alert channels serve every project (#800): an
    // `admin` changes them, a `read` token lists them masked.
    // Approval requests are an instance admin's to read (#804, D-130);
    // an agent files them with `write` and reads `onboarding`.
    let approvals = matches!(*method, Method::GET | Method::HEAD)
        && path
            .strip_prefix("/api/projects/")
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(_, tail)| tail == "approvals");
    // The mood check changes what the app's users see (#1083, D-177): an
    // instance admin turns it on or off, or approves an agent's request.
    let mood = !matches!(*method, Method::GET | Method::HEAD)
        && path
            .strip_prefix("/api/projects/")
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(_, tail)| tail == "mood");
    // A document that cannot be read is given as it is stored, the approval
    // requests included (#1227, D-327).
    let documents = path
        .strip_prefix("/api/projects/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(_, tail)| tail == "unreadable" || tail.starts_with("unreadable/"));
    // What a project collected, erased for good (#1412), as its deletion is.
    let erases_data = path
        .strip_prefix("/api/projects/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(_, tail)| tail == "data");
    let repository = is_repository(path) && !matches!(*method, Method::GET | Method::HEAD);
    let instance_channels = (path == "/api/alert-channels"
        || path.starts_with("/api/alert-channels/"))
        && !matches!(*method, Method::GET | Method::HEAD);
    if admin_area
        || instance_channels
        || (path == "/api/projects" && !matches!(*method, Method::GET | Method::POST))
        || (project_itself && *method != Method::GET)
        || relabel
        || approvals
        || mood
        || documents
        || erases_data
        || repository
        // It cannot be undone: an admin's, or that of a token made for it
        // (D-300).
        || erases(method, path).is_some()
    {
        return Scope::Admin;
    }
    // A board job only reads, and is its starter's alone (#515): starting
    // or cancelling one needs no more than reading the board.
    let board_job = path
        .strip_prefix("/api/projects/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(_, tail)| tail == "board/jobs" || tail.starts_with("board/jobs/"));
    // Proposing a next action drafts a ticket and posts nothing outside
    // OpenLens (#715, D-114): an agent with a read token may.
    let propose = *method == Method::POST
        && path
            .strip_prefix("/api/projects/")
            .and_then(|rest| rest.split_once('/'))
            .and_then(|(_, tail)| tail.strip_prefix("next-actions/"))
            .and_then(|tail| tail.strip_suffix("/propose"))
            .is_some_and(|id| !id.is_empty() && !id.contains('/'));
    // The impact of a change only reads (#1089, D-247): its files are in
    // the body because a diff does not fit in an address. Recording it is
    // the `PUT` under it.
    let impact = *method == Method::POST
        && path
            .strip_prefix("/api/projects/")
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(_, tail)| tail == "impact");
    // The digest by email is the caller's own choice, a viewer's too
    // (#1446, D-436): it changes nothing for anybody else.
    let digest_email = matches!(*method, Method::PUT | Method::DELETE)
        && path
            .strip_prefix("/api/projects/")
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(_, tail)| tail == "digest/email");
    let reads = matches!(*method, Method::GET | Method::HEAD)
        || impact
        || digest_email
        || (*method == Method::POST
            && (path.ends_with("/sql") || path == "/api/feature-map/validate"))
        || board_job
        || propose;
    if reads { Scope::Read } else { Scope::Write }
}

/// The project an `/api/projects/{id}/…` path is about.
fn project_of(path: &str) -> Option<&str> {
    path.strip_prefix("/api/projects/")?.split('/').next()
}

/// The marker value for this server.
pub(crate) fn mark(state: &AppState) -> String {
    crate::auth::sign(&state.session_key, "api-scope-checked")
}

fn denied(msg: &str) -> Response {
    crate::capture::error(StatusCode::FORBIDDEN, msg)
}

/// The header a client names itself with (#778).
pub(crate) const CLIENT: &str = "x-openlens-client";
use openlens_engine::commands::setup::{ADMIN_CLIENT, ADMIN_USED};

/// The client a request names, when it is short printable ASCII (at most
/// 80 bytes); anything else is ignored.
fn client_of(headers: &axum::http::HeaderMap) -> Option<String> {
    let v = headers.get(CLIENT)?.to_str().ok()?.trim();
    (!v.is_empty() && v.len() <= 80 && v.bytes().all(|b| (0x20..0x7f).contains(&b)))
        .then(|| v.to_owned())
}

/// Record the admin token's use by `client`, at most once a minute unless
/// the client changes (blocking).
fn admin_token_used(meta: &openlens_meta::Meta, client: &str) {
    let now = chrono::Utc::now();
    let recent = meta
        .setting(ADMIN_USED)
        .ok()
        .flatten()
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(&at).ok())
        .is_some_and(|at| (now - at.with_timezone(&chrono::Utc)).num_seconds() < 60);
    let same = meta.setting(ADMIN_CLIENT).ok().flatten().as_deref() == Some(client);
    if recent && same {
        return;
    }
    let _ = meta.set_setting(ADMIN_CLIENT, client);
    let _ = meta.set_setting(ADMIN_USED, &now.to_rfc3339());
}

/// The bearer token of a request, if it carries one.
fn bearer(headers: &axum::http::HeaderMap) -> Option<&str> {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
}

/// The client address of a request, for the failure budget.
pub(crate) fn address(
    extensions: &axum::http::Extensions,
    headers: &axum::http::HeaderMap,
) -> Option<String> {
    let peer = extensions
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .cloned()
        .map(axum::Extension);
    crate::capture::client_ip(&peer, headers)
}

/// 429 once `ip` used up its failure budget (D-141).
fn over_budget(ip: Option<&str>) -> Option<Response> {
    crate::password::address_blocked(ip).then(|| {
        crate::capture::error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many wrong tokens from this address; wait 15 minutes",
        )
    })
}

/// Does this request for a page carry the admin token? For a request with
/// no session, where the token decides: a wrong one counts against the
/// address's budget, as on the API (D-273). An API token opens no page and
/// is not a guess: it is left alone.
pub(crate) fn page_bearer(
    state: &AppState,
    extensions: &axum::http::Extensions,
    headers: &axum::http::HeaderMap,
) -> Result<bool, Box<Response>> {
    let Some(given) = bearer(headers) else {
        return Ok(false);
    };
    let ip = address(extensions, headers);
    if let Some(r) = over_budget(ip.as_deref()) {
        return Err(Box::new(r));
    }
    if crate::auth::has_bearer(state, headers) {
        return Ok(true);
    }
    if !given.starts_with("olt_") {
        crate::password::address_failed(ip.as_deref());
    }
    Ok(false)
}

/// A bearer token that is neither the admin token nor a live API token
/// counts against the client address's failure budget, the passwords'
/// (D-141); once it is used up, that address's bearer requests are
/// refused with 429 before any token is looked up. `Ok` carries the
/// client address of a request with a bearer token.
fn budget(state: &AppState, req: &Request) -> Result<Option<String>, Box<Response>> {
    let Some(given) = bearer(req.headers()) else {
        return Ok(None);
    };
    let ip = address(req.extensions(), req.headers());
    if let Some(r) = over_budget(ip.as_deref()) {
        return Err(Box::new(r));
    }
    // An API token counts where it is looked up, when unknown.
    if !given.starts_with("olt_") && !crate::admin_token_matches(state, given) {
        crate::password::address_failed(ip.as_deref());
    }
    Ok(ip)
}

/// The live API token `plain`, or `None` when it is unknown or revoked, which
/// counts against `ip` (D-141). When the store cannot say, the token may be a
/// good one: it counts for nothing, and the error is the 503 to answer.
pub(crate) async fn api_token(
    state: &AppState,
    ip: Option<&str>,
    plain: String,
    client: Option<String>,
) -> Result<Option<openlens_meta::ApiToken>, Box<Response>> {
    let meta = state.meta.clone();
    let read = tokio::task::spawn_blocking(move || meta.api_token(&plain, client.as_deref())).await;
    let err = match read {
        Ok(Ok(found)) => {
            if found.is_none() {
                crate::password::address_failed(ip);
            }
            return Ok(found);
        }
        Ok(Err(e)) => e.to_string(),
        Err(e) => e.to_string(),
    };
    tracing::warn!(%err, "an API token could not be checked");
    Err(Box::new(crate::apierr::json(
        StatusCode::SERVICE_UNAVAILABLE,
        "the token could not be checked now; try again",
    )))
}

/// The middleware.
pub(crate) async fn layer(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    req.headers_mut().remove(MARK);
    req.headers_mut().remove(PROJECTS);
    req.headers_mut().remove(TOKEN);
    req.headers_mut().remove(OWNER);
    req.headers_mut().remove(ERASES);
    let path = req.uri().path().to_owned();
    let mcp = path == "/mcp";
    if !path.starts_with("/api/") && path != "/metrics" && !mcp {
        return next.run(req).await;
    }
    let ip = match budget(&state, &req) {
        Ok(ip) => ip,
        Err(r) => return *r,
    };
    // `/mcp` looks its token up itself, and counts an unknown one.
    if mcp {
        return next.run(req).await;
    }
    let bearer = bearer(req.headers()).map(str::to_owned);
    let client = client_of(req.headers());
    let Some(given) = bearer.clone().filter(|t| t.starts_with("olt_")) else {
        // The admin token used by a client that names itself: kept, so the
        // dashboard can say an agent holds the super-token (#778).
        if let (Some(t), Some(c)) = (bearer, client)
            && path.starts_with("/api/")
            && crate::admin_token_matches(&state, &t)
        {
            let meta = state.meta.clone();
            let _ = tokio::task::spawn_blocking(move || admin_token_used(&meta, &c)).await;
        }
        return next.run(req).await;
    };
    let found = match api_token(&state, ip.as_deref(), given, client).await {
        Ok(found) => found,
        Err(r) => return *r,
    };
    let Some(token) = found else {
        // Unknown or revoked: the handler answers 401.
        return next.run(req).await;
    };
    if token.scope == openlens_meta::ERASE {
        if !may_erase(&token, req.method(), &path) {
            return denied(ONLY_ERASES);
        }
        let yes = HeaderValue::from_static("1");
        req.headers_mut().insert(ERASES, yes);
        return checked(&state, &token, req, next).await;
    }
    let Some(has) = Scope::parse(&token.scope) else {
        return denied("this token has no valid scope");
    };
    let needs = required(req.method(), &path);
    if has < needs && is_repository(&path) {
        return crate::apierr::json(StatusCode::FORBIDDEN, REPOSITORY_BY);
    }
    if has < needs {
        return denied(&format!("this token is {:?}; this needs {:?}", has, needs));
    }
    // An App maintainer's token may create a project (#844): it then
    // joins the maintainer's projects and the token's (`create_project`).
    let maintainer_init = *req.method() == Method::POST && path == "/api/projects" && {
        let (m, o) = (state.meta.clone(), token.owner.clone());
        tokio::task::spawn_blocking(move || {
            o.and_then(|o| m.user(&o).ok().flatten())
                .is_some_and(|u| u.role == "maintainer" && !u.disabled)
        })
        .await
        .unwrap_or(false)
    };
    if let Some(list) = &token.projects {
        match project_of(&path) {
            Some(p) if !list.iter().any(|x| x == p) => {
                return denied("this token is not for this project");
            }
            None if !open_to_limited(req.method(), &path) && !maintainer_init => {
                return denied(
                    "this token is limited to some projects; this needs a token for all of them",
                );
            }
            _ => {}
        }
    }
    checked(&state, &token, req, next).await
}

/// Answer a request that `token` may make, with what the handlers and the
/// audit log read of it.
async fn checked(
    state: &AppState,
    token: &openlens_meta::ApiToken,
    mut req: Request,
    next: Next,
) -> Response {
    if let Some(list) = &token.projects {
        // Fail closed: without this header the handlers would read the
        // token as one for every project.
        let Ok(v) = HeaderValue::from_str(&list.join(",")) else {
            return denied("this token's projects cannot be read");
        };
        req.headers_mut().insert(PROJECTS, v);
    }
    if let Ok(v) = HeaderValue::from_str(&token.id) {
        req.headers_mut().insert(TOKEN, v);
    }
    // Its owner (#807), for the commands about the caller's own things and
    // the audit log.
    if let Some(v) = token
        .owner
        .as_deref()
        .and_then(|o| HeaderValue::from_str(o).ok())
    {
        req.headers_mut().insert(OWNER, v);
    }
    if let Ok(v) = HeaderValue::from_str(&mark(state)) {
        req.headers_mut().insert(MARK, v);
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::{Scope, may_erase, open_to_limited, required};
    use axum::http::Method;

    /// What the OpenAPI document says a route needs is what it needs.
    #[test]
    fn the_documented_scope_of_every_route_is_the_enforced_one() {
        let doc = crate::openapi::document();
        let mut n = 0;
        for (path, methods) in doc["paths"].as_object().unwrap() {
            for (method, op) in methods.as_object().unwrap() {
                let method = Method::from_bytes(method.to_uppercase().as_bytes()).unwrap();
                let needs = format!("{:?}", required(&method, &format!("/api{path}")));
                let said = op["x-scope"].as_str().unwrap();
                // Public: a token is not asked for.
                assert!(
                    said == "none" || needs.to_lowercase() == said,
                    "{method} {path}: {said} in the document, {needs} enforced"
                );
                n += 1;
            }
        }
        assert!(n > 150, "{n} routes read");
    }

    #[test]
    fn an_erase_token_makes_one_call_in_one_project() {
        let token = |projects: Option<&[&str]>| openlens_meta::ApiToken {
            id: "tok_a".into(),
            scope: openlens_meta::ERASE.into(),
            projects: projects.map(|p| p.iter().map(|s| (*s).to_owned()).collect()),
            label: String::new(),
            created_at: String::new(),
            last_used: None,
            last_client: None,
            owner: None,
        };
        let its = token(Some(&["a"]));
        let ask = |method: Method, path: &str| may_erase(&its, &method, path);
        assert!(ask(Method::DELETE, "/api/projects/a/people/ana%2Fb/forget"));
        for path in [
            "/api/projects/b/people/ana/forget",
            "/api/projects/a/people/ana",
            "/api/projects/a/people//forget",
            "/api/projects/a/people/ana/forget/",
            "/api/projects/a/people/ana/b/forget",
            "/api/projects/a/flags/ana/forget",
            "/api/projects/a",
        ] {
            assert!(!ask(Method::DELETE, path), "{path}");
        }
        for method in [Method::GET, Method::POST, Method::HEAD, Method::OPTIONS] {
            assert!(!ask(method, "/api/projects/a/people/ana/forget"));
        }
        // Never more than one project, whatever the store says.
        for projects in [None, Some(&[][..]), Some(&["a", "b"][..])] {
            let path = "/api/projects/a/people/ana/forget";
            assert!(!may_erase(&token(projects), &Method::DELETE, path));
        }
    }

    #[test]
    fn writes_need_write_and_the_install_needs_admin() {
        assert_eq!(required(&Method::GET, "/api/projects/a/board"), Scope::Read);
        assert_eq!(required(&Method::POST, "/api/projects/a/sql"), Scope::Read);
        assert_eq!(
            required(&Method::PUT, "/api/projects/a/feature-map"),
            Scope::Write
        );
        assert_eq!(
            required(&Method::DELETE, "/api/projects/a/flags/x"),
            Scope::Write
        );
        assert_eq!(required(&Method::DELETE, "/api/projects/a"), Scope::Admin);
        assert_eq!(
            required(&Method::DELETE, "/api/projects/a/people/ana/forget"),
            Scope::Admin
        );
        assert_eq!(required(&Method::POST, "/api/projects"), Scope::Write);
        assert_eq!(required(&Method::PATCH, "/api/projects/a"), Scope::Admin);
        assert!(!open_to_limited(&Method::POST, "/api/projects"));
        assert_eq!(required(&Method::GET, "/api/users"), Scope::Admin);
        assert_eq!(required(&Method::POST, "/api/login-links"), Scope::Admin);
        assert_eq!(
            required(&Method::GET, "/api/projects/a/approvals"),
            Scope::Admin
        );
        assert_eq!(
            required(&Method::POST, "/api/projects/a/approvals"),
            Scope::Write
        );
        assert_eq!(required(&Method::PUT, "/api/projects/a/mood"), Scope::Admin);
        assert_eq!(required(&Method::GET, "/api/projects/a/mood"), Scope::Read);
        assert_eq!(
            required(&Method::PUT, "/api/projects/a/tickets/target"),
            Scope::Admin
        );
        assert_eq!(
            required(&Method::POST, "/api/projects/a/tickets"),
            Scope::Write
        );
        assert_eq!(required(&Method::GET, "/api/tokens"), Scope::Admin);
        assert_eq!(required(&Method::GET, "/api/status-page"), Scope::Admin);
        assert_eq!(required(&Method::GET, "/api/projects"), Scope::Read);
        assert_eq!(
            required(&Method::POST, "/api/projects/a/board/jobs"),
            Scope::Read
        );
        assert_eq!(
            required(&Method::DELETE, "/api/projects/a/board/jobs/j1"),
            Scope::Read
        );
        assert_eq!(
            required(&Method::GET, "/api/projects/a/environments"),
            Scope::Read
        );
        assert_eq!(
            required(&Method::POST, "/api/projects/a/environments"),
            Scope::Admin
        );
        assert_eq!(
            required(&Method::POST, "/api/projects/a/environments/allow"),
            Scope::Admin
        );
        // An agent proposes with a read token; nothing else under the
        // next actions changes with it (#715).
        assert_eq!(
            required(&Method::POST, "/api/projects/a/next-actions/0a1b/propose"),
            Scope::Read
        );
        assert_eq!(
            required(&Method::POST, "/api/projects/a/next-actions/0a1b/x/propose"),
            Scope::Write
        );
        // The impact of a change is read with `read`, recorded with
        // `write` (#1089).
        assert_eq!(
            required(&Method::POST, "/api/projects/a/impact"),
            Scope::Read
        );
        assert_eq!(
            required(&Method::PUT, "/api/projects/a/impact/aaaaaaa1"),
            Scope::Write
        );
        // The instance's alert channels (#800): listed with `read`,
        // changed and tested with `admin`; a project's with `write`.
        assert_eq!(required(&Method::GET, "/api/alert-channels"), Scope::Read);
        assert_eq!(required(&Method::POST, "/api/alert-channels"), Scope::Admin);
        assert_eq!(
            required(&Method::POST, "/api/alert-channels/3/test"),
            Scope::Admin
        );
        assert_eq!(
            required(&Method::POST, "/api/projects/a/alert-channels"),
            Scope::Write
        );
    }
}
