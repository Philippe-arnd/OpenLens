//! The Audience page (#225, #1349).

use openlens_engine::commands::people::{List, ListInput};
use openlens_engine::people_list::{Keep, LAST_PAGE};
use openlens_engine::rhythm::Cadence;
use openlens_engine::use_shape::{Ask, Shape, read};
use openlens_ui::{AudienceAsk, AudienceView, Counted};

use super::*;

/// The page's own query. A value it does not know is as if it was not there.
#[derive(Deserialize, Default)]
struct Own {
    #[serde(default)]
    period: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    search: Option<String>,
    #[serde(default)]
    page: Option<String>,
}

impl Own {
    /// What it asks for, and the days it counts.
    fn ask(self) -> (AudienceAsk, Cadence) {
        let (period, cadence) = match self.period.as_deref() {
            Some("week") => ("week", Cadence::Daily),
            Some("quarter") => ("quarter", Cadence::Monthly),
            _ => ("month", Cadence::Weekly),
        };
        let ask = AudienceAsk {
            period: period.to_owned(),
            state: self
                .state
                .as_deref()
                .and_then(Keep::parse)
                .unwrap_or_default(),
            search: self.search.unwrap_or_default().trim().to_owned(),
            page: self
                .page
                .and_then(|p| p.parse().ok())
                .unwrap_or(1)
                .clamp(1, LAST_PAGE),
        };
        (ask, cadence)
    }
}

/// `GET /p/{id}/audience[?period=week|month|quarter][&state=][&search=]
/// [&page=]`: the use week by week and in the period, then `people.list`. One
/// that cannot be read leaves the others on the page.
pub(crate) async fn audience(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let raw = raw.unwrap_or_default();
    let (Ok(q), Ok(own)) = (
        serde_urlencoded::from_str::<FilterQuery>(&raw),
        serde_urlencoded::from_str::<Own>(&raw),
    ) else {
        return not_found("Unreadable filters.");
    };
    // The accounts have their own page (#1348).
    if let Some(to) = accounts::moved(&p.id, &raw) {
        return axum::response::Redirect::permanent(&to).into_response();
    }
    let f = q.filters(&auth::tz_for(&state, &headers));
    let (ask, cadence) = own.ask();
    let shell = waiting(
        &p,
        "Audience",
        "Counting the people…",
        &bar_of(&f, "/audience", &[]),
    );
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, content(state, p, f, ask, cadence)).await
}

/// The page, computed now.
async fn content(
    state: AppState,
    p: openlens_meta::Project,
    f: openlens_engine::Filters,
    ask: AudienceAsk,
    cadence: Cadence,
) -> Response {
    let map = crate::load_map(&state, &p.id).await;
    let map = map.as_ref().map(|(m, v)| (m, *v));
    // The people of several months, on a page that already shows it is
    // working: as patient as a board (D-267).
    let state = AppState {
        query: state.query.patient(),
        ..state
    };
    let input = ListInput {
        project: p.id.clone(),
        filters: f.clone(),
        period: Some(ask.period.clone()),
        state: Keep::NAMES
            .into_iter()
            .find(|n| Keep::parse(n) == Some(ask.state))
            .map(str::to_owned),
        search: Some(ask.search.clone()),
        page: Some(ask.page),
    };
    let use_in = |period: Cadence, groups: bool| Ask {
        period: Some(period),
        feature: None,
        account: None,
        groups,
        accounts: false,
    };
    // When the period is a week, one reading has both.
    let by_week = async {
        if cadence == Cadence::Daily {
            return Ok(None);
        }
        read(&state.query, &p.id, map, &f, use_in(Cadence::Daily, false)).await
    };
    let caller = Caller::default();
    let (b, anyone, weeks, shape, list, home) = tokio::join!(
        filter_bar(&state, &p.id, &f, map.map(|(m, _)| m)),
        openlens_engine::any_person(&state.query, &p.id),
        by_week,
        read(&state.query, &p.id, map, &f, use_in(cadence, true)),
        List::run(&state, &caller, input),
        crate::boards::aside_from_home(&state, &p.id, &f, map)
    );
    let b = match b {
        Ok(b) => b,
        Err(e) => return cant_show(&e.to_string()),
    };
    let shape: Option<Shape> = block(&p.id, "use in the period", shape).flatten();
    let weeks: Option<Shape> = if cadence == Cadence::Daily {
        shape.clone()
    } else {
        block(&p.id, "use by week", weeks).flatten()
    };
    let refused = match &list {
        Err(Error::Invalid(why)) => Some(why.clone()),
        _ => None,
    };
    let list = block(&p.id, "people", list);
    let listed = list.iter().flat_map(|l| &l.people).map(|x| x.id.as_str());
    let people = crate::identity::names_of(&state, &p.id, listed).await;
    let counted = if crate::population::current_words().is_some() {
        Counted::InDetail
    } else if block(&p.id, "who is logged in", anyone) == Some(false) {
        Counted::Visitors
    } else {
        Counted::People
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    html_page(
        StatusCode::OK,
        openlens_ui::audience(
            &info,
            &b,
            &f,
            &AudienceView {
                ask: &ask,
                counted,
                weeks: weeks.as_ref(),
                shape: shape.as_ref(),
                list: list.as_ref(),
                people: &people,
                refused: refused.as_deref(),
                accounts: block(
                    &p.id,
                    "whether the app sends accounts",
                    accounts::sends_accounts(&state.meta, &p.id),
                ),
                home: &home,
            },
        ),
    )
}
