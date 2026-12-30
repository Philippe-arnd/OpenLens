//! The Accounts page (#1348).

use openlens_engine::accounts::{Keep, Sort};
use openlens_engine::commands::accounts::{List, ListInput, MAX_LIMIT};
use openlens_engine::use_shape::{Ask, Shape};

use super::*;

/// The page's own query. The numbers are texts: an empty field of the form
/// sets no limit.
#[derive(Deserialize, Default)]
struct Own {
    #[serde(default)]
    sort: Option<String>,
    #[serde(default)]
    idle_days: Option<String>,
    #[serde(default)]
    min_drop: Option<String>,
    #[serde(default)]
    all: Option<String>,
    #[serde(default)]
    account: Option<String>,
}

/// The number a field holds; none when it is empty.
fn number<T: std::str::FromStr>(field: Option<&str>, what: &str) -> Result<Option<T>, String> {
    match field.map(str::trim) {
        None | Some("") => Ok(None),
        Some(v) => v
            .parse()
            .map(Some)
            .map_err(|_| format!("{what} must be a number")),
    }
}

impl Own {
    fn keep(&self) -> Result<Keep, String> {
        let keep = Keep {
            idle_days: number(self.idle_days.as_deref(), "The days without activity")?,
            min_drop: number(self.min_drop.as_deref(), "The points")?,
        };
        keep.check()?;
        Ok(keep)
    }
}

/// `GET /p/{id}/accounts[?sort=][&idle_days=][&min_drop=][&all=1][&account=]`.
pub(crate) async fn accounts(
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
    let keep = match own.keep() {
        Ok(keep) => keep,
        Err(why) => return cant_show(&why),
    };
    let all = own.all.as_deref() == Some("1");
    // An unknown column of an old link: the usual order.
    let sort = own.sort.filter(|s| Sort::parse(s).is_some());
    let f = q.filters(&auth::tz_for(&state, &headers));
    let shell = waiting(
        &p,
        "Accounts",
        "Counting the accounts…",
        &bar_of(&f, "/accounts", &[]),
    );
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, async move {
        let map = crate::load_map(&state, &p.id).await;
        let input = ListInput {
            project: p.id.clone(),
            environment: Some(f.environment.clone()),
            sort,
            keep,
            limit: all.then_some(MAX_LIMIT),
        };
        let caller = Caller::default();
        let (b, list, growth) = tokio::join!(
            filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)),
            List::run(&state, &caller, input),
            growth(
                &state,
                &p.id,
                map.as_ref().map(|(m, v)| (m, *v)),
                &f.environment
            )
        );
        let b = match b {
            Ok(b) => b,
            Err(e) => return cant_show(&e.to_string()),
        };
        let list = block(&p.id, "accounts", list);
        let growth_unread = growth.is_err();
        let growth = block(&p.id, "growth of the accounts", growth).flatten();
        let info = openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        };
        html_page(
            StatusCode::OK,
            openlens_ui::accounts(
                &info,
                &b,
                &f,
                &openlens_ui::AccountsView {
                    list: list.as_ref(),
                    growth: growth.as_ref(),
                    growth_unread,
                    keep,
                    all,
                    open: own.account.as_deref(),
                },
            ),
        )
    })
    .await
}

/// Whether the app of `project` sends `account`.
///
/// # Errors
/// The people cannot be read: nobody knows.
pub(super) fn sends_accounts(
    meta: &openlens_meta::Meta,
    project: &str,
) -> openlens_engine::Result<bool> {
    let known = meta.account_plans(project);
    let known = known.map_err(|e| openlens_engine::EngineError::Unread(e.to_string()))?;
    Ok(!known.is_empty())
}

/// The accounts that came and left; none for an app that sends none.
async fn growth(
    state: &AppState,
    project: &str,
    map: Option<(&openlens_featuremap::FeatureMap, i64)>,
    environment: &str,
) -> openlens_engine::Result<Option<Shape>> {
    if !sends_accounts(&state.meta, project)? {
        return Ok(None);
    }
    let f = openlens_engine::Filters {
        environment: environment.to_owned(),
        ..Default::default()
    };
    let ask = Ask {
        period: None,
        feature: None,
        account: None,
        groups: false,
        accounts: true,
    };
    openlens_engine::use_shape::read(&state.query, project, map, &f, ask).await
}

/// Where an old link to the accounts of Audience, `?accounts_sort=`, leads
/// now, its filters kept; none for any other query.
pub(super) fn moved(project: &str, raw: &str) -> Option<String> {
    let mut pairs: Vec<(String, String)> = serde_urlencoded::from_str(raw).ok()?;
    let sort = pairs.iter_mut().find(|(k, _)| k == "accounts_sort")?;
    sort.0 = "sort".to_owned();
    let query = serde_urlencoded::to_string(&pairs).ok()?;
    Some(format!("/p/{project}/accounts?{query}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_that_cannot_be_read_are_not_an_app_without_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let meta = openlens_meta::Meta::open(&dir.path().join("meta.db")).unwrap();
        assert!(!sends_accounts(&meta, "p1").unwrap());
        meta.lose_table_for_tests("persons").unwrap();
        assert!(sends_accounts(&meta, "p1").is_err());
    }

    #[test]
    fn an_old_link_to_the_accounts_leads_to_their_page_with_its_filters() {
        assert_eq!(
            moved("p1", "env=staging&accounts_sort=change").unwrap(),
            "/p/p1/accounts?env=staging&sort=change"
        );
        assert!(moved("p1", "env=staging").is_none());
    }

    #[test]
    fn an_empty_limit_is_no_limit_and_a_word_is_refused() {
        let own = |days: &str| Own {
            idle_days: Some(days.to_owned()),
            ..Own::default()
        };
        assert_eq!(own(" ").keep().unwrap(), Keep::default());
        assert_eq!(own("14").keep().unwrap().idle_days, Some(14));
        assert!(own("soon").keep().is_err() && own("400").keep().is_err());
    }
}
