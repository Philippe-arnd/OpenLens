//! *Since your visit* (#1060, UI v3 D8, D-168): one line above the status
//! strip that says what changed since the viewer last looked at the
//! board: new things to look at, releases and how the newest one went,
//! goals reached. The engine counts them
//! ([`openlens_engine::board_visit`]); the line is left out when nothing
//! changed. Dismissing it is a form (no script): the board then says
//! nothing until it changes.

use crate::*;
use chrono::{DateTime, Utc};
use openlens_engine::board_visit::SinceVisit;

/// When the visit was, in the viewer's zone `tz`, as `now` sees it:
/// "earlier today", "yesterday", "on Friday", "on 12 Dec".
pub(super) fn when(at: DateTime<Utc>, tz: &str, now: DateTime<Utc>) -> String {
    let z: chrono_tz::Tz = tz.parse().unwrap_or(chrono_tz::UTC);
    let then = at.with_timezone(&z).date_naive();
    let today = now.with_timezone(&z).date_naive();
    match (today - then).num_days() {
        i64::MIN..=0 => "earlier today".to_owned(),
        1 => "yesterday".to_owned(),
        2..=6 => format!("on {}", then.format("%A")),
        _ => format!("on {}", then.format("%-d %b")),
    }
}

/// The parts of the line, in the mockup's order.
fn parts(s: &SinceVisit) -> Vec<String> {
    let mut out = Vec::new();
    match s.new_cards {
        0 => {}
        1 => out.push("1 new thing to look at".to_owned()),
        n => out.push(format!("{n} new things to look at")),
    }
    match (s.releases, s.worse) {
        (0, _) => {}
        (1, 0) => out.push("1 release".to_owned()),
        (1, _) => out.push("1 release, worse".to_owned()),
        (n, 0) => out.push(format!("{n} releases")),
        (n, w) => out.push(format!("{n} releases, {w} worse")),
    }
    out.extend(s.goals.iter().map(|g| format!("Goal “{g}” reached")));
    out
}

/// The line.
pub(super) fn strip(pid: &str, f: &Filters, s: &SinceVisit) -> Markup {
    html! {
        aside.since aria-label="Since your visit" {
            (icon("spark"))
            strong { "Since your visit " (when(s.at, &f.tz, Utc::now())) }
            @for (i, part) in parts(s).iter().enumerate() {
                @if i > 0 { span.sep aria-hidden="true" { "·" } }
                span { (part) }
            }
            @if !shared() {
                form method="post" action={ "/p/" (url_enc(pid)) "/board/seen" } {
                    input type="hidden" name="env" value=(f.environment);
                    button.btn.ghost.sm type="submit" aria-label="Dismiss" title="Dismiss" { (icon("close")) }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn since(new_cards: usize, releases: usize, worse: usize, goals: &[&str]) -> SinceVisit {
        SinceVisit {
            at: Utc::now() - chrono::Duration::days(3),
            new_cards,
            releases,
            worse,
            goals: goals.iter().map(|g| (*g).to_owned()).collect(),
        }
    }

    /// The line says each change in words, in the mockup's order, with
    /// the day of the visit, and dismissing it posts the environment.
    #[test]
    fn the_line_says_what_changed_and_can_be_dismissed() {
        let f = Filters::default();
        let html = strip("p1", &f, &since(2, 3, 1, &["Task completion"])).into_string();
        let at = |t: &str| html.find(t).unwrap_or(usize::MAX);
        assert!(html.contains("Since your visit on "), "{html}");
        assert!(
            at("2 new things to look at") < at("3 releases, 1 worse"),
            "{html}"
        );
        assert!(
            at("3 releases, 1 worse") < at("Goal “Task completion” reached"),
            "{html}"
        );
        assert!(html.contains("action=\"/p/p1/board/seen\""), "{html}");
        assert!(html.contains("name=\"env\" value=\"production\""), "{html}");
        // A part that did not change is not said.
        let one = strip("p1", &f, &since(1, 0, 0, &[])).into_string();
        assert!(one.contains("1 new thing to look at"), "{one}");
        assert!(!one.contains("release"), "{one}");
    }

    /// The day reads relative to the viewer's today, in their zone.
    #[test]
    fn the_visit_reads_as_a_day_in_the_viewers_zone() {
        let now = DateTime::parse_from_rfc3339("2026-12-22T09:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let ago = |h: i64| when(now - chrono::Duration::hours(h), "UTC", now);
        assert_eq!(ago(2), "earlier today");
        assert_eq!(ago(24), "yesterday");
        assert_eq!(ago(4 * 24), "on Friday");
        assert_eq!(ago(30 * 24), "on 22 Nov");
        // 23:00 the day before in UTC is already today in Tokyo.
        let late = now - chrono::Duration::hours(10);
        assert_eq!(when(late, "Asia/Tokyo", now), "earlier today");
        assert_eq!(when(late, "UTC", now), "yesterday");
    }
}
