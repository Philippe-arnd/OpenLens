//! The uptime drawings of the status pages and the Uptime page (D-199):
//! one SVG renderer for the three, without script or inline style. A state
//! has its own shape as well as its colour, and each drawing has its text
//! next to it.

use maud::{Markup, html};
use openlens_engine::commands::status_page::PublicDay;
use openlens_engine::maintenance::length;
use openlens_engine::shares::availability;
use openlens_engine::slo::views::{Month, RANGES, ResponsePoint, ResponseTimes, SLOT_SECS, Slot};

/// A whole day, in seconds.
const DAY_SECS: i64 = 86_400;

/// `14:02` in `tz` (an unknown zone reads as UTC).
fn clock(t: i64, tz: &str) -> String {
    let tz: chrono_tz::Tz = tz.parse().unwrap_or(chrono_tz::UTC);
    chrono::DateTime::from_timestamp(t, 0).map_or_else(String::new, |d| {
        d.with_timezone(&tz).format("%H:%M").to_string()
    })
}

/// The shape of a state, `k` bars from the left, in a box 10 wide and 28
/// high: full (up), cut once (partial), cut twice (down), a block in the
/// middle (maintenance) or a low mark (not measured).
fn shape(state: &str, k: usize) -> String {
    let x = 10 * k;
    let pieces: &[(u8, u8)] = match state {
        "up" => &[(0, 28)],
        "partial" => &[(0, 10), (14, 14)],
        "down" => &[(0, 6), (11, 6), (22, 6)],
        "maintenance" => &[(8, 12)],
        _ => &[(23, 5)],
    };
    pieces
        .iter()
        .map(|(y, h)| format!("M{x} {y}h8v{h}h-8z"))
        .collect()
}

/// One bar: its state and, where there is something to say, its tooltip.
pub(crate) type Bar = (&'static str, Option<String>);

/// Bars side by side over the full width, room for `columns` of them.
/// `class` names each bar with a tooltip; the others are drawn together.
/// `label` is the text equivalent.
pub(crate) fn bars(bars: &[Bar], columns: usize, class: &str, label: &str) -> Markup {
    let mut plain: Vec<(&str, String)> = Vec::new();
    for (k, (state, title)) in bars.iter().enumerate() {
        if title.is_some() {
            continue;
        }
        let d = shape(state, k);
        match plain.iter().position(|p| p.0 == *state) {
            Some(i) => plain[i].1.push_str(&d),
            None => plain.push((*state, d)),
        }
    }
    html! {
        svg.bars viewBox={ "0 0 " (10 * columns) " 28" } preserveAspectRatio="none" role="img" aria-label=(label) {
            @for (state, d) in &plain { path class=(state) d=(d) {} }
            @for (k, (state, title)) in bars.iter().enumerate() {
                @if let Some(t) = title { path class={ (class) " " (state) } d=(shape(state, k)) { title { (t) } } }
            }
        }
    }
}

/// What the shapes of the bars mean.
pub(crate) fn legend() -> Markup {
    const KEYS: [(&str, &str); 5] = [
        ("up", "No down time"),
        ("partial", "Down less than an hour"),
        ("down", "Down an hour or more"),
        ("maintenance", "Planned maintenance"),
        ("none", "Not checked"),
    ];
    html! {
        p.legend {
            @for (state, words) in KEYS {
                span { svg.bars viewBox="0 0 10 28" aria-hidden="true" { path class=(state) d=(shape(state, 0)) {} } (words) }
            }
            span { "Days are UTC." }
        }
    }
}

/// `2026-11-27` as `27 Nov 2026`.
fn date_words(day: &str) -> String {
    chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .map_or_else(|_| day.to_owned(), |d| d.format("%-d %b %Y").to_string())
}

/// Daily bars (#559, #1157), `title` giving each one's tooltip: both ends
/// with their date.
pub(crate) fn day_bars(
    days: &[PublicDay],
    title: &dyn Fn(usize) -> Option<String>,
    label: &str,
) -> Markup {
    let drawn: Vec<Bar> = days
        .iter()
        .enumerate()
        .map(|(k, d)| (d.state, title(k)))
        .collect();
    html! {
        div.uptime-view {
            (bars(&drawn, days.len(), "uptime-day", label))
            @if let (Some(a), Some(b)) = (days.first(), days.last()) {
                p.bar-ends { span { (date_words(&a.day)) } span { (date_words(&b.day)) } }
            }
        }
    }
}

/// The days with down time in words, the latest first; nothing when there
/// are none.
pub(crate) fn down_days(days: &[PublicDay]) -> Markup {
    let down: Vec<&PublicDay> = days.iter().rev().filter(|d| d.down_seconds > 0).collect();
    html! {
        @if !down.is_empty() {
            ul.down-days.small aria-label="Days with down time" {
                @for d in down {
                    li {
                        (date_words(&d.day)) ": "
                        @match d.availability {
                            Some(a) => { (availability(a, 2)) "% available, " }
                            None => "still measuring, ",
                        }
                        (length(d.down_seconds)) " down"
                    }
                }
            }
        }
    }
}

/// Consecutive down slots as one stretch: start, end, seconds down.
fn outages(slots: &[Slot]) -> Vec<(i64, i64, i64)> {
    let mut out: Vec<(i64, i64, i64)> = Vec::new();
    for s in slots.iter().filter(|s| s.state == "down") {
        match out.last_mut() {
            Some(o) if o.1 == s.at => {
                o.1 = s.at + SLOT_SECS;
                o.2 += s.down_seconds;
            }
            _ => out.push((s.at, s.at + SLOT_SECS, s.down_seconds)),
        }
    }
    out
}

/// The last 24 hours (#1153), times in `tz`, under the caller's heading:
/// the strip and, below it, each outage and the time not checked in words.
pub(crate) fn last_day(slots: &[Slot], tz: &str) -> Markup {
    let (Some(first), Some(last)) = (slots.first(), slots.last()) else {
        return html! {};
    };
    let when = |a: i64, b: i64| format!("{} to {}", clock(a, tz), clock(b, tz));
    let drawn: Vec<Bar> = slots
        .iter()
        .map(|s| {
            let mut says = Vec::new();
            if s.down_seconds > 0 {
                says.push(format!("{} down", length(s.down_seconds)));
            }
            if s.state == "maintenance" {
                says.push("planned maintenance".to_owned());
            }
            if s.state == "none" {
                says.push(format!("{} not checked", length(s.unmeasured_seconds)));
            }
            let title = (!says.is_empty())
                .then(|| format!("{}: {}", when(s.at, s.at + SLOT_SECS), says.join(", ")));
            (s.state, title)
        })
        .collect();
    let down = outages(slots);
    let of = |state: &'static str| slots.iter().filter(move |s| s.state == state);
    let gap: i64 = of("none").map(|s| s.unmeasured_seconds).sum();
    let mut says: Vec<String> = down
        .iter()
        .map(|&(a, b, secs)| {
            format!(
                "Down {} between {} and {}.",
                length(secs),
                clock(a, tz),
                clock(b, tz)
            )
        })
        .collect();
    if gap >= DAY_SECS {
        says.push("Not checked.".to_owned());
    } else {
        if down.is_empty() {
            says.push("No down time.".to_owned());
        }
        if gap > 0 {
            says.push(format!("{} not checked.", length(gap)));
        }
    }
    if of("maintenance").next().is_some() {
        says.push("Planned maintenance is not counted.".to_owned());
    }
    let says = says.join(" ");
    html! {
        div.uptime-view {
            (bars(&drawn, slots.len(), "slot", &format!("Last 24 hours in slots of 15 minutes. {says}")))
            p.bar-ends { span { "Yesterday " (clock(first.at, tz)) } span { (clock(last.at + SLOT_SECS, tz)) } }
            p.muted.small { (says) }
        }
    }
}

/// `27 Nov` in `tz` (an unknown zone reads as UTC).
fn day_month(t: i64, tz: &str) -> String {
    let tz: chrono_tz::Tz = tz.parse().unwrap_or(chrono_tz::UTC);
    chrono::DateTime::from_timestamp(t, 0).map_or_else(String::new, |d| {
        d.with_timezone(&tz).format("%-d %b").to_string()
    })
}

/// A period as its link says it.
fn range_words(range: &str) -> &'static str {
    match range {
        "7d" => "7 days",
        "30d" => "30 days",
        "90d" => "90 days",
        _ => "24 hours",
    }
}

/// The chart's box; it stretches to the card's width.
const CHART: (f64, f64) = (600.0, 120.0);

/// One line of the chart. A step that does not follow the one before
/// starts anew, as a dot until a step joins it.
fn line(r: &ResponseTimes, max: i64, of: fn(&ResponsePoint) -> i64) -> String {
    let (w, h) = CHART;
    let span = (r.to - r.from).max(1) as f64;
    r.points
        .iter()
        .map(|p| {
            let x = (p.at - r.from) as f64 / span * w;
            let y = h - 3.0 - of(p) as f64 / max.max(1) as f64 * (h - 6.0);
            if p.joined {
                format!("L{x:.1} {y:.1}")
            } else {
                format!("M{x:.1} {y:.1}h0")
            }
        })
        .collect()
}

/// `Median: 85 to 120 ms, latest 90 ms.`
fn line_words(name: &str, r: &ResponseTimes, of: fn(&ResponsePoint) -> i64) -> String {
    let all = || r.points.iter().map(of);
    match (all().min(), all().max(), all().next_back()) {
        (Some(low), Some(high), Some(last)) => {
            format!("{name}: {low} to {high} ms, latest {last} ms.")
        }
        _ => String::new(),
    }
}

/// Response times over one period (#1154), times in `tz`, under the
/// caller's heading: the periods as plain links (`href` of each), the
/// median as a full line and p95 as a dashed one, and both in words.
pub(crate) fn response_times(r: &ResponseTimes, tz: &str, href: &dyn Fn(&str) -> String) -> Markup {
    let periods: Vec<(String, &str, bool)> = RANGES
        .iter()
        .map(|&k| (href(k), range_words(k), k == r.range))
        .collect();
    let max = r.points.iter().map(|p| p.p95_ms.max(p.p50_ms)).max();
    // A stored day is a UTC day, whatever the reader's zone.
    let (from, to) = match r.range {
        "24h" => (format!("Yesterday {}", clock(r.from, tz)), clock(r.to, tz)),
        "7d" => (day_month(r.from, tz), day_month(r.to, tz)),
        _ => (day_month(r.from, "UTC"), day_month(r.to - 1, "UTC")),
    };
    let says = format!(
        "{} {}",
        line_words("Median", r, |p| p.p50_ms),
        line_words("p95", r, |p| p.p95_ms)
    );
    let (w, h) = CHART;
    html! {
        div.uptime-view {
            (crate::components::tabs("Response time period", &periods))
            @if let Some(max) = max {
                p.bar-ends { span { (max) " ms" } span { svg.times.key viewBox="0 0 24 4" aria-hidden="true" { path d="M2 2h20" {} } " Median " svg.times.key viewBox="0 0 24 4" aria-hidden="true" { path.p95 d="M2 2h20" {} } " p95" } }
                svg.times viewBox=(format!("0 0 {w} {h}")) preserveAspectRatio="none" role="img" aria-label=(format!("Response time over {}. {says}", range_words(r.range))) {
                    path d=(line(r, max, |p| p.p50_ms)) {}
                    path.p95 d=(line(r, max, |p| p.p95_ms)) {}
                }
                p.bar-ends { span { (from) } span { (to) } }
                p.muted.small { (says) " Measured from the OpenLens server, not from visitors' browsers. A gap in the line is time without an answer." }
            } @else {
                p.muted.small { "No answer measured over this period." }
            }
        }
    }
}

/// Days of a month as text: `1–14, 20`.
fn day_numbers(days: &[u32]) -> String {
    days.chunk_by(|a, b| a + 1 == *b)
        .map(|run| match run {
            [first, .., last] => format!("{first}–{last}"),
            _ => run.iter().map(u32::to_string).collect(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// What a month's row does not say with a full bar: each day with down
/// time, and the days not checked.
fn month_words(m: &Month) -> String {
    let number = |day: &str| day.get(8..).and_then(|d| d.parse::<u32>().ok());
    let down: Vec<String> = m
        .days
        .iter()
        .filter(|d| matches!(d.state, "partial" | "down"))
        .filter_map(|d| number(&d.day).map(|n| format!("{n} ({})", length(d.down_seconds))))
        .collect();
    let unseen: Vec<u32> = m
        .days
        .iter()
        .filter(|d| d.state == "none")
        .filter_map(|d| number(&d.day))
        .collect();
    let mut says = Vec::new();
    if !down.is_empty() {
        says.push(format!("Down on {}.", down.join(", ")));
    }
    if unseen.len() == m.days.len() {
        says.push("Not checked.".to_owned());
    } else if !unseen.is_empty() {
        says.push(format!("Not checked on {}.", day_numbers(&unseen)));
    }
    says.join(" ")
}

/// The last 12 months (#1155), the latest first, under the caller's
/// heading: a row per month, a bar per UTC day, the month's availability
/// and, in words, each day that was not fully up.
pub(crate) fn calendar(months: &[Month]) -> Markup {
    html! {
        div.uptime-view.cal {
            @for m in months.iter().rev() {
                @let name = chrono::NaiveDate::parse_from_str(&format!("{}-01", m.month), "%Y-%m-%d")
                    .map_or_else(|_| m.month.clone(), |d| d.format("%b %Y").to_string());
                @let figure = m.availability.map_or_else(|| "—".to_owned(), |a| format!("{}%", availability(a, 2)));
                @let says = month_words(m);
                @let drawn: Vec<Bar> = m.days.iter().map(|d| {
                    let down = (d.down_seconds > 0).then(|| format!("{}: {} down", d.day, length(d.down_seconds)));
                    (d.state, down)
                }).collect();
                div.cal-month {
                    span { (name) }
                    (bars(&drawn, 31, "cal-day", &format!("{name}, one bar per day: {figure} available. {says}")))
                    strong { (figure) }
                    @if !says.is_empty() { p.muted.small { (says) } }
                }
            }
            p.muted.small { "Days and months are UTC. A month has a figure once half of it is measured." }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATES: [&str; 5] = ["up", "partial", "down", "maintenance", "none"];

    /// Each fill stands out from the card it is drawn on, in light and
    /// dark (WCAG 1.4.11: 3:1).
    #[test]
    fn the_fills_stand_out_from_the_card() {
        // WCAG's relative luminance of `#rrggbb`.
        let luminance = |hex: &str| {
            let part = |i: usize| {
                let v = f64::from(u8::from_str_radix(&hex[i..i + 2], 16).unwrap()) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(1) + 0.7152 * part(3) + 0.0722 * part(5)
        };
        let token = |name: &str| {
            let rest = crate::CSS.split(name).nth(1).unwrap();
            rest.split(')').next().unwrap().trim()
        };
        // The card (`--surface`): a grey's luminance is its oklch
        // lightness cubed.
        let surface = token("--surface: light-dark(");
        assert!(surface.starts_with("oklch(100%"), "{surface}");
        let dark = crate::CSS
            .split("--surface: light-dark(oklch(100% 0 0),")
            .nth(1)
            .and_then(|r| r.trim().strip_prefix("oklch("))
            .and_then(|r| r.split('%').next())
            .and_then(|n| n.parse::<f64>().ok())
            .unwrap();
        let cards = [1.0, (dark / 100.0).powi(3)];
        for name in ["--fill-up", "--fill-partial", "--fill-down", "--fill-calm"] {
            let both = token(&format!("{name}: light-dark("));
            for (fill, card) in both.split(',').zip(cards) {
                let (a, b) = (luminance(fill.trim()), card);
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(ratio >= 3.0, "{name} {fill}: {ratio:.2}");
            }
        }
    }

    /// #1157: a day with down time is readable without a pointer.
    #[test]
    fn each_day_with_down_time_is_in_the_list() {
        let day = |day: &str, state, availability, down_seconds| PublicDay {
            day: day.into(),
            state,
            availability,
            down_seconds,
        };
        let days = [
            day("2026-11-27", "partial", Some(0.99), 720),
            day("2026-11-28", "up", Some(1.0), 0),
            day("2026-11-29", "down", None, 7200),
        ];
        let html = down_days(&days).into_string();
        assert_eq!(html.matches("<li>").count(), 2, "{html}");
        assert!(html.contains("27 Nov 2026: 99.00% available, 12 min down"));
        assert!(html.contains("29 Nov 2026: still measuring, 2 h down"));
        assert!(down_days(&days[1..2]).into_string().is_empty());
        let bars = day_bars(&days, &|_| Some("x".into()), "3 days").into_string();
        assert!(bars.contains("27 Nov 2026") && bars.contains("29 Nov 2026"));
        assert_eq!(bars.matches("class=\"uptime-day ").count(), 3);
    }

    /// The states differ by their shape, not only by their colour.
    #[test]
    fn each_state_has_its_own_shape() {
        for (i, a) in STATES.iter().enumerate() {
            for b in &STATES[i + 1..] {
                assert_ne!(shape(a, 0), shape(b, 0), "{a} and {b}");
            }
        }
    }

    fn slots(states: &[&'static str]) -> Vec<Slot> {
        states
            .iter()
            .enumerate()
            .map(|(k, state)| Slot {
                at: 36_000 + SLOT_SECS * k as i64,
                state,
                down_seconds: if *state == "down" { 300 } else { 0 },
                unmeasured_seconds: if *state == "none" { SLOT_SECS } else { 0 },
            })
            .collect()
    }

    /// #1154: the line starts anew after a gap, p95 is not told by colour
    /// alone, and each period is a plain link.
    #[test]
    fn a_gap_breaks_the_response_line_and_both_lines_are_in_words() {
        let point = |k: i64, joined: bool| ResponsePoint {
            at: 450 + 900 * k,
            p50_ms: 80 + k,
            p95_ms: 200 + k,
            joined,
        };
        let r = ResponseTimes {
            range: "24h",
            from: 0,
            to: 86_400,
            step_seconds: 900,
            points: vec![point(0, false), point(1, true), point(9, false)],
        };
        let p50: fn(&ResponsePoint) -> i64 = |p| p.p50_ms;
        let p95: fn(&ResponsePoint) -> i64 = |p| p.p95_ms;
        for of in [p50, p95] {
            let d = line(&r, 209, of);
            assert_eq!((d.matches('M').count(), d.matches('L').count()), (2, 1));
        }
        let html = response_times(&r, "UTC", &|k| format!("/status/a?range={k}")).into_string();
        assert!(
            html.contains("Median: 80 to 89 ms, latest 89 ms."),
            "{html}"
        );
        assert!(
            html.contains("p95: 200 to 209 ms, latest 209 ms."),
            "{html}"
        );
        assert!(html.contains("class=\"p95\""), "its own dashes: {html}");
        for k in RANGES {
            assert!(html.contains(&format!("href=\"/status/a?range={k}\"")));
        }
        assert_eq!(html.matches("aria-current").count(), 1);
        assert!(!html.contains(" style=") && !html.contains("<script"));
    }

    /// #1155: each day that was not fully up is in the text, and a month
    /// too little measured has no figure.
    #[test]
    fn the_calendar_names_each_day_that_was_not_fully_up() {
        let day = |n: usize, state: &'static str| PublicDay {
            day: format!("2026-11-{n:02}"),
            state,
            availability: None,
            down_seconds: if matches!(state, "partial" | "down") {
                n as i64 * 60
            } else {
                0
            },
        };
        let states = [
            "none", "none", "none", "up", "partial", "none", "down", "up",
        ];
        let month = Month {
            month: "2026-11".into(),
            availability: None,
            days: states.iter().zip(1..).map(|(s, n)| day(n, s)).collect(),
        };
        let html = calendar(&[month]).into_string();
        assert!(html.contains("Down on 5 (5 min), 7 (7 min)."), "{html}");
        assert!(html.contains("Not checked on 1–3, 6."), "{html}");
        assert!(html.contains("Nov 2026") && html.contains("<strong>—</strong>"));
        assert_eq!(html.matches("class=\"cal-day ").count(), 2);
        assert!(!html.contains(" style=") && !html.contains("<script"));
    }

    #[test]
    fn the_strip_says_its_outages_and_gaps_in_words() {
        let html = last_day(&slots(&["up", "down", "down", "none", "up"]), "UTC").into_string();
        assert!(
            html.contains("Down 10 min between 10:15 and 10:45."),
            "one outage over two slots: {html}"
        );
        assert!(html.contains("15 min not checked."), "{html}");
        assert!(!html.contains("No down time"), "{html}");
        assert_eq!(html.matches("class=\"slot down\"").count(), 2);
        assert!(!html.contains(" style=") && !html.contains("<script"));
        let calm = last_day(&slots(&["up", "maintenance"]), "UTC").into_string();
        assert!(calm.contains("No down time.") && calm.contains("Planned maintenance"));
        let local = last_day(&slots(&["up"]), "Asia/Tokyo").into_string();
        assert!(local.contains("19:00"), "the reader's zone: {local}");
    }
}
