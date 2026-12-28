//! `searches.list` (#1104, D-220): the searches that found nothing and
//! the help people asked for, by page and feature. The texts searched go
//! only to a caller allowed to read personal text ([`Caller::detail`]: an
//! admin or the automation token), as for `feedback.list`. The rules are
//! in [`crate::searches`].

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host, input};
use crate::searches::{self, DEFAULT_DAYS, LATEST, MAX_DAYS, MAX_LATEST, Searches};

/// The input of `searches.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// One feature key of the map; none: every page.
    #[serde(default)]
    pub feature: Option<String>,
    /// Days of the period, 1 to 90 (30 when absent).
    #[serde(default)]
    pub days: Option<i64>,
    /// Environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
    /// Texts listed, 1 to 200 (20 when absent).
    #[serde(default)]
    pub limit: Option<i64>,
}

/// `searches.list`: searches with no result and help asked for.
pub struct List;

impl Command for List {
    const NAME: &'static str = "searches.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Searches;

    async fn run<H: Host>(host: &H, caller: &Caller, input: ListInput) -> Result<Searches, Error> {
        let ask = searches::Ask {
            days: input::bounded("days", input.days, DEFAULT_DAYS, MAX_DAYS)?,
            limit: input::bounded("limit", input.limit, LATEST, MAX_LATEST)?,
            texts: caller.detail,
        };
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        let feature = input::feature(map.as_ref(), input.feature.as_deref());
        let f = crate::Filters {
            environment: input::environment(input.environment.as_deref()),
            ..crate::Filters::default()
        };
        searches::searches(
            host.query(),
            &p.id,
            map.as_ref(),
            &f,
            feature.as_deref(),
            &ask,
        )
        .await
        .map_err(input::unreadable)
    }
}
