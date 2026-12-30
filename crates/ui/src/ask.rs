//! The Ask page (#244).
//!
//! Moved out of `settings.rs` as is (#1277).

use chrono::{Days, NaiveDate};
use openlens_engine::goals::Standing;

use crate::measure::{Chart, Day, Release, big_chart};
use crate::rows::line_title;

use super::*;

/// One question and its answer in Ask (#244), as kept: no raw tool results.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct AskTurn {
    /// When (RFC 3339).
    pub at: String,
    /// The question.
    pub question: String,
    /// The answer.
    pub answer: String,
    /// (label, link or query) behind the answer.
    #[serde(default)]
    pub evidence: Vec<(String, String)>,
    /// Tokens used.
    #[serde(default)]
    pub tokens: i64,
    /// Of them, read from the provider's cache.
    #[serde(default)]
    pub cached: i64,
    /// A change waiting for confirmation: (token, plain description).
    #[serde(default)]
    pub pending: Option<(String, String)>,
    /// The others of the same question, when it proposed several. Apart from
    /// `pending`, which older versions wrote and read alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_pending: Vec<(String, String)>,
    /// The facts the answer rests on, as the server read them (#1434); none
    /// in a turn of an older version, which has only `evidence`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<AskFact>,
    /// What the numbers do not prove, in one sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<String>,
    /// The curve behind the answer, when it rests on one (#1435).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chart: Option<AskChart>,
    /// It was given the names of feedback themes, which can echo what a
    /// person wrote: the conversation goes when somebody is erased (D-431).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub themes: bool,
}

/// One measure a day behind an answer (#1435): numbers of the whole project
/// and the names of its releases, as the server read them. Its texts are
/// data, to escape.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(default)]
pub struct AskChart {
    /// What the values are, as a title.
    pub title: String,
    /// The values are shares from 0 to 1, not counts.
    pub share: bool,
    /// The first day of `now` (UTC, `YYYY-MM-DD`): a value for each day.
    pub from: String,
    /// The days asked about. None on a day with nothing to take a share of.
    pub now: Vec<Option<f64>>,
    /// The first day of `before`; empty without it.
    pub before_from: String,
    /// As many days before them; empty when nothing was measured then.
    pub before: Vec<Option<f64>>,
    /// The releases that went out over `now`: the place of its day in `now`,
    /// and its name.
    pub releases: Vec<(usize, String)>,
}

impl AskChart {
    /// The day of the value at `i` of `now` (`YYYY-MM-DD`).
    #[must_use]
    pub fn day(&self, i: usize) -> Option<String> {
        let from: NaiveDate = self.from.parse().ok()?;
        let day = from.checked_add_days(Days::new(i as u64))?;
        Some(day.to_string())
    }

    /// A value as it is written.
    #[must_use]
    pub fn shown(&self, v: f64) -> String {
        if self.share {
            pct(v)
        } else {
            compact(v.round() as i64)
        }
    }
}

/// A number behind an answer, with where it comes from: written by the
/// server from what a lookup read, never by the model (D-430). Its texts can
/// hold a name of the app: data, to escape.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(default)]
pub struct AskFact {
    /// What the model calls it, within its question.
    pub id: String,
    /// The value as shown (`31%`); none for a conclusion or a query.
    pub value: Option<String>,
    /// What the value is, in a short sentence that follows it.
    pub text: String,
    /// The name of its page or lookup.
    pub source: String,
    /// The time it covers.
    pub period: String,
    /// The page that shows it, with the same filters.
    pub link: Option<String>,
    /// The query, for a fact read with SQL.
    pub query: Option<String>,
}

impl AskFact {
    /// Its page and the time it covers: "Features, last 30 days".
    #[must_use]
    pub fn origin(&self) -> String {
        match (self.source.as_str(), self.period.as_str()) {
            (source, "") => source.to_owned(),
            ("", period) => period.to_owned(),
            (source, period) => format!("{source}, {period}"),
        }
    }
}

impl AskTurn {
    /// Every change waiting for confirmation, in the order proposed.
    fn proposals(&self) -> impl Iterator<Item = &(String, String)> {
        self.pending.iter().chain(&self.more_pending)
    }

    /// Take the change of this token off the turn, the others still wait:
    /// its description, or none when it is not here.
    pub fn take_proposal(&mut self, token: &str) -> Option<String> {
        if self.pending.as_ref().is_some_and(|x| x.0 == token) {
            let next = (!self.more_pending.is_empty()).then(|| self.more_pending.remove(0));
            return std::mem::replace(&mut self.pending, next).map(|x| x.1);
        }
        let i = self.more_pending.iter().position(|x| x.0 == token)?;
        Some(self.more_pending.remove(i).1)
    }
}

/// What the Ask page shows (#244).
pub struct AskView<'a> {
    /// Project.
    pub p: &'a ProjectInfo<'a>,
    /// Provider and model when Ask is on.
    pub on: Option<String>,
    /// My conversation, oldest first.
    pub turns: &'a [AskTurn],
    /// The page I came from.
    pub from: Option<&'a str>,
    /// An error to show.
    pub error: Option<&'a str>,
    /// Tokens used today in the project.
    pub used: i64,
    /// Daily budget.
    pub budget: i64,
    /// Admins confirm changes.
    pub admin: bool,
    /// Person-level detail is allowed for the project now.
    pub person_level: bool,
    /// The reader's time zone.
    pub tz: &'a str,
}

/// Ask OpenLens (#244, #1436): the last question with its answer, what it
/// proposes and what to ask next, the field, then the earlier questions. One
/// line when no model is set up.
pub fn ask(v: &AskView<'_>) -> Markup {
    let p = v.p;
    let head = PageHead {
        title: "Ask",
        about: v.on.as_deref().map(|on| about(v, on)),
        line: html! { "Answers come with their numbers. Nothing changes without you." },
        actions: html! {},
    };
    layout(
        "Ask",
        Some(p),
        html! {
            (page_head(&head))
            @if let Some(e) = v.error { p.alert role="alert" { (e) } }
            @if v.on.is_none() {
                (crate::live_screens::ask_off(v.admin))
            } @else {
                div.ask {
                    @if let Some((last, before)) = v.turns.split_last() {
                        section.ask-last #last aria-label="Last question" {
                            div.ask-said {
                                h2 { (last.question) }
                                span.muted.small { (local_time(&last.at, v.tz, false)) }
                            }
                            (answered(v, last))
                            (follow_ups(p.id, &last.answer))
                        }
                        (field(v))
                        @if !before.is_empty() { (earlier(v, before)) }
                    } @else {
                        (field(v))
                    }
                    (conversation(v))
                }
            }
        },
    )
}

/// What the ⓘ says: what the model reads, what it cost, how long it stays.
fn about(v: &AskView<'_>, on: &str) -> Markup {
    html! {
        "The model (" (on) ") reads the totals and the definitions of this app. "
        @if v.person_level {
            "An admin allowed details about people here: it can also read user ids, and what each of them did. "
        } @else {
            "It reads nothing about one person, unless an admin allows it. "
        }
        "It never reads a recorded session. "
        (compact(v.used)) " of " (compact(v.budget)) " tokens used today. A conversation is kept for 30 days."
    }
}

/// The answer of a turn, and what it proposes.
fn answered(v: &AskView<'_>, t: &AskTurn) -> Markup {
    html! {
        article.card.answer-card {
            div.answer { (answer_text(v.p.id, t)) }
            @if let Some(c) = &t.chart { (curve(c)) }
            @if !t.facts.is_empty() { (sources(&t.facts)) }
            @if let Some(limit) = &t.limit { p.answer-limit { (limit) } }
            div.answer-foot {
                // A turn of before the facts (#1434) has only these.
                @if t.facts.is_empty() && !t.evidence.is_empty() {
                    details { summary.small { "Evidence (" (t.evidence.len()) ")" }
                        ul.plain-list.small { @for (label, e) in &t.evidence {
                            li { @if e.starts_with('/') { a href=(e) { (label) } } @else { (label) ": " code { (e) } } }
                        } }
                    }
                }
                span.muted.small { (t.tokens) " tokens" @if t.cached > 0 { ", " (t.cached) " from the cache" } }
            }
        }
        @for (token, desc) in t.proposals() { (proposal(v, token, desc)) }
    }
}

/// The curve of an answer, in blue: no goal and no verdict (#1437).
fn curve(c: &AskChart) -> Markup {
    let day = |i: usize| c.day(i).unwrap_or_default();
    let names: Vec<String> = (0..c.now.len()).map(day).collect();
    let days: Vec<Day<'_>> = names
        .iter()
        .enumerate()
        .map(|(i, day)| Day {
            day,
            value: c.now.get(i).copied().flatten(),
            before: c.before.get(i).copied().flatten(),
        })
        .collect();
    let releases: Vec<Release<'_>> = c
        .releases
        .iter()
        .filter_map(|(i, name)| {
            Some(Release {
                day: names.get(*i)?,
                name,
            })
        })
        .collect();
    let chart = Chart {
        name: &c.title,
        days: &days,
        before: &format!("{} days before", c.now.len()),
        show: &|v| c.shown(v),
        whole: !c.share,
        goal: None,
        standing: Standing::None,
        releases: &releases,
    };
    html! { div { h3.answer-h { (c.title) } (big_chart(&chart)) } }
}

/// Where an answer comes from: a line for each fact, which opens its page. A
/// fact read with SQL has its query instead.
fn sources(facts: &[AskFact]) -> Markup {
    html! {
        div {
            h3.answer-h { "Where it comes from" }
            @for f in facts {
                @let text = html! {
                    @if let Some(value) = &f.value { strong.num { (value) } " " }
                    span { (f.text) " " span.muted.small { (f.origin()) } }
                };
                // Only a page of ours: the link is the server's.
                @match f.link.as_deref().filter(|l| l.starts_with("/p/")) {
                    Some(link) => a.lline.fact href=(link) { (text) (icon("right")) },
                    None => div.lline.fact { (text) },
                }
                @if let Some(query) = &f.query {
                    details.fact-query { summary.small { "Its query" } pre { (query) } }
                }
            }
        }
    }
}

/// The lines of an answer that ask something next.
const NEXT: &str = "? ";
/// How the answer of a turn says that a change was not applied; the page
/// then offers to ask again.
pub const NOT_APPLIED: &str = "✗ Not applied";

/// The text of an answer: paragraphs and lists. What it proposes to ask next
/// is not in it ([`follow_ups`]).
fn answer_text(project: &str, t: &AskTurn) -> Markup {
    html! {
        @for para in t.answer.split("\n\n") {
            @let lines: Vec<&str> = para.lines().filter(|l| !l.starts_with(NEXT)).collect();
            @if !lines.is_empty() && lines.iter().all(|l| l.trim_start().starts_with("- ")) {
                ul { @for l in &lines { li { (l.trim_start().trim_start_matches("- ")) } } }
            } @else if !lines.is_empty() {
                p { @for (j, l) in lines.iter().enumerate() { @if j > 0 { br; } (l) } }
            }
            @if para.starts_with(NOT_APPLIED) { (ask_this(project, &t.question, "Ask again")) }
        }
    }
}

/// A button that asks `question`.
fn ask_this(project: &str, question: &str, label: &str) -> Markup {
    html! {
        form method="post" action={ "/p/" (project) "/ask" } {
            input type="hidden" name="question" value=(question);
            button.btn type="submit" { (label) }
        }
    }
}

/// What the answer offers to ask next, as buttons.
fn follow_ups(project: &str, answer: &str) -> Markup {
    let next: Vec<&str> = answer
        .lines()
        .filter_map(|l| l.strip_prefix(NEXT))
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .collect();
    html! {
        @if !next.is_empty() {
            div.ask-next role="group" aria-label="Ask next" { @for q in next { (ask_this(project, q, q)) } }
        }
    }
}

/// A change that waits for a click: what it is, then *No thanks* or the
/// button that names the action. The first line of `desc` is the change.
fn proposal(v: &AskView<'_>, token: &str, desc: &str) -> Markup {
    let (what, note) = desc.split_once('\n').unwrap_or((desc, ""));
    let action = if what.starts_with("Flag ") {
        "Change the flag"
    } else {
        "Set the goal"
    };
    html! {
        section.card.proposal aria-label="Proposed change" {
            div {
                span.muted.small { "Proposed change" }
                strong { (what) }
                @if !note.is_empty() { p { (note) } }
                @if v.admin {
                    p.muted.small { "Nothing changes until you click. The proposal ends in 30 minutes." }
                } @else {
                    p.muted.small { "An admin can apply it." }
                }
            }
            @if v.admin {
                form method="post" action={ "/p/" (v.p.id) "/ask/confirm" } {
                    input type="hidden" name="token" value=(token);
                    button.btn.ghost type="submit" formaction={ "/p/" (v.p.id) "/ask/decline" } { "No thanks" }
                    button.btn type="submit" { (action) }
                }
            }
        }
    }
}

/// The field, under the last answer.
fn field(v: &AskView<'_>) -> Markup {
    html! {
        form.ask-field method="post" action={ "/p/" (v.p.id) "/ask" } aria-label="Ask a question" {
            label.sr-only for="ask-q" { "Your question" }
            input #ask-q type="text" name="question" required maxlength="2000" autocomplete="off"
                placeholder="Ask about your app" aria-describedby="ask-note";
            button.btn.primary type="submit" { "Ask" }
            label.check { input type="checkbox" name="deep"; " Investigate deeply" }
            p.muted.small #ask-note {
                @if let Some(f) = v.from { "About " code { (f) } ". " }
                "An answer can take up to two minutes."
            }
            @if let Some(f) = v.from { input type="hidden" name="from" value=(f); }
        }
    }
}

/// The questions before the last one, newest first, each closed.
fn earlier(v: &AskView<'_>, before: &[AskTurn]) -> Markup {
    let waiting = before.iter().filter(|t| t.pending.is_some()).count();
    html! {
        details.card.ask-fold {
            summary {
                "Earlier questions " span.muted { "(" (before.len()) ")" }
                @if waiting > 0 { " " span.muted.small { "A change waits for you in one of them." } }
            }
            @for t in before.iter().rev() {
                details.lline {
                    summary { (line_title(&t.question, &local_time(&t.at, v.tz, false))) (icon("chev")) }
                    div.ll-more { (answered(v, t)) }
                }
            }
        }
    }
}

/// What can be done with the conversation, and what the model may read.
fn conversation(v: &AskView<'_>) -> Markup {
    let base = format!("/p/{}/ask", v.p.id);
    html! {
        details.card.ask-fold {
            summary { "This conversation" }
            div.ll-actions {
                a.btn href={ (base) "/export.md" } { "Export" }
                @if v.admin { a.btn href={ (base) "/sent" } { "What is sent" } }
                form method="post" action={ (base) "/clear" } { button.btn type="submit" { "Forget this conversation" } }
            }
            @if v.admin {
                form.ask-allow method="post" action={ (base) "/privacy" } {
                    label.check { input type="checkbox" name="person_level" checked[v.person_level]; " Allow details about people (user ids in SQL) for this project" }
                    button.btn type="submit" { "Save" }
                }
            }
        }
    }
}
