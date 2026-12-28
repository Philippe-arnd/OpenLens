//! What the board adds to its own numbers (#1060, UI v3 D1 and D6):
//! the friction groups across recorded sessions ranked among its
//! insights, as the agent's `board.insights` ranks them (#1012), and the
//! account numbers for its tile. Both are read with the board, in the
//! background job that computes it (D-072), never per page view.

use serde::Serialize;

use crate::accounts::Accounts;
use crate::frictions::{Group, card_score};
use crate::{Board, Insight};

/// One card of *What to focus on*.
#[derive(Debug, Clone, Copy)]
pub enum FocusCard<'a> {
    /// One of the board's insights, with its index in
    /// [`Board::insights`].
    Insight(usize, &'a Insight),
    /// A friction group across recorded sessions (D-155).
    Friction(&'a Group),
}

impl FocusCard<'_> {
    /// Its score among the others.
    #[must_use]
    pub fn score(&self) -> f64 {
        match self {
            Self::Insight(_, c) => c.score,
            Self::Friction(g) => card_score(g),
        }
    }

    /// What it is about, the same from one computation to the next: the
    /// kind and subject of an insight, the kind, page and element of a
    /// friction. *Since your visit* compares them (D-168).
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Self::Insight(_, c) => format!("insight:{}:{}", c.kind, c.subject),
            Self::Friction(g) => format!(
                "friction:{:?}:{}:{}",
                g.kind,
                g.page.as_deref().unwrap_or_default(),
                g.element.as_deref().unwrap_or_default()
            ),
        }
    }
}

impl Board {
    /// The cards of *What to focus on*: the ranked insights
    /// ([`Board::ranked_insights`]) in their order, each friction group
    /// placed before the first insight it outscores. On a tie the
    /// board's insight comes first, as `board.insights` ranks them.
    #[must_use]
    pub fn focus_cards(&self) -> Vec<FocusCard<'_>> {
        let mut frictions: Vec<&Group> = self.frictions.iter().flatten().collect();
        frictions.sort_by(|x, y| card_score(y).total_cmp(&card_score(x)));
        let mut frictions = frictions.into_iter().peekable();
        let mut out = Vec::new();
        for (i, c) in self.ranked_insights() {
            while let Some(g) = frictions.next_if(|g| card_score(g) > c.score) {
                out.push(FocusCard::Friction(g));
            }
            out.push(FocusCard::Insight(i, c));
        }
        out.extend(frictions.map(FocusCard::Friction));
        out
    }
}

/// The *Active accounts* tile (D-117, D-216): of the accounts with
/// [`crate::accounts::MIN_USERS`] known users or more, those with an
/// active user in the last 30 days, and the largest falls. Smaller
/// accounts are never named nor counted here.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct AccountsTile {
    /// Accounts with an active user.
    pub active: usize,
    /// Accounts listed: with enough known users.
    pub listed: usize,
    /// The accounts whose share of active users fell the most against the
    /// 30 days before, with the change (−1 to 0), at most
    /// [`AccountsTile::NAMED`]; empty when none fell.
    pub falls: Vec<(String, f64)>,
    /// More accounts than one read returns: the counts are partial.
    pub truncated: bool,
}

impl AccountsTile {
    /// Accounts the tile names.
    pub const NAMED: usize = 2;

    /// The tile of account health `a`, sorted by change; none when no
    /// account is listed (the app sends none, or every one has fewer than
    /// 3 users).
    #[must_use]
    pub fn of(a: &Accounts) -> Option<Self> {
        (a.listed > 0).then(|| Self {
            active: a.active,
            listed: a.listed,
            falls: a
                .accounts
                .iter()
                .filter(|x| x.change < 0.0)
                .take(Self::NAMED)
                .map(|x| (x.account.clone(), x.change))
                .collect(),
            truncated: a.truncated,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frictions::Before;
    use crate::session_digest::Kind;

    fn insight(subject: &str, score: f64) -> Insight {
        Insight {
            kind: "stick_driver",
            title: subject.into(),
            evidence: String::new(),
            next_step: String::new(),
            score,
            subject: subject.into(),
            figure: None,
            app_outcomes: Vec::new(),
            sessions: Vec::new(),
        }
    }

    /// A group of `sessions` touched on a page in a `share` of its
    /// sessions.
    fn group(element: &str, sessions: usize, share: f64) -> Group {
        Group {
            kind: Kind::DeadClick,
            page: Some("/checkout".into()),
            page_note: None,
            element: Some(element.into()),
            feature: None,
            feature_from: None,
            sessions,
            users: sessions,
            moments: sessions,
            page_sessions: sessions * 3,
            share,
            before: Before {
                sessions: 0,
                share: None,
                page_sessions: 90,
            },
            difference: Some(0.2),
            interval: Some((0.1, 0.3)),
            p: Some(0.001),
            examples: Vec::new(),
        }
    }

    fn names(b: &Board) -> Vec<String> {
        b.focus_cards()
            .iter()
            .map(|c| match c {
                FocusCard::Insight(_, c) => c.subject.clone(),
                FocusCard::Friction(g) => g.element.clone().unwrap_or_default(),
            })
            .collect()
    }

    /// A friction group takes its place by score and the board's own
    /// order holds, even where its scores are not sorted.
    #[test]
    fn frictions_rank_among_the_insights_by_score() {
        let mut b = Board {
            insights: vec![insight("a", 0.9), insight("b", 0.2), insight("c", 0.3)],
            ..Board::default()
        };
        assert_eq!(names(&b), ["a", "b", "c"]);
        // 0.5 × √4 × 2 = 2: first. 0.1 × √4 × 2 = 0.4: after a.
        b.frictions = Some(vec![group("low", 4, 0.1), group("top", 4, 0.5)]);
        assert_eq!(names(&b), ["top", "a", "low", "b", "c"]);
        // Below every insight: last.
        b.frictions = Some(vec![group("tail", 1, 0.01)]);
        assert_eq!(names(&b).last().map(String::as_str), Some("tail"));
    }
}
