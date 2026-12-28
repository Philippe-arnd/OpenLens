//! `accounts.list` (#719, D-117): account health, at risk first, when the
//! app sends `account`. The rules are in [`crate::accounts`].

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::accounts::{self, AccountState, Accounts};

/// Accounts listed by default.
pub const LIMIT: usize = 50;
/// Most accounts one call lists.
pub const MAX_LIMIT: usize = 500;

/// The input of `accounts.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// Only the accounts in this state: `healthy`, `at_risk` (or
    /// `at risk`), `inactive`.
    #[serde(default)]
    pub state: Option<String>,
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
        let only = match input.state.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(s) => Some(AccountState::parse(s).ok_or_else(|| {
                Error::Invalid("state must be healthy, at_risk or inactive".into())
            })?),
        };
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
        let known = host
            .meta()
            .account_plans(&p.id)
            .map_err(|e| Error::Unavailable(e.to_string()))?;
        let (activity, truncated) =
            accounts::activity(host.query(), &p.id, &f, chrono::Utc::now(), None)
                .await
                .map_err(|e| match e {
                    crate::EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
                    _ => Error::Unavailable(e.to_string()),
                })?;
        let (mut list, small) = accounts::assemble(&known, &activity);
        // How the people of each account feel (#1120): only from 3
        // different people who answered, so no figure is one person's.
        let felt = crate::mood_score::per_account(host.query(), &p.id, &f, accounts::DAYS)
            .await
            .unwrap_or_default();
        for a in &mut list {
            a.mood = felt
                .get(&a.account)
                .and_then(|(answers, people)| crate::mood_score::GroupMood::of(answers, *people));
        }
        let count = |s: AccountState| list.iter().filter(|a| a.state == s).count();
        let (at_risk, inactive, healthy) = (
            count(AccountState::AtRisk),
            count(AccountState::Inactive),
            count(AccountState::Healthy),
        );
        if let Some(s) = only {
            list.retain(|a| a.state == s);
        }
        list.truncate(limit);
        let note = (list.is_empty() && small.accounts == 0).then(|| {
            if known.is_empty() && activity.is_empty() {
                "No account yet: the app sends none (identify(id, { account }))."
            } else {
                "No account in this state."
            }
            .to_owned()
        });
        let mut out = Accounts {
            environment: f.environment.clone(),
            days: accounts::DAYS,
            accounts: list,
            at_risk,
            inactive,
            healthy,
            small,
            invitations: None,
            truncated,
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

/// The *Accounts at risk* tile of the board (#1060) in `environment`:
/// `accounts.list`'s counts and its first accounts at risk, read with the
/// board in its background job. `Ok(None)` when no account is judged
/// (the tile is left out); an error when the accounts cannot be read,
/// which is not the same.
///
/// # Errors
/// When the project or its accounts cannot be read.
pub async fn at_risk<H: Host>(
    host: &H,
    project: &str,
    environment: &str,
) -> Result<Option<crate::board_focus::AccountsAtRisk>, Error> {
    let input = ListInput {
        project: project.to_owned(),
        state: Some("at_risk".to_owned()),
        limit: Some(crate::board_focus::AccountsAtRisk::NAMED),
        environment: Some(environment.to_owned()),
    };
    let a = List::run(host, &Caller::default(), input).await?;
    Ok(crate::board_focus::AccountsAtRisk::of(&a))
}
