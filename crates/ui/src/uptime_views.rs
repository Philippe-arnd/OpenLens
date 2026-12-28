//! The uptime drawings of the status pages and the Uptime page (D-199):
//! one SVG renderer for the three, without script or inline style. A state
//! has its own shape as well as its colour, and each drawing has its text
//! next to it.

use maud::{Markup, html};
use openlens_engine::maintenance::length;
use openlens_engine::slo::views::{SLOT_SECS, Slot};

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

#[cfg(test)]
mod tests {
    use super::*;

    const STATES: [&str; 5] = ["up", "partial", "down", "maintenance", "none"];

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
