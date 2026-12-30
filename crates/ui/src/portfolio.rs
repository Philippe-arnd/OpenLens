//! The portfolio (#717, D-118): one row per project the reader may see, by
//! the priority the author of a finding gave, then by activity. Each row
//! shows the board's Outcomes in compact form, the newest production
//! release and its finding, goals missed, open incidents, the first open
//! finding and when the app was last analysed (#1148, D-212), and how
//! people feel when the app asks (#1120). A project whose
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

/// How people feel (#1120): the net score with its range and its answers;
/// a dash when the app never asked.
fn felt(m: Option<&MoodScore>) -> Markup {
    html! {
        @match m {
            Some(MoodScore { net: Some(n), answers, .. }) => {
                (show(n.score)) br; span.muted.small { (show(n.low)) " to " (show(n.high)) ", " (answers) " answer" @if *answers != 1 { "s" } }
            }
            Some(_) => { span.muted { "—" } br; span.muted.small { "No answer" } }
            None => span.muted { "—" },
        }
    }
}

fn release(pid: &str, r: Option<&ReleaseLine>) -> Markup {
    let Some(r) = r else {
        return html! { span.muted { "—" } };
    };
    html! {
        @if let Some(name) = &r.release { a href={ "/p/" (pid) "/releases?env=production" } { code { (name) } } " " }
        (crate::release_verdict::conclusion_tag(&r.verdict))
        @if let Some(why) = &r.reason { br; span.muted.small { (why) } }
    }
}

fn goals(pid: &str, r: &Row) -> Markup {
    html! {
        @if r.goals_unavailable.is_some() {
            span.muted { "The goals could not be read now" }
        } @else if r.goals_missed == 0 {
            span.muted { "None missed" }
        } @else {
            a href={ "/p/" (pid) "/goals" } {
                span.tag.tone-bad { (icon("alert")) (r.goals_missed) " missed" } " "
            }
            @if let Some((line, status)) = &r.worst_goal { br; span.muted.small { (line) " (" (status) ")" } }
        }
    }
}

/// The first open finding, in its author's words, how many more there are,
/// and when the app was last analysed.
fn finding(r: &Row) -> Markup {
    let unread = r.findings_unavailable.is_some();
    html! {
        @if let Some(f) = &r.finding {
            a href={ "/p/" (url_enc(&r.project)) "/actions#find-h" } { (f.headline()) }
            @if !f.latest.said.reason.is_empty() { br; (f.latest.said.reason) }
            br; span.muted.small { (crate::analysed::when(f)) }
            @if r.open_findings > 1 { br; span.muted.small { (r.open_findings - 1) " more open" } }
            br;
        }
        span.muted.small { (crate::analysed::last(r.last_analysis.as_ref(), unread)) }
    }
}

fn row(r: &Row) -> Markup {
    let pid = r.project.as_str();
    html! {
        tr {
            th scope="row" {
                a href=(r.board_url) { (r.name) }
                @if let Some(s) = r.board_age_secs { br; span.muted.small { "Numbers from " (age(s)) } }
                @if let (Some(_), Some(why)) = (&r.outcomes, r.board_failed) {
                    br; span.muted.small { "Not computed again: " (why.words()) }
                }
            }
            @match &r.outcomes {
                Some(o) => {
                    @let a_day = o.population.as_ref().map(|p| html! { br; span.muted.small title=(p.note) { "a day" } });
                    td.num { (compact(o.reach)) @if let Some(d) = &a_day { (d) } }
                    td.num {
                        (compact(o.visitors))
                        @if let Some(d) = &a_day { (d) }
                        @if let Some(s) = r.visitors_age_secs { br; span.muted.small { (age(s)) } }
                    }
                    td.num { (rate(o.value.map(|v| html! { (pct(v)) }), o.not_enough_data.as_deref())) }
                    td.num { (share(o.retention)) }
                    td.num { (rate(o.quality.map(|v| html! { (pct(v)) }), o.not_enough_data.as_deref())) }
                    td.num { @match o.speed_ms { Some(ms) => { (format!("{:.1}", ms / 1000.0)) " s" }, None => span.muted { "—" } } }
                    td.num { (felt(o.mood.as_ref())) }
                }
                None => {
                    td colspan="7" {
                        @if let Some(why) = r.board_failed {
                            span.tag { (icon("alert")) "Not computed" }
                            " "
                            span.muted.small {
                                "Its numbers could not be computed in full: " (why.words()) ". Open it to try now."
                            }
                        } @else {
                            span.tag { (icon("clock")) "Computing" }
                            " "
                            span.muted.small {
                                "Its numbers are not ready yet"
                                @if let Some(s) = r.last_compute_secs { " (about " (s) " s last time)" }
                                ". Open it to see it now."
                            }
                        }
                    }
                }
            }
            td.small { (release(pid, r.latest_release.as_ref())) }
            td.small { (goals(pid, r)) }
            td.num {
                @if r.open_incidents == 0 { span.muted { "0" } }
                @else { a href={ "/p/" (pid) "/uptime" } { span.tag.tone-bad { (r.open_incidents) " open" } } }
            }
            td.small { (finding(r)) }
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
                p.muted { "Every project you can open, by the priority given to its findings, then the busiest first. Findings are what you or your agent concluded: a project without one was not analysed, which says nothing about how it does. The numbers are those of each Home as last computed; nothing is computed for this page. Reach, value, quality, speed and how people feel cover the last 7 days, whatever the period of Home, so a deploy does not empty them; reach and all visitors marked \"a day\" are the average of their days, for an app that measures some users anonymously; all visitors (logged in or not) cover the last 30 days; retention is the churn of the Churn page." }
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
                        Col::Num("Incidents"), Col::Shown("Findings"),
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
            visitors_age_secs: None,
            last_compute_secs: Some(3),
            board_failed: None,
            outcomes: kept.then(|| Outcomes {
                reach: 42,
                ..Outcomes::default()
            }),
            latest_release: None,
            goals_missed: 0,
            worst_goal: None,
            goals_unavailable: None,
            open_incidents: 0,
            finding: None,
            open_findings: 0,
            last_analysis: None,
            findings_unavailable: None,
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

    /// D-313: a board that failed is not "computing", and one kept from
    /// before says why it is not newer.
    #[test]
    fn a_board_that_failed_says_why() {
        let why = openlens_engine::UnreadReason::TimeLimit;
        let page = |kept: bool, board_failed| {
            let shop = Row {
                board_failed,
                ..r("shop", kept)
            };
            row(&shop).into_string()
        };
        assert!(page(false, None).contains("Computing"));
        let none = page(false, Some(why));
        assert!(none.contains(why.words()) && !none.contains("Computing"));
        let old = page(true, Some(why));
        assert!(old.contains(why.words()) && old.contains("42"), "{old}");
        assert!(!page(true, None).contains(why.words()));
    }

    #[test]
    fn goals_that_could_not_be_read_are_not_none_missed() {
        let mut shop = r("shop", true);
        let page = |r: &Row| goals("shop", r).into_string();
        assert!(page(&shop).contains("None missed"));
        shop.goals_unavailable = Some("disk".into());
        let html = page(&shop);
        assert!(html.contains("could not be read") && !html.contains("None missed"));
    }

    #[test]
    fn how_people_feel_shows_its_range_and_how_many_answers_it_has() {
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
        assert!(html.contains(", 4 answers"), "{html}");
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
        assert!(!shop.contains("Computing") && shop.contains("Not analysed yet"));
    }

    /// D-266: visitors counted before the board say how long ago.
    #[test]
    fn a_row_dates_visitors_older_than_its_board() {
        let mut shop = r("shop", true);
        assert!(!row(&shop).into_string().contains("25 min ago"));
        shop.visitors_age_secs = Some(1_500);
        assert!(row(&shop).into_string().contains("25 min ago"));
    }

    /// #1148: the author's words and when, even while the board computes.
    #[test]
    fn a_row_gives_the_first_finding_in_its_author_s_words() {
        use openlens_engine::analysed::LastAnalysis;
        use openlens_engine::findings::Kind;
        let mut blog = r("blog", false);
        let mut f = crate::analysed::finding(Kind::Feature, "export", "painful");
        f.latest.said.reason = "<i>One</i> in three gives up.".into();
        blog.last_analysis = Some(LastAnalysis {
            at: f.latest.at.clone(),
            by: "claude".into(),
        });
        blog.finding = Some(f);
        blog.open_findings = 3;
        let html = portfolio(&Portfolio {
            projects: vec![blog],
        })
        .into_string();
        for said in [
            "Feature export: painful",
            "&lt;i&gt;One&lt;/i&gt; in three gives up.",
            "2 more open",
            "Last analysis: 27 Dec 2026, by claude",
        ] {
            assert!(html.contains(said), "{said}: {html}");
        }
    }
}
