//! Each person chooses to receive the weekly digest by email (#1446,
//! D-436): `digest.subscribe` and `digest.unsubscribe`, for the caller
//! alone. An admin cannot subscribe somebody else, and the admin token,
//! which is nobody, cannot subscribe.
//!
//! What is stored says that they asked. Whether they may still read the
//! project is checked each time an email goes out ([`readers`]).

use openlens_meta::{Meta, MetaError, User};
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};

/// Why the caller cannot choose: nobody has no address.
const NOBODY: &str = "the digest is emailed to a member of the team, and the admin token is nobody: sign in as yourself, or use an API token that belongs to you";
/// The caller's address is in the settings of the server.
const BY_SETTINGS: &str =
    "the server's settings (OPENLENS_DIGEST_TO) also send it to you, for every project";

/// Whether the server can email the digest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mail {
    /// It can.
    Ready,
    /// No mail server is set.
    #[default]
    NoServer,
    /// A mail server is set, and no address to send from.
    NoSender,
}

impl Mail {
    /// What to set on the server, for who runs it; none when it is ready.
    #[must_use]
    pub const fn to_set(self) -> Option<&'static str> {
        match self {
            Self::Ready => None,
            Self::NoServer => {
                Some("no email goes out until OPENLENS_SMTP_URL is set on the server")
            }
            Self::NoSender => {
                Some("no email goes out until OPENLENS_DIGEST_FROM is set on the server")
            }
        }
    }
}

/// The input of both commands.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmailInput {
    /// Project id.
    pub project: String,
}

/// What the caller receives now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Emailed {
    /// Project id.
    pub project: String,
    /// They asked for this project's digest every Monday.
    pub subscribed: bool,
    /// What else decides whether an email comes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<&'static str>,
}

fn stored(e: MetaError) -> Error {
    Error::Storage(e.to_string())
}

/// Whether `u` may read `project` now.
fn may_read(u: &User, project: &str) -> bool {
    let sees = |all: &Vec<String>| all.iter().any(|p| p == project);
    !u.disabled && u.projects.as_ref().is_none_or(sees)
}

/// Who asked for the digest of `project` and may read it now: nobody whose
/// sign-in is disabled, who was removed or who no longer sees the project.
///
/// # Errors
/// The store.
pub fn readers(meta: &Meta, project: &str) -> Result<Vec<User>, MetaError> {
    let asked = meta.digest_readers(project)?;
    if asked.is_empty() {
        return Ok(Vec::new());
    }
    let mut all = meta.users()?;
    all.retain(|u| asked.contains(&u.id) && may_read(u, project));
    Ok(all)
}

/// Every address the digest of `project` goes to: `by_settings`, the list of
/// the server, then the people who asked for it.
#[must_use]
pub fn addresses(
    meta: &Meta,
    mail: Mail,
    mut by_settings: Vec<String>,
    project: &str,
) -> Vec<String> {
    if mail == Mail::Ready {
        let asked = readers(meta, project).unwrap_or_default();
        by_settings.extend(asked.into_iter().map(|u| u.email));
    }
    by_settings
}

/// The caller, when they are a member of the team.
///
/// # Errors
/// The store.
pub fn person(meta: &Meta, caller: &Caller) -> Result<Option<User>, MetaError> {
    match caller.user.as_deref() {
        Some(id) => meta.user(id),
        None => Ok(None),
    }
}

/// Store the caller's choice.
async fn choose<H: Host>(
    host: &H,
    caller: &Caller,
    project: &str,
    on: bool,
) -> Result<Emailed, Error> {
    let p = host.project(project).await.ok_or(Error::NotFound)?;
    if !caller.may_see(&p.id) {
        return Err(Error::NotFound);
    }
    let me = person(host.meta(), caller).map_err(stored)?;
    let me = me.ok_or_else(|| Error::Invalid(NOBODY.to_owned()))?;
    if !may_read(&me, &p.id) {
        return Err(Error::NotFound);
    }
    host.meta()
        .set_digest_reader(&p.id, &me.id, on)
        .map_err(stored)?;
    let by_settings = crate::owners::receives(&me, &host.digest_to());
    let notes = [
        host.digest_mail().to_set().filter(|_| on),
        by_settings.then_some(BY_SETTINGS),
    ];
    Ok(Emailed {
        project: p.id,
        subscribed: on,
        notes: notes.into_iter().flatten().collect(),
    })
}

/// `digest.subscribe`: email me the digest of this project every Monday.
pub struct Subscribe;

impl Command for Subscribe {
    const NAME: &'static str = "digest.subscribe";
    const ACCESS: Access = Access::Read;
    type Input = EmailInput;
    type Output = Emailed;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: Self::Input,
    ) -> Result<Self::Output, Error> {
        choose(host, caller, &input.project, true).await
    }
}

/// `digest.unsubscribe`: stop.
pub struct Unsubscribe;

impl Command for Unsubscribe {
    const NAME: &'static str = "digest.unsubscribe";
    const ACCESS: Access = Access::Read;
    type Input = EmailInput;
    type Output = Emailed;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: Self::Input,
    ) -> Result<Self::Output, Error> {
        choose(host, caller, &input.project, false).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digest_goes_to_those_who_asked_and_may_still_read_the_project() {
        let m = Meta::in_memory().unwrap();
        let shop = m.create_project("Shop", None).unwrap().id;
        let only = [shop.clone()];
        let person = |name: &str| {
            let email = format!("{name}\u{40}example.com");
            m.upsert_user(&email, "viewer", Some(&only)).unwrap()
        };
        let (ana, bo, cy, _dee) = (person("ana"), person("bo"), person("cy"), person("dee"));
        for u in [&ana, &bo, &cy] {
            m.set_digest_reader(&shop, &u.id, true).unwrap();
        }
        let now = || -> Vec<String> {
            let all = readers(&m, &shop).unwrap();
            all.into_iter().map(|u| u.id).collect()
        };
        assert_eq!(now().len(), 3, "and not who did not ask");
        m.set_user_disabled(&bo.id, true).unwrap();
        let elsewhere = ["elsewhere".to_owned()];
        m.upsert_user(&cy.email, "viewer", Some(&elsewhere))
            .unwrap();
        assert_eq!(now(), std::slice::from_ref(&ana.id));

        // The handbook counts them when the server can send, and only then.
        let list = vec!["boss".to_owned()];
        let to = addresses(&m, Mail::Ready, list.clone(), &shop);
        assert_eq!(to, ["boss".to_owned(), ana.email.clone()]);
        assert!(crate::owners::receives(&ana, &to));
        assert_eq!(addresses(&m, Mail::NoSender, list.clone(), &shop), list);

        m.delete_user(&ana.id).unwrap();
        assert!(now().is_empty());
    }
}
