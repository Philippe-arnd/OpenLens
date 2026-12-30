//! Retention (#619): the weekly cohorts and the line that sums them up,
//! moved from Home, which links here (#1198), and how long users
//! stay, drawn as a survival curve (it was a list of days on Churn).

use super::{card, head};
use crate::board::tenth;
use crate::*;
use openlens_engine::RetentionRow;

/// Week-`week` return of every cohort that has lived it, oldest to
/// newest: the cohorts between the two the line names. Nothing for two
/// cohorts or fewer (the line already says both).
fn cohort_bars(rows: &[RetentionRow], week: usize, label: &dyn Fn(&str) -> String) -> Markup {
    let mut done: Vec<(&str, f64)> = rows
        .iter()
        .filter(|r| r.users > 0 && r.weeks.len() > week)
        .filter_map(|r| Some((r.week.as_str(), *r.weeks.get(week.checked_sub(1)?)?)))
        .collect();
    done.sort_by(|a, b| a.0.cmp(b.0));
    if done.len() < 3 {
        return html! {};
    }
    let max = done.iter().map(|d| d.1).fold(0.0_f64, f64::max).max(0.01);
    let (w, h, gap) = (280.0, 40.0, 4.0);
    let n = done.len() as f64;
    let bw = (w - gap * (n - 1.0)) / n;
    html! {
        svg.spark.cohorts viewBox={ "0 0 " (w) " " (h) } role="img" preserveAspectRatio="none"
            aria-label={ "Week " (week) " return of each cohort, oldest to newest" } {
            @for (i, (first, share)) in done.iter().enumerate() {
                @let bh = (share / max * (h - 2.0)).max(2.0);
                rect class=(if i + 1 == done.len() { "bar now" } else { "bar" })
                    x=(format!("{:.1}", i as f64 * (bw + gap))) y=(format!("{:.1}", h - bh))
                    width=(format!("{bw:.1}")) height=(format!("{bh:.1}")) rx="2" {
                    title { (label(first)) " cohort: " (pct(*share)) " back in week " (week) }
                }
            }
        }
    }
}

/// "5 Oct": the week a cohort was first seen.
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
/// them), then the cohorts between the two.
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
                (cohort_bars(rows, t.week, &cohort))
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
    card(
        "coh-h",
        "Do they come back?",
        html! { span.muted.small { "Weekly cohorts, last 8 weeks" } },
        html! {
            @if rows.is_empty() || cols == 0 {
                p.muted { "No cohort has a week behind it yet: a cohort is the users first seen in one week, and it shows here once the next week has started." }
            } @else {
                (trend(cohorts))
                div.scroll {
                    table.heat {
                        thead { tr {
                            th scope="col" { "First seen (week of)" }
                            (th_num("Users"))
                            @for k in 1..=cols { th.c scope="col" { "Week " (k) } }
                        } }
                        tbody { @for r in &rows {
                            tr {
                                th.mono scope="row" { (r.week) }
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
            p.muted.small { "The share of each week's new users active again N weeks later. The last week of each row, with a dashed line around it, is still running. Weeks start on Monday (" (tz) ")." }
        },
    )
}

/// The survival curve's drawing box and margins (room for the labels).
const KM_W: f64 = 560.0;
const KM_H: f64 = 180.0;
const KM_LEFT: f64 = 40.0;
const KM_RIGHT: f64 = 12.0;
const KM_TOP: f64 = 8.0;
const KM_BOTTOM: f64 = 22.0;

/// The share still active N days after the first visit (Kaplan–Meier), as
/// a step line: the share holds until the next measured day, then drops.
/// Every length is an SVG attribute (the CSP forbids `style`); the
/// `<desc>` lists every point for screen readers.
fn survival_curve(points: &[(i64, f64)]) -> Markup {
    let end = points.iter().map(|p| p.0).max().unwrap_or(0).max(1);
    let last = end as f64;
    // The last day has its label too, when no other one is beside it.
    let labelled = |d: i64| d % 30 == 0 || (d == end && d % 30 > end / 8);
    let (pw, ph) = (KM_W - KM_LEFT - KM_RIGHT, KM_H - KM_TOP - KM_BOTTOM);
    let x = |d: i64| KM_LEFT + d.max(0) as f64 / last * pw;
    let y = |s: f64| KM_TOP + (1.0 - s.clamp(0.0, 1.0)) * ph;
    let path: String = points
        .iter()
        .enumerate()
        .map(|(i, (d, s))| {
            if i == 0 {
                format!("M{:.1} {:.1}", x(*d), y(*s))
            } else {
                format!(" H{:.1} V{:.1}", x(*d), y(*s))
            }
        })
        .collect();
    let desc: Vec<String> = points
        .iter()
        .map(|(d, s)| format!("day {d}: {}", pct(*s)))
        .collect();
    let (x0, x1) = (KM_LEFT, KM_W - KM_RIGHT);
    html! {
        svg.survival viewBox={ "0 0 " (KM_W) " " (KM_H) } role="img" aria-labelledby="km-t km-d" {
            title id="km-t" { "Share of users still active, by days since their first visit" }
            desc id="km-d" { (desc.join(", ")) }
            @for s in [1.0, 0.5, 0.0] {
                line.grid x1=(x0) x2=(x1) y1=(format!("{:.1}", y(s))) y2=(format!("{:.1}", y(s))) {}
                text x=(KM_LEFT - 6.0) y=(format!("{:.1}", y(s) + 4.0)) text-anchor="end" { (format!("{:.0}%", s * 100.0)) }
            }
            @for (d, _) in points.iter().filter(|p| labelled(p.0)) {
                text x=(format!("{:.1}", x(*d))) y=(KM_H - 6.0) text-anchor="middle" { "day " (d) }
            }
            path.km d=(path) {}
            @for (d, s) in points {
                circle cx=(format!("{:.1}", x(*d))) cy=(format!("{:.1}", y(*s))) r="3" { title { "Day " (d) ": " (pct(*s)) " still active" } }
            }
        }
    }
}

/// How long users stay: the curve, and its key points in words.
fn how_long(s: &openlens_engine::churn::Stay) -> Markup {
    let at = |day: i64| s.survival.iter().find(|p| p.0 == day).map(|p| p.1);
    // The end of the curve comes last, once it is past the others.
    let longest = s.followed_days.unwrap_or(0);
    let end = if longest > 60 { longest } else { 90 };
    let key = [7, 30, 60, end].map(|d| (d, at(d)));
    let of_100 = |share: f64| (share * 100.0).round() as i64;
    card(
        "stay-h",
        "How long they stay",
        html! {},
        html! {
            @if s.users == 0 || s.survival.is_empty() {
                p.muted { "Nobody to follow yet: the curve counts the logged-in users whose first visit is in the last 90 days." }
            } @else {
                p {
                    @if let Some(share) = at(30) { "After 30 days, " strong { (of_100(share)) " of 100" } " are still here. " }
                    @else { "After 30 days: not known yet, nobody was followed for more than " (longest) " " (if longest == 1 { "day" } else { "days" }) ". " }
                    @match s.median_days {
                        Some(d) => { "Half are gone by day " (d) "." }
                        None => { "Fewer than half have left so far." }
                    }
                }
                (survival_curve(&s.survival))
                dl.stay-values { @for (d, share) in &key { div { dt { "After " (d) " days" } dd {
                    @if let Some(share) = share { (pct(*share)) } @else { span.muted { "Not known yet" } }
                } } } }
                p.muted.small { "Share still active N days after their first visit (Kaplan–Meier: users who joined recently count only for the days they could have stayed). A user has left after " (s.window) " days without using the app. Only users whose first visit is in the last 90 days are counted. The curve stops at the longest time that one of them was followed." }
            }
        },
    )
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
            div.board.people {
                (head("Retention", html! {
                    @if let Some(s) = stay { strong { (compact(s.users)) } (if s.users == 1 { " person" } else { " people" }) " arrived in the last 90 days. " }
                    "Whether new users come back, week after week, and how long they stay, in " strong { (f.environment) } ". The cohorts: users first seen in the last 8 weeks. The curve: logged-in users first seen in the last 90 days."
                }))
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
                p.small { a href=(detail_url(p.id, "/audience", f)) { "Who came, who left and how many days →" } }
                p.small { a href=(detail_url(p.id, "/churn", f)) { "Who leaves, and when →" } }
            }
        },
    )
}
