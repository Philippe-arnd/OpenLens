//! Teams that grow (#1103, D-250): who brings whom into an account, the
//! seats it uses against the seats it pays, and how far its members got.
//!
//! Read from two events the app sends, `invite_sent` and
//! `invite_accepted` (linked by an opaque `invite_id`, never the
//! invitee's address: `openlens_event::invite`), and from the `seats` of
//! an `identify`. An app that sends none of them sees nothing new.
//! Counts, shares and days only: no judgement (D-200). `accounts.list`
//! carries them, per account of 3 known users or more.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use openlens_event::invite;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::accounts::{Accounts, DAYS};
use crate::{Filters, Result, USER, before, int, lit, text};

/// Days read back to link an acceptance to its invitation, and to find
/// the last `seats` an app sent.
const LINK_DAYS: i64 = 90;
/// Largest number of seats believed.
const MAX_SEATS: i64 = 10_000_000;

/// The invitations of an account, or of the whole app.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Invitations {
    /// Sent in the last 30 days.
    pub sent: i64,
    /// Accepted in the last 30 days, whenever they were sent.
    pub accepted: i64,
    /// Of those sent in the last 30 days with an `invite_id`, accepted
    /// since; none when none carried an id, since nothing links the two.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accepted_of_sent: Option<i64>,
}

impl Invitations {
    fn add(&mut self, o: Self) {
        self.sent += o.sent;
        self.accepted += o.accepted;
        self.accepted_of_sent = match (self.accepted_of_sent, o.accepted_of_sent) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
        };
    }
}

/// The seats of an account.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Seats {
    /// Its known users.
    pub used: i64,
    /// The seats it pays, as the app sent them last.
    pub paid: i64,
}

/// How an account grows as a team.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Team {
    /// Its invitations; none in the last 90 days leaves it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitations: Option<Invitations>,
    /// Its seats, when the app sends them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seats: Option<Seats>,
    /// Its members who reached a success event of the feature map in the
    /// last 30 days; none when the map declares none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reached_success: Option<i64>,
    /// `reached_success` over its known users.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reached_success_share: Option<f64>,
    /// Days between the signup of its first member and of its third
    /// ([`crate::accounts::MIN_USERS`]); none when fewer are identified.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days_to_three_members: Option<f64>,
}

/// What the stores say about every account's growth.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Growth {
    /// Invitations per account; the empty key holds those without one.
    pub invitations: BTreeMap<String, Invitations>,
    /// Paid seats per account.
    pub seats: BTreeMap<String, i64>,
    /// Members who reached a success event; none without one in the map.
    pub reached: Option<BTreeMap<String, i64>>,
    /// Seconds from the first member's signup to the third's.
    pub grew: BTreeMap<String, i64>,
}

impl Growth {
    /// Whether the app sends anything about teams.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.invitations.is_empty() && self.seats.is_empty()
    }

    /// The team numbers of an account with `users` known users.
    fn of(&self, account: &str, users: i64) -> Team {
        let reached = self
            .reached
            .as_ref()
            .map(|r| r.get(account).copied().unwrap_or(0).min(users));
        Team {
            invitations: self.invitations.get(account).copied(),
            seats: self
                .seats
                .get(account)
                .map(|&paid| Seats { used: users, paid }),
            reached_success: reached,
            reached_success_share: reached
                .filter(|_| users > 0)
                .map(|n| n as f64 / users as f64),
            days_to_three_members: self.grew.get(account).map(|&s| s as f64 / 86_400.0),
        }
    }

    /// Put the numbers on the listed accounts, and the app's invitations
    /// (small accounts included) on the list; nothing when the app sends
    /// nothing about teams.
    pub fn onto(&self, list: &mut Accounts) {
        if self.is_empty() {
            return;
        }
        for a in &mut list.accounts {
            a.team = Some(self.of(&a.account, a.users));
        }
        if !self.invitations.is_empty() {
            let mut all = Invitations::default();
            for i in self.invitations.values() {
                all.add(*i);
            }
            list.invitations = Some(all);
        }
    }
}

/// Read [`Growth`] in `f`'s environment, with the seats the app's
/// subscriptions pay (`paid`, #1102: they win over those of an
/// `identify`), without the time to three
/// members, which the metadata store holds
/// (`openlens_meta::Meta::account_growth`).
///
/// # Errors
/// When the events cannot be read.
pub async fn read(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    paid: BTreeMap<String, i64>,
    now: DateTime<Utc>,
) -> Result<Growth> {
    let q = &q.with_params(&f.params()?);
    let w90 = f.clause_at(LINK_DAYS, now)?;
    let since = before(now, DAYS * 86_400);
    // One row per invitation, then per account: the one it was sent from,
    // else the one that accepted it.
    let invites = format!(
        "SELECT account, sum(CASE WHEN sent >= {since} THEN 1 ELSE 0 END) AS sent, \
                sum(CASE WHEN accepted >= {since} THEN 1 ELSE 0 END) AS accepted, \
                sum(CASE WHEN sent >= {since} AND linked = 1 THEN 1 ELSE 0 END) AS linked, \
                sum(CASE WHEN sent >= {since} AND linked = 1 AND accepted IS NOT NULL THEN 1 ELSE 0 END) AS accepted_of_sent \
         FROM (SELECT coalesce(invite, uuid) AS id, \
                      coalesce(max(CASE WHEN event = '{SENT}' THEN account END), max(account), '') AS account, \
                      min(CASE WHEN event = '{SENT}' THEN timestamp END) AS sent, \
                      min(CASE WHEN event = '{ACCEPTED}' THEN timestamp END) AS accepted, \
                      max(CASE WHEN invite IS NULL THEN 0 ELSE 1 END) AS linked \
               FROM (SELECT uuid, event, account, timestamp, json_get_str(properties, '{ID}') AS invite \
                     FROM events WHERE {w90} AND event IN ('{SENT}', '{ACCEPTED}')) e \
               GROUP BY coalesce(invite, uuid)) i \
         GROUP BY account",
        SENT = invite::SENT,
        ACCEPTED = invite::ACCEPTED,
        ID = invite::ID,
    );
    let seats = format!(
        "SELECT account, last_value(seats ORDER BY timestamp) AS seats \
         FROM (SELECT account, timestamp, TRY_CAST(json_get_str(properties, '$seats') AS BIGINT) AS seats \
               FROM events WHERE {w90} AND event = '$identify' AND account IS NOT NULL AND account <> '' \
               AND strpos(properties, '\"$seats\"') > 0) s \
         WHERE seats IS NOT NULL GROUP BY account"
    );
    let (invites, seats) = futures::try_join!(q.sql(project, &invites), q.sql(project, &seats))?;
    let mut out = Growth {
        invitations: invites
            .rows
            .iter()
            .map(|r| {
                (
                    text(r, "account").unwrap_or_default(),
                    Invitations {
                        sent: int(r, "sent"),
                        accepted: int(r, "accepted"),
                        accepted_of_sent: (int(r, "linked") > 0)
                            .then_some(int(r, "accepted_of_sent")),
                    },
                )
            })
            .collect(),
        seats: seats
            .rows
            .iter()
            .filter_map(|r| {
                let n = int(r, "seats");
                (0..=MAX_SEATS)
                    .contains(&n)
                    .then_some((text(r, "account")?, n))
            })
            .collect(),
        ..Growth::default()
    };
    out.seats.extend(paid);
    // The success events are read only for an app that sends team data.
    let successes = map
        .map(|m| {
            m.features
                .iter()
                .filter_map(|x| x.success.as_deref())
                .map(lit)
                .collect::<Result<Vec<_>>>()
        })
        .transpose()?
        .unwrap_or_default();
    if !out.is_empty() && !successes.is_empty() {
        let reached = format!(
            "SELECT account, count(DISTINCT distinct_id) AS n FROM events \
             WHERE {w30} AND account IS NOT NULL AND account <> '' AND {USER} \
             AND event IN ({list}) GROUP BY account",
            w30 = f.clause_at(DAYS, now)?,
            list = successes.join(", "),
        );
        out.reached = Some(
            q.sql(project, &reached)
                .await?
                .rows
                .iter()
                .filter_map(|r| Some((text(r, "account")?, int(r, "n"))))
                .collect(),
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{Activity, assemble};

    #[test]
    fn an_app_that_sends_nothing_about_teams_sees_nothing_new() {
        let known = vec![("acme".to_owned(), None, 4)];
        let today = chrono::NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let (accounts, small) = assemble(&known, &BTreeMap::<String, Activity>::new(), today);
        let mut list = Accounts {
            accounts,
            small,
            ..Accounts::default()
        };
        // Signup dates and success events alone are no team data.
        let g = Growth {
            reached: Some(BTreeMap::from([("acme".to_owned(), 2)])),
            grew: BTreeMap::from([("acme".to_owned(), 86_400)]),
            ..Growth::default()
        };
        g.onto(&mut list);
        let json = serde_json::to_value(&list).unwrap();
        assert!(json.get("invitations").is_none(), "{json}");
        assert!(json["accounts"][0].get("team").is_none(), "{json}");
        // Paid seats are: every number then shows.
        let g = Growth {
            seats: BTreeMap::from([("acme".to_owned(), 10)]),
            ..g
        };
        g.onto(&mut list);
        let team = list.accounts[0].team.as_ref().unwrap();
        assert_eq!(team.seats, Some(Seats { used: 4, paid: 10 }));
        assert_eq!(team.reached_success_share, Some(0.5));
        assert_eq!(team.days_to_three_members, Some(1.0));
        assert!(list.invitations.is_none());
    }
}
