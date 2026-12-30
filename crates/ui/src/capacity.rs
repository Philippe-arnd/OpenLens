//! *Space* on the Storage page (#1429): how much is used, for how long it
//! lasts, and, in a line that opens, what is kept (#632, the UI of #606
//! D-088 and #628 D-091). Every value and every reason is the engine's
//! `capacity.get`, printed as given.

use maud::{Markup, html};
use openlens_engine::capacity::{self, Cap, Capacity, Room};

use crate::draw::{Tone, ratio, thin_bar};
use crate::setting_line::{card_head, closed, opened};

/// One value and its reason, as a `dt` and a `dd`.
fn row(label: &str, value: &str, cap: &Cap) -> Markup {
    html! {
        dt { (label) }
        dd {
            strong { (value) }
            br;
            span.small.muted { (cap.reason) }
        }
    }
}

/// A number of days in the unit that reads best, rounded down.
fn long(days: u64) -> String {
    let (n, one) = match days {
        0..=59 => (days, "day"),
        60..=729 => (days / 30, "month"),
        _ => (days / 365, "year"),
    };
    match (n, one) {
        (6.., "year") => "more than 5 years".to_owned(),
        (1, _) => format!("1 {one}"),
        _ => format!("{n} {one}s"),
    }
}

/// How much is used, and for how long there is room.
fn sentence(r: &Room) -> Markup {
    let (Some(used), Some(budget)) = (r.used_bytes, r.budget_bytes) else {
        let why = r.reason.as_deref().unwrap_or("the disk was not read");
        return html! { p { "The space cannot be said now: " (why) "." } };
    };
    let share = ratio(used as f64, budget as f64);
    html! {
        p {
            (capacity::bytes_text(used)) " of " (capacity::bytes_text(budget)) ". "
            @match (r.days_left, &r.reason) {
                (Some(0), _) => "What OpenLens may use on this disk is used up.",
                (Some(n), _) => { "Enough for " strong { (long(n)) } ", at the pace of the last " (r.days_measured) " days measured." }
                (None, Some(why)) => { "How long it lasts cannot be said: " (why) "." }
                (None, None) => {}
            }
        }
        div.ll-bar {
            (thin_bar(share, Tone::Quiet))
            span.num { (format!("{:.0}%", share * 100.0)) span.sr-only { " of what OpenLens may use" } }
        }
    }
}

/// The disk budget and where it comes from, the recordings each project
/// keeps a day, the fixed retention and the route-stats window, each with
/// the engine's reason. When the values do not follow the disk (it cannot
/// be read, or is not measured yet), one line says the floors apply and why,
/// never zeros (rule 11).
fn kept(c: &Capacity, page: &str) -> Markup {
    html! {
        @if !c.derived { p { "The lowest values apply, because " (c.reason) "." } }
        dl.facts {
            dt { "Space for OpenLens" }
            dd {
                @match (c.budget_bytes, c.data_budget_bytes) {
                    (Some(b), Some(d)) => { strong { (capacity::bytes_text(b)) } " in all, " (capacity::bytes_text(d)) " of it for events and recordings" },
                    (Some(b), None) => strong { (capacity::bytes_text(b)) },
                    _ => strong { "not known yet" },
                }
                br;
                span.small.muted {
                    @if c.budget_source.starts_with(capacity::OVERRIDE_VAR) { "Set by the environment of the server. " }
                    "From: " (c.budget_source)
                    @if let (Some(f), Some(t)) = (c.free_bytes, c.volume_bytes) {
                        "; " (capacity::bytes_text(f)) " free on a disk of " (capacity::bytes_text(t))
                    }
                    "."
                }
            }
            (row("Recordings per project", &format!("{} a day", c.replays_per_day.value), &c.replays_per_day))
            (row("Recordings kept", &format!("{} days", c.replay_retention_days.value), &c.replay_retention_days))
            (row("Events kept", &format!("{} days", c.event_retention_days.value), &c.event_retention_days))
            (row("Numbers of the routes", &format!("every {}", capacity::window::text(c.stats_window.value)), &c.stats_window))
        }
        p.small.muted {
            "Events and recordings are kept as long on any disk: keeping personal data longer helps nobody. "
            @match &c.measured_at {
                Some(t) => { "Disk measured " (t.get(..16).unwrap_or(t).replace('T', " ")) " UTC, again every hour." },
                None => "The disk is not measured yet.",
            }
        }
        p { a href=(page) { "Close" } }
    }
}

/// *Space*. `Err` is why the command failed.
pub(crate) fn space(c: &Result<Capacity, String>, page: &str, open: bool) -> Markup {
    html! {
        section.card.wide #capacity aria-labelledby="capacity-h" {
            (card_head("capacity-h", "Space", None, html! {}))
            @match c {
                Err(e) => p { "The space cannot be read now: " (e) "." },
                Ok(c) => {
                    (sentence(&c.room))
                    dl.srows {
                        @if open { (opened("kept", "What is kept", kept(c, page))) }
                        @else {
                            (closed(page, "kept", "What is kept", html! {
                                "Events " (c.event_retention_days.value) " days, recordings " (c.replay_retention_days.value) " days"
                            }, "See"))
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(days_left: Option<u64>, reason: Option<&str>) -> Room {
        Room {
            used_bytes: Some(400_000_000),
            budget_bytes: Some(20_000_000_000),
            bytes_per_day: None,
            days_measured: 12,
            days_left,
            reason: reason.map(str::to_owned),
        }
    }

    #[test]
    fn the_days_left_are_said_in_the_unit_that_reads_best() {
        for (days, said) in [
            (1, "1 day"),
            (59, "59 days"),
            (60, "2 months"),
            (729, "24 months"),
            (730, "2 years"),
            (2189, "5 years"),
            (2190, "more than 5 years"),
            (u64::MAX, "more than 5 years"),
        ] {
            assert_eq!(long(days), said, "{days}");
        }
    }

    #[test]
    fn the_sentence_gives_a_number_or_the_reason_there_is_none() {
        let html = sentence(&room(Some(100), None)).into_string();
        assert!(html.contains("400 MB of 20.0 GB") && html.contains("3 months"));
        assert!(html.contains("last 12 days measured") && html.contains("2%<"));
        assert!(html.contains("of what OpenLens may use"));
        let html = sentence(&room(None, Some("the data is not growing"))).into_string();
        assert!(html.contains("cannot be said: the data is not growing"));
        assert!(!html.contains("Enough for"));
        let unknown = Room {
            used_bytes: None,
            ..room(None, Some("no disk"))
        };
        let html = sentence(&unknown).into_string();
        assert!(html.contains("no disk") && !html.contains("<svg") && !html.contains('%'));
        let html = sentence(&room(Some(0), None)).into_string();
        assert!(html.contains("used up") && !html.contains("Enough for"));
    }
}
