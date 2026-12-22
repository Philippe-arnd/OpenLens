//! The board page, moved out of web.rs (#515), and the rendering of a
//! board a background job computed.

use super::*;

pub(super) async fn board(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<crate::board_query::BoardQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    // The board page reads its period blocks over the last 7 days
    // (D-161), or the date range or past release its picker asked for
    // (D-060).
    let f = match q.filters(&auth::tz_for(&state, &headers)) {
        Ok(f) => f,
        Err(e) => {
            return html(
                StatusCode::BAD_REQUEST,
                openlens_ui::message("Can't show that", &e.to_string()),
            );
        }
    };
    let map = crate::load_map(&state, &p.id).await;
    // A long date range or past release shows its cost first (D-061).
    let m = map.as_ref().map(|(m, v)| (m, *v));
    match crate::board_query::unconfirmed(&state, &p.id, &q, &f, m).await {
        Ok(None) => {}
        Ok(Some(e)) => {
            let info = openlens_ui::ProjectInfo {
                id: &p.id,
                name: &p.name,
                key: &p.api_key,
            };
            // "Run it" starts a background job (#515).
            let run = q.params();
            return html(StatusCode::OK, openlens_ui::board_confirm(&info, &e, &run));
        }
        Err(e) => {
            return html(
                StatusCode::BAD_REQUEST,
                openlens_ui::message("Can't show that", &e),
            );
        }
    }
    let host = crate::public_url(&headers);
    let me = auth::viewer(&state, &headers);
    let admin = me.as_ref().is_some_and(|v| v.admin);
    // Who views it, for *Since your visit* (#1060, D-168).
    let user = me.as_ref().map(|v| v.id.clone());
    // Get started's compact line (#777): admins of every project only.
    let everywhere = me.as_ref().is_some_and(crate::setup::shown_to);
    let ready = crate::boards::ready(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v)));
    // Served from the cache, or computed last time in under a second: the
    // whole page at once, with no waiting panel (D-073).
    if ready.hit
        || ready
            .estimate
            .is_some_and(|d| d < std::time::Duration::from_secs(1))
    {
        return board_page(state, p, f, map, host, (admin, everywhere), user).await;
    }
    // A cold cache means seconds of computing: send the page shell at once
    // (head, sidebar, a waiting panel with the last compute time), then the
    // board when it is ready (#301, D-073). The panel hides itself, in CSS,
    // once the board follows it. Errors after the first byte show in the
    // page (status 200).
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    // Whole seconds, rounded up: "about 2 s" for 1.5 s.
    let wait = ready
        .estimate
        .map(|d| d.as_millis().div_ceil(1000).try_into().unwrap_or(u64::MAX));
    let shell = openlens_ui::board_shell(&info, wait).into_string();
    let Some(cut) = shell.rfind("</main>") else {
        return board_page(state, p, f, map, host, (admin, everywhere), user).await;
    };
    let (open, close) = (shell[..cut].to_owned(), shell[cut..].to_owned());
    // What the shell's `<main>` has before the panel (breadcrumbs, tabs):
    // the board page repeats it, so it is left out of the board sent after.
    let before = match (
        main_content_start(&shell),
        shell.find("<div class=\"board-waiting\""),
    ) {
        (Some(a), Some(b)) if a <= b => shell[a..b].to_owned(),
        _ => String::new(),
    };
    let rest = async move {
        let page = board_page(state, p, f, map, host, (admin, everywhere), user).await;
        let bytes = axum::body::to_bytes(page.into_body(), 64 * 1024 * 1024)
            .await
            .unwrap_or_default();
        let full = String::from_utf8_lossy(&bytes);
        let inner = match (main_content_start(&full), full.rfind("</main>")) {
            (Some(a), Some(b)) if a <= b => {
                let inner = &full[a..b];
                inner
                    .strip_prefix(before.as_str())
                    .unwrap_or(inner)
                    .to_owned()
            }
            _ => "<p class=\"alert\" role=\"alert\">Couldn't finish this page. Reload it.</p>"
                .to_owned(),
        };
        Ok::<_, std::convert::Infallible>(axum::body::Bytes::from(inner + &close))
    };
    use futures::StreamExt;
    let stream = futures::stream::iter([Ok::<_, std::convert::Infallible>(
        axum::body::Bytes::from(open),
    )])
    .chain(futures::stream::once(rest));
    let mut r = html(StatusCode::OK, maud::PreEscaped(String::new()));
    r.headers_mut().remove(header::CONTENT_LENGTH);
    *r.body_mut() = axum::body::Body::from_stream(stream);
    r
}

/// Where the content of the page's `<main>` starts: just past its opening
/// tag, whatever attributes it carries (`id="main"`, the skip link's target, #680).
fn main_content_start(page: &str) -> Option<usize> {
    let open = page.find("<main")?;
    let end = page[open..].find('>')?;
    Some(open + end + 1)
}

/// The whole board page, computed now (or read from the cache).
pub(super) async fn board_page(
    state: AppState,
    p: openlens_meta::Project,
    f: openlens_engine::Filters,
    map: Option<(openlens_featuremap::FeatureMap, i64)>,
    host: String,
    (admin, everywhere): (bool, bool),
    user: Option<String>,
) -> Response {
    let (board, revenue) =
        match crate::boards::with_revenue(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v)))
            .await
        {
            Ok((b, r)) => (Ok(b), r.ok().flatten()),
            Err(e) => (Err(e), None),
        };
    render_board(
        &state,
        &p,
        &f,
        &host,
        (admin, everywhere, user.as_deref()),
        board,
        revenue.as_ref(),
    )
}

/// The board page of a board already computed: by [`board_page`], or by
/// a background job (#515).
pub(crate) fn render_board(
    state: &AppState,
    p: &openlens_meta::Project,
    f: &openlens_engine::Filters,
    host: &str,
    (admin, everywhere, user): (bool, bool, Option<&str>),
    mut board: openlens_engine::Result<openlens_engine::Board>,
    revenue: Option<&openlens_engine::Revenue>,
) -> Response {
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    // The status strip (#614): the app's state and open incidents, and
    // for admins the setup steps; read from the metadata, no query.
    if let Ok(b) = board.as_mut() {
        // Stored rows only (goals, tickets, flags), no query (#617).
        b.in_flight = openlens_engine::commands::in_flight::in_flight(&state.meta, &p.id, b);
        if admin {
            let (required, all) = crate::settings::setup_count(state, &p.id);
            b.setup = Some(required);
            b.setup_steps = Some(all);
        }
        // Read from the metadata, no query (#777).
        if everywhere {
            b.get_started = openlens_engine::commands::setup::status(
                state,
                &openlens_engine::commands::Caller::default(),
                chrono::Utc::now(),
            )
            .ok()
            .filter(|s| !s.complete())
            .map(|s| (s.done, s.total));
        }
        b.alerts = Some(openlens_engine::commands::alerts::status(
            &state.meta,
            &p.id,
        ));
        // The subtraction review's card (#1082, D-176), on a board of the
        // whole app: read in the background, appended last with a score
        // of 0, so it never outranks another card.
        if let Some(v) = b
            .map_version
            .filter(|_| f.role.is_none() && f.release.is_none())
            && let Some(card) = crate::subtraction::card(state, &p.id, &f.environment, v)
        {
            b.insights.push(card);
        }
        // Since your visit (#1060, D-168): recorded by the default board
        // page only (the last 7 days, no role, release or team filter),
        // never by a share link or the API. One row read and written.
        let default_page = f.role.is_none()
            && f.release.is_none()
            && !f.internal
            && matches!(f.window, openlens_engine::Window::Rolling);
        if let Some(user) = user.filter(|_| default_page) {
            let who = (user, p.id.as_str(), f.environment.as_str());
            b.since_visit =
                openlens_engine::board_visit::visit(&state.meta, who, b, chrono::Utc::now())
                    .inspect_err(
                        |err| tracing::warn!(project = %p.id, %err, "board visit not recorded"),
                    )
                    .ok()
                    .flatten();
        }
    }
    // The releases marked on the chart: those of the board's environment
    // that went out in its window (D-161), else the releases table's.
    let releases: Vec<(String, String)> = board
        .as_ref()
        .map(|b| match &b.window {
            Some(w) => w
                .releases_in_window
                .iter()
                .map(|r| (r.release.clone(), r.first_seen.clone()))
                .collect(),
            None => b
                .releases
                .iter()
                .map(|r| (r.release.clone(), r.first_seen.clone()))
                .collect(),
        })
        .unwrap_or_default();
    // The marks cover the active-users chart: from the window's start to
    // now (D-161; a range may end in the past, D-060).
    let days = board
        .as_ref()
        .ok()
        .and_then(|b| b.window.as_ref())
        .map_or(14, |w| {
            chrono::NaiveDateTime::parse_from_str(&w.since, "%Y-%m-%d %H:%M").map_or(w.days, |t| {
                (chrono::Utc::now() - t.and_utc()).num_days() + 1
            })
        });
    let marks = crate::timeline::collect(state, &p.id, &releases, days);
    match board {
        Ok(b) => html(
            StatusCode::OK,
            openlens_ui::board(
                &info,
                &b,
                f,
                host,
                &crate::reword::plain(state, &b.insights)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| (p.title, p.next_step))
                    .collect::<Vec<_>>(),
                revenue,
                &marks,
            ),
        ),
        Err(e) => html(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't show that", &e.to_string()),
        ),
    }
}

/// The form of *Since your visit*'s dismiss button.
#[derive(serde::Deserialize)]
pub(super) struct SeenForm {
    /// The board's environment.
    env: String,
}

/// `POST /p/{id}/board/seen`: the viewer has read *Since your visit*
/// (#1060, D-168); back to the board.
pub(super) async fn board_seen(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(form): Form<SeenForm>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let Some(me) = auth::viewer(&state, &headers) else {
        return to_login();
    };
    let env = form.env.trim();
    if env.is_empty() || env.len() > 64 {
        return html(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't do that", "No such environment."),
        );
    }
    if let Err(err) = openlens_engine::board_visit::dismiss(&state.meta, (&me.id, &p.id, env)) {
        tracing::warn!(project = %p.id, %err, "board visit not dismissed");
    }
    Redirect::to(&format!(
        "/p/{}?env={}",
        openlens_ui::url_enc(&p.id),
        openlens_ui::url_enc(env)
    ))
    .into_response()
}
