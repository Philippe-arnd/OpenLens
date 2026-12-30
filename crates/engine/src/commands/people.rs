//! `people.list` (D-391): the people of a period, a page at a time, with the
//! days each was active. Written in [`crate::people_list`]; here come the
//! role and the account, which are in the people table.
//!
//! It names people by the app's id, so it follows the rules of
//! `explore.churn`: a reader, never a share link, and only people measured
//! in detail.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::accounts::MIN_USERS;
use crate::people_list::{self, Ask, Keep, LAST_PAGE, PeopleList, SEARCHED, Search};
use crate::rhythm::Cadence;
use crate::{EngineError, Filters};

/// The longest search, in bytes.
const MAX_SEARCH: usize = 200;

/// The input of `people.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// The environment, role and release; the team is left out unless asked.
    pub filters: Filters,
    /// `week`, `month` (28 days, when absent) or `quarter` (84 days).
    #[serde(default)]
    pub period: Option<String>,
    /// `all` (when absent), `new`, `back` or `left`.
    #[serde(default)]
    pub state: Option<String>,
    /// The start of an id, or of the name of an account with 3 known users
    /// or more.
    #[serde(default)]
    pub search: Option<String>,
    /// The page of 50 people, from 1.
    #[serde(default)]
    pub page: Option<usize>,
}

/// `people.list`: the people of a period.
pub struct List;

impl Command for List {
    const NAME: &'static str = "people.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = PeopleList;

    async fn run<H: Host>(host: &H, _: &Caller, input: ListInput) -> Result<PeopleList, Error> {
        let period = super::usage::period(input.period.as_deref())?.unwrap_or(Cadence::Weekly);
        let keep = match input.state.as_deref().map(str::trim) {
            None | Some("") => Keep::default(),
            Some(s) => Keep::parse(s).ok_or_else(|| {
                Error::Invalid(format!("state must be one of {}", Keep::NAMES.join(", ")))
            })?,
        };
        let page = input.page.unwrap_or(1);
        if !(1..=LAST_PAGE).contains(&page) {
            return Err(Error::Invalid(format!(
                "page must be between 1 and {LAST_PAGE}: search for somebody further"
            )));
        }
        let start = input.search.as_deref().map(str::trim);
        let start = start.filter(|s| !s.is_empty());
        if start.is_some_and(|s| s.to_lowercase().len() > MAX_SEARCH) {
            return Err(Error::Invalid(format!(
                "search is longer than {MAX_SEARCH} bytes"
            )));
        }
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let storage = |e: openlens_meta::MetaError| Error::Unavailable(e.to_string());
        let named = named(&host.meta().account_plans(&p.id).map_err(storage)?);
        let mut cut = false;
        let search = match start {
            None => None,
            Some(start) => {
                let lower = start.to_lowercase();
                let found: HashSet<&str> = named
                    .iter()
                    .filter(|a| a.to_lowercase().starts_with(&lower))
                    .map(String::as_str)
                    .collect();
                let mut of_accounts = if found.is_empty() {
                    Vec::new()
                } else {
                    host.meta()
                        .people_of_accounts(&p.id, &found, SEARCHED + 1)
                        .map_err(storage)?
                };
                cut = of_accounts.len() > SEARCHED;
                of_accounts.truncate(SEARCHED);
                Some(Search {
                    start: start.to_owned(),
                    of_accounts,
                })
            }
        };
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        let ask = Ask {
            period,
            keep,
            search: search.as_ref(),
            page,
        };
        let mut out = people_list::read(host.query(), &p.id, map.as_ref(), &input.filters, ask)
            .await
            .map_err(|e| match e {
                EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
                _ => Error::Unavailable(e.to_string()),
            })?;
        out.search_cut = cut;
        for one in &mut out.people {
            let Some(known) = host.meta().person(&p.id, &one.id).map_err(storage)? else {
                continue;
            };
            one.role = known.role.map(|raw| {
                let role = map.as_ref().and_then(|m| m.resolve_role(&raw));
                role.map_or_else(|| raw.clone(), str::to_owned)
            });
            let account = known.account.filter(|a| !a.is_empty());
            one.small_account = account.as_ref().is_some_and(|a| !named.contains(a));
            one.account = account.filter(|a| named.contains(a));
        }
        Ok(out)
    }
}

/// The accounts with enough known users to be named, from the known users
/// per account and plan: an account of one person is that person.
fn named(known: &[crate::accounts::Known]) -> HashSet<String> {
    let mut users: BTreeMap<&str, i64> = BTreeMap::new();
    for (account, _, n) in known {
        *users.entry(account).or_default() += n;
    }
    users
        .into_iter()
        .filter(|(_, n)| *n >= MIN_USERS)
        .map(|(account, _)| account.to_owned())
        .collect()
}
