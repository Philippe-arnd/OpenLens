//! The People screens (#550): Audience, Retention (#619), Churn,
//! Acquisition and Revenue,
//! built from the board's v2 parts (KPI tiles, bar cells, the lead card,
//! table cards and disclosures). Moved out of `audience.rs`, which keeps
//! Feature flow and Uptime.

use crate::board::{Kpi, barcell, kpi_tile};
use crate::*;

mod accounts;
mod acquisition;
mod audience;
mod churn;
mod churn_compare;
mod lifecycle;
mod moves;
mod quiet;
mod recurring;
mod retention;
mod revenue;
mod teams;
mod usage;
mod visitors;
pub use accounts::{AccountsView, accounts};
pub use acquisition::acquisition;
pub use audience::{AudienceAsk, AudienceView, Counted, audience};
pub use churn::*;
pub use lifecycle::lifecycle;
pub(crate) use lifecycle::stages;
pub use quiet::{HOLDOUT_FIELD, QUIET_DAYS};
pub use retention::*;
pub use revenue::{RevenueView, revenue};
pub use visitors::visitors;

#[cfg(test)]
mod acquisition_tests;
#[cfg(test)]
mod churn_tests;
#[cfg(test)]
mod quiet_tests;
#[cfg(test)]
mod revenue_tests;
#[cfg(test)]
mod tests;

/// Of the `n` days that start on `from`, those that `days` holds.
fn came_on(days: &[String], from: chrono::NaiveDate, n: i64) -> Vec<bool> {
    let mut came = vec![false; usize::try_from(n).unwrap_or(0)];
    for day in days
        .iter()
        .filter_map(|d| d.parse::<chrono::NaiveDate>().ok())
    {
        let at = usize::try_from((day - from).num_days()).ok();
        if let Some(c) = at.and_then(|i| came.get_mut(i)) {
            *c = true;
        }
    }
    came
}

/// A People page's head: its title and one line under it.
fn head(title: &str, line: Markup) -> Markup {
    html! {
        div.page-head { div { h1 { (title) } p { (line) } } }
    }
}

/// The key numbers of a page, as the board's tiles.
fn key_numbers(tiles: Markup) -> Markup {
    html! {
        section.key-numbers aria-labelledby="kpi-h" {
            h2.eyebrow id="kpi-h" { "Key numbers" }
            div.kpis { (tiles) }
        }
    }
}

/// A tile that leads nowhere else: the page is its detail.
fn plain_tile(label: &str, value: Markup, sub: String) -> Markup {
    kpi_tile(
        None,
        label,
        Kpi {
            value,
            graded: None,
            more: None,
            sub,
            moved: None,
        },
    )
}

/// Rows of (value, count) as bar cells, each the share of `of`, with the
/// count after it.
fn share_rows<'a>(rows: impl IntoIterator<Item = &'a (String, i64)>, of: f64) -> Markup {
    let of = of.max(1.0);
    bar_rows(rows.into_iter().map(|(v, n)| (v, *n, *n as f64 / of)))
}

/// Rows of (value, count, share).
fn bar_rows<'a>(rows: impl IntoIterator<Item = (&'a String, i64, f64)>) -> Markup {
    html! {
        div.scroll { table.share-bars { tbody { @for (v, n, share) in rows {
            tr {
                th scope="row" { (v) }
                td.bar { (barcell(share)) }
                td.num.muted { (compact(n)) }
            }
        } } } }
    }
}

/// A card: a title (`id` names it) and a body.
fn card(id: &str, title: &str, aside: Markup, body: Markup) -> Markup {
    html! {
        section.card.pad.stack aria-labelledby=(id) {
            div.section-head { h2 id=(id) { (title) } (aside) }
            (body)
        }
    }
}

/// An amount with its currency, rounded to the unit above 100.
pub fn money(v: f64, cur: &str) -> String {
    let n = if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
    };
    if cur == "?" { n } else { format!("{n} {cur}") }
}
