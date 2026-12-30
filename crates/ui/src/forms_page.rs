//! The Forms page (#232, #1394): one card per form, its fields in the order
//! people meet them, and the one where the most fills stop.

use super::*;
use crate::draw::Tone;
use crate::list_cells::{Column, and_list, bar_cell, cell, count_of, days_line, names, said_cell};
use crate::rows::line_title;
use openlens_engine::forms::{FieldStats, FormStats};

/// The most a field loses in `form`, and the fields that lose it: none when
/// nobody gave up.
fn loses_most(form: &FormStats) -> (i64, Vec<&FieldStats>) {
    let most = form.fields.iter().map(|x| x.last_before_leaving).max();
    let most = most.unwrap_or_default();
    let mut at: Vec<&FieldStats> = form
        .fields
        .iter()
        .filter(|x| most > 0 && x.last_before_leaving == most)
        .collect();
    at.sort_by_key(|x| x.position);
    (most, at)
}

/// Forms: which field makes people give up. Everything is counted per fill
/// (D-279), so nothing here says "people".
pub fn forms(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    days: &Days,
    list: &[FormStats],
) -> Markup {
    let count = count_of(list.len() as i64, "form", "forms");
    layout_in(
        "Forms",
        Some(p),
        context_bar(p.id, b, f, "/forms", true),
        html! {
            (page_head(&PageHead {
                title: "Forms",
                about: Some(html! { "A form starts when someone leaves one of its fields. It is given up when the session ends without sending it. Filled again after it was sent, it counts again. What people type is never read, and passwords and masked fields send nothing." }),
                line: html! {
                    @if !list.is_empty() { (count) ", " }
                    (days_line(|f| crate::explore::filtered_href(p.id, "/forms", f, &[]), f, days))
                },
                actions: html! {},
            }))
            @if list.iter().any(|x| x.partial) { p.muted.small { "Counted on part of the sessions, each of them whole: there are more of them than one read returns. The shares hold better than the counts." } }
            @if list.is_empty() { (empty_state("edit", "No form filled in this period. SDK builds from 2026-11-23 on send field events.", None)) }
            @for (i, form) in list.iter().enumerate() { (form_card(p.id, i, form)) }
        },
    )
}

const REACHED: Column<'static> = ("Reached by", true);
const GAVE_UP: Column<'static> = ("Gave up here", false);
const CAME_BACK: Column<'static> = ("Came back to it", false);

fn form_card(pid: &str, i: usize, form: &FormStats) -> Markup {
    let (most, worst) = loses_most(form);
    let mut fields: Vec<&FieldStats> = form.fields.iter().collect();
    fields.sort_by_key(|x| x.position);
    let gave_up = (form.starts - form.submits).max(0);
    let named: Vec<Markup> = worst
        .iter()
        .map(|x| html! { strong { (x.name) } })
        .collect();
    let reached = |n: i64| {
        let share = (n as f64 / form.starts.max(1) as f64).min(1.0);
        bar_cell(REACHED.0, &pct(share), share, Tone::Use)
    };
    html! {
        section.card aria-label=(form.form) {
            div.title-row {
                h2 { (form.form) }
                (crate::glossary::bubble(&format!("form-{i}"), &form.form, html! {
                    "On the page " code { (form.path) } "."
                    @if form.submits > 0 { " Half of those sent took under " (duration(form.median_secs)) "." }
                }))
            }
            (list_sentence(html! {
                (compact(form.starts)) " started, " (compact(form.submits)) " sent. "
                @if !worst.is_empty() {
                    (and_list(&named))
                    @if worst.len() == 1 { " loses the most: " } @else { " lose the most: " }
                    (compact(most)) " of the " (compact(gave_up)) " that gave up"
                    @if worst.len() > 1 { ", each" }
                    "."
                }
            }))
            (names("Field", &[REACHED, GAVE_UP, CAME_BACK]))
            @for x in &fields {
                @let lost = worst.iter().any(|w| w.name == x.name);
                div.lline { div.ll-row {
                    (line_title(&x.name, &format!("{} to fill", duration(x.median_ms as f64 / 1000.0))))
                    (reached(x.sessions))
                    (cell(GAVE_UP, html! {
                        @if lost { span.num.tone-text.tone-lost { (compact(x.last_before_leaving)) } }
                        @else { span.num { (compact(x.last_before_leaving)) } }
                    }))
                    (cell(CAME_BACK, html! { span.num { (compact(x.revisited)) } }))
                } }
            }
            div.lline { div.ll-row {
                (line_title("Sent", ""))
                (reached(form.submits))
                (said_cell(GAVE_UP, html! { (compact(form.submits)) " of " (compact(form.starts)) }))
                span.ll-cell {}
            } }
            @if let Some(s) = &form.abandoned_session {
                p.show-more { a.btn href={ "/p/" (pid) "/replays/" (url_enc(s)) } { (icon("play")) "Watch one that gave up" } }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(lost: &[(&str, i64)]) -> FormStats {
        let fields = lost.iter().enumerate();
        FormStats {
            form: "signup".into(),
            path: "/signup".into(),
            starts: 10,
            submits: 10 - lost.iter().map(|(_, n)| n).sum::<i64>(),
            // The engine gives the most abandoned first.
            fields: fields
                .rev()
                .map(|(i, (name, n))| FieldStats {
                    name: (*name).into(),
                    sessions: 10 - i as i64,
                    last_before_leaving: *n,
                    position: i + 1,
                    ..FieldStats::default()
                })
                .collect(),
            ..FormStats::default()
        }
    }

    fn card(lost: &[(&str, i64)]) -> String {
        form_card("p1", 0, &form(lost)).into_string()
    }

    #[test]
    fn the_fields_are_in_the_order_of_the_form() {
        let html = card(&[("email", 1), ("phone", 4), ("city", 0)]);
        let row = |name: &str| html.find(&format!(">{name}</strong> <span")).unwrap();
        assert!(row("email") < row("phone") && row("phone") < row("city"));
        assert!(row("city") < html.find(">Sent<").unwrap(), "{html}");
        assert!(html.contains("<strong>phone</strong> loses the most: 4 of the 5 that gave up"));
        assert_eq!(html.matches("tone-lost").count(), 1, "{html}");
    }

    /// Two fields that lose the same are both named and marked; a form that
    /// loses nothing marks none.
    #[test]
    fn equal_losses_are_both_named_and_no_loss_is_not_coloured() {
        let html = card(&[("email", 2), ("phone", 2)]);
        assert!(
            html.contains("<strong>email</strong> and <strong>phone</strong> lose the most: 2 of the 4 that gave up, each"),
            "{html}"
        );
        assert_eq!(html.matches("tone-lost").count(), 2);
        let none = card(&[("email", 0), ("phone", 0)]);
        assert!(!none.contains("tone-lost") && !none.contains("the most"));
    }

    /// Fills are counted, and one person may fill a form twice.
    #[test]
    fn the_card_never_counts_people() {
        let html = card(&[("email", 1), ("phone", 4)]);
        assert!(
            !html.contains("people") && !html.contains("person"),
            "{html}"
        );
    }
}
