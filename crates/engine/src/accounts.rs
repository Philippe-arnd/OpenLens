//! Account health (#719, D-117), when the app sends `account`
//! (`identify(id, { account })`): per account over the last 30 days, its
//! known users, the active ones and their share, how that share moved,
//! the weekly return of its users, the users it lost, its plan and its
//! last activity. No state (D-216): the caller sorts by a column and
//! filters by idle time or drop. Accounts with fewer than 3 known users are counted together
//! as small accounts, never named. How its people feel (#1120) shows only
//! once 3 different people in it answered the mood check. For an internal
//! tool an account reads as a team; the code says account. Definitions in
//! `docs/kpis.md`.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, Utc};
use openlens_query::QueryEngine;
use serde::{Deserialize, Serialize};

use crate::population::FOLLOWED;
use crate::ranges::{Range, at_least, at_most, change};
use crate::{Filters, INTERACTION, Result, before, int, text};

/// Days of the period; the 30 before it are the comparison.
pub const DAYS: i64 = 30;
/// Known users an account needs to be listed by name; fewer are counted
/// with the small accounts (privacy and noise).
pub const MIN_USERS: i64 = 3;

/// What the list is sorted by: a column, each in the one order that is of
/// use when read from the top.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// Known users, most first.
    #[default]
    Users,
    /// Share of active users, lowest first.
    Active,
    /// Change of that share, the largest fall first.
    Change,
    /// Share of users lost, highest first.
    Churned,
    /// Last activity, longest ago first.
    LastActive,
    /// Name, A to Z.
    Name,
}

impl Sort {
    /// Every column, as a request names it.
    pub const NAMES: [&'static str; 6] = [
        "users",
        "active",
        "change",
        "churned",
        "last_active",
        "name",
    ];

    /// The column a request names.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "users" => Some(Self::Users),
            "active" => Some(Self::Active),
            "change" => Some(Self::Change),
            "churned" => Some(Self::Churned),
            "last_active" => Some(Self::LastActive),
            "name" => Some(Self::Name),
            _ => None,
        }
    }
}

/// What the caller keeps: an account must pass every limit given.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Keep {
    /// Without any activity for this many days or more. An account with
    /// nothing in the 60 days read passes.
    #[serde(default)]
    pub idle_days: Option<i64>,
    /// Its share of active users fell by this many points or more (0 to
    /// 100) against the 30 days before.
    #[serde(default)]
    pub min_drop: Option<f64>,
}

impl Keep {
    /// Refuse a limit nothing can meet.
    ///
    /// # Errors
    /// What to fix, in words.
    pub fn check(&self) -> std::result::Result<(), String> {
        if self.idle_days.is_some_and(|d| !(0..=2 * DAYS).contains(&d)) {
            return Err(format!("idle_days must be between 0 and {}", 2 * DAYS));
        }
        if self.min_drop.is_some_and(|d| !(0.0..=100.0).contains(&d)) {
            return Err("min_drop must be between 0 and 100 points".into());
        }
        Ok(())
    }

    /// `a` passes every limit given.
    #[must_use]
    pub fn keeps(&self, a: &AccountHealth) -> bool {
        self.idle_days
            .is_none_or(|d| a.idle_days.is_none_or(|x| x >= d))
            && self.min_drop.is_none_or(|d| -a.change * 100.0 >= d - 1e-9)
    }
}

/// Sort `list` by a column; ties go to the most users, then by name. A
/// rate is read at the careful end of its 95% range (#1097, D-240), so a
/// few people do not lead a list.
pub fn sort(list: &mut [AccountHealth], by: Sort) {
    list.sort_by(|x, y| {
        match by {
            Sort::Users => std::cmp::Ordering::Equal,
            Sort::Active => at_most(x.active, x.users).total_cmp(&at_most(y.active, y.users)),
            Sort::Change => y.sure_fall().total_cmp(&x.sure_fall()),
            Sort::Churned => at_least(y.churned, y.users).total_cmp(&at_least(x.churned, x.users)),
            // Nothing in the 60 days read: the longest of all.
            Sort::LastActive => y
                .idle_days
                .unwrap_or(i64::MAX)
                .cmp(&x.idle_days.unwrap_or(i64::MAX)),
            Sort::Name => x.account.cmp(&y.account),
        }
        .then_with(|| y.users.cmp(&x.users))
        .then_with(|| x.account.cmp(&y.account))
    });
}

/// One account.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AccountHealth {
    /// The account as the app sends it.
    pub account: String,
    /// Its known users: identified with this account, the team's own left
    /// out, or seen with it in the last 60 days when that is more.
    pub users: i64,
    /// Of them, active (an interaction) in the last 30 days.
    pub active: i64,
    /// `active` over `users`.
    pub active_share: f64,
    /// Its 95% range (#1097, D-240), as the other `*_range` below.
    pub active_share_range: Option<Range>,
    /// The same share over the 30 days before.
    pub previous_share: f64,
    /// Its 95% range.
    pub previous_share_range: Option<Range>,
    /// `active_share` less `previous_share`, −1 to 1: a fall is negative.
    pub change: f64,
    /// Of its users active 8 to 14 days ago, the share active again in the
    /// last 7 days; none when nobody was.
    pub retention: Option<f64>,
    /// Its 95% range.
    pub retention_range: Option<Range>,
    /// Users active in the 30 days before and not in the last 30.
    pub churned: i64,
    /// `churned` over `users`.
    pub churned_share: f64,
    /// Its 95% range.
    pub churned_share_range: Option<Range>,
    /// The plan most of its users have now; none when none has one.
    pub plan: Option<String>,
    /// Its last interaction (UTC day), within the 60 days read.
    pub last_active: Option<String>,
    /// Whole days since then; none when nothing was seen in those 60 days.
    pub idle_days: Option<i64>,
    /// How its people feel (#1120): the mood check's answers of the last
    /// [`DAYS`] days, only when at least
    /// [`crate::mood_score::MIN_PEOPLE`] different people in it answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mood: Option<crate::mood_score::GroupMood>,
    /// How it grows as a team (#1103), when the app sends invitations or
    /// seats.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub team: Option<crate::teams::Team>,
    /// What it pays a month now and paid 30 days ago (#1102), when the
    /// app's server records its subscriptions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recurring: Vec<crate::recurring::Level>,
}

impl AccountHealth {
    /// The fall of its active share that its size supports: the careful
    /// end of the change's 95% range (#1097, D-240). A list by fall is
    /// ordered on it, so three people who left do not come before half of
    /// a large account.
    #[must_use]
    pub fn sure_fall(&self) -> f64 {
        let before = (self.previous_share * self.users as f64).round() as i64;
        change((before, self.users), (self.active, self.users)).map_or(0.0, |r| -r.high)
    }
}

/// The accounts with fewer than [`MIN_USERS`] known users, together.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SmallAccounts {
    /// How many.
    pub accounts: i64,
    /// Their known users.
    pub users: i64,
    /// Of them, active in the last 30 days.
    pub active: i64,
}

/// Account health of a project.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Accounts {
    /// Environment read.
    pub environment: String,
    /// Days of the period.
    pub days: i64,
    /// The column `accounts` is sorted by.
    pub sort: Sort,
    /// The accounts, after the filters and the limit.
    pub accounts: Vec<AccountHealth>,
    /// Accounts with [`MIN_USERS`] known users or more, before the
    /// filters and the limit.
    pub listed: usize,
    /// Of them, with a user active in the period.
    pub active: usize,
    /// Of `listed`, those the filters keep, before the limit.
    pub matched: usize,
    /// The small accounts, counted together.
    pub small: SmallAccounts,
    /// The invitations of the whole app (#1103), those of small accounts
    /// and without an account included, when it sends them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitations: Option<crate::teams::Invitations>,
    /// More accounts than one read returns: the list is partial.
    pub truncated: bool,
    /// Known accounts left out of everything here, because the read was cut
    /// before them: what their people did is not known.
    pub unread: usize,
    /// How their people feel could not be read, or not for every account:
    /// one without `mood` may have some.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mood_unread: bool,
    /// Why the list is empty, when it is.
    pub note: Option<String>,
}

/// What the events say about one account over the last 60 days.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Activity {
    /// Its people seen in the 60 days.
    pub seen: i64,
    /// Active in the last 30 days.
    pub active: i64,
    /// Active in the 30 days before.
    pub before: i64,
    /// Active before and not since.
    pub churned: i64,
    /// Active 8 to 14 days ago.
    pub week_before: i64,
    /// Of them, active again in the last 7 days.
    pub returned: i64,
    /// Last interaction (UTC day).
    pub last: Option<String>,
}

/// The known users of an account per plan: `(account, plan, users)`.
pub type Known = (String, Option<String>, i64);

/// The `known` accounts whose `activity` is known, and how many are not:
/// when the read was `cut`, an account that is not in it may be active, and
/// must not pass for one that nobody uses.
#[must_use]
pub fn readable(
    known: Vec<Known>,
    activity: &BTreeMap<String, Activity>,
    cut: bool,
) -> (Vec<Known>, usize) {
    if !cut {
        return (known, 0);
    }
    let (kept, left): (Vec<Known>, Vec<Known>) =
        known.into_iter().partition(|k| activity.contains_key(&k.0));
    let left: std::collections::BTreeSet<String> = left.into_iter().map(|k| k.0).collect();
    (kept, left.len())
}

/// An account's known users: the total, and how many per plan.
type KnownUsers<'a> = (i64, Vec<(Option<&'a str>, i64)>);

/// The accounts from the known users per plan (`(account, plan, users)`,
/// from the people table) and the activity per account at `today`, sorted
/// by [`Sort::Users`].
#[must_use]
pub fn assemble(
    known: &[Known],
    activity: &BTreeMap<String, Activity>,
    today: NaiveDate,
) -> (Vec<AccountHealth>, SmallAccounts) {
    let mut people: BTreeMap<&str, KnownUsers<'_>> = BTreeMap::new();
    for (account, plan, n) in known {
        let e = people.entry(account.as_str()).or_default();
        e.0 += n;
        e.1.push((plan.as_deref(), *n));
    }
    for account in activity.keys() {
        people.entry(account.as_str()).or_default();
    }
    let none = Activity::default();
    let mut out = Vec::new();
    let mut small = SmallAccounts::default();
    for (account, (known_users, plans)) in people {
        let a = activity.get(account).unwrap_or(&none);
        let users = known_users.max(a.seen);
        if users <= 0 {
            continue;
        }
        let active = a.active.min(users);
        if users < MIN_USERS {
            small.accounts += 1;
            small.users += users;
            small.active += active;
            continue;
        }
        // The plan most of its users have; ties go to the first by name.
        let plan = plans
            .iter()
            .filter_map(|(p, n)| p.map(|p| (p, *n)))
            .fold(None::<(&str, i64)>, |best, (p, n)| match best {
                Some((bp, bn)) if bn > n || (bn == n && bp <= p) => Some((bp, bn)),
                _ => Some((p, n)),
            })
            .map(|(p, _)| p.to_owned());
        let share = |n: i64| n.min(users) as f64 / users as f64;
        out.push(AccountHealth {
            account: account.to_owned(),
            users,
            active,
            active_share: share(a.active),
            active_share_range: Range::of(a.active, users),
            previous_share: share(a.before),
            previous_share_range: Range::of(a.before, users),
            change: share(a.active) - share(a.before),
            retention: (a.week_before > 0).then_some(a.returned as f64 / a.week_before as f64),
            retention_range: Range::of(a.returned, a.week_before),
            churned: a.churned.min(users),
            churned_share: share(a.churned),
            churned_share_range: Range::of(a.churned, users),
            plan,
            last_active: a.last.clone(),
            idle_days: a.last.as_deref().and_then(|d| {
                let d = NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()?;
                Some((today - d).num_days().max(0))
            }),
            // Read by `accounts.list` (#1120).
            mood: None,
            // Read by `accounts.list` (#1103).
            team: None,
            recurring: Vec::new(),
        });
    }
    sort(&mut out, Sort::Users);
    (out, small)
}

/// The activity per account over the last 60 days in `f`'s environment
/// (interactions of users, [`crate::USER`], with an `account`, the team's own
/// left out), and whether the read was cut. With `only`, that
/// account alone (a person's page, #1063): the same rules, one row.
pub async fn activity(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    now: DateTime<Utc>,
    only: Option<&str>,
) -> Result<(BTreeMap<String, Activity>, bool)> {
    let mut params = f.params()?;
    let one = match only {
        Some(a) => format!(
            " AND account = {}",
            params
                .set("account", a)
                .map_err(|_| crate::EngineError::InvalidFilter("account"))?
        ),
        None => String::new(),
    };
    let q = &q.with_params(&params);
    let w = format!("{}{one}", f.clause_at(2 * DAYS, now)?);
    let day = 86_400;
    let (t30, t14, t7) = (
        before(now, DAYS * day),
        before(now, 14 * day),
        before(now, 7 * day),
    );
    let sql = format!(
        "SELECT account, count(*) AS seen, sum(a) AS active, sum(b) AS before_n, \
                sum(CASE WHEN b = 1 AND a = 0 THEN 1 ELSE 0 END) AS churned, \
                sum(w2) AS week_before, sum(CASE WHEN w2 = 1 AND w1 = 1 THEN 1 ELSE 0 END) AS returned, \
                CAST(max(last_ts) AS VARCHAR) AS last \
         FROM (SELECT account, distinct_id, \
                      max(CASE WHEN timestamp >= {t30} THEN 1 ELSE 0 END) AS a, \
                      max(CASE WHEN timestamp < {t30} THEN 1 ELSE 0 END) AS b, \
                      max(CASE WHEN timestamp >= {t7} THEN 1 ELSE 0 END) AS w1, \
                      max(CASE WHEN timestamp >= {t14} AND timestamp < {t7} THEN 1 ELSE 0 END) AS w2, \
                      max(timestamp) AS last_ts \
               FROM events WHERE {w} AND account IS NOT NULL AND account <> '' \
               AND {FOLLOWED} AND {INTERACTION} \
               GROUP BY account, distinct_id) u \
         GROUP BY account ORDER BY seen DESC, account"
    );
    let r = q.sql(project, &sql).await?;
    let map = r
        .rows
        .iter()
        .filter_map(|row| {
            let account = text(row, "account")?;
            Some((
                account,
                Activity {
                    seen: int(row, "seen"),
                    active: int(row, "active"),
                    before: int(row, "before_n"),
                    churned: int(row, "churned"),
                    week_before: int(row, "week_before"),
                    returned: int(row, "returned"),
                    last: text(row, "last").map(|t| t.chars().take(10).collect()),
                },
            ))
        })
        .collect();
    Ok((map, r.truncated))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn active(users: i64, before: i64, now: i64) -> Activity {
        Activity {
            seen: users,
            active: now,
            before,
            churned: (before - now).max(0),
            week_before: now,
            returned: now,
            last: Some("2026-11-27".into()),
        }
    }

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, 30).unwrap_or_default()
    }

    /// Each account gives its numbers, no state; a 2-user account is only
    /// counted with the small ones, whatever the sort or the filters.
    #[test]
    fn accounts_give_numbers_and_small_ones_are_grouped() {
        let known = vec![
            ("acme".to_owned(), Some("pro".to_owned()), 3),
            ("acme".to_owned(), Some("team".to_owned()), 1),
            ("steady".to_owned(), Some("team".to_owned()), 5),
            ("quiet".to_owned(), None, 4),
            ("duo".to_owned(), Some("pro".to_owned()), 2),
        ];
        let mut activity = BTreeMap::new();
        activity.insert("acme".to_owned(), active(4, 4, 2));
        activity.insert("steady".to_owned(), active(5, 5, 5));
        activity.insert(
            "quiet".to_owned(),
            Activity {
                last: Some("2026-11-10".into()),
                ..active(4, 4, 3)
            },
        );
        activity.insert(
            "duo".to_owned(),
            Activity {
                last: Some("2026-11-01".into()),
                ..active(2, 2, 0)
            },
        );
        let (mut list, small) = assemble(&known, &activity, today());
        let names =
            |l: &[AccountHealth]| -> Vec<String> { l.iter().map(|a| a.account.clone()).collect() };
        assert_eq!(names(&list), ["steady", "acme", "quiet"]);
        let acme = &list[1];
        assert!((acme.change + 0.5).abs() < 1e-9, "{acme:?}");
        assert_eq!(acme.idle_days, Some(3));
        assert_eq!(acme.plan.as_deref(), Some("pro"));
        assert_eq!((small.accounts, small.users), (1, 2));

        sort(&mut list, Sort::Change);
        assert_eq!(names(&list), ["acme", "quiet", "steady"]);
        sort(&mut list, Sort::LastActive);
        assert_eq!(names(&list), ["quiet", "steady", "acme"]);
        for by in Sort::NAMES {
            sort(&mut list, Sort::parse(by).unwrap_or_default());
            assert!(!names(&list).contains(&"duo".to_owned()), "{by}");
        }

        // The caller's own limits; every one given must hold.
        let kept = |k: Keep| -> Vec<String> {
            list.iter()
                .filter(|a| k.keeps(a))
                .map(|a| a.account.clone())
                .collect()
        };
        assert_eq!(kept(Keep::default()).len(), 3);
        let idle = Keep {
            idle_days: Some(14),
            min_drop: None,
        };
        assert_eq!(kept(idle), ["quiet"]);
        let fell = Keep {
            idle_days: None,
            min_drop: Some(50.0),
        };
        assert_eq!(kept(fell), ["acme"]);
        let both = Keep {
            idle_days: Some(14),
            min_drop: Some(50.0),
        };
        assert!(kept(both).is_empty());
        assert!(
            Keep {
                min_drop: Some(f64::NAN),
                ..Keep::default()
            }
            .check()
            .is_err()
        );
    }

    /// #1097: a small account that lost everybody does not come before a
    /// large one that surely lost half, and by active share its few people
    /// do not lead either. The shares stay as measured.
    #[test]
    fn a_small_account_does_not_lead_on_luck() {
        let known = [("big", 100), ("tiny", 3), ("calm", 200), ("few", 3)]
            .map(|(a, n)| (a.to_owned(), None::<String>, n));
        let activity = [
            ("big", active(100, 80, 40)),
            // Everybody left but one, who came back once.
            ("tiny", active(3, 3, 1)),
            // Steady at 40%, and at 1 of 3.
            ("calm", active(200, 80, 80)),
            ("few", active(3, 1, 1)),
        ]
        .map(|(a, x)| (a.to_owned(), x))
        .into_iter()
        .collect();
        let (mut list, _) = assemble(&known, &activity, today());
        sort(&mut list, Sort::Active);
        assert_eq!(list[0].account, "calm");
        sort(&mut list, Sort::Change);
        let names: Vec<&str> = list.iter().map(|a| a.account.as_str()).collect();
        assert_eq!(names, ["big", "tiny", "calm", "few"]);
        let fall = |a: &AccountHealth| a.previous_share - a.active_share;
        assert!(fall(&list[0]) < fall(&list[1]));
        assert!(list[2].active_share > list[3].active_share);
        for a in &list {
            let r = a.active_share_range.unwrap();
            assert!(r.low < a.active_share && a.active_share < r.high);
        }
    }

    #[test]
    fn no_account_sent_lists_nothing() {
        let (list, small) = assemble(&[], &BTreeMap::new(), today());
        assert!(list.is_empty());
        assert_eq!(small, SmallAccounts::default());
    }
}
