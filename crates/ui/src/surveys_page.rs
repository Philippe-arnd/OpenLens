//! The Surveys page and the form of one survey.

use std::collections::BTreeMap;

use openlens_engine::cohorts::Size;
use openlens_engine::commands::surveys::Listed;
use openlens_engine::surveys::SurveyResults;
use openlens_featuremap::FeatureMap;
use openlens_flags::survey::Survey;

use super::*;
use crate::draw::{Tone, n1, ratio};
use crate::list_cells::{
    Column, count_of, names, on_off, said_cell, state_name, switch_button, switched,
};
use crate::rows::{ListLine, line_title, list_line};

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
                h1 { @if new { "New question" } @else { "Survey " code { (s.key) } } }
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
                    span { b { "On" } small { "Off: nobody is asked. A follow-up question is saved off: an admin switches it on in the list of surveys." } }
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

/// What the Surveys page shows.
#[derive(Debug, Clone, Copy)]
pub struct SurveysView<'a> {
    /// The surveys, by key.
    pub surveys: &'a [Listed],
    /// Their answers, or why they could not be read.
    pub results: Result<&'a [SurveyResults], &'a str>,
    /// The days of the answers.
    pub days: &'a crate::list_cells::Days,
    /// Whether the reader is given the free answers.
    pub texts: bool,
    /// The names of the features.
    pub map: Option<&'a FeatureMap>,
    /// How many people a follow-up question asks now, by survey.
    pub sizes: &'a BTreeMap<String, Size>,
    /// Only an admin switches a follow-up question on (#1131, D-186).
    pub admin: bool,
    /// An admin or an App maintainer; anyone else reads the page without its
    /// forms.
    pub may_change: bool,
}

impl SurveysView<'_> {
    fn results(&self, key: &str) -> Option<&SurveyResults> {
        self.results.ok()?.iter().find(|r| r.key == key)
    }

    /// Whether the reader may turn `s` on or off.
    fn may_switch(&self, s: &Survey) -> bool {
        self.may_change && (self.admin || s.enabled || s.target.is_none())
    }
}

/// "1 person in 10", as the sample says it.
fn asked(sample: u8) -> String {
    match sample {
        0 => "nobody".into(),
        100.. => "everyone".into(),
        n if 100 % n == 0 => format!("1 person in {}", 100 / n),
        n => format!("{n}% of people"),
    }
}

/// When and whom a survey asks: "After Checkout, 1 person in 10".
fn when(x: &Listed, map: Option<&FeatureMap>) -> String {
    let s = &x.survey;
    let feature = x.feature.as_deref().map(|key| {
        let known = map.and_then(|m| m.features.iter().find(|f| f.key == key));
        known.map_or(key, |f| f.name.as_str())
    });
    let after = match (feature, s.trigger.as_str()) {
        (Some(name), _) => name,
        (None, "$pageview") => "a page view",
        (None, event) => event,
    };
    let only = if s.roles.is_empty() {
        String::new()
    } else {
        format!(", only {}", s.roles.join(", "))
    };
    let follow_up = if s.target.is_some() {
        ", a follow-up question"
    } else {
        ""
    };
    format!("After {after}, {}{only}{follow_up}", asked(s.sample))
}

/// A mark as people read it.
fn mark_word(mark: &str) -> &str {
    match mark {
        "yes" => "Yes",
        "no" => "No",
        m => m,
    }
}

/// How many gave a mark or a choice, not a text.
fn marked(r: &SurveyResults) -> i64 {
    r.answered - r.texts
}

/// How many gave each mark: one column per mark, with its name below.
fn mark_columns(marks: &[(String, i64)]) -> Markup {
    let each: Vec<String> = marks
        .iter()
        .map(|(m, n)| format!("{m}: {}", count_of(*n, "answer", "answers")))
        .collect();
    let most = marks.iter().map(|m| m.1).max().unwrap_or(0) as f64;
    let width = marks.len() * 26;
    html! {
        svg class={ "marks " (Tone::Use.class()) } width=(width) height="42" role="img" aria-label=(each.join(", ")) {
            @for (i, (mark, n)) in marks.iter().enumerate() {
                // No answer is still a mark on the line.
                @let h = (26.0 * ratio(*n as f64, most)).max(1.0);
                rect x=(i * 26 + 3) y=(n1(28.0 - h)) width="20" height=(n1(h)) rx="1" {}
                text x=(i * 26 + 13) y="41" text-anchor="middle" { (mark) }
            }
        }
    }
}

/// What came out of a survey, in one cell.
fn outcome(s: &Survey, r: Option<&SurveyResults>) -> Markup {
    let none = html! { span.muted { "No answer yet" } };
    let Some(r) = r.filter(|r| r.answered > 0) else {
        return none;
    };
    if s.kind == "text" || marked(r) == 0 {
        let read = || {
            format!(
                "{}, read them in Feedback",
                count_of(r.texts, "text", "texts")
            )
        };
        return html! { (kept_back(r).unwrap_or_else(read)) };
    }
    if let Some(mean) = r.mean {
        return html! {
            span.ll-bar { strong.num { (format!("{mean:.1}")) } (mark_columns(&r.marks)) }
        };
    }
    // The first of those that were given the most.
    let most = r.marks.iter().map(|m| m.1).max().unwrap_or(0);
    match r.marks.iter().find(|m| m.1 == most && most > 0) {
        Some((name, n)) => {
            html! { strong { (mark_word(name)) } " " (pct(*n as f64 / marked(r) as f64)) }
        }
        None => none,
    }
}

/// What the line of a survey opens on.
fn facts(x: &Listed, v: &SurveysView<'_>) -> Vec<(&'static str, Markup)> {
    let s = &x.survey;
    let mut out = vec![(
        "Asked",
        html! { "Right after " code { (s.trigger) } ", once per person" },
    )];
    if let Some(t) = &s.target {
        let size = v.sizes.get(&s.key);
        out.push((
            "Only",
            html! {
                (asks(t))
                @if let Some(z) = size {
                    ": " strong { (compact(z.people as i64)) } " people now"
                    @if z.capped { " (the first " (compact(openlens_engine::cohorts::MAX_MEMBERS as i64)) ")" }
                }
                @if let Some(note) = size.and_then(|z| z.note.as_deref()) { br; span.small.muted { (note) } }
                @if !v.admin && !s.enabled { br; span.small.muted { "Only an admin switches a follow-up question on." } }
            },
        ));
    }
    let Some(r) = v.results(&s.key) else {
        return out;
    };
    if marked(r) > 0 {
        out.push((
            "Answers",
            html! { ul.plain-list {
                @for (m, n) in &r.marks { li { (mark_word(m)) ": " strong.num { (compact(*n)) } } }
            } },
        ));
    }
    if !r.by_role.is_empty() {
        out.push((
            "By role",
            html! { ul.plain-list {
                @for (role, mean, n) in &r.by_role {
                    li { (role) ": " strong.num { (format!("{mean:.1}")) } " " span.muted { "from " (count_of(*n, "answer", "answers")) } }
                }
            } },
        ));
    }
    if r.dismissed > 0 {
        out.push((
            "Closed",
            html! { (count_of(r.dismissed, "person", "people")) " closed it without an answer" },
        ));
    }
    if let Some(n) = kept_back(r) {
        out.push(("Texts", html! { (n) }));
    } else if !r.latest_text.is_empty() {
        out.push((
            "Latest texts",
            html! { ul.plain-list { @for t in &r.latest_text { li { q { (t) } } } } },
        ));
    }
    out
}

/// A survey: its line, and its switch beside it for who may use it.
fn survey_line(pid: &str, x: &Listed, v: &SurveysView<'_>) -> Markup {
    let s = &x.survey;
    let r = v.results(&s.key);
    let base = format!("/p/{pid}/surveys/{}", url_enc(&s.key));
    let unread = v.results.is_err();
    let texts = v.texts && r.is_some_and(|r| r.texts > 0);
    let line = list_line(&ListLine {
        id: None,
        cells: html! {
            (line_title(&s.question, &when(x, v.map)))
            @if unread {
                (said_cell(RESULT, html! { span.muted { "Not read" } }))
                (said_cell(ANSWERS, html! { span.muted { "Not read" } }))
            } @else {
                (said_cell(RESULT, outcome(s, r)))
                (said_cell(ANSWERS, html! { (count_of(r.map_or(0, |r| r.answered), "answer", "answers")) }))
            }
        },
        facts: facts(x, v),
        actions: html! {
            @if texts { a.btn.sm href={ "/p/" (pid) "/feedback" } { "Read them in Feedback" } }
            @if v.may_change {
                a.btn.sm href={ "/p/" (pid) "/surveys-edit?key=" (url_enc(&s.key)) } { "Edit" }
                form.inline method="post" action=(base) {
                    @if s.enabled { input type="hidden" name="enabled" value="on"; }
                    label { "Ask " input type="number" name="sample" min="0" max="100" value=(s.sample); " % of people" }
                    button.btn.sm type="submit" { "Save" }
                }
            }
        },
        open: false,
    });
    let switch = if v.may_switch(s) {
        switch_button(
            &base,
            "enabled",
            s.enabled,
            &format!("Ask “{}”", s.question),
            html! {},
        )
    } else {
        on_off(s.enabled)
    };
    switched(line, switch)
}

const RESULT: Column<'static> = ("Result", true);
const ANSWERS: Column<'static> = ("Answers", false);

/// The survey whose ratings have the lowest mean, when at least two have one
/// and they are not the same as shown.
fn lowest(v: &SurveysView<'_>) -> Markup {
    let shown = |mean: f64| (mean * 10.0).round() as i64;
    let rated: Vec<(&Survey, &SurveyResults, f64)> = v
        .surveys
        .iter()
        .filter_map(|x| {
            let r = v.results(&x.survey.key)?;
            Some((&x.survey, r, r.mean?))
        })
        .collect();
    let Some(low) = rated.iter().map(|x| shown(x.2)).min() else {
        return html! {};
    };
    let mut at = rated.iter().filter(|x| shown(x.2) == low);
    match (at.next(), at.next()) {
        (Some((s, r, mean)), None) if rated.len() > 1 => list_sentence(html! {
            strong { "“" (s.question) "”" } " has the lowest mark: " (format!("{mean:.1}")) " of 5, from "
            (count_of(marked(r), "answer", "answers")) "."
        }),
        _ => html! {},
    }
}

/// The surveys of a project, one line each.
pub fn surveys(p: &ProjectInfo<'_>, v: &SurveysView<'_>) -> Markup {
    let list = v.surveys;
    let on = list.iter().filter(|x| x.survey.enabled).count();
    let new = html! {
        @if v.may_change { a.btn.primary href={ "/p/" (p.id) "/surveys-edit" } { (icon("plus")) "New question" } }
    };
    let days = crate::days_read(&v.days.from, &v.days.to);
    layout(
        "Surveys",
        Some(p),
        html! {
            (page_head(&PageHead {
                title: "Surveys",
                about: Some(html! {
                    "One question, right after a moment in your app, once per person. You write it here, or an agent does with "
                    code { "set_survey" } ". Each answer is also a " code { "$survey" } " event."
                }),
                line: html! {
                    @if !list.is_empty() { (on) " on, " (list.len() - on) " off." }
                },
                actions: if list.is_empty() { html! {} } else { new.clone() },
            }))
            @if list.is_empty() {
                section.card.empty aria-labelledby="no-surveys" {
                    (crate::tables::empty_art())
                    div {
                        h2 #no-surveys { "No survey yet" }
                        p { "Ask your agent, in plain words, for example:" }
                        pre.snippet { code { "After entry_saved, ask 10% of users how useful writing felt, 1 to 5." } }
                        p { "It sets the survey up with " code { "set_survey" } ". The answers then arrive here." }
                        div.actions { (new) }
                    }
                }
            } @else {
                @if let Err(why) = v.results {
                    p.alert role="alert" { "The answers could not be read now: " (why) }
                }
                section.card {
                    div.title-row {
                        h2 { "All questions" }
                        (crate::glossary::bubble("surveys-list", "this list", html! {
                            "The mark is the average, from 1 to 5. The bars count the answers for each mark. For a choice, the answer given most often and its share. The answers are those of "
                            (days) "."
                        }))
                    }
                    (lowest(v))
                    (switched(names("Question", &[RESULT, ANSWERS]), state_name()))
                    @for x in list { (survey_line(p.id, x, v)) }
                }
            }
        },
    )
}

#[cfg(test)]
#[path = "surveys_page_tests.rs"]
mod tests;
