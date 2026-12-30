//! `events.summary` (#1402): how many events the filters of the Events page
//! keep, day by day and since the latest release. `GET
//! /api/projects/{id}/events/summary`, `openlens-cli events-summary` and the
//! MCP `events_summary` tool run it. The rules are in
//! [`crate::events_summary`].

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::events_summary::{EventsSummary, events_summary};
use crate::{EngineError, EventQuery, Filters};

/// The input of `events.summary`: the filters of the event list.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SummaryInput {
    /// Project id.
    pub project: String,
    /// The board filters; the defaults (production, UTC days) when absent.
    #[serde(default)]
    pub filters: Filters,
    /// The last days read, 1 to 90; when absent, the period of `filters`,
    /// else 30 days.
    #[serde(default)]
    pub days: Option<i64>,
    /// One event name.
    #[serde(default)]
    pub event: Option<String>,
    /// A family of [`crate::FAMILIES`].
    #[serde(default)]
    pub family: Option<String>,
    /// One user (`distinct_id`).
    #[serde(default)]
    pub person: Option<String>,
    /// Text the page's address contains.
    #[serde(default)]
    pub path: Option<String>,
    /// The browser of the session, as its page views name it.
    #[serde(default)]
    pub browser: Option<String>,
    /// A part of the name of an event, of the id of a user or of the page's
    /// address, in capitals or not.
    #[serde(default)]
    pub search: Option<String>,
}

/// `events.summary`: the total, the days and what came since the release.
pub struct Summary;

impl Command for Summary {
    const NAME: &'static str = "events.summary";
    const ACCESS: Access = Access::Read;
    type Input = SummaryInput;
    type Output = EventsSummary;

    async fn run<H: Host>(
        host: &H,
        _caller: &Caller,
        input: SummaryInput,
    ) -> Result<EventsSummary, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let (f, period) = super::days::period(host, &p.id, input.filters, input.days).await?;
        let given = |v: Option<String>| v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        let eq = EventQuery {
            event: given(input.event),
            family: given(input.family),
            person: given(input.person),
            path: given(input.path),
            browser: given(input.browser),
            search: given(input.search),
            ..EventQuery::default()
        };
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        events_summary(host.query(), &p.id, &f, map.as_ref(), &eq, period)
            .await
            .map_err(|e| match e {
                EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
                _ => Error::Unavailable(e.to_string()),
            })
    }
}
