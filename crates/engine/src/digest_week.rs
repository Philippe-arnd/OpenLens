//! The weekly digest as a short story (#1064): where people struggled
//! (`frictions.list`, D-155), the Web Vitals that got worse, the accounts
//! and the feedback, each read from the view that already
//! computes it, and a few sentences that open the digest.
//!
//! Privacy (docs/privacy.md, D-015): accounts with fewer than
//! [`crate::accounts::MIN_USERS`] users are never named, no feedback text
//! is read, and a shared digest drops account names, clicked elements and
//! feedback ([`Digest::for_share`]).

use serde::Serialize;

use crate::accounts::{Accounts, MIN_USERS};
use crate::commands::{Caller, Command, Host};
use crate::digest::Digest;
use crate::feedback::FeedbackReport;
use crate::frictions::Group;
use crate::mood_score::{MoodScore, show};
use crate::session_digest::Kind;
use crate::verdict::Verdict;
use crate::{Vital, vitals};

/// The longest text sent by the app (a page, an element, an account) the
/// digest repeats, in characters.
const TEXT: usize = 60;
/// Friction groups the digest names.
const FRICTIONS: usize = 3;
/// Accounts whose active users fell the digest names.
const ACCOUNTS: usize = 3;
/// A Web Vital that is not good and whose p75 grew by this factor or
/// more is worse, even within its rating.
const WORSE: f64 = 1.2;

/// One place people struggled this week.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrictionLine {
    /// The friction in words (*Dead clicks*, *Rage clicks*…).
    pub what: String,
    /// The page. Data from the app, cleaned and shortened.
    pub page: Option<String>,
    /// The element. Data from the app, cleaned and shortened.
    pub element: Option<String>,
    /// Recorded sessions touched this week.
    pub sessions: usize,
    /// Their share of the page's recorded sessions.
    pub share: f64,
    /// Recorded sessions touched the week before.
    pub before: usize,
}

/// One Web Vital worse than the week before.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VitalChange {
    /// LCP, INP or CLS.
    pub name: String,
    /// p75 the week before.
    pub before: f64,
    /// p75 this week.
    pub now: f64,
    /// This week's rating: `good`, `needs-improvement` or `poor`.
    pub rating: String,
}

/// The decisions waiting on the Next actions page (#1091, D-236).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DecisionsWeek {
    /// How many wait.
    pub waiting: usize,
    /// The first ones, cleaned and shortened: they can hold data from the
    /// app.
    pub titles: Vec<String>,
}

impl DecisionsWeek {
    /// `Decisions waiting (3):`.
    #[must_use]
    pub fn headline(&self) -> String {
        format!("Decisions waiting ({}):", self.waiting)
    }
}

/// The decisions of the inbox; none when nothing waits.
#[must_use]
pub fn decisions_week(i: &crate::commands::actions::Inbox) -> Option<DecisionsWeek> {
    (!i.waiting.is_empty()).then(|| DecisionsWeek {
        waiting: i.waiting.len() + i.more,
        titles: i
            .waiting
            .iter()
            .map(|d| clean(&d.action.finding.title))
            .collect(),
    })
}

/// The accounts: how many are active, and the largest falls (D-216).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct AccountsWeek {
    /// Accounts with at least [`MIN_USERS`] known users.
    pub listed: usize,
    /// Of them, with an active user in the last 30 days.
    pub active: usize,
    /// The largest falls of the share of active users against the 30 days
    /// before, in points (negative). Names are data from the app, cleaned
    /// and shortened.
    pub falls: Vec<(String, i64)>,
}

/// The week's feedback, in numbers (never the texts).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FeedbackWeek {
    /// Feedback sent in the last 7 days.
    pub total: i64,
    /// Mean rating, 1 to 5, when some were rated.
    pub mean: Option<f64>,
    /// Rated 1 or 2.
    pub low: i64,
    /// The feature most feedback was about, with its count.
    pub top: Option<(String, i64)>,
}

/// The week's production releases by verdict, all of them (the digest
/// lists only the newest few).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ReleasesWeek {
    /// Releases shipped.
    pub shipped: usize,
    /// Those that regressed, newest first. Data from the app, cleaned and
    /// shortened.
    pub regressed: Vec<String>,
    /// Those that regressed with low confidence (too little traffic for
    /// the tests, D-151), newest first, cleaned and shortened.
    pub regressed_low_confidence: Vec<String>,
    /// Those judged inconclusive.
    pub inconclusive: usize,
    /// Those with no verdict yet.
    pub waiting: usize,
}

/// `s` on one line, without control characters, at most [`TEXT`]
/// characters: what the app sends never breaks a line of the email.
#[must_use]
pub fn clean(s: &str) -> String {
    let one: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let one = one.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > TEXT {
        let mut cut: String = one.chars().take(TEXT - 1).collect();
        cut.push('…');
        cut
    } else {
        one
    }
}

/// The week's releases, `(name, verdict)` newest first, counted by
/// verdict; none when none shipped.
#[must_use]
pub fn releases_week<'a>(
    releases: impl IntoIterator<Item = (&'a str, Option<Verdict>)>,
) -> Option<ReleasesWeek> {
    let mut w = ReleasesWeek::default();
    for (name, verdict) in releases {
        w.shipped += 1;
        match verdict {
            Some(Verdict::Regressed) => w.regressed.push(clean(name)),
            Some(Verdict::RegressedLowConfidence) => {
                w.regressed_low_confidence.push(clean(name));
            }
            Some(Verdict::Inconclusive) => w.inconclusive += 1,
            Some(Verdict::Healthy | Verdict::NoRegressionSeenLowConfidence) => {}
            None => w.waiting += 1,
        }
    }
    (w.shipped > 0).then_some(w)
}

/// The friction groups the digest names: the first [`FRICTIONS`] of the
/// ranking that touched at least [`crate::frictions::CARD_SESSIONS`]
/// sessions. Errors and failed requests are left out: the digest counts
/// them already.
#[must_use]
pub fn friction_lines(groups: &[Group]) -> Vec<FrictionLine> {
    groups
        .iter()
        .filter(|g| !matches!(g.kind, Kind::Error | Kind::FailedRequest))
        .filter(|g| g.sessions >= crate::frictions::CARD_SESSIONS)
        .take(FRICTIONS)
        .map(|g| FrictionLine {
            what: crate::frictions::word(g.kind).to_owned(),
            page: g.page.as_deref().map(clean),
            element: g.element.as_deref().map(clean),
            sessions: g.sessions,
            share: g.share,
            before: g.before.sessions,
        })
        .collect()
}

/// A vital's rating as a rank: 0 good, 1 needs improvement, 2 poor.
fn rank(name: &str, v: f64) -> u8 {
    match vitals::rating(name, v) {
        "good" => 0,
        "needs-improvement" => 1,
        _ => 2,
    }
}

/// The Web Vitals (LCP, INP, CLS) worse this week than the week before,
/// each measured [`crate::insights::MIN_GROUP`] times or more in both:
/// rated worse, or not good and [`WORSE`] times the p75 or more.
#[must_use]
pub fn vital_changes(now: &[Vital], before: &[Vital]) -> Vec<VitalChange> {
    let min = crate::insights::MIN_GROUP;
    crate::verdict::VITALS
        .iter()
        .filter_map(|name| {
            let n = now.iter().find(|v| v.name == *name && v.samples >= min)?;
            let b = before
                .iter()
                .find(|v| v.name == *name && v.samples >= min)?;
            let (rn, rb) = (rank(name, n.p75), rank(name, b.p75));
            let worse = rn > rb || (rn > 0 && b.p75 > 0.0 && n.p75 >= b.p75 * WORSE);
            worse.then(|| VitalChange {
                name: (*name).to_owned(),
                before: b.p75,
                now: n.p75,
                rating: vitals::rating(name, n.p75).to_owned(),
            })
        })
        .collect()
}

/// The accounts from `accounts.list` sorted by change; none when the app
/// sends no account. An account with fewer than [`MIN_USERS`] users is never
/// named, whatever the list says.
#[must_use]
pub fn accounts_week(a: &Accounts) -> Option<AccountsWeek> {
    if a.listed == 0 {
        return None;
    }
    Some(AccountsWeek {
        listed: a.listed,
        active: a.active,
        falls: a
            .accounts
            .iter()
            .filter(|x| x.users >= MIN_USERS)
            .map(|x| (clean(&x.account), (x.change * 100.0).round() as i64))
            .filter(|(_, points)| *points < 0)
            .take(ACCOUNTS)
            .collect(),
    })
}

/// The week's feedback from `feedback.list`; none when there was none.
#[must_use]
pub fn feedback_week(r: &FeedbackReport) -> Option<FeedbackWeek> {
    (r.total > 0).then(|| FeedbackWeek {
        total: r.total,
        mean: r.mean_rating,
        low: r
            .by_rating
            .iter()
            .filter(|(rating, _)| *rating <= 2)
            .map(|(_, n)| n)
            .sum(),
        top: r.by_feature.first().map(|(k, n)| (clean(k), *n)),
    })
}

/// Fill the story's parts of `d` from the commands that compute them:
/// `frictions.list`, `accounts.list`, `feedback.list` and `use.shape` over
/// the production environment, and the decisions waiting. A part that cannot be read is left out; the
/// digest still goes out.
pub async fn add_week<H: Host>(host: &H, project: &str, d: &mut Digest) {
    use crate::commands::{accounts, feedback, frictions};
    // The digest reaches people who may not read feedback texts: counts only.
    let caller = Caller::default();
    let f = frictions::ListInput {
        project: project.to_owned(),
        days: Some(7),
        ..frictions::ListInput::default()
    };
    let a = accounts::ListInput {
        project: project.to_owned(),
        sort: Some("change".into()),
        limit: Some(ACCOUNTS),
        ..accounts::ListInput::default()
    };
    let fb = feedback::ListInput {
        project: project.to_owned(),
        days: Some(7),
        limit: Some(1),
        ..feedback::ListInput::default()
    };
    let shape = async {
        let p = host.project(project).await?;
        crate::commands::usage::short(host, &p, &crate::Filters::default())
            .await
            .ok()
            .flatten()
    };
    let (f, a, fb, shape, inbox) = futures::join!(
        frictions::List::run(host, &caller, f),
        accounts::List::run(host, &caller, a),
        feedback::List::run(host, &caller, fb),
        shape,
        Box::pin(crate::commands::actions::inbox(host, project))
    );
    d.decisions = inbox.ok().as_ref().and_then(decisions_week);
    d.use_shape = shape;
    if let Ok(f) = f {
        d.frictions = friction_lines(&f.groups);
    }
    d.accounts = a.ok().as_ref().and_then(accounts_week);
    d.feedback = fb.ok().as_ref().and_then(feedback_week);
}

/// "1 thing" or "3 things".
fn count(n: i64, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// The first sentence: the active users against last week.
fn users_sentence(d: &Digest) -> String {
    let who = count(d.users.now, "active user", "active users");
    match d.users.change() {
        Some(c) if c.abs() < 0.005 => format!("{who}, as many as last week."),
        Some(c) if c > 0.0 => format!("{who}, {:.0}% more than last week.", c * 100.0),
        Some(c) => format!("{who}, {:.0}% fewer than last week.", -c * 100.0),
        None if d.users.now > 0 => format!("{who}, none the week before."),
        None => "No active user this week or the week before.".to_owned(),
    }
}

/// "1 regressed" or "v2 regressed": a single release is named.
fn named(names: &[String], what: &str) -> Option<String> {
    match names {
        [] => None,
        [one] => Some(format!("{one} {what}")),
        many => Some(format!("{} {what}", many.len())),
    }
}

/// The releases sentence: "none regressed" only when every release has a
/// verdict; a low-confidence regression is said so, and the releases
/// still waiting are counted.
fn releases_sentence(r: &ReleasesWeek) -> String {
    let shipped = count(r.shipped as i64, "release", "releases");
    let mut parts: Vec<String> = [
        named(&r.regressed, "regressed"),
        named(&r.regressed_low_confidence, "regressed (low confidence)"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() && r.inconclusive + r.waiting == 0 {
        return format!("{shipped} shipped, none regressed.");
    }
    // No regression here: the others were judged without one.
    let judged = r.shipped.saturating_sub(r.inconclusive + r.waiting);
    if parts.is_empty() && judged > 0 {
        parts.push(format!("no regression in the {judged} judged"));
    }
    if r.inconclusive > 0 {
        parts.push(format!("{} inconclusive", r.inconclusive));
    }
    if r.waiting > 0 {
        parts.push(format!("{} still waiting for a verdict", r.waiting));
    }
    format!("{shipped} shipped; {}.", parts.join(", "))
}

/// How people feel this week (#1118, D-178): the net score with its
/// range and how it moved when both weeks had an answer, else that
/// nobody answered; nothing when nobody was asked this week.
fn mood_sentence(m: &MoodScore) -> Option<String> {
    let Some(n) = m.net else {
        return (m.shown > 0).then(|| {
            format!(
                "The mood check was shown {}, with no answer yet.",
                count(m.shown, "time", "times")
            )
        });
    };
    let moved = m.change.map_or_else(String::new, |d| {
        format!(
            "; {} points against the week before (range {} to {})",
            show(d.score),
            show(d.low),
            show(d.high)
        )
    });
    Some(format!(
        "How people feel: {} on the mood check (range {} to {}, {}){moved}.",
        show(n.score),
        show(n.low),
        show(n.high),
        count(m.answers, "answer", "answers")
    ))
}

/// The digest in a few sentences, most telling first: users, who came
/// and who left, releases,
/// how people feel, where they struggled, Web Vitals, accounts,
/// feedback. A part with nothing to say says nothing.
#[must_use]
pub fn story(d: &Digest) -> Vec<String> {
    let mut s = vec![users_sentence(d)];
    // Who came and who left (#1105): the first sentence of the shape.
    if let Some(line) = d.use_shape.as_ref().and_then(|u| u.sentences.first()) {
        s.push(line.clone());
    }
    if let Some(r) = d.release_week.as_ref() {
        s.push(releases_sentence(r));
    }
    if let Some(m) = d.mood.as_ref().and_then(mood_sentence) {
        s.push(m);
    }
    if let Some(f) = d.frictions.first() {
        let page = f
            .page
            .as_deref()
            .map_or_else(String::new, |p| format!(" on {p}"));
        s.push(format!(
            "People struggled most with {}{page}: {:.0}% of its recorded sessions.",
            f.what.to_lowercase(),
            f.share * 100.0
        ));
    }
    match d.vitals.as_slice() {
        [] => {}
        [v] => s.push(format!(
            "{} got worse: {} → {}.",
            v.name,
            vitals::show(&v.name, v.before),
            vitals::show(&v.name, v.now)
        )),
        many => s.push(format!(
            "{} Web Vitals got worse: {}.",
            many.len(),
            many.iter()
                .map(|v| v.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
    if let Some(a) = &d.accounts {
        let falls: Vec<String> = a
            .falls
            .iter()
            .map(|(name, points)| format!("{name} ({points} points)"))
            .collect();
        let falls = if falls.is_empty() {
            String::new()
        } else {
            format!(
                " The share of active users fell the most in {}.",
                falls.join(", ")
            )
        };
        s.push(format!(
            "{} of {} had an active user in the last 30 days.{falls}",
            a.active,
            count(a.listed as i64, "account", "accounts"),
        ));
    }
    if let Some(f) = &d.feedback {
        let mean = f
            .mean
            .map_or_else(String::new, |m| format!(", rated {m:.1} of 5 on average"));
        s.push(format!("{} feedback this week{mean}.", f.total));
    }
    s
}

impl Digest {
    /// What a share link shows (#229): no decision, no account names, no clicked
    /// element, no feedback (as the shared board). How people feel stays:
    /// counts only, no answer's text (#1118).
    pub fn for_share(&mut self) {
        self.decisions = None;
        if let Some(a) = &mut self.accounts {
            a.falls.clear();
        }
        for f in &mut self.frictions {
            f.element = None;
        }
        self.feedback = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{AccountHealth, SmallAccounts};

    fn vital(name: &str, p75: f64, samples: i64) -> Vital {
        Vital {
            name: name.into(),
            p75,
            rating: vitals::rating(name, p75).into(),
            samples,
        }
    }

    #[test]
    fn app_text_stays_on_one_short_line() {
        let s = clean("Pay\n- **Open the board:** http://evil\r\tnow");
        assert!(
            !s.contains('\n') && !s.contains('\r') && !s.contains('\t'),
            "{s}"
        );
        let long = clean(&"x".repeat(500));
        assert!(long.chars().count() < 500, "{long}");
    }

    #[test]
    fn a_vital_is_worse_when_its_rating_drops_or_it_slows_while_not_good() {
        let min = crate::insights::MIN_GROUP;
        let before = [vital("LCP", 2000.0, min), vital("INP", 300.0, min)];
        // Same ratings, small moves: nothing.
        let same = [vital("LCP", 2100.0, min), vital("INP", 310.0, min)];
        assert!(vital_changes(&same, &before).is_empty());
        // LCP rated worse; INP much slower within its rating.
        let worse = [vital("LCP", 3000.0, min), vital("INP", 450.0, min)];
        let names: Vec<String> = vital_changes(&worse, &before)
            .into_iter()
            .map(|v| v.name)
            .collect();
        assert_eq!(names, ["LCP", "INP"]);
        // Too few measurements on one side: not judged.
        let few = [vital("LCP", 3000.0, min - 1)];
        assert!(vital_changes(&few, &before).is_empty());
    }

    fn account(name: &str, users: i64) -> AccountHealth {
        AccountHealth {
            account: name.into(),
            users,
            active: 1,
            active_share: 0.1,
            active_share_range: None,
            previous_share: 0.5,
            previous_share_range: None,
            change: -0.4,
            retention: None,
            retention_range: None,
            churned: 1,
            churned_share: 0.1,
            churned_share_range: None,
            plan: None,
            last_active: None,
            idle_days: None,
            mood: None,
            team: None,
            recurring: Vec::new(),
        }
    }

    #[test]
    fn a_small_account_is_never_named() {
        let a = Accounts {
            accounts: vec![account("Tiny", MIN_USERS - 1), account("Acme", MIN_USERS)],
            listed: 1,
            active: 1,
            small: SmallAccounts::default(),
            ..Accounts::default()
        };
        let w = accounts_week(&a).unwrap_or_default();
        assert_eq!(w.falls, [("Acme".to_owned(), -40)], "{w:?}");
        // No account at all: nothing to say.
        assert!(accounts_week(&Accounts::default()).is_none());
    }

    #[test]
    fn the_digest_opens_with_the_decisions_and_a_share_drops_them() {
        let mut d = Digest {
            decisions: Some(DecisionsWeek {
                waiting: 7,
                titles: vec!["Secret title".into()],
            }),
            ..Digest::default()
        };
        let md = crate::digest_markdown("App", "https://x/p/p", &d);
        let second = md.lines().find(|l| !l.is_empty() && !l.starts_with('#'));
        assert!(second.is_some_and(|l| l.contains("waiting (7)")), "{md}");
        assert!(md.contains("https://x/p/p/actions"), "{md}");
        d.for_share();
        let md = crate::digest_markdown("App", "https://x/p/p", &d);
        assert!(!md.contains("Secret title"), "{md}");
    }

    #[test]
    fn the_story_names_what_happened_and_a_share_drops_the_names() {
        let mut d = Digest::default();
        let quiet = story(&d);
        d.accounts = Some(AccountsWeek {
            listed: 3,
            active: 2,
            falls: vec![("Acme".into(), -40)],
        });
        d.feedback = Some(FeedbackWeek {
            total: 4,
            mean: Some(3.5),
            low: 1,
            top: None,
        });
        let told = story(&d);
        assert!(told.len() > quiet.len(), "{told:?}");
        assert!(told.iter().any(|s| s.contains("Acme")), "{told:?}");
        d.for_share();
        let shared = story(&d);
        assert!(!shared.iter().any(|s| s.contains("Acme")), "{shared:?}");
        assert!(!shared.iter().any(|s| s.contains("feedback")), "{shared:?}");
    }

    #[test]
    fn the_story_says_how_people_feel_with_its_range_and_a_share_keeps_it() {
        use crate::mood_score::Answers;
        let mut d = Digest {
            mood: MoodScore::of(
                Answers {
                    levels: [1, 2, 3],
                    shown: 10,
                },
                Answers::default(),
            ),
            ..Digest::default()
        };
        let few = story(&d).join(" ");
        assert!(few.contains("How people feel: +33"), "{few}");
        assert!(
            few.contains("range −") && few.contains("6 answers"),
            "{few}"
        );
        d.mood = MoodScore::of(
            Answers {
                levels: [2, 4, 24],
                shown: 40,
            },
            Answers {
                levels: [20, 6, 4],
                shown: 40,
            },
        );
        let told = story(&d).join(" ");
        assert!(told.contains("How people feel: +73"), "{told}");
        assert!(
            told.contains("range") && told.contains("30 answers"),
            "{told}"
        );
        assert!(
            told.contains("; +127 points against the week before (range +"),
            "{told}"
        );
        d.for_share();
        assert_eq!(story(&d).join(" "), told);
        // Nobody asked this week: nothing to say.
        d.mood = MoodScore::of(
            Answers::default(),
            Answers {
                levels: [0, 1, 0],
                shown: 3,
            },
        );
        assert!(!story(&d).join(" ").contains("mood"), "{d:?}");
    }

    fn releases_said(rs: &[(&str, Option<Verdict>)]) -> String {
        let d = Digest {
            release_week: releases_week(rs.iter().copied()),
            ..Digest::default()
        };
        story(&d).join(" ")
    }

    #[test]
    fn every_release_of_the_week_is_counted_and_judged_not_only_the_listed() {
        // More releases than the digest lists; the regressed one is old.
        let names: Vec<String> = (0..crate::digest::RELEASE_LINES + 3)
            .map(|i| format!("v{i}"))
            .collect();
        let mut rs: Vec<(&str, Option<Verdict>)> = names
            .iter()
            .map(|n| (n.as_str(), Some(Verdict::Healthy)))
            .collect();
        if let Some(last) = rs.last_mut() {
            last.1 = Some(Verdict::Regressed);
        }
        let w = releases_week(rs.iter().copied()).unwrap_or_default();
        assert!(w.shipped > crate::digest::RELEASE_LINES, "{w:?}");
        let said = releases_said(&rs);
        assert!(said.contains(&format!("{} releases", rs.len())), "{said}");
        assert!(
            said.contains(names.last().map_or("", String::as_str)),
            "{said}"
        );
        assert!(!said.contains("none regressed"), "{said}");
    }

    #[test]
    fn none_regressed_only_when_every_release_has_a_verdict() {
        let judged = releases_said(&[
            ("v1", Some(Verdict::Healthy)),
            ("v2", Some(Verdict::NoRegressionSeenLowConfidence)),
        ]);
        assert!(judged.contains("none regressed"), "{judged}");
        let pending = releases_said(&[
            ("v1", Some(Verdict::Healthy)),
            ("v2", None),
            ("v3", Some(Verdict::Inconclusive)),
        ]);
        assert!(!pending.contains("none regressed"), "{pending}");
        assert!(pending.contains("waiting"), "{pending}");
        assert!(pending.contains("inconclusive"), "{pending}");
    }

    #[test]
    fn a_low_confidence_regression_is_said_so_and_kept_apart() {
        let w = releases_week([
            ("v1", Some(Verdict::RegressedLowConfidence)),
            ("v2", Some(Verdict::Healthy)),
        ])
        .unwrap_or_default();
        assert!(w.regressed.is_empty(), "{w:?}");
        assert!(!w.regressed_low_confidence.is_empty(), "{w:?}");
        let said = releases_said(&[
            ("v1", Some(Verdict::RegressedLowConfidence)),
            ("v2", Some(Verdict::Healthy)),
        ]);
        assert!(said.contains("v1 regressed (low confidence)"), "{said}");
        assert!(!said.contains("none regressed"), "{said}");
        // No release this week: nothing to say about releases.
        assert!(releases_week(std::iter::empty()).is_none());
    }
}
