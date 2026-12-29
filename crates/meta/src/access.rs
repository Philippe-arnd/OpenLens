//! Login links and API tokens. Moved out of lib.rs as is (#307).

use super::*;

impl Meta {
    /// Create a one-time login link token valid for `ttl_secs`. Only its
    /// SHA-256 is stored, so a leaked database does not leak live links.
    pub fn create_login_link(&self, ttl_secs: i64) -> Result<String> {
        self.create_login_link_for(None, ttl_secs)
    }

    /// Create an API token for `owner` (a user id, or [`OWNER`]; #807,
    /// D-127): `scope` is `read`, `write`, `admin` or [`ERASE`]; `projects`
    /// limits it (`None`: every project). It must stay within its owner's rights
    /// ([`within`]). Only its hash is stored; the token is returned once.
    pub fn create_api_token(
        &self,
        scope: &str,
        projects: Option<&[String]>,
        label: &str,
        owner: &str,
    ) -> Result<(ApiToken, String)> {
        if !matches!(scope, "read" | "write" | "admin" | ERASE) {
            return Err(MetaError::Invalid(
                "scope must be read, write, admin or erase",
            ));
        }
        // An empty list: an App maintainer who has no project yet (#841);
        // their token may only create one (checked in `within`).
        let projects = match projects {
            Some([]) => Some(Vec::new()),
            p => p.map(token_projects).transpose()?,
        };
        let plain = format!("olt_{}", token(40));
        let t = ApiToken {
            id: format!("tok_{}", token(12)),
            scope: scope.to_owned(),
            projects,
            label: label.chars().take(100).collect(),
            created_at: Utc::now().to_rfc3339(),
            last_used: None,
            last_client: None,
            owner: Some(owner.to_owned()),
        };
        self.with(|c| {
            let rights = owner_rights(c, owner)?
                .ok_or(MetaError::Invalid("the owner is not a team member"))?;
            within(&t.scope, t.projects.as_deref(), &rights)?;
            c.execute(
                "INSERT INTO api_tokens (id, hash, scope, projects, label, created_at, owner) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    t.id,
                    sha256_hex(&plain),
                    t.scope,
                    t.projects.as_ref().map(|p| p.join(",")),
                    t.label,
                    t.created_at,
                    owner
                ],
            )?;
            Ok(())
        })?;
        Ok((t, plain))
    }

    /// Add `project` to the projects `user` sees (#841): a project they
    /// created. Nothing for a user who sees every project, or the owner.
    pub fn grant_project_to_user(&self, user: &str, project: &str) -> Result<()> {
        self.with(|c| {
            let own: Option<String> = c
                .query_row("SELECT projects FROM users WHERE id = ?1", [user], |r| {
                    r.get(0)
                })
                .optional()?
                .flatten();
            if let Some(l) = own {
                let mut v = split_projects(&l);
                if !v.iter().any(|x| x == project) {
                    v.push(project.to_owned());
                }
                c.execute(
                    "UPDATE users SET projects = ?2 WHERE id = ?1",
                    params![user, v.join(",")],
                )?;
            }
            Ok(())
        })
    }

    /// How many `write` tokens belong to a viewer (#844, D-134): made
    /// before App maintainers existed, they read only now. The server
    /// says so once at start.
    pub fn viewer_write_tokens(&self) -> Result<usize> {
        self.read(|c| {
            let n: i64 = c.query_row(
                "SELECT COUNT(*) FROM api_tokens t JOIN users u ON u.id = t.owner \
                 WHERE t.scope = 'write' AND u.role = 'viewer'",
                [],
                |r| r.get(0),
            )?;
            Ok(usize::try_from(n).unwrap_or(0))
        })
    }

    /// A project the token `token_id` just created (#844): an App
    /// maintainer's token may create one, which then joins the owner's
    /// projects and the token's, so the same agent goes on wiring it.
    /// Lists that already hold every project (`None`) are left as they are.
    pub fn grant_new_project(&self, token_id: &str, project: &str) -> Result<()> {
        let add = |list: Option<String>| {
            list.map(|l| {
                let mut v = split_projects(&l);
                if !v.iter().any(|x| x == project) {
                    v.push(project.to_owned());
                }
                v.join(",")
            })
        };
        self.with(|c| {
            let row: Option<(Option<String>, Option<String>)> = c
                .query_row(
                    "SELECT owner, projects FROM api_tokens WHERE id = ?1",
                    [token_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((owner, listed)) = row else {
                return Ok(());
            };
            if let Some(o) = owner.as_deref().filter(|o| *o != OWNER) {
                let own: Option<String> = c
                    .query_row("SELECT projects FROM users WHERE id = ?1", [o], |r| {
                        r.get(0)
                    })
                    .optional()?
                    .flatten();
                if let Some(p) = add(own) {
                    c.execute(
                        "UPDATE users SET projects = ?2 WHERE id = ?1",
                        params![o, p],
                    )?;
                }
            }
            if let Some(p) = add(listed) {
                c.execute(
                    "UPDATE api_tokens SET projects = ?2 WHERE id = ?1",
                    params![token_id, p],
                )?;
            }
            Ok(())
        })
    }

    /// Give the token `id` to `owner` (#807): a token made before owners
    /// existed, or one passed to someone else. The same bounds as at
    /// creation apply. `None` if there is no such token.
    pub fn assign_api_token(&self, id: &str, owner: &str) -> Result<Option<ApiToken>> {
        self.with(|c| {
            let found = c
                .query_row(
                    &format!("SELECT {API_TOKEN_COLS} FROM api_tokens t WHERE t.id = ?1"),
                    [id],
                    api_token_row,
                )
                .optional()?;
            let Some(mut t) = found else {
                return Ok(None);
            };
            let rights = owner_rights(c, owner)?
                .ok_or(MetaError::Invalid("the owner is not a team member"))?;
            within(&t.scope, t.projects.as_deref(), &rights)?;
            c.execute(
                "UPDATE api_tokens SET owner = ?2 WHERE id = ?1",
                params![id, owner],
            )?;
            t.owner = Some(owner.to_owned());
            Ok(Some(t))
        })
    }

    /// The API token with this value, if it may act now, bounded by its
    /// owner's rights as they are now (#807, D-127): a disabled or removed
    /// owner's token is none; an `admin` token of an owner who is no
    /// longer admin acts as `write`; its projects are those its owner
    /// still sees. A token without owner (made before owners existed)
    /// acts as stored. One indexed read, joined on the owner.
    ///
    /// Its use is recorded with the client that named itself (#778), at
    /// most once a minute per token unless the client changes: not a write
    /// per MCP call.
    pub fn api_token(&self, plain: &str, client: Option<&str>) -> Result<Option<ApiToken>> {
        if plain.len() > 100 || !plain.starts_with("olt_") {
            return Ok(None);
        }
        let hash = sha256_hex(plain);
        type OwnerRow = (Option<String>, Option<String>, Option<String>, Option<i64>);
        let row: Option<(ApiToken, OwnerRow)> = self.with(|c| {
            c.query_row(
                &format!(
                    "SELECT {API_TOKEN_COLS}, u.id, u.role, u.projects, u.disabled \
                     FROM api_tokens t LEFT JOIN users u ON u.id = t.owner WHERE t.hash = ?1"
                ),
                [&hash],
                |r| {
                    Ok((
                        api_token_row(r)?,
                        (r.get(8)?, r.get(9)?, r.get(10)?, r.get(11)?),
                    ))
                },
            )
            .optional()
            .map_err(Into::into)
        })?;
        let found = row.and_then(|(t, (user, role, projects, disabled))| {
            bounded(t, user.is_some(), role.as_deref(), projects, disabled)
        });
        if let Some(t) = &found {
            let now = Utc::now();
            let recent = t
                .last_used
                .as_deref()
                .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                .is_some_and(|at| (now - at.with_timezone(&Utc)).num_seconds() < 60);
            let same = client.is_none() || client == t.last_client.as_deref();
            if !(recent && same) {
                // The token is good even when this cannot be written: a full
                // disk must not stop whoever holds it from reading.
                let _ = self.with(|c| {
                    c.execute(
                        "UPDATE api_tokens SET last_used = ?2, last_client = COALESCE(?3, last_client) WHERE hash = ?1",
                        params![hash, now.to_rfc3339(), client],
                    )?;
                    Ok(())
                });
            }
        }
        Ok(found)
    }

    /// Every API token (never their values).
    pub fn api_tokens(&self) -> Result<Vec<ApiToken>> {
        self.read(|c| {
            let mut st = c.prepare(&format!(
                "SELECT {API_TOKEN_COLS} FROM api_tokens t ORDER BY t.created_at"
            ))?;
            let rows = st.query_map([], api_token_row)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    /// Revoke an API token; false if there was none with this id.
    pub fn revoke_api_token(&self, id: &str) -> Result<bool> {
        self.with(|c| Ok(c.execute("DELETE FROM api_tokens WHERE id = ?1", [id])? > 0))
    }

    /// A one-time login link for a user (`None`: the owner, i.e. admin of
    /// everything, as with the admin token). Refuses a user who is gone or
    /// whose sign-in is disabled.
    pub fn create_login_link_for(&self, user_id: Option<&str>, ttl_secs: i64) -> Result<String> {
        let token = format!("ll_{}", token(40));
        let expires = Utc::now().timestamp() + ttl_secs;
        self.with(|c| {
            c.execute(
                "DELETE FROM login_links WHERE expires_at < ?1",
                [Utc::now().timestamp()],
            )?;
            if let Some(id) = user_id {
                let disabled: Option<i64> = c
                    .query_row("SELECT disabled FROM users WHERE id = ?1", [id], |r| {
                        r.get(0)
                    })
                    .optional()?;
                match disabled {
                    Some(0) => {}
                    Some(_) => {
                        return Err(MetaError::Invalid(
                            "the user is disabled: enable their sign-in first",
                        ));
                    }
                    None => return Err(MetaError::Invalid("no such user")),
                }
            }
            c.execute(
                "INSERT INTO login_links (hash, expires_at, user_id) VALUES (?1, ?2, ?3)",
                params![sha256_hex(&token), expires, user_id],
            )?;
            Ok(token)
        })
    }

    /// Use a login link once. `Some(None)`: an owner link; `Some(Some(id))`:
    /// a link for that user; `None`: invalid, used or expired.
    pub fn consume_login_link(&self, token: &str) -> Result<Option<Option<String>>> {
        if token.len() > 100 {
            return Ok(None);
        }
        self.with(|c| {
            let hash = sha256_hex(token);
            let row: Option<Option<String>> = c
                .query_row(
                    "SELECT user_id FROM login_links WHERE hash = ?1 AND expires_at >= ?2",
                    params![hash, Utc::now().timestamp()],
                    |r| r.get(0),
                )
                .optional()?;
            if row.is_some() {
                c.execute("DELETE FROM login_links WHERE hash = ?1", [&hash])?;
            }
            Ok(row)
        })
    }
}

/// The scope of a token that only erases people, in one project (D-300). It
/// has no place among `read`, `write` and `admin`: it reads nothing.
pub const ERASE: &str = "erase";

/// What a token's owner may hold (#807, D-127).
struct Rights {
    admin: bool,
    /// A viewer may hold a `read` token only (#844).
    viewer: bool,
    /// The projects the owner sees; `None`: every project.
    projects: Option<Vec<String>>,
    disabled: bool,
}

/// The rights of `owner` now: [`OWNER`] has them all; `None` for an
/// unknown user.
fn owner_rights(c: &Connection, owner: &str) -> Result<Option<Rights>> {
    if owner == OWNER {
        return Ok(Some(Rights {
            admin: true,
            viewer: false,
            projects: None,
            disabled: false,
        }));
    }
    Ok(c.query_row(
        "SELECT role, projects, disabled FROM users WHERE id = ?1",
        [owner],
        |r| {
            let role = r.get::<_, String>(0)?;
            Ok(Rights {
                admin: role == "admin",
                viewer: role == "viewer",
                projects: r.get::<_, Option<String>>(1)?.map(|p| split_projects(&p)),
                disabled: r.get::<_, i64>(2)? != 0,
            })
        },
    )
    .optional()?)
}

/// A comma-separated project list, as `users.projects` stores it.
pub(crate) fn split_projects(p: &str) -> Vec<String> {
    p.split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// A token's project list, trimmed: each one a project id (no comma, the
/// stored separator), at most 100.
fn token_projects(p: &[String]) -> Result<Vec<String>> {
    if p.len() > 100 {
        return Err(MetaError::Invalid("a token names at most 100 projects"));
    }
    let mut out: Vec<String> = Vec::with_capacity(p.len());
    for id in p.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if id.contains(',') || id.len() > 100 {
            return Err(MetaError::Invalid("invalid project id"));
        }
        if !out.iter().any(|x| x == id) {
            out.push(id.to_owned());
        }
    }
    if out.is_empty() {
        return Err(MetaError::Invalid(NO_PROJECT));
    }
    Ok(out)
}

/// An empty list is refused, never read as every project.
const NO_PROJECT: &str = "name at least one project, or leave `projects` out for every project";

/// May a token of `scope` on `projects` (`None`: every project) belong to
/// an owner with `rights`? The token's projects must be among the owner's
/// (a token for every project needs an owner who sees every project), and
/// only an admin holds an `admin` token. Only an admin or an App
/// maintainer holds a `write` token; a viewer, `read` at most (#844,
/// replacing #807's write token for viewers). Only an admin holds an
/// [`ERASE`] token, of one project (D-300).
fn within(scope: &str, projects: Option<&[String]>, rights: &Rights) -> Result<()> {
    if rights.disabled {
        return Err(MetaError::Invalid(
            "the owner is disabled: enable them first",
        ));
    }
    if scope == "admin" && !rights.admin {
        return Err(MetaError::Invalid("only an admin may own an admin token"));
    }
    if scope == ERASE {
        if projects.is_none_or(|p| p.len() != 1) {
            return Err(MetaError::Invalid(
                "an erase token is for exactly one project: name it",
            ));
        }
        if !rights.admin {
            return Err(MetaError::Invalid("only an admin may own an erase token"));
        }
    }
    if projects.is_some_and(<[String]>::is_empty) && (rights.admin || rights.viewer) {
        return Err(MetaError::Invalid(NO_PROJECT));
    }
    if scope == "write" && rights.viewer {
        return Err(MetaError::Invalid(
            "only an admin or an app maintainer may own a write token: make the viewer an app maintainer first",
        ));
    }
    match (&rights.projects, projects) {
        (None, _) => Ok(()),
        (Some(_), None) => Err(MetaError::Invalid(
            "a token for every project needs an owner who sees every project",
        )),
        (Some(own), Some(p)) if p.iter().all(|x| own.contains(x)) => Ok(()),
        (Some(_), Some(_)) => Err(MetaError::Invalid(
            "the token's projects must be among the projects its owner sees",
        )),
    }
}

/// The token as it may act now, bounded by its owner's rights read in the
/// same query (`user`: the owner's row exists): `None` when the owner is
/// disabled or gone. A token without owner, or the instance owner's, acts
/// as stored.
fn bounded(
    mut t: ApiToken,
    user: bool,
    role: Option<&str>,
    projects: Option<String>,
    disabled: Option<i64>,
) -> Option<ApiToken> {
    if matches!(t.owner.as_deref(), None | Some(OWNER)) {
        return Some(t);
    }
    if !user || disabled != Some(0) {
        return None;
    }
    if t.scope == "admin" && role != Some("admin") {
        t.scope = "write".to_owned();
    }
    // A viewer's token reads only (#844): a write token made for a viewer
    // before App maintainers existed stops writing until an admin makes
    // its owner an App maintainer.
    if t.scope == "write" && role == Some("viewer") {
        t.scope = "read".to_owned();
    }
    // Nor does one that erases people, once its owner is no admin (D-300).
    if t.scope == ERASE && role != Some("admin") {
        t.projects = Some(Vec::new());
    }
    if let Some(own) = projects.as_deref().map(split_projects) {
        t.projects = Some(match t.projects.take() {
            None => own,
            Some(p) => p.into_iter().filter(|x| own.contains(x)).collect(),
        });
    }
    Some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A token that only erases people (D-300): one project, an admin's.
    #[test]
    fn an_erase_token_names_one_project_and_belongs_to_an_admin() {
        let m = Meta::in_memory().unwrap();
        let ids = |p: &[&str]| p.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let made = |projects: Option<&[String]>, owner: &str| {
            m.create_api_token(ERASE, projects, "leavers", owner)
        };
        assert!(made(None, OWNER).is_err());
        assert!(made(Some(&[]), OWNER).is_err());
        assert!(made(Some(&ids(&["a", "b"])), OWNER).is_err());
        let who = |name: &str| format!("{name}{}example.org", '@');
        let viewer = m.upsert_user(&who("v"), "viewer", None).unwrap();
        let maintainer = m
            .upsert_user(&who("m"), "maintainer", Some(&ids(&["a"])))
            .unwrap();
        let admin = m.upsert_user(&who("a"), "admin", None).unwrap();
        m.upsert_user(&who("b"), "admin", None).unwrap();
        for owner in [&viewer.id, &maintainer.id] {
            assert!(made(Some(&ids(&["a"])), owner).is_err());
        }
        let (t, plain) = made(Some(&ids(&["a"])), &admin.id).unwrap();
        let now = || m.api_token(&plain, None).unwrap().unwrap().projects;
        assert_eq!(now(), Some(ids(&["a"])));
        assert!(m.assign_api_token(&t.id, &maintainer.id).is_err());
        // Its owner is no admin any more: it reaches nothing.
        m.upsert_user(&who("a"), "maintainer", Some(&ids(&["a"])))
            .unwrap();
        assert_eq!(now(), Some(Vec::new()));
    }

    /// The disk is full: a token still says who holds it.
    #[test]
    fn a_token_whose_last_use_cannot_be_written_works() {
        let m = Meta::in_memory().unwrap();
        let (_, plain) = m.create_api_token("read", None, "x", OWNER).unwrap();
        m.with(|c| Ok(c.execute_batch("PRAGMA query_only = 1")?))
            .unwrap();
        assert!(m.api_token(&plain, None).unwrap().is_some());
    }

    /// A token made before owners existed (#807): it keeps working as
    /// stored, and an admin may assign it within the owner's bounds.
    #[test]
    fn a_token_without_owner_keeps_working_until_assigned() {
        let m = Meta::in_memory().unwrap();
        let (t, plain) = m.create_api_token("write", None, "old", OWNER).unwrap();
        m.with(|c| {
            c.execute("UPDATE api_tokens SET owner = NULL", [])?;
            Ok(())
        })
        .unwrap();
        let used = m.api_token(&plain, None).unwrap().unwrap();
        assert!(used.owner.is_none() && used.projects.is_none());
        let viewer = m
            .upsert_user("vic@example.org", "viewer", Some(&["a".to_owned()]))
            .unwrap();
        assert!(m.assign_api_token(&t.id, &viewer.id).is_err());
        let given = m.assign_api_token(&t.id, OWNER).unwrap().unwrap();
        assert_eq!(given.owner.as_deref(), Some(OWNER));
        assert!(m.api_token(&plain, None).unwrap().is_some());
    }
}
