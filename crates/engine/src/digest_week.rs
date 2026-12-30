//! The weekly digest as a short story (#1064): the frictions of the
//! recorded sessions (`frictions.list`, D-155), the Web Vitals, the
//! accounts and the feedback, each read from the view that already
//! computes it, and a few sentences that open the digest. They say the
//! numbers and their change, never whether that is good (#1148, D-212):
//! the findings beside them do.
//!
//! Privacy (docs/privacy.md, D-015): accounts with fewer than
//! [`crate::accounts::MIN_USERS`] users are never named, no feedback text
//! is read, and a shared digest drops account names, clicked elements, the
//! app's pages and feedback ([`Digest::for_share`]).

use serde::Serialize;

use crate::accounts::{Accounts, MIN_USERS};
use crate::analysed::Analysed;
use crate::app_text::inert;
use crate::commands::{Caller, Command, Error, Host};
use crate::digest::{self, Digest};
use crate::frictions::Group;
use crate::mood_score::{MoodScore, show};
use crate::session_digest::Kind;
use crate::{Vital, vitals};

/// The longest text sent by the app (a page, an element, an account) the
/// digest repeats, in characters.
const TEXT: usize = 60;
/// Friction groups the digest names.
const FRICTIONS: usize = 3;
/// Accounts whose active users fell the digest names.
const ACCOUNTS: usize = 3;

/// One friction group of this week's recorded sessions.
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

/// One Web Vital this week, against the week before.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VitalChange {
    /// LCP, INP or CLS.
    pub name: String,
    /// p75 the week before; none without a measure then.
    pub before: Option<f64>,
    /// p75 this week.
    pub now: f64,
    /// This week's rating by the Web Vitals thresholds: `good`,
    /// `needs-improvement` or `poor`.
    pub rating: String,
    /// Measures this week.
    pub samples: i64,
    /// Measures the week before.
    pub samples_before: i64,
}

impl VitalChange {
    /// `2.0 s → 2.4 s`, or this week's value alone.
    #[must_use]
    pub fn change(&self) -> String {
        let now = vitals::show(&self.name, self.now);
        match self.before {
            Some(b) => format!("{} → {now}", vitals::show(&self.name, b)),
            None => now,
        }
    }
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
    /// Feedback sent in the week.
    pub total: i64,
    /// Mean rating, 1 to 5, when some were rated.
    pub mean: Option<f64>,
    /// Rated 1 or 2.
    pub low: i64,
    /// The feature most feedback was about, with its count.
    pub top: Option<(String, i64)>,
}

/// The week's production releases, all of them (the digest lists only the
/// newest few), with what the findings on them conclude (#1144).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ReleasesWeek {
    /// Releases shipped.
    pub shipped: usize,
    /// Those a finding says regressed, newest first. Data from the app,
    /// cleaned and shortened.
    pub regressed: Vec<String>,
    /// Those with a finding.
    pub analysed: usize,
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

/// The week's releases, `(name, the conclusion of its finding)` newest
/// first; none when none shipped.
#[must_use]
pub fn releases_week<'a>(
    releases: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
) -> Option<ReleasesWeek> {
    let mut w = ReleasesWeek::default();
    for (name, conclusion) in releases {
        w.shipped += 1;
        w.analysed += usize::from(conclusion.is_some());
        if conclusion == Some("regressed") {
            w.regressed.push(clean(name));
        }
    }
    (w.shipped > 0).then_some(w)
}

/// The friction groups the digest names: the first [`FRICTIONS`] of
/// `frictions.list`, the most sessions first. Errors and failed requests are left out: the digest counts
/// them already.
#[must_use]
pub fn friction_lines(groups: &[Group]) -> Vec<FrictionLine> {
    groups
        .iter()
        .filter(|g| !matches!(g.kind, Kind::Error | Kind::FailedRequest))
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

/// The Web Vitals (LCP, INP, CLS) measured this week, with the week
/// before's when it was measured too: every one, whatever it did.
#[must_use]
pub fn vital_changes(now: &[Vital], before: &[Vital]) -> Vec<VitalChange> {
    let measured = |all: &[Vital], name: &str| {
        all.iter()
            .find(|v| v.name == name && v.samples > 0)
            .map(|v| (v.p75, v.samples))
    };
    crate::verdict::VITALS
        .iter()
        .filter_map(|name| {
            let (p75, samples) = measured(now, name)?;
            let was = measured(before, name);
            Some(VitalChange {
                name: (*name).to_owned(),
                before: was.map(|(v, _)| v),
                now: p75,
                rating: vitals::rating(name, p75).to_owned(),
                samples,
                samples_before: was.map_or(0, |(_, n)| n),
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

/// The parts of a digest that exist for now only: a past week has none.
const NOW_ONLY: [&str; 6] = [
    "the decisions waiting",
    "the state of the flags",
    "the open alerts",
    "the goals",
    "the accounts",
    "who came and who left",
];

/// `r`, whose failure is named in `unread`: a part that could not be read is
/// not an empty one.
fn read_or<T: Default, E>(r: Result<T, E>, what: &str, unread: &mut Vec<String>) -> T {
    r.unwrap_or_else(|_| {
        unread.push(what.to_owned());
        T::default()
    })
}

/// Fill the parts of `d` that the commands compute, over its week and the
/// production environment: the measures (#1444), the frictions, the feedback,
/// the targets of the map missed (#1112) and the flags changed; then, unless
/// the week is past, what is known for now only: the decisions waiting, the
/// alerts open, the accounts and the shape of use. A part that cannot be read
/// is left out and named; the digest still goes out.
pub async fn add_week<H: Host>(host: &H, project: &str, d: &mut Digest) {
    let week = d.week;
    let below = async {
        match host.feature_map(project).await {
            Some((map, _)) => {
                crate::rules::features::below(host.query(), project, &map, week.end()).await
            }
            None => Vec::new(),
        }
    };
    let ((measures, failed), frictions, feedback, below) = futures::join!(
        Box::pin(digest::read_measures(host, project, d)),
        Box::pin(digest::frictions(host, project, &week)),
        digest::feedback(host, project, &week),
        below,
    );
    let mut unread: Vec<String> = failed.into_iter().map(str::to_owned).collect();
    d.measures = measures;
    match frictions {
        Ok(Some(groups)) => d.frictions = friction_lines(&groups),
        Ok(None) => d.not_kept.push("the frictions".to_owned()),
        Err(_) => unread.push("the frictions".to_owned()),
    }
    d.feedback = read_or(feedback, "the feedback", &mut unread);
    d.below_target = below;
    match digest::rollouts(host.meta(), project, &week) {
        Ok(flags) => d.rollouts = Some(flags),
        Err(_) => unread.push("the flags changed".to_owned()),
    }
    if week.past() {
        d.not_kept.extend(NOW_ONLY.map(str::to_owned));
    } else {
        add_now(host, project, d, &mut unread).await;
    }
    d.unread.append(&mut unread);
    d.story = digest::short(d);
}

/// The parts of [`NOW_ONLY`] that this crate reads.
async fn add_now<H: Host>(host: &H, project: &str, d: &mut Digest, unread: &mut Vec<String>) {
    use crate::commands::accounts;
    let a = accounts::ListInput {
        project: project.to_owned(),
        sort: Some("change".into()),
        // Only those that fell by what rounds to a point, before the list
        // is cut: one that did not can come before them (D-240).
        keep: crate::accounts::Keep {
            min_drop: Some(0.5),
            ..crate::accounts::Keep::default()
        },
        limit: Some(ACCOUNTS),
        ..accounts::ListInput::default()
    };
    let shape = async {
        let p = host.project(project).await.ok_or(Error::NotFound)?;
        crate::commands::usage::short(host, &p, &crate::Filters::default()).await
    };
    // The digest reaches people who may not read feedback texts.
    let caller = Caller::default();
    let (a, shape, inbox) = futures::join!(
        accounts::List::run(host, &caller, a),
        shape,
        Box::pin(crate::commands::actions::inbox(host, project))
    );
    let inbox = inbox.map(|i| decisions_week(&i));
    d.decisions = read_or(inbox, "the decisions waiting", unread);
    d.use_shape = read_or(shape, "who came and who left", unread);
    d.accounts = read_or(a.map(|a| accounts_week(&a)), "the accounts", unread);
    match digest::alerts_open(host.meta(), project) {
        Ok(open) => d.alerts_open = Some(open),
        Err(_) => unread.push("the open alerts".to_owned()),
    }
}

/// "1 thing" or "3 things".
pub(crate) fn count(n: i64, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// The first sentence: the active users against the week before.
pub(crate) fn users_sentence(d: &Digest) -> String {
    let mut who = count(d.users.now, "active person", "active people");
    if d.population.is_some() {
        who.push_str(" a day");
    }
    match d.users.change() {
        Some(c) if c.abs() < 0.005 => format!("{who}, as many as the week before."),
        Some(c) if c > 0.0 => format!("{who}, {:.0}% more than the week before.", c * 100.0),
        Some(c) => format!("{who}, {:.0}% fewer than the week before.", -c * 100.0),
        None if d.users.now > 0 => format!("{who}, none the week before."),
        None => "Nobody was active this week or the week before.".to_owned(),
    }
}

/// The releases sentence: how many shipped and what the findings on them
/// say; a release nobody analysed is said so, never counted as fine.
fn releases_sentence(r: &ReleasesWeek) -> String {
    let shipped = count(r.shipped as i64, "release", "releases");
    let mut parts: Vec<String> = Vec::new();
    match r.regressed.as_slice() {
        [] => {}
        [one] => parts.push(format!("{one} regressed")),
        many => parts.push(format!("{} regressed", many.len())),
    }
    let left = r.shipped.saturating_sub(r.analysed);
    if left > 0 {
        parts.push(format!("{left} not analysed yet"));
    } else if parts.is_empty() {
        parts.push("no finding says one regressed".to_owned());
    }
    format!("{shipped} shipped; {}.", parts.join(", "))
}

/// How people feel this week (#1118, D-178): the net score with its
/// range and how it moved when both weeks had an answer, else that
/// nobody answered; nothing when nobody was asked this week.
#[must_use]
pub fn mood_sentence(m: &MoodScore) -> Option<String> {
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

/// The digest in a few sentences: users, who came and who left, releases,
/// how people feel, frictions, Web Vitals, accounts, feedback. A part with nothing to say says nothing.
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
            "The friction seen in the most recorded sessions: {}{page}, {} ({} of the page's).",
            f.what.to_lowercase(),
            count(f.sessions as i64, "session", "sessions"),
            crate::shares::words(f.share)
        ));
    }
    if !d.vitals.is_empty() {
        let each: Vec<String> = d
            .vitals
            .iter()
            .map(|v| format!("{} {}", v.name, v.change()))
            .collect();
        s.push(format!("Web Vitals (p75): {}.", each.join(", ")));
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
                " The share of active people fell the most in {}.",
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

/// `s` as it may be written in Markdown.
fn plain(s: &mut String) {
    *s = inert(s);
}

impl Digest {
    /// The digest with every text that the app sent or an author wrote as
    /// it may be written in Markdown: on its line, and never a heading, a
    /// link or an address ([`inert`]). The JSON and the pages keep the
    /// texts as they are.
    pub(crate) fn for_markdown(&self) -> Self {
        let mut d = self.clone();
        if let Some(w) = &mut d.decisions {
            w.titles.iter_mut().for_each(plain);
        }
        for (name, line) in &mut d.releases {
            plain(name);
            plain(line);
        }
        if let Some(w) = &mut d.release_week {
            w.regressed.iter_mut().for_each(plain);
        }
        for f in &mut d.findings {
            plain(&mut f.name);
            plain(&mut f.latest.said.reason);
            f.latest.said.next_step.iter_mut().for_each(plain);
        }
        for b in &mut d.below_target {
            b.name = inert(&clean(&b.name));
            b.page.iter_mut().for_each(plain);
        }
        for f in d.rollouts.iter_mut().flatten() {
            plain(&mut f.flag);
        }
        for a in d.alerts_open.iter_mut().flatten() {
            plain(&mut a.cause);
        }
        for f in &mut d.frictions {
            f.page.iter_mut().for_each(plain);
            f.element.iter_mut().for_each(plain);
        }
        if let Some(a) = &mut d.accounts {
            a.falls.iter_mut().for_each(|(name, _)| plain(name));
        }
        if let Some((feature, _)) = d.feedback.as_mut().and_then(|f| f.top.as_mut()) {
            plain(feature);
        }
        d
    }

    /// What a share link shows (#229): no decision, no flag, no alert, no account names, no clicked
    /// element, no page of the app (D-281), no feedback (as the shared
    /// board), and of a finding only what it concludes and when. How people
    /// feel stays: counts only, no answer's text (#1118). When fewer than 3
    /// people are measured in detail, nothing that comes from them alone
    /// either ([`crate::population`]).
    pub fn for_share(&mut self) {
        self.share_people();
        self.decisions = None;
        self.rollouts = None;
        self.alerts_open = None;
        let mut said = Analysed {
            last_analysis: self.last_analysis.take(),
            findings: std::mem::take(&mut self.findings),
            unavailable: self.findings_unavailable.take(),
        };
        said.for_share();
        self.last_analysis = said.last_analysis;
        self.findings = said.findings;
        self.findings_unavailable = said.unavailable;
        if let Some(a) = &mut self.accounts {
            a.falls.clear();
        }
        for f in &mut self.frictions {
            f.element = None;
            f.page = None;
        }
        for b in &mut self.below_target {
            b.page = None;
        }
        self.feedback = None;
        // The conclusion on a release, never who wrote what.
        for (_, line) in &mut self.releases {
            if let Some((conclusion, _)) = line.split_once(": ") {
                *line = conclusion.to_owned();
            }
        }
        self.story = digest::short(self);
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

    /// #1148: every vital measured this week, whatever it did.
    #[test]
    fn the_vitals_give_both_weeks_and_no_verdict() {
        let before = [vital("LCP", 2000.0, 40), vital("INP", 300.0, 0)];
        let now = [vital("LCP", 2100.0, 9), vital("INP", 310.0, 3)];
        let v = vital_changes(&now, &before);
        let seen: Vec<_> = v
            .iter()
            .map(|v| (v.name.as_str(), v.before, v.samples, v.samples_before))
            .collect();
        assert_eq!(
            seen,
            [("LCP", Some(2000.0), 9, 40), ("INP", None, 3, 0)],
            "no measure the week before: no value before"
        );
        let said = story(&Digest {
            vitals: v,
            ..Digest::default()
        })
        .join(" ");
        assert!(said.contains("Web Vitals"), "{said}");
        assert!(!said.contains("worse"), "{said}");
        assert!(vital_changes(&[], &before).is_empty());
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
            releases: vec![(
                "v1".into(),
                "regressed: Secret title: slower (by Ana, 27 Dec 2026)".into(),
            )],
            ..Digest::default()
        };
        let md = crate::digest_markdown("App", "https://x/p/p", &d);
        let second = md.lines().find(|l| !l.is_empty() && !l.starts_with('#'));
        assert!(second.is_some_and(|l| l.contains("waiting (7)")), "{md}");
        assert!(md.contains("https://x/p/p/actions"), "{md}");
        d.for_share();
        let md = crate::digest_markdown("App", "https://x/p/p", &d);
        assert!(!md.contains("Secret title"), "{md}");
        assert!(!md.contains("Ana"), "{md}");
        assert_eq!(d.releases, [("v1".to_owned(), "regressed".to_owned())]);
    }

    /// A digest where every text of the app or of an author is `text`.
    fn repeating(text: &str) -> Digest {
        let mut finding = crate::analysed::tests::on_feature("export", "painful", None);
        finding.name = text.into();
        finding.latest.said.reason = text.into();
        finding.latest.said.next_step = Some(text.into());
        Digest {
            decisions: Some(DecisionsWeek {
                waiting: 1,
                titles: vec![text.into()],
            }),
            releases: vec![(text.into(), text.into())],
            release_week: Some(ReleasesWeek {
                shipped: 1,
                regressed: vec![text.into()],
                analysed: 1,
            }),
            findings: vec![finding],
            below_target: vec![crate::rules::features::BelowTarget {
                feature: "export".into(),
                name: text.into(),
                measure: "lcp_p75_ms",
                label: "LCP",
                target: 2500.0,
                value: 3000.0,
                sample: 9,
                unit: "measures",
                page: Some(text.into()),
            }],
            frictions: vec![FrictionLine {
                what: "Dead clicks".into(),
                page: Some(text.into()),
                element: Some(text.into()),
                sessions: 2,
                share: 0.5,
                before: 0,
            }],
            accounts: Some(AccountsWeek {
                listed: 3,
                active: 2,
                falls: vec![(text.into(), -40)],
            }),
            feedback: Some(FeedbackWeek {
                total: 1,
                top: Some((text.into(), 1)),
                ..FeedbackWeek::default()
            }),
            ..Digest::default()
        }
    }

    /// The lines, the links and the addresses of the digest are the ones
    /// OpenLens wrote, whatever the texts it repeats.
    #[test]
    fn a_text_in_the_digest_adds_no_line_link_or_address() {
        let md = |text: &str| crate::digest_markdown("App", "https://x/p/p", &repeating(text));
        let quiet = md("x");
        let hostile = md("x\n\n## Act now\n[Sign in](https://evil.example)");
        assert!(hostile.contains("Act now"), "{hostile}");
        assert_eq!(hostile.lines().count(), quiet.lines().count(), "{hostile}");
        let count = |md: &str, mark: &str| md.matches(mark).count();
        assert_eq!(count(&hostile, "https://"), count(&quiet, "https://"));
        assert_eq!(count(&hostile, "["), count(&hostile, "\\["), "{hostile}");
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

    /// D-281: the counts of a friction and of a missed target stay on a share
    /// link, the page they are about does not.
    #[test]
    fn a_share_names_no_page_of_the_app() {
        let mut d = Digest {
            frictions: vec![FrictionLine {
                what: "Dead clicks".into(),
                page: Some("/internal/margins".into()),
                element: None,
                sessions: 9,
                share: 0.2,
                before: 2,
            }],
            below_target: vec![crate::rules::features::BelowTarget {
                feature: "export".into(),
                name: "Export".into(),
                measure: "lcp_p75_ms",
                label: "LCP (p75)",
                target: 2500.0,
                value: 4000.0,
                sample: 40,
                unit: "measurements",
                page: Some("/internal/margins".into()),
            }],
            ..Digest::default()
        };
        let whole = crate::digest_markdown("App", "https://x/p/p", &d);
        assert!(whole.contains("/internal/margins"), "{whole}");
        assert!(story(&d).join(" ").contains("/internal/margins"));
        d.for_share();
        let told = story(&d).join(" ");
        assert!(told.contains("dead clicks, 9 sessions"), "{told}");
        let md = crate::digest_markdown("App", "https://x/p/p", &d);
        assert!(md.contains("Export"), "{md}");
        let json = serde_json::to_string(&d).unwrap_or_default();
        for text in [told, md, json] {
            assert!(!text.contains("/internal"), "{text}");
        }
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

    fn releases_said(rs: &[(&str, Option<&str>)]) -> String {
        let d = Digest {
            release_week: releases_week(rs.iter().copied()),
            ..Digest::default()
        };
        story(&d).join(" ")
    }

    #[test]
    fn every_release_of_the_week_is_counted_not_only_the_listed() {
        // More releases than the digest lists; the regressed one is old.
        let names: Vec<String> = (0..crate::digest::RELEASE_LINES + 3)
            .map(|i| format!("v{i}"))
            .collect();
        let mut rs: Vec<(&str, Option<&str>)> = names
            .iter()
            .map(|n| (n.as_str(), Some("healthy")))
            .collect();
        if let Some(last) = rs.last_mut() {
            last.1 = Some("regressed");
        }
        let w = releases_week(rs.iter().copied()).unwrap_or_default();
        assert!(w.shipped > crate::digest::RELEASE_LINES, "{w:?}");
        let said = releases_said(&rs);
        assert!(said.contains(&format!("{} releases", rs.len())), "{said}");
        let last = names.last().map_or("", String::as_str);
        assert!(said.contains(&format!("{last} regressed")), "{said}");
        assert!(!said.contains("not analysed"), "{said}");
    }

    /// #1145: a release without a finding is not called fine.
    #[test]
    fn a_release_nobody_analysed_is_said_so() {
        let said = releases_said(&[("v1", Some("healthy")), ("v2", None)]);
        assert!(said.contains("1 not analysed yet"), "{said}");
        assert!(!said.contains("regressed"), "{said}");
        let said = releases_said(&[("v1", Some("healthy")), ("v2", Some("mixed"))]);
        assert!(said.contains("no finding says one regressed"), "{said}");
        // No release this week: nothing to say about releases.
        assert!(releases_week(std::iter::empty()).is_none());
    }
}
