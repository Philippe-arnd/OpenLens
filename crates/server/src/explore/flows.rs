//! Feature flow, as a page and as JSON.

use super::*;

/// `after=<feature>` and `only=success`, beside the period and the filters.
#[derive(Deserialize)]
struct Asked {
    #[serde(flatten)]
    board: crate::board_query::BoardQuery,
    #[serde(rename = "after")]
    from: Option<String>,
    #[serde(rename = "only")]
    to: Option<String>,
}

/// The query with one name for each thing. `from` and `to` name a feature
/// and an end, as they did first (#224), and also the days of a period: what
/// is not a day is the feature or the end, so that a form can hold both. A
/// date left empty says nothing, and the first of two values wins.
fn named(raw: &str) -> Option<Vec<(String, String)>> {
    let pairs: Vec<(String, String)> = serde_urlencoded::from_str(raw).ok()?;
    let mut out: Vec<(String, String)> = Vec::new();
    for (key, value) in pairs {
        let day = value.trim().parse::<chrono::NaiveDate>().is_ok();
        let key = match key.as_str() {
            "from" | "to" if value.trim().is_empty() => continue,
            "from" if !day => "after".to_owned(),
            "to" if !day => "only".to_owned(),
            _ => key,
        };
        if out.iter().all(|(k, _)| *k != key) {
            out.push((key, value));
        }
    }
    Some(out)
}

impl Asked {
    fn read(raw: Option<String>) -> Option<Self> {
        let pairs = named(&raw.unwrap_or_default())?;
        serde_urlencoded::from_str(&serde_urlencoded::to_string(pairs).ok()?).ok()
    }

    fn input(&self, project: &str, f: &openlens_engine::Filters) -> cmd::FlowsInput {
        cmd::FlowsInput {
            project: project.to_owned(),
            filters: f.clone(),
            from: self.from.clone(),
            to: self.to.clone(),
        }
    }
}

/// `GET /p/{id}/flows[?from=<feature>|to=success]` (#224).
pub(crate) async fn flows(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let Some(q) = Asked::read(raw) else {
        return not_found("Unreadable filters.");
    };
    let f = match q.board.filters(&auth::tz_for(&state, &headers)) {
        Ok(f) => f,
        Err(e) => return cant_show(&e.to_string()),
    };
    let fq = cmd::flow_query(q.from.as_deref(), q.to.as_deref());
    let own = openlens_ui::flow_own(&fq);
    let bar = openlens_ui::ShellFilters {
        with_period: true,
        ..bar_of(&f, "/flows", &own)
    };
    let shell = waiting(&p, "Feature flow", "Computing the flow…", &bar);
    let input = q.input(&p.id, &f);
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, flow_content(state, p, f, (input, fq.clone()))).await
}

/// Feature flow for the filters `f`, computed now.
async fn flow_content(
    state: AppState,
    p: openlens_meta::Project,
    f: openlens_engine::Filters,
    (input, asked): (cmd::FlowsInput, openlens_engine::FlowQuery),
) -> Response {
    let map = crate::load_map(&state, &p.id).await;
    let map = map.as_ref().map(|(m, _)| m);
    let caller = Caller::default();
    let (bar, report) = tokio::join!(
        filter_bar(&state, &p.id, &f, map),
        cmd::Flows::run(&state, &caller, input),
    );
    let (bar, report) = match (bar, report) {
        (Ok(bar), Ok(report)) => (bar, report),
        (Err(e), _) => return cant_show(&e.to_string()),
        (_, Err(e)) => return cant_show(&e.to_string()),
    };
    let features: Vec<(String, String)> = map
        .into_iter()
        .flat_map(|m| &m.features)
        .map(|x| (x.key.clone(), x.name.clone()))
        .collect();
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let view = openlens_ui::FlowView {
        flow: &report.flow,
        days: (&report.period.from, &report.period.to),
        first: report.first_success.as_ref(),
        first_note: report.first_success_note.as_deref(),
        features: &features,
        asked: &asked,
    };
    html_page(StatusCode::OK, openlens_ui::flows(&info, &bar, &f, &view))
}

/// `GET /api/projects/{id}/flows[?from=&to=success]` (bearer): the
/// flow as JSON over the period of the board, for the CLI and agents, with
/// the way to a first success (#1440).
pub(crate) async fn api_flows(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let Some(p) = project(&state, &id).await else {
        return crate::apierr::json(StatusCode::NOT_FOUND, "unknown project");
    };
    let Some(q) = Asked::read(raw) else {
        return crate::apierr::json(StatusCode::BAD_REQUEST, "bad query");
    };
    let f = match q.board.filters("UTC") {
        Ok(f) => f,
        Err(e) => return crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    };
    match cmd::Flows::run(&state, &Caller::default(), q.input(&p.id, &f)).await {
        Ok(flow) => axum::Json(flow).into_response(),
        Err(Error::NotFound) => crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A form of the page sends the feature and the two days under the same
    /// names: both are read.
    #[test]
    fn a_feature_and_a_period_of_days_share_their_names() {
        let read = |raw: &str| {
            let q = Asked::read(Some(raw.to_owned())).unwrap();
            let window = q.board.filters("UTC").map(|f| f.window);
            (q.from, q.to, window.unwrap())
        };
        let default = openlens_engine::Window::DEFAULT_PAGE;
        let (from, to, window) = read("from=cart&to=success&env=staging");
        assert_eq!(
            (from.as_deref(), to.as_deref()),
            (Some("cart"), Some("success"))
        );
        assert_eq!(window, default);

        // Dates left empty say nothing.
        let (from, to, window) = read("from=&to=&from=cart");
        assert_eq!((from.as_deref(), to), (Some("cart"), None));
        assert_eq!(window, default);

        let (from, to, window) = read("from=2026-01-02&to=2026-01-09&from=cart&to=success");
        assert_eq!(
            (from.as_deref(), to.as_deref()),
            (Some("cart"), Some("success"))
        );
        let day = |d: &str| d.parse::<chrono::NaiveDate>().unwrap();
        let days = openlens_engine::Window::Range {
            from: day("2026-01-02"),
            to: day("2026-01-09"),
        };
        assert_eq!(window, days);
    }
}
