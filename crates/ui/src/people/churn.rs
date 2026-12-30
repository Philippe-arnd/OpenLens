//! People › Churn (#247, #1352): the share of the people who left, day after
//! day, when they leave, what differs from those who stayed
//! ([`super::churn_compare`]), who is quiet now, and the rest, folded.

use std::collections::HashMap;

use openlens_engine::ChurnReport;
use openlens_engine::churn::{Daily, State};
use openlens_engine::commands::people::Beside;
use openlens_engine::goals::{GoalStanding, Standing};

use super::{card, plain_tile, titled};
use crate::bars::{Column, Part, columns};
use crate::board::{Kpi, kpi_tile};
use crate::draw::Tone;
use crate::measure::{Chart, Day, GoalLine, Release, big_chart};
use crate::*;

/// A flag made from the quiet users, and how its arms do (#269).
pub struct Audience {
    /// Flag key.
    pub flag: String,
    /// Switched on.
    pub enabled: bool,
    /// Listed users who get it.
    pub treated: i64,
    /// Of them, active in the last 7 days.
    pub treated_active: i64,
    /// Listed users held out (control).
    pub held: i64,
    /// Of them, active in the last 7 days.
    pub held_active: i64,
}

/// What the churn page shows besides the report (#269).
#[derive(Default)]
pub struct ChurnExtras {
    /// Admins export and make audiences.
    pub admin: bool,
    /// The map's cancel event, if declared.
    pub churn_event: Option<String>,
    /// Answers of surveys shown on it; none when they, or the surveys,
    /// could not be read.
    pub exit: Option<Vec<openlens_engine::surveys::SurveyResults>>,
    /// Flags made from the quiet users; none when they, or who was
    /// active, could not be read.
    pub audiences: Option<Vec<Audience>>,
    /// The names of the people listed.
    pub people: crate::PeopleNames,
    /// The goal on churn, and how the last day stands against it.
    pub goal: Option<GoalStanding>,
    /// The goals could not be read: there may be one.
    pub goal_unread: bool,
    /// The days and the account of the first quiet users, by id; none when
    /// they could not be read.
    pub beside: Option<HashMap<String, Beside>>,
    /// Why the flag that was just asked for was not made.
    pub flag_errors: FormErrors,
}

/// The card `title` while its numbers are being counted (D-390).
pub(super) fn being_counted(
    id: &str,
    title: &str,
    now: openlens_engine::churn::Counting,
    tz: &str,
) -> Markup {
    card(id, title, html! {}, counting(now, tz))
}

/// Why numbers of the long count are not there yet.
fn counting(now: openlens_engine::churn::Counting, tz: &str) -> Markup {
    html! { p.muted {
        "These numbers are being counted"
        @if let Some(since) = now.since {
            " since " (local_time(&since.format("%Y-%m-%d %H:%M:%S").to_string(), tz, false))
        }
        ". They cover 90 days, so this can take a few minutes. Reload the page to see them."
    } }
}

/// The last day that the numbers of the long count cover, in a sentence.
pub(super) fn counted_to(c: &ChurnReport) -> Markup {
    html! { @if let Some(day) = &c.counted_to { "Counted once a day, up to " (day) " (UTC)." } }
}

/// A secondary section, folded.
pub(super) fn disclose(title: &str, note: &str, body: Markup) -> Markup {
    html! {
        details.card.disclose {
            summary {
                h2 { (title) }
                @if !note.is_empty() { span.muted.small { (note) } }
                (icon("chev"))
            }
            div.body { (body) }
        }
    }
}

/// The daily churn rates, when they are there.
fn counted(c: &ChurnReport) -> Option<&Daily> {
    c.daily.as_ref().filter(|d| d.state == State::Counted)
}

/// Those who left, of those who were active at the start: on the last day
/// that the curve has, else now.
fn of_whom(c: &ChurnReport) -> (i64, i64) {
    match counted(c).and_then(|d| d.days.last()) {
        Some(day) => (day.churned, day.active_at_start),
        None => (c.churned_recent, c.active_at_start),
    }
}

/// Churn (#247, #1352): how many left day after day, when, what differs from
/// those who stayed, who is quiet now and who came back (#269).
pub fn churn(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    c: &ChurnReport,
    x: &ChurnExtras,
) -> Markup {
    let pid = p.id;
    let (left, of) = of_whom(c);
    layout_in(
        "Churn",
        Some(p),
        context_bar(p.id, b, f, "/churn", false),
        html! {
            (page_head(&PageHead {
                title: "Churn",
                about: Some(html! {
                    "A person has left after " (c.window) " days without activity. The feature map sets this delay (" code { "churn_after_days" } "): " a href={ "/p/" (pid) "/map" } { "open the map" } ". Only people who are logged in count."
                    @if let Some(s) = c.suggested.filter(|s| *s != c.window) {
                        " 9 gaps out of 10 between your users' active days last " strong { (s) " days" } " at most, over " (compact(c.suggested_from)) (if c.suggested_from == 1 { " gap" } else { " gaps" }) ". To follow them, set " code { "churn_after_days: " (s) } "."
                    }
                }),
                line: html! {
                    strong { (compact(left)) } " of " (compact(of)) (if of == 1 { " person" } else { " people" }) " left: "
                    (c.window) " days without activity."
                },
                actions: html! {},
            }))
            div.board.people {
                @if x.goal_unread { p.alert role="alert" { "The goal on churn could not be read now. Reload to try again." } }
                (curve(b, c, x.goal.as_ref()))
                div.fv-pair { (when_they_leave(c)) (super::churn_compare::compare(f, c)) }
                (super::quiet::quiet(pid, f, c, x))
                (secondary(pid, f, c, x))
            }
        },
    )
}

/// The share gone, day after day, in the colour of its goal, or why there is
/// no curve yet.
fn curve(b: &Board, c: &ChurnReport, goal: Option<&GoalStanding>) -> Markup {
    let title = "Churn, per day";
    let Some(d) = c.daily.as_ref() else {
        return html! { section.card { h2 { (title) } p.muted { "Could not be read now. Reload to try again." } } };
    };
    match d.state {
        State::BeingCounted => crate::rows::being_counted(
            title,
            "These numbers are being counted, once a day. Reload the page in a few minutes to see them.",
        ),
        State::TooYoung => html! {
            section.card {
                h2 { (title) }
                p.muted {
                    "Too early to know: a rate needs people who were here for twice " (c.window) " days."
                    @if let Some(day) = &d.first_day { " The first number comes on " (crate::tables::day_label(day)) "." }
                }
            }
        },
        State::WindowTooLong => html! {
            section.card {
                h2 { (title) }
                p.muted { "No curve: the delay of " (c.window) " days is too long for the days that are kept. The number above is that of now." }
            }
        },
        State::Counted if d.days.iter().chain(&d.before).all(|x| x.churned == 0) => html! {
            section.card { h2 { (title) } p { "Nobody left in these " (d.days.len() + d.before.len()) " days." } }
        },
        State::Counted => drawn(b, c, d, goal, title),
    }
}

/// The curve itself, with the 28 days before.
fn drawn(
    b: &Board,
    c: &ChurnReport,
    d: &Daily,
    goal: Option<&GoalStanding>,
    title: &str,
) -> Markup {
    let days: Vec<Day<'_>> = d
        .days
        .iter()
        .enumerate()
        .map(|(i, x)| Day {
            day: &x.day,
            value: x.churn_rate,
            before: d.before.get(i).and_then(|x| x.churn_rate),
        })
        .collect();
    let releases: Vec<Release<'_>> = b
        .newest_releases
        .iter()
        .filter_map(|m| {
            Some(Release {
                day: m.first_seen.get(..10)?,
                name: &m.release,
            })
        })
        .collect();
    let words = goal.map(|g| {
        let side = if g.higher_is_better { "more" } else { "less" };
        format!("{} or {side}", crate::goals::kpi_limit(g.target, true))
    });
    let last = d.days.last();
    let now = last.and_then(|x| Some((x.churn_rate?, x.churn_rate_range)));
    let before = format!("{} days before", d.before.len());
    html! {
        section.card aria-labelledby="churn-curve" {
            div.title-row {
                h2 id="churn-curve" { (title) }
                (crate::glossary::bubble("churn-curve-about", "this curve", html! {
                    "Of the people active at the start, the share gone for " (c.window) " days or more. Whole days in UTC, up to yesterday."
                    @if let Some(w) = &words { " Goal: " (w) "." }
                    @if let Some((rate, range)) = now {
                        " Now " (pct(rate))
                        @if let Some(r) = range { ", between " (pct(r.low)) " and " (pct(r.high)) }
                        "."
                    }
                    @if goal.is_some_and(|g| g.standing == Standing::Close) { " Too close to call against the goal." }
                }))
            }
            (big_chart(&Chart {
                name: "Churn",
                days: &days,
                before: &before,
                show: &pct,
                whole: false,
                goal: goal.zip(words.as_deref()).map(|(g, words)| GoalLine { target: g.target, words }),
                standing: goal.map(|g| g.standing).unwrap_or_default(),
                releases: &releases,
            }))
        }
    }
}

/// Weeks named one by one before "and later".
const WEEKS: i64 = 4;

/// The week of life in which those who left were last there: weeks 1 to 4,
/// then the later ones together. Of the people who arrived in the 90 days,
/// not of the rate above.
fn when_they_leave(c: &ChurnReport) -> Markup {
    let total: i64 = c.leave_week.iter().map(|x| x.1).sum();
    let in_week = |keep: &dyn Fn(i64) -> bool| -> i64 {
        c.leave_week
            .iter()
            .filter(|(week, _)| keep(*week))
            .map(|x| x.1)
            .sum()
    };
    let mut weeks: Vec<(String, i64)> = (0..WEEKS)
        .map(|w| (format!("Week {}", w + 1), in_week(&|week| week == w)))
        .collect();
    weeks.push(("Later".to_owned(), in_week(&|week| week >= WEEKS)));
    let texts: Vec<String> = weeks.iter().map(|w| compact(w.1)).collect();
    let bars: Vec<Column<'_>> = weeks
        .iter()
        .zip(&texts)
        .map(|((label, n), text)| Column {
            label,
            value: text,
            up: vec![Part {
                name: "left",
                value: *n as f64,
                text: text.clone(),
                tone: Tone::Lost,
            }],
            down: Vec::new(),
        })
        .collect();
    html! {
        section.card.pad.stack aria-labelledby="ch-leave" {
            (titled("ch-leave", "When they leave", html! {
                "Weeks between the first visit and the last one"
                @if total > 0 { ", for the " (compact(total)) (if total == 1 { " person" } else { " people" }) " who arrived in the last 90 days and left" }
                ". Later: in week " (WEEKS + 1) " or after. The number at the top also counts those who arrived earlier."
            }, html! {}))
            @if total == 0 {
                p.muted { "Nobody who arrived in the last 90 days has left." }
            } @else {
                p {
                    strong { (compact(in_week(&|week| week == 0))) " of " (compact(total)) }
                    " left in their first week."
                }
                (columns("People who left, by week of their life in the app", &bars))
            }
        }
    }
}

/// The measures beside the rate, and how people left week after week.
fn in_numbers(pid: &str, f: &Filters, c: &ChurnReport) -> Markup {
    let net = c.new_recent + c.resurrected - c.churned_recent;
    html! {
        div.kpis {
            (plain_tile("Net change", html! { (if net >= 0 { "+" } else { "" }) (compact(net)) }, format!("{} new + {} back − {} gone", compact(c.new_recent), compact(c.resurrected), compact(c.churned_recent))))
            (kpi_tile(Some(&detail_url(pid, "/retention", f)), "Median lifetime", Kpi {
                value: html! { (match c.median_days {
                    Some(d) => format!("{d} days"),
                    None if c.arrived == 0 => "not known".to_owned(),
                    None => "over 90 days".to_owned(),
                }) },
                more: None,
                sub: format!("half the users are gone by then, of the {} first seen in these 90 days; the curve is on Retention", compact(c.arrived)),
                moved: None,
            }))
        }
        @if !c.by_week.is_empty() {
            (sparkline(&c.by_week, "Users churned per week"))
            p.muted.small { "Users whose last active day fell that week, over 90 days." }
        }
    }
}

/// What people met on their last active day: those who left, and those who
/// stayed.
fn friction(pid: &str, c: &ChurnReport) -> Markup {
    html! {
        div.scroll { table {
            thead { tr { th scope="col" { "On the last day" } (th_num("Churned")) (th_num("Stayed")) } }
            tbody { @for (k, ch, st) in &c.friction {
                tr { th scope="row" { (k) } td.num { strong { (pct(*ch)) } } td.num { (pct(*st)) } }
            } }
        } }
        p.small { a href={ "/p/" (pid) "/errors" } { "Errors →" } " · " a href={ "/p/" (pid) "/flows" } { "Feature flow (exits) →" } }
        p.muted.small { (counted_to(c)) }
    }
}

/// The rest, in one fold: every comparison, the last places, the win-back flags, the early features, the
/// release and the role of arrival, who came back, the lifetime and the
/// exit survey. Open when one of them could not be read.
fn secondary(pid: &str, f: &Filters, c: &ChurnReport, x: &ChurnExtras) -> Markup {
    let unread = x.audiences.is_none() || x.exit.is_none();
    let body = html! {
        @match c.counting {
            Some(now) => (section("The last thing they did, early features and who came back", counting(now, &f.tz))),
            None => (super::churn_compare::folded(pid, f, c)),
        }
        (section("In numbers", in_numbers(pid, f, c)))
        (win_back(pid, x.audiences.as_deref()))
        @if c.counting.is_none() && !c.friction.is_empty() {
            (section("Struggle on the last active day", friction(pid, c)))
        }
        (arrivals(c))
        @if c.counting.is_none() { (section("Who came back", came_back(c))) }
        (section("Exit survey", exit_survey(c, x)))
    };
    let note = "all comparisons, the last thing they did, flags, early features, releases, roles, who came back, exit survey";
    crate::page_parts::more_fold(note, unread, body)
}

/// A part of the fold, under its own title.
pub(super) fn section(title: &str, body: Markup) -> Markup {
    html! { section { h3 { (title) } (body) } }
}

/// The flags made for quiet people, and how many of each group came back.
fn win_back(pid: &str, audiences: Option<&[Audience]>) -> Markup {
    let share = |n: i64, of: i64| pct(n as f64 / of.max(1) as f64);
    match audiences {
        None => html! { p.alert role="alert" { "The win-back flags cannot be read now." } },
        Some([]) => html! {},
        Some(all) => section(
            "Win-back flags",
            html! {
                div.scroll { table {
                    thead { tr { th scope="col" { "Flag" } (th_num("Nudged")) (th_num("Active, last 7 days")) (th_num("Held out")) (th_num("Active, last 7 days")) } }
                    tbody { @for a in all {
                        tr {
                            th scope="row" { a href={ "/p/" (pid) "/flags-edit?key=" (url_enc(&a.flag)) } { code { (a.flag) } } @if !a.enabled { " " span.tag { "off" } } }
                            td.num { (a.treated) } td.num { strong { (share(a.treated_active, a.treated)) } }
                            td.num { (a.held) } td.num { (share(a.held_active, a.held)) }
                        }
                    } }
                } }
            },
        ),
    }
}

/// The people first seen in the 90 days: what they tried early, the release
/// and the role they came with.
fn arrivals(c: &ChurnReport) -> Markup {
    html! {
        @if !c.lift.is_empty() {
            (section("Features tried in the first 14 days", html! {
                div.scroll { table {
                    thead { tr { th scope="col" { "Feature" } (th_num("Tried it")) (th_num("Churned")) (th_num("Did not")) (th_num("Churned")) } }
                    tbody { @for l in &c.lift {
                        tr {
                            th scope="row" { code { (l.feature) } }
                            td.num { (compact(l.adopters)) } td.num { strong { (pct(l.churn_adopters)) } }
                            td.num { (compact(l.non_adopters)) } td.num { (pct(l.churn_non)) }
                        }
                    } }
                } }
                p.muted.small { "Only users first seen in these 90 days and 14 days ago or more, so everyone had the same time to try each feature (a user who stays longer has more time to try anything)." }
            }))
        }
        @if !c.by_release.is_empty() {
            (section("By arrival release", html! {
                div.scroll { table {
                    thead { tr { th scope="col" { "Release" } (th_num("Users")) (th_num("Churned")) } }
                    tbody { @for (r, n, s) in &c.by_release { tr { th scope="row" { code { (r) } } td.num { (compact(*n)) } td.num { (pct(*s)) } } } }
                } }
                p.muted.small { "Users first seen in these 90 days." }
            }))
        }
        @if !c.by_role.is_empty() {
            (section("By role", html! {
                div.scroll { table {
                    thead { tr { th scope="col" { "Role" } (th_num("Users")) (th_num("Still here at 30 days")) } }
                    tbody { @for (r, n, s) in &c.by_role { tr { th scope="row" { (r) } td.num { (compact(*n)) } td.num {
                        @if let Some(s) = s { (pct(*s)) } @else { span.muted { "not known yet" } }
                    } } } }
                } }
                p.muted.small { "Users first seen in these 90 days. A share is not known yet when nobody with the role was followed for 30 days." }
            }))
        }
    }
}

/// Those who had left and were seen again.
fn came_back(c: &ChurnReport) -> Markup {
    let of = |all: &[(String, i64)]| {
        html! { @for (i, (name, n)) in all.iter().enumerate() { @if i > 0 { ", " } code { (name) } " (" (n) ")" } }
    };
    html! {
        @if c.winback.users == 0 {
            p.muted { "Nobody came back after churning in the last 30 days." }
        } @else {
            p { strong { (c.winback.users) } " users came back in the last 30 days, active " (format!("{:.1}", c.winback.mean_active_days)) " days since on average." }
            p.small { "On release: " (of(&c.winback.by_release)) }
            p.small { "First used: " (of(&c.winback.by_feature)) }
            p.muted.small { (counted_to(c)) }
        }
    }
}

/// Why people cancel, in their own answers (#269).
fn exit_survey(c: &ChurnReport, x: &ChurnExtras) -> Markup {
    let Some(ev) = &x.churn_event else {
        return html! {
            p.muted { "Declare the app's cancel event in the feature map (" code { "churn_event: subscription_cancelled" } "): users who send it count as churned at once, and a survey triggered on it becomes the exit survey shown here." }
        };
    };
    html! {
        p.small { code { (ev) } " · " (c.cancelled) " users cancelled in the window." }
        @if x.exit.is_none() { p.alert role="alert" { "The answers of the exit survey could not be read now." } }
        @if x.exit.as_ref().is_some_and(Vec::is_empty) { p.muted { "No survey is triggered on " code { (ev) } " yet: add one on the Surveys page to ask why they leave." } }
        @for s in x.exit.iter().flatten() {
            p { strong { (s.key) } @if s.answered == 0 { span.muted { " · no answer in the last 30 days" } } }
            ul.plain-list.small {
                @for (a, n) in &s.answers { li { (a) " · " (n) } }
                @for t in &s.latest_text { li.muted { "“" (t) "”" } }
                @if let Some(n) = crate::surveys_page::kept_back(s) { li.muted { (n) } }
            }
        }
    }
}
