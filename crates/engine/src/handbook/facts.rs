//! Who uses and finishes each feature, as Home shows it, and the words of
//! the facts that the page and the Markdown share (#1442).

use std::collections::BTreeMap;

use serde::Serialize;

use super::{Entry, Handbook};
use crate::brief::GoalLine;
use crate::outcomes::Named;
use crate::{Board, FeatureUse, shares};

/// Features without an owner named in the words; the others are counted.
const NAMED: usize = 3;

/// The people who used a feature, over the period of Home.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Used {
    /// People who used it.
    pub users: i64,
    /// Their share of the active people; none when nobody was.
    pub share: Option<f64>,
    /// Of them, those who reached its success event. None when the feature
    /// declares none: that is not nobody.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_users: Option<i64>,
    /// Their share of its users; none without a user too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished: Option<f64>,
}

impl Used {
    fn of(x: &FeatureUse, success: bool) -> Self {
        Self {
            users: x.users,
            share: x.share,
            finished_users: success.then_some(x.completed_users),
            finished: x.success_rate.filter(|_| success),
        }
    }
}

/// [`Used`] of every feature, as read from one board.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Uses {
    /// The period, as Home names it.
    pub period: Option<String>,
    /// Per feature key.
    pub features: BTreeMap<String, Used>,
}

impl Uses {
    /// The use of the features of `map` on the board `b`.
    #[must_use]
    pub fn of(b: &Board, map: &openlens_featuremap::FeatureMap) -> Self {
        let features = map.features.iter().filter_map(|f| {
            let x = b.features.iter().find(|x| x.key == f.key)?;
            Some((f.key.clone(), Used::of(x, f.success.is_some())))
        });
        Self {
            period: b.window.as_ref().map(|w| w.label.clone()),
            features: features.collect(),
        }
    }
}

/// Who uses and finishes `e`, in words.
#[must_use]
pub fn use_words(h: &Handbook, e: &Entry) -> String {
    let Some(u) = &e.usage else {
        return match h.health_read_at {
            None => "Being read.".to_owned(),
            Some(_) => "Could not be read right now.".to_owned(),
        };
    };
    let share = |r: Option<f64>| r.map_or_else(|| "—".to_owned(), shares::words);
    let mut s = format!("{} of the active people ({})", share(u.share), u.users);
    if let Some(n) = u.finished_users {
        s.push_str(&format!(", {} of them finish it ({n})", share(u.finished)));
    }
    s
}

/// The goals of `e`, in words; none when it has none.
#[must_use]
pub fn goals_words(e: &Entry) -> Option<String> {
    let Some(goals) = &e.goals else {
        return Some("Could not be read right now.".to_owned());
    };
    let words = |g: &GoalLine| {
        let target = if crate::goals::kpi_info(&g.kpi).2 {
            shares::limit(g.target)
        } else {
            g.target.to_string()
        };
        let bound = if g.up { "at least" } else { "at most" };
        format!("{}: {bound} {target} by {}", g.label, g.deadline)
    };
    let all: Vec<String> = goals.iter().map(words).collect();
    (!all.is_empty()).then(|| all.join("; "))
}

/// The decisions that wait on `e`, in words; none when none does.
#[must_use]
pub fn waiting_words(e: &Entry) -> Option<String> {
    match e.waiting {
        None => Some("Could not be read right now.".to_owned()),
        Some(0) => None,
        Some(1) => Some("1 recommendation waits for a decision".to_owned()),
        Some(n) => Some(format!("{n} recommendations wait for a decision")),
    }
}

/// The features nobody owns, in words: the first ones named, the others
/// counted. None when each has an owner.
#[must_use]
pub fn without_owner_words(all: &[Named]) -> Option<String> {
    if all.is_empty() {
        return None;
    }
    let named: Vec<&str> = all.iter().take(NAMED).map(|x| x.name.as_str()).collect();
    let more = match all.len().saturating_sub(NAMED) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    Some(format!("Without an owner: {}{more}.", named.join(", ")))
}
