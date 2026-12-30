//! Retention (#619): the weekly cohorts and the line that sums them up,
//! moved from Home, which links here (#1198), and how long users
//! stay, drawn as a survival curve (it was a list of days on Churn).

use super::titled;
use crate::board::tenth;
use crate::*;
use openlens_engine::RetentionRow;

/// "5 Oct": the week a cohort arrived.
fn cohort(week: &str) -> String {
    week.parse::<chrono::NaiveDate>()
        .map_or_else(|_| week.to_owned(), |d| d.format("%-d %b").to_string())
}

/// The change between the two cohorts of the line, when their 95% ranges
/// have nothing in common; none when it can be chance.
fn clear_change(t: &openlens_engine::RetentionTrend) -> Option<openlens_engine::Trend> {
    let (old, new) = (t.oldest_range?, t.newest_range?);
    (new.high < old.low || new.low > old.high)
        .then_some(t.trend)
        .flatten()
}

/// Do they come back (#619), in one sentence: week-N return of the newest and
/// the oldest complete cohorts and which way it went (the engine picks
/// them).
fn trend(rows: &[RetentionRow]) -> Markup {
    html! {
        @match openlens_engine::retention_trend(rows) {
            Some(t) => {
                p {
                    strong { (pct(t.newest.1)) } " of the people who arrived in the week of " (cohort(&t.newest.0)) " came back "
                    @if t.week == 1 { "the week after, " } @else { (t.week) " weeks later, " }
                    strong { (pct(t.oldest.1)) } " of those of " (cohort(&t.oldest.0)) ": "
                    @match clear_change(&t) {
                        Some(openlens_engine::Trend::Falling) => { span.tag.tone-warn { (icon("down")) "Falling" } }
                        Some(openlens_engine::Trend::Rising) => { span.tag.tone-good { (icon("up")) "Rising" } }
                        None => { "no clear change." }
                    }
                }
            },
            None => p.muted {
                "Not enough complete cohorts yet: the line compares two weekly cohorts once the same week after their first has fully passed for both."
            },
        }
    }
}

/// Every value of the cohorts as a list: on a phone, the table keeps four
/// weeks only.
fn every_week(rows: &[&RetentionRow]) -> Markup {
    html! {
        details.coh-all {
            summary { "Every week" }
            ul { @for r in rows { li {
                strong { (cohort(&r.week)) } ", " (compact(r.users)) " people: "
                @for (k, share) in r.weeks.iter().enumerate() {
                    @if k > 0 { ", " }
                    "week " (k + 1) " " (pct(*share))
                }
            } } }
        }
    }
}

/// Weekly retention cohorts: users first seen each week (rows) and the
/// share of them active again N weeks later (columns). The share is
/// always printed, the shade only repeats it. Weeks start in the zone `tz`.
pub(crate) fn cohort_table(cohorts: &[RetentionRow], tz: &str) -> Markup {
    let rows: Vec<_> = cohorts.iter().filter(|r| r.users > 0).collect();
    let cols = rows.iter().map(|r| r.weeks.len()).max().unwrap_or(0);
    html! {
        section.card.pad.stack aria-labelledby="coh-h" {
            (titled("coh-h", "Do they come back?", html! {
                "Weekly cohorts, last 8 weeks: the people who arrived in a week, and the share of them active again N weeks later. The last week of each row, with a dashed line around it, is still running. Weeks start on Monday (" (tz) ")."
            }, html! {}))
            @if rows.is_empty() || cols == 0 {
                p.muted { "No cohort has a week behind it yet: a cohort is the users first seen in one week, and it shows here once the next week has started." }
            } @else {
                (trend(cohorts))
                div.scroll {
                    table.heat {
                        thead { tr {
                            th scope="col" { "Arrived" }
                            th.num scope="col" { "New" }
                            @for k in 1..=cols { th.c scope="col" { "Week " (k) } }
                        } }
                        tbody { @for r in &rows {
                            tr {
                                th scope="row" { time datetime=(r.week) { (cohort(&r.week)) } }
                                td.num.muted { (compact(r.users)) }
                                @for k in 0..cols {
                                    @if let Some(share) = r.weeks.get(k) {
                                        // The last one is of the week we are in.
                                        @let running = k + 1 == r.weeks.len();
                                        td.c.now[running] title=[running.then_some("This week is still running")] {
                                            span class={ "hc p" (tenth(*share)) } { (pct(*share)) }
                                            @if running { span.sr-only { " so far, the week is still running" } }
                                        }
                                    } @else {
                                        td {}
                                    }
                                }
                            }
                        } }
                    }
                }
                (every_week(&rows))
            }
        }
    }
}

/// The survival curve's drawing, in pixels: its height, where everybody is
/// still here and where nobody is.
const KM_HEIGHT: f64 = 260.0;
const KM_TOP: f64 = 28.0;
const KM_BOTTOM: f64 = 228.0;

/// The days whose share is written on the curve.
const KM_DAYS: [i64; 4] = [7, 30, 60, 90];

/// The share still active N days after the first visit (Kaplan–Meier), as
/// a step line: the share holds until the next measured day, then drops.
/// Every length is an SVG attribute (the CSP forbids `style`); the
/// `<desc>` lists every point for screen readers.
fn survival_curve(points: &[(i64, f64)]) -> Markup {
    let last = points.iter().map(|p| p.0).max().unwrap_or(0).max(1);
    // From 0 to 100, of the width and of the height of the line's own box.
    let x = |d: i64| 3.0 + 94.0 * d.max(0) as f64 / last as f64;
    let y = |s: f64| (1.0 - s.clamp(0.0, 1.0)) * 100.0;
    let at = |s: f64| KM_TOP + (KM_BOTTOM - KM_TOP) * y(s) / 100.0;
    // The last day is written too, when no other one is beside it.
    let written = |d: i64| {
        KM_DAYS.contains(&d)
            || (d == last
                && KM_DAYS
                    .iter()
                    .filter(|k| **k < d)
                    .all(|k| d - *k > last / 8))
    };
    let path: String = points
        .iter()
        .enumerate()
        .map(|(i, (d, s))| {
            if i == 0 {
                format!("M{:.2} {:.2}", x(*d), y(*s))
            } else {
                format!(" H{:.2} V{:.2}", x(*d), y(*s))
            }
        })
        .collect();
    let first = points.first().map_or(0, |p| p.0);
    let under = format!("{path} V100 H{:.2} Z", x(first));
    let desc: Vec<String> = points
        .iter()
        .map(|(d, s)| format!("day {d}: {}", pct(*s)))
        .collect();
    html! {
        svg.survival width="100%" height=(KM_HEIGHT) role="img" aria-labelledby="km-t km-d" {
            title id="km-t" { "Share of people still active, by days since their first visit" }
            desc id="km-d" { (desc.join(", ")) }
            line.grid x1="0" x2="100%" y1=(KM_BOTTOM) y2=(KM_BOTTOM) {}
            svg x="0" y=(KM_TOP) width="100%" height=(KM_BOTTOM - KM_TOP) viewBox="0 0 100 100" preserveAspectRatio="none" overflow="visible" {
                path.under d=(under) {}
                path.km d=(path) {}
            }
            @for (d, s) in points {
                @let said = written(*d);
                circle.said[said] cx=(format!("{:.2}%", x(*d))) cy=(format!("{:.1}", at(*s))) r=(if said { 5 } else { 3 }) { title { "Day " (d) ": " (pct(*s)) " still active" } }
                @if said {
                    text.v x=(format!("{:.2}%", x(*d))) y=(format!("{:.1}", at(*s) - 12.0)) text-anchor="middle" { (pct(*s)) }
                    text x=(if *d == last { "100%".to_owned() } else { format!("{:.2}%", x(*d)) }) y=(KM_HEIGHT - 8.0) text-anchor=(if *d == last { "end" } else { "middle" }) { (d) " days" }
                }
            }
        }
    }
}

/// How long people stay: the curve, with its key points written on it.
fn how_long(s: &openlens_engine::churn::Stay) -> Markup {
    let after_30 = s.survival.iter().find(|p| p.0 == 30).map(|p| p.1);
    let longest = s.followed_days.unwrap_or(0);
    let of_100 = |share: f64| (share * 100.0).round() as i64;
    html! {
        section.card.pad.stack aria-labelledby="stay-h" {
            (titled("stay-h", "How long they stay", html! {
                "The share still active N days after their first visit (Kaplan–Meier: people who arrived lately count only for the days they could have stayed). A person has left after " (s.window) " days without using the app. Only logged-in people whose first visit is in the last 90 days are counted. The curve stops at the longest time that one of them was followed."
            }, html! {}))
            @if s.users == 0 || s.survival.is_empty() {
                p.muted { "Nobody to follow yet: the curve counts the logged-in users whose first visit is in the last 90 days." }
            } @else {
                p {
                    @if let Some(share) = after_30 { "After 30 days, " strong { (of_100(share)) " of 100" } " are still here. " }
                    @else { "After 30 days: not known yet, nobody was followed for more than " (longest) " " (if longest == 1 { "day" } else { "days" }) ". " }
                    @match s.median_days {
                        Some(d) => { "Half are gone by day " (d) "." }
                        None => { "Fewer than half have left so far." }
                    }
                }
                (survival_curve(&s.survival))
            }
        }
    }
}

/// People › Retention (#619): do new users come back, week after week,
/// and how long do they stay. A block that is `None` could not be read: the
/// page says so and shows the others (#1198).
pub fn retention(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    cohorts: Option<&[RetentionRow]>,
    stay: Option<&openlens_engine::churn::Stay>,
    rhythm: Option<&openlens_engine::rhythm::Rhythm>,
) -> Markup {
    layout_in(
        "Retention",
        Some(p),
        context_bar(p.id, b, f, "/retention", false),
        html! {
            (page_head(&PageHead {
                title: "Retention",
                about: Some(html! {
                    "Whether new people come back, week after week, and how long they stay. The curve counts the logged-in people who arrived in the last 90 days, the table those who arrived in the last 8 weeks."
                }),
                line: html! {
                    @if let Some(s) = stay { strong { (compact(s.users)) } (if s.users == 1 { " person" } else { " people" }) " arrived in the last 90 days" }
                },
                actions: html! {},
            }))
            div.board.people {
                @match stay {
                    Some(s) => (how_long(s)),
                    None => p.muted { "How long people stay cannot be read now." },
                }
                @match cohorts {
                    Some(rows) => (cohort_table(rows, &f.tz)),
                    None => p.muted { "The weekly cohorts cannot be read now." },
                }
                @match rhythm {
                    Some(r) => (super::usage::rhythm_card(p.id, r)),
                    None => p.muted { "How often they use each feature cannot be read now." },
                }
            }
        },
    )
}
