//! The *Active accounts* tile of the board (#1060, D-216): the account
//! numbers, read with the board in the background job that computes it
//! (D-072), never per page view.

use serde::Serialize;

use crate::accounts::Accounts;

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
