//! The portfolio (#717, D-118): one row per project the reader may see,
//! the ones that need attention first. Each row shows the board's
//! Outcomes in compact form, the newest production release and its
//! verdict, goals at risk or off track, open incidents and the top
//! insight card, read from the board as last computed, and how people
//! feel when the app asks (#1120). A project whose
//! board is not kept yet says *computing* (with the last compute time,
//! D-073) instead of numbers.

use openlens_engine::commands::portfolio::{Portfolio, ReleaseLine, Row};
use openlens_engine::mood_score::{MoodScore, show};

use crate::tables::{Col, TableCard};
use crate::*;

/// How old a board is, in words.
fn age(secs: u64) -> String {
    match secs {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", secs / 60),
        _ => format!("{} h ago", secs / 3600),
    }
}

/// A share, or a dash when there is nothing to count.
fn share(v: Option<f64>) -> Markup {
    html! { @match v { Some(v) => (pct(v)), None => span.muted { "—" } } }
}

/// A rate per session, or a dash with why when the 7 days hold too few
/// sessions for one (#953).
fn rate(v: Option<Markup>, why: Option<&str>) -> Markup {
    html! {
        @match (v, why) {
            (Some(v), _) => (v),
            (None, Some(why)) => { span.muted { "—" } br; span.muted.small { (why) } }
            (None, None) => span.muted { "—" },
        }
    }
}

/// How people feel (#1120): the net score with its range, or how many
/// answers it has; a dash when the app never asked.
fn felt(m: Option<&MoodScore>) -> Markup {
    html! {
        @match m {
            Some(MoodScore { net: Some(n), .. }) => {
                (show(n.score)) br; span.muted.small { (show(n.low)) " to " (show(n.high)) }
            }
            Some(m) => {
                span.muted { "—" } br; span.muted.small { (m.answers) " of " (m.needed) " answers" }
            }
            None => span.muted { "—" },
        }
    }
}

/// A verdict's tag classes and icon, as on the Releases page.
fn verdict_look(verdict: &str) -> (&'static str, Option<&'static str>) {
    match verdict {
        "healthy" => ("tag tone-good", Some("task")),
        "regressed" => ("tag tone-bad", Some("down")),
        "regressed_low_confidence" => ("tag tone-warn", Some("down")),
        _ => ("tag", None),
    }
}

fn release(pid: &str, r: Option<&ReleaseLine>) -> Markup {
    let Some(r) = r else {
        return html! { span.muted { "—" } };
    };
    let (class, glyph) = verdict_look(&r.verdict);
    html! {
        @if let Some(name) = &r.release { a href={ "/p/" (pid) "/releases?env=production" } { code { (name) } } " " }
        span class=(class) { @if let Some(g) = glyph { (icon(g)) } (r.verdict.replace('_', " ")) }
        @if let Some(why) = &r.reason { br; span.muted.small { (why) } }
    }
}

fn goals(pid: &str, r: &Row) -> Markup {
    html! {
        @if r.goals_off_track + r.goals_at_risk == 0 {
            span.muted { "None at risk" }
        } @else {
            a href={ "/p/" (pid) "/goals" } {
                @if r.goals_off_track > 0 { span.tag.tone-bad { (icon("alert")) (r.goals_off_track) " off track" } " " }
                @if r.goals_at_risk > 0 { span.tag.tone-warn { (r.goals_at_risk) " at risk" } }
            }
            @if let Some((line, status)) = &r.worst_goal { br; span.muted.small { (line) " (" (status) ")" } }
        }
    }
}

fn row(r: &Row) -> Markup {
    let pid = r.project.as_str();
    html! {
        tr {
            th scope="row" {
                a href=(r.board_url) { (r.name) }
                @if let Some(s) = r.board_age_secs { br; span.muted.small { "Board " (age(s)) } }
            }
            @match &r.outcomes {
                Some(o) => {
                    td.num { (compact(o.reach)) }
                    td.num { (compact(o.visitors)) }
                    td.num { (rate(o.value.map(|v| html! { (pct(v)) }), o.not_enough_data.as_deref())) }
                    td.num { (share(o.retention)) }
                    td.num { (rate(o.quality.map(|v| html! { (pct(v)) }), o.not_enough_data.as_deref())) }
                    td.num { @match o.speed_ms { Some(ms) => { (format!("{:.1}", ms / 1000.0)) " s" }, None => span.muted { "—" } } }
                    td.num { (felt(o.mood.as_ref())) }
                }
                None => td colspan="7" {
                    span.tag { (icon("clock")) "Computing" }
                    " "
                    span.muted.small {
                        "Its board is not ready yet"
                        @if let Some(s) = r.last_compute_secs { " (about " (s) " s last time)" }
                        ". Open it to see it now."
                    }
                },
            }
            td.small { (release(pid, r.latest_release.as_ref())) }
            td.small { (goals(pid, r)) }
            td.num {
                @if r.open_incidents == 0 { span.muted { "0" } }
                @else { a href={ "/p/" (pid) "/uptime" } { span.tag.tone-bad { (r.open_incidents) " open" } } }
            }
            td.small {
                @match &r.top_insight {
                    Some(t) => a href=(r.board_url) { (t) },
                    None => span.muted { "—" },
                }
            }
        }
    }
}

/// The portfolio page.
pub fn portfolio(p: &Portfolio) -> Markup {
    layout(
        "Portfolio",
        None,
        html! {
            div.heading { div {
                h1 { "Portfolio" }
                p.muted { "Every project you can open, the ones that need you first: a regressed release, goals off track, open incidents, then the busiest. The numbers are each board's Outcomes as last computed; nothing is computed for this page. Reach, value, quality, speed and how people feel cover the last 7 days, whatever the board's window, so a deploy does not empty them; all visitors (logged in or not) cover the last 30 days; retention is the churn rate of the Churn page." }
            } }
            @if p.projects.is_empty() {
                section.card.empty { div {
                    h2 { "No project to show" }
                    p { "You do not have access to any project yet. Ask an admin." }
                } }
            } @else {
                (TableCard {
                    label: "Projects",
                    head: html! {},
                    cols: &[
                        Col::Shown("Project"), Col::Num("Reach"), Col::Num("All visitors (30 d)"), Col::Num("Value"), Col::Num("Retention"),
                        Col::Num("Quality"), Col::Num("Speed"), Col::Num("How people feel"), Col::Shown("Latest release"), Col::Shown("Goals"),
                        Col::Num("Incidents"), Col::Shown("Top action"),
                    ],
                    body: html! { @for r in &p.projects { (row(r)) } },
                    foot: html! {},
                }.render())
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::commands::portfolio::Outcomes;

    fn r(name: &str, kept: bool) -> Row {
        Row {
            project: name.into(),
            name: name.into(),
            board_url: format!("/p/{name}"),
            computing: !kept,
            board_age_secs: kept.then_some(120),
            last_compute_secs: Some(3),
            outcomes: kept.then(|| Outcomes {
                reach: 42,
                ..Outcomes::default()
            }),
            latest_release: None,
            goals_at_risk: 0,
            goals_off_track: 0,
            worst_goal: None,
            open_incidents: 0,
            top_insight: kept.then(|| "Exports keep people".to_owned()),
        }
    }

    #[test]
    fn too_few_sessions_say_why_instead_of_a_zero() {
        let mut quiet = r("quiet", true);
        quiet.outcomes = Some(Outcomes {
            reach: 1,
            sessions: 2,
            not_enough_data: Some("not enough data: 2 sessions in the last 7 days".into()),
            ..Outcomes::default()
        });
        let html = portfolio(&Portfolio {
            projects: vec![quiet],
        })
        .into_string();
        assert!(html.contains("not enough data: 2 sessions"), "{html}");
        assert!(!html.contains("0.00"), "no zero value is shown");
    }

    #[test]
    fn how_people_feel_shows_its_range_or_how_many_answers_it_has() {
        use openlens_engine::mood_score::Answers;
        let mut shop = r("shop", true);
        shop.outcomes = Some(Outcomes {
            reach: 42,
            mood: MoodScore::of(
                Answers {
                    levels: [2, 3, 7],
                    shown: 20,
                },
                Answers::default(),
            ),
            ..Outcomes::default()
        });
        let mut blog = r("blog", true);
        blog.outcomes = Some(Outcomes {
            reach: 3,
            mood: MoodScore::of(
                Answers {
                    levels: [1, 1, 2],
                    shown: 9,
                },
                Answers::default(),
            ),
            ..Outcomes::default()
        });
        let html = portfolio(&Portfolio {
            projects: vec![shop, blog, r("docs", true)],
        })
        .into_string();
        assert!(html.contains("How people feel"), "{html}");
        assert!(html.contains("+42"), "{html}");
        assert!(html.contains("4 of 10 answers"), "{html}");
    }

    #[test]
    fn a_project_without_a_kept_board_says_computing_instead_of_numbers() {
        let html = portfolio(&Portfolio {
            projects: vec![r("shop", true), r("blog", false)],
        })
        .into_string();
        let blog = &html[html.find("/p/blog").unwrap()..];
        assert!(blog.contains("Computing") && blog.contains("about 3 s"));
        let shop = &html[html.find("/p/shop").unwrap()..html.find("/p/blog").unwrap()];
        assert!(!shop.contains("Computing") && shop.contains("Exports keep people"));
    }
}
