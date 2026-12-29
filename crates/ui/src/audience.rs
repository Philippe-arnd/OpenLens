//! Feature flow and uptime. Moved out of `lib.rs` as is (#307); the
//! People screens (Audience, Acquisition, Churn, Revenue) live in
//! `people` (#550).

use super::*;
use openlens_engine::shares::availability;

/// Feature flow (#224): a Sankey of how sessions move between features,
/// drawn in SVG on the server, with a table view. `asked`: the view; `paths`:
/// the paths of its *Paths to success* view, `None` when they could not be
/// read.
pub fn flows(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    flow: &openlens_engine::Flow,
    features: &[(String, String)],
    asked: &openlens_engine::FlowQuery,
    paths: Option<&[openlens_engine::Journey]>,
) -> Markup {
    use openlens_engine::flows::{EXIT, SUCCESS};
    let (from, to_success) = (asked.from.as_deref(), asked.to_success);
    let label = |k: &str| -> String {
        features
            .iter()
            .find(|(key, _)| key == k)
            .map_or_else(|| k.to_owned(), |(_, n)| n.clone())
    };
    let cols = flow.steps.len().max(1);
    let (w, h, nw, gap) = (1000.0_f64, 440.0_f64, 12.0_f64, 10.0_f64);
    let total = flow
        .steps
        .iter()
        .map(|c| c.iter().map(|n| n.1).sum::<i64>())
        .max()
        .unwrap_or(1)
        .max(1) as f64;
    let scale = |col: &Vec<(String, i64)>| (h - gap * (col.len().saturating_sub(1)) as f64) / total;
    let k = flow.steps.iter().map(scale).fold(f64::INFINITY, f64::min);
    let x = |i: usize| {
        if cols == 1 {
            0.0
        } else {
            i as f64 * (w - nw - 150.0) / (cols - 1) as f64
        }
    };
    // Node boxes: (step, name) → (y, height).
    let mut boxes: std::collections::HashMap<(usize, String), (f64, f64)> =
        std::collections::HashMap::new();
    for (i, col) in flow.steps.iter().enumerate() {
        let mut y = 0.0;
        for (n, c) in col {
            let hh = (*c as f64 * k).max(2.0);
            boxes.insert((i, n.clone()), (y, hh));
            y += hh + gap;
        }
    }
    let mut out_off: std::collections::HashMap<(usize, String), f64> =
        std::collections::HashMap::new();
    let mut in_off: std::collections::HashMap<(usize, String), f64> =
        std::collections::HashMap::new();
    let mut ribbons: Vec<(String, String, String, i64, bool)> = Vec::new();
    for l in &flow.links {
        let (Some(a), Some(bx)) = (
            boxes.get(&(l.step, l.from.clone())),
            boxes.get(&(l.step + 1, l.to.clone())),
        ) else {
            continue;
        };
        let th = (l.sessions as f64 * k).max(1.0);
        let oa = out_off.entry((l.step, l.from.clone())).or_insert(0.0);
        let ob = in_off.entry((l.step + 1, l.to.clone())).or_insert(0.0);
        let (x0, x1) = (x(l.step) + nw, x(l.step + 1));
        let (y0, y1) = (a.0 + *oa, bx.0 + *ob);
        *oa += th;
        *ob += th;
        let xm = (x0 + x1) / 2.0;
        let d = format!(
            "M{x0:.1} {y0:.1}C{xm:.1} {y0:.1} {xm:.1} {y1:.1} {x1:.1} {y1:.1}L{x1:.1} {:.1}C{xm:.1} {:.1} {xm:.1} {:.1} {x0:.1} {:.1}Z",
            y1 + th,
            y1 + th,
            y0 + th,
            y0 + th
        );
        ribbons.push((d, l.from.clone(), l.to.clone(), l.sessions, l.to == EXIT));
    }
    let base = format!("/p/{}/flows", p.id);
    // The view asked for stays when a filter changes.
    let view: Vec<(&str, &str)> = from
        .map(|k| ("from", k))
        .into_iter()
        .chain(to_success.then_some(("to", "success")))
        .collect();
    layout_in(
        "Feature flow",
        Some(p),
        context_bar_kept(p.id, b, f, "/flows", &view, false),
        html! {
            div.heading { div {
                h1 { "Feature flow" }
                p.muted { "How sessions move between features, last 30 days, " strong { (f.environment) } ": "
                    (compact(flow.sessions)) " sessions, " (compact(flow.succeeded)) " reached a success event. Repeats are merged; 5 steps at most; the 8 widest per step, the rest is Other." }
                @if flow.partial { p.muted.small { "Measured on part of the sessions, each of them whole: there are more of them than one read returns. The shares hold better than the counts." } }
            } }
            nav.section-tabs aria-label="View" {
                a href=(detail_url(p.id, "/flows", f)) aria-current=[(from.is_none() && !to_success).then_some("page")] { "From the start" }
                a href=(detail_url(p.id, "/flows?to=success", f)) aria-current=[to_success.then_some("page")] { "Paths to success" }
            }
            form.filters method="get" action=(base) aria-label="After a feature" data-autosubmit {
                label { "After the feature "
                    select name="from" {
                        option value="" { "—" }
                        @for (k, n) in features { option value=(k) selected[from == Some(k.as_str())] { (n) } }
                    }
                }
                @for (k, val) in kept_filters(f, Ctx::Period, &[]) {
                    input type="hidden" name=(k) value=(val);
                }
                button type="submit" { "Show" }
            }
            section.card.wide {
                @if flow.sessions == 0 { p.muted { "No session used a feature in this window. Features come from the feature map and " code { "data-feature" } "." } }
                @else {
                    div.sankey-scroll {
                        svg.sankey viewBox={ "-2 -2 " (w + 4.0) " " (h + 4.0) } role="img" aria-label="Feature flow (the table below has the numbers)" {
                            @for (d, a, bn, n, drop) in &ribbons {
                                path class=(if *drop { "ribbon drop" } else { "ribbon" }) d=(d) { title { (label(a)) " → " (label(bn)) ": " (compact(*n)) " sessions" } }
                            }
                            @for (i, col) in flow.steps.iter().enumerate() {
                                @for (n, c) in col {
                                    @let (y, hh) = boxes.get(&(i, n.clone())).copied().unwrap_or((0.0, 0.0));
                                    @let step = format!("node s{}", i.min(4));
                                    @let cls = if n == SUCCESS { "node ok" } else if n == EXIT { "node exit" } else { step.as_str() };
                                    rect class=(cls) x=(format!("{:.1}", x(i))) y=(format!("{y:.1}")) width=(nw) height=(format!("{hh:.1}")) rx="2" { title { (label(n)) ": " (compact(*c)) } }
                                    @if hh >= 11.0 {
                                        text.slabel x=(format!("{:.1}", x(i) + nw + 5.0)) y=(format!("{:.1}", y + hh / 2.0 + 4.0)) { (label(n)) " · " (compact(*c)) }
                                    }
                                }
                            }
                        }
                    }
                    p.muted.small.flow-key {
                        span.key.step { "Feature (darker: later step)" } " "
                        span.key.ok { "Success event" } " "
                        span.key.exit { "Left the app" }
                    }
                }
            }
            @if to_success { (paths_to_success(paths, &label)) }
            @if flow.sessions > 0 {
                details.card.disclose.flow-table {
                    summary {
                        h2 { "As a table" }
                        span.muted.small { (flow.links.len()) " moves between steps" }
                        (icon("chev"))
                    }
                    div.body { div.scroll { table {
                        thead { tr { th.num scope="col" { "Step" } th scope="col" { "From" } th scope="col" { "To" } th.num scope="col" { "Sessions" } } }
                        tbody { @for l in &flow.links {
                            tr {
                                td.num { (l.step + 1) }
                                td { (label(&l.from)) }
                                td { @if l.to == EXIT { span.status.bad { "exit" } } @else if l.to == SUCCESS { span.status.good { (label(&l.to)) } } @else { (label(&l.to)) } }
                                td.num { (compact(l.sessions)) }
                            }
                        } }
                    } } }
                }
            }
        },
    )
}

/// The paths to a first success (#620, the board's "Paths to value"
/// until then): the last features users started before reaching each
/// success event for the first time; none when they could not be read.
/// `name`: a feature's name from its key.
fn paths_to_success(
    journeys: Option<&[openlens_engine::Journey]>,
    name: &dyn Fn(&str) -> String,
) -> Markup {
    html! {
        section.card.pad.stack aria-labelledby="pts-h" {
            div.section-head { h2 id="pts-h" { "Paths to success" } }
            p.muted.small { "The last features each user started in the day before reaching a success event for the first time, last 30 days: the 3 most taken per success event." }
            @match journeys {
                Some(j) => (journey_list(j, name)),
                None => p.muted { "The paths are not available right now. Reload the page in a moment." },
            }
        }
    }
}

/// Paths into a first success, one line each: the features, the success
/// event, and how many users took the path. Shared by Feature flow and a
/// feature's page.
pub(crate) fn journey_list(
    journeys: &[openlens_engine::Journey],
    name: &dyn Fn(&str) -> String,
) -> Markup {
    html! {
        @if journeys.is_empty() {
            p.muted { "No path yet. A path shows once 3 users took it to a first success; success events come from the feature map." }
        } @else {
            ul.journeys {
                @for j in journeys {
                    li {
                        @for step in &j.path { span.tag { (name(step)) } span.arrow aria-hidden="true" { "→" } }
                        span.tag.tone-good { (icon("task")) (j.success) }
                        span.muted { (compact(j.users)) " users · " (pct(j.share)) " of those who got there" }
                    }
                }
            }
        }
    }
}

/// One check as shown: (time, ok, status, ms, error).
pub type CheckRow = (String, bool, Option<i64>, Option<i64>, Option<String>);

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
    /// The figures of the last 24 h and 7 days (`24h`, `7d`): the
    /// Availability block's definition (D-145).
    pub windows: Vec<openlens_engine::slo::WindowFigure>,
    /// Planned maintenance left out of each figure, in words (#563).
    pub left_out: (Option<String>, Option<String>),
    /// The planned maintenance card (#563).
    pub maintenance: MaintenanceView,
    /// p50 and p95 response time over 24 h, ms.
    pub ms: (Option<i64>, Option<i64>),
    /// (rule, start, end, length in minutes, cause), newest first: one
    /// page of every incident (#559).
    pub incidents: Vec<(String, String, Option<String>, i64, String)>,
    /// The `before` of the next page of incidents, when there may be one.
    pub older: Option<i64>,
    /// The `before` of this page of incidents, when it is not the first.
    pub before: Option<i64>,
    /// The last checks, newest first: (time, ok, status, ms, error).
    pub last: Vec<CheckRow>,
    /// The last 90 UTC days, oldest first (#559).
    pub days: Vec<openlens_engine::commands::uptime::Day>,
    /// The last 24 hours in slots of 15 minutes (#1153).
    pub slots: Vec<openlens_engine::slo::views::Slot>,
    /// Response times over the period asked for (#1154).
    pub response: Option<openlens_engine::slo::views::ResponseTimes>,
    /// The last 12 months, day by day (#1155).
    pub calendar: Vec<openlens_engine::slo::views::Month>,
    /// The reader's time zone.
    pub tz: String,
    /// Availability over the days checked: time up over time measured,
    /// `None` until half of them is measured (D-145).
    pub days_avail: Option<f64>,
    /// Seconds measured over those days.
    pub days_measured: i64,
    /// The announcements section (#562), from [`notices`].
    pub notices: Option<Markup>,
    /// The availability card (#560), from [`availability_card`].
    pub availability: Option<Markup>,
    /// The Jobs card (#609).
    pub jobs: CheckInsView,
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

/// An availability tile's value and foot, for the last 24 hours or 7
/// days: the figure as the Availability block shows it, "—" with
/// "measuring, X of …" while too little is measured (D-145).
fn avail_texts(
    w: Option<&openlens_engine::slo::WindowFigure>,
    left_out: Option<&String>,
) -> (String, String) {
    let value = w
        .and_then(crate::slo::figure_number)
        .map_or_else(|| "—".to_owned(), |a| format!("{a}%"));
    let head = w
        .and_then(crate::slo::measuring)
        .unwrap_or_else(|| "available".to_owned());
    let foot = match left_out {
        Some(m) => format!("{head} · {m} of planned maintenance not counted"),
        None => head,
    };
    (value, foot)
}

/// The Uptime page.
pub fn uptime(p: &ProjectInfo<'_>, v: &UptimeView<'_>) -> Markup {
    use openlens_engine::commands::status_page::PublicDay;
    let days: Vec<PublicDay> = v.days.iter().map(PublicDay::of).collect();
    layout(
        "Uptime",
        Some(p),
        html! {
            div.heading { div {
                h1 { "Uptime" }
                (crate::live_screens::uptime_status(v.state, v.since.as_deref()))
                @if let Some(t) = &v.last_event { p.muted.small { "Last event received: " (t) "." } }
                @if let Some(u) = &v.url {
                    p.muted.small { "Checking " span.mono { (u) } " every minute. Down after two failed checks in a row (no answer, or HTTP 5xx)." }
                }
            } }
            @if v.url.is_none() {
                (crate::live_screens::app_address_step(p.id))
            } @else {
                // no_detail (#409): this page is the uptime detail already.
                section.tiles aria-label="Availability" {
                    @let (day_value, day_foot) = avail_texts(v.windows.iter().find(|w| w.label == "24h"), v.left_out.0.as_ref());
                    @let (week_value, week_foot) = avail_texts(v.windows.iter().find(|w| w.label == "7d"), v.left_out.1.as_ref());
                    (tile("mint", "task", "Last 24 hours", &day_value, &day_foot))
                    (tile("sky", "clock", "Last 7 days", &week_value, &week_foot))
                    (tile("violet", "bolt", "Response time", &v.ms.0.map_or_else(|| "—".into(), |m| format!("{m} ms")), &v.ms.1.map_or_else(|| "p50, last 24 hours".into(), |m| format!("p50 · p95 {m} ms"))))
                }
            }
            @if v.url.is_some() && !v.slots.is_empty() {
                section.card.wide {
                    h2 { (icon("clock")) "Last 24 hours" }
                    (crate::uptime_views::last_day(&v.slots, &v.tz))
                }
            }
            @if let Some(r) = v.response.as_ref().filter(|_| v.url.is_some()) {
                section.card.wide {
                    h2 { (icon("bolt")) "Response time" }
                    (crate::uptime_views::response_times(r, &v.tz, &|k| format!("/p/{}/uptime?range={k}{}", p.id, v.before.map_or_else(String::new, |b| format!("&before={b}")))))
                }
            }
            @if !v.days.is_empty() {
                section.card.wide {
                    h2 { (icon("pulse")) "Last 90 days" }
                    (crate::uptime_views::day_bars(&days, &|k| v.days.get(k).map(day_title), &format!("Daily availability over {} days; {}", v.days.len(), v.days_avail.map_or_else(|| if v.days_measured > 0 { "measuring".to_owned() } else { "not checked yet".to_owned() }, |a| format!("{}% available", availability(a, 2))))))
                    p.muted.small {
                        @if let Some(a) = v.days_avail { strong { (availability(a, 2)) "%" } " available over the days checked. " }
                        @else if v.days_measured > 0 { "Measuring: " (openlens_engine::maintenance::length(v.days_measured)) " checked so far, too little for a figure. " }
                    }
                    (crate::uptime_views::down_days(&days))
                    (crate::uptime_views::legend())
                }
            }
            @if v.url.is_some() && !v.calendar.is_empty() {
                section.card.wide {
                    h2 { (icon("grid")) "Last 12 months" }
                    (crate::uptime_views::calendar(&v.calendar))
                }
            }
            (check_ins_card(p, &v.jobs))
            @if let Some(a) = &v.availability { (a) }
            (crate::maintenance::maintenance_card(p.id, &v.maintenance))
            @if let Some(n) = &v.notices { (n) }
            (crate::live_screens::incidents_table(p.id, &v.incidents, v.older, v.before.is_some()))
            @if !v.last.is_empty() {
                section.card.wide {
                    h2 { (icon("clock")) "Latest checks" }
                    ul.plain-list.small { @for (t, ok, status, ms, err) in v.last.iter().take(15) {
                        li { @if *ok { span.tag.tone-good { (icon("task")) "ok" } } @else { span.tag.tone-bad { (icon("alert")) "failed" } } " " (t)
                            @if let Some(s) = status { " · HTTP " (s) } @if let Some(m) = ms { " · " (m) " ms" } @if let Some(e) = err { " · " span.muted { (e) } } }
                    } }
                }
            }
        },
    )
}
