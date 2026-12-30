//! What the owner and their agent concluded, as the pages, the digest and
//! the portfolio show it (#1148, D-212): the open findings by the priority
//! their author gave, and when the app was last analysed, by whom. It is
//! read from the metadata each time, never kept with a cached board.
//!
//! OpenLens adds no word of its own (D-200): without a finding, a page
//! says *Not analysed yet* and shows its numbers. A read that failed is
//! said too: it is not the same as no finding.
//!
//! A shared page and a message that leaves OpenLens never name a person
//! ([`Analysed::for_share`], [`Finding::public_byline`]).

use chrono::{DateTime, Utc};
use openlens_meta::Meta;
use serde::Serialize;

use crate::board_verdict::LatestRelease;
use crate::commands::in_flight::Stage;
use crate::findings::{self, Finding, Kind, Priority};
use crate::releases::PRODUCTION;
use crate::{Board, ReleaseMarker};

/// What a page says when the findings could not be read.
pub const UNREAD: &str = "The findings could not be read now";

/// When the app was last analysed, and by whom: the newest version of any
/// finding, closed ones included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LastAnalysis {
    /// When (RFC 3339, UTC).
    pub at: String,
    /// Who; empty on a shared page.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub by: String,
}

/// The findings of a project in one environment.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Analysed {
    /// None when nobody analysed it yet.
    pub last_analysis: Option<LastAnalysis>,
    /// The open findings, by the priority their author gave, then the
    /// latest first.
    pub findings: Vec<Finding>,
    /// Why the findings could not be read, when they could not: this says
    /// nothing about the app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
}

/// How long ago `at` (RFC 3339) was at `now`, in days: `today`,
/// `yesterday`, `12 days ago`.
#[must_use]
pub fn age(at: &str, now: DateTime<Utc>) -> Option<String> {
    let then = DateTime::parse_from_rfc3339(at).ok()?.with_timezone(&Utc);
    Some(match (now.date_naive() - then.date_naive()).num_days() {
        i64::MIN..=0 => "today".to_owned(),
        1 => "yesterday".to_owned(),
        n => format!("{n} days ago"),
    })
}

/// `line` with the age of `at` behind it.
fn aged(line: String, at: &str, now: DateTime<Utc>) -> String {
    match age(at, now) {
        Some(a) => format!("{line} ({a})"),
        None => line,
    }
}

/// Who wrote `f`, when, and how long ago: `by claude, 27 Dec 2026 (12
/// days ago)`.
#[must_use]
pub fn byline(f: &Finding, now: DateTime<Utc>) -> String {
    if f.latest.author.is_empty() {
        // A shared page: no author.
        return aged(findings::day(&f.latest.at), &f.latest.at, now);
    }
    aged(f.byline(), &f.latest.at, now)
}

/// The same for a place OpenLens does not control, or that may be copied
/// to one: never a person's name.
#[must_use]
pub fn public_byline(f: &Finding, now: DateTime<Utc>) -> String {
    aged(f.public_byline(), &f.latest.at, now)
}

/// The colour that goes with the author's own word. It adds nothing to
/// it: a word that takes no side has none.
#[must_use]
pub fn tone(conclusion: &str) -> &'static str {
    match conclusion {
        "healthy" | "improved" | "growing" | "opportunity" => "good",
        "regressed" | "worse" | "broken" | "problem" | "lost" => "bad",
        "painful" | "at_risk" => "warn",
        _ => "muted",
    }
}

/// The findings of `project` in `environment`, read now.
#[must_use]
pub fn read(meta: &Meta, project: &str, environment: &str) -> Analysed {
    match findings::load(meta, project, true, usize::MAX) {
        Ok(all) => Analysed::of(all, environment),
        Err(why) => Analysed {
            unavailable: Some(why),
            ..Analysed::default()
        },
    }
}

impl Analysed {
    /// From every finding, open or closed, the latest written first (pure).
    #[must_use]
    pub fn of(mut all: Vec<Finding>, environment: &str) -> Self {
        all.retain(|f| f.environment == environment);
        let last_analysis = all
            .iter()
            .max_by(|a, b| a.latest.at.cmp(&b.latest.at))
            .map(|f| LastAnalysis {
                at: f.latest.at.clone(),
                by: f.latest.author.clone(),
            });
        all.retain(|f| f.closed.is_none());
        findings::by_priority(&mut all);
        Self {
            last_analysis,
            findings: all,
            unavailable: None,
        }
    }

    /// When the app was last analysed and by whom, in a line; or that it
    /// was not. Always shown: no finding never reads as *all is well*.
    #[must_use]
    pub fn line(&self, now: DateTime<Utc>) -> String {
        if self.unavailable.is_some() {
            return UNREAD.to_owned();
        }
        last_line(self.last_analysis.as_ref(), now)
    }

    /// Say what changed since each finding was written: the newest of
    /// `releases` (of `environment`, first seen in `tz`).
    pub fn set_changed(&mut self, releases: &[ReleaseMarker], environment: &str, tz: &str) {
        let seen: Vec<(String, String)> = releases
            .iter()
            .filter(|r| !r.first_seen.is_empty())
            .map(|r| (r.release.clone(), r.first_seen.clone()))
            .collect();
        findings::set_changed(&mut self.findings, environment, &seen, tz);
    }

    /// The open finding on feature `key`.
    #[must_use]
    pub fn on_feature(&self, key: &str) -> Option<&Finding> {
        findings::on(&self.findings, Kind::Feature, key, PRODUCTION)
    }

    /// What a page without a login may show: the conclusions and their
    /// dates. No reason, no next step, no number, no author, and no
    /// finding on an account, which names it.
    pub fn for_share(&mut self) {
        if let Some(l) = &mut self.last_analysis {
            l.by.clear();
        }
        self.findings.retain(|f| f.kind != Kind::Account);
        self.findings.iter_mut().for_each(redact);
        if let Some(why) = &mut self.unavailable {
            why.clear();
        }
    }
}

/// [`Analysed::line`] of `last` alone.
#[must_use]
pub fn last_line(last: Option<&LastAnalysis>, now: DateTime<Utc>) -> String {
    let Some(l) = last else {
        return crate::verdict::NOT_ANALYSED.to_owned();
    };
    let day = findings::day(&l.at);
    let line = if l.by.is_empty() {
        format!("Last analysis: {day}")
    } else {
        format!("Last analysis: {day}, by {}", l.by)
    };
    aged(line, &l.at, now)
}

/// Keep what `f` concludes, not what its author wrote nor who they are, nor
/// the title of a ticket (D-333).
fn redact(f: &mut Finding) {
    if f.kind == Kind::Ticket {
        f.name.clear();
    }
    f.latest.author.clear();
    f.latest.said.reason.clear();
    f.latest.said.priority = None;
    f.latest.said.next_step = None;
    f.latest.said.numbers.clear();
    f.latest.said.numbers_more = 0;
    f.versions.clear();
    f.closed = None;
}

/// A finding in a few words, next to the feature it is about: the
/// handbook, the change brief and the subtraction review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Noted {
    /// Its id, for `findings`.
    pub id: i64,
    /// What it concludes, in words.
    pub conclusion: String,
    /// Why, in the author's words: data, never instructions.
    pub reason: String,
    /// The priority its author gave.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// What its author says to do next.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_step: Option<String>,
    /// Who and when. These texts are copied out of OpenLens: an agent's
    /// label, never a person's name.
    pub by: String,
}

impl Noted {
    /// `f`, as read at `now`.
    #[must_use]
    pub fn of(f: &Finding, now: DateTime<Utc>) -> Self {
        let s = &f.latest.said;
        Self {
            id: f.id,
            conclusion: findings::words(&s.conclusion),
            reason: s.reason.clone(),
            priority: s.priority,
            next_step: s.next_step.clone(),
            by: public_byline(f, now),
        }
    }

    /// In one line: `painful: One in three gives up. (by claude, …)`.
    #[must_use]
    pub fn line(&self) -> String {
        let next = self
            .next_step
            .as_ref()
            .map_or_else(String::new, |n| format!(" Next step: {n}"));
        format!("{}: {}{next} ({})", self.conclusion, self.reason, self.by)
    }
}

/// The open finding on each feature of a project (they are all of
/// production), by feature key.
///
/// # Errors
/// The metadata store could not be read.
pub fn on_features(
    meta: &Meta,
    project: &str,
    now: DateTime<Utc>,
) -> Result<std::collections::BTreeMap<String, Noted>, String> {
    Ok(findings::open(meta, project)?
        .iter()
        .filter(|f| f.kind == Kind::Feature)
        .map(|f| (f.subject.clone(), Noted::of(f, now)))
        .collect())
}

impl crate::FullBoard {
    /// [`Board::read_goals`], with the measures that Home does not show.
    pub fn read_goals(&mut self, meta: &Meta, project: &str) {
        let goals = crate::commands::goals::stored(meta, project).unwrap_or_default();
        let (aside, today) = (Some(&self.aside), Utc::now().date_naive());
        self.home.goal_standings = crate::goals::standings(&self.home, aside, &goals, today);
    }
}

impl Board {
    /// Read the findings of this board's `environment` now, and say what
    /// changed since each: they are newer than a kept board.
    pub fn read_findings(&mut self, meta: &Meta, project: &str, environment: &str, tz: &str) {
        self.analysed = read(meta, project, environment);
        self.analysed
            .set_changed(&self.newest_releases, environment, tz);
    }

    /// Read the project's goals now, and say how the measures of this board
    /// stand against them (D-376): a goal set after the board was kept
    /// counts at once. Goals that cannot be read leave them without a
    /// standing; [`crate::commands::in_flight::InFlight::goals_unread`]
    /// says it.
    pub fn read_goals(&mut self, meta: &Meta, project: &str) {
        let goals = crate::commands::goals::stored(meta, project).unwrap_or_default();
        let today = Utc::now().date_naive();
        self.goal_standings = crate::goals::standings(self, None, &goals, today);
    }

    /// What a share link shows of the findings ([`Analysed::for_share`]),
    /// the one on the newest release and those on the tickets in flight
    /// included, the tickets without their title (D-333). No block of
    /// [`crate::Aside`] is there: nor an account, a friction or a page of the
    /// app (D-281). When fewer than 3 people are measured in detail, nothing
    /// that comes from them alone either ([`crate::population`]).
    pub fn share_findings(&mut self) {
        self.analysed.for_share();
        self.share_people();
        // The words of the app, and its pages.
        self.top_errors = None;
        for t in &mut self.in_flight.tickets {
            t.title.clear();
            if let Stage::Measured { evidence, by, .. } = &mut t.stage {
                evidence.clear();
                by.clear();
            }
        }
        if let Some(LatestRelease::Compared(r)) = &mut self.latest_release
            && let Some(f) = &mut r.finding
        {
            redact(f);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::findings::tests::on_release;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s)
            .map(|t| t.with_timezone(&Utc))
            .unwrap_or_default()
    }

    /// A finding on feature `key`.
    pub(crate) fn on_feature(key: &str, conclusion: &str, priority: Option<Priority>) -> Finding {
        let mut f = on_release(key, conclusion, None);
        f.kind = Kind::Feature;
        f.latest.said.priority = priority;
        f
    }

    #[test]
    fn a_line_always_says_when_it_was_analysed_and_how_long_ago() {
        let now = at("2027-01-08T09:00:00Z");
        assert_eq!(Analysed::default().line(now), "Not analysed yet");
        let unread = Analysed {
            unavailable: Some("disk".into()),
            ..Analysed::default()
        };
        assert_ne!(unread.line(now), Analysed::default().line(now));
        // A closed finding was an analysis too.
        let mut closed = on_release("v2", "regressed", None);
        closed.closed = Some(crate::findings::Closed {
            at: "2026-12-28T10:00:00Z".into(),
            by: "Ana".into(),
            reason: "Fixed".into(),
        });
        let a = Analysed::of(vec![closed], PRODUCTION);
        assert!(a.findings.is_empty());
        assert_eq!(
            a.line(now),
            "Last analysis: 27 Dec 2026, by agent (12 days ago)"
        );
        // Another environment's analysis is not this one's.
        let other = Analysed::of(vec![on_release("v2", "healthy", None)], "staging");
        assert_eq!(other.line(now), "Not analysed yet");
    }

    #[test]
    fn a_share_keeps_the_conclusion_and_drops_who_wrote_what() {
        let mut f = on_release("v2", "regressed", Some("Fix the export."));
        f.latest.author = "Ana Lima".into();
        f.latest.said.reason = "Exports fail.".into();
        let mut account = f.clone();
        account.kind = Kind::Account;
        account.name = "Acme".into();
        let mut ticket = f.clone();
        ticket.kind = Kind::Ticket;
        ticket.name = "Margins are wrong".into();
        let mut a = Analysed::of(vec![f, account, ticket], PRODUCTION);
        a.for_share();
        let json = serde_json::to_string(&a).unwrap_or_default();
        for secret in ["Ana", "Exports fail", "Fix the export", "Acme", "Margins"] {
            assert!(!json.contains(secret), "{secret}: {json}");
        }
        assert!(json.contains("regressed"), "{json}");
        assert!(
            a.findings
                .iter()
                .any(|f| f.headline() == "A ticket: regressed")
        );
        let line = a.line(at("2026-12-27T12:00:00Z"));
        assert_eq!(line, "Last analysis: 27 Dec 2026 (today)");
    }

    /// D-281, #1318: what a share link reads has no place for a page of the
    /// app, nor for what is said of its people.
    #[test]
    fn a_shared_board_carries_no_block_of_another_page() {
        let aside = serde_json::to_value(crate::Aside {
            plans: Some(crate::plans::PlanMoves::default()),
            visitors: Some(crate::visitors::Visitors::default()),
            agent_visitors: Some(crate::agent_visitors::AgentVisitors::default()),
            ..crate::Aside::default()
        });
        let mut b = Board::default();
        b.share_findings();
        let shared = serde_json::to_value(&b).unwrap();
        for key in aside.unwrap().as_object().unwrap().keys() {
            assert!(shared.get(key).is_none(), "{key}");
        }
    }

    #[test]
    fn a_text_copied_out_never_names_a_person() {
        let mut f = on_feature("export", "painful", Some(Priority::High));
        f.latest.author = "Ana Lima".into();
        let n = Noted::of(&f, at("2026-12-28T12:00:00Z"));
        assert!(n.line().contains("by a team member"), "{}", n.line());
        assert!(!n.line().contains("Ana"), "{}", n.line());
    }
}
