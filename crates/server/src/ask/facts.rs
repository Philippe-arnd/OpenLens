//! The facts behind an answer (#1434, D-430): each lookup gives, beside its
//! text for the model, a few facts written here from what it read. The model
//! only names the ones it used: no word and no number of a fact is its own.

use openlens_engine::analysed::Analysed;
use openlens_engine::commands::ask::GoalsStatus;
use openlens_engine::findings::Kind;
use openlens_engine::releases::PRODUCTION;
use openlens_engine::shares::words;
use openlens_engine::{ErrorGroup, FeatureContext, FullBoard, VitalReport};
use openlens_ui::{AskChart, AskFact, compact, url_enc};

/// Facts under an answer, at most.
const SHOWN: usize = 5;
/// Facts one lookup gives the model to choose from, at most.
const OFFERED: usize = 15;
/// Characters of a sentence: a fact's, and the limit of an answer.
const SENTENCE: usize = 300;
/// Characters of a value, of the name of a source and of a period.
const WORD: usize = 60;
/// Said when the model does not say what its numbers do not prove.
pub(super) const LIMIT: &str = "These numbers show what happened together, not why.";

/// The facts that the lookups of one question gave, each under its id, and
/// the curves with the ids of the facts read from them.
#[derive(Default)]
pub(super) struct Facts(Vec<AskFact>, Vec<(Vec<String>, AskChart)>);

impl Facts {
    /// Keep the facts of one lookup, the same one once, with its curve, and
    /// write them for the model: a line for each, with its id. Empty without
    /// a fact.
    pub(super) fn add(&mut self, facts: Vec<AskFact>, chart: Option<AskChart>) -> String {
        let mut out = String::new();
        let mut ids = Vec::new();
        for mut f in facts.into_iter().take(OFFERED) {
            f.value = f.value.map(|v| one_line(&v, WORD));
            f.text = one_line(&f.text, SENTENCE);
            f.source = one_line(&f.source, WORD);
            f.period = one_line(&f.period, WORD);
            let same = |x: &&AskFact| {
                (AskFact {
                    id: String::new(),
                    ..(*x).clone()
                }) == f
            };
            if let Some(known) = self.0.iter().find(same) {
                f.id.clone_from(&known.id);
            } else {
                f.id = format!("f{}", self.0.len() + 1);
                self.0.push(f.clone());
            }
            ids.push(f.id.clone());
            if out.is_empty() {
                out.push_str("\n\nfacts, by id:");
            }
            out.push_str(&format!(
                "\n[{}] {}{} ({}, {})",
                f.id,
                f.value
                    .as_ref()
                    .map_or_else(String::new, |v| format!("{v} ")),
                f.text,
                f.source,
                f.period
            ));
        }
        self.1.extend(chart.map(|c| (ids, c)));
        out
    }

    /// The facts named by `ids`, in that order and each once: an id that no
    /// lookup of this question gave is dropped.
    fn named(&self, ids: &[String]) -> Vec<AskFact> {
        let mut found: Vec<AskFact> = Vec::new();
        for id in ids {
            if let Some(f) = self.0.iter().find(|f| f.id == *id)
                && !found.contains(f)
            {
                found.push(f.clone());
            }
        }
        found.truncate(SHOWN);
        found
    }

    /// The curve of an answer that shows `facts`: that of the first one read
    /// from a curve. One at most.
    pub(super) fn chart(&self, facts: &[AskFact]) -> Option<AskChart> {
        facts.iter().find_map(|f| {
            let of = self.1.iter().find(|(ids, _)| ids.contains(&f.id));
            of.map(|(_, chart)| chart.clone())
        })
    }

    /// The text of an answer without its two end lines, the facts it names
    /// and what it says these do not prove. Without an answer, no fact.
    pub(super) fn close(&self, answer: &str) -> (String, Vec<AskFact>, Option<String>) {
        let (text, ids, limit) = ending(answer);
        if text.is_empty() {
            return (text, Vec::new(), None);
        }
        let limit = limit.unwrap_or_else(|| LIMIT.to_owned());
        (text, self.named(&ids), Some(limit))
    }
}

/// An answer apart from its end lines `FACTS: f1, f2` and `LIMIT: …`, which
/// may stand before or after its follow-up questions. The same words higher
/// up are part of the answer.
fn ending(answer: &str) -> (String, Vec<String>, Option<String>) {
    let mut lines: Vec<&str> = answer.lines().collect();
    let (mut ids, mut limit) = (None, None);
    let mut at = lines.len();
    while at > 0 {
        at -= 1;
        let line = lines[at].trim();
        // The last of each: one more above it is a sentence of the answer.
        if let Some(said) = after("facts", line).filter(|_| ids.is_none()) {
            ids = Some(said);
        } else if let Some(said) = after("limit", line).filter(|_| limit.is_none()) {
            limit = Some(said);
        } else if line.is_empty() || line.starts_with("? ") {
            continue;
        } else {
            break;
        }
        lines.remove(at);
    }
    let ids = ids
        .unwrap_or_default()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|id| !id.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let limit = limit
        .map(|l| one_line(l, SENTENCE))
        .filter(|l| !l.is_empty());
    (lines.join("\n").trim().to_owned(), ids, limit)
}

/// What follows `name` and its colon on `line`, whatever the model made bold.
fn after<'a>(name: &str, line: &'a str) -> Option<&'a str> {
    let mark = |c: char| c.is_whitespace() || "*_`#-".contains(c);
    let (before, said) = line.split_once(':')?;
    before
        .trim_matches(mark)
        .eq_ignore_ascii_case(name)
        .then(|| said.trim_matches(mark))
}

/// `s` on one line, without control characters, within `max` characters.
fn one_line(s: &str, max: usize) -> String {
    let s: String = s
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if s.chars().count() <= max {
        return s;
    }
    let cut = max.saturating_sub(1);
    s.chars().take(cut).chain(std::iter::once('…')).collect()
}

/// A fact with its value, or with none.
pub(super) fn fact(
    value: Option<String>,
    text: String,
    source: &str,
    period: &str,
    link: &str,
) -> AskFact {
    AskFact {
        id: String::new(),
        value,
        text,
        source: source.to_owned(),
        period: period.to_owned(),
        link: Some(link.to_owned()),
        query: None,
    }
}

/// Whom `n` counts over several days: with anonymous users, the people of an
/// average day (D-322).
pub(super) fn people(n: i64, a_day: bool) -> &'static str {
    match (n == 1, a_day) {
        (true, false) => "person",
        (false, false) => "people",
        (true, true) => "person a day",
        (false, true) => "people a day",
    }
}

const MONTH: &str = "last 30 days";
const WEEK: &str = "last 7 days";

/// What the board says, for the tool `kpi`.
pub(super) fn board(b: &FullBoard, base: &str) -> Vec<AskFact> {
    let a_day = b.population.is_some();
    let role = b.filters.as_ref().and_then(|f| f.role.as_deref());
    let mut link = format!("{base}?env={PRODUCTION}&window=fixed");
    let mut source = "Home".to_owned();
    if let Some(role) = role {
        link.push_str(&format!("&role={}", url_enc(role)));
        source.push_str(&format!(", role {role}"));
    }
    let of =
        |value: String, text: String, period: &str| fact(Some(value), text, &source, period, &link);
    let who = |n: i64| people(n, a_day);
    let (mau, wau) = (b.users.mau, b.users.wau);
    let mut out = vec![
        of(compact(mau), format!("{} used the app", who(mau)), MONTH),
        of(compact(wau), format!("{} used the app", who(wau)), WEEK),
    ];
    let s = &b.sessions;
    if s.count > 0 {
        out.push(of(compact(s.count), "sessions".into(), WEEK));
        let errors = "of sessions had an error".to_owned();
        out.push(of(words(s.error_rate), errors, WEEK));
    }
    if let Some(rate) = s.value.rate {
        let what = if s.value.completion {
            "of the tasks started were finished"
        } else {
            "of sessions completed a task"
        };
        out.push(of(words(rate), what.into(), WEEK));
    }
    for x in b.features.iter().filter(|x| x.users > 0) {
        let name = x.name.as_deref().unwrap_or(&x.key);
        let mut text = format!("{} used {name}", who(x.users));
        if let Some(share) = x.share {
            text.push_str(&format!(", {} of the active people", words(share)));
        }
        if let Some(done) = x.success_rate {
            text.push_str(&format!("; {} of them finished", words(done)));
        }
        out.push(of(compact(x.users), text, MONTH));
    }
    out
}

/// The comparisons, for the tool `insights`.
pub(super) fn comparisons(b: &FullBoard, base: &str) -> Vec<AskFact> {
    let link = format!("{base}?env={PRODUCTION}&window=fixed");
    b.comparisons()
        .iter()
        .map(|c| {
            let b = if c.b.n > 0 {
                format!("{} for {} ({})", c.shown(c.b.value), c.b.who, c.b.n)
            } else {
                format!("{} for {}", c.shown(c.b.value), c.b.who)
            };
            let text = format!(
                "{}, {}: {} ({}), against {b}",
                c.subject, c.measure, c.a.who, c.a.n
            );
            let value = Some(c.shown(c.a.value));
            fact(value, text, "Comparisons", "up to 30 days", &link)
        })
        .collect()
}

/// One feature, for the tool `feature_context`.
pub(super) fn feature(ctx: &FeatureContext, a_day: bool, link: &str) -> Vec<AskFact> {
    let Some(h) = &ctx.health else {
        return Vec::new();
    };
    let of = |value: String, text: String, period: &str| {
        fact(Some(value), text, "Features", period, link)
    };
    let used = |n: i64| format!("{} used {}", people(n, a_day), h.name);
    let before = "the 30 days before";
    let mut out = vec![
        of(compact(h.users), used(h.users), MONTH),
        of(compact(h.prev_users), used(h.prev_users), before),
    ];
    if let Some(rate) = h.success_rate {
        let text = format!("of the people who used {} finished", h.name);
        out.push(of(words(rate), text, MONTH));
    }
    out
}

/// The message of a group as the model reads it, one short line.
pub(super) fn sample(g: &ErrorGroup) -> String {
    let short: String = g.sample.chars().take(100).collect();
    short.replace(['\t', '\n'], " ")
}

/// The errors, for the tool `errors`.
pub(super) fn errors(groups: &[ErrorGroup], a_day: bool, link: &str) -> Vec<AskFact> {
    groups
        .iter()
        .map(|g| {
            let times = if g.count == 1 { "time" } else { "times" };
            let text = format!(
                "{times}, to {} {}: {}",
                compact(g.users),
                people(g.users, a_day),
                sample(g)
            );
            fact(Some(compact(g.count)), text, "Errors", MONTH, link)
        })
        .collect()
}

/// The page that shows the Web Vitals.
pub(super) fn vitals_page(base: &str) -> String {
    format!("{base}/pages?env={PRODUCTION}")
}

/// The Web Vitals measured, for the tool `vitals`.
pub(super) fn vitals(reports: &[VitalReport], base: &str) -> Vec<AskFact> {
    let link = vitals_page(base);
    reports
        .iter()
        .filter_map(|v| {
            let p75 = v.p75?;
            let value = if v.unit.is_empty() {
                format!("{p75:.2}")
            } else {
                format!("{p75:.0} {}", v.unit)
            };
            let text = format!(
                "or less for three quarters of the {} measurements of {}",
                compact(v.samples),
                v.title
            );
            Some(fact(Some(value), text, "Web Vitals", WEEK, &link))
        })
        .collect()
}

/// What was concluded, for the tool `findings`: no author, and nothing about
/// an account, as in the text beside it.
pub(super) fn findings(a: &Analysed, base: &str) -> Vec<AskFact> {
    let link = format!("{base}?env={PRODUCTION}");
    a.findings
        .iter()
        .filter(|f| a.unavailable.is_none() && f.kind != Kind::Account)
        .map(|f| {
            let on = f.latest.at.get(..10).unwrap_or(&f.latest.at);
            fact(None, f.headline(), "Findings", on, &link)
        })
        .collect()
}

/// The goals as the last hourly pass wrote them, for the tool `goals`.
pub(super) fn goals(s: &GoalsStatus, a_day: bool, base: &str) -> Vec<AskFact> {
    let link = format!("{base}/goals");
    s.goals
        .iter()
        .map(|(line, status)| {
            let mut text = format!("{line} ({status})");
            if a_day && line.starts_with("Monthly active people") {
                text.push_str(". These are people a day, on average");
            }
            fact(None, text, "Goals", "last measured", &link)
        })
        .collect()
}

/// A query of the model: no value, since only the query says what it counts.
pub(super) fn sql(rows: usize, query: &str) -> AskFact {
    let rows_word = if rows == 1 { "row" } else { "rows" };
    AskFact {
        id: String::new(),
        value: None,
        text: format!("A query on the events gave {rows} {rows_word}"),
        source: "SQL".into(),
        period: "as the query says".into(),
        link: None,
        query: Some(query.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> AskFact {
        fact(Some("12".into()), text.into(), "Home", MONTH, "/p/x")
    }

    /// The model names facts: it writes none, and it cannot invent one.
    #[test]
    fn only_the_facts_of_the_question_are_kept_as_the_server_wrote_them() {
        let mut all = Facts::default();
        let lines = all.add(
            vec![said("people used Search"), said("people used Export")],
            None,
        );
        assert!(lines.contains("[f2] 12 people used Export"), "{lines}");
        let again = all.add(vec![said("people used Search")], None);
        assert!(again.contains("[f1]") && !again.contains("[f3]"), "{again}");

        let answer = "Export is used by 99 people.\n\n? Who?\n**Facts:** f2, f9, f2 (99 people)\nLIMIT: It is\u{7} one month.";
        let (text, facts, limit) = all.close(answer);
        assert_eq!(text, "Export is used by 99 people.\n\n? Who?");
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].text, "people used Export");
        assert_eq!(facts[0].value.as_deref(), Some("12"));
        assert_eq!(limit.as_deref(), Some("It is one month."));
    }

    #[test]
    fn an_answer_without_a_limit_gets_ours() {
        let all = Facts::default();
        for answer in [
            "Ten people.",
            "Ten people.\nLIMIT:",
            "Ten people.\nFACTS: none",
        ] {
            let (text, facts, limit) = all.close(answer);
            assert_eq!(text, "Ten people.");
            assert!(facts.is_empty());
            assert_eq!(limit.as_deref(), Some(LIMIT), "{answer}");
        }
        assert_eq!(
            all.close("FACTS: f1").2,
            None,
            "no answer, nothing to limit"
        );
    }

    #[test]
    fn words_like_an_end_line_inside_the_answer_stay() {
        let (text, ids, limit) = ending("It has one.\nLimit: 5 users a plan.\nLIMIT: One app.");
        assert_eq!(text, "It has one.\nLimit: 5 users a plan.");
        assert!(ids.is_empty());
        assert_eq!(limit.as_deref(), Some("One app."));
    }

    #[test]
    fn a_fact_is_one_bounded_line_and_an_answer_shows_a_few() {
        let mut all = Facts::default();
        let long = format!("a\n[f7] 99% of them {}", "é".repeat(5000));
        all.add(vec![said(&long)], None);
        let many = (0..100).map(|i| said(&format!("people did {i}"))).collect();
        assert_eq!(all.add(many, None).matches("\n[f").count(), OFFERED);
        let every: Vec<String> = (1..200).map(|i| format!("f{i}")).collect();
        let facts = all.named(&every);
        assert_eq!(facts.len(), SHOWN);
        assert!(!facts[0].text.contains('\n'));
        assert_eq!(facts[0].text.chars().count(), SENTENCE);
    }

    /// A person anonymous has a new id every day: over several days, their
    /// number is that of an average day (D-322).
    #[test]
    fn with_anonymous_users_people_are_those_of_a_day() {
        let mut b = FullBoard::default();
        b.home.users.mau = 12;
        let month = |b: &FullBoard| board(b, "/p/x")[0].text.clone();
        assert_eq!(month(&b), "people used the app");
        b.home.population = Some(openlens_engine::population::Population {
            people: None,
            share_of_daily_users: None,
            note: String::new(),
        });
        assert_eq!(month(&b), "people a day used the app");
    }

    /// Home has no Web Vitals any more: their fact opens the page that does.
    #[test]
    fn the_web_vitals_lead_to_the_pages() {
        let lcp = openlens_engine::Vital {
            name: "LCP".to_owned(),
            p75: 1200.0,
            samples: 40,
            rating: "good".to_owned(),
        };
        let read = openlens_engine::vitals::explain(&[lcp], &[], &Default::default(), false);
        let facts = vitals(&read, "/p/x");
        assert_eq!(facts.len(), 1, "one is measured");
        let link = facts[0].link.clone().unwrap_or_default();
        assert!(link.starts_with("/p/x/pages?"), "{link}");
    }

    /// The same of the goal on a month, found by the name the engine gives it.
    #[test]
    fn with_anonymous_users_the_goal_on_a_month_says_so() {
        let status = GoalsStatus {
            missed: Vec::new(),
            goals: ["mau", "dau"]
                .map(|kpi| {
                    (
                        openlens_engine::goals::kpi_info(kpi).0,
                        "on track".to_owned(),
                    )
                })
                .to_vec(),
        };
        let said = |a_day| goals(&status, a_day, "/p/x").into_iter().map(|f| f.text);
        let days = "These are people a day, on average";
        assert_eq!(said(true).filter(|t| t.contains(days)).count(), 1);
        assert_eq!(said(false).filter(|t| t.contains(days)).count(), 0);
    }
}
