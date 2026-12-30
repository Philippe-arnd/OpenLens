//! Every step of the lifecycle, a view of the Acquisition page (#1358). It is
//! read only when it is asked for.

use openlens_engine::Window;
use openlens_engine::lifecycle::By;

use super::*;

/// The days of the page, as those of Acquisition.
const DAYS: u16 = 90;

/// `GET /p/{id}/acquisition?view=lifecycle[&by=channel|role|plan|release]`.
pub(super) async fn page(
    state: AppState,
    p: openlens_meta::Project,
    f: openlens_engine::Filters,
    by: Option<String>,
) -> Response {
    // Anything else is no split.
    let by = By::parse(by.as_deref()).name();
    let mut own = vec![("view", "lifecycle")];
    own.extend(by.map(|by| ("by", by)));
    let shell = waiting(
        &p,
        "Acquisition",
        "Counting every step…",
        &bar_of(&f, "/acquisition", &own),
    );
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, content(state, p, f, by)).await
}

/// The page, computed now.
async fn content(
    state: AppState,
    p: openlens_meta::Project,
    f: openlens_engine::Filters,
    by: Option<&'static str>,
) -> Response {
    let map = crate::load_map(&state, &p.id).await;
    let input = cmd::LifecycleInput {
        project: p.id.clone(),
        filters: openlens_engine::Filters {
            window: Window::Whole { days: DAYS },
            ..f.clone()
        },
        by: by.map(str::to_owned),
    };
    let caller = Caller::default();
    let (b, l, home) = tokio::join!(
        filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        cmd::GetLifecycle::run(&state, &caller, input),
        // The visitors of Home, below the steps (#1317).
        crate::boards::aside_from_home(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v)))
    );
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    match (b, l) {
        (Ok(b), Ok(l)) => {
            let average = crate::population::current_words().is_some();
            html_page(
                StatusCode::OK,
                openlens_ui::lifecycle(&info, &b, &f, &l, average, &home),
            )
        }
        (Err(e), _) => cant_show(&e.to_string()),
        (_, Err(e)) => cant_show(&e.to_string()),
    }
}
