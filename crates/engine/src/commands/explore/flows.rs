//! `explore.flows`: how sessions move between features (#224), and the way to
//! a first success (#1440).

use serde::{Deserialize, Serialize};

use super::{project, unavailable};
use crate::commands::{Access, Caller, Command, Error, Host};
use crate::first_success::{FirstSuccess, first_success};
use crate::{Filters, Flow, FlowQuery, PagePeriod};

/// The input of `explore.flows`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FlowsInput {
    /// Project id.
    pub project: String,
    /// The board filters.
    pub filters: Filters,
    /// Start at the first use of this feature.
    #[serde(default)]
    pub from: Option<String>,
    /// `success`: only sessions that reached a success event.
    #[serde(default)]
    pub to: Option<String>,
    /// Leave `first_success` out, for a page that does not show it.
    #[serde(default)]
    pub flow_only: bool,
}

/// How sessions move between features, and how people get to a first success.
#[derive(Debug, Clone, Serialize)]
pub struct FlowReport {
    /// The steps, the links and the starts of the sessions of the period.
    #[serde(flatten)]
    pub flow: Flow,
    /// The days of the flow, 30 at most: it is read from the events.
    pub period: PagePeriod,
    /// The people who finished a feature for the first time, over 90 days
    /// whatever the period, and what they did just before.
    pub first_success: Option<FirstSuccess>,
    /// Why there is no `first_success`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_success_note: Option<String>,
}

/// The most days a flow reads: more is cut, and `period` says so.
const FLOW_DAYS: i64 = 30;

/// The flow query of `from` (blank: none) and `to` (`success` or not).
#[must_use]
pub fn flow_query(from: Option<&str>, to: Option<&str>) -> FlowQuery {
    FlowQuery {
        from: from.filter(|s| !s.trim().is_empty()).map(str::to_owned),
        to_success: to == Some("success"),
    }
}

/// `explore.flows`: how sessions move between features (#224), and the way
/// to a first success (#1440).
pub struct Flows;

impl Command for Flows {
    const NAME: &'static str = "explore.flows";
    const ACCESS: Access = Access::Read;
    type Input = FlowsInput;
    type Output = FlowReport;

    async fn run<H: Host>(host: &H, _: &Caller, input: FlowsInput) -> Result<FlowReport, Error> {
        let p = project(host, &input.project).await?;
        let fq = flow_query(input.from.as_deref(), input.to.as_deref());
        let map = host.feature_map(&p.id).await;
        let (q, f) = (host.query(), &input.filters);
        let period = f.period(q, &p.id, FLOW_DAYS).await.map_err(unavailable)?;
        let period = period.at_most(FLOW_DAYS);
        // The days of the period: those of UTC with anonymous users.
        let daily = q.daily(&p.id).await.map_err(|e| unavailable(e.into()))?;
        let on_days = f.on_days_of(daily);
        let first = async {
            let (map, version) = map.as_ref().filter(|_| !input.flow_only)?;
            Some(first_success(q, &p.id, (map, *version), f).await)
        };
        let (flow, first) = futures::join!(
            crate::flows(
                q,
                &p.id,
                map.as_ref().map(|(m, _)| m),
                (&on_days, &period),
                &fq
            ),
            first,
        );
        let (first_success, why) = match first {
            Some(Ok(Some(first))) => (Some(first), None),
            Some(Err(_)) => (None, Some("The way to a first success could not be read.")),
            Some(Ok(None)) | None => (None, Some("The feature map declares no success event.")),
        };
        Ok(FlowReport {
            flow: flow.map_err(unavailable)?,
            period,
            first_success,
            first_success_note: why.filter(|_| !input.flow_only).map(str::to_owned),
        })
    }
}
