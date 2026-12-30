//! Quality and Live screens in the v2 parts (#549): Uptime's status line,
//! its setup step and incidents table, the Timeline grouped by day with
//! typed markers, and Ask's empty state. Releases and Replays render in
//! their own modules with the same parts.

use super::*;
use crate::tables::{Col, TableCard, day_label, empty_art};

/// Uptime's status line: a coloured dot, the state in words (the colour
/// is never the only signal) and since when.
pub(crate) fn uptime_status(state: &str, since: Option<&str>) -> Markup {
    let (tone, word) = match state {
        "up" => ("good", "Up"),
        "down" => ("bad", "Down"),
        "maintenance" => ("info", "Under maintenance"),
        "off" => ("muted", "Not checked"),
        _ => ("muted", "Waiting for the first check"),
    };
    html! {
        p class={ "state-line " (tone) } {
            span.state-dot aria-hidden="true" {}
            strong { (word) }
            @if let Some(s) = since { span.since { "since " (s) } }
        }
    }
}

/// "Set the app address" as a setup step, when nothing is probed.
pub(crate) fn app_address_step(pid: &str) -> Markup {
    html! {
        section.card.setup aria-labelledby="probe-h" {
            div.setup-head { div.section-head {
                h2 #probe-h { "Check that the app is up" }
                p { "One step" }
            } }
            div.steps {
                div.step.todo {
                    span.state { "1" }
                    div {
                        b { "Set the app address" }
                        p { "OpenLens then checks it every minute. Without it, OpenLens cannot say whether the app is up." }
                    }
                    a.btn.primary.sm href={ "/p/" (pid) "/settings#project" } { "Set it" }
                }
            }
        }
    }
}

/// What an incident rule is, in words.
pub(crate) fn incident_kind(rule: &str) -> &'static str {
    match rule {
        "traffic" => "traffic stopped",
        "down" => "down",
        "cert" | "cert_expired" => "certificate",
        r if r.starts_with("budget_") || (r.starts_with("env:") && r.contains(":budget_")) => {
            "error budget"
        }
        r if r.starts_with("error:") => "new error",
        r if r.starts_with("job:") => "job",
        r if r.starts_with("rule:") => "alert rule",
        r if r.starts_with("env:") => "environment check",
        _ => "regression",
    }
}

/// One incident: (rule, start, end, length in minutes, cause).
pub(crate) type Incident = (String, String, Option<String>, i64, String);

/// The incidents as a data table: an ongoing one is a red tag with an
/// alert icon and says "ongoing"; the pager pages back in time.
pub(crate) fn incidents_table(
    pid: &str,
    incidents: &[Incident],
    older: Option<i64>,
    paged: bool,
) -> Markup {
    let newest = format!("/p/{pid}/uptime");
    let before = older.map(|b| format!("/p/{pid}/uptime?before={b}"));
    let mut links: Vec<(&str, &str)> = Vec::new();
    if paged {
        links.push((newest.as_str(), "Newest incidents"));
    }
    if let Some(b) = &before {
        links.push((b.as_str(), "Older incidents"));
    }
    let summary = match incidents.len() {
        0 => String::new(),
        1 => "1 incident, newest first".to_owned(),
        n => format!("{n} incidents, newest first"),
    };
    TableCard {
        label: "Incidents and alerts",
        head: html! { h2 { (icon("alert")) "Incidents and alerts" } },
        cols: &[
            Col::Shown("What"),
            Col::Shown("Started"),
            Col::Shown("Ended"),
            Col::Num("Length"),
            Col::Shown("Cause"),
        ],
        body: html! {
            @if incidents.is_empty() {
                tr { td.muted colspan="5" { @if paged { "No older incident." } @else { "None." } } }
            }
            @for (rule, start, end, mins, cause) in incidents {
                tr {
                    td { @if end.is_none() {
                        span.tag.tone-bad { (icon("alert")) (incident_kind(rule)) }
                    } @else {
                        span.tag { (incident_kind(rule)) }
                    } }
                    td.when.muted { (start) }
                    td.when { @match end { Some(e) => span.muted { (e) }, None => strong { "ongoing" } } }
                    td.num { (mins) " min" }
                    td.small { (cause) }
                }
            }
        },
        foot: if summary.is_empty() && links.is_empty() {
            html! {}
        } else {
            crate::tables::pager(&summary, &links)
        },
    }
    .render()
}

/// A timeline entry's type: (words, tag tone, icon).
fn mark_type(m: &Mark) -> (&'static str, &'static str, &'static str) {
    match m.what {
        What::Release => ("release", "tag tone-accent", "release"),
        What::Rollback => ("rollback", "tag tone-warn", "release"),
        What::Map => ("map change", "tag tone-info", "route"),
        What::Flag => ("flag change", "tag tone-info", "flag"),
        What::Survey => ("survey change", "tag tone-info", "idea"),
        What::Goal => ("goal", "tag tone-good", "task"),
        What::Alert => {
            let word = m.rule.as_deref().map_or("alert", incident_kind);
            let glyph = if word == "regression" {
                "down"
            } else {
                "alert"
            };
            (word, "tag tone-bad", glyph)
        }
        What::Note => ("note", "tag", "idea"),
    }
}

/// The timeline as a data table: a group row per day, newest day first,
/// each entry with its typed marker, who, and Delete on the notes the
/// viewer may delete.
pub(crate) fn timeline_table(pid: &str, marks: &[Mark], me: &str, admin: bool) -> Markup {
    if marks.is_empty() {
        return html! {
            section.card.empty aria-labelledby="tl-empty-h" {
                (empty_art())
                div {
                    h2 #tl-empty-h { "Nothing on the timeline yet" }
                    p { "Releases, flag and survey changes, feature map pushes, incidents and notes from the last 90 days show up here, grouped by day." }
                }
            }
        };
    }
    let mut sorted: Vec<&Mark> = marks.iter().collect();
    // Stable: the order of a day's entries is kept.
    sorted.sort_by(|a, b| b.day.cmp(&a.day));
    let body = html! {
        @for (i, m) in sorted.iter().enumerate() {
            @if i == 0 || sorted.get(i - 1).is_some_and(|p| p.day != m.day) {
                tr.group { td colspan="4" { time datetime=(m.day) { (day_label(&m.day)) } } }
            }
            @let (word, class, glyph) = mark_type(m);
            tr {
                td { span class=(class) { (icon(glyph)) (word) } }
                td {
                    @if let Some(to) = &m.link { a href=(to) { (m.text) } } @else { (m.text) }
                    @if m.open {
                        " " span.tag.tone-bad { "ongoing" }
                    } @else if let Some(end) = m.ends.as_ref().filter(|end| **end != m.day) {
                        span.muted { ", until " time datetime=(end) { (day_label(end)) } }
                    }
                }
                td.muted { (m.by.as_deref().unwrap_or("—")) }
                td { @if let (Some(id), Some(a)) = (m.id, &m.author_id) {
                    @if admin || a == me {
                        a.btn.ghost href=(crate::detail::confirm_item_href(&format!("/p/{pid}/timeline"), Confirm::Delete, &id.to_string())) aria-label="Delete this note" { "Delete…" }
                    }
                } }
            }
        }
    };
    TableCard {
        label: "What changed",
        head: html! {},
        cols: &[
            Col::Shown("Type"),
            Col::Shown("What"),
            Col::Shown("By"),
            Col::Hidden("Actions"),
        ],
        body,
        foot: crate::tables::pager(
            &format!(
                "{} entr{}, newest day first",
                marks.len(),
                if marks.len() == 1 { "y" } else { "ies" }
            ),
            &[],
        ),
    }
    .render()
}

/// Ask when no model is set up: one line, with where to set one up for
/// admins and whom to ask for the others.
pub(crate) fn ask_off(admin: bool) -> Markup {
    html! {
        section.card.empty aria-label="Ask is off" {
            p {
                "Ask is off: it needs a model. "
                @if admin { a href="/settings/ai" { "Set up AI" } } @else { "Ask an admin to set one up." }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn mark(day: &str, kind: &str, text: &str) -> Mark {
        let (what, rule) = match kind {
            "release" => (What::Release, None),
            "alert" => (What::Alert, Some("guardrail:g1:bounce_rate".into())),
            _ => (What::Note, None),
        };
        Mark {
            day: day.into(),
            kind: kind.into(),
            text: text.into(),
            what,
            rule,
            ..Mark::default()
        }
    }

    #[test]
    fn the_uptime_line_says_down_only_when_the_app_is_down() {
        let down = uptime_status("down", Some("2026-11-26 08:00")).into_string();
        assert!(down.contains("Down") && !down.contains("Up<"));
        assert!(down.contains("2026-11-26 08:00"), "since when");
        for other in ["up", "maintenance", "off", "unknown"] {
            let h = uptime_status(other, None).into_string();
            assert!(!h.contains("Down"), "{other}: {h}");
            assert_ne!(h, down);
        }
        assert!(uptime_status("up", None).into_string().contains("Up"));
    }

    #[test]
    fn the_timeline_has_one_group_row_per_day_newest_first() {
        // Given out of order: the older day first.
        let marks = [
            mark("2026-11-24", "note", "Pricing page shipped"),
            mark("2026-11-26", "release", "Release v2 first seen"),
            mark("2026-11-24", "alert", "Regression: bounce up"),
        ];
        let html = timeline_table("d", &marks, "me", false).into_string();
        assert_eq!(html.matches("class=\"group\"").count(), 2, "{html}");
        let (new, old) = (
            html.find("datetime=\"2026-11-26\"").unwrap(),
            html.find("datetime=\"2026-11-24\"").unwrap(),
        );
        assert!(new < old, "the newer day comes first");
        // Each entry is typed in words, not only by colour.
        assert!(html.contains("release") && html.contains("regression") && html.contains("note"));
        assert!(
            !html.contains("style=")
                && !crate::palette_script::without_palette(&html).contains("<script")
        );
    }

    #[test]
    fn a_certificate_is_not_a_regression() {
        let regression = incident_kind("guardrail:bounce_rate");
        for rule in ["cert", "cert_expired"] {
            assert_ne!(incident_kind(rule), regression, "{rule}");
        }
    }

    #[test]
    fn ask_off_is_one_empty_state_with_set_up_for_admins_only() {
        let p = ProjectInfo {
            id: "d",
            name: "D",
            key: "k",
        };
        let page = |admin: bool| {
            render(crate::ask(&AskView {
                p: &p,
                on: None,
                turns: &[],
                from: None,
                error: None,
                used: 0,
                budget: 1,
                admin,
                person_level: false,
                tz: "UTC",
            }))
        };
        let (admin, viewer) = (page(true), page(false));
        for h in [&admin, &viewer] {
            assert_eq!(h.matches("class=\"card empty\"").count(), 1);
            assert!(!h.contains("ask-q"), "no question field while off");
            assert!(!h.contains("action=\"/p/d/ask\""), "no form while off");
            assert!(h.contains("Ask is off"));
            assert!(
                !h.contains("style=")
                    && !crate::palette_script::without_palette(h).contains("<script")
            );
        }
        assert!(admin.contains("href=\"/settings/ai\">Set up AI"));
        assert!(viewer.contains("Ask an admin"));
        assert!(!viewer.contains("Set up AI"));
    }

    /// Just before midnight UTC is the next day in Paris.
    #[test]
    fn a_question_has_the_time_of_the_reader() {
        let turn: crate::AskTurn = serde_json::from_value(serde_json::json!({
            "at": "2026-11-01T23:30:00.5+00:00",
            "question": "How many users?",
            "answer": "Five.",
        }))
        .unwrap();
        let p = ProjectInfo {
            id: "d",
            name: "D",
            key: "k",
        };
        let page = |tz: &str| {
            render(crate::ask(&AskView {
                p: &p,
                on: Some("ollama · m1".into()),
                turns: std::slice::from_ref(&turn),
                from: None,
                error: None,
                used: 0,
                budget: 1,
                admin: false,
                person_level: false,
                tz,
            }))
        };
        assert!(page("UTC").contains("2026-11-01 23:30"));
        assert!(page("Europe/Paris").contains("2026-11-02 00:30"));
    }

    /// The last question is open with what it proposes; the ones before are
    /// closed, newest first, and an app's text is escaped (#1436).
    #[test]
    fn ask_shows_the_last_question_then_the_field_then_the_earlier_ones() {
        let turns: Vec<crate::AskTurn> = serde_json::from_value(serde_json::json!([
            { "at": "2026-11-01T10:00:00+00:00", "question": "First one?", "answer": "A." },
            { "at": "2026-11-01T11:00:00+00:00", "question": "Second one?", "answer": "B." },
            { "at": "2026-11-01T12:00:00+00:00", "question": "Last one?",
              "answer": "<b>C</b>.\n\n- one\n- two\n\n? What next?\n\n✗ Not applied: it changed.",
              "pending": ["t1", "Goal: Finished, 84% or more by 31 March\nIt adds a goal."],
              "more_pending": [["t2", "Flag beta: off → on for 50% of people"]] },
        ]))
        .unwrap();
        let p = ProjectInfo {
            id: "d",
            name: "D",
            key: "k",
        };
        let page = |admin: bool, person_level: bool| {
            render(crate::ask(&AskView {
                p: &p,
                on: Some("ollama · m1".into()),
                turns: &turns,
                from: Some("/p/d/errors"),
                error: None,
                used: 12_000,
                budget: 400_000,
                admin,
                person_level,
                tz: "UTC",
            }))
        };
        let (admin, viewer) = (page(true, false), page(false, true));
        let at = |h: &str, what: &str| h.find(what).unwrap_or_else(|| panic!("{what}: {h}"));
        let order = [
            "Last one?",
            "Set the goal",
            "Change the flag",
            ">What next?</button>",
            "id=\"ask-q\"",
            "Earlier questions",
            "Second one?",
            "First one?",
            "Forget this conversation",
        ];
        for two in order.windows(2) {
            assert!(at(&admin, two[0]) < at(&admin, two[1]), "{two:?}");
        }
        assert!(admin.contains("&lt;b&gt;C&lt;/b&gt;") && !admin.contains("<b>C</b>"));
        assert!(admin.contains("<li>one</li><li>two</li>"), "{admin}");
        assert!(
            admin.contains("Ask again"),
            "a refused change is asked again"
        );
        assert_eq!(admin.matches("/ask/decline").count(), 2);
        assert!(
            admin.contains("Nothing changes until you click. The proposal ends in 30 minutes.")
        );
        assert!(admin.contains("up to two minutes"));
        assert!(admin.contains("It reads nothing about one person"));
        assert!(
            admin.contains("12.0K of 400.0K tokens used today"),
            "{admin}"
        );
        assert!(admin.contains("/ask/sent") && admin.contains("person_level"));

        assert_eq!(viewer.matches("An admin can apply it.").count(), 2);
        assert!(!viewer.contains("/ask/confirm") && !viewer.contains("/ask/decline"));
        assert!(!viewer.contains("/ask/sent") && !viewer.contains("person_level"));
        assert!(viewer.contains("it can also read user ids"));
        for h in [&admin, &viewer] {
            assert!(h.contains("It never reads a recorded session."));
            assert!(h.contains("/ask/export.md"));
        }
    }

    /// Under an answer: its curve in blue, its facts that open their page,
    /// the query of one read with SQL, and what they do not prove. A turn
    /// without facts keeps its list of evidence (#1437).
    #[test]
    fn an_answer_shows_its_curve_its_sources_and_its_limit() {
        let turns: Vec<crate::AskTurn> = serde_json::from_value(serde_json::json!([
            { "at": "2026-11-01T10:00:00+00:00", "question": "Old?", "answer": "A.",
              "evidence": [["Home", "/p/d"], ["SQL", "SELECT 1"]] },
            { "at": "2026-11-01T12:00:00+00:00", "question": "New?", "answer": "B.",
              "evidence": [["Trend", "/p/d"]],
              "limit": "Few <i>people</i>.",
              "facts": [
                { "id": "f1", "value": "31%", "text": "of people used <script>x</script>",
                  "source": "Features", "period": "last 30 days",
                  "link": "/p/d/features/export?env=production" },
                { "id": "f2", "text": "2 rows", "source": "SQL", "query": "SELECT 2" },
                { "id": "f3", "text": "elsewhere", "source": "X", "link": "https://x.example" },
              ],
              "chart": { "title": "People who used Export", "from": "2026-10-30",
                "now": [4.0, null, 6.0], "before_from": "2026-10-27",
                "before": [1.0, 2.0, 3.0], "releases": [[2, "v2.4"]] } },
        ]))
        .unwrap();
        let p = ProjectInfo {
            id: "d",
            name: "D",
            key: "k",
        };
        let h = render(crate::ask(&AskView {
            p: &p,
            on: Some("ollama · m1".into()),
            turns: &turns,
            from: None,
            error: None,
            used: 0,
            budget: 1,
            admin: false,
            person_level: false,
            tz: "UTC",
        }));
        for said in [
            "href=\"/p/d/features/export?env=production\"",
            "<strong class=\"num\">31%</strong>",
            "Features, last 30 days",
            "&lt;script&gt;x&lt;/script&gt;",
            "Few &lt;i&gt;people&lt;/i&gt;.",
            "<pre>SELECT 2</pre>",
            "aria-label=\"People who used Export: from 4 on 30 October to 6 on 1 November.\"",
            "Show as a table",
            "3 days before",
            "v2.4",
            "tone-use",
            "Evidence (2)",
        ] {
            assert!(h.contains(said), "{said}: {h}");
        }
        assert!(!h.contains("Evidence (1)"), "the facts say it");
        assert!(!h.contains("https://x.example"), "only our pages");
        assert!(!h.contains("tone-better") && !h.contains("tone-worse"));
        assert!(!h.contains("<script>x"));
    }

    /// The box shows what is stored: unticked while it was on, a Save
    /// would switch it off without a word.
    #[test]
    fn ask_ticks_the_person_level_box_when_it_is_allowed() {
        let p = ProjectInfo {
            id: "d",
            name: "D",
            key: "k",
        };
        let box_of = |person_level: bool| {
            let html = render(crate::ask(&AskView {
                p: &p,
                on: Some("ollama · m1".into()),
                turns: &[],
                from: None,
                error: None,
                used: 0,
                budget: 1,
                admin: true,
                person_level,
                tz: "UTC",
            }));
            let at = html.find("name=\"person_level\"").unwrap();
            html[at..].split('>').next().unwrap().to_owned()
        };
        assert!(box_of(true).contains(" checked"));
        assert!(!box_of(false).contains(" checked"));
    }

    /// The GitHub token is one for every project: a project without a
    /// repository says that it is stored, so nobody replaces it for want
    /// of seeing it.
    #[test]
    fn tickets_say_the_token_is_stored_before_a_repository_is_set() {
        let p = ProjectInfo {
            id: "d",
            name: "D",
            key: "k",
        };
        let page = |link, admin| render(crate::tickets(&p, &[], &[], link, admin));
        let stored = page(("", true), true);
        assert!(
            stored.contains("token stored") && stored.contains("leave empty to keep it"),
            "{stored}"
        );
        let none = page(("acme/app", false), true);
        assert!(
            none.contains("no token") && !none.contains("leave empty to keep it"),
            "{none}"
        );
        // The others are told whom to ask while the link is not complete.
        let ask = "An instance admin links the app's GitHub repository here.";
        for (link, asked) in [
            (("", true), true),
            (("acme/app", false), true),
            (("acme/app", true), false),
        ] {
            assert_eq!(page(link, false).contains(ask), asked, "{link:?}");
        }
    }
}
