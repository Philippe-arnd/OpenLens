//! API tokens belong to a team member (#807, D-127): `tokens.list`,
//! `tokens.create`, `tokens.assign` and `tokens.revoke`. Every token has
//! an owner; it stays within the owner's rights, checked when it is made
//! or given and again at every use (`Meta::api_token`), and the owner's
//! state wins: a disabled owner's tokens are refused, a removed owner's
//! are gone. Tokens made before owners existed have none and keep working
//! until an admin assigns or revokes them. The adapters write the audit
//! entries.

use chrono::{DateTime, Utc};
use openlens_meta::{ApiToken, ERASE, Meta, MetaError, OWNER};
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};

/// Days without use after which a token is marked as worth revoking. A
/// mark only: tokens never expire on their own (rule 17).
pub const UNUSED_DAYS: i64 = 90;

fn meta_error(e: MetaError) -> Error {
    match e {
        MetaError::Invalid(m) => Error::Invalid(m.to_owned()),
        e => Error::Storage(e.to_string()),
    }
}

/// The owner named by `given`: [`OWNER`], a member's id or a member's
/// email.
fn resolve_owner(meta: &Meta, given: &str) -> Result<String, Error> {
    let given = given.trim();
    if given == OWNER {
        return Ok(OWNER.to_owned());
    }
    let found = if given.contains('@') {
        meta.user_by_email(given)
    } else {
        meta.user(given)
    }
    .map_err(meta_error)?;
    found
        .map(|u| u.id)
        .ok_or_else(|| Error::Invalid("no such team member".into()))
}

/// One token as listed: never its value.
#[derive(Debug, Clone, Serialize)]
pub struct TokenInfo {
    /// The token, as stored (its owner's id in `owner`).
    #[serde(flatten)]
    pub token: ApiToken,
    /// Its owner as a person reads them: their name or email, `owner` for
    /// the instance owner; `None` for a token without owner.
    pub owner_name: Option<String>,
    /// Not used for [`UNUSED_DAYS`] days (or never, and made that long
    /// ago): worth revoking.
    pub unused: bool,
    /// A `write` token whose owner is a viewer: it reads only until they
    /// are made an App maintainer (#844, D-134).
    pub reads_only: bool,
}

/// What `tokens.list` returns.
#[derive(Debug, Clone, Serialize)]
pub struct TokenList {
    /// The tokens, oldest first.
    pub tokens: Vec<TokenInfo>,
    /// How many of them have no owner yet (made before owners existed).
    pub without_owner: usize,
}

/// The input of `tokens.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Only this owner's tokens: a member's id or email, `owner`, or
    /// `none` for the tokens without owner.
    #[serde(default)]
    pub owner: Option<String>,
}

/// Was `t` last used (or made, when never used) more than
/// [`UNUSED_DAYS`] days before `now`?
fn unused(t: &ApiToken, now: DateTime<Utc>) -> bool {
    let last = t.last_used.as_deref().unwrap_or(&t.created_at);
    DateTime::parse_from_rfc3339(last)
        .is_ok_and(|at| (now - at.with_timezone(&Utc)).num_days() >= UNUSED_DAYS)
}

/// `tokens.list`: every API token for an admin; a member gets only their
/// own.
pub struct List;

impl Command for List {
    const NAME: &'static str = "tokens.list";
    const ACCESS: Access = Access::Signed;
    type Input = ListInput;
    type Output = TokenList;

    async fn run<H: Host>(host: &H, caller: &Caller, input: ListInput) -> Result<TokenList, Error> {
        let meta = host.meta();
        let mut all = meta.api_tokens().map_err(meta_error)?;
        if !caller.admin {
            all.retain(|t| t.owner.is_some() && t.owner == caller.user);
        }
        match input.owner.as_deref().map(str::trim) {
            None | Some("") => {}
            Some("none") => all.retain(|t| t.owner.is_none()),
            Some(o) => {
                let id = resolve_owner(meta, o)?;
                all.retain(|t| t.owner.as_deref() == Some(id.as_str()));
            }
        }
        let users = meta.users().map_err(meta_error)?;
        let now = Utc::now();
        let without_owner = all.iter().filter(|t| t.owner.is_none()).count();
        let tokens = all
            .into_iter()
            .map(|t| {
                let owner_name = t.owner.as_deref().map(|o| {
                    users.iter().find(|u| u.id == o).map_or_else(
                        || o.to_owned(),
                        |u| u.name.clone().unwrap_or_else(|| u.email.clone()),
                    )
                });
                let reads_only = t.scope == "write"
                    && t.owner
                        .as_deref()
                        .is_some_and(|o| users.iter().any(|u| u.id == o && u.role == "viewer"));
                TokenInfo {
                    unused: unused(&t, now),
                    reads_only,
                    owner_name,
                    token: t,
                }
            })
            .collect();
        Ok(TokenList {
            tokens,
            without_owner,
        })
    }
}

/// The input of `tokens.create`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateInput {
    /// `read`, `write`, `admin`, or `erase`: a token that only erases
    /// people, in exactly one project (D-300).
    pub scope: String,
    /// The projects it may reach; left out: every project. An empty list is
    /// refused.
    #[serde(default)]
    pub projects: Option<Vec<String>>,
    /// What it is for.
    #[serde(default)]
    pub label: String,
    /// Who it belongs to: a member's id or email, or `owner`. Absent: the
    /// caller.
    #[serde(default)]
    pub owner: Option<String>,
}

/// What `tokens.create` returns: the value, shown this once.
#[derive(Debug, Clone, Serialize)]
pub struct Created {
    /// The token's value; it is stored hashed and never shown again.
    pub token: String,
    /// The token, as listed.
    pub info: ApiToken,
}

/// `tokens.create`: a token for a team member, within their rights. Its
/// value is returned once, to the admin who made it, who hands it over
/// through a private channel.
pub struct Create;

impl Command for Create {
    const NAME: &'static str = "tokens.create";
    const ACCESS: Access = Access::Admin;
    type Input = CreateInput;
    type Output = Created;

    async fn run<H: Host>(host: &H, caller: &Caller, input: CreateInput) -> Result<Created, Error> {
        if !caller.admin {
            return Err(Error::Invalid("only an admin creates tokens".into()));
        }
        let meta = host.meta();
        let owner = match input.owner.as_deref().map(str::trim) {
            Some(o) if !o.is_empty() => resolve_owner(meta, o)?,
            _ => caller.user.clone().ok_or_else(|| {
                Error::Invalid("a token needs an owner: name a team member".into())
            })?,
        };
        // An empty list is never every project: the store refuses it, except
        // for an App maintainer with no project yet (#841, D-134). Their
        // token names none, also when it asks for all of theirs, and may only
        // create one.
        let nothing_yet = || {
            let user = meta.user(&owner).ok().flatten();
            user.is_some_and(|u| u.role == "maintainer" && u.projects.is_some_and(|p| p.is_empty()))
        };
        let projects = match input.projects {
            None if nothing_yet() => Some(Vec::new()),
            given => given,
        };
        if input.scope == ERASE {
            // A wrong name would make a token that erases nobody.
            for id in projects.iter().flatten() {
                if host.project(id.trim()).await.is_none() {
                    return Err(Error::Invalid(format!("there is no project {id}")));
                }
            }
        }
        let (info, token) = meta
            .create_api_token(
                &input.scope,
                projects.as_deref(),
                input.label.trim(),
                &owner,
            )
            .map_err(meta_error)?;
        Ok(Created { token, info })
    }
}

/// The input of `tokens.assign`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssignInput {
    /// The token's id (`tok_…`).
    pub id: String,
    /// Its new owner: a member's id or email, or `owner`.
    pub owner: String,
}

/// `tokens.assign`: give a token to a team member (a token made before
/// owners existed, or one changing hands), within their rights. `NotFound`
/// when there is no such token.
pub struct Assign;

impl Command for Assign {
    const NAME: &'static str = "tokens.assign";
    const ACCESS: Access = Access::Admin;
    type Input = AssignInput;
    type Output = ApiToken;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: AssignInput,
    ) -> Result<ApiToken, Error> {
        if !caller.admin {
            return Err(Error::Invalid("only an admin assigns tokens".into()));
        }
        let meta = host.meta();
        let owner = resolve_owner(meta, &input.owner)?;
        meta.assign_api_token(input.id.trim(), &owner)
            .map_err(meta_error)?
            .ok_or(Error::NotFound)
    }
}

/// The input of `tokens.revoke`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevokeInput {
    /// The token's id (`tok_…`).
    pub id: String,
}

/// What `tokens.revoke` returns.
#[derive(Debug, Clone, Serialize)]
pub struct Revoked {
    /// The id of the token revoked.
    pub revoked: String,
}

/// `tokens.revoke`: an admin revokes any token, a member their own.
/// `NotFound` when there is no such token the caller may revoke.
pub struct Revoke;

impl Command for Revoke {
    const NAME: &'static str = "tokens.revoke";
    const ACCESS: Access = Access::Signed;
    type Input = RevokeInput;
    type Output = Revoked;

    async fn run<H: Host>(host: &H, caller: &Caller, input: RevokeInput) -> Result<Revoked, Error> {
        let meta = host.meta();
        let id = input.id.trim();
        if !caller.admin {
            let mine = meta
                .api_tokens()
                .map_err(meta_error)?
                .into_iter()
                .any(|t| t.id == id && t.owner.is_some() && t.owner == caller.user);
            if !mine {
                return Err(Error::NotFound);
            }
        }
        if meta.revoke_api_token(id).map_err(meta_error)? {
            Ok(Revoked {
                revoked: id.to_owned(),
            })
        } else {
            Err(Error::NotFound)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(created: &str, used: Option<&str>) -> ApiToken {
        ApiToken {
            id: "tok_a".into(),
            scope: "read".into(),
            projects: None,
            label: "x".into(),
            created_at: created.into(),
            last_used: used.map(str::to_owned),
            last_client: None,
            owner: None,
        }
    }

    #[test]
    fn a_token_is_unused_after_ninety_days_without_a_call() {
        let now = Utc::now();
        let long_ago = (now - chrono::Duration::days(UNUSED_DAYS + 1)).to_rfc3339();
        let lately = (now - chrono::Duration::days(1)).to_rfc3339();
        assert!(unused(&token(&long_ago, None), now));
        assert!(unused(&token(&long_ago, Some(&long_ago)), now));
        assert!(!unused(&token(&long_ago, Some(&lately)), now));
        // Made yesterday and never used: not yet worth revoking.
        assert!(!unused(&token(&lately, None), now));
    }
}
