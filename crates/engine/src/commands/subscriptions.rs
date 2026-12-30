//! Recurring revenue (#1102, D-251). `subscriptions.record`: what a
//! subscription became, sent by the app's server from its billing
//! webhooks with an API token, never by a browser: the project's capture
//! key is public, and a visitor must not write revenue.
//! `subscriptions.report`: the numbers made of them, defined in
//! [`crate::recurring`].
//!
//! No card and no billing detail is ever accepted: the input is a closed
//! list of fields, and a value that looks like an address or a card is
//! refused.

use std::collections::HashMap;

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use openlens_featuremap::FeatureMap;
use openlens_meta::MetaError;
use openlens_meta::subscriptions::SubscriptionChange;
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::goals::{self, Weekly};
use crate::recurring::{self, Recurring};

/// The states of a subscription.
pub const STATUSES: [&str; 5] = ["trialing", "active", "past_due", "paused", "canceled"];
/// What one amount covers, with its months.
pub const INTERVALS: [(&str, i64); 3] = [("month", 1), ("quarter", 3), ("year", 12)];
/// Accounts named by default.
pub const LIMIT: usize = 50;
/// Most accounts one report names.
pub const MAX_LIMIT: usize = 500;
/// Longest account, plan, subscription or environment, in bytes.
const MAX_TEXT: usize = 200;
/// Largest amount believed.
const MAX_AMOUNT: f64 = 1e12;
/// Largest number of seats believed.
const MAX_SEATS: i64 = 10_000_000;

/// The input of `subscriptions.record`: these fields only. Any other one
/// (a card, a billing address, a name) refuses the whole call.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordInput {
    /// Project id (the REST route takes it from the path).
    #[serde(default)]
    pub project: String,
    /// The account that pays, as `identify` names it.
    pub account: String,
    /// The subscription's id in the app's billing; the account when
    /// absent (one subscription per account).
    #[serde(default)]
    pub subscription: Option<String>,
    /// Its plan.
    #[serde(default)]
    pub plan: Option<String>,
    /// What one period costs, seats included, in units of the currency
    /// (49.9 for 49.90 €, not 4990).
    pub amount: f64,
    /// ISO 4217 code (`EUR`).
    pub currency: String,
    /// The period: `month` (when absent), `quarter` or `year`.
    #[serde(default)]
    pub interval: Option<String>,
    /// `trialing`, `active`, `past_due`, `paused` or `canceled`.
    pub status: String,
    /// The seats it pays, when it is sold per seat.
    #[serde(default)]
    pub seats: Option<i64>,
    /// When it became so (RFC 3339); now when absent.
    #[serde(default)]
    pub at: Option<String>,
    /// Environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
}

/// What `subscriptions.record` did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Recorded {
    /// False when it was known already: a webhook delivered twice.
    pub recorded: bool,
    /// From when it holds (RFC 3339, UTC).
    pub at: String,
    /// The environment it counts in.
    pub environment: String,
}

/// A required text: trimmed, bounded, and neither an address nor a card.
fn name(field: &str, v: &str) -> Result<String, String> {
    let v = v.trim();
    if v.is_empty() || v.len() > MAX_TEXT || v.chars().any(char::is_control) {
        return Err(format!("{field} is 1 to {MAX_TEXT} characters"));
    }
    if v.contains('@') {
        return Err(format!(
            "{field} holds an email address: send the app's own id instead"
        ));
    }
    if openlens_event::secrets::mask(v) != v {
        return Err(format!(
            "{field} looks like a card number or a secret: send the app's own id instead"
        ));
    }
    Ok(v.to_owned())
}

/// The change `i` describes at `now`, or why it is refused (pure).
fn change(i: &RecordInput, now: DateTime<Utc>) -> Result<SubscriptionChange, String> {
    let account = name("account", &i.account)?;
    let given = |v: &Option<String>| {
        v.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let subscription = match given(&i.subscription) {
        Some(s) => name("subscription", &s)?,
        None => account.clone(),
    };
    let plan = given(&i.plan).map(|p| name("plan", &p)).transpose()?;
    if !i.amount.is_finite() || !(0.0..=MAX_AMOUNT).contains(&i.amount) {
        return Err("amount is a number from 0, in units of the currency (49.9, not 4990)".into());
    }
    let currency = i.currency.trim().to_ascii_uppercase();
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err("currency is an ISO code of 3 letters, such as EUR".into());
    }
    let interval = given(&i.interval).unwrap_or_else(|| "month".to_owned());
    let months = INTERVALS
        .iter()
        .find(|x| x.0 == interval)
        .map(|x| x.1)
        .ok_or("interval is month, quarter or year")?;
    let status = i.status.trim();
    if !STATUSES.contains(&status) {
        return Err(format!("status is one of {}", STATUSES.join(", ")));
    }
    if i.seats.is_some_and(|n| !(0..=MAX_SEATS).contains(&n)) {
        return Err("seats is a whole number from 0".into());
    }
    let at = match given(&i.at) {
        None => now,
        Some(s) => DateTime::parse_from_rfc3339(&s)
            .map_err(|_| "at is a date and time, such as 2026-05-01T10:00:00Z")?
            .with_timezone(&Utc),
    };
    // A clock a little ahead is fine; a change to come is not one yet.
    if at > now + Duration::minutes(10) || at.timestamp() < 0 {
        return Err("at is when the subscription changed: not in the future".into());
    }
    Ok(SubscriptionChange {
        subscription,
        at: at.timestamp_millis(),
        account,
        plan,
        amount: i.amount,
        currency,
        months,
        status: status.to_owned(),
        seats: i.seats,
    })
}

/// Why a change was not stored: a project that holds all it can is the
/// caller's to know, not a fault of the store.
fn refused(e: MetaError) -> Error {
    match e {
        MetaError::Invalid(why) => Error::Invalid(why.to_owned()),
        e => Error::Storage(e.to_string()),
    }
}

/// `subscriptions.record`: store what a subscription became.
pub struct Record;

impl Command for Record {
    const NAME: &'static str = "subscriptions.record";
    const ACCESS: Access = Access::Write;
    type Input = RecordInput;
    type Output = Recorded;

    async fn run<H: Host>(host: &H, _: &Caller, input: RecordInput) -> Result<Recorded, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let c = change(&input, Utc::now()).map_err(Error::Invalid)?;
        let env = openlens_event::normalize_environment(input.environment.as_deref().unwrap_or(""));
        let env = name("environment", &env).map_err(Error::Invalid)?;
        // Forgotten people stay forgotten (#230), when an account is one: by
        // when it changed, for someone who withdrew (D-301).
        if host
            .meta()
            .is_forgotten_at(&p.id, &c.account, c.at.saturating_mul(1_000))
            .map_err(|e| Error::Storage(e.to_string()))?
        {
            return Err(Error::Invalid(
                "this account was erased: nothing about it is recorded".to_owned(),
            ));
        }
        let recorded = host
            .meta()
            .record_subscription(&p.id, &env, &c)
            .map_err(refused)?;
        let at = DateTime::from_timestamp_millis(c.at)
            .unwrap_or_default()
            .to_rfc3339_opts(SecondsFormat::Millis, true);
        Ok(Recorded {
            recorded,
            at,
            environment: env,
        })
    }
}

/// The input of `subscriptions.report`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReportInput {
    /// Project id.
    pub project: String,
    /// Environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
    /// Accounts named per currency, 1 to 500 (50 when absent).
    #[serde(default)]
    pub limit: Option<usize>,
}

/// `subscriptions.report`: recurring revenue, month by month.
pub struct Report;

impl Command for Report {
    const NAME: &'static str = "subscriptions.report";
    const ACCESS: Access = Access::Read;
    type Input = ReportInput;
    type Output = Recurring;

    async fn run<H: Host>(host: &H, _: &Caller, input: ReportInput) -> Result<Recurring, Error> {
        let limit = input.limit.unwrap_or(LIMIT);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(Error::Invalid(format!(
                "limit must be between 1 and {MAX_LIMIT}"
            )));
        }
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let f = crate::Filters {
            environment: input
                .environment
                .as_deref()
                .map(str::trim)
                .filter(|e| !e.is_empty())
                .unwrap_or(crate::releases::PRODUCTION)
                .to_owned(),
            ..crate::Filters::default()
        };
        let stored = |e: MetaError| Error::Unavailable(e.to_string());
        let rows = host
            .meta()
            .subscriptions(&p.id, &f.environment)
            .map_err(stored)?;
        let first_payment = (host.meta().first_payment(&p.id))
            .map_err(stored)?
            .map(|at| at.to_rfc3339_opts(SecondsFormat::Millis, true));
        if rows.is_empty() {
            return Ok(Recurring {
                first_payment,
                environment: f.environment,
                note: Some(
                    "No subscription yet: the app's server records them from its billing webhooks (docs/agents/wire.md)."
                        .to_owned(),
                ),
                ..Recurring::default()
            });
        }
        let mut users: HashMap<String, i64> = HashMap::new();
        for (account, _, n) in host.meta().account_plans(&p.id).map_err(stored)? {
            *users.entry(account).or_default() += n;
        }
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        let settings = map.as_ref().and_then(|m| m.revenue.as_ref());
        let now = Utc::now();
        let mut currencies = recurring::compute(&rows, settings, &users, now, limit);
        // The amounts come from the store: they stand when the events cannot
        // be read, and what is missing is said.
        let unread = |e: crate::EngineError| match e {
            crate::EngineError::InvalidFilter(_) => Err(Error::Invalid(e.to_string())),
            _ => Ok(()),
        };
        let (mut behaviour, mut behaviour_unread) = (None, false);
        match recurring::behaviour(host.query(), &p.id, map.as_ref(), &f, &rows, now).await {
            Ok(b) => behaviour = b,
            Err(e) => {
                unread(e)?;
                behaviour_unread = true;
            }
        }
        if let Err(e) =
            recurring::moved::read_active(host.query(), &p.id, &f, &mut currencies, now).await
        {
            unread(e)?;
        }
        let converted = settings.is_some_and(|s| {
            rows.iter()
                .any(|c| c.currency != s.currency && s.rates.contains_key(&c.currency))
        });
        Ok(Recurring {
            note: currencies
                .is_empty()
                .then(|| "No subscription has paid yet.".to_owned()),
            environment: f.environment,
            currencies,
            converted,
            behaviour,
            behaviour_unread,
            first_payment,
        })
    }
}

/// [`goals::weekly`] with recurring revenue: what goals and tickets read.
///
/// # Errors
/// [`Error::Unavailable`] when the weeks cannot be read: that is not a week
/// without use.
pub(crate) async fn weekly<H: Host>(
    host: &H,
    project: &str,
    map: Option<&FeatureMap>,
    f: &crate::Filters,
) -> Result<Weekly, Error> {
    // As patient as the board they are read with (D-267).
    let w = goals::weekly(&host.query().patient(), project, map, f)
        .await
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    Ok(with_recurring(host, project, map, f, w))
}

/// `w` with the recurring revenue of `project`, for a caller that must say
/// when the rest could not be read (a finding keeps nothing then).
pub(crate) fn with_recurring<H: Host>(
    host: &H,
    project: &str,
    map: Option<&FeatureMap>,
    f: &crate::Filters,
    mut w: Weekly,
) -> Weekly {
    match host.meta().subscriptions(project, &f.environment) {
        Ok(rows) => {
            let settings = map.and_then(|m| m.revenue.as_ref());
            w.recurring = recurring::weeks(&rows, settings, Utc::now());
        }
        Err(e) => w.recurring.refused = Some(format!("the subscriptions could not be read: {e}")),
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_project_is_the_callers_to_know() {
        let full = refused(MetaError::Invalid("this project is full"));
        assert_eq!(full, Error::Invalid("this project is full".into()));
        assert!(matches!(refused(MetaError::Poisoned), Error::Storage(_)));
    }

    fn input() -> RecordInput {
        RecordInput {
            account: "acme".into(),
            amount: 588.0,
            currency: "eur".into(),
            interval: Some("year".into()),
            status: "active".into(),
            ..RecordInput::default()
        }
    }

    #[test]
    fn a_change_is_cleaned_and_dated() {
        let now = Utc::now();
        let c = change(&input(), now).unwrap();
        assert_eq!((c.months, c.currency.as_str()), (12, "EUR"));
        // One subscription per account unless it names one.
        assert_eq!(c.subscription, "acme");
        assert_eq!(c.at, now.timestamp_millis());
    }

    #[test]
    fn what_is_no_business_data_is_refused() {
        let now = Utc::now();
        let refused = |i: RecordInput| change(&i, now).unwrap_err();
        let address = format!("bob{}corp.example", '@');
        for i in [
            RecordInput {
                account: address.clone(),
                ..input()
            },
            RecordInput {
                plan: Some(address.clone()),
                ..input()
            },
            RecordInput {
                subscription: Some(address),
                ..input()
            },
        ] {
            assert!(refused(i).contains("email address"));
        }
        // A test card number of the payment industry.
        let card = RecordInput {
            plan: Some("4242".repeat(4)),
            ..input()
        };
        assert!(refused(card).contains("card number"));
        for i in [
            RecordInput {
                account: " ".into(),
                ..input()
            },
            RecordInput {
                amount: -1.0,
                ..input()
            },
            RecordInput {
                amount: f64::NAN,
                ..input()
            },
            RecordInput {
                currency: "euros".into(),
                ..input()
            },
            RecordInput {
                interval: Some("day".into()),
                ..input()
            },
            RecordInput {
                status: "unpaid".into(),
                ..input()
            },
            RecordInput {
                seats: Some(-1),
                ..input()
            },
            RecordInput {
                at: Some("yesterday".into()),
                ..input()
            },
            RecordInput {
                at: Some((now + Duration::days(2)).to_rfc3339()),
                ..input()
            },
        ] {
            refused(i);
        }
        // A field that is not on the list refuses the call.
        let json = serde_json::json!({"account": "acme", "amount": 1, "currency": "EUR",
            "status": "active", "card": {"last4": "4242"}});
        let err = serde_json::from_value::<RecordInput>(json).unwrap_err();
        assert!(err.to_string().contains("card"), "{err}");
    }
}
