//! The Forms page.

use super::*;

/// Forms (#232): which field makes people give up.
pub fn forms(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    list: &[openlens_engine::forms::FormStats],
) -> Markup {
    layout_in(
        "Forms",
        Some(p),
        context_bar(p.id, b, f, "/forms", false),
        html! {
            div.heading { div {
                h1 { "Forms" }
                p.muted { "Last 30 days, " strong { (f.environment) } ". A form starts when someone leaves one of its fields, and is abandoned when the session ends without sending it. Filled again after it was sent, it counts again. Field values are never sent; passwords and masked fields send nothing." }
            } }
            @if list.iter().any(|x| x.partial) { p.muted.small { "Counted on part of the sessions, each of them whole: there are more of them than one read returns. The shares hold better than the counts." } }
            @if list.is_empty() { (empty_state("edit", "No form filled yet: SDK builds from 2026-11-23 on send field events.", None)) }
            @for fm in list {
                // One table per form (#548): each field's funnel bar is the
                // share of the starts that reached it.
                (crate::tables::TableCard {
                    label: &fm.form,
                    head: html! {
                        h2 { (icon("task")) span.mono { (fm.form) } span.muted.small { " · " (fm.path) } }
                        p.form-sum {
                            strong { (compact(fm.starts)) } " started · " strong { (compact(fm.submits)) } " sent · "
                            strong { (pct(fm.abandonment())) } " abandoned"
                            @if fm.submits > 0 { " · " (duration(fm.median_secs)) " to fill (median)" }
                        }
                    },
                    cols: &[
                        crate::tables::Col::Shown("Field"), crate::tables::Col::Shown("Reached"),
                        crate::tables::Col::Num("Last before leaving"), crate::tables::Col::Num("Came back to it"),
                        crate::tables::Col::Num("Time spent"),
                    ],
                    body: html! { @for fl in &fm.fields {
                        @let left = fl.last_before_leaving as f64 / (fm.starts - fm.submits).max(1) as f64;
                        tr {
                            th scope="row" { span.mono { (fl.name) } }
                            td.funnel title={ "Reached " (compact(fl.sessions)) " times" } {
                                (crate::board::bar_with(fl.sessions as f64 / fm.starts.max(1) as f64, &pct((fl.sessions as f64 / fm.starts.max(1) as f64).min(1.0))))
                            }
                            td.num { (compact(fl.last_before_leaving)) " " span.muted { "(" (pct(left)) ")" } }
                            td.num { (compact(fl.revisited)) }
                            td.num { (duration(fl.median_ms as f64 / 1000.0)) }
                        }
                    } },
                    foot: html! {
                        @if let Some(s) = &fm.abandoned_session { p.small.pad { a href={ "/p/" (p.id) "/replays/" (url_enc(s)) } { (icon("play")) " Replay a session that gave up" } } }
                    },
                }
                .render())
            }
        },
    )
}
