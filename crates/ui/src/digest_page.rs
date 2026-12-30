//! The weekly digest, as a page and as an email.

use super::*;

/// A week's change as the board's delta (#551): an icon and the signed
/// change. Counts have no range, so an arrow and no colour (D-253).
fn digest_delta(change: Option<f64>) -> Markup {
    match change {
        None => html! { span.delta.flat title="nothing last week to compare with" { "—" } },
        Some(c) => {
            let (glyph, text) = if c.abs() < 0.005 {
                ("right", "same".to_owned())
            } else {
                (
                    if c > 0.0 { "up" } else { "down" },
                    format!("{:+.0}%", c * 100.0).replacen('-', "−", 1),
                )
            };
            html! { span.delta.flat { (icon(glyph)) (text) } }
        }
    }
}

/// One read-only KPI tile of the digest: this week, and the change
/// against last week.
fn digest_tile(label: &str, now: i64, before: i64, change: Option<f64>) -> Markup {
    html! {
        div.kpi-slot {
            div.card.kpi {
                div.kpi-head { span { (label) } }
                div.kpi-mid { div.kpi-value { (compact(now)) } }
                div.kpi-foot { (digest_delta(change)) span { "vs " (compact(before)) " last week" } }
            }
        }
    }
}

/// One completed task's row of the digest page. A map push inside the
/// two weeks (#1001) puts its note under the label; an added feature has
/// no change to show.
fn task_row(
    key: &str,
    x: &openlens_engine::Delta,
    map: Option<&openlens_engine::MapStatus>,
) -> Markup {
    let note = match map {
        Some(openlens_engine::MapStatus::Added { .. }) => Some("new in the map".to_owned()),
        Some(openlens_engine::MapStatus::Changed { on }) => Some(format!("map changed on {on}")),
        None => None,
    };
    let added = matches!(map, Some(openlens_engine::MapStatus::Added { .. }));
    html! {
        tr {
            th scope="row" {
                "Completed: " (key)
                @if let Some(n) = &note { br; span.small.muted { (n) } }
            }
            td.num { strong { (compact(x.now)) } }
            td.num.muted { (compact(x.before)) }
            td.num {
                @if added {
                    span.delta.flat title="not in the map last week" { "—" }
                } @else {
                    (digest_delta(x.change()))
                }
            }
        }
    }
}

/// The weekly digest page (#551): the board's parts, read-only. The week
/// in a few sentences (#1064), the key numbers as tiles, completed tasks
/// as a table, the findings of the week and when the app was last analysed
/// (#1148), the releases, the targets missed, the frictions, the Web
/// Vitals, the accounts, the feedback and the goals.
pub fn digest(p: &ProjectInfo<'_>, d: &openlens_engine::Digest, mailed: bool) -> Markup {
    layout(
        "Weekly digest",
        Some(p),
        html! {
            div.board.digest {
                div.page-head { div {
                    h1 { "This week vs last" }
                    p { "Last 7 days against the 7 before, production. "
                        @if mailed { "Emailed every Monday." } @else { "Set OPENLENS_SMTP_URL and OPENLENS_DIGEST_TO to receive it by email every Monday." } }
                    @if let Some(c) = &d.map_change {
                        p.muted { "Feature map updated on " (c.on) " ("
                            @if let Some(f) = c.from { "v" (f) } @else { "no map" }
                            " → v" (c.to) "): trends of the changed features are not comparable." }
                    }
                    @if let Some(p) = &d.population { (crate::population_note(&p.note)) }
                } }
                (crate::digest_story::decisions(p.id, d))
                (crate::digest_story::story(d))
                section.kpis aria-label="Key numbers" {
                    @let a_day = if d.population.is_some() { " a day" } else { "" };
                    @for (label, x) in [("Active people", &d.users), ("All visitors", &d.visitors)] {
                        (digest_tile(&format!("{label}{a_day}"), x.now, x.before, x.change()))
                    }
                    @for (label, x) in [("Sessions", &d.sessions), ("Errors", &d.errors)] {
                        (digest_tile(label, x.now, x.before, x.change()))
                    }
                }
                @if !d.tasks.is_empty() {
                    (crate::features::table_card(
                        "Completed tasks",
                        html! { h2 { (icon("task")) "Completed tasks" } },
                        html! { th scope="col" { span.sr-only { "Metric" } } (th_num("This week")) (th_num("Last week")) (th_num("Change")) },
                        html! { @for (k, t) in &d.tasks { (task_row(k, t, d.map_status.get(k))) } },
                        html! {},
                    ))
                }
                (crate::digest_story::findings(d))
                @if !d.releases.is_empty() {
                    (crate::features::table_card(
                        "Releases this week",
                        html! { h2 { (icon("release")) "Releases this week" } },
                        html! { th scope="col" { "Release" } th scope="col" { "Finding" } },
                        html! { @for (name, line) in &d.releases { tr { th scope="row" { code { (name) } } td { (line) } } } },
                        html! {},
                    ))
                }
                (crate::digest_story::parts(p.id, d))
                @if d.goals_unread {
                    section.card.pad {
                        h2 { (icon("star")) "Goals" }
                        p.muted { "The goals could not be read now." }
                    }
                }
                @if !d.goals.is_empty() {
                    section.card.pad {
                        h2 { (icon("star")) "Goals" }
                        ul.plain-list {
                            @for o in &d.objectives_missed { li { span.tag.tone-bad { (icon("alert")) "objective missed" } " " (o) } }
                            @for (line, st) in &d.goals { li { (line) " — " strong { (st) } } }
                        }
                    }
                }
            }
        },
    )
}
