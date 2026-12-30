//! People › Churn (#247, #1352): the share of the people who left, day after
//! day, when they leave, what differs from those who stayed
//! ([`super::churn_compare`]), who is quiet now, and the rest, folded.

use openlens_engine::ChurnReport;
use openlens_engine::churn::{Daily, State};
use openlens_engine::goals::{GoalStanding, Standing};

use super::{card, plain_tile, share_rows};
use crate::board::{Kpi, kpi_tile};
use crate::measure::{Chart, Day, GoalLine, Release, big_chart};
use crate::tables::{Col, TableCard, user_cell};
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
    pub exit: Option<Vec<openlens_engine::SurveyResults>>,
    /// Flags made from the quiet users; none when they, or who was
    /// active, could not be read.
    pub audiences: Option<Vec<Audience>>,
    /// The goal on churn, and how the last day stands against it.
    pub goal: Option<GoalStanding>,
}

/// The card `title` while its numbers are being counted (D-390).
pub(super) fn being_counted(
    id: &str,
    title: &str,
    now: openlens_engine::churn::Counting,
    tz: &str,
) -> Markup {
    card(
        id,
        title,
        html! {},
        html! { p.muted {
            "These numbers are being counted"
            @if let Some(since) = now.since {
                " since " (local_time(&since.format("%Y-%m-%d %H:%M:%S").to_string(), tz, false))
            }
            ". They cover 90 days, so this can take a few minutes. Reload the page to see them."
        } },
    )
}

/// The last day that the numbers of the long count cover.
pub(super) fn counted_to(c: &ChurnReport) -> Markup {
    html! { @if let Some(day) = &c.counted_to {
        p.muted.small { "Counted once a day, up to " (day) " (UTC)." }
    } }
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
                    "A person has left after " (c.window) " days without activity. The feature map sets this delay (" code { "churn_after_days" } "). Only people who are logged in count."
                }),
                line: html! {
                    strong { (compact(left)) } " of " (compact(of)) (if of == 1 { " person" } else { " people" }) " left: "
                    (c.window) " days without activity. " a href={ "/p/" (pid) "/map" } { "Where this delay is set" }
                },
                actions: html! {},
            }))
            div.board.people {
                @if let Some(s) = c.suggested.filter(|s| *s != c.window) {
                    p.notice { "9 gaps out of 10 between your users' active days last " strong { (s) " days" } " at most, over " (compact(c.suggested_from)) @if c.suggested_from == 1 { " gap" } @else { " gaps" } ". To follow them, set " code { "churn_after_days: " (s) } ". Nothing changes until the feature map says so." }
                }
                (curve(b, c, x.goal.as_ref()))
                (when_they_leave(c))
                (super::churn_compare::compare(pid, f, c))
                (quiet(pid, f, c, x))
                @match x.audiences.as_deref() {
                    None => p.muted { "The win-back flags cannot be read now." },
                    Some([]) => {}
                    Some(audiences) => (TableCard {
                        label: "Win-back flags",
                        head: html! { h2 { "Win-back flags" } },
                        cols: &[Col::Shown("Flag"), Col::Num("Nudged"), Col::Num("Active, last 7 days"), Col::Num("Held out"), Col::Num("Active, last 7 days")],
                        body: html! { @for a in audiences {
                            tr {
                                th scope="row" { a href={ "/p/" (pid) "/flags-edit?key=" (url_enc(&a.flag)) } { code { (a.flag) } } @if !a.enabled { " " span.tag { "off" } } }
                                td.num { (a.treated) } td.num { strong { (pct(a.treated_active as f64 / a.treated.max(1) as f64)) } }
                                td.num { (a.held) } td.num { (pct(a.held_active as f64 / a.held.max(1) as f64)) }
                            }
                        } },
                        foot: html! {},
                    }.render()),
                }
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
    let mut bars: Vec<(String, i64)> = (0..WEEKS)
        .map(|w| (format!("Week {}", w + 1), in_week(&|week| week == w)))
        .collect();
    bars.push((
        format!("Week {} and later", WEEKS + 1),
        in_week(&|week| week >= WEEKS),
    ));
    card(
        "ch-leave",
        "When they leave",
        html! {},
        html! {
            @if total == 0 {
                p.muted { "Nobody who arrived in the last 90 days has left." }
            } @else {
                p {
                    strong { (compact(in_week(&|week| week == 0))) " of " (compact(total)) }
                    " left in their first week."
                }
                (share_rows(&bars, total as f64))
                p.muted.small { "Weeks between the first visit and the last one, for the " (compact(total)) (if total == 1 { " person" } else { " people" }) " who arrived in the last 90 days and left. The number at the top also counts those who arrived earlier." }
            }
        },
    )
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
                graded: None,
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

/// The limits in use, in words.
fn quiet_words(q: openlens_engine::churn::Quiet) -> String {
    let idle = q
        .idle_days
        .map(|d| format!("no activity for {d} days or more"));
    let drop = q
        .min_drop
        .map(|d| format!("active on {d} fewer days or more than the window before"));
    match (idle, drop) {
        (None, None) => "everyone who has not churned: choose the limits below".to_owned(),
        (Some(a), None) | (None, Some(a)) => a,
        (Some(a), Some(b)) => format!("{a}, {b}"),
    }
}

/// The users who have not churned, filtered by the reader's own limits: a
/// table card, with the exports and the win-back flag form for admins once
/// a limit is chosen.
fn quiet(pid: &str, f: &Filters, c: &ChurnReport, x: &ChurnExtras) -> Markup {
    let q = c.quiet_filter;
    let chosen = q != openlens_engine::churn::Quiet::default();
    let typed = |v: Option<i64>| v.map_or_else(String::new, |d| d.to_string());
    let (idle, drop) = (typed(q.idle_days), typed(q.min_drop));
    let query = format!("idle_days={idle}&min_drop={drop}");
    // The list, its exports and the flag are about the same users.
    let kept = html! {
        input type="hidden" name="env" value=(f.environment);
        @if let Some(r) = &f.role { input type="hidden" name="role" value=(r); }
        @if let Some(r) = &f.release { input type="hidden" name="release" value=(r); }
        @if f.internal { input type="hidden" name="internal" value="1"; }
    };
    let limits = html! {
        form.inline method="get" action={ "/p/" (pid) "/churn#quiet" } {
            (kept)
            label { "No activity for " input.narrow type="number" name="idle_days" min="0" max="90" value=(idle); " days or more" }
            label { "Active days lost against the window before: " input.narrow type="number" name="min_drop" min="0" max="90" value=(drop); " or more" }
            button.btn type="submit" { "Show" }
        }
    };
    if c.quiet.is_empty() {
        return html! {
            div #quiet { (card("quiet-h", "Quiet users", html! {}, html! {
                (limits)
                p.muted { "Nobody passes these limits." }
            })) }
        };
    }
    let foot = html! {
        div.pad.stack {
            @if !shared() { (limits) }
            p.muted.small { "Open a profile to see their last sessions and replays." }
            @if x.admin && chosen {
                div.actions {
                    a.btn href=(detail_url(pid, &format!("/churn/quiet.csv?{query}"), f)) { "CSV" }
                    a.btn href=(detail_url(pid, &format!("/churn/quiet.json?{query}"), f)) { "JSON" }
                }
                form.inline method="post" action={ "/p/" (pid) "/churn/audience" } {
                    (kept)
                    input type="hidden" name="idle_days" value=(idle);
                    input type="hidden" name="min_drop" value=(drop);
                    label { "Make a flag for them, holding out " input.narrow type="number" name="holdout" min="0" max="50" value="20"; " % as a control group " }
                    button.btn type="submit" { "Make the flag" }
                }
                p.muted.small { "The flag starts off and lists these users (frozen now). Put the nudge behind " code { "openlens.isEnabled(key)" } " and switch it on; the held-out users never get it, so you can compare." }
            } @else if x.admin {
                p.muted.small { "Choose a limit to export the list or make a flag for a win-back nudge." }
            }
        }
    };
    html! {
        div #quiet {
            (TableCard {
                label: "Quiet users",
                head: html! { h2 { "Quiet users" } span.muted.small { (c.quiet.len()) " of " (compact(c.quiet_matched)) " users, " (quiet_words(q)) } },
                cols: &[Col::Shown("User"), Col::Shown("Role"), Col::Shown("Last active"), Col::Num("Quiet for"), Col::Num("Active days, last window"), Col::Num("Window before")],
                body: html! { @for r in &c.quiet {
                    tr {
                        td { (user_cell(pid, &r.distinct_id)) }
                        td.muted { (r.role.as_deref().unwrap_or("—")) }
                        td.when { (r.last_day) }
                        td.num { (r.idle_days) " days" }
                        td.num { (r.recent_days) }
                        td.num { (r.before_days) }
                    }
                } },
                foot,
            }.render())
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
        (counted_to(c))
    }
}

/// The secondary sections, folded: early features, arrival release,
/// role, who came back and the exit survey.
fn secondary(pid: &str, f: &Filters, c: &ChurnReport, x: &ChurnExtras) -> Markup {
    let tz = &f.tz;
    html! {
        (disclose("In numbers", "", in_numbers(pid, f, c)))
        @if let Some(now) = c.counting {
            (being_counted("later-h", "Early features, arrival release and who came back", now, tz))
        }
        @if c.counting.is_none() && !c.friction.is_empty() {
            (disclose("Friction before leaving", "on the last active day", friction(pid, c)))
        }
        @if !c.lift.is_empty() {
            (disclose("Features tried in the first 14 days", &format!("{} features", c.lift.len()), html! {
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
            (disclose("By arrival release", "", html! {
                div.scroll { table {
                    thead { tr { th scope="col" { "Release" } (th_num("Users")) (th_num("Churned")) } }
                    tbody { @for (r, n, s) in &c.by_release { tr { th scope="row" { code { (r) } } td.num { (compact(*n)) } td.num { (pct(*s)) } } } }
                } }
                p.muted.small { "Users first seen in these 90 days." }
            }))
        }
        @if !c.by_role.is_empty() {
            (disclose("By role", "", html! {
                div.scroll { table {
                    thead { tr { th scope="col" { "Role" } (th_num("Users")) (th_num("Still here at 30 days")) } }
                    tbody { @for (r, n, s) in &c.by_role { tr { th scope="row" { (r) } td.num { (compact(*n)) } td.num { (pct(*s)) } } } }
                } }
                p.muted.small { "Users first seen in these 90 days." }
            }))
        }
        @if c.counting.is_none() { (disclose("Who came back", &if c.winback.users == 0 { "nobody, last 30 days".to_owned() } else { format!("{} users, last 30 days", c.winback.users) }, html! {
            @if c.winback.users == 0 { p.muted { "Nobody came back after churning in the last 30 days." } }
            @else {
                p { strong { (c.winback.users) } " users came back in the last 30 days, active " (format!("{:.1}", c.winback.mean_active_days)) " days since on average." }
                p.small { "On release: " @for (i, (r, n)) in c.winback.by_release.iter().enumerate() { @if i > 0 { ", " } code { (r) } " (" (n) ")" } }
                p.small { "First used: " @for (i, (r, n)) in c.winback.by_feature.iter().enumerate() { @if i > 0 { ", " } code { (r) } " (" (n) ")" } }
                (counted_to(c))
            }
        })) }
        (disclose("Exit survey", if x.churn_event.is_none() { "no cancel event declared" } else { "" }, html! {
            @match &x.churn_event {
                None => p.muted { "Declare the app's cancel event in the feature map (" code { "churn_event: subscription_cancelled" } "): users who send it count as churned at once, and a survey triggered on it becomes the exit survey shown here." },
                Some(ev) => {
                    p.small { code { (ev) } " · " (c.cancelled) " users cancelled in the window." }
                    @if x.exit.is_none() { p.alert role="alert" { "The answers of the exit survey could not be read now." } }
                    @if x.exit.as_ref().is_some_and(Vec::is_empty) { p.muted { "No survey is triggered on " code { (ev) } " yet: add one on the Surveys page to ask why they leave." } }
                    @for s in x.exit.iter().flatten() {
                        p { strong { (s.key) } @if s.answers.is_empty() { span.muted { " · no answer in the last 30 days" } } }
                        ul.plain-list.small {
                            @for (a, n) in &s.answers { li { (a) " · " (n) } }
                            @for t in &s.latest_text { li.muted { "“" (t) "”" } }
                        }
                    }
                }
            }
        }))
    }
}
