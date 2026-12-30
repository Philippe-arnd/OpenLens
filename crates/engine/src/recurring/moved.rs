//! The accounts whose amount changed in 30 days (#1356): what the change is,
//! when it was, the plan and the seats on both sides of it, and the people of
//! the account. Facts side by side, never a cause.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, SecondsFormat, Utc};
use openlens_featuremap::RevenueSettings;
use openlens_meta::subscriptions::SubscriptionChange;
use openlens_query::QueryEngine;
use serde::Serialize;

use super::{InCurrency, Key, SAME, pays, worth};
use crate::accounts::{DAYS, MIN_USERS};
use crate::population::FOLLOWED;
use crate::{Filters, INTERACTION, Result, int, text};

/// Accounts whose active people are read at most, the largest changes of each
/// currency first: a bound on the query.
const MAX_READ: usize = 500;

/// What happened to an account, by what it pays a month now and paid 30 days
/// ago.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// It pays, and never had before these 30 days.
    New,
    /// It pays again: it had stopped before these 30 days.
    Back,
    /// It pays more.
    More,
    /// It pays less.
    Less,
    /// It pays nothing any more.
    Left,
}

/// An account whose amount changed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Moved {
    /// The account as the app sends it.
    pub account: String,
    /// What happened.
    pub kind: Kind,
    /// When its amount last changed (RFC 3339, UTC).
    pub at: String,
    /// What it pays a month now.
    pub now: f64,
    /// What it paid a month 30 days ago.
    pub before: f64,
    /// The plan of its subscription now, the last one when it left.
    pub plan: Option<String>,
    /// The plan 30 days ago; none without a subscription.
    pub plan_before: Option<String>,
    /// The seats it pays now; none when it pays none by the seat.
    pub seats: Option<i64>,
    /// The seats it paid 30 days ago.
    pub seats_before: Option<i64>,
    /// Its known users (3 at least: smaller accounts are never named).
    pub users: i64,
    /// Of its known users, those active in the last 30 days; none when that
    /// is not known.
    pub active: Option<i64>,
}

/// The accounts with fewer than 3 known users whose amount changed, together.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SmallMoved {
    /// How many.
    pub accounts: i64,
    /// What they pay a month now.
    pub now: f64,
    /// What they paid a month 30 days ago.
    pub before: f64,
}

/// What holds for an account at one moment.
#[derive(Debug, Clone, Default)]
struct State {
    /// Whether its subscription pays, and since when it is as it is: the
    /// plan of one that pays comes first, then of the latest.
    order: (bool, i64),
    plan: Option<String>,
    seats: Option<i64>,
}

/// When and how each account changed between two moments.
pub(super) struct Changes {
    last: BTreeMap<Key, i64>,
    before: BTreeMap<Key, State>,
    now: BTreeMap<Key, State>,
}

impl Changes {
    /// The changes of `rows` from `then` to just before `end`
    /// (milliseconds), in the order of [`super::levels`].
    pub(super) fn of(
        rows: &[SubscriptionChange],
        settings: Option<&RevenueSettings>,
        then: i64,
        end: i64,
    ) -> Self {
        let mut last: BTreeMap<Key, i64> = BTreeMap::new();
        for sub in rows.chunk_by(|a, b| a.subscription == b.subscription) {
            // What the subscription brought, to whom, until the change read.
            let mut was: Option<(Key, f64)> = None;
            for c in sub.iter().take_while(|c| c.at < end) {
                let is = worth(c, settings);
                if c.at >= then {
                    for key in moved_keys(was.as_ref(), &is) {
                        let at = last.entry(key).or_insert(c.at);
                        *at = (*at).max(c.at);
                    }
                }
                was = Some(is);
            }
        }
        let states = |point: i64| states(rows, settings, point, &last);
        Self {
            before: states(then),
            now: states(end),
            last,
        }
    }

    /// The account of `key`, which paid `before` and pays `now`; none when
    /// that is the same. `first` is when it first paid.
    pub(super) fn one(
        &self,
        key: &Key,
        (before, now): (f64, f64),
        users: i64,
        first: Option<i64>,
        then: i64,
    ) -> Option<Moved> {
        if (now - before).abs() <= SAME {
            return None;
        }
        let kind = if before <= SAME {
            if first.is_some_and(|f| f < then) {
                Kind::Back
            } else {
                Kind::New
            }
        } else if now <= SAME {
            Kind::Left
        } else if now > before {
            Kind::More
        } else {
            Kind::Less
        };
        let at = DateTime::<Utc>::from_timestamp_millis(self.last.get(key).copied()?)?;
        let (is, was) = (self.now.get(key), self.before.get(key));
        Some(Moved {
            account: key.1.clone(),
            kind,
            at: at.to_rfc3339_opts(SecondsFormat::Millis, true),
            now,
            before,
            plan: is.and_then(|s| s.plan.clone()),
            plan_before: was.and_then(|s| s.plan.clone()),
            seats: is.and_then(|s| s.seats),
            seats_before: was.and_then(|s| s.seats),
            users,
            active: None,
        })
    }
}

/// Whose amount changed when a subscription went from `was` to `is`: both
/// accounts, or both currencies, when these are not the same.
fn moved_keys(was: Option<&(Key, f64)>, is: &(Key, f64)) -> Vec<Key> {
    let same = was.filter(|w| w.0 == is.0);
    let mut out = Vec::new();
    if (is.1 - same.map_or(0.0, |w| w.1)).abs() > SAME {
        out.push(is.0.clone());
    }
    if let Some((key, _)) = was.filter(|w| w.0 != is.0 && w.1 > SAME) {
        out.push(key.clone());
    }
    out
}

/// The plan and the paid seats just before `point` of the accounts of `of`.
fn states(
    rows: &[SubscriptionChange],
    settings: Option<&RevenueSettings>,
    point: i64,
    of: &BTreeMap<Key, i64>,
) -> BTreeMap<Key, State> {
    let mut out: BTreeMap<Key, State> = BTreeMap::new();
    for sub in rows.chunk_by(|a, b| a.subscription == b.subscription) {
        let n = sub.partition_point(|c| c.at < point);
        let Some(c) = n.checked_sub(1).and_then(|k| sub.get(k)) else {
            continue;
        };
        let (key, _) = worth(c, settings);
        if !of.contains_key(&key) {
            continue;
        }
        let paying = pays(c);
        let state = out.entry(key).or_insert_with(|| State {
            order: (false, i64::MIN),
            ..State::default()
        });
        if (paying, c.at) >= state.order {
            state.order = (paying, c.at);
            state.plan.clone_from(&c.plan);
        }
        if let Some(seats) = c.seats.filter(|_| paying) {
            *state.seats.get_or_insert(0) += seats;
        }
    }
    out
}

impl InCurrency {
    /// Count an account whose amount changed: named from [`MIN_USERS`] known
    /// users on, also when it left.
    pub(super) fn add_moved(&mut self, m: Moved) {
        if m.users < MIN_USERS {
            self.moved_small.accounts += 1;
            self.moved_small.now += m.now;
            self.moved_small.before += m.before;
        } else {
            self.moved.push(m);
        }
    }

    /// The largest changes first, `limit` at most. Sorted on their own: the
    /// accounts that pay the most are not those that moved the most.
    pub(super) fn cut_moved(&mut self, limit: usize) {
        self.moved.sort_by(|a, b| {
            let size = |m: &Moved| (m.now - m.before).abs();
            size(b).total_cmp(&size(a)).then(a.account.cmp(&b.account))
        });
        self.moved_more = self.moved.len().saturating_sub(limit);
        self.moved.truncate(limit);
    }
}

/// Say how many people of each account of `moved` were active in the last 30
/// days, by the rule of the accounts list. One read, of these accounts only.
///
/// # Errors
/// When the events cannot be read: nobody's number is known then.
pub async fn read_active(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    currencies: &mut [InCurrency],
    now: DateTime<Utc>,
) -> Result<()> {
    let mut params = f.params()?;
    // A name too long for a query is left out, and its people not known.
    let mut seen = BTreeSet::new();
    let bound: Vec<(String, String)> = currencies
        .iter()
        .flat_map(|c| &c.moved)
        .map(|m| m.account.as_str())
        .filter(|a| seen.insert(*a))
        .filter_map(|a| Some((a.to_owned(), params.bind(a).ok()?)))
        .take(MAX_READ)
        .collect();
    if bound.is_empty() {
        return Ok(());
    }
    let list: Vec<&str> = bound.iter().map(|b| b.1.as_str()).collect();
    let sql = format!(
        "SELECT account, count(DISTINCT distinct_id) AS n FROM events \
         WHERE {w} AND account IN ({list}) AND {FOLLOWED} AND {INTERACTION} GROUP BY account",
        w = f.clause_at(DAYS, now)?,
        list = list.join(", "),
    );
    let rows = q.with_params(&params).sql(project, &sql).await?.rows;
    let mut active: HashMap<String, i64> = bound.into_iter().map(|b| (b.0, 0)).collect();
    for r in &rows {
        if let Some(a) = text(r, "account") {
            active.insert(a, int(r, "n"));
        }
    }
    for m in currencies.iter_mut().flat_map(|c| &mut c.moved) {
        m.active = active.get(&m.account).copied();
    }
    Ok(())
}
