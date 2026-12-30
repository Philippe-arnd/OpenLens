//! What users say, grouped (#1126, D-182): every feedback, every text
//! after a *Not great* answer to the mood check and what agents recorded
//! (#1130, D-183), by feature and by rating. Each text's feature is the one it names, else its page's, else
//! the one whose users' words it uses. Admins read the texts and the
//! themes the model made (#1127, D-184); a viewer sees the counts
//! (D-116). Every number comes from the engine's `feedback.list`; this
//! file lays them out.

use crate::*;
use openlens_engine::feedback::{FeedbackGroup, FeedbackItem, FeedbackReport, Found, Source};
use openlens_engine::feedback_behaviour::{Behaviour, Measure};
use openlens_engine::feedback_themes::{MIN_TEXTS, Status, ThemeView};

/// The feedback page. `names` gives each feature key its name from the
/// map; `error` says why the feedback could not be read; `themes`, the
/// themes' switch, for an admin only.
pub fn feedback_page(
    p: &ProjectInfo<'_>,
    r: Option<&FeedbackReport>,
    names: &[(String, String)],
    tz: &str,
    error: Option<&str>,
    themes: Option<&Status>,
    home: &crate::FromHome<openlens_engine::WithAside>,
) -> Markup {
    layout(
        "Feedback",
        Some(p),
        html! {
            (crate::page_parts::page_header(
                "Feedback",
                html! {
                    "What users wrote: every feedback, every text after a Not great answer to the mood check, every answer in words to a survey, and what agents recorded from conversations, emails and support, grouped by feature and by rating. "
                    "A text's feature is the one it names, else the page it was sent from, else the feature whose users' words it uses. "
                    "When an admin turns themes on, the AI model set for this server groups each feature's texts into themes, shown to admins only. "
                    "Agents read the same with the " code { "feedback" } " tool."
                },
                html! {},
            ))
            (crate::board::moved::feedback(home))
            @if let Some(s) = themes { (switch(p, s)) }
            @match r {
                None => {
                    (empty_state("idea", error.unwrap_or("The feedback could not be read right now."), None))
                }
                Some(r) if r.all() == 0 => {
                    (empty_state("idea", &format!("No feedback in the last {} days.", r.days), None))
                }
                Some(r) => {
                    p.muted.small {
                        (compact(r.total)) " feedback"
                        @if let Some(m) = r.mean_rating { ", rated " (format!("{m:.1}")) " out of 5 on average" }
                        @if r.not_great > 0 { ", " (compact(r.not_great)) " text" @if r.not_great != 1 { "s" } " after Not great" }
                        @if r.surveys > 0 { ", " (compact(r.surveys)) " answer" @if r.surveys != 1 { "s" } " to surveys" }
                        @if r.recorded > 0 { ", " (compact(r.recorded)) " recorded by agents" }
                        " in the last " (r.days) " days · " (r.environment)
                        @if r.capped { " · the newest " (compact(openlens_engine::feedback::MAX_ROWS as i64)) " only" }
                    }
                    @if r.surveys_unread { p.muted.small { "The answers to surveys could not be read now." } }
                    @if !r.texts { p.muted.small { "Only admins read what users wrote." } }
                    @for g in &r.groups { (group(p, g, names, tz)) }
                    @if r.texts { p.muted.small { "Feedback texts are removed after 90 days; the rating stays." } }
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
                " " span.count { (compact(g.all())) }
            }
            p.muted.small {
                @for (r, n) in g.by_rating.iter().rev().filter(|x| x.1 > 0) { (r) " / 5: " (compact(*n)) " · " }
                @if g.unrated > 0 { "No rating: " (compact(g.unrated)) " · " }
                @if g.not_great > 0 { "Not great: " (compact(g.not_great)) " · " }
                @if g.surveys > 0 { "Surveys: " (compact(g.surveys)) " · " }
                @if g.recorded > 0 { "Recorded: " (compact(g.recorded)) " · " }
                (compact(g.all())) " in all"
            }
            @if !g.themes.is_empty() { (themes_of(&g.themes)) }
            @if !g.latest.is_empty() { (texts(p.id, &g.latest, tz)) }
        }
    }
}

/// The themes' switch and the last pass, for an admin (#1127).
fn switch(p: &ProjectInfo<'_>, s: &Status) -> Markup {
    let action = format!("/p/{}/feedback/themes", p.id);
    html! {
        section.card.wide aria-labelledby="themes" {
            h2 id="themes" { (icon("spark")) "Themes" }
            @if s.unread {
                // Neither on nor off: no button, which would say the other.
                p.alert role="alert" { "The themes and their switch could not be read now. Try again." }
            } @else if s.on {
                @match &s.model {
                    Some(m) => { p { "On. Once a day, the new texts of each feature with " (MIN_TEXTS) " texts or more go to the AI model " code { (m) } ", which groups them into themes." } }
                    None => { p { "On, but no AI model is set, so nothing is grouped. An owner sets one in Administration → AI." } }
                }
                p.muted.small {
                    @if s.day.is_empty() { "Not grouped yet: the first pass runs within 10 minutes." }
                    @else { "Last pass: " (s.day) " (UTC)." }
                    @if let Some(n) = &s.note { " " (n) }
                    " " a href={ "/p/" (p.id) "/feedback/sent" } { "What was sent last" }
                }
                form.inline method="post" action=(action) {
                    button.ghost type="submit" { "Turn off" }
                    " " span.muted.small { "Removes the themes. The texts and counts stay." }
                }
            } @else {
                p { "Off. When on, once a day, the new texts of each feature with " (MIN_TEXTS) " texts or more go to the AI model set for this server, which groups them into themes. Only the texts are sent, never who wrote them. Only admins see the themes, and a model run on this server keeps the texts on it." }
                @if s.model.is_none() { p.muted.small { "No AI model is set yet. An owner sets one in Administration → AI." } }
                form.inline method="post" action=(action) {
                    input type="hidden" name="on" value="on";
                    button type="submit" { "Turn on" }
                }
            }
        }
    }
}

/// A feature's themes, the most first: how many texts each holds over the
/// period, in its first half then its second, its latest texts and how its
/// people behaved against the feature's other users (#1128).
fn themes_of(list: &[ThemeView]) -> Markup {
    html! {
        h3 { "Themes" }
        table.plain {
            thead { tr { th { "Theme" } th.num { "Texts" } th.num { "First half, then second" } th { "Latest" } th { "Its people, against the feature's other users" } } }
            tbody { @for t in list {
                tr {
                    td { (t.name) }
                    td.num { (compact(t.count)) }
                    td.num { (compact(t.halves.0)) " → " (compact(t.halves.1)) }
                    td { @for e in &t.examples { div { "“" (e.text) "”" } } }
                    td { @if let Some(b) = &t.behaviour { (behaviour(b)) } }
                }
            } }
        }
        p.muted.small { "Grouped by the AI model, which can be wrong: read the texts before acting on a theme. Each difference comes with its 95% interval: one that holds 0 may be chance alone. Fewer than 3 people on a side are not compared." }
    }
}

/// How a theme's people behaved: each measure's two rates, their
/// difference with its interval, both group sizes, and why there is no
/// comparison.
fn behaviour(b: &Behaviour) -> Markup {
    let rate = |(hit, n): (i64, i64)| pct(hit as f64 / n.max(1) as f64);
    html! {
        @for c in &b.measures {
            div {
                (measure(c.measure, b.left_after_days)) ": " (rate(c.theme)) " against " (rate(c.others))
                @if let Some((low, high)) = c.interval {
                    span.muted.small { " · " (points(c.difference)) " points, 95% interval " (points(low)) " to " (points(high)) }
                }
            }
        }
        @if !b.measures.is_empty() {
            div.muted.small { (compact(b.users)) " of its people against " (compact(b.others)) " other users" }
        }
        @if let Some(w) = &b.why { div.muted.small { (w) } }
    }
}

/// A difference of shares in points, with its sign.
fn points(d: f64) -> String {
    format!("{:+.0}", d * 100.0)
}

/// A measure in words; `left_after`, the churn window it is read over.
fn measure(m: Measure, left_after: Option<i64>) -> String {
    match m {
        Measure::Succeeded => "Completed the task".into(),
        Measure::Errors => "Met an error".into(),
        Measure::RageClicks => "Rage-clicked".into(),
        Measure::Left => format!("Not seen for {} days", left_after.unwrap_or_default()),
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
        Source::Survey => Some("answers a survey"),
        Source::Feedback | Source::MoodCheck => None,
    }
}

/// How a text's feature was found, in words.
fn placed(found: Option<Found>) -> &'static str {
    match found {
        Some(Found::Named) => "Named in it",
        Some(Found::Page) => "Its page",
        Some(Found::Words) => "Users' words",
        Some(Found::Survey) => "The survey's event",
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
            ..FeedbackItem::default()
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
        let admin = feedback_page(
            &demo(),
            Some(&report(true)),
            &names,
            "UTC",
            None,
            None,
            &FromHome::BeingCounted,
        )
        .into_string();
        assert!(admin.contains("Saving lost my day") && admin.contains("Slow to open"));
        assert!(admin.contains(">Editor</a>") && admin.contains("Not great: 1"));
        assert!(admin.contains("2 / 5: 1") && admin.contains("Its page"));
        // What an agent recorded says where it was heard, and links no one.
        assert!(admin.contains("Export keeps timing out") && admin.contains("(from an email)"));
        assert!(admin.contains("Recorded: 1") && !admin.contains("/people/\""));
        let viewer = feedback_page(
            &demo(),
            Some(&report(false)),
            &names,
            "UTC",
            None,
            None,
            &FromHome::BeingCounted,
        )
        .into_string();
        assert!(!viewer.contains("Saving lost my day") && !viewer.contains("Slow to open"));
        assert!(viewer.contains("Only admins read what users wrote."));
        assert!(viewer.contains("Not great: 1"));
        let empty = FeedbackReport {
            days: 30,
            ..FeedbackReport::default()
        };
        let none = feedback_page(
            &demo(),
            Some(&empty),
            &names,
            "UTC",
            None,
            None,
            &FromHome::BeingCounted,
        )
        .into_string();
        assert!(none.contains("No feedback in the last 30 days."));
        assert!(!none.contains("Turn on"), "no switch for a viewer");
    }

    #[test]
    fn an_admin_sees_the_switch_and_each_features_themes() {
        let names = vec![("editor".to_owned(), "Editor".to_owned())];
        let mut r = report(true);
        r.groups[0].themes = vec![ThemeView {
            id: "t1".into(),
            name: "Saving loses work".into(),
            count: 3,
            halves: (1, 2),
            since_release: None,
            examples: vec![item(Source::MoodCheck, None, "Saving lost my day")],
            behaviour: Some(Behaviour {
                people: 12,
                users: 12,
                others: 20,
                left_after_days: None,
                measures: vec![openlens_engine::feedback_behaviour::Compared::of(
                    Measure::Succeeded,
                    (3, 12),
                    (18, 20),
                )],
                why: None,
            }),
        }];
        let off = Status::default();
        let page = feedback_page(
            &demo(),
            Some(&r),
            &names,
            "UTC",
            None,
            Some(&off),
            &FromHome::BeingCounted,
        )
        .into_string();
        assert!(page.contains("Turn on") && page.contains("No AI model is set yet"));
        assert!(page.contains("Saving loses work") && page.contains("1 → 2"));
        // #1128: both rates, the difference and both sizes.
        assert!(
            page.contains("Completed the task: 25% against 90%"),
            "{page}"
        );
        assert!(
            page.contains("-65 points, 95% interval")
                && page.contains("12 of its people against 20 other users")
        );
        let on = Status {
            on: true,
            model: Some("qwen3".into()),
            day: "2026-12-22".into(),
            note: Some("Export: the model's answer was refused.".into()),
            ..Status::default()
        };
        let page = feedback_page(
            &demo(),
            Some(&r),
            &names,
            "UTC",
            None,
            Some(&on),
            &FromHome::BeingCounted,
        )
        .into_string();
        assert!(page.contains("Turn off") && page.contains("qwen3"));
        assert!(page.contains("Last pass: 2026-12-22") && page.contains("answer was refused"));
        assert!(page.contains("/p/d/feedback/sent"));
        // Unread, they are neither on nor off.
        let unread = Status {
            unread: true,
            ..Status::default()
        };
        let page = feedback_page(
            &demo(),
            Some(&r),
            &names,
            "UTC",
            None,
            Some(&unread),
            &FromHome::BeingCounted,
        )
        .into_string();
        assert!(page.contains("could not be read now"), "{page}");
        assert!(!page.contains("Turn on") && !page.contains("Turn off"));
    }
}
