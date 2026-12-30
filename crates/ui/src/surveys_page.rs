//! The Surveys page and the form of one survey.

use super::*;

/// The answer types of a survey: (form value, label).
pub(crate) const SURVEY_KINDS: [(&str, &str); 4] = [
    ("rating", "Rating 1–5"),
    ("yes_no", "Yes / no"),
    ("choice", "One choice"),
    ("text", "Free text"),
];

/// The cohorts a follow-up question can ask (#1131), as the editor
/// offers them.
pub(crate) const SURVEY_COHORTS: [(&str, &str); 4] = [
    ("abandoned", "Left a task of a feature unfinished"),
    ("at_risk", "Users of an account at risk, as you define it"),
    ("churned", "Sent the churn event"),
    ("not_great", "Answered Not great to the mood check"),
];

/// The answer type checked in the editor: the stored one, or a rating for
/// a value the form does not offer, so exactly one option is checked.
fn survey_kind(kind: &str) -> &'static str {
    SURVEY_KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or("rating", |(k, _)| k)
}

/// Create or edit a micro-survey (#220). Without `may_change` (an admin
/// or an App maintainer) the form does not show.
pub fn survey_edit(
    p: &ProjectInfo<'_>,
    survey: Option<&openlens_flags::survey::Survey>,
    error: Option<&str>,
    confirm: Option<Confirm>,
    may_change: bool,
) -> Markup {
    use crate::detail::{confirm_dialog, confirm_href, danger_item, danger_zone, typed_form};
    let new = survey.is_none_or(|s| s.key.is_empty());
    let s = survey.cloned().unwrap_or(openlens_flags::survey::Survey {
        key: String::new(),
        question: String::new(),
        kind: "rating".into(),
        choices: Vec::new(),
        trigger: String::new(),
        enabled: false,
        sample: 10,
        roles: Vec::new(),
        target: None,
    });
    let t = s.target.as_ref();
    let cohort = t.map_or("", |t| t.cohort.as_str());
    let (t_feature, t_step) = (
        t.and_then(|t| t.feature.as_deref()).unwrap_or(""),
        t.and_then(|t| t.step.as_deref()).unwrap_or(""),
    );
    let limit = |v: Option<u8>| v.map_or_else(String::new, |n| n.to_string());
    let (t_idle, t_drop) = (
        limit(t.and_then(|t| t.idle_days)),
        limit(t.and_then(|t| t.min_drop)),
    );
    layout(
        "Surveys",
        Some(p),
        html! {
            div.heading { div {
                h1 { @if new { "New survey" } @else { "Survey " code { (s.key) } } }
                p.muted { a href={ "/p/" (p.id) "/surveys" } { "← Surveys" } " · one question, right after a moment of value, once per user" }
            } }
            @if let Some(e) = error { p.alert role="alert" { (e) } }
            // The form card (#551): the answer type is a segmented control,
            // radio inputs carrying the select's name and values.
            @if !may_change {
                section.card { p.muted { "Admins and App maintainers create and change surveys." } }
            } @else { form.card.wide.form-card method="post" action={ "/p/" (p.id) "/surveys-edit" } aria-labelledby="survey-h" {
                input type="hidden" name="original" value=(if new { "" } else { survey.map_or("", |x| x.key.as_str()) });
                div.section-head { h2 #survey-h { (icon("idea")) "Question" } }
                div.form-grid {
                    label.field { "Key" input type="text" name="key" value=(s.key) required maxlength="64" pattern="[a-z0-9_-]+" placeholder="writing-usefulness"; small { "Lowercase letters, digits, - and _." } }
                    label.field.wide { "Question" input type="text" name="question" value=(s.question) required maxlength="200" placeholder="How useful was writing today?"; }
                    fieldset.field.wide {
                        legend { "Answer" }
                        div.seg {
                            @for (k, l) in SURVEY_KINDS {
                                label { input type="radio" name="kind" value=(k) checked[survey_kind(&s.kind) == k]; (l) }
                            }
                        }
                    }
                    label.field { "Choices" input type="text" name="choices" value=(openlens_flags::names_text(&s.choices)) placeholder="for One choice: 2 to 6"; small { "One choice only: 2 to 6, comma-separated." } }
                    label.field { "After the event" input type="text" name="trigger" value=(s.trigger) required maxlength="100" placeholder="entry_saved"; small { "Asked right after this event, once per user." } }
                    label.field { "Ask % of users" input type="number" name="sample" min="0" max="100" value=(s.sample); }
                    label.field { "Only roles" input type="text" name="roles" value=(openlens_flags::names_text(&s.roles)) placeholder="every role"; small { "Comma-separated. Empty: every role." } }
                    // A follow-up question (#1131, D-186): one cohort only.
                    label.field { "Who is asked"
                        select name="cohort" {
                            option value="" selected[cohort.is_empty()] { "Everyone the event reaches" }
                            @for (k, l) in SURVEY_COHORTS { option value=(k) selected[cohort == k] { (l) } }
                        }
                        small { "A cohort read from the last 30 days makes it a follow-up question." }
                    }
                    label.field { "Feature" input type="text" name="target_feature" value=(t_feature) maxlength="64" placeholder="export"; small { "Left unfinished only: the feature's key in the map." } }
                    label.field { "Step event" input type="text" name="target_step" value=(t_step) maxlength="100" placeholder="export_started"; small { "Optional: the step they stopped after." } }
                    label.field { "Days without activity" input type="number" name="target_idle_days" min="1" max="30" value=(t_idle) placeholder="14"; small { "Account at risk only: nobody in it was active for this many days or more." } }
                    label.field { "Points of active people lost" input type="number" name="target_min_drop" min="1" max="100" value=(t_drop) placeholder="30"; small { "Account at risk only: against the 30 days before. Give one of the two, or both." } }
                }
                label.switch {
                    input type="checkbox" role="switch" name="enabled" checked[s.enabled];
                    span { b { "On" } small { "Off: nobody is asked. A follow-up question is saved off: an admin switches it on from the Surveys page." } }
                }
                (crate::project_settings::form_foot(if new { "Create" } else { "Save" }, html! {
                    "Answers are " code { "$survey" } " events: " a href={ "/p/" (p.id) "/events?event=%24survey" } { "see them in Events" } ", export them from Settings."
                }))
            } }
            @if !new && may_change {
                @let page = format!("/p/{}/surveys-edit?key={}", p.id, url_enc(&s.key));
                @let what = "Nobody is asked any more. The answers already given stay (they are events).";
                (danger_zone("survey-danger", "Danger zone", danger_item("Delete the survey",
                    html! { (what) },
                    html! { a.btn.danger-btn href=(confirm_href(&page, Confirm::Delete)) { "Delete…" } })))
                @if confirm == Some(Confirm::Delete) {
                    (confirm_dialog(&format!("Delete the survey {}?", s.key), html! { (what) },
                        typed_form(&format!("/p/{}/surveys/{}/delete", p.id, url_enc(&s.key)), &s.key, "Delete", &page)))
                }
            }
        },
    )
}

/// Who a follow-up question asks (#1131), in words.
fn asks(t: &openlens_flags::survey::Target) -> Markup {
    let feature = t.feature.as_deref().unwrap_or("");
    html! {
        @match (t.cohort.as_str(), t.step.as_deref()) {
            ("abandoned", Some(step)) => { "people who stopped after " code { (step) } " in " code { (feature) } " without finishing" }
            ("abandoned", None) => { "people who left " code { (feature) } " unfinished" }
            ("at_risk", _) => {
                "the users of accounts"
                @if let Some(d) = t.idle_days { " without activity for " (d) " days or more" }
                @if t.idle_days.is_some() && t.min_drop.is_some() { " and" }
                @if let Some(p) = t.min_drop { " whose share of active people fell by " (p) " points or more" }
            }
            ("churned", _) => { "people who sent the churn event" }
            ("not_great", _) => { "people whose last mood answer was Not great" }
            (other, _) => { (other) }
        }
    }
}

/// How many free answers `r` has that the reader is not given; none when there
/// is none, or when they are there.
pub(crate) fn kept_back(r: &openlens_engine::surveys::SurveyResults) -> Option<String> {
    (r.texts > 0 && r.latest_text.is_empty()).then(|| {
        let s = if r.texts == 1 { "" } else { "s" };
        format!("{} text{s}, only admins read them.", compact(r.texts))
    })
}

/// Micro-surveys and their answers. A follow-up question (#1131, D-186)
/// says who it asks and how many people that is now (`sizes`); only an
/// admin switches one on. `may_change`: an admin or an App maintainer;
/// anyone else reads the page without its forms. `results`: the answers, or
/// why they could not be read.
pub fn surveys(
    p: &ProjectInfo<'_>,
    list: &[openlens_flags::survey::Survey],
    results: Result<&[openlens_engine::surveys::SurveyResults], &str>,
    sizes: &std::collections::BTreeMap<String, openlens_engine::cohorts::Size>,
    admin: bool,
    may_change: bool,
) -> Markup {
    layout(
        "Surveys",
        Some(p),
        html! {
            div.heading {
                div {
                    h1 { "Micro-surveys" }
                    p.muted { "One question, right after a moment of value, to a sample of users, once each. Create them here or let agents do it (" code { "set_survey" } "); answers are " code { "$survey" } " events." }
                }
                @if may_change { a.btn href={ "/p/" (p.id) "/surveys-edit" } { (icon("plus")) "New survey" } }
            }
            @if let (Err(e), false) = (results, list.is_empty()) {
                p.alert role="alert" { "The answers could not be read now: " (e) }
            }
            @if list.is_empty() {
                section.card.empty aria-labelledby="no-surveys" {
                    (crate::tables::empty_art())
                    div {
                        h2 #no-surveys { "No survey yet" }
                        p { "Ask your agent, in plain words, for example:" }
                        pre.snippet { code { "After entry_saved, ask 10% of users how useful writing felt, 1 to 5." } }
                        p { "It sets the survey up with " code { "set_survey" } ". Answers then arrive here, and in Events as " code { "$survey" } "." }
                        @if may_change { div.actions { a.btn.primary href={ "/p/" (p.id) "/surveys-edit" } { (icon("plus")) "New survey" } } }
                    }
                }
            }
            @for s in list {
                @let r = results.ok().and_then(|all| all.iter().find(|r| r.key == s.key));
                @let answered = r.map_or(0, |r| r.answered);
                @let max = r.map_or(1, |r| r.answers.iter().map(|a| a.1).max().unwrap_or(1)).max(1) as f64;
                section.card.wide.survey {
                    div.section-head {
                        h2 { (icon("idea")) (s.question) }
                        @if may_change { a href={ "/p/" (p.id) "/surveys-edit?key=" (url_enc(&s.key)) } { "Edit" } }
                    }
                    p.meta {
                        @if s.enabled { span.tag.tone-good { (icon("task")) "on" } } @else { span.tag { (icon("ban")) "off" } }
                        span.tag.tone-info { (s.kind) }
                        span { "after " code { (s.trigger) } " · " (s.sample) "% of "
                            @if s.roles.is_empty() { "everyone" } @else { (s.roles.join(", ")) }
                            @if results.is_ok() { " · " (compact(answered)) " answers" }
                            @if let Some(r) = r { " · " (compact(r.dismissed)) " dismissed" } }
                    }
                    @if let Some(t) = &s.target {
                        @let size = sizes.get(&s.key);
                        p.small {
                            span.tag.tone-info { "follow-up" } " Asks only " (asks(t))
                            @if let Some(z) = size {
                                " · " strong { (compact(z.people as i64)) } " people now"
                                @if z.capped { " (the first " (compact(openlens_engine::cohorts::MAX_MEMBERS as i64)) ")" }
                            }
                            "."
                        }
                        @if let Some(note) = size.and_then(|z| z.note.as_deref()) { p.small.muted { (note) } }
                        @if !admin && !s.enabled { p.small.muted { "Only an admin switches a follow-up question on." } }
                    }
                    @let locked = s.target.is_some() && !s.enabled && !admin;
                    @if may_change { form.inline method="post" action={ "/p/" (p.id) "/surveys/" (url_enc(&s.key)) } {
                        label { input type="checkbox" role="switch" name="enabled" checked[s.enabled] disabled[locked]; " on" }
                        label { "sample " input type="number" name="sample" min="0" max="100" value=(s.sample); "%" }
                        button.soft type="submit" { "Save" }
                    } }
                    @if let Some(r) = r {
                        @if let Some(m) = r.mean { p { "Mean " strong { (format!("{m:.1}")) } " / 5" } }
                        @if s.kind != "text" && !r.answers.is_empty() {
                            table.bars { tbody { @for (a, n) in &r.answers {
                                tr { th scope="row" { (a) } td.meter { (meter(*n as f64 / max)) } td.num { (compact(*n)) } }
                            } } }
                        }
                        @if !r.by_role.is_empty() {
                            p.small { "By role: " @for (i, (role, m, n)) in r.by_role.iter().enumerate() { @if i > 0 { " · " } strong { (role) } " " (format!("{m:.1}")) span.muted { " (" (n) ")" } } }
                        }
                        @if !r.latest_text.is_empty() {
                            h3.small { "Latest answers" }
                            ul { @for t in &r.latest_text { li { q { (t) } } } }
                        }
                        @if let Some(n) = kept_back(r) { p.small.muted { (n) } }
                    }
                }
            }
        },
    )
}
