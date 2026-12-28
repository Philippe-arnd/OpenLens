//! The states of the app's subscriptions (#1102, D-251), as its server
//! records them from its billing webhooks: one row per change. Kept for
//! the life of the project, since a subscription that never changes would
//! otherwise leave with the oldest events. Business data only: an account,
//! a plan, an amount. What is refused is the engine's to say
//! (`openlens_engine::commands::subscriptions`).

use super::*;

/// The table, created next to the main schema.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS subscriptions (
  project TEXT NOT NULL,
  environment TEXT NOT NULL,
  subscription TEXT NOT NULL,
  at INTEGER NOT NULL,
  account TEXT NOT NULL,
  plan TEXT,
  amount REAL NOT NULL,
  currency TEXT NOT NULL,
  months INTEGER NOT NULL,
  status TEXT NOT NULL,
  seats INTEGER,
  PRIMARY KEY (project, environment, subscription, at)
) WITHOUT ROWID;
";

/// Changes kept per project: a protection of the store, far above what a
/// few changes per account and month reach.
pub const MAX_CHANGES: i64 = 200_000;

/// What a subscription became at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct SubscriptionChange {
    /// The subscription's id, in the app's billing.
    pub subscription: String,
    /// When (milliseconds since the Unix epoch).
    pub at: i64,
    /// The account that pays, as `identify` names it.
    pub account: String,
    /// Its plan.
    pub plan: Option<String>,
    /// What one period costs, in units of the currency (49.9, not 4990).
    pub amount: f64,
    /// ISO 4217 code, upper case.
    pub currency: String,
    /// Months in one period (1, 3 or 12).
    pub months: i64,
    /// `trialing`, `active`, `past_due`, `paused` or `canceled`.
    pub status: String,
    /// The seats it pays, when it is sold per seat.
    pub seats: Option<i64>,
}

impl SubscriptionChange {
    /// Whether nothing but the moment differs.
    fn same_state(&self, o: &Self) -> bool {
        self.account == o.account
            && self.plan == o.plan
            && self.amount == o.amount
            && self.currency == o.currency
            && self.months == o.months
            && self.status == o.status
            && self.seats == o.seats
    }
}

const COLUMNS: &str = "subscription, at, account, plan, amount, currency, months, status, seats";

fn change(r: &rusqlite::Row<'_>) -> rusqlite::Result<SubscriptionChange> {
    Ok(SubscriptionChange {
        subscription: r.get(0)?,
        at: r.get(1)?,
        account: r.get(2)?,
        plan: r.get(3)?,
        amount: r.get(4)?,
        currency: r.get(5)?,
        months: r.get(6)?,
        status: r.get(7)?,
        seats: r.get(8)?,
    })
}

impl Meta {
    /// Record what a subscription became. False when it says what was
    /// already known at that moment: a webhook delivered twice adds
    /// nothing. Two different states at the same moment keep the last.
    ///
    /// # Errors
    /// Past [`MAX_CHANGES`] in the project, or when the store fails.
    pub fn record_subscription(
        &self,
        project: &str,
        environment: &str,
        c: &SubscriptionChange,
    ) -> Result<bool> {
        self.with(|conn| {
            let tx = conn.unchecked_transaction()?;
            let known = tx
                .query_row(
                    &format!(
                        "SELECT {COLUMNS} FROM subscriptions
                         WHERE project = ?1 AND environment = ?2 AND subscription = ?3 AND at <= ?4
                         ORDER BY at DESC LIMIT 1"
                    ),
                    params![project, environment, c.subscription, c.at],
                    change,
                )
                .optional()?;
            if known.is_some_and(|k| k.same_state(c)) {
                return Ok(false);
            }
            let n: i64 = tx.query_row(
                "SELECT count(*) FROM subscriptions WHERE project = ?1",
                [project],
                |r| r.get(0),
            )?;
            if n >= MAX_CHANGES {
                return Err(MetaError::Invalid(
                    "this project holds the most subscription changes it can (200,000)",
                ));
            }
            tx.execute(
                "INSERT OR REPLACE INTO subscriptions
                 (project, environment, subscription, at, account, plan, amount, currency, months, status, seats)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    project,
                    environment,
                    c.subscription,
                    c.at,
                    c.account,
                    c.plan,
                    c.amount,
                    c.currency,
                    c.months,
                    c.status,
                    c.seats
                ],
            )?;
            tx.commit()?;
            Ok(true)
        })
    }

    /// Every change recorded for one account, whatever the environment: what
    /// an export of a person holds when their id is an account (#1102).
    ///
    /// # Errors
    /// When the store fails.
    pub fn account_subscriptions(
        &self,
        project: &str,
        account: &str,
    ) -> Result<Vec<SubscriptionChange>> {
        self.read(|c| {
            let mut st = c.prepare(&format!(
                "SELECT {COLUMNS} FROM subscriptions
                 WHERE project = ?1 AND account = ?2 ORDER BY subscription, at"
            ))?;
            let rows = st.query_map(params![project, account], change)?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Every change of `project`'s subscriptions in `environment`, by
    /// subscription, then oldest first.
    pub fn subscriptions(
        &self,
        project: &str,
        environment: &str,
    ) -> Result<Vec<SubscriptionChange>> {
        self.read(|c| {
            let mut st = c.prepare(&format!(
                "SELECT {COLUMNS} FROM subscriptions
                 WHERE project = ?1 AND environment = ?2 ORDER BY subscription, at"
            ))?;
            let rows = st.query_map(params![project, environment], change)?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn active(at: i64, amount: f64) -> SubscriptionChange {
        SubscriptionChange {
            subscription: "s1".into(),
            at,
            account: "acme".into(),
            plan: Some("pro".into()),
            amount,
            currency: "EUR".into(),
            months: 1,
            status: "active".into(),
            seats: None,
        }
    }

    #[test]
    fn a_replayed_change_adds_nothing_and_a_late_one_takes_its_place() {
        let m = Meta::in_memory().unwrap();
        assert!(
            m.record_subscription("p", "production", &active(10, 49.0))
                .unwrap()
        );
        assert!(
            m.record_subscription("p", "production", &active(30, 99.0))
                .unwrap()
        );
        // The same webhook again, and one that says what was known then.
        assert!(
            !m.record_subscription("p", "production", &active(10, 49.0))
                .unwrap()
        );
        assert!(
            !m.record_subscription("p", "production", &active(20, 49.0))
                .unwrap()
        );
        // One that arrives late is placed at its own moment.
        assert!(
            m.record_subscription("p", "production", &active(25, 59.0))
                .unwrap()
        );
        let got: Vec<(i64, f64)> = m
            .subscriptions("p", "production")
            .unwrap()
            .iter()
            .map(|c| (c.at, c.amount))
            .collect();
        assert_eq!(got, [(10, 49.0), (25, 59.0), (30, 99.0)]);
        assert!(m.subscriptions("p", "staging").unwrap().is_empty());
        assert!(m.subscriptions("other", "production").unwrap().is_empty());
    }

    /// An app whose account is a person: erasing them erases it too.
    #[test]
    fn a_forgotten_persons_own_subscription_goes_with_them() {
        let m = Meta::in_memory().unwrap();
        m.record_subscription("p", "production", &active(10, 49.0))
            .unwrap();
        m.forget("p", &["someone".to_owned()]).unwrap();
        assert_eq!(m.subscriptions("p", "production").unwrap().len(), 1);
        m.forget("p", &["acme".to_owned()]).unwrap();
        assert!(m.subscriptions("p", "production").unwrap().is_empty());
    }
}
