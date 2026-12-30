//! Errors › Dependencies (#630, D-090): the external hosts the backend
//! calls, from `dependencies.list`: calls, share of failed calls, p95, and
//! the release before's value next to it (#1145). The most called first. Only hosts: the engine never
//! reads back a path or a query. Without client stats, how to send them.

use openlens_engine::commands::dependencies::{Dependencies, Dependency};
use openlens_engine::commands::routes::Routes;

use super::*;
use crate::routes_page::{ms, with_before};
use crate::tables::Col;

/// What the Errors page shows besides its error groups: the period they
/// were read over, the routes' line and the outgoing dependencies, each
/// absent when it could not be read.
#[derive(Clone, Copy)]
pub struct ErrorsBackend<'a> {
    /// The period of the groups and of the failed requests (D-373).
    pub period: &'a openlens_engine::PagePeriod,
    /// `routes.list`.
    pub routes: Option<&'a Routes>,
    /// `dependencies.list`.
    pub dependencies: Option<&'a Dependencies>,
    /// The browser's failed requests, the interrupted ones apart (#971).
    pub failed: Option<&'a openlens_engine::FailedRequests>,
    /// What could not be read, in words: the page says it.
    pub unread: &'a [&'a str],
}

fn row(x: &Dependency, previous: Option<&str>) -> Markup {
    let c = x.change.as_ref();
    html! {
        tr {
            th scope="row" { code { (x.stat.host) } }
            td.num { (compact(x.stat.calls)) }
            td.num {
                (with_before(pct(x.error_rate), c.map(|c| pct(c.previous_error_rate)), previous))
                @if x.stat.no_response > 0 {
                    br; span.muted.small { (compact(x.stat.no_response)) " without a response" }
                }
            }
            td.num { (with_before(ms(x.p95_ms), c.map(|c| ms(c.previous_p95_ms)), previous)) }
        }
    }
}

/// The empty state: one line, the how folded (it is the same every visit
/// until the backend sends them).
fn empty() -> Markup {
    html! {
        details.card.empty-fold aria-labelledby="no-deps" {
            summary { h2 id="no-deps" { "No outgoing calls yet" } span.muted.small { "How to send them" } }
            p {
                "This table lists the external services your backend calls, by host: how many calls, the share that failed "
                "(a 5xx or no response) and their p95. Call " code { "ol.captureOutgoing()" } " once at start-up with "
                code { "@openlens-obs/node" } ", or export OpenTelemetry's " code { "http.client.request.duration" }
                " over OTLP to " code { "/v1/metrics" } ". Only the host is kept, never the path or the query."
            }
        }
    }
}

/// The Dependencies table of the Errors page.
pub(crate) fn dependencies(d: &Dependencies) -> Markup {
    let previous = d.previous_release.as_deref();
    if d.hosts.is_empty() {
        return empty();
    }
    html! {
        (crate::tables::TableCard {
            label: "Dependencies",
            head: html! {
                h2 { "Dependencies" }
                span.muted.small { "Outgoing calls by host, " (d.environment) ", last " (d.days) " days" }
            },
            cols: &[Col::Shown("Host"), Col::Num("Calls"), Col::Num("Failed"), Col::Num("p95")],
            body: html! { @for x in &d.hosts { (row(x, previous)) } },
            foot: html! { div.pager { span {
                (d.hosts.len()) " " (if d.hosts.len() == 1 { "host" } else { "hosts" })
                " · most called first"
            } } },
        }
        .render())
    }
}
