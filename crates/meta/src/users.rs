//! Dashboard users and their accounts. Moved out of lib.rs as is (#307).

use super::*;

/// The roles a team member may have (#844): an App maintainer is always
/// limited to a list of projects, empty at first when they will create
/// their app's project themselves (#841); one who sees every project is
/// an admin.
fn check_role(role: &str, projects: Option<&[String]>) -> Result<()> {
    match role {
        "admin" | "viewer" => Ok(()),
        "maintainer" if projects.is_some() => Ok(()),
        "maintainer" => Err(MetaError::Invalid(
            "an app maintainer sees a list of projects, never all of them",
        )),
        _ => Err(MetaError::Invalid(
            "role must be admin, maintainer or viewer",
        )),
    }
}

/// Why the only enabled admin keeps the role.
const LAST_ADMIN: &str = "the last admin must stay an admin";

/// An email as it is stored: trimmed and lowercased.
fn check_email(email: &str) -> Result<String> {
    let email = email.trim().to_lowercase();
    if email.len() > 200 || !email.contains('@') || email.chars().any(char::is_whitespace) {
        return Err(MetaError::Invalid("invalid email"));
    }
    Ok(email)
}

/// A display name, trimmed; none when blank.
fn check_name(name: Option<&str>) -> Result<Option<&str>> {
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    if name.is_some_and(|n| n.chars().count() > 80) {
        return Err(MetaError::Invalid("name must be at most 80 characters"));
    }
    Ok(name)
}

/// A time zone name's characters; whether the zone exists is the caller's
/// to check.
fn check_zone(timezone: Option<&str>) -> Result<()> {
    if let Some(tz) = timezone
        && (tz.is_empty()
            || tz.len() > 64
            || !tz
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_+-".contains(&b)))
    {
        return Err(MetaError::Invalid(
            "time zone must be an IANA name like Europe/Paris",
        ));
    }
    Ok(())
}

/// A project list as `users.projects` stores it.
fn join_projects(p: &[String]) -> String {
    p.iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(",")
}

/// What [`Meta::change_user`] stores: the whole profile, then, when given,
/// whether sign-in is disabled and the time zone.
#[derive(Debug, Clone, Copy)]
pub struct UserChange<'a> {
    /// The display name; `None` or blank removes it.
    pub name: Option<&'a str>,
    /// The email.
    pub email: &'a str,
    /// `admin`, `maintainer` or `viewer`.
    pub role: &'a str,
    /// The projects they see (`None`: all).
    pub projects: Option<&'a [String]>,
    /// Disable (`true`) or enable sign-in; `None` leaves it.
    pub disabled: Option<bool>,
    /// The time zone, blank to clear it; `None` leaves it.
    pub timezone: Option<&'a str>,
    /// Unlink their account at the provider at this time
    /// ([`Meta::unlink_oidc`]); `None` leaves it.
    pub unlink_at: Option<i64>,
}

impl Meta {
    /// Invite or update a user. `role` is `admin`, `maintainer` (an App
    /// maintainer, #844: always limited to projects) or `viewer`;
    /// `projects` limits what they see (`None`: all).
    pub fn upsert_user(
        &self,
        email: &str,
        role: &str,
        projects: Option<&[String]>,
    ) -> Result<User> {
        self.invite_user(email, None, role, projects)
    }

    /// [`Meta::upsert_user`] with a display name (`None` or blank: the one
    /// they have). Refuses to demote the last admin, and to invite someone
    /// whose sign-in is disabled. A new user gets a random id, never one
    /// used before (D-273); one who exists keeps theirs.
    pub fn invite_user(
        &self,
        email: &str,
        name: Option<&str>,
        role: &str,
        projects: Option<&[String]>,
    ) -> Result<User> {
        let email = check_email(email)?;
        let name = check_name(name)?;
        check_role(role, projects)?;
        let projects = projects.map(join_projects);
        self.with(|c| {
            let known: Option<(String, i64)> = c
                .query_row(
                    "SELECT id, disabled FROM users WHERE email = ?1",
                    [&email],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((id, disabled)) = &known {
                if *disabled != 0 {
                    return Err(MetaError::Invalid(
                        "the user with that email is disabled: enable their sign-in first",
                    ));
                }
                if role != "admin" && Self::last_admin(c, id)? {
                    return Err(MetaError::Invalid(LAST_ADMIN));
                }
            }
            let id = known.map_or_else(|| format!("u_{}", token(20)), |(id, _)| id);
            c.execute(
                "INSERT INTO users (id, email, role, projects, created_at, name) VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                 ON CONFLICT(email) DO UPDATE SET role = excluded.role, projects = excluded.projects, \
                 name = COALESCE(excluded.name, name)",
                params![id, email, role, projects, Utc::now().to_rfc3339(), name],
            )?;
            Ok(c.query_row(
                &format!("{USER_SELECT} WHERE email = ?1"),
                [&email],
                user_from_row,
            )?)
        })
    }

    /// Store a user's password hash (#428; the hash is made by the caller,
    /// never the password itself), and when it was set.
    pub fn set_password_hash(&self, id: &str, hash: &str, at: i64) -> Result<bool> {
        self.with(|c| {
            Ok(c.execute(
                "UPDATE users SET password_hash = ?2, password_at = ?3 WHERE id = ?1",
                params![id, hash, at],
            )? == 1)
        })
    }

    /// Drop a user's password and second factor (#428, #440, an admin's
    /// reset), and the sign-in links they had: they sign in with a new
    /// one-time link and set a new one; sessions issued before `at` end.
    pub fn clear_password(&self, id: &str, at: i64) -> Result<bool> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute("DELETE FROM login_links WHERE user_id = ?1", [id])?;
            let done = tx.execute(
                "UPDATE users SET password_hash = NULL, password_at = ?2, totp_secret = NULL, \
                 totp_at = NULL, totp_step = NULL, totp_recovery = NULL WHERE id = ?1",
                params![id, at],
            )? == 1;
            tx.commit()?;
            Ok(done)
        })
    }

    /// Record that the user signed out at `at` (unix seconds, SEC-G): every
    /// session issued until then stops working.
    pub fn set_signed_out_at(&self, id: &str, at: i64) -> Result<bool> {
        self.with(|c| {
            Ok(c.execute(
                "UPDATE users SET signed_out_at = ?2 WHERE id = ?1",
                params![id, at],
            )? == 1)
        })
    }

    /// When the user last signed out (SEC-G), if ever.
    pub fn signed_out_at(&self, id: &str) -> Result<Option<i64>> {
        self.with(|c| {
            Ok(
                c.query_row("SELECT signed_out_at FROM users WHERE id = ?1", [id], |r| {
                    r.get::<_, Option<i64>>(0)
                })
                .optional()?
                .flatten(),
            )
        })
    }

    /// When the user's password last changed or was reset (sessions issued
    /// before that are refused), with or without a password now.
    pub fn password_changed_at(&self, id: &str) -> Result<Option<i64>> {
        self.with(|c| {
            Ok(
                c.query_row("SELECT password_at FROM users WHERE id = ?1", [id], |r| {
                    r.get::<_, Option<i64>>(0)
                })
                .optional()?
                .flatten(),
            )
        })
    }

    /// A user's password hash and when it was set, if they have one.
    pub fn password_of(&self, id: &str) -> Result<Option<(String, i64)>> {
        self.with(|c| {
            Ok(c
                .query_row(
                    "SELECT password_hash, password_at FROM users WHERE id = ?1 AND password_hash IS NOT NULL",
                    [id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0))),
                )
                .optional()?)
        })
    }

    /// Does any account have a password (the login page then leads with it)?
    pub fn any_password(&self) -> Result<bool> {
        self.with(|c| {
            Ok(c.prepare(
                "SELECT 1 FROM users WHERE password_hash IS NOT NULL AND disabled = 0 LIMIT 1",
            )?
            .exists([])?)
        })
    }

    /// One user by id.
    pub fn user(&self, id: &str) -> Result<Option<User>> {
        self.read(|c| {
            Ok(
                c.query_row(&format!("{USER_SELECT} WHERE id = ?1"), [id], user_from_row)
                    .optional()?,
            )
        })
    }

    /// One user by email (case-insensitive).
    pub fn user_by_email(&self, email: &str) -> Result<Option<User>> {
        let email = email.trim().to_lowercase();
        self.read(|c| {
            Ok(c.query_row(
                &format!("{USER_SELECT} WHERE email = ?1"),
                [&email],
                user_from_row,
            )
            .optional()?)
        })
    }

    /// Every user, by email.
    pub fn users(&self) -> Result<Vec<User>> {
        self.read(|c| {
            let mut st = c.prepare(&format!("{USER_SELECT} ORDER BY email"))?;
            let rows = st
                .query_map([], user_from_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// Would removing admin rights from `id` leave no enabled admin among
    /// the users? (The owner, holding the admin token, always remains.)
    fn last_admin(c: &Connection, id: &str) -> Result<bool> {
        let me: Option<(String, i64)> = c
            .query_row(
                "SELECT role, disabled FROM users WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if !matches!(me, Some((ref r, 0)) if r == "admin") {
            return Ok(false);
        }
        let others: i64 = c.query_row(
            "SELECT count(*) FROM users WHERE role = 'admin' AND disabled = 0 AND id <> ?1",
            [id],
            |r| r.get(0),
        )?;
        Ok(others == 0)
    }

    /// Change a user's name, email, role and projects (the id stays, so
    /// sessions survive an email change). Refuses to demote the last admin.
    pub fn update_user(
        &self,
        id: &str,
        name: Option<&str>,
        email: &str,
        role: &str,
        projects: Option<&[String]>,
    ) -> Result<Option<User>> {
        self.change_user(
            id,
            &UserChange {
                name,
                email,
                role,
                projects,
                disabled: None,
                timezone: None,
                unlink_at: None,
            },
        )
    }

    /// Change a user all at once: when a part is refused, nothing is
    /// stored. `None` for an unknown user.
    pub fn change_user(&self, id: &str, u: &UserChange<'_>) -> Result<Option<User>> {
        let email = check_email(u.email)?;
        check_role(u.role, u.projects)?;
        let name = check_name(u.name)?;
        let projects = u.projects.map(join_projects);
        let zone = u.timezone.map(|t| Some(t).filter(|t| !t.is_empty()));
        check_zone(zone.flatten())?;
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            if u.role != "admin" && Self::last_admin(&tx, id)? {
                return Err(MetaError::Invalid(LAST_ADMIN));
            }
            let n = tx
                .execute(
                    "UPDATE users SET name = ?2, email = ?3, role = ?4, projects = ?5 WHERE id = ?1",
                    params![id, name, email, u.role, projects],
                )
                .map_err(|e| match e {
                    rusqlite::Error::SqliteFailure(f, _)
                        if f.code == rusqlite::ErrorCode::ConstraintViolation =>
                    {
                        MetaError::Invalid("another user has that email")
                    }
                    e => e.into(),
                })?;
            if n == 0 {
                return Ok(None);
            }
            if let Some(disabled) = u.disabled {
                set_disabled_in(&tx, id, disabled)?;
            }
            if let Some(zone) = zone {
                set_zone_in(&tx, id, zone)?;
            }
            if let Some(at) = u.unlink_at {
                unlink_in(&tx, id, at)?;
            }
            let user = tx
                .query_row(&format!("{USER_SELECT} WHERE id = ?1"), [id], user_from_row)
                .optional()?;
            tx.commit()?;
            Ok(user)
        })
    }

    /// Disable or enable sign-in. Disabling ends the user's sessions at
    /// once and drops their pending links. Refuses the last admin.
    pub fn set_user_disabled(&self, id: &str, disabled: bool) -> Result<bool> {
        self.with(|c| set_disabled_in(c, id, disabled))
    }

    /// Set (or clear, with `None`) the time zone a user reads times in.
    pub fn set_user_timezone(&self, id: &str, timezone: Option<&str>) -> Result<bool> {
        check_zone(timezone)?;
        self.with(|c| set_zone_in(c, id, timezone))
    }

    /// The user's display choices (#438): the theme (`light`, `dark`, or
    /// `None` to follow the system) and whether the sidebar is folded.
    /// `None` for an unknown user.
    pub fn user_display(&self, id: &str) -> Result<Option<(Option<String>, bool)>> {
        self.with(|c| {
            Ok(c.query_row(
                "SELECT theme, nav_folded FROM users WHERE id = ?1",
                [id],
                |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)? != 0)),
            )
            .optional()?)
        })
    }

    /// Save the user's display choices (#438). Any theme other than
    /// `light` or `dark` follows the system.
    pub fn set_user_display(
        &self,
        id: &str,
        theme: Option<&str>,
        nav_folded: bool,
    ) -> Result<bool> {
        let theme = theme.filter(|t| matches!(*t, "light" | "dark"));
        self.with(|c| {
            Ok(c.execute(
                "UPDATE users SET theme = ?2, nav_folded = ?3 WHERE id = ?1",
                params![id, theme, i64::from(nav_folded)],
            )? == 1)
        })
    }

    /// Record a successful sign-in.
    pub fn touch_sign_in(&self, id: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE users SET last_sign_in = ?2 WHERE id = ?1",
                params![id, Utc::now().to_rfc3339()],
            )?;
            Ok(())
        })
    }

    /// SEC-07: bind this user to the OIDC (issuer, subject) that just
    /// signed them in. The first sign-in records the pair; every one after
    /// must match it exactly, so a different account at the provider
    /// (even one the provider lets reuse this e-mail) cannot sign in as
    /// this user.
    pub fn bind_oidc_subject(&self, id: &str, iss: &str, sub: &str) -> Result<bool> {
        self.with(|c| {
            let bound: Option<(Option<String>, Option<String>)> = c
                .query_row(
                    "SELECT oidc_iss, oidc_sub FROM users WHERE id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            match bound {
                None => Ok(false),
                Some((None, None)) => {
                    c.execute(
                        "UPDATE users SET oidc_iss = ?2, oidc_sub = ?3 WHERE id = ?1",
                        params![id, iss, sub],
                    )?;
                    Ok(true)
                }
                Some((i, s)) => Ok(i.as_deref() == Some(iss) && s.as_deref() == Some(sub)),
            }
        })
    }

    /// Forget the account at the provider that the user signs in with
    /// ([`Self::bind_oidc_subject`]) and end their sessions at `at` (unix
    /// seconds): the next sign-in with their email binds the one it comes from.
    /// `false` when there was none.
    pub fn unlink_oidc(&self, id: &str, at: i64) -> Result<bool> {
        self.with(|c| unlink_in(c, id, at))
    }

    /// When the user's newest unused login link expires (Unix seconds), if
    /// one is pending: an invitation still open.
    pub fn pending_link(&self, id: &str) -> Result<Option<i64>> {
        self.read(|c| {
            Ok(c.query_row(
                "SELECT max(expires_at) FROM login_links WHERE user_id = ?1 AND expires_at >= ?2",
                params![id, Utc::now().timestamp()],
                |r| r.get::<_, Option<i64>>(0),
            )?)
        })
    }

    /// Drop the user's pending login links (revoke an invitation).
    pub fn revoke_links(&self, id: &str) -> Result<usize> {
        self.with(|c| Ok(c.execute("DELETE FROM login_links WHERE user_id = ?1", [id])?))
    }

    /// Remove a user (their sessions stop working at once), their links
    /// and their API tokens (#807, D-127: the owner's state wins).
    /// Refuses the last admin.
    pub fn delete_user(&self, id: &str) -> Result<bool> {
        self.with(|c| {
            if Self::last_admin(c, id)? {
                return Err(MetaError::Invalid("the last admin cannot be removed"));
            }
            c.execute("DELETE FROM login_links WHERE user_id = ?1", [id])?;
            let gone = c.execute("DELETE FROM users WHERE id = ?1", [id])? == 1;
            if gone {
                c.execute("DELETE FROM api_tokens WHERE owner = ?1", [id])?;
                // Their board visits (#1060, D-168).
                c.execute("DELETE FROM board_visits WHERE user_id = ?1", [id])?;
                // The digests they asked for (#1446, D-436).
                crate::digest_readers::forget_in(c, id)?;
            }
            Ok(gone)
        })
    }
}

/// [`Meta::set_user_disabled`], on the caller's connection.
fn set_disabled_in(c: &Connection, id: &str, disabled: bool) -> Result<bool> {
    if disabled && Meta::last_admin(c, id)? {
        return Err(MetaError::Invalid("the last admin cannot be disabled"));
    }
    if disabled {
        c.execute("DELETE FROM login_links WHERE user_id = ?1", [id])?;
    }
    Ok(c.execute(
        "UPDATE users SET disabled = ?2 WHERE id = ?1",
        params![id, i64::from(disabled)],
    )? == 1)
}

/// [`Meta::unlink_oidc`], on the caller's connection.
fn unlink_in(c: &Connection, id: &str, at: i64) -> Result<bool> {
    Ok(c.execute(
        "UPDATE users SET oidc_iss = NULL, oidc_sub = NULL, signed_out_at = ?2 \
         WHERE id = ?1 AND (oidc_iss IS NOT NULL OR oidc_sub IS NOT NULL)",
        params![id, at],
    )? == 1)
}

/// [`Meta::set_user_timezone`], on the caller's connection.
fn set_zone_in(c: &Connection, id: &str, timezone: Option<&str>) -> Result<bool> {
    Ok(c.execute(
        "UPDATE users SET timezone = ?2 WHERE id = ?1",
        params![id, timezone],
    )? == 1)
}
