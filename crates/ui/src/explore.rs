//! Breakdowns and the SQL page.
//!
//! Moved out of `lib.rs` as is (#307).

use super::*;

/// The dimensions a breakdown can use, with their labels.
pub const BREAKDOWNS: &[(&str, &str)] = &[
    ("role", "Role"),
    ("plan", "Plan"),
    ("account", "Account"),
    ("environment", "Environment"),
    ("release", "Release"),
    ("page", "Page"),
    ("feature", "Feature"),
    ("country", "Country"),
    ("device", "Device"),
    ("browser", "Browser"),
    ("os", "OS"),
    ("channel", "Channel"),
];

/// Users, all visitors, sessions, tasks and errors broken down by one dimension (#222).
pub fn breakdown(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    by: &str,
    rows: &[openlens_engine::BreakdownRow],
) -> Markup {
    use crate::tables::Col;
    let label = BREAKDOWNS
        .iter()
        .find(|(k, _)| *k == by)
        .map_or(by, |(_, l)| l);
    let max = rows.iter().map(|r| r.users).max().unwrap_or(1).max(1) as f64;
    layout_in(
        "Breakdown",
        Some(p),
        context_bar(p.id, b, f, &format!("/breakdown?by={by}"), false),
        html! {
            div.heading { div {
                h1 { "Break down by " (label.to_lowercase()) }
                p.muted { "Last 30 days, " @if by == "environment" { "every environment" } @else { strong { (f.environment) } } ". Users are identified people; all visitors adds those not logged in. Role: the one each event was sent with." }
            } }
            nav.section-tabs aria-label="Dimension" {
                @for (k, l) in BREAKDOWNS {
                    a href=(filtered_href(p.id, "/breakdown", f, &[("by", k)])) aria-current=[(*k == by).then_some("page")] { (l) }
                }
            }
            @if rows.is_empty() {
                section.card.wide { p.muted { "No data in this window." } }
            } @else {
                (crate::tables::TableCard {
                    label: "Breakdown",
                    head: html! {},
                    cols: &[
                        Col::Shown(label), Col::Shown("Users"), Col::Num("All visitors"), Col::Num("Sessions"),
                        Col::Num("Uses"), Col::Num("Errors"), Col::Num("Events"),
                    ],
                    body: html! { @for r in rows {
                        tr {
                            th scope="row" { @match &r.value { Some(v) => span.mono { (v) }, None => span.muted { "(none)" } } }
                            td.users { (crate::board::bar_with(r.users as f64 / max, &compact(r.users))) }
                            td.num { (compact(r.all_visitors)) }
                            td.num { (compact(r.sessions)) }
                            td.num { (compact(r.tasks)) }
                            td.num { (compact(r.errors)) }
                            td.num.muted { (compact(r.events)) }
                        }
                    } },
                    foot: html! {},
                }
                .render())
            }
        },
    )
}

/// The page's own pairs and every current filter, for a link or for the
/// hidden fields of a form.
pub(crate) fn kept_pairs(f: &Filters, page: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut kv = kept_filters(f, Ctx::Team, page);
    if f.internal {
        kv.push(("internal".into(), "1".into()));
    }
    kv
}

/// A link to `path` (after `/p/{project}`) with the page's own pairs and
/// every current filter of the context bar, so switching a tab keeps them.
pub(crate) fn filtered_href(pid: &str, path: &str, f: &Filters, page: &[(&str, &str)]) -> String {
    let kv = kept_pairs(f, page);
    let q = kv
        .iter()
        .map(|(k, v)| format!("{}={}", url_enc(k), url_enc(v)))
        .collect::<Vec<_>>()
        .join("&");
    format!("/p/{pid}{path}?{q}")
}

/// Read-only SQL for admins (#222): the schema, a query box, the result
/// and a CSV download.
pub fn sql(
    p: &ProjectInfo<'_>,
    query: &str,
    res: Option<&openlens_query::QueryResult>,
    error: Option<&str>,
) -> Markup {
    let cols = [
        ("uuid", "text"),
        ("event", "text"),
        ("distinct_id", "text"),
        ("session_id", "text"),
        ("timestamp", "timestamp (UTC)"),
        ("received_at", "timestamp"),
        ("url", "text"),
        ("path", "text"),
        ("feature", "text"),
        ("role", "text"),
        ("account", "text"),
        ("plan", "text"),
        ("environment", "text"),
        ("release", "text"),
        ("flags", "JSON text"),
        ("properties", "JSON text"),
        ("date", "partition YYYY-MM-DD"),
        // Page views' audience facts (#951, D-152), NULL on other events.
        ("country", "text, page views"),
        ("device", "text, page views"),
        ("browser", "text, page views"),
        ("os", "text, page views"),
        ("lang", "text, page views"),
        ("screen_width", "integer, page views"),
        ("channel", "text, page views"),
    ];
    layout(
        "SQL",
        Some(p),
        html! {
            div.heading { div {
                h1 { "SQL" }
                p.muted { "Read-only, this project only, 10,000 rows and 15 s at most. Tables: " code { "events" } " (logins merged), " code { "raw_events" } ", " code { "persons" } "." }
            } }
            div.sql-layout {
                details.card.schema open {
                    summary { (icon("layers")) " events" }
                    ul.plain-list.small { @for (c, t) in cols { li { code { (c) } " " span.muted { (t) } } } }
                    p.muted.small { "Filter on " code { "date" } " first: it skips whole days of files." }
                    p.muted.small { "Another property: " code { "json_get_str(properties, '$utm_medium')" } "." }
                }
                div {
                    form.sqlbox method="post" action={ "/p/" (p.id) "/sql" } {
                        label for="sql" { "Query" }
                        textarea #sql name="sql" rows="6" required spellcheck="false" { (query) }
                        div.actions {
                            button type="submit" name="format" value="table" { "Run" }
                            button.soft type="submit" name="format" value="csv" { "Download CSV" }
                        }
                    }
                    @if let Some(e) = error { p.alert role="alert" { (e) } }
                    @if let Some(r) = res {
                        p.muted.small { (r.rows.len()) " rows" @if r.truncated { " · " strong { "cut at the limit" } } }
                        div.table-scroll { table.plain.sqlres {
                            thead { tr { @for c in &r.columns { th { (c) } } } }
                            tbody { @for row in &r.rows { tr { @for c in &r.columns {
                                td.mono.small { @match row.get(c) {
                                    None | Some(serde_json::Value::Null) => span.muted { "null" },
                                    Some(serde_json::Value::String(s)) => (s),
                                    Some(v) => (v.to_string()),
                                } }
                            } } } }
                        } }
                    }
                }
            }
        },
    )
}
