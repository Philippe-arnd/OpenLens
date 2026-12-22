//! What users say, grouped (#1126, D-182): every feedback, every text
//! after a *Not great* answer to the mood check and what agents recorded
//! (#1130, D-183), by feature and by rating. Each text's feature is the one it names, else its page's, else
//! the one whose users' words it uses. Admins read the texts; a viewer
//! sees the counts (D-116). Every number comes from the engine's
//! `feedback.list`; this file lays them out.

use crate::*;
use openlens_engine::feedback::{FeedbackGroup, FeedbackItem, FeedbackReport, Found, Source};

/// The feedback page. `names` gives each feature key its name from the
/// map; `error` says why the feedback could not be read.
pub fn feedback_page(
    p: &ProjectInfo<'_>,
    r: Option<&FeedbackReport>,
    names: &[(String, String)],
    tz: &str,
    error: Option<&str>,
) -> Markup {
    layout(
        "Feedback",
        Some(p),
        html! {
            (crate::page_parts::page_header(
                "Feedback",
                html! {
                    "What users wrote: every feedback, every text after a Not great answer to the mood check, and what agents recorded from conversations, emails and support, grouped by feature and by rating. "
                    "A text's feature is the one it names, else the page it was sent from, else the feature whose users' words it uses. "
                    "Nothing groups them further. Agents read the same with the " code { "feedback" } " tool."
                },
                html! {},
            ))
            @match r {
                None => {
                    (empty_state("idea", error.unwrap_or("The feedback could not be read right now."), None))
                }
                Some(r) if r.total + r.not_great + r.recorded == 0 => {
                    (empty_state("idea", &format!("No feedback in the last {} days.", r.days), None))
                }
                Some(r) => {
                    p.muted.small {
                        (compact(r.total)) " feedback"
                        @if let Some(m) = r.mean_rating { ", rated " (format!("{m:.1}")) " out of 5 on average" }
                        @if r.not_great > 0 { ", " (compact(r.not_great)) " text" @if r.not_great != 1 { "s" } " after Not great" }
                        @if r.recorded > 0 { ", " (compact(r.recorded)) " recorded by agents" }
                        " in the last " (r.days) " days · " (r.environment)
                        @if r.capped { " · the newest " (compact(openlens_engine::feedback::MAX_ROWS as i64)) " only" }
                    }
                    @if !r.texts { p.muted.small { "Only admins read what users wrote." } }
                    @for g in &r.groups { (group(p, g, names, tz)) }
                    @if r.texts { p.muted.small { "Texts are removed after 90 days; the rating stays." } }
                }
            }
        },
    )
}

/// One feature's feedback: its counts per rating, then its latest texts
/// for an admin.
fn group(p: &ProjectInfo<'_>, g: &FeedbackGroup, names: &[(String, String)], tz: &str) -> Markup {
    let name = g.feature.as_deref().map(|k| {
        names
            .iter()
            .find(|(key, _)| key == k)
            .map_or(k, |(_, n)| n.as_str())
    });
    let id = format!("g-{}", g.feature.as_deref().unwrap_or(""));
    html! {
        section.card.wide aria-labelledby=(id) {
            h2 id=(id) {
                (icon("idea"))
                @match (name, &g.feature) {
                    (Some(n), Some(k)) => { a href={ "/p/" (p.id) "/features/" (url_enc(k)) } { (n) } }
                    _ => { "No feature found" }
                }
                " " span.count { (compact(g.total + g.not_great + g.recorded)) }
            }
            p.muted.small {
                @for (r, n) in g.by_rating.iter().rev().filter(|x| x.1 > 0) { (r) " / 5: " (compact(*n)) " · " }
                @if g.unrated > 0 { "No rating: " (compact(g.unrated)) " · " }
                @if g.not_great > 0 { "Not great: " (compact(g.not_great)) " · " }
                @if g.recorded > 0 { "Recorded: " (compact(g.recorded)) " · " }
                (compact(g.total + g.not_great + g.recorded)) " in all"
            }
            @if !g.latest.is_empty() { (texts(p.id, &g.latest, tz)) }
        }
    }
}

/// Texts, newest first, with their rating, how their feature was found
/// and who sent them.
pub(crate) fn texts(pid: &str, items: &[FeedbackItem], tz: &str) -> Markup {
    html! {
        table.plain {
            thead { tr { th { "Sent" } th { "Rating" } th { "What they wrote" } th { "Placed by" } th { "User" } } }
            tbody { @for i in items {
                tr {
                    td.mono { (local_time(&i.at, tz, false)) }
                    td.num { (rating(i)) }
                    td {
                        @if i.text.is_empty() { span.muted { "No text" } } @else { (i.text) }
                        @if let Some(from) = heard(i.source) { " " span.muted.small { "(" (from) ")" } }
                    }
                    td.muted.small { (placed(i.found)) }
                    td.mono {
                        @if i.distinct_id.is_empty() { span.muted { "—" } }
                        @else { a href={ "/p/" (pid) "/people/" (url_enc(&i.distinct_id)) } { (i.distinct_id) } }
                    }
                }
            } }
        }
    }
}

/// A text's rating: n / 5, *Not great* for the mood check, or a dash.
fn rating(i: &FeedbackItem) -> Markup {
    html! {
        @match (i.source, i.rating) {
            (Source::MoodCheck, _) => { "Not great" }
            (_, Some(r)) => { (r) " / 5" }
            (_, None) => { span.muted { "—" } }
        }
    }
}

/// Where an agent heard a recorded text (#1130); none for what users sent.
fn heard(source: Source) -> Option<&'static str> {
    match source {
        Source::Conversation => Some("heard in a conversation"),
        Source::Email => Some("from an email"),
        Source::Support => Some("from support"),
        Source::Feedback | Source::MoodCheck => None,
    }
}

/// How a text's feature was found, in words.
fn placed(found: Option<Found>) -> &'static str {
    match found {
        Some(Found::Named) => "Named in it",
        Some(Found::Page) => "Its page",
        Some(Found::Words) => "Users' words",
        None => "—",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo() -> ProjectInfo<'static> {
        ProjectInfo {
            id: "d",
            name: "Demo",
            key: "k",
        }
    }

    fn item(source: Source, rating: Option<i64>, text: &str) -> FeedbackItem {
        FeedbackItem {
            at: "2026-12-20T10:00:00".into(),
            feature: Some("editor".into()),
            found: Some(Found::Page),
            source,
            rating,
            text: text.into(),
            distinct_id: "u1".into(),
        }
    }

    fn report(texts: bool) -> FeedbackReport {
        let latest = if texts {
            vec![
                item(Source::MoodCheck, None, "Saving lost my day"),
                item(Source::Feedback, Some(2), "Slow to open"),
                FeedbackItem {
                    distinct_id: String::new(),
                    ..item(Source::Email, Some(1), "Export keeps timing out")
                },
            ]
        } else {
            Vec::new()
        };
        FeedbackReport {
            days: 30,
            environment: "production".into(),
            total: 1,
            by_rating: vec![(1, 0), (2, 1), (3, 0), (4, 0), (5, 0)],
            not_great: 1,
            groups: vec![FeedbackGroup {
                feature: Some("editor".into()),
                total: 1,
                by_rating: vec![(1, 0), (2, 1), (3, 0), (4, 0), (5, 0)],
                not_great: 1,
                recorded: 1,
                latest: latest.clone(),
                ..FeedbackGroup::default()
            }],
            texts,
            latest,
            ..FeedbackReport::default()
        }
    }

    #[test]
    fn an_admin_reads_the_texts_grouped_by_feature_and_a_viewer_the_counts() {
        let names = vec![("editor".to_owned(), "Editor".to_owned())];
        let admin = feedback_page(&demo(), Some(&report(true)), &names, "UTC", None).into_string();
        assert!(admin.contains("Saving lost my day") && admin.contains("Slow to open"));
        assert!(admin.contains(">Editor</a>") && admin.contains("Not great: 1"));
        assert!(admin.contains("2 / 5: 1") && admin.contains("Its page"));
        // What an agent recorded says where it was heard, and links no one.
        assert!(admin.contains("Export keeps timing out") && admin.contains("(from an email)"));
        assert!(admin.contains("Recorded: 1") && !admin.contains("/people/\""));
        let viewer =
            feedback_page(&demo(), Some(&report(false)), &names, "UTC", None).into_string();
        assert!(!viewer.contains("Saving lost my day") && !viewer.contains("Slow to open"));
        assert!(viewer.contains("Only admins read what users wrote."));
        assert!(viewer.contains("Not great: 1"));
        let empty = FeedbackReport {
            days: 30,
            ..FeedbackReport::default()
        };
        let none = feedback_page(&demo(), Some(&empty), &names, "UTC", None).into_string();
        assert!(none.contains("No feedback in the last 30 days."));
    }
}
