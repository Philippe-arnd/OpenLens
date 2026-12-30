//! Recurring revenue (#1102, D-251), from the subscriptions the app's
//! server records: per month what was new, resurrected, expanded,
//! contracted and churned, the quick ratio and the net and gross revenue
//! retention; the revenue of each account with its trend; and the features
//! used by the accounts that pay more than before against those that pay
//! less. Counts, sums and ratios only: no test and no judgement (D-200).
//! Definitions in `docs/kpis.md`.
//!
//! Growth accounting (Jonathan Hsu's public talk): what an account paid a
//! month at the start and at the end of a month differ by exactly one
//! movement, so the movements add up to the change.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Datelike, Duration, Months, NaiveDate, NaiveTime, Utc};
use openlens_featuremap::{FeatureMap, RevenueSettings};
use openlens_meta::subscriptions::{PAYING, SubscriptionChange};
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::accounts::MIN_USERS;
use crate::goals::RevenueWeeks;
use crate::{EngineError, Filters, Result, int, source, text};

pub mod moved;

pub use moved::{Kind, Moved, SmallMoved};

/// Months reported, the current one included.
pub const MONTHS: u32 = 12;
/// Days back an account's revenue now is compared with.
pub const CHANGE_DAYS: i64 = 30;
/// Days of feature use read for the accounts that pay more or less, and
/// how far back their revenue is compared.
pub const BEHAVIOUR_DAYS: i64 = 90;
/// Accounts read on each side of that comparison, the largest changes
/// first: a bound on the query.
const MAX_SIDE: usize = 200;
/// Features listed in it.
const MAX_FEATURES: usize = 30;
/// Below this, two amounts are the same (rounding of the conversions).
const SAME: f64 = 1e-6;

/// One month (UTC).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Month {
    /// `YYYY-MM`.
    pub month: String,
    /// Not over yet: counted up to now.
    pub partial: bool,
    /// Recurring revenue a month when it started.
    pub start: f64,
    /// From accounts that never paid before.
    pub new: f64,
    /// From accounts that paid once, had stopped, and pay again.
    pub resurrected: f64,
    /// What accounts already paying pay more.
    pub expansion: f64,
    /// What accounts still paying pay less.
    pub contraction: f64,
    /// What the accounts that stopped paid.
    pub churned: f64,
    /// Recurring revenue a month when it ended (or now): `start` + `new` +
    /// `resurrected` + `expansion` − `contraction` − `churned`.
    pub end: f64,
    /// Accounts paying at the end.
    pub accounts: i64,
    /// (`new` + `resurrected` + `expansion`) ÷ (`contraction` +
    /// `churned`); none when nothing was lost.
    pub quick_ratio: Option<f64>,
    /// What the accounts paying at the start pay at the end ÷ `start`;
    /// none when nobody paid.
    pub net_retention: Option<f64>,
    /// The same without `expansion`: at most 1.
    pub gross_retention: Option<f64>,
}

impl Month {
    /// Count an account that paid `from` at the start and `to` at the end.
    fn add(&mut self, from: f64, to: f64, paid_before: bool) {
        self.start += from;
        self.end += to;
        if to > SAME {
            self.accounts += 1;
        }
        let up = to - from;
        if up.abs() <= SAME {
            return;
        }
        if from <= SAME {
            if paid_before {
                self.resurrected += up;
            } else {
                self.new += up;
            }
        } else if to <= SAME {
            self.churned -= up;
        } else if up > 0.0 {
            self.expansion += up;
        } else {
            self.contraction -= up;
        }
    }

    fn ratios(&mut self) {
        let lost = self.contraction + self.churned;
        let won = self.new + self.resurrected + self.expansion;
        self.quick_ratio = (lost > SAME).then_some(won / lost);
        let paid = self.start > SAME;
        self.net_retention = paid.then_some((self.start + self.expansion - lost) / self.start);
        self.gross_retention = paid.then_some((self.start - lost) / self.start);
    }
}

/// What one account pays.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AccountRevenue {
    /// The account as the app sends it.
    pub account: String,
    /// Its known users (3 at least: smaller accounts are never named).
    pub users: i64,
    /// The plan of the subscription that changed last.
    pub plan: Option<String>,
    /// What it pays a month now.
    pub now: f64,
    /// What it paid a month 30 days ago.
    pub before: f64,
    /// What it paid a month at the end of each month of `months`.
    pub trend: Vec<f64>,
}

/// The accounts with fewer than 3 known users, or none, together.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SmallRevenue {
    /// How many pay now.
    pub accounts: i64,
    /// What they pay a month now.
    pub now: f64,
    /// What they paid a month 30 days ago.
    pub before: f64,
}

/// Recurring revenue in one currency.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct InCurrency {
    /// ISO code.
    pub currency: String,
    /// Recurring revenue a month, now.
    pub now: f64,
    /// Accounts paying now.
    pub accounts: i64,
    /// The last 12 months, oldest first, from the first with a payment.
    pub months: Vec<Month>,
    /// Per account of 3 known users or more, the largest first.
    pub by_account: Vec<AccountRevenue>,
    /// Named accounts beyond the limit asked.
    pub more: usize,
    /// The smaller accounts, together.
    pub small: SmallRevenue,
    /// The accounts of 3 known users or more whose amount changed in 30 days
    /// (#1356), the largest change first.
    pub moved: Vec<Moved>,
    /// Such accounts beyond the limit asked.
    pub moved_more: usize,
    /// The smaller accounts whose amount changed, together.
    pub moved_small: SmallMoved,
}

/// How many of the accounts that pay more, and of those that pay less,
/// used a feature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeatureUse {
    /// The feature's key.
    pub feature: String,
    /// Of the accounts that pay more.
    pub more: i64,
    /// Of the accounts that pay less, or nothing any more.
    pub less: i64,
}

/// The features used by the accounts that pay more than 90 days ago,
/// against those that pay less. Counts of accounts: no name, no test.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Behaviour {
    /// Days of use read, and between the two amounts compared.
    pub days: i64,
    /// Accounts that pay more, whose use was read.
    pub accounts_more: i64,
    /// Accounts that pay less, whose use was read.
    pub accounts_less: i64,
    /// The features either used, the widest gap between the shares first.
    pub features: Vec<FeatureUse>,
}

/// `subscriptions.report`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Recurring {
    /// Environment read.
    pub environment: String,
    /// One entry per currency; one only when the map's rates convert them.
    pub currencies: Vec<InCurrency>,
    /// Whether amounts were converted with the map's fixed rates.
    pub converted: bool,
    /// None when no account pays more or less than 90 days ago.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub behaviour: Option<Behaviour>,
    /// What these accounts use could not be read: `behaviour` is missing, not
    /// empty.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub behaviour_unread: bool,
    /// When the project's first payment was seen (RFC 3339, UTC), by
    /// subscription or by a success event with an amount, in production.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_payment: Option<String>,
    /// Why it is empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// What an account pays a month in one currency, now and 30 days ago
/// (`accounts.list`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Level {
    /// ISO code.
    pub currency: String,
    /// Now.
    pub now: f64,
    /// 30 days ago.
    pub before: f64,
}

/// Whether a change leaves a subscription that pays.
fn pays(c: &SubscriptionChange) -> bool {
    PAYING.contains(&c.status.as_str())
}

/// What a change is worth a month.
fn monthly(c: &SubscriptionChange) -> f64 {
    if pays(c) {
        c.amount / c.months.max(1) as f64
    } else {
        0.0
    }
}

/// (currency shown, account).
type Key = (String, String);

/// What a change is worth a month in the currency shown, and for whom.
fn worth(c: &SubscriptionChange, settings: Option<&RevenueSettings>) -> (Key, f64) {
    let (cur, v) = crate::revenue::shown(settings, Some(c.currency.clone()), monthly(c));
    ((cur, c.account.clone()), v)
}

/// What every account pays a month just before each of `points`
/// (milliseconds).
struct Levels {
    at: BTreeMap<Key, Vec<f64>>,
    /// When each first paid.
    first: BTreeMap<Key, i64>,
}

/// `rows` come by subscription, then oldest first
/// (`openlens_meta::Meta::subscriptions`).
fn levels(
    rows: &[SubscriptionChange],
    settings: Option<&RevenueSettings>,
    points: &[i64],
) -> Levels {
    let worth = |c: &SubscriptionChange| worth(c, settings);
    let mut out = Levels {
        at: BTreeMap::new(),
        first: BTreeMap::new(),
    };
    for sub in rows.chunk_by(|a, b| a.subscription == b.subscription) {
        for (i, p) in points.iter().enumerate() {
            // The state in force: the last change before the point.
            let n = sub.partition_point(|c| c.at < *p);
            let Some(c) = n.checked_sub(1).and_then(|k| sub.get(k)) else {
                continue;
            };
            let (key, v) = worth(c);
            let at = out.at.entry(key).or_insert_with(|| vec![0.0; points.len()]);
            if let Some(slot) = at.get_mut(i) {
                *slot += v;
            }
        }
        for c in sub {
            let (key, v) = worth(c);
            if v > SAME {
                let first = out.first.entry(key).or_insert(c.at);
                *first = (*first).min(c.at);
            }
        }
    }
    out
}

/// Midnight UTC of `d`, in milliseconds.
fn midnight(d: NaiveDate) -> i64 {
    d.and_time(NaiveTime::MIN).and_utc().timestamp_millis()
}

/// The first day of the last [`MONTHS`] months, oldest first.
fn month_starts(now: DateTime<Utc>) -> Vec<NaiveDate> {
    let today = now.date_naive();
    let first = today.with_day(1).unwrap_or(today);
    (0..MONTHS)
        .rev()
        .filter_map(|i| first.checked_sub_months(Months::new(i)))
        .collect()
}

/// The report's numbers per currency (pure). `users` are the known users
/// per account; `limit` caps the accounts named.
#[must_use]
pub fn compute(
    rows: &[SubscriptionChange],
    settings: Option<&RevenueSettings>,
    users: &HashMap<String, i64>,
    now: DateTime<Utc>,
    limit: usize,
) -> Vec<InCurrency> {
    let starts = month_starts(now);
    let n = starts.len();
    let end = now.timestamp_millis() + 1;
    // Each month's start, now, then 30 days ago.
    let mut points: Vec<i64> = starts.iter().map(|d| midnight(*d)).collect();
    points.push(end);
    let then = (now - Duration::days(CHANGE_DAYS)).timestamp_millis();
    points.push(then);
    let all = levels(rows, settings, &points);
    let changes = moved::Changes::of(rows, settings, then, end);

    // The plan of each account's last change.
    let mut plans: HashMap<&str, (i64, Option<&str>)> = HashMap::new();
    for c in rows.iter().filter(|c| c.at < end) {
        let e = plans
            .entry(c.account.as_str())
            .or_insert((c.at, c.plan.as_deref()));
        if c.at >= e.0 {
            *e = (c.at, c.plan.as_deref());
        }
    }

    let mut out: BTreeMap<&str, InCurrency> = BTreeMap::new();
    for (key, at) in &all.at {
        let (currency, account) = key;
        let level = |i: usize| at.get(i).copied().unwrap_or(0.0);
        let cur = out.entry(currency.as_str()).or_insert_with(|| InCurrency {
            currency: currency.clone(),
            months: starts
                .iter()
                .enumerate()
                .map(|(i, d)| Month {
                    month: d.format("%Y-%m").to_string(),
                    partial: i + 1 == n,
                    ..Month::default()
                })
                .collect(),
            ..InCurrency::default()
        });
        let first = all.first.get(key);
        for (i, m) in cur.months.iter_mut().enumerate() {
            let since = points.get(i).copied().unwrap_or(end);
            let paid_before = first.is_some_and(|f| *f < since);
            m.add(level(i), level(i + 1), paid_before);
        }
        let (now, before) = (level(n), level(n + 1));
        cur.now += now;
        cur.accounts += i64::from(now > SAME);
        let known = users.get(account).copied().unwrap_or(0);
        if let Some(m) = changes.one(key, (before, now), known, first.copied(), then) {
            cur.add_moved(m);
        }
        if known < MIN_USERS {
            cur.small.accounts += i64::from(now > SAME);
            cur.small.now += now;
            cur.small.before += before;
        } else if at.iter().any(|v| *v > SAME) {
            cur.by_account.push(AccountRevenue {
                account: account.clone(),
                users: known,
                plan: plans
                    .get(account.as_str())
                    .and_then(|p| p.1)
                    .map(str::to_owned),
                now,
                before,
                trend: at.iter().skip(1).take(n).copied().collect(),
            });
        }
    }
    out.into_values()
        .filter_map(|mut c| {
            // From the first month with a payment.
            let quiet = c
                .months
                .iter()
                .take_while(|m| m.start <= SAME && m.end <= SAME)
                .count();
            if quiet == c.months.len() {
                return None;
            }
            c.months.drain(..quiet);
            for a in &mut c.by_account {
                a.trend.drain(..quiet.min(a.trend.len()));
            }
            c.months.iter_mut().for_each(Month::ratios);
            c.by_account.sort_by(|a, b| {
                b.now
                    .total_cmp(&a.now)
                    .then(b.before.total_cmp(&a.before))
                    .then(a.account.cmp(&b.account))
            });
            c.more = c.by_account.len().saturating_sub(limit);
            c.by_account.truncate(limit);
            c.cut_moved(limit);
            Some(c)
        })
        .collect()
}

/// What each account pays now and paid 30 days ago (pure), for the
/// accounts list.
#[must_use]
pub fn per_account(
    rows: &[SubscriptionChange],
    settings: Option<&RevenueSettings>,
    now: DateTime<Utc>,
) -> BTreeMap<String, Vec<Level>> {
    let points = [
        now.timestamp_millis() + 1,
        (now - Duration::days(CHANGE_DAYS)).timestamp_millis(),
    ];
    let mut out: BTreeMap<String, Vec<Level>> = BTreeMap::new();
    for ((currency, account), at) in levels(rows, settings, &points).at {
        let level = |i: usize| at.get(i).copied().unwrap_or(0.0);
        if level(0) > SAME || level(1) > SAME {
            out.entry(account).or_default().push(Level {
                currency,
                now: level(0),
                before: level(1),
            });
        }
    }
    out
}

/// The seats each account's paying subscriptions hold now (pure): they
/// win over the `seats` of an `identify` (#1103).
#[must_use]
pub fn seats(rows: &[SubscriptionChange], now: DateTime<Utc>) -> BTreeMap<String, i64> {
    let end = now.timestamp_millis();
    let mut out: BTreeMap<String, i64> = BTreeMap::new();
    for sub in rows.chunk_by(|a, b| a.subscription == b.subscription) {
        if let Some(c) = sub.iter().rev().find(|c| c.at <= end)
            && pays(c)
            && let Some(n) = c.seats
        {
            *out.entry(c.account.clone()).or_default() += n;
        }
    }
    out
}

/// Recurring revenue for goals (pure): now and at the end of each of the
/// last 12 weeks, from the first with a subscription, in one currency.
/// Several currencies the map does not convert are refused, as revenue is;
/// one that brought nothing at any of these moments (a trial, an old
/// subscription) is not counted among them.
#[must_use]
pub fn weeks(
    rows: &[SubscriptionChange],
    settings: Option<&RevenueSettings>,
    now: DateTime<Utc>,
) -> RevenueWeeks {
    let end = now.timestamp_millis() + 1;
    let mut out = RevenueWeeks::default();
    let Some(first) = rows.iter().map(|c| c.at).min().filter(|f| *f < end) else {
        return out;
    };
    let today = now.date_naive();
    let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));
    let weeks: Vec<(NaiveDate, i64)> = (0..12)
        .rev()
        .map(|i| monday - Duration::weeks(i))
        .map(|d| (d, midnight(d + Duration::days(7)).min(end)))
        .filter(|(_, p)| first < *p)
        .collect();
    let points: Vec<i64> = weeks.iter().map(|w| w.1).collect();
    let all = levels(rows, settings, &points);
    let currencies: BTreeSet<&str> = all
        .at
        .iter()
        .filter(|(_, at)| at.iter().any(|v| *v > SAME))
        .map(|(k, _)| k.0.as_str())
        .collect();
    if currencies.len() > 1 {
        out.refused = Some(format!(
            "subscriptions come in several currencies ({}) and the feature map's `revenue:` rates do not convert them into one",
            currencies.into_iter().collect::<Vec<_>>().join(", ")
        ));
        return out;
    }
    // Nothing paid at all: 0, in the currency of the subscriptions.
    out.currency = currencies
        .into_iter()
        .next()
        .or_else(|| all.at.keys().next().map(|k| k.0.as_str()))
        .map(str::to_owned);
    out.series = weeks
        .iter()
        .enumerate()
        .map(|(i, (d, _))| {
            let sum: f64 = all.at.values().filter_map(|v| v.get(i)).sum();
            (d.format("%Y-%m-%d").to_string(), sum)
        })
        .collect();
    out.now = out.series.last().map(|x| x.1);
    out
}

/// The accounts that pay more and those that pay less than 90 days ago
/// (pure), the largest changes first. An account that did not pay then is
/// in neither, nor one that moved both ways in two currencies.
fn sides(
    rows: &[SubscriptionChange],
    settings: Option<&RevenueSettings>,
    now: DateTime<Utc>,
) -> (Vec<String>, Vec<String>) {
    let points = [
        now.timestamp_millis() + 1,
        (now - Duration::days(BEHAVIOUR_DAYS)).timestamp_millis(),
    ];
    // Per account, the largest rise, the largest fall, and whether it paid
    // something then, in any currency.
    let mut moved: BTreeMap<String, (f64, f64, bool)> = BTreeMap::new();
    for ((_, account), at) in levels(rows, settings, &points).at {
        let (Some(now), Some(then)) = (at.first(), at.get(1)) else {
            continue;
        };
        let e = moved.entry(account).or_default();
        e.0 = e.0.max(now - then);
        e.1 = e.1.max(then - now);
        e.2 |= *then > SAME;
    }
    let side = |pick: fn(&(f64, f64, bool)) -> Option<f64>| -> Vec<String> {
        let mut v: Vec<(f64, &String)> = moved
            .iter()
            .filter_map(|(a, m)| Some((pick(m)?, a)))
            .collect();
        v.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)));
        v.into_iter().take(MAX_SIDE).map(|x| x.1.clone()).collect()
    };
    (
        side(|m| (m.2 && m.0 > SAME && m.1 <= SAME).then_some(m.0)),
        side(|m| (m.2 && m.1 > SAME && m.0 <= SAME).then_some(m.1)),
    )
}

/// The features the accounts that pay more and those that pay less used in
/// the last 90 days; none when there is no such account.
///
/// # Errors
/// When the events cannot be read.
pub async fn behaviour(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    rows: &[SubscriptionChange],
    now: DateTime<Utc>,
) -> Result<Option<Behaviour>> {
    let settings = map.and_then(|m| m.revenue.as_ref());
    let (more, less) = sides(rows, settings, now);
    if more.is_empty() && less.is_empty() {
        return Ok(None);
    }
    let mut params = f.params()?;
    let mut is_in = |names: &[String]| -> Result<String> {
        if names.is_empty() {
            return Ok("false".to_owned());
        }
        let list = names
            .iter()
            .map(|a| params.bind(a))
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|_| EngineError::InvalidFilter("account"))?;
        Ok(format!("account IN ({})", list.join(", ")))
    };
    let (in_more, in_less) = (is_in(&more)?, is_in(&less)?);
    let sql = format!(
        "SELECT feature, \
                count(DISTINCT CASE WHEN {in_more} THEN account END) AS more, \
                count(DISTINCT CASE WHEN {in_less} THEN account END) AS less \
         FROM {src} WHERE {w} AND feature IS NOT NULL AND ({in_more} OR {in_less}) \
         GROUP BY feature",
        src = source(map),
        w = f.clause_at(BEHAVIOUR_DAYS, now)?,
    );
    let (n_more, n_less) = (more.len(), less.len());
    let mut features: Vec<FeatureUse> = q
        .with_params(&params)
        .sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| {
            Some(FeatureUse {
                feature: text(r, "feature")?,
                more: int(r, "more"),
                less: int(r, "less"),
            })
        })
        .collect();
    let gap = |x: &FeatureUse| {
        let share = |k: i64, of: usize| k as f64 / of.max(1) as f64;
        (share(x.more, n_more) - share(x.less, n_less)).abs()
    };
    features.sort_by(|a, b| {
        gap(b)
            .total_cmp(&gap(a))
            .then((b.more + b.less).cmp(&(a.more + a.less)))
            .then(a.feature.cmp(&b.feature))
    });
    features.truncate(MAX_FEATURES);
    Ok(Some(Behaviour {
        days: BEHAVIOUR_DAYS,
        accounts_more: i64::try_from(n_more).unwrap_or(i64::MAX),
        accounts_less: i64::try_from(n_less).unwrap_or(i64::MAX),
        features,
    }))
}

#[cfg(test)]
mod tests;
