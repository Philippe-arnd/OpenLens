//! `accounts.list` (#719, D-117): account health, when the app sends
//! `account`: the numbers of each account, sorted and filtered as the
//! caller asks (D-216). The definitions are in [`crate::accounts`].

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::accounts::{self, Accounts, Keep, Sort};

/// Accounts listed by default.
pub const LIMIT: usize = 50;
/// Most accounts one call lists.
pub const MAX_LIMIT: usize = 500;

/// The input of `accounts.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// The column to sort by, one of [`Sort::NAMES`] (`users` when
    /// absent).
    #[serde(default)]
    pub sort: Option<String>,
    /// Only the accounts that pass these limits (every account when
    /// absent).
    #[serde(default)]
    pub keep: Keep,
    /// Accounts listed, 1 to 500 (50 when absent).
    #[serde(default)]
    pub limit: Option<usize>,
    /// Environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
}

/// `accounts.list`: the project's accounts and their health.
pub struct List;

impl Command for List {
    const NAME: &'static str = "accounts.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Accounts;

    async fn run<H: Host>(host: &H, _: &Caller, input: ListInput) -> Result<Accounts, Error> {
        let sort = match input.sort.as_deref().map(str::trim) {
            None | Some("") => Sort::default(),
            Some(s) => Sort::parse(s).ok_or_else(|| {
                Error::Invalid(format!("sort must be one of {}", Sort::NAMES.join(", ")))
            })?,
        };
        input.keep.check().map_err(Error::Invalid)?;
        let limit = input.limit.unwrap_or(LIMIT);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(Error::Invalid(format!(
                "limit must be between 1 and {MAX_LIMIT}"
            )));
        }
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let f = filters(input.environment.as_deref());
        let Health {
            mut list,
            small,
            truncated,
            unread,
            none,
        } = health(host, &p.id, &f).await?;
        // How the people of each account feel (#1120): only from 3
        // different people who answered, so no figure is one person's.
        let felt = crate::mood_score::per_account(host.query(), &p.id, &f, accounts::DAYS).await;
        let mood_unread = !matches!(&felt, Ok((_, false)));
        let felt = felt.map(|(felt, _)| felt).unwrap_or_default();
        for a in &mut list {
            a.mood = felt
                .get(&a.account)
                .and_then(|(answers, people)| crate::mood_score::GroupMood::of(answers, *people));
        }
        let listed = list.len();
        let active = list.iter().filter(|a| a.active > 0).count();
        list.retain(|a| input.keep.keeps(a));
        let matched = list.len();
        accounts::sort(&mut list, sort);
        list.truncate(limit);
        let note = (list.is_empty() && small.accounts == 0).then(|| {
            if none {
                "No account yet: the app sends none (identify(id, { account }))."
            } else {
                "No account passes these filters."
            }
            .to_owned()
        });
        let mut out = Accounts {
            environment: f.environment.clone(),
            days: accounts::DAYS,
            sort,
            accounts: list,
            listed,
            active,
            matched,
            small,
            invitations: None,
            truncated,
            unread,
            mood_unread,
            note,
        };
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        // What each pays (#1102), when the app's server records it.
        let now = chrono::Utc::now();
        let subs = host
            .meta()
            .subscriptions(&p.id, &f.environment)
            .map_err(|e| Error::Unavailable(e.to_string()))?;
        let settings = map.as_ref().and_then(|m| m.revenue.as_ref());
        let mut pays = crate::recurring::per_account(&subs, settings, now);
        for a in &mut out.accounts {
            a.recurring = pays.remove(&a.account).unwrap_or_default();
        }
        // How the accounts grow as teams (#1103), when the app says it.
        let paid = crate::recurring::seats(&subs, now);
        let mut growth = crate::teams::read(host.query(), &p.id, map.as_ref(), &f, paid, now)
            .await
            .map_err(|e| Error::Unavailable(e.to_string()))?;
        if !growth.is_empty() {
            growth.grew = host
                .meta()
                .account_growth(&p.id, accounts::MIN_USERS)
                .map_err(|e| Error::Unavailable(e.to_string()))?
                .into_iter()
                .collect();
            growth.onto(&mut out);
        }
        Ok(out)
    }
}

/// The filters of `environment`, production when absent.
fn filters(environment: Option<&str>) -> crate::Filters {
    crate::Filters {
        environment: environment
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .unwrap_or(crate::releases::PRODUCTION)
            .to_owned(),
        ..crate::Filters::default()
    }
}

/// The accounts of a project with their activity, before the filters.
struct Health {
    /// Those with enough users, the most users first.
    list: Vec<accounts::AccountHealth>,
    /// The others, together.
    small: accounts::SmallAccounts,
    /// More accounts than one read returns.
    truncated: bool,
    /// Known accounts left out: the read was cut before them.
    unread: usize,
    /// The app sends no account at all.
    none: bool,
}

/// Read [`Health`]: the people table and one query over the events.
async fn health<H: Host>(host: &H, project: &str, f: &crate::Filters) -> Result<Health, Error> {
    let known = host
        .meta()
        .account_plans(project)
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    let now = chrono::Utc::now();
    let (activity, truncated) = accounts::activity(host.query(), project, f, now, None)
        .await
        .map_err(|e| match e {
            crate::EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
            _ => Error::Unavailable(e.to_string()),
        })?;
    let none = known.is_empty() && activity.is_empty();
    let (known, unread) = accounts::readable(known, &activity, truncated);
    let (list, small) = accounts::assemble(&known, &activity, now.date_naive());
    Ok(Health {
        list,
        small,
        truncated,
        unread,
        none,
    })
}

/// The *Active accounts* tile of the board (#1060, D-216) in
/// `environment`: `accounts.list`'s counts and its largest falls, read
/// with the board in its background job, without what the tile does not
/// show (the mood, the invitations and the seats). `Ok(None)` when no
/// account has enough users to be listed (the tile is left out); an error
/// when the accounts cannot be read, which is not the same.
///
/// # Errors
/// When the project or its accounts cannot be read.
pub async fn tile<H: Host>(
    host: &H,
    project: &str,
    environment: &str,
) -> Result<Option<crate::board_focus::AccountsTile>, Error> {
    let p = host.project(project).await.ok_or(Error::NotFound)?;
    let f = filters(Some(environment));
    let mut h = health(host, &p.id, &f).await?;
    let (listed, active) = (h.list.len(), h.list.iter().filter(|a| a.active > 0).count());
    // The whole list: the tile takes the first ones that fell, and an
    // account that did not can come before them (D-240).
    accounts::sort(&mut h.list, Sort::Change);
    let a = Accounts {
        accounts: h.list,
        listed,
        active,
        truncated: h.truncated,
        unread: h.unread,
        ..Accounts::default()
    };
    Ok(crate::board_focus::AccountsTile::of(&a))
}
