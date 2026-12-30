//! The states of the app's subscriptions (#1102, D-251), as its server
//! records them from its billing webhooks: one row per change. Kept for
//! the life of the project, since a subscription that never changes would
//! otherwise leave with the oldest events. Business data only: an account,
//! a plan, an amount. What is refused is the engine's to say
//! (`openlens_engine::commands::subscriptions`).

use super::*;

/// The table, created next to the main schema. `confirmed` is the last moment
/// at which the same state was said again, if it was.
const SCHEMA: &str = "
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
  confirmed INTEGER,
  PRIMARY KEY (project, environment, subscription, at)
) WITHOUT ROWID;
";

/// The table, with the column added since.
pub(crate) fn migrate(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(SCHEMA)?;
    let has: bool = c
        .prepare("SELECT 1 FROM pragma_table_info('subscriptions') WHERE name = 'confirmed'")?
        .exists([])?;
    if !has {
        c.execute_batch("ALTER TABLE subscriptions ADD COLUMN confirmed INTEGER")?;
    }
    Ok(())
}

/// The states that pay. A late payment is still a subscription; a trial
/// and a pause bring nothing.
pub const PAYING: [&str; 2] = ["active", "past_due"];

/// The environment whose payments are payments: one elsewhere is a test.
pub(crate) const PRODUCTION: &str = "production";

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

/// Store the change `s`, over another one of the same moment.
fn store(
    c: &Connection,
    project: &str,
    environment: &str,
    s: &SubscriptionChange,
) -> rusqlite::Result<usize> {
    c.execute(
        "INSERT OR REPLACE INTO subscriptions
         (project, environment, subscription, at, account, plan, amount, currency, months, status, seats)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            project,
            environment,
            s.subscription,
            s.at,
            s.account,
            s.plan,
            s.amount,
            s.currency,
            s.months,
            s.status,
            s.seats
        ],
    )
}

/// Keep that the state of the stored change `s` was last said again at `at`.
fn confirm(
    c: &Connection,
    project: &str,
    environment: &str,
    s: &SubscriptionChange,
    at: Option<i64>,
) -> rusqlite::Result<usize> {
    c.execute(
        "UPDATE subscriptions SET confirmed = ?5
         WHERE project = ?1 AND environment = ?2 AND subscription = ?3 AND at = ?4",
        params![project, environment, s.subscription, s.at, at],
    )
}

impl Meta {
    /// Record what a subscription became. False when it says what was
    /// already known at that moment: a webhook delivered twice adds
    /// nothing. Two different states at the same moment keep the last.
    ///
    /// A change that arrives late takes its place at its own moment. When the
    /// state before it was said again since, that state is back from then on.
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
                        "SELECT {COLUMNS}, confirmed FROM subscriptions
                         WHERE project = ?1 AND environment = ?2 AND subscription = ?3 AND at <= ?4
                         ORDER BY at DESC LIMIT 1"
                    ),
                    params![project, environment, c.subscription, c.at],
                    |r| Ok((change(r)?, r.get::<_, Option<i64>>(9)?)),
                )
                .optional()?;
            let mut back = None;
            if let Some((mut before, confirmed)) = known {
                let said = confirmed.unwrap_or(before.at);
                if before.same_state(c) {
                    if c.at > said {
                        confirm(&tx, project, environment, &before, Some(c.at))?;
                        tx.commit()?;
                    }
                    return Ok(false);
                }
                if said >= c.at {
                    confirm(&tx, project, environment, &before, None)?;
                }
                if said > c.at {
                    before.at = said;
                    back = Some(before);
                }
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
            for change in std::iter::once(c).chain(&back) {
                store(&tx, project, environment, change)?;
            }
            if environment == PRODUCTION && c.amount > 0.0 && PAYING.contains(&c.status.as_str()) {
                crate::projects::set_first_payment(&tx, project, c.at)?;
            }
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

    /// The renewal of day 20 says again that the subscription is active. The
    /// cancellation of day 15 comes after it.
    #[test]
    fn a_late_change_does_not_undo_what_was_said_after_it() {
        let m = Meta::in_memory().unwrap();
        let as_of = |at: i64, status: &str| SubscriptionChange {
            status: status.into(),
            ..active(at, 49.0)
        };
        let record = |c: SubscriptionChange| m.record_subscription("p", "production", &c).unwrap();
        let kept = || -> Vec<(i64, String)> {
            let all = m.subscriptions("p", "production").unwrap();
            all.into_iter().map(|c| (c.at, c.status)).collect()
        };
        let days = |of: &[(i64, &str)]| -> Vec<(i64, String)> {
            of.iter().map(|(at, s)| (*at, (*s).to_owned())).collect()
        };
        assert!(record(as_of(10, "active")));
        assert!(!record(as_of(20, "active")));
        assert!(!record(as_of(18, "active")), "said before the last time");
        assert_eq!(kept(), days(&[(10, "active")]));
        assert!(record(as_of(15, "canceled")));
        let three = [(10, "active"), (15, "canceled"), (20, "active")];
        assert_eq!(kept(), days(&three));
        // Delivered twice.
        assert!(!record(as_of(15, "canceled")));
        assert_eq!(kept(), days(&three));
        // Day 10 was not said again before day 15.
        assert!(record(as_of(12, "paused")));
        let four = [
            (10, "active"),
            (12, "paused"),
            (15, "canceled"),
            (20, "active"),
        ];
        assert_eq!(kept(), days(&four));
        // Another state at the moment of the last word: it is the last word.
        assert!(!record(as_of(30, "active")));
        assert!(record(as_of(30, "past_due")));
        assert!(record(as_of(25, "paused")));
        let last = &kept()[4..];
        assert_eq!(last, days(&[(25, "paused"), (30, "past_due")]));
    }

    /// The version before writes and reads this table by the names of its
    /// columns, and a store it made gets the new one.
    #[test]
    fn a_store_of_the_version_before_gets_the_column() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA).unwrap();
        c.execute_batch("ALTER TABLE subscriptions DROP COLUMN confirmed")
            .unwrap();
        store(&c, "p", "production", &active(10, 49.0)).unwrap();
        migrate(&c).unwrap();
        migrate(&c).unwrap();
        assert_eq!(
            confirm(&c, "p", "production", &active(10, 49.0), Some(20)).unwrap(),
            1
        );
        store(&c, "p", "production", &active(30, 99.0)).unwrap();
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

    /// The date of the first payment (#1356): the earliest, in production,
    /// and of a subscription that pays.
    #[test]
    fn the_first_payment_of_a_project_is_kept() {
        let m = Meta::in_memory().unwrap();
        let p = m.create_project("shop", None).unwrap().id;
        let first = || m.first_payment(&p).unwrap().map(|d| d.timestamp_millis());
        let trial = SubscriptionChange {
            status: "trialing".into(),
            ..active(5, 49.0)
        };
        m.record_subscription(&p, "production", &trial).unwrap();
        m.record_subscription(&p, "staging", &active(6, 49.0))
            .unwrap();
        assert_eq!(first(), None, "a trial, and a test");
        m.record_subscription(&p, "production", &active(30, 49.0))
            .unwrap();
        assert_eq!(first(), Some(30));
        assert!(!m.saw_payment(&p, 40).unwrap());
        assert!(m.saw_payment(&p, 20).unwrap());
        assert_eq!(first(), Some(20));
        assert_eq!(m.first_payment("other").unwrap(), None);
    }

    /// A store of the version before has payments and no date: the column
    /// takes it from them when it is added.
    #[test]
    fn a_store_with_payments_gets_the_date_of_the_first() {
        let m = Meta::in_memory().unwrap();
        let p = m.create_project("shop", None).unwrap().id;
        let free = m.create_project("free", None).unwrap().id;
        m.record_subscription(&p, "production", &active(10, 0.0))
            .unwrap();
        m.record_subscription(&p, "production", &active(20, 49.0))
            .unwrap();
        m.record_subscription(&p, "production", &active(30, 59.0))
            .unwrap();
        m.with(|c| {
            c.execute_batch("ALTER TABLE projects DROP COLUMN first_payment_at")?;
            crate::projects::migrate_first_payment(c)?;
            Ok(crate::projects::migrate_first_payment(c)?)
        })
        .unwrap();
        let first = m.first_payment(&p).unwrap().unwrap();
        assert_eq!(first.timestamp_millis(), 20);
        assert_eq!(m.first_payment(&free).unwrap(), None);
    }
}
