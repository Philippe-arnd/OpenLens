//! The session digest in words (#1061): what the replay page's *What
//! happened* panel shows. A short story of the session (the pages it
//! opened, what went wrong, where it ended) and one line per moment, both
//! as typed [`Part`]s so the page escapes and styles the app's labels and
//! never formats them into markup. Deterministic, no model (D-014).
//!
//! Labels, field names, pages and messages come from the app's pages
//! (D-154): they stay [`Part::Strong`] or [`Part::Code`] values and are
//! never read as instructions. Nothing here reads the recording's text.

use serde::{Deserialize, Serialize};

use super::{Kind, Moment};

/// One piece of a sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "text", rename_all = "snake_case")]
pub enum Part {
    /// Our own words.
    Text(String),
    /// What was clicked or typed in: a label or a field's name.
    Strong(String),
    /// A page, a request or an error message.
    Code(String),
}

/// How a session went, in two numbers: what the replay list shows on
/// each row and the panel above its moments.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tally {
    /// Dead clicks, rage clicks, U-turns, corrected fields, searches with
    /// no result and help asked for (#1104). Idle time
    /// is left out: a pause is as often reading as struggling (#1009).
    pub frictions: usize,
    /// Errors, and failed requests the visitor did not interrupt (#971).
    pub errors: usize,
}

impl Tally {
    /// Count a moment of `kind` (`interrupted`: a failed request the
    /// visitor interrupted, which is not an error).
    pub fn add(&mut self, kind: Kind, interrupted: bool) {
        if is_friction(kind) {
            self.frictions += 1;
        } else if kind == Kind::Error || (kind == Kind::FailedRequest && !interrupted) {
            self.errors += 1;
        }
    }

    /// The tally of `moments`.
    #[must_use]
    pub fn of(moments: &[Moment]) -> Self {
        let mut t = Self::default();
        for m in moments {
            t.add(m.kind, m.interrupted);
        }
        t
    }
}

/// A friction the player marks on its timeline (#1061): dead clicks,
/// U-turns, corrected fields, searches with no result and help asked for;
/// rage clicks and errors come with the
/// session's events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Marker {
    /// Position in the recording, in ms.
    pub ms: i64,
    /// What happened.
    pub kind: Kind,
    /// What it was on: the label clicked, the page come back to, or the
    /// field. Data from the app's pages.
    pub label: Option<String>,
}

/// The markers of `moments`, in time order.
#[must_use]
pub fn markers(moments: &[Moment]) -> Vec<Marker> {
    moments
        .iter()
        .filter_map(|m| {
            let label = match m.kind {
                Kind::DeadClick | Kind::Help => m.label.clone(),
                Kind::UTurn | Kind::SearchNoResult => m.page.clone(),
                Kind::Correction => m.field.clone(),
                _ => return None,
            };
            Some(Marker {
                ms: m.ms,
                kind: m.kind,
                label,
            })
        })
        .collect()
}

/// The moments a friction count counts.
#[must_use]
pub fn is_friction(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::DeadClick
            | Kind::Rage
            | Kind::UTurn
            | Kind::Correction
            | Kind::SearchNoResult
            | Kind::Help
    )
}

/// The word a moment is marked with in the list, when it is trouble.
#[must_use]
pub fn mark(m: &Moment) -> Option<&'static str> {
    match m.kind {
        Kind::DeadClick | Kind::Correction | Kind::SearchNoResult | Kind::Help => Some("Friction"),
        Kind::Rage => Some("Rage"),
        Kind::UTurn => Some("U-turn"),
        Kind::Error => Some("Error"),
        Kind::FailedRequest if !m.interrupted => Some("Error"),
        _ => None,
    }
}

fn text(s: &str) -> Part {
    Part::Text(s.to_owned())
}

/// `secs` as `45 s`, `2 min` or `1 min 50 s`.
#[must_use]
pub fn span(secs: i64) -> String {
    let s = secs.max(0);
    match (s / 60, s % 60) {
        (0, s) => format!("{s} s"),
        (m, 0) => format!("{m} min"),
        (m, s) => format!("{m} min {s} s"),
    }
}

/// A failed request as `GET /api/save`.
fn request(m: &Moment) -> String {
    [m.method.as_deref(), m.request.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
}

/// What was clicked: its label, else "something".
fn clicked(m: &Moment) -> Part {
    Part::Strong(m.label.clone().unwrap_or_else(|| "something".to_owned()))
}

/// One moment as a line of the list, or none for a moment the list
/// leaves out (scroll depth: the pages already say where they went).
#[must_use]
pub fn line(m: &Moment) -> Option<Vec<Part>> {
    let page = || Part::Code(m.page.clone().unwrap_or_else(|| "a page".to_owned()));
    let n = m.count.unwrap_or(1);
    Some(match m.kind {
        Kind::Page => vec![text("Opened "), page()],
        Kind::UTurn => vec![
            text("Went back to "),
            page(),
            Part::Text(format!(" within {} s", m.secs.unwrap_or(0).max(1))),
        ],
        Kind::Click if n > 1 => vec![text("Clicked "), clicked(m), Part::Text(format!(" ×{n}"))],
        Kind::Click => vec![text("Clicked "), clicked(m)],
        Kind::DeadClick => vec![text("Clicked "), clicked(m), text(", nothing happened")],
        Kind::Rage => vec![
            text("Clicked "),
            clicked(m),
            Part::Text(format!(" {n} times fast")),
        ],
        Kind::Input => vec![text("Typed in "), field(m)],
        Kind::Correction => vec![text("Corrected "), field(m)],
        Kind::Idle => vec![Part::Text(format!(
            "Idle for {}",
            span(m.secs.unwrap_or(0))
        ))],
        Kind::Error => vec![
            text("Error: "),
            Part::Code(m.message.clone().unwrap_or_else(|| "no message".to_owned())),
        ],
        Kind::FailedRequest => {
            let status = match m.status {
                Some(0) | None => " (no answer)".to_owned(),
                Some(s) => format!(" ({s})"),
            };
            let what = if m.interrupted {
                "Request interrupted: "
            } else {
                "Request failed: "
            };
            vec![text(what), Part::Code(request(m)), Part::Text(status)]
        }
        Kind::Scroll => return None,
        Kind::End => vec![text("Recording ends")],
        Kind::SearchNoResult => vec![text("Searched and found nothing on "), page()],
        Kind::Help => vec![text("Asked for help: "), clicked(m)],
    })
}

/// A field's name, else "a field".
fn field(m: &Moment) -> Part {
    Part::Strong(m.field.clone().unwrap_or_else(|| "a field".to_owned()))
}

/// The most troubles the story names; the rest are counted.
const STORY_TROUBLES: usize = 3;
/// The most pages the story names; the rest are counted.
const STORY_PAGES: usize = 3;

/// A trouble as a clause, starting with a capital when `first`.
fn trouble(m: &Moment, first: bool) -> Option<Vec<Part>> {
    let w = |s: &str| {
        if first {
            let mut c = s.chars();
            Part::Text(c.next().map_or_else(String::new, |f| {
                f.to_uppercase().collect::<String>() + c.as_str()
            }))
        } else {
            text(s)
        }
    };
    Some(match m.kind {
        Kind::DeadClick => vec![w("clicked "), clicked(m), text(" and nothing happened")],
        Kind::Rage => vec![
            w("clicked "),
            clicked(m),
            Part::Text(format!(" {} times fast", m.count.unwrap_or(1))),
        ],
        Kind::Correction => vec![w("corrected "), field(m)],
        Kind::UTurn => vec![
            w("went back to "),
            Part::Code(
                m.page
                    .clone()
                    .unwrap_or_else(|| "the page before".to_owned()),
            ),
        ],
        Kind::Error => match &m.page {
            Some(p) => vec![w("hit an error on "), Part::Code(p.clone())],
            None => vec![w("hit an error")],
        },
        Kind::FailedRequest if !m.interrupted => {
            vec![w("saw "), Part::Code(request(m)), text(" fail")]
        }
        Kind::SearchNoResult => vec![w("searched and found nothing")],
        Kind::Help => vec![w("asked for help with "), clicked(m)],
        _ => return None,
    })
}

/// The session as two or three sentences: the pages it opened, what went
/// wrong (at most [`STORY_TROUBLES`] troubles named, in time order, the
/// same one once), and where the recording ends. `moments` are the
/// digest's, in time order.
#[must_use]
pub fn story(moments: &[Moment]) -> Vec<Part> {
    let mut out = Vec::new();
    // Pages, in the order first opened.
    let mut pages: Vec<&str> = Vec::new();
    for m in moments {
        if matches!(m.kind, Kind::Page | Kind::UTurn)
            && let Some(p) = m.page.as_deref()
            && !pages.contains(&p)
        {
            pages.push(p);
        }
    }
    if let Some((first, rest)) = pages.split_first() {
        out.push(text("Opened "));
        out.push(Part::Code((*first).to_owned()));
        let more = rest.len().saturating_sub(STORY_PAGES - 1);
        let named: Vec<&&str> = rest.iter().take(STORY_PAGES - 1).collect();
        for (i, p) in named.iter().enumerate() {
            let last = i + 1 == named.len() && more == 0;
            out.push(text(if last { " and " } else { ", " }));
            out.push(Part::Code((**p).to_owned()));
        }
        if more > 0 {
            out.push(Part::Text(format!(
                " and {more} more {}",
                if more == 1 { "page" } else { "pages" }
            )));
        }
        out.push(text(". "));
    }
    // Troubles, each once.
    let mut seen: Vec<(Kind, Option<&str>)> = Vec::new();
    let mut troubles: Vec<&Moment> = Vec::new();
    for m in moments {
        let key = (
            m.kind,
            m.label
                .as_deref()
                .or(m.field.as_deref())
                .or(m.page.as_deref()),
        );
        if trouble(m, false).is_some() && !seen.contains(&key) {
            seen.push(key);
            troubles.push(m);
        }
    }
    if troubles.is_empty() {
        out.push(text("No friction and no error. "));
    } else {
        let named = troubles.len().min(STORY_TROUBLES);
        for (i, m) in troubles.iter().take(named).enumerate() {
            if i > 0 {
                out.push(text(if i + 1 == named { ", then " } else { ", " }));
            }
            out.extend(trouble(m, i == 0).unwrap_or_default());
        }
        let more = troubles.len() - named;
        if more > 0 {
            out.push(Part::Text(format!(", and {more} more")));
        }
        out.push(text(". "));
    }
    // The end.
    if let Some(end) = moments.iter().rev().find(|m| m.kind == Kind::End) {
        match &end.page {
            Some(p) => {
                out.push(text("The recording ends on "));
                out.push(Part::Code(p.clone()));
                out.push(Part::Text(format!(" at {}.", end.at)));
            }
            None => out.push(Part::Text(format!("The recording ends at {}.", end.at))),
        }
    }
    if let Some(Part::Text(t)) = out.last_mut() {
        *t = t.trim_end().to_owned();
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn m(kind: Kind, ms: i64) -> Moment {
        let mut m = super::super::moment(kind, ms);
        m.at = super::super::clock(ms);
        m
    }

    fn words(parts: &[Part]) -> String {
        parts
            .iter()
            .map(|p| match p {
                Part::Text(s) | Part::Strong(s) | Part::Code(s) => s.as_str(),
            })
            .collect()
    }

    fn session() -> Vec<Moment> {
        let mut v = Vec::new();
        for (i, p) in ["/products", "/checkout", "/cart", "/checkout", "/help"]
            .iter()
            .enumerate()
        {
            let mut x = m(Kind::Page, i as i64 * 10_000);
            x.page = Some((*p).to_owned());
            v.push(x);
        }
        let mut dead = m(Kind::DeadClick, 12_000);
        dead.label = Some("Continue".into());
        let mut dead_again = dead.clone();
        dead_again.ms = 13_000;
        let mut rage = m(Kind::Rage, 14_000);
        rage.label = Some("Continue".into());
        rage.count = Some(5);
        let mut err = m(Kind::Error, 15_000);
        err.page = Some("/checkout".into());
        err.message = Some("cart.items is undefined".into());
        let mut fix = m(Kind::Correction, 16_000);
        fix.field = Some("postcode".into());
        let mut gone = m(Kind::FailedRequest, 17_000);
        gone.interrupted = true;
        let mut end = m(Kind::End, 60_000);
        end.page = Some("/help".into());
        v.extend([dead, dead_again, rage, err, fix, gone, end]);
        v.sort_by_key(|x| x.ms);
        v
    }

    #[test]
    fn the_story_names_pages_troubles_once_and_the_end() {
        let s = session();
        let story = story(&s);
        let w = words(&story);
        assert!(w.starts_with("Opened /products"), "{w}");
        assert!(w.contains("and 1 more page"), "{w}");
        // The same dead click is told once, and a capital starts the clause.
        assert_eq!(w.matches("nothing happened").count(), 1, "{w}");
        assert!(w.contains(". Clicked Continue"), "{w}");
        assert!(w.contains("and 1 more"), "{w}");
        assert!(w.ends_with("on /help at 1:00."), "{w}");
        // An interrupted request is not trouble.
        assert!(!w.contains("fail"), "{w}");
        // Labels stay values, never our words.
        assert!(story.contains(&Part::Strong("Continue".into())));
        assert!(story.contains(&Part::Code("/help".into())));
    }

    #[test]
    fn a_calm_session_says_so() {
        let mut p = m(Kind::Page, 0);
        p.page = Some("/".into());
        let w = words(&story(&[p, m(Kind::End, 5_000)]));
        assert!(w.contains("No friction and no error"), "{w}");
    }

    #[test]
    fn the_tally_counts_frictions_apart_from_errors_and_pauses() {
        let mut s = session();
        s.push(m(Kind::Idle, 20_000));
        let t = Tally::of(&s);
        assert!(t.frictions > t.errors, "{t:?}");
        assert_eq!(t.errors, 1, "the interrupted request is no error");
        let marked = s.iter().filter(|x| mark(x).is_some()).count();
        assert_eq!(marked, t.frictions + t.errors);
    }

    #[test]
    fn every_moment_but_scroll_has_a_line() {
        for x in session() {
            assert!(line(&x).is_some_and(|l| !words(&l).is_empty()));
        }
        assert!(line(&m(Kind::Scroll, 0)).is_none());
        assert_eq!(span(110), "1 min 50 s");
        assert!(span(120).len() < span(121).len());
    }
}
