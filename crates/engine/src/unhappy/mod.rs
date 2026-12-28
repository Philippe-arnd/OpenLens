//! What unhappy sessions have in common (#1085, D-181): the `unhappy`
//! insight cards, and everything they compare ([`found`], for `insights`,
//! #1149, D-218), without the cards' limits.
//!
//! The mood check's answers (#1083) split the people who answered over
//! the last [`DAYS`] days in two: those whose latest answer was *Not
//! great*, and those whose latest answer was *Okay* or *Great*. Each
//! person counts once, with the session of their latest answer, so the
//! groups are people and nobody weighs twice. What each session met
//! before its answer is compared between the two groups: an error group,
//! a failed request (those the visitor interrupted left out), a page
//! rated poor on a Web Vital, a feature used and, from the session's
//! recording, a friction: dead clicks, rage clicks, U-turns and corrected
//! fields (D-155). A friction is compared among the recorded sessions
//! only.
//!
//! Everything compared is one family, held to a 5% false discovery rate
//! (Benjamini–Hochberg, D-109). A finding needs [`MIN_GROUP`] people on
//! each side, [`MIN_MET`] *Not great* people who met it, and a share at
//! least [`MIN_GAP`] higher among them than among the others. Each card
//! gives both shares, both group sizes and the lift, and carries up to
//! [`EXAMPLES`] recorded *Not great* sessions, for their replays and
//! their digests. When no card shows, [`Readiness`] says why.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::Insight;
use crate::insights::MIN_GROUP;
use crate::stats::{FDR, discovered, fdr_cutoff, two_proportions_from};

pub(crate) mod found;
pub(crate) mod read;

/// The window the answers are read over, in days.
pub const DAYS: i64 = 30;
/// The fewest *Not great* people who met a thing before a card names it:
/// a card never rests on one or two people's sessions.
pub const MIN_MET: i64 = 3;
/// The smallest gap between the two shares a card names: 10 points.
pub const MIN_GAP: f64 = 0.10;
/// The recorded *Not great* sessions a card carries.
pub const EXAMPLES: usize = 3;
/// The most `unhappy` cards shown.
pub const CARDS: usize = 5;
/// The most people whose latest answer is read, the latest first.
pub const MAX_PEOPLE: usize = 5000;
/// The longest error message a card quotes, in characters.
const MAX_QUOTE: usize = 80;

/// One person's latest answer, and the session it was sent in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Answered {
    /// The session.
    pub session: String,
    /// The answer was *Not great*.
    pub not_great: bool,
    /// When it was sent, in ms since the epoch: what came later is not
    /// compared.
    pub at_ms: i64,
    /// The session's first event, in ms since the epoch: where the
    /// positions of its recording start.
    pub first_ms: i64,
}

/// One thing answered sessions met before their answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Met {
    /// In words, for the card's title.
    pub name: String,
    /// Compared among the recorded sessions only: a friction.
    pub recorded: bool,
    /// The answered sessions that met it.
    pub sessions: BTreeSet<String>,
}

/// What the cards are computed from.
#[derive(Debug, Clone, Default)]
pub(crate) struct Sample {
    /// Each person's latest answer.
    pub answered: Vec<Answered>,
    /// The answered sessions whose recording was read.
    pub recorded: BTreeSet<String>,
    /// What the sessions met, by card subject (`<family>:<what>`).
    pub met: BTreeMap<String, Met>,
}

/// What the `unhappy` cards rest on, and why none shows:
/// `readiness.unhappy` in `insights`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Readiness {
    /// People whose latest answer was *Not great*.
    pub not_great: i64,
    /// People whose latest answer was *Okay* or *Great*.
    pub others: i64,
    /// Of the *Not great* ones, those whose session's recording was read.
    pub recorded_not_great: i64,
    /// Of the others, those whose session's recording was read.
    pub recorded_others: i64,
    /// People needed on each side, recorded ones for a friction.
    pub needed: i64,
    /// Things compared: the family the false discovery rate is held over.
    pub compared: usize,
    /// Why no card shows; none when one does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// A thing met before an answer, in words: `kind` and `what` as the
/// reads give them, and an error's message.
#[must_use]
pub(crate) fn name(kind: &str, what: &str, sample: Option<&str>) -> String {
    match kind {
        "error" => format!("Error {}", quote(sample.unwrap_or(what))),
        "request" => format!("Failed request {what}"),
        "vital" => {
            let (vital, place) = what.split_once(':').unwrap_or((what, "?"));
            format!("Poor {vital} on {place}")
        }
        "feature" => format!("Using {what}"),
        _ => what.to_owned(),
    }
}

/// `s` cut to [`MAX_QUOTE`] characters, quoted.
#[must_use]
pub(crate) fn quote(s: &str) -> String {
    let cut: String = s.chars().take(MAX_QUOTE).collect();
    serde_json::to_string(&cut).unwrap_or_default()
}

/// One thing compared, and how the two groups met it.
struct Tested<'a> {
    subject: &'a str,
    met: &'a Met,
    /// *Not great* people who met it, and the *Not great* people compared.
    hit: (i64, i64),
    /// The others who met it, and the others compared.
    other: (i64, i64),
    p: f64,
}

impl Tested<'_> {
    fn shares(&self) -> (f64, f64) {
        (
            self.hit.0 as f64 / self.hit.1 as f64,
            self.other.0 as f64 / self.other.1 as f64,
        )
    }

    fn gap(&self) -> f64 {
        let (a, b) = self.shares();
        a - b
    }
}

/// The `unhappy` cards of `s`, highest score first, at most [`CARDS`],
/// and what they rest on. `replays` is the replays page's address, for
/// the examples' links.
#[must_use]
pub(crate) fn cards(s: &Sample, replays: &str) -> (Vec<Insight>, Readiness) {
    let side = |not_great: bool| {
        s.answered
            .iter()
            .filter(|a| a.not_great == not_great)
            .map(|a| a.session.as_str())
            .collect::<BTreeSet<&str>>()
    };
    let (sad, others) = (side(true), side(false));
    let (sad_rec, others_rec): (BTreeSet<&str>, BTreeSet<&str>) = (
        sad.iter()
            .copied()
            .filter(|id| s.recorded.contains(*id))
            .collect(),
        others
            .iter()
            .copied()
            .filter(|id| s.recorded.contains(*id))
            .collect(),
    );
    let mut ready = Readiness {
        not_great: sad.len() as i64,
        others: others.len() as i64,
        recorded_not_great: sad_rec.len() as i64,
        recorded_others: others_rec.len() as i64,
        needed: MIN_GROUP,
        compared: 0,
        why: None,
    };
    if ready.not_great < MIN_GROUP || ready.others < MIN_GROUP {
        ready.why = Some(format!(
            "Too few answers to compare: over the last {DAYS} days, {} {} answered Not great \
             and {} Okay or Great; each side needs {MIN_GROUP} people.",
            ready.not_great,
            if ready.not_great == 1 {
                "person"
            } else {
                "people"
            },
            ready.others
        ));
        return (Vec::new(), ready);
    }

    // Every thing that enough people met is one family of tests.
    let mut tested: Vec<Tested> = Vec::new();
    for (subject, m) in &s.met {
        let (a, b) = if m.recorded {
            (&sad_rec, &others_rec)
        } else {
            (&sad, &others)
        };
        let count =
            |set: &BTreeSet<&str>| set.iter().filter(|id| m.sessions.contains(**id)).count();
        let (hit, other) = (
            (count(a) as i64, a.len() as i64),
            (count(b) as i64, b.len() as i64),
        );
        if hit.0 + other.0 < MIN_MET {
            continue;
        }
        let (p1, p2) = (
            hit.0 as f64 / hit.1.max(1) as f64,
            other.0 as f64 / other.1.max(1) as f64,
        );
        let Some(p) = two_proportions_from(MIN_GROUP, p1, hit.1, p2, other.1) else {
            continue;
        };
        tested.push(Tested {
            subject,
            met: m,
            hit,
            other,
            p,
        });
    }
    ready.compared = tested.len();
    let ps: Vec<f64> = tested.iter().map(|t| t.p).collect();
    let cut = fdr_cutoff(&ps, FDR);
    let mut found: Vec<&Tested> = tested
        .iter()
        .filter(|t| discovered(cut, t.p) && t.hit.0 >= MIN_MET && t.gap() >= MIN_GAP - 1e-9)
        .collect();
    let score = |t: &Tested| t.gap() * (t.hit.0 as f64).sqrt() * 2.0;
    found.sort_by(|x, y| score(y).total_cmp(&score(x)).then(x.subject.cmp(y.subject)));
    found.truncate(CARDS);

    // The latest recorded *Not great* sessions first.
    let mut latest: Vec<&Answered> = s
        .answered
        .iter()
        .filter(|a| a.not_great && s.recorded.contains(&a.session))
        .collect();
    latest.sort_by(|x, y| y.at_ms.cmp(&x.at_ms).then(x.session.cmp(&y.session)));
    let cards: Vec<Insight> = found
        .into_iter()
        .map(|t| {
            let examples: Vec<String> = latest
                .iter()
                .filter(|a| t.met.sessions.contains(&a.session))
                .take(EXAMPLES)
                .map(|a| a.session.clone())
                .collect();
            card(t, score(t), examples, ready.compared, replays)
        })
        .collect();
    if cards.is_empty() {
        ready.why = Some(why(&ready));
    }
    (cards, ready)
}

/// Why no card shows though both sides have enough people.
fn why(r: &Readiness) -> String {
    let mut out = if r.compared == 0 {
        format!(
            "Nothing to compare yet: no error, failed request, poor page, feature or friction \
             was met before answering by {MIN_MET} people."
        )
    } else {
        format!(
            "Nothing the Not great sessions met before answering stands out from the others' \
             beyond chance ({} things compared).",
            r.compared
        )
    };
    if r.recorded_not_great < MIN_GROUP || r.recorded_others < MIN_GROUP {
        out.push_str(&format!(
            " Frictions need {MIN_GROUP} recorded sessions on each side: {} Not great and {} \
             others now.",
            r.recorded_not_great, r.recorded_others
        ));
    }
    out
}

/// The card of a finding.
fn card(t: &Tested, score: f64, examples: Vec<String>, compared: usize, replays: &str) -> Insight {
    let (p1, p2) = t.shares();
    let pct = |x: f64| format!("{:.0}%", x * 100.0);
    let lift = if p2 > 0.0 {
        format!("{:.1}× as often", p1 / p2)
    } else {
        "never among the others".to_owned()
    };
    let base = if t.met.recorded {
        " Recorded sessions only: a friction is seen in a recording."
    } else {
        ""
    };
    let links = if examples.is_empty() {
        String::new()
    } else {
        let l: Vec<String> = examples
            .iter()
            .map(|id| format!("{replays}/{id}"))
            .collect();
        format!(" Not great sessions: {}", l.join(" "))
    };
    let name = &t.met.name;
    Insight {
        kind: "unhappy",
        title: format!(
            "{name} in {} of Not great sessions, {} of the others",
            pct(p1),
            pct(p2)
        ),
        evidence: format!(
            "{} of {} people whose latest answer was Not great met it before answering, against \
             {} of {} who answered Okay or Great: {lift}. Tested with {} things in all at a 5% \
             false discovery rate (p = {:.4}). Last {DAYS} days, one session per person: the \
             one they last answered in.{base}{links}",
            t.hit.0, t.hit.1, t.other.0, t.other.1, compared, t.p
        ),
        next_step: format!(
            "Watch the Not great sessions (session_digest on the card's sessions), see how {name} \
             got in their way, and fix it."
        ),
        score,
        subject: t.subject.to_owned(),
        figure: None,
        app_outcomes: Vec::new(),
        sessions: examples,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` people answering in sessions `<prefix>-<i>`, all recorded when
    /// `recorded`.
    fn people(s: &mut Sample, prefix: &str, n: usize, not_great: bool, recorded: bool) {
        for i in 0..n {
            let session = format!("{prefix}-{i}");
            if recorded {
                s.recorded.insert(session.clone());
            }
            s.answered.push(Answered {
                session,
                not_great,
                at_ms: 1_000 + i as i64,
                first_ms: 0,
            });
        }
    }

    /// Thing `subject` met by sessions `<prefix>-<i>` for `i` in `range`.
    fn met(s: &mut Sample, subject: &str, recorded: bool, sessions: &[(&str, usize)]) {
        let m = s.met.entry(subject.to_owned()).or_insert_with(|| Met {
            name: subject.to_owned(),
            recorded,
            sessions: BTreeSet::new(),
        });
        for (prefix, n) in sessions {
            m.sessions.extend((0..*n).map(|i| format!("{prefix}-{i}")));
        }
    }

    #[test]
    fn too_few_answers_on_a_side_shows_no_card_and_says_why() {
        let mut s = Sample::default();
        people(&mut s, "sad", 5, true, true);
        people(&mut s, "fine", 20, false, true);
        met(
            &mut s,
            "friction:dead_click:/notes:help",
            true,
            &[("sad", 5)],
        );
        let (cards, r) = cards(&s, "https://x/p/default/replays");
        assert!(cards.is_empty());
        assert_eq!((r.not_great, r.others, r.needed), (5, 20, MIN_GROUP));
        let why = r.why.unwrap_or_default();
        assert!(why.contains("5 people answered Not great"), "{why}");
        assert!(why.contains("each side needs 8 people"), "{why}");
    }

    #[test]
    fn a_friction_planted_in_unhappy_sessions_is_named_first_with_three_examples() {
        let mut s = Sample::default();
        people(&mut s, "sad", 10, true, true);
        people(&mut s, "fine", 12, false, true);
        // Everybody used the editor: nothing to find there.
        met(
            &mut s,
            "feature:editor",
            false,
            &[("sad", 10), ("fine", 12)],
        );
        // 9 of the 10 unhappy sessions met the dead help link, 1 of 12 others.
        met(
            &mut s,
            "friction:dead_click:/notes:help",
            true,
            &[("sad", 9), ("fine", 1)],
        );
        // An error a bit more common among the unhappy: not beyond chance.
        met(&mut s, "error:boom", false, &[("sad", 3), ("fine", 2)]);
        let (cards, r) = cards(&s, "https://x/p/default/replays");
        assert_eq!(cards.len(), 1, "{cards:?}");
        let c = &cards[0];
        assert_eq!(c.kind, "unhappy");
        assert_eq!(c.subject, "friction:dead_click:/notes:help");
        assert!(
            c.title
                .contains("in 90% of Not great sessions, 8% of the others"),
            "{}",
            c.title
        );
        assert!(c.evidence.contains("9 of 10 people"), "{}", c.evidence);
        assert!(
            c.evidence.contains("1 of 12 who answered Okay or Great"),
            "{}",
            c.evidence
        );
        assert!(c.evidence.contains("10.8× as often"), "{}", c.evidence);
        assert!(
            c.evidence.contains("Recorded sessions only"),
            "{}",
            c.evidence
        );
        // The latest answers first, only sessions that met it.
        assert_eq!(c.sessions, vec!["sad-8", "sad-7", "sad-6"]);
        assert!(c.evidence.contains("https://x/p/default/replays/sad-8"));
        assert_eq!(r.why, None);
        // The editor, used by everybody, is no test.
        assert_eq!(r.compared, 2);
    }

    #[test]
    fn a_thing_met_by_fewer_than_three_unhappy_people_or_less_than_ten_points_more_is_no_card() {
        let mut s = Sample::default();
        people(&mut s, "sad", 8, true, false);
        people(&mut s, "fine", 400, false, false);
        // Far more common among the unhappy, but 2 of them only: no card.
        met(
            &mut s,
            "request:GET /api/a",
            false,
            &[("sad", 2), ("fine", 1)],
        );
        // 2.5 points more common among the unhappy: no card.
        met(
            &mut s,
            "feature:editor",
            false,
            &[("sad", 8), ("fine", 390)],
        );
        let (cards, r) = cards(&s, "r");
        assert!(cards.is_empty(), "{cards:?}");
        assert_eq!(r.recorded_not_great, 0);
        let why = r.why.unwrap_or_default();
        assert!(why.contains("stands out"), "{why}");
        assert!(why.contains("Frictions need 8 recorded sessions"), "{why}");
    }

    #[test]
    fn a_friction_is_compared_among_recorded_sessions_only() {
        let mut s = Sample::default();
        // 10 unhappy and 10 others recorded; 30 more others not recorded.
        people(&mut s, "sad", 10, true, true);
        people(&mut s, "fine", 10, false, true);
        people(&mut s, "unrec", 30, false, false);
        met(
            &mut s,
            "friction:rage:/editor:Save",
            true,
            &[("sad", 6), ("fine", 1)],
        );
        let (cards, r) = cards(&s, "r");
        assert_eq!((r.recorded_not_great, r.recorded_others), (10, 10));
        let c = cards
            .first()
            .map(|c| c.evidence.clone())
            .unwrap_or_default();
        assert!(c.contains("6 of 10 people"), "{c}");
        assert!(c.contains("1 of 10 who answered"), "{c}");
    }

    #[test]
    fn names_say_what_was_met() {
        assert_eq!(
            name("error", "fp", Some("Cannot read x")),
            "Error \"Cannot read x\""
        );
        assert_eq!(
            name("request", "POST /api/items/N", None),
            "Failed request POST /api/items/N"
        );
        assert_eq!(name("vital", "LCP:editor", None), "Poor LCP on editor");
        assert_eq!(name("feature", "editor", None), "Using editor");
        let long = "x".repeat(200);
        assert_eq!(quote(&long).len(), MAX_QUOTE + 2);
    }
}
