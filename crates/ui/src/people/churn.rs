//! Churn (#247, #269) in the v2 parts (#550): the key numbers, the charts as cards, the main tables as
//! table cards and the secondary ones as disclosures.

use super::{card, head, key_numbers, plain_tile, share_rows};
use crate::board::{Kpi, kpi_tile};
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
}

/// The difference `d` of two shares in points, with its range.
fn points(c: &openlens_engine::candidates::Candidate) -> Markup {
    let signed = |x: f64| {
        let p = (x * 100.0).round() as i64;
        if p < 0 {
            format!("−{}", -p)
        } else {
            format!("+{p}")
        }
    };
    html! {
        strong { (c.difference.map_or_else(|| "—".to_owned(), |d| format!("{} pts", signed(d)))) }
        @if let Some((lo, hi)) = c.interval {
            " " span.muted.small { (signed(lo)) " to " (signed(hi)) }
        }
    }
}

/// The card `title` while its numbers are being counted (D-390).
fn being_counted(id: &str, title: &str, now: openlens_engine::churn::Counting, tz: &str) -> Markup {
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
fn counted_to(c: &openlens_engine::ChurnReport) -> Markup {
    html! { @if let Some(day) = &c.counted_to {
        p.muted.small { "Counted once a day, up to " (day) " (UTC)." }
    } }
}

/// What differs between the users who left and those who stayed: every
/// comparison with its two sizes, the difference and its range. Nothing is
/// called a reason (D-217).
fn differences(c: &openlens_engine::ChurnReport, tz: &str) -> Markup {
    if let Some(now) = c.counting {
        return being_counted("diff-h", "What differs from those who stayed", now, tz);
    }
    if c.comparisons.is_empty() {
        return card(
            "diff-h",
            "What differs from those who stayed",
            html! {},
            html! { p.muted { "Nothing to compare yet: it needs users who left and users who stayed." } },
        );
    }
    let side = |g: &openlens_engine::candidates::Group| {
        html! { (pct(g.value)) " " span.muted.small { "of " (compact(g.n)) ", " (g.who) } }
    };
    TableCard {
        label: "What differs from those who stayed",
        head: html! { h2 { "What differs from those who stayed" } span.muted.small { (c.comparisons.len()) " of " (c.compared) " compared" } },
        cols: &[Col::Shown("About"), Col::Shown("Measure"), Col::Shown("These users"), Col::Shown("Against"), Col::Num("Difference")],
        body: html! { @for x in &c.comparisons {
            tr {
                th scope="row" { span.mono { (x.subject) } }
                td { (x.measure) }
                td { (side(&x.a)) }
                td { (side(&x.b)) }
                td.num { (points(x)) }
            }
        } },
        foot: html! { div.pad { p.muted.small { "The least likely by chance first. The range is where the difference likely is (95%): a range that holds 0 may be chance, and the more comparisons, the more of them look large by chance. These are correlations, not causes: replay a session that ended there to check." } (counted_to(c)) } },
    }
    .render()
}

/// A secondary section, folded.
fn disclose(title: &str, note: &str, body: Markup) -> Markup {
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

/// Churn (#247): how many leave, after how long, at which moment, with
/// what friction, who is quiet now, what differs from those who stayed
/// and who came back (#269).
pub fn churn(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    c: &openlens_engine::ChurnReport,
    x: &ChurnExtras,
) -> Markup {
    let rate = c.churned_recent as f64 / c.active_at_start.max(1) as f64;
    let net = c.new_recent + c.resurrected - c.churned_recent;
    let left = c.leave_week.iter().map(|x| x.1).sum::<i64>().max(1) as f64;
    let leave: Vec<(String, i64)> = c
        .leave_week
        .iter()
        .map(|(wk, n)| {
            let l = if *wk >= 12 {
                "week 12+".to_owned()
            } else {
                format!("week {}", wk + 1)
            };
            (l, *n)
        })
        .collect();
    let pid = p.id;
    // The churn page is the detail (#409): only "Quiet users" opens its
    // list below, and the median lifetime the curve on Retention (#619);
    // the others stay plain on purpose.
    let tiles = html! {
        (plain_tile("Churn rate", html! { (pct(rate)) }, format!("{} of {} users active {} days ago left", compact(c.churned_recent), compact(c.active_at_start), c.window)))
        (plain_tile("Net change", html! { (if net >= 0 { "+" } else { "" }) (compact(net)) }, format!("{} new + {} back − {} gone", compact(c.new_recent), compact(c.resurrected), compact(c.churned_recent))))
        (kpi_tile(Some("#quiet"), "Quiet users", Kpi {
            value: html! { (compact(c.quiet_matched)) },
            graded: None,
            more: None,
            sub: quiet_words(c.quiet_filter),
            moved: None,
        }))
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
    };
    layout_in(
        "Churn",
        Some(p),
        context_bar(p.id, b, f, "/churn", false),
        html! {
            div.board.people {
                (head("Churn", html! { "A user has churned after " strong { (c.window) " days" } " without using the app (" code { "churn_after_days" } " in the feature map). Last 90 days, " strong { (f.environment) } ", logged-in users." }))
                @if let Some(s) = c.suggested.filter(|s| *s != c.window) {
                    p.notice { "9 gaps out of 10 between your users' active days last " strong { (s) " days" } " at most, over " (compact(c.suggested_from)) @if c.suggested_from == 1 { " gap" } @else { " gaps" } ". To follow them, set " code { "churn_after_days: " (s) } ". Nothing changes until the feature map says so." }
                }
                (key_numbers(tiles))
                div.split {
                    (card("ch-week", "Churned per week", html! {}, html! {
                        @if c.by_week.is_empty() { p.muted.small { "Nobody has churned in the window." } }
                        @else { (sparkline(&c.by_week, "Users churned per week")) p.muted.small { "Users whose last active day fell that week." } }
                    }))
                    (card("ch-leave", "When they leave", html! {}, html! {
                        @if leave.is_empty() { p.muted.small { "Nobody has churned yet." } }
                        @else {
                            (share_rows(&leave, left))
                            p.muted.small { "Week of life in which churned users were last active, as a share of those first seen in these 90 days. A spike in week 1 is onboarding; at the end of a trial, the trial." }
                        }
                    }))
                    @if let Some(now) = c.counting { (being_counted("ch-friction", "Friction before leaving", now, &f.tz)) }
                    @else { (card("ch-friction", "Friction before leaving", html! {}, html! {
                        p { "On their last active day, " strong { (pct(c.errors_at_end.0)) } " of churned users hit an error, against " (pct(c.errors_at_end.1)) " of users who stayed." }
                        @if !c.friction.is_empty() {
                            div.scroll { table {
                                thead { tr { th scope="col" { "On the last day" } (th_num("Churned")) (th_num("Stayed")) } }
                                tbody { @for (k, ch, st) in &c.friction {
                                    tr { th scope="row" { (k) } td.num { strong { (pct(*ch)) } } td.num { (pct(*st)) } }
                                } }
                            } }
                        }
                        p.small { a href={ "/p/" (pid) "/errors" } { "Errors →" } " · " a href={ "/p/" (pid) "/flows" } { "Feature flow (exits) →" } }
                        (counted_to(c))
                    })) }
                }
                (differences(c, &f.tz))
                div #last-place {
                    @if let Some(now) = c.counting {
                        (being_counted("lp-h", "The last thing they did", now, &f.tz))
                    } @else if c.last_place.is_empty() {
                        (card("lp-h", "The last thing they did", html! {}, html! { p.muted { "Nobody has churned in the window." } }))
                    } @else {
                        (TableCard {
                            label: "The last thing they did",
                            head: html! { h2 { "The last thing they did" } },
                            cols: &[Col::Shown("Feature or page"), Col::Num("Churned users"), Col::Num("Share"), Col::Num("Users who stayed"), Col::Hidden("Replay")],
                            body: html! { @for (place, n, share, base) in &c.last_place {
                                tr {
                                    th scope="row" { span.mono { (place) } }
                                    td.num { (compact(*n)) }
                                    td.num { strong { (pct(*share)) } }
                                    td.num { (pct(*base)) }
                                    td { @if place != "(none)" && !shared() { a href=(crate::explore::filtered_href(pid, "/watch", f, &[("churned_at", place.as_str())])) { "Watch one" } } }
                                }
                            } },
                            foot: html! { div.pad { p.muted.small { "Where churned users were last active, against where users who stayed were last seen. Watch one opens a session that churned there." } (counted_to(c)) } },
                        }.render())
                    }
                }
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
                (secondary(c, x, &f.tz))
            }
        },
    )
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
fn quiet(pid: &str, f: &Filters, c: &openlens_engine::ChurnReport, x: &ChurnExtras) -> Markup {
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

/// The secondary sections, folded: early features, arrival release,
/// role, who came back and the exit survey.
fn secondary(c: &openlens_engine::ChurnReport, x: &ChurnExtras, tz: &str) -> Markup {
    html! {
        @if let Some(now) = c.counting {
            (being_counted("later-h", "Early features, arrival release and who came back", now, tz))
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
                        p { strong { (s.key) } @if s.answered == 0 { span.muted { " · no answer in the last 30 days" } } }
                        ul.plain-list.small {
                            @for (a, n) in &s.answers { li { (a) " · " (n) } }
                            @for t in &s.latest_text { li.muted { "“" (t) "”" } }
                            @if let Some(n) = crate::surveys_page::kept_back(s) { li.muted { (n) } }
                        }
                    }
                }
            }
        }))
    }
}
