//! The Uptime page (#256, #1373): is the app up, how much, and how much
//! time down the goal still allows; then each day, the answer time, the
//! jobs and the times without an answer. The rest is behind *More*.

use super::*;
use crate::draw::{Tone, ratio, thin_bar};
use crate::uptime_views as views;
use openlens_engine::commands::uptime::Told;
use openlens_engine::shares::availability;

/// One check as shown: (time, ok, status, ms, error).
pub type CheckRow = (String, bool, Option<i64>, Option<i64>, Option<String>);

/// A time without an answer.
#[derive(Debug, Clone, Default)]
pub struct OutageRow {
    /// What happened.
    pub cause: String,
    /// When it started, in the reader's zone.
    pub start: String,
    /// How long it lasted, or has lasted so far, in minutes.
    pub minutes: i64,
    /// It is not over.
    pub open: bool,
    /// When the users were told; none when no announcement follows it.
    pub told: Option<Told>,
}

/// What is behind *More*, read only when it is open.
#[derive(Debug, Clone, Default)]
pub struct UptimeMore {
    /// The last 24 hours in slots of 15 minutes (#1153).
    pub slots: Vec<openlens_engine::slo::views::Slot>,
    /// The last 12 months, day by day (#1155).
    pub calendar: Vec<openlens_engine::slo::views::Month>,
}

/// Uptime (#256): the app's state, availability, response times and
/// incidents.
pub struct UptimeView<'a> {
    /// `up`, `down`, `maintenance`, `unknown` or `off`.
    pub state: &'a str,
    /// Since when (a time, in the reader's zone).
    pub since: Option<String>,
    /// When production's last event arrived (a time, in the reader's
    /// zone).
    pub last_event: Option<String>,
    /// The probed URL, when the probe is on.
    pub url: Option<String>,
    /// The planned maintenance card (#563).
    pub maintenance: MaintenanceView,
    /// p50 and p95 response time over 24 h, ms.
    pub ms: (Option<i64>, Option<i64>),
    /// (rule, start, end, length in minutes, cause), newest first: one
    /// page of every incident (#559).
    pub incidents: Vec<(String, String, Option<String>, i64, String)>,
    /// The times without an answer among [`Self::incidents`].
    pub outages: Vec<OutageRow>,
    /// The announcements cannot be read: nobody knows whether the users
    /// were told.
    pub told_unread: bool,
    /// The `before` of the next page of incidents, when there may be one.
    pub older: Option<i64>,
    /// The `before` of this page of incidents, when it is not the first.
    pub before: Option<i64>,
    /// The period of the answer time, when the address names one.
    pub range: Option<&'a str>,
    /// The last checks, newest first: (time, ok, status, ms, error).
    pub last: Vec<CheckRow>,
    /// The last 90 UTC days, oldest first (#559).
    pub days: Vec<openlens_engine::commands::uptime::Day>,
    /// Response times over the period asked for (#1154).
    pub response: Option<openlens_engine::slo::views::ResponseTimes>,
    /// What is behind *More*, when it is open.
    pub more: Option<UptimeMore>,
    /// The reader's time zone.
    pub tz: String,
    /// Availability over the days checked: time up over time measured,
    /// `None` until half of them is measured (D-145).
    pub days_avail: Option<f64>,
    /// Seconds measured over those days.
    pub days_measured: i64,
    /// The announcements (#562); none when they cannot be read.
    pub notices: Option<NoticesView>,
    /// The figures of each environment and their goals (#560).
    pub availability: AvailabilityView,
    /// The Jobs card (#609).
    pub jobs: CheckInsView,
}

impl UptimeView<'_> {
    /// The page has forms for this reader: it loads again by the script of
    /// the dialogs (`data-reload`), never over what they are typing.
    pub fn has_forms(&self) -> bool {
        self.maintenance.admin || self.availability.admin || self.jobs.admin
    }

    /// The page's address with the period, the page of incidents and
    /// *More* as given.
    fn address(&self, pid: &str, range: Option<&str>, before: Option<i64>, more: bool) -> String {
        let q: Vec<String> = [
            range.map(|r| format!("range={r}")),
            before.map(|b| format!("before={b}")),
            more.then(|| "more=1".to_owned()),
        ]
        .into_iter()
        .flatten()
        .collect();
        let sep = if q.is_empty() { "" } else { "?" };
        format!("/p/{pid}/uptime{sep}{}", q.join("&"))
    }
}

/// A day bar's tooltip: the day, its availability and incidents.
fn day_title(d: &openlens_engine::commands::uptime::Day) -> String {
    match (&d.stats, d.availability) {
        (Some(s), Some(a)) => {
            let mut t = format!("{} (UTC): {}% available", d.day, availability(a, 2));
            if s.incidents > 0 {
                let n = s.incidents;
                let mins = s.down_seconds / 60;
                t.push_str(&format!(
                    ", {n} incident{}, {mins} min down",
                    if n == 1 { "" } else { "s" }
                ));
            }
            t
        }
        (Some(s), None) => format!(
            "{} (UTC): measuring, {} checked so far",
            d.day,
            openlens_engine::maintenance::length(s.measured_seconds)
        ),
        _ => format!("{} (UTC): not checked", d.day),
    }
}

/// *Day by day*: a bar per day, an up day in grey, the others by their
/// shape and colour, and the days with time down in words.
fn day_by_day(v: &UptimeView<'_>) -> Markup {
    use openlens_engine::commands::status_page::PublicDay;
    let days: Vec<PublicDay> = v.days.iter().map(PublicDay::of).collect();
    let down = days.iter().filter(|d| d.down_seconds > 0).count();
    let figure = match v.days_avail {
        Some(a) => format!("{}% available", availability(a, 2)),
        None if v.days_measured > 0 => "measuring".to_owned(),
        None => "not checked yet".to_owned(),
    };
    let label = format!(
        "Each of the last {} days: down on {down} of them; {figure}",
        days.len()
    );
    html! {
        section.card.wide.calm aria-labelledby="days-h" {
            div.section-head { h2 #days-h { "Day by day" } (views::legend()) }
            p {
                @if down == 0 && v.days_measured > 0 { "No time down in the days checked, over " (days.len()) " days. " }
                @else if down > 0 { "Down on " strong { (down) @if down == 1 { " day" } @else { " days" } } " of " (days.len()) ". " }
                @if let Some(a) = v.days_avail { strong { (availability(a, 2)) "%" } " available over the days checked." }
                @else if v.days_measured > 0 { "Measuring: " (openlens_engine::maintenance::length(v.days_measured)) " checked so far, too little for a figure." }
            }
            (views::day_bars(&days, &|k| v.days.get(k).map(day_title), &label))
            (views::down_days(&days))
        }
    }
}

/// When the users were told of an outage, in words.
fn told(o: &OutageRow, unread: bool) -> String {
    match &o.told {
        _ if unread => "Not known now".to_owned(),
        None => "Not told".to_owned(),
        Some(t) if t.minutes == 0 => "At once".to_owned(),
        Some(t) => format!("After {} min", t.minutes),
    }
}

/// Something is proposed about a recent incident.
fn offered(v: &UptimeView<'_>) -> bool {
    v.notices.as_ref().is_some_and(|n| !n.offers.is_empty())
}

/// *When it was down* (#1373): the times without an answer, and when the
/// users were told. The other alerts are in the list of incidents.
fn when_down(p: &ProjectInfo<'_>, v: &UptimeView<'_>) -> Markup {
    let most = v.outages.iter().map(|o| o.minutes).max().unwrap_or(0);
    let all = v.address(p.id, v.range, v.before, true);
    html! {
        section.card.wide aria-labelledby="down-h" {
            div.section-head {
                h2 #down-h { "When it was down" }
                a.small href={ (all) "#incidents" } { "All incidents and alerts" }
            }
            @if v.told_unread { p.muted { "The announcements cannot be read now, so nobody knows when the users were told." } }
            @if v.outages.is_empty() {
                p.muted {
                    "No time without an answer"
                    @if v.incidents.is_empty() { "." } @else { " among the " (v.incidents.len()) " incidents and alerts " (if v.before.is_some() { "of this page" } else { "listed last" }) "." }
                }
            } @else {
                div.outages-head.muted.small aria-hidden="true" { span { "What happened" } span { "Minutes down" } span { "Users told" } span { "When" } }
                ul.outages { @for o in &v.outages {
                    li {
                        strong.what { (o.cause) }
                        div.long {
                            span { strong.num { (o.minutes) } " min" @if o.open { ", " strong { "not over" } } }
                            (thin_bar(ratio(o.minutes as f64, most as f64), Tone::Worse))
                        }
                        div.told.muted.small { span.only-phone { "Users told: " } (told(o, v.told_unread)) }
                        div.when.muted.small { (o.start) }
                    }
                } }
            }
            @if let Some(n) = &v.notices { (crate::announcements::offers(p, n)) }
            @if crate::shell::viewer_is_admin() && !offered(v) {
                p { a.btn href={ "/p/" (p.id) "/uptime/announcements/new" } { "Tell your users" } }
            }
        }
    }
}

/// The answer time: the middle one, the one 95% stay under, and the curve
/// over the period asked for.
fn answer_time(p: &ProjectInfo<'_>, v: &UptimeView<'_>) -> Markup {
    html! {
        @if let Some(r) = &v.response {
            section.card aria-labelledby="answer-h" {
                h2 #answer-h { "Answer time" }
                @if let Some(mid) = v.ms.0 {
                    p { strong { (mid) " ms" } " is the middle answer of the last 24 hours."
                        @if let Some(most) = v.ms.1 { " 95% of the answers come under " strong { (most) " ms" } "." } }
                }
                (views::response_times(r, &v.tz, &|k| v.address(p.id, Some(k), v.before, v.more.is_some())))
            }
        }
    }
}

/// *More*, folded by a link: the page loads again every minute, which would
/// close it.
fn more(p: &ProjectInfo<'_>, v: &UptimeView<'_>, checked: bool) -> Markup {
    // An older page of incidents is in here: closing it leaves that page.
    let to = if v.more.is_some() {
        v.address(p.id, v.range, None, false)
    } else {
        v.address(p.id, v.range, v.before, true)
    };
    html! {
        section.card.wide #more aria-label="More" {
            // Said without a check too: an app that sends nothing any more.
            @if let Some(t) = &v.last_event { p.muted.small { "Last event received: " (t) "." } }
            (crate::page_parts::fold_link(&format!("{to}#more"), "More", v.more.is_some()))
            @if v.more.is_none() {
                p.muted.small { "The last 24 hours, 12 months, the latest checks, every period and environment, planned maintenance, announcements, all incidents and alerts." }
            }
        }
        @if let Some(m) = &v.more {
            @if checked && !m.slots.is_empty() {
                section.card.wide.calm {
                    h2 { "Last 24 hours" }
                    (views::last_day(&m.slots, &v.tz))
                }
            }
            @if checked && !m.calendar.is_empty() {
                section.card.wide.calm {
                    h2 { "Last 12 months" }
                    (views::calendar(&m.calendar))
                }
            }
            (crate::live_screens::incidents_table(&v.incidents, &pages(p, v)))
            @if !v.last.is_empty() {
                section.card.wide {
                    h2 { "Latest checks" }
                    ul.plain-list.small { @for (t, ok, status, ms, err) in v.last.iter().take(15) {
                        li { (crate::rows::state(if *ok { "Answered" } else { "Failed" }, if *ok { Tone::Quiet } else { Tone::Worse })) " " (t)
                            @if let Some(s) = status { " · HTTP " (s) } @if let Some(m) = ms { " · " (m) " ms" } @if let Some(e) = err { " · " span.muted { (e) } } }
                    } }
                }
            }
            (availability_card(&v.availability))
            (crate::maintenance::maintenance_card(p.id, &v.maintenance))
            @match &v.notices {
                Some(n) => (notices(p, n)),
                None => section.card.wide { h2 { "Announcements" } p.muted { "They cannot be read now." } },
            }
        }
    }
}

/// The links of the list of incidents, *More* and the period kept.
fn pages(p: &ProjectInfo<'_>, v: &UptimeView<'_>) -> Vec<(String, &'static str)> {
    let to = |before| format!("{}#incidents", v.address(p.id, v.range, before, true));
    let newest = v.before.map(|_| (to(None), "Newest incidents"));
    let older = v.older.map(|b| (to(Some(b)), "Older incidents"));
    newest.into_iter().chain(older).collect()
}

/// The Uptime page.
pub fn uptime(p: &ProjectInfo<'_>, v: &UptimeView<'_>) -> Markup {
    // The checks of before stay readable when the address goes away.
    let checked = v.url.is_some() || v.days_measured > 0;
    let admin = v.maintenance.admin;
    layout(
        "Uptime",
        Some(p),
        html! {
            (crate::page_head(&crate::PageHead {
                title: "Uptime",
                about: Some(html! { "Up means the app answers without an error. It is down after two failed checks in a row: no answer, or HTTP 5xx. Time without a check counts neither way." }),
                line: html! {
                    @if let (Some(s), true) = (&v.since, v.state == "up") { "Up since " (s) ". " }
                    @if let Some(u) = &v.url { span.mono { (u) } " is checked every minute." }
                },
                actions: html! {
                    @if admin { button.btn type="button" popovertarget="plan-maintenance" { "Plan maintenance" } }
                },
            }))
            @if v.state != "up" || v.since.is_none() { (crate::live_screens::uptime_status(v.state, v.since.as_deref())) }
            @if v.url.is_none() { (crate::live_screens::app_address_step(p.id)) }
            @if checked || v.availability.repair.is_some() { (crate::slo::how_much(&v.availability)) }
            @if checked && !v.days.is_empty() { (day_by_day(v)) }
            div.grid.even data-reload=[v.has_forms().then_some("60")] {
                @if checked { (answer_time(p, v)) }
                (check_ins_card(p, &v.jobs))
            }
            @if checked || !v.outages.is_empty() || offered(v) { (when_down(p, v)) }
            (more(p, v, checked))
            @if admin { (crate::maintenance::plan_dialog(p.id, &v.maintenance)) }
            @if v.availability.admin { (crate::slo::target_dialog(p.id, &v.availability)) }
        },
    )
}

#[cfg(test)]
#[path = "uptime_page_tests.rs"]
mod tests;
