//! The board's charts: the daily curves (#1059), the tiles' sparklines
//! and the Trends card, and the retention line. Every length is an SVG
//! attribute and every shade a class (the CSP forbids `style`). The
//! Trends card picks its metric with radio buttons and CSS, and shows a
//! day's values on hover with CSS: no script, and a table of the same
//! numbers one click away.

use crate::*;
use openlens_engine::ranges::Range;
use openlens_engine::{CurveDay, Curves, ReleaseMarker};

/// A number with one decimal, for an SVG attribute.
fn n1(v: f64) -> String {
    format!("{v:.1}")
}

/// The runs of consecutive values of `points`: a day without a value
/// breaks the line rather than drawing it at zero.
fn runs(points: &[Option<f64>]) -> Vec<Vec<(usize, f64)>> {
    let mut out: Vec<Vec<(usize, f64)>> = Vec::new();
    let mut open = false;
    for (i, p) in points.iter().enumerate() {
        match p.filter(|v| v.is_finite()) {
            Some(v) => {
                match out.last_mut().filter(|_| open) {
                    Some(run) => run.push((i, v)),
                    None => out.push(vec![(i, v)]),
                }
                open = true;
            }
            None => open = false,
        }
    }
    out
}

/// The days of `days` (`YYYY-MM-DD`) on which `releases` were first seen:
/// `(index of the day, names)`, days without one left out (D-161).
pub(super) fn release_days<'a>(
    days: &[&str],
    releases: &'a [ReleaseMarker],
) -> Vec<(usize, Vec<&'a str>)> {
    days.iter()
        .enumerate()
        .filter_map(|(i, day)| {
            let names: Vec<&str> = releases
                .iter()
                .filter(|r| r.first_seen.get(..10) == Some(*day))
                .map(|r| r.release.as_str())
                .collect();
            (!names.is_empty()).then_some((i, names))
        })
        .collect()
}

/// The releases the board's window marks (D-161).
pub(super) fn window_releases(b: &Board) -> &[ReleaseMarker] {
    b.window
        .as_ref()
        .map(|w| w.releases_in_window.as_slice())
        .unwrap_or_default()
}

/// A small curve of `points`, `w` × `h`, with a dashed line on the days
/// `marks` (releases) and a dot on the last value: a tile's or a
/// feature's last days (#1059). Nothing with fewer than two values. It
/// is decoration: the number beside it says the value, so screen readers
/// skip it.
pub(crate) fn sparkline(points: &[Option<f64>], marks: &[usize], w: f64, h: f64) -> Markup {
    let runs = runs(points);
    let vals: Vec<f64> = runs.iter().flatten().map(|p| p.1).collect();
    if vals.len() < 2 {
        return html! {};
    }
    let lo = vals.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let pad = 3.0;
    let n = points.len().max(2) as f64;
    let x = |i: usize| pad + i as f64 * (w - 2.0 * pad) / (n - 1.0);
    let y = |v: f64| {
        if hi > lo {
            h - pad - (v - lo) / (hi - lo) * (h - 2.0 * pad)
        } else {
            h / 2.0
        }
    };
    let last = runs.last().and_then(|r| r.last()).copied();
    html! {
        svg.spl width=(w) height=(h) viewBox={ "0 0 " (w) " " (h) } aria-hidden="true" focusable="false" {
            @for i in marks {
                line.rel x1=(n1(x(*i))) x2=(n1(x(*i))) y1="0" y2=(h) {}
            }
            @for run in &runs {
                polyline points=(run.iter().map(|(i, v)| format!("{},{}", n1(x(*i)), n1(y(*v)))).collect::<Vec<_>>().join(" ")) {}
            }
            @if let Some((i, v)) = last {
                circle cx=(n1(x(i))) cy=(n1(y(v))) r="3" {}
            }
        }
    }
}

/// A tile's sparkline: `of` on each day of the curves, with the window's
/// releases marked; nothing without curves.
pub(super) fn tile_curve(b: &Board, of: fn(&CurveDay) -> Option<f64>) -> Markup {
    let Some(c) = &b.curves else {
        return html! {};
    };
    let days: Vec<&str> = c.series.iter().map(|d| d.day.as_str()).collect();
    let marks: Vec<usize> = release_days(&days, window_releases(b))
        .into_iter()
        .map(|(i, _)| i)
        .collect();
    let points: Vec<Option<f64>> = c.series.iter().map(of).collect();
    sparkline(&points, &marks, 150.0, 30.0)
}

/// One metric of the Trends card.
struct Metric {
    name: &'static str,
    /// Its value on a day, on the display scale (a share in percent).
    of: fn(&CurveDay) -> Option<f64>,
    /// The 95% range of a day's share (#1097); none for a metric that is
    /// not one.
    range: fn(&CurveDay) -> Option<Range>,
    /// Its unit after the number.
    unit: &'static str,
    /// Decimals shown (0: a count).
    decimals: usize,
}

impl Metric {
    fn show(&self, v: f64) -> String {
        if self.decimals == 0 {
            compact(v.round() as i64)
        } else if self.unit == "%" {
            pct(v / 100.0)
        } else {
            format!("{v:.*}{}", self.decimals, self.unit)
        }
    }
}

/// The Trends card's metrics: the tiles that have a daily curve.
fn metrics(b: &Board) -> [Metric; 4] {
    [
        Metric {
            name: "Active users",
            of: |d| Some(d.users as f64),
            range: |_| None,
            unit: "",
            decimals: 0,
        },
        Metric {
            name: "Sessions with errors",
            of: |d| d.error_rate().map(|r| r * 100.0),
            range: CurveDay::error_range,
            unit: "%",
            decimals: 1,
        },
        Metric {
            name: b.sessions.value.label(),
            of: |d| d.value.rate.map(|r| r * 100.0),
            range: |d| d.value.rate_range,
            unit: "%",
            decimals: 1,
        },
        Metric {
            name: "Page load",
            of: |d| d.lcp_p75.map(|v| v / 1000.0),
            range: |_| None,
            unit: " s",
            decimals: 1,
        },
    ]
}

/// The chart's drawing box and plot area.
const TW: f64 = 640.0;
const TH: f64 = 220.0;
const X0: f64 = 44.0;
const X1: f64 = 560.0;
const YT: f64 = 10.0;
const YB: f64 = 190.0;

/// A round step for four grid lines up to `top`.
fn nice_step(top: f64, whole: bool) -> f64 {
    let raw = (top / 4.0).max(1e-9);
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .iter()
        .map(|k| k * mag)
        .find(|s| *s >= raw)
        .unwrap_or(10.0 * mag);
    if whole { step.max(1.0).ceil() } else { step }
}

/// A day as the chart's axis says it: "Mon 14", or "14 Dec" on a long
/// window.
fn day_label(day: &str, long: bool, fmt_long: &str) -> String {
    chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").map_or_else(
        |_| day.to_owned(),
        |d| d.format(if long { fmt_long } else { "%a %-d" }).to_string(),
    )
}

/// What the two lines are: whole days from midnight, the last ones and
/// as many before them (#1059), whatever window the tiles read.
fn names(c: &Curves) -> (String, String) {
    let days = if c.days == 1 {
        "day".to_owned()
    } else {
        format!("{} days", c.days)
    };
    (format!("Last {days}"), format!("The {days} before"))
}

/// A day's 95% range beside its share in the table (#1097).
fn table_range(m: &Metric, d: Option<&CurveDay>) -> Markup {
    html! {
        @if let Some(r) = d.and_then(m.range) {
            " " span.muted.small { "(" (range_words(r)) ")" }
        }
    }
}

/// One metric's chart: the window solid, the days before dashed, the
/// releases as marker lines, a band for the 95% range of a share, and per
/// day a hover card; then the same numbers as a table.
fn chart(
    m: &Metric,
    c: &Curves,
    rel: &[(usize, Vec<&str>)],
    (now, before): (&str, &str),
) -> Markup {
    let cur: Vec<Option<f64>> = c.current().iter().map(m.of).collect();
    let prev: Vec<Option<f64>> = c.previous().iter().map(m.of).collect();
    let all: Vec<f64> = cur.iter().chain(&prev).flatten().copied().collect();
    if all.is_empty() {
        return html! { p.muted { "No " (m.name.to_lowercase()) " measured in these days." } };
    }
    let n = c.days.max(1);
    // All zeros still get a scale: the line lies on the baseline.
    let top = all.iter().copied().fold(0.0, f64::max);
    let step = nice_step(if top > 0.0 { top } else { 1.0 }, m.decimals == 0);
    let ymax = step * 4.0;
    let dx = if n > 1 {
        (X1 - X0) / (n - 1) as f64
    } else {
        0.0
    };
    let x = |i: usize| {
        if n > 1 {
            X0 + i as f64 * dx
        } else {
            (X0 + X1) / 2.0
        }
    };
    let y = |v: f64| YB - v / ymax * (YB - YT);
    let tick = |v: f64| {
        let d = if step >= 1.0 {
            0
        } else if step >= 0.1 {
            1
        } else {
            2
        };
        format!("{v:.d$}{}", if m.decimals == 0 { "" } else { m.unit })
    };
    let days: Vec<&str> = c.current().iter().map(|d| d.day.as_str()).collect();
    let long = n > 7;
    let every = n.div_ceil(7);
    let paths = |pts: &[Option<f64>]| -> Vec<String> {
        runs(pts)
            .iter()
            .map(|r| {
                r.iter()
                    .map(|(i, v)| format!("{},{}", n1(x(*i)), n1(y(*v))))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    };
    // The window's 95% ranges as a band (#1097), cut at the chart's top: a
    // quiet day's range would flatten the line. The table has it whole.
    let (low, high): (Vec<Option<f64>>, Vec<Option<f64>>) = c
        .current()
        .iter()
        .map(|d| {
            let r = (m.range)(d);
            (r.map(|r| r.low * 100.0), r.map(|r| r.high * 100.0))
        })
        .unzip();
    let at = |i: usize, v: f64| format!("{},{}", n1(x(i)), n1(y(v.min(ymax))));
    let bands: Vec<String> = runs(&high)
        .iter()
        .zip(&runs(&low))
        .map(|(up, down)| {
            up.iter()
                .chain(down.iter().rev())
                .map(|(i, v)| at(*i, *v))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    let last = |pts: &[Option<f64>]| runs(pts).last().and_then(|r| r.last()).copied();
    // The end labels, kept apart.
    let (lc, lp) = (last(&cur), last(&prev));
    let (mut cy, mut py) = (lc.map_or(0.0, |p| y(p.1)), lp.map_or(0.0, |p| y(p.1)));
    if lc.is_some() && lp.is_some() && (cy - py).abs() < 14.0 {
        let mid = (cy + py) / 2.0;
        let up = if cy <= py { -1.0 } else { 1.0 };
        cy = mid + up * 7.0;
        py = mid - up * 7.0;
    }
    let shown = |v: Option<f64>| v.map_or_else(|| "—".to_owned(), |v| m.show(v));
    let when: Vec<String> = rel
        .iter()
        .filter_map(|(i, _)| days.get(*i))
        .map(|d| day_label(d, true, "%-d %b"))
        .collect();
    let aria = format!(
        "{}, {} against {}. Ends at {}, against {}.{}",
        m.name,
        now.to_lowercase(),
        before.to_lowercase(),
        shown(lc.map(|p| p.1)),
        shown(lp.map(|p| p.1)),
        if when.is_empty() {
            String::new()
        } else {
            format!(" Releases on {}.", when.join(", "))
        }
    );
    let tip_w = 170.0;
    html! {
        svg.tchart viewBox={ "0 0 " (TW) " " (TH) } role="img" aria-label=(aria) {
            @for k in 0..5 {
                @let v = step * k as f64;
                line.grid x1=(X0) x2=(X1) y1=(n1(y(v))) y2=(n1(y(v))) {}
                text x="36" y=(n1(y(v) + 4.0)) text-anchor="end" { (tick(v)) }
            }
            @for (i, d) in days.iter().enumerate() {
                @if !long || i % every == 0 || i + 1 == n {
                    text x=(n1(x(i))) y="210" text-anchor="middle" { (day_label(d, long, "%-d %b")) }
                }
            }
            @for (k, (i, names)) in rel.iter().enumerate() {
                g.rel {
                    title { (days.get(*i).map_or(String::new(), |d| day_label(d, true, "%-d %b"))) ": " (names.join(", ")) }
                    line x1=(n1(x(*i))) x2=(n1(x(*i))) y1="6" y2=(YB) {}
                    @if k + 1 == rel.len() {
                        @let label = format!(
                            "{} · {}",
                            days.get(*i).map_or(String::new(), |d| day_label(d, true, "%-d %b")),
                            match names.as_slice() { [one] => (*one).to_owned(), many => format!("{} releases", many.len()) }
                        );
                        @let right = x(*i) > X1 - 120.0;
                        text x=(n1(x(*i) + if right { -4.0 } else { 4.0 })) y="2" text-anchor=(if right { "end" } else { "start" }) { (label) }
                    }
                }
            }
            @for pts in &bands { polygon.band points=(pts) {} }
            @for pts in paths(&prev) { polyline.prev points=(pts) {} }
            @for pts in paths(&cur) { polyline.cur points=(pts) {} }
            @if let Some((_, v)) = lc { text.end x="568" y=(n1(cy + 4.0)) { (m.show(v)) } }
            @if let Some((_, v)) = lp { text x="568" y=(n1(py + 4.0)) { (m.show(v)) } }
            @for (i, d) in days.iter().enumerate() {
                @let tx = (x(i) - tip_w / 2.0).clamp(0.0, TW - tip_w);
                g.hv {
                    rect.hit x=(n1(if n > 1 { x(i) - dx / 2.0 } else { X0 })) y="0" width=(n1(if n > 1 { dx } else { X1 - X0 })) height="196" fill="transparent" {}
                    line.hl x1=(n1(x(i))) x2=(n1(x(i))) y1="6" y2=(YB) {}
                    @if let Some(Some(v)) = prev.get(i) { circle.hp cx=(n1(x(i))) cy=(n1(y(*v))) r="4" {} }
                    @if let Some(Some(v)) = cur.get(i) { circle.hc cx=(n1(x(i))) cy=(n1(y(*v))) r="4" {} }
                    rect.tip x=(n1(tx)) y="8" width=(tip_w) height="62" rx="8" {}
                    text.tip-d x=(n1(tx + 12.0)) y="28" { (day_label(d, true, "%a %-d %b")) }
                    text.tip-v x=(n1(tx + 12.0)) y="46" { (now) }
                    text.tip-v.b x=(n1(tx + tip_w - 12.0)) y="46" text-anchor="end" { (shown(cur.get(i).copied().flatten())) }
                    text.tip-v x=(n1(tx + 12.0)) y="62" { "Before" }
                    text.tip-v x=(n1(tx + tip_w - 12.0)) y="62" text-anchor="end" { (shown(prev.get(i).copied().flatten())) }
                }
            }
        }
        details {
            summary.small.muted { "Show as a table" }
            table {
                thead { tr { th scope="col" { "Day" } th.num scope="col" { (now) } th.num scope="col" { (before) } } }
                tbody {
                    @for (i, d) in days.iter().enumerate() {
                        tr {
                            th scope="row" { (day_label(d, true, "%a %-d %b")) }
                            td.num { (shown(cur.get(i).copied().flatten())) (table_range(m, c.current().get(i))) }
                            td.num { (shown(prev.get(i).copied().flatten())) (table_range(m, c.previous().get(i))) }
                        }
                    }
                }
            }
        }
    }
}

/// The Trends card (#1059): one metric at a time, the window against the
/// days before it, the releases marked. The metric is a radio button
/// styled as a tab; without CSS every chart shows, one under the other.
/// The timeline's marks of these days are listed under it, with its link.
pub(super) fn trends(pid: &str, b: &Board, marks: &[Mark]) -> Markup {
    let days: Vec<&str> = b
        .curves
        .as_ref()
        .map(|c| c.current().iter().map(|d| d.day.as_str()).collect())
        .unwrap_or_default();
    // The timeline's marks of these days (changes, notes, alerts), listed
    // under the chart.
    let on: Vec<&Mark> = marks
        .iter()
        .filter(|m| days.contains(&m.day.as_str()))
        .take(8)
        .collect();
    let timeline = !shared() && !on.is_empty();
    html! {
        section.card.pad.stack aria-labelledby="trend-h" {
            div.section-head {
                h2 id="trend-h" { "Trends" } // no_detail: each metric's tile above opens its page
                @if timeline { a.small href={ "/p/" (pid) "/timeline" } { "Timeline" } }
            }
            @match &b.curves {
                None => p.muted {
                    @if b.window.as_ref().is_some_and(|w| w.days > openlens_engine::board_curves::MAX_DAYS) {
                        "Daily curves are drawn for a period of up to "
                        (openlens_engine::board_curves::MAX_DAYS) " days: pick a shorter one to see them."
                    } @else {
                        "No daily curve for this board yet."
                    }
                },
                Some(c) => {
                    @let (now, before) = names(c);
                    @let rel = release_days(&days, window_releases(b));
                    div.tr {
                        @for (i, m) in metrics(b).iter().enumerate() {
                            input.sr-only type="radio" name="trend" id={ "tr-" (i) } checked[i == 0];
                            label for={ "tr-" (i) } { (m.name) }
                        }
                        p.legend aria-hidden="true" {
                            span { svg width="18" height="8" { line.cur x1="0" x2="18" y1="4" y2="4" {} } (now) }
                            span { svg width="18" height="8" { line.prev x1="0" x2="18" y1="4" y2="4" {} } (before) }
                            span { svg width="10" height="12" { line.rel x1="5" x2="5" y1="0" y2="12" {} } "Releases" }
                        }
                        @for m in metrics(b).iter() {
                            div { (chart(m, c, &rel, (&now, &before))) }
                        }
                    }
                    p.muted.small { "Whole days from midnight in the board's time zone, today so far. The band is the 95% range of a share: the fewer sessions that day, the wider." }
                }
            }
            @if !on.is_empty() {
                div.markers {
                    @for m in &on {
                        @let kind = if m.kind == "alert" { "alert" } else if m.kind == "release" { "release" } else { "change" };
                        span class={ "marker " (kind) } { i aria-hidden="true" {} (m.day) ": " (m.text) }
                    }
                }
            }
        }
    }
}

/// A share as a bar and its number (the bar's width is an SVG attribute).
pub(crate) fn barcell(frac: f64) -> Markup {
    bar_with(frac, &pct(frac))
}

/// A bar filled to `frac` (0..1) followed by `text` (a count, a share):
/// the width is an SVG attribute, as the CSP forbids inline styles.
pub(crate) fn bar_with(frac: f64, text: &str) -> Markup {
    let w = (frac.clamp(0.0, 1.0) * 100.0).max(1.5);
    html! {
        div.barcell {
            svg viewBox="0 0 100 6" preserveAspectRatio="none" aria-hidden="true" focusable="false" {
                rect.bg width="100" height="6" rx="3" {}
                rect.fg width=(format!("{w:.1}")) height="6" rx="3" {}
            }
            span.num { (text) }
        }
    }
}

/// A share's shade, in tenths (`p0`…`p10`): the cell's class.
pub(crate) fn tenth(share: f64) -> u8 {
    (share.clamp(0.0, 1.0) * 10.0).round() as u8
}

/// Week-`week` return of every cohort that has lived it, oldest to
/// newest: the cohorts between the two the line names. Nothing for two
/// cohorts or fewer (the line already says both).
fn cohort_bars(
    rows: &[openlens_engine::RetentionRow],
    week: usize,
    label: &dyn Fn(&str) -> String,
) -> Markup {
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

/// Do they come back (#619): one line, week-N return of the oldest and
/// the newest complete cohorts and which way it went (the engine picks
/// them), and the link to People › Retention, which holds the table.
pub(super) fn retention_line(pid: &str, f: &Filters, b: &Board) -> Markup {
    // "5 Oct": the week a cohort was first seen.
    let cohort = |w: &str| {
        chrono::NaiveDate::parse_from_str(w, "%Y-%m-%d")
            .map_or_else(|_| w.to_owned(), |d| d.format("%-d %b").to_string())
    };
    html! {
        section.card.pad.stack aria-labelledby="ret-h" {
            div.section-head {
                h2 id="ret-h" { (to(&detail_url(pid, "/retention", f), "Do they come back?")) }
            }
            @match &b.retention_trend {
                Some(t) => {
                    p {
                        "Week " (t.week) ": " strong { (pct(t.oldest.1)) } " of the " (cohort(&t.oldest.0)) " cohort, "
                        strong { (pct(t.newest.1)) } " of the " (cohort(&t.newest.0)) " cohort"
                        @match t.trend {
                            Some(openlens_engine::Trend::Falling) => { " " span.tag.tone-warn { (icon("down")) "Falling" } }
                            Some(openlens_engine::Trend::Rising) => { " " span.tag.tone-good { (icon("up")) "Rising" } }
                            None => { " " span.muted { "(no change)" } }
                        }
                    }
                    (cohort_bars(&b.retention, t.week, &cohort))
                },
                None => p.muted {
                    "Not enough complete cohorts yet: the line compares two weekly cohorts once the same week after their first has fully passed for both."
                },
            }
        }
    }
}
