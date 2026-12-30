//! The feature map in the dashboard (#221): read it with its live status,
//! lint and diff an edit before saving it (admins), its history, and
//! downloads as YAML or JSON. Same parser and validation as the API/CLI.

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use crate::AppState;
use crate::auth;
use crate::web::html_page;

async fn project(state: &AppState, id: &str) -> Option<openlens_meta::Project> {
    let meta = state.meta.clone();
    let id = id.to_owned();
    tokio::task::spawn_blocking(move || meta.project(&id))
        .await
        .ok()?
        .ok()?
}

/// What says that the map is not known: it does not look like a project
/// without one (#1277).
const UNREAD: &str = "The feature map could not be read now";

/// The page, when the map or its versions cannot be read.
fn unread(err: &openlens_meta::MetaError) -> Response {
    html_page(
        StatusCode::SERVICE_UNAVAILABLE,
        openlens_ui::message(UNREAD, &err.to_string()),
    )
}

#[derive(Deserialize, Default)]
pub(crate) struct PageQuery {
    #[serde(default)]
    v: Option<i64>,
    #[serde(default)]
    done: Option<String>,
}

/// `GET /p/{id}/features`: where the map was. It opens the map, with what
/// was asked: the version, the filters and the notice of a save.
pub(crate) async fn moved(
    _: crate::access::Session,
    Path(id): Path<String>,
    Query(asked): Query<Vec<(String, String)>>,
) -> Response {
    let mut to = format!("/p/{}/map", openlens_ui::url_enc(&id));
    if let Ok(kept) = serde_urlencoded::to_string(&asked)
        && !kept.is_empty()
    {
        to = format!("{to}?{kept}");
    }
    Redirect::to(&to).into_response()
}

/// `GET /p/{id}/map[?v=N]`: the map (or version N) and its status.
pub(crate) async fn page(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<PageQuery>,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let current = match state.meta.feature_map(&p.id) {
        Ok(c) => c,
        Err(e) => return unread(&e),
    };
    let shown = match q.v {
        Some(n) => match state.meta.feature_map_version(&p.id, n) {
            Ok(Some(y)) => Some((n, y)),
            Ok(None) => {
                return html_page(
                    StatusCode::NOT_FOUND,
                    openlens_ui::message("Not found", "The feature map has no such version."),
                );
            }
            Err(e) => return unread(&e),
        },
        None => current.clone(),
    };
    let history = match state.meta.feature_map_versions(&p.id) {
        Ok(h) => h,
        Err(e) => return unread(&e),
    };
    let yaml = shown.as_ref().map_or_else(String::new, |(_, y)| y.clone());
    let mut parsed = openlens_featuremap::parse(&yaml);
    if parsed.map.is_none() {
        // Stored by an older release: used as it is, with what a new
        // version of it has to fix.
        parsed.map = openlens_featuremap::stored(&yaml);
    }
    let live = openlens_engine::reads::map_live(&state.query, &p.id, parsed.map.as_ref()).await;
    let (health, roles, home) = match parsed.map.as_ref() {
        Some(m) => {
            // Days in the reader's zone (D-137).
            let f = openlens_engine::Filters {
                tz: crate::auth::tz_for(&state, &headers),
                ..openlens_engine::Filters::default()
            };
            // The version shown: its rolled-up days come from the rollups.
            let version = shown.as_ref().map(|(n, _)| *n);
            // Who uses what (#620): the full roles × features matrix.
            // The most done tasks and what nobody used, as Home counts them
            // (#1317): with the map in force, whatever the version shown.
            let home = async {
                let map = crate::load_map(&state, &p.id).await;
                let map = map.as_ref().map(|(m, v)| (m, *v));
                crate::boards::from_home(&state, &p.id, &f, map).await
            };
            let (health, roles, home) = tokio::join!(
                openlens_engine::map_health_in(&state.query, &p.id, m, version, &f),
                openlens_engine::role_matrix(&state.query, &p.id, m, version, &f),
                home
            );
            (health.ok(), roles.ok(), Some(home))
        }
        None => (None, None, None),
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let notice = q.done.as_deref().map(|d| match d {
        "same" => "Nothing changed: the map is the same as the stored one.".to_owned(),
        n => format!("Saved as version {n}."),
    });
    html_page(
        StatusCode::OK,
        openlens_ui::feature_map(&openlens_ui::MapView {
            p: &info,
            yaml: &yaml,
            version: shown.as_ref().map(|(n, _)| *n),
            latest: current.as_ref().map(|(n, _)| *n),
            map: parsed.map.as_ref(),
            issues: &parsed.issues,
            live: &live,
            history: &history,
            health: health.as_ref(),
            roles: roles.as_ref(),
            admin: v.can_wire(),
            draft: None,
            notice: notice.as_deref(),
            home: home.as_ref(),
        }),
    )
}

#[derive(Deserialize)]
pub(crate) struct EditForm {
    yaml: String,
    /// `check` (lint + diff) or `save`.
    #[serde(default)]
    action: String,
    /// Why (kept with the version).
    #[serde(default)]
    message: Option<String>,
}

/// `POST /p/{id}/map`: check (lint and diff) or save an edit (admins). Also
/// at `/features`, for a page opened before the map got its own address.
pub(crate) async fn edit(
    _: crate::access::ProjectWire,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<EditForm>,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    if f.yaml.len() > 512 * 1024 {
        return html_page(
            StatusCode::PAYLOAD_TOO_LARGE,
            openlens_ui::message("Too big", "A feature map is at most 512 kB."),
        );
    }
    // Without the stored map, a check compares with nothing: nothing is
    // checked or saved then.
    let current = match state.meta.feature_map(&p.id) {
        Ok(c) => c,
        Err(e) => return unread(&e),
    };
    let yaml = f.yaml.replace("\r\n", "\n");
    let mut parsed = openlens_featuremap::parse(&yaml);
    if let Some(next) = &parsed.map {
        let prev = crate::load_map(&state, &p.id).await;
        let w = rename_warnings(prev.as_ref().map(|(m, _)| m), next);
        parsed.issues.extend(w);
    }
    if f.action == "save" && parsed.map.is_some() {
        let meta = state.meta.clone();
        let (pid, y) = (p.id.clone(), yaml.clone());
        let before = current.as_ref().map(|(v, _)| *v);
        let author = crate::privacy::actor(&state, &headers);
        let message = f.message.clone().filter(|m| !m.trim().is_empty());
        return match tokio::task::spawn_blocking(move || {
            meta.save_feature_map_by(&pid, &y, Some(&author), message.as_deref())
        })
        .await
        {
            Ok(Ok(v)) => {
                let done = if Some(v) == before {
                    "same".to_owned()
                } else {
                    v.to_string()
                };
                crate::privacy::audit(
                    &state,
                    &headers,
                    Some(&p.id),
                    "feature_map.save",
                    &format!("version {v}"),
                );
                Redirect::to(&format!("/p/{}/map?done={done}", p.id)).into_response()
            }
            _ => html_page(
                StatusCode::INTERNAL_SERVER_ERROR,
                openlens_ui::message("Oops", "The metadata store is unavailable."),
            ),
        };
    }
    let history = match state.meta.feature_map_versions(&p.id) {
        Ok(h) => h,
        Err(e) => return unread(&e),
    };
    let stored = current
        .as_ref()
        .map_or_else(String::new, |(_, y)| y.clone());
    let live = openlens_engine::reads::map_live(&state.query, &p.id, parsed.map.as_ref()).await;
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let status = if parsed.map.is_some() {
        StatusCode::OK
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    };
    html_page(
        status,
        openlens_ui::feature_map(&openlens_ui::MapView {
            p: &info,
            yaml: &yaml,
            version: None,
            latest: current.as_ref().map(|(n, _)| *n),
            map: parsed.map.as_ref(),
            issues: &parsed.issues,
            live: &live,
            history: &history,
            health: None,
            roles: None,
            admin: true,
            draft: Some(&stored),
            notice: None,
            home: None,
        }),
    )
}

#[derive(Deserialize, Default)]
pub(crate) struct DownloadQuery {
    #[serde(default)]
    v: Option<i64>,
}

#[derive(Deserialize, Default)]
pub(crate) struct FeatureQuery {
    /// A string: inside a flattened struct, urlencoded numbers do not parse.
    #[serde(default)]
    v: Option<String>,
    #[serde(default)]
    tab: Option<String>,
    #[serde(flatten)]
    filters: crate::api::FilterQuery,
}

/// `GET /p/{id}/features/{key}`: one feature's page (#411), or the map
/// download for `map.yaml` / `map.json` (kept at their URLs).
pub(crate) async fn feature_or_download(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key)): Path<(String, String)>,
    Query(q): Query<FeatureQuery>,
    Query(asked): Query<Vec<(String, String)>>,
) -> Response {
    if key == "map.yaml" || key == "map.json" {
        return download(
            crate::access::Session,
            State(state),
            Path((id, key)),
            Query(DownloadQuery {
                v: q.v.as_deref().and_then(|v| v.parse().ok()),
            }),
        )
        .await;
    }
    let Some(p) = project(&state, &id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let gone = || {
        html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message_html(
                "No such feature",
                maud::html! { "This key is not in the feature map. " a href={ "/p/" (id) "/map" } { "Back to the feature map" } },
            ),
        )
    };
    let stored = match state.meta.feature_map(&p.id) {
        Ok(s) => s,
        Err(e) => return unread(&e),
    };
    let Some(m) = stored.and_then(|(_, y)| openlens_featuremap::stored(&y)) else {
        return gone();
    };
    let Some(current) = m.current_key(&key).map(str::to_owned) else {
        return gone();
    };
    if current != key {
        // With the tab and the filters it was asked with.
        let mut to = format!("/p/{}/features/{current}", p.id);
        if let Ok(kept) = serde_urlencoded::to_string(&asked)
            && !kept.is_empty()
        {
            to = format!("{to}?{kept}");
        }
        return Redirect::to(&to).into_response();
    }
    let Some(feature) = m.features.iter().find(|f| f.key == current) else {
        return gone();
    };
    let f = q.filters.filters(&crate::auth::tz_for(&state, &headers));
    let history = crate::map_history(&state, &p.id, &f.environment).await;
    let tab = q
        .tab
        .as_deref()
        .and_then(|t| openlens_ui::TABS.iter().find(|x| **x == t))
        .copied()
        .unwrap_or("overview");
    // Its funnel and paths to success (#620), on *How it is used* only
    // (#1364), beside its context.
    let paths = async {
        if tab == "use" {
            openlens_engine::feature_paths(&state.query, &p.id, &m, &history, &f, &current)
                .await
                .ok()
        } else {
            None
        }
    };
    // How long its tasks take (#1198), read apart: without it, the funnel
    // still shows.
    let task_time = async {
        if tab != "use" {
            return None;
        }
        openlens_engine::feature_task_time(&state.query, &p.id, &m, &f, &current)
            .await
            .inspect_err(|err| tracing::warn!(project = %p.id, %err, "task time not read"))
            .ok()
    };
    // What its users said (#718), on the overview: texts for admins.
    let said = async {
        if tab == "overview" {
            crate::feedback::of_feature(&state, &headers, &p.id, &current, &f.environment).await
        } else {
            None
        }
    };
    // Its health in words (#1062), on the overview: the command
    // agents run too.
    let health = async {
        if tab == "overview" {
            use openlens_engine::commands::{Command, features};
            let input = features::HealthInput {
                project: p.id.clone(),
                key: current.clone(),
                environment: Some(f.environment.clone()),
            };
            let caller = crate::commands::caller(&state, &headers);
            features::Health::run(&state, &caller, input).await.ok()
        } else {
            None
        }
    };
    // Its searches with no result and the help asked for (#1104).
    let searches = async {
        if tab == "use" {
            let env = &f.environment;
            crate::api::signals::searches_for(&state, &headers, &p.id, Some(&current), env).await
        } else {
            None
        }
    };
    // What becomes of its AI answers (#1101): the command agents run too.
    let ai = async {
        if tab != "use" {
            return None;
        }
        use openlens_engine::commands::{Command, ai_outcomes};
        let input = ai_outcomes::OutcomesInput {
            project: p.id.clone(),
            feature: Some(current.clone()),
            days: Some(openlens_engine::feature_health::DAYS),
            environment: Some(f.environment.clone()),
        };
        let caller = crate::commands::caller(&state, &headers);
        ai_outcomes::Outcomes::run(&state, &caller, input)
            .await
            .ok()
            .and_then(|x| x.features.into_iter().next())
    };
    let (ctx, paths, task_time, said, health, searches, ai) = tokio::join!(
        // What the tab shows, and no more: the rest is not read.
        openlens_engine::maphealth::feature_context_of(
            &state.query,
            &p.id,
            &m,
            &history,
            &f,
            &current,
            openlens_ui::tab_parts(tab)
        ),
        paths,
        task_time,
        said,
        health,
        searches,
        ai
    );
    let mut ctx = match ctx {
        Ok(Some(c)) => {
            crate::record_release_maps(&state, &p.id, &f, &c.releases).await;
            for x in &c.unread {
                tracing::warn!(project = %p.id, part = x.part, err = %x.error, "a part of a feature's page was not read");
            }
            c
        }
        Ok(None) => return gone(),
        Err(e) => {
            return html_page(
                StatusCode::BAD_REQUEST,
                openlens_ui::message("Can't show that", &e.to_string()),
            );
        }
    };
    let peers: Vec<&openlens_featuremap::Feature> = m
        .features
        .iter()
        .filter(|x| x.area == feature.area)
        .collect();
    let at = peers.iter().position(|x| x.key == current).unwrap_or(0);
    let near = |i: Option<usize>| {
        i.and_then(|i| peers.get(i))
            .map(|x| (x.key.as_str(), x.name.as_str()))
    };
    let versions: Vec<(i64, String, Option<String>)> = state
        .meta
        .feature_map_versions(&p.id)
        .unwrap_or_default()
        .into_iter()
        .map(|v| (v.version, v.created_at, v.author))
        .collect();
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    // An error's latest session links a replay only when recorded (#1040).
    if tab == "errors" {
        crate::replay::keep_recorded(&state, &p.id, &mut ctx.errors, |e| &mut e.last_session).await;
    }
    // The latest sessions that used it, kept when they have a recording.
    let recorded: std::collections::HashSet<String> = if tab == "replays" {
        let ids = ctx.sessions.iter().map(|x| x.session_id.clone()).collect();
        crate::replay::recorded(&state, &p.id, ids).await
    } else {
        Default::default()
    };
    let replays: Vec<&openlens_engine::maphealth::FeatureSession> = ctx
        .sessions
        .iter()
        .filter(|x| recorded.contains(&x.session_id))
        .take(20)
        .collect();
    html_page(
        StatusCode::OK,
        openlens_ui::feature_page(&openlens_ui::FeaturePage {
            p: &info,
            feature,
            ctx: &ctx,
            tab,
            filters: &f,
            replays: &replays,
            versions: &versions,
            prev: near(at.checked_sub(1)),
            next: near(Some(at + 1)),
            paths: paths.as_ref(),
            task_time: task_time.as_ref().map(Option::as_ref),
            feedback: said.as_ref(),
            health: health.as_ref(),
            searches: searches.as_ref(),
            ai: ai.as_ref(),
        }),
    )
}

/// `GET /p/{id}/features/map.yaml` and `/features/map.json` (`?v=N` for a version).
pub(crate) async fn download(
    _: crate::access::Session,
    State(state): State<AppState>,
    Path((id, file)): Path<(String, String)>,
    Query(q): Query<DownloadQuery>,
) -> Response {
    let yaml = match q.v {
        Some(n) => state.meta.feature_map_version(&id, n),
        None => state
            .meta
            .feature_map(&id)
            .map(|stored| stored.map(|(_, y)| y)),
    };
    let yaml = match yaml {
        Ok(Some(y)) => y,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return unread(&e),
    };
    let (body, mime, ext) = match file.as_str() {
        "map.yaml" => (yaml, "application/yaml", "yaml"),
        "map.json" => match openlens_featuremap::stored(&yaml) {
            Some(m) => (
                serde_json::to_string_pretty(&m).unwrap_or_default(),
                "application/json",
                "json",
            ),
            None => return StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        },
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let mut r = body.into_response();
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    if let Ok(v) = HeaderValue::from_str(&format!(
        "attachment; filename=\"openlens.features-{id}.{ext}\""
    )) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    r
}

/// `renamed_from` keys that were not features of the previous version: kept
/// (the app may have tagged them without declaring them), but flagged (#240).
pub(crate) fn rename_warnings(
    previous: Option<&openlens_featuremap::FeatureMap>,
    next: &openlens_featuremap::FeatureMap,
) -> Vec<openlens_featuremap::Issue> {
    let Some(prev) = previous else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, f) in next.features.iter().enumerate() {
        for (j, old) in f.renamed_from.iter().enumerate() {
            if prev.current_key(old).is_none() {
                out.push(openlens_featuremap::Issue {
                    level: "warning",
                    path: format!("features[{i}].renamed_from[{j}]"),
                    message: format!(
                        "`{old}` was not a feature of the previous version: fine if the app tagged it, otherwise remove it"
                    ),
                });
            }
        }
    }
    out
}

async fn api_guard(
    state: &AppState,
    headers: &HeaderMap,
    id: &str,
) -> Result<(openlens_meta::Project, openlens_featuremap::FeatureMap, i64), Box<Response>> {
    let bad = |s: StatusCode, m: &str| Box::new(crate::apierr::json(s, m));
    if !auth::has_bearer(state, headers) {
        return Err(bad(StatusCode::UNAUTHORIZED, "admin bearer token required"));
    }
    let Some(p) = project(state, id).await else {
        return Err(bad(StatusCode::NOT_FOUND, "unknown project"));
    };
    match crate::read_map(state, &p.id).await {
        Ok(Some((m, version))) => Ok((p, m, version)),
        Err(e) => Err(bad(
            StatusCode::SERVICE_UNAVAILABLE,
            &format!("{UNREAD}: {e}"),
        )),
        Ok(None) => Err(bad(
            StatusCode::NOT_FOUND,
            "no feature map yet: push one (openlens-cli features push)",
        )),
    }
}

/// `GET /api/projects/{id}/feature-map/health`: coverage, findings with fixes,
/// per-feature numbers, areas and the adoption ladder (#240).
pub(crate) async fn api_health(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<crate::api::FilterQuery>,
) -> Response {
    let (p, m, version) = match api_guard(&state, &headers, &id).await {
        Ok(x) => x,
        Err(r) => return *r,
    };
    let f = q.filters("UTC");
    match openlens_engine::map_health_in(&state.query, &p.id, &m, Some(version), &f).await {
        Ok(h) => axum::Json(h).into_response(),
        Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

#[derive(Deserialize, Default)]
pub(crate) struct RelationsQuery {
    /// Only the relations of this feature key (#690).
    feature: Option<String>,
}

/// `GET /api/projects/{id}/feature-map/relations[?feature=]`: the
/// relations inferred between features from 30 days of sessions (#483),
/// on their own, or those of one feature (`featuremap.relations`), within
/// the caller's limits (#1149).
pub(crate) async fn api_relations(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<crate::api::FilterQuery>,
    Query(only): Query<RelationsQuery>,
    Query(limits): Query<crate::api::limits::LimitsQuery>,
) -> Response {
    use openlens_engine::commands::{Caller, Command, views};
    let (p, _, _) = match api_guard(&state, &headers, &id).await {
        Ok(x) => x,
        Err(r) => return *r,
    };
    let pick = match limits.relations() {
        Ok(pick) => pick,
        Err(e) => return crate::apierr::json(StatusCode::BAD_REQUEST, e),
    };
    let input = views::RelationsInput {
        filters: q.filters("UTC"),
        project: p.id,
        feature: only.feature,
        pick,
    };
    view_answer(views::MapRelations::run(&state, &Caller::default(), input).await)
}

/// The answer of a map view command (#690): its JSON, else 400 with the
/// reason, as map health answers.
fn view_answer(r: Result<serde_json::Value, openlens_engine::commands::Error>) -> Response {
    match r {
        Ok(v) => axum::Json(v).into_response(),
        Err(openlens_engine::commands::Error::NotFound) => {
            crate::apierr::json(StatusCode::NOT_FOUND, "unknown project")
        }
        Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

/// `GET /api/projects/{id}/feature-map/overview`: `featuremap.overview`,
/// map health's coverage, warnings, features, areas and ladder (#690).
pub(crate) async fn api_overview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<crate::api::FilterQuery>,
) -> Response {
    use openlens_engine::commands::{Caller, Command, views};
    let (p, _, _) = match api_guard(&state, &headers, &id).await {
        Ok(x) => x,
        Err(r) => return *r,
    };
    let input = views::FilteredInput {
        filters: q.filters("UTC"),
        project: p.id,
    };
    view_answer(views::MapOverview::run(&state, &Caller::default(), input).await)
}

#[derive(Deserialize, Default)]
pub(crate) struct SuggestionsQuery {
    /// Suggestions listed, 1 to 50 (default 10).
    limit: Option<u64>,
}

/// `GET /api/projects/{id}/feature-map/suggestions[?limit=]`:
/// `featuremap.suggestions`, the map changes map health suggests (#690).
pub(crate) async fn api_suggestions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<crate::api::FilterQuery>,
    Query(s): Query<SuggestionsQuery>,
) -> Response {
    use openlens_engine::commands::{Caller, Command, views};
    let (p, _, _) = match api_guard(&state, &headers, &id).await {
        Ok(x) => x,
        Err(r) => return *r,
    };
    let input = views::SuggestionsInput {
        filters: q.filters("UTC"),
        project: p.id,
        limit: s.limit,
    };
    view_answer(views::MapSuggestions::run(&state, &Caller::default(), input).await)
}

/// `GET /api/projects/{id}/feature-map/features/{key}`: one feature in
/// depth, for agents (#240).
pub(crate) async fn api_feature(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key)): Path<(String, String)>,
    Query(q): Query<crate::api::FilterQuery>,
) -> Response {
    let (p, m, _) = match api_guard(&state, &headers, &id).await {
        Ok(x) => x,
        Err(r) => return *r,
    };
    let f = q.filters("UTC");
    let history = crate::map_history(&state, &p.id, &f.environment).await;
    match openlens_engine::feature_context(&state.query, &p.id, &m, &history, &f, &key).await {
        Ok(Some(c)) => {
            crate::record_release_maps(&state, &p.id, &f, &c.releases).await;
            axum::Json(c).into_response()
        }
        Ok(None) => crate::apierr::json(
            StatusCode::NOT_FOUND,
            format!("no feature `{key}` in the map"),
        ),
        Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

/// `GET /api/projects/{id}/feature-map/versions`: who changed the map,
/// when and why (#240).
pub(crate) async fn api_versions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Some(p) = project(&state, &id).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match state.meta.feature_map_versions(&p.id) {
        Ok(v) => axum::Json(serde_json::json!({ "versions": v })).into_response(),
        Err(e) => crate::apierr::json(StatusCode::SERVICE_UNAVAILABLE, format!("{UNREAD}: {e}")),
    }
}

/// Where people struggle on the Pages page: `frictions.list` over the
/// longest window recordings allow, in the page's environment (#1062).
pub(crate) async fn struggle(
    state: &AppState,
    project: &str,
    environment: &str,
) -> Result<openlens_engine::commands::frictions::Frictions, openlens_engine::commands::Error> {
    use openlens_engine::commands::{Caller, Command, frictions};
    let input = frictions::ListInput {
        project: project.to_owned(),
        days: Some(openlens_engine::frictions::MAX_DAYS),
        environment: Some(environment.to_owned()),
        ..frictions::ListInput::default()
    };
    frictions::List::run(state, &Caller::default(), input).await
}
