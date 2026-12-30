//! The Ask page (#244).
//!
//! Moved out of `settings.rs` as is (#1277).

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

/// Ask OpenLens (#244, #549): when no model is set up, one empty state;
/// else each answer as a card, then the question as a form card.
pub fn ask(v: &AskView<'_>) -> Markup {
    let p = v.p;
    let n = v.turns.len();
    layout(
        "Ask",
        Some(p),
        html! {
            div.heading { div {
                h1 { "Ask" }
                p.muted { "Ask about this project in your words. The answer comes with the numbers and the pages behind it. Changes are only proposed: an admin confirms them." }
            } }
            @if let Some(e) = v.error { p.alert role="alert" { (e) } }
            @match &v.on {
                None => (crate::live_screens::ask_off(v.admin)),
                Some(on) => {
                    @for (i, t) in v.turns.iter().enumerate() {
                        article.card.answer-card id=[(i + 1 == n).then_some("last")] {
                            div.q {
                                h2 { (t.question) }
                                span.muted.small { (local_time(&t.at, v.tz, false)) }
                            }
                            div.answer {
                                @for para in t.answer.split("\n\n") {
                                    @let lines: Vec<&str> = para.lines().collect();
                                    @if lines.iter().all(|l| l.trim_start().starts_with("- ")) && !lines.is_empty() {
                                        ul { @for l in &lines { li { (l.trim_start().trim_start_matches("- ")) } } }
                                    } @else if lines.iter().all(|l| l.starts_with("? ")) && !lines.is_empty() {
                                        ul.follow { @for l in &lines { li { form.inline method="post" action={ "/p/" (p.id) "/ask" } {
                                            input type="hidden" name="question" value=(l.trim_start_matches("? "));
                                            button.ghost type="submit" { (l.trim_start_matches("? ")) }
                                        } } } }
                                    } @else {
                                        p { @for (j, l) in lines.iter().enumerate() { @if j > 0 { br; } (l) } }
                                    }
                                }
                            }
                            @for (token, desc) in t.proposals() {
                                div.pending {
                                    p { span.tag.tone-warn { (icon("bolt")) "Proposed change" } }
                                    pre.diff { ins { "+ " (desc) } }
                                    @if v.admin {
                                        form.inline method="post" action={ "/p/" (p.id) "/ask/confirm" } {
                                            input type="hidden" name="token" value=(token);
                                            button type="submit" { "Apply this change" }
                                        }
                                        span.muted.small { " Nothing changes until you click. The proposal expires in 30 minutes." }
                                    } @else { p.muted.small { "An admin can apply it." } }
                                }
                            }
                            div.answer-foot {
                                @if !t.evidence.is_empty() {
                                    details { summary.small { "Evidence (" (t.evidence.len()) ")" }
                                        ul.plain-list.small { @for (label, e) in &t.evidence {
                                            li { @if e.starts_with('/') { a href=(e) { (label) } } @else { (label) ": " code { (e) } } }
                                        } }
                                    }
                                }
                                span.muted.small { (t.tokens) " tokens" @if t.cached > 0 { ", " (t.cached) " from the cache" } }
                            }
                        }
                    }
                    form.card.form-card.ask-form method="post" action={ "/p/" (p.id) "/ask" } aria-label="Ask a question" {
                        div.form-grid {
                            label.field.wide for="ask-q" {
                                span { "Your question" @if let Some(f) = v.from { span.muted { " · about " code { (f) } } } }
                                textarea #ask-q name="question" rows="3" required maxlength="2000" placeholder="Why did writing drop in the last release?" {}
                                small { "The model sees the project's aggregates and definitions, never event properties, replays or emails (unless an admin allows person-level detail). Your conversation is kept 30 days." }
                            }
                        }
                        @if let Some(f) = v.from { input type="hidden" name="from" value=(f); }
                        label.check { input type="checkbox" name="deep"; " Investigate deeply (main model)" }
                        div.form-foot {
                            button.btn.primary type="submit" { "Ask" }
                            p {
                                (on) " · today " (compact(v.used)) " of " (compact(v.budget)) " tokens · "
                                a href={ "/p/" (p.id) "/ask/export.md" } { "Export" }
                                @if v.admin { " · " a href={ "/p/" (p.id) "/ask/sent" } { "What is sent" } }
                            }
                        }
                    }
                    section.card.ask-more aria-label="Conversation and privacy" {
                        form.inline method="post" action={ "/p/" (p.id) "/ask/clear" } { button.ghost type="submit" { "Forget this conversation" } }
                        @if v.admin {
                            form.inline method="post" action={ "/p/" (p.id) "/ask/privacy" } {
                                label.check { input type="checkbox" name="person_level" checked[v.person_level]; " Allow person-level detail (user ids in SQL) for this project" }
                                " " button.ghost type="submit" { "Save" }
                            }
                        }
                    }
                }
            }
        },
    )
}
