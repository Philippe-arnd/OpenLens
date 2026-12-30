//! The Markdown of the parts a calendar week brings (#1444): the week and
//! its story, the measures, what was changed and what could not be said.

use super::{Digest, short};

/// The week, its story, and what is missing from it.
pub(super) fn opening(d: &Digest) -> String {
    let mut s = format!("{}\n\n{}\n\n", d.week.words(), short(d).join(" "));
    // The rest of what happened: its first sentence opens the story already.
    let more: Vec<String> = crate::digest_week::story(d).into_iter().skip(1).collect();
    if !more.is_empty() {
        s.push_str(&format!("{}\n\n", more.join(" ")));
    }
    for line in missing(d) {
        s.push_str(&format!("{line}\n\n"));
    }
    s
}

/// What is left out, and why.
pub(super) fn missing(d: &Digest) -> Vec<String> {
    let mut out = Vec::new();
    if !d.unread.is_empty() {
        out.push(format!("Could not be read now: {}.", d.unread.join(", ")));
    }
    if !d.not_kept.is_empty() {
        out.push(format!(
            "Known for now only, and not kept for a past week: {}.",
            d.not_kept.join(", ")
        ));
    }
    out
}

/// The measures.
pub(super) fn measures(d: &Digest) -> String {
    section("Measures", d.measures.iter().map(|m| (&*m.name, m.words())))
}

/// The flags changed in the week, and the alerts open now.
pub(super) fn changes(d: &Digest) -> String {
    let flags = d.rollouts.iter().flatten();
    let alerts = d.alerts_open.iter().flatten();
    let mut s = section("Flags changed", flags.map(|f| (&*f.flag, f.words())));
    s.push_str(&section(
        "Alerts still open",
        alerts.map(|a| (&*a.cause, format!("since {}", a.since))),
    ));
    s
}

/// A section with a line for each of `rows`; nothing without one.
fn section<'a>(title: &str, rows: impl Iterator<Item = (&'a str, String)>) -> String {
    let lines: String = rows
        .map(|(name, said)| format!("- **{name}:** {said}\n"))
        .collect();
    if lines.is_empty() {
        lines
    } else {
        format!("\n## {title}\n\n{lines}")
    }
}
