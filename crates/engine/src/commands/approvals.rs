//! Approval requests (#804, D-130): the agent prepares, a person approves
//! in one click. An agent files a request holding one fully prepared
//! engine command from a fixed allow-list ([`ALLOWED`]), only what makes
//! something public or sends data outside: the status pages, an alert
//! channel without its key or headers, sending announcements, the mood
//! check, a standing order (which no token may approve, #1090), the
//! project's GitHub repository (D-254). The input
//! is checked by the target command's own checks when it is filed, and
//! again when it is approved. Only an instance admin (admin of every
//! project) lists and decides requests.
//!
//! The person sees a sentence the server wrote from the command and its
//! input, never the agent's text; the agent's `why` comes below it, as
//! quoted plain text of at most [`MAX_WHY`] characters. Approving runs
//! the command as the person; declining drops it. A request is run at
//! most once. Every approval and decline is audited by the front end, as
//! the person, with the requesting token in the detail.
//!
//! Bounds: at most [`MAX_PENDING`] pending requests per project, one per
//! command and target (a newer one replaces the older), each gone after
//! [`EXPIRY_DAYS`] days. Nothing is approved automatically, and there is
//! no "approve all".

use openlens_meta::Meta;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Access, Caller, Command, Error, Host};

mod allowed;
pub use allowed::ALLOWED;

/// Pending requests a project holds at most.
pub const MAX_PENDING: usize = 20;
/// Days a request waits before it is gone.
pub const EXPIRY_DAYS: i64 = 7;
/// The longest `why`, in characters.
pub const MAX_WHY: usize = 300;
/// The largest input, in bytes of JSON.
const MAX_INPUT: usize = 8 * 1024;
/// Requests listed across projects at most (`onboarding`).
const MAX_WAITING: usize = 50;
/// The project setting holding the pending requests.
const SETTING: &str = "approvals";

/// A pending request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// Its id (random, 16 hex characters).
    pub id: String,
    /// The command it runs, from [`ALLOWED`].
    pub command: String,
    /// What it is about (a host, `page`, `settings`…): one pending
    /// request per command and target.
    pub target: String,
    /// The command's input, as checked and as it will run.
    pub input: Value,
    /// What approving does, in one sentence written by the server.
    pub description: String,
    /// The agent's reason: untrusted plain text, at most [`MAX_WHY`]
    /// characters.
    pub why: String,
    /// Who filed it, as the audit log names them (the token and its
    /// owner).
    pub requested_by: String,
    /// When it was filed (Unix seconds).
    pub requested_at: i64,
    /// When it is gone if nobody decides (Unix seconds).
    pub expires_at: i64,
}

/// The requests of the stored `json` still waiting at `now`, oldest first.
fn waiting_in(json: Option<&str>, now: i64) -> Result<Vec<Request>, Error> {
    let mut list: Vec<Request> = match json.filter(|j| !j.is_empty()) {
        Some(j) => serde_json::from_str(j).map_err(|e| {
            Error::Storage(format!("the stored approval requests cannot be read: {e}"))
        })?,
        None => Vec::new(),
    };
    list.retain(|r| r.expires_at > now);
    list.sort_by_key(|r| r.requested_at);
    Ok(list)
}

/// The pending requests of `project` at `now`, oldest first.
///
/// # Errors
/// They cannot be read: that is not a project without any.
pub fn pending(meta: &Meta, project: &str, now: i64) -> Result<Vec<Request>, Error> {
    let json = meta
        .project_setting(project, SETTING)
        .map_err(|e| Error::Storage(e.to_string()))?;
    waiting_in(json.as_deref(), now)
}

/// Change the pending requests as they are now and store them, with no
/// other write in between: two approvals of the same request cannot both
/// run it. A list that cannot be read is left as it is.
fn edit<T>(
    meta: &Meta,
    project: &str,
    now: i64,
    change: impl FnOnce(&mut Vec<Request>) -> Result<T, Error>,
) -> Result<T, Error> {
    let edited = |json: Option<String>| -> Result<(String, T), Error> {
        let mut list = waiting_in(json.as_deref(), now)?;
        let out = change(&mut list)?;
        let json = serde_json::to_string(&list).map_err(|e| Error::Storage(e.to_string()))?;
        Ok((json, out))
    };
    meta.edit_project_setting(project, SETTING, edited)
        .map_err(|e| Error::Storage(e.to_string()))?
}

/// Store `r`, replacing a pending request for the same command and
/// target. Whether one was replaced.
fn file(meta: &Meta, project: &str, r: Request, now: i64) -> Result<bool, Error> {
    edit(meta, project, now, |list| {
        let before = list.len();
        list.retain(|x| !(x.command == r.command && x.target == r.target));
        let replaced = list.len() < before;
        if list.len() >= MAX_PENDING {
            return Err(Error::Invalid(format!(
                "{MAX_PENDING} requests already wait for a person in this project: ask them to approve or decline those first"
            )));
        }
        list.push(r);
        Ok(replaced)
    })
}

/// Remove the request `id` of `project`: only the caller that removes it
/// may run it.
fn take(meta: &Meta, project: &str, id: &str, now: i64) -> Result<(), Error> {
    edit(meta, project, now, |list| {
        let before = list.len();
        list.retain(|r| r.id != id);
        if list.len() == before {
            return Err(Error::Invalid("this request was already decided".into()));
        }
        Ok(())
    })
}

/// The agent's reason, checked: plain text on one line, at most
/// [`MAX_WHY`] characters.
fn check_why(raw: &str) -> Result<String, Error> {
    let why: String = raw
        .trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if why.chars().count() > MAX_WHY {
        return Err(Error::Invalid(format!("why: at most {MAX_WHY} characters")));
    }
    Ok(why)
}

/// Where a person approves the project's requests.
fn approve_at(project: &str) -> String {
    format!("/p/{project}/setup")
}

/// The input of `approvals.request`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RequestInput {
    /// Project id.
    pub project: String,
    /// The command to run once approved, from [`ALLOWED`].
    pub command: String,
    /// Its input, as the command takes it (without `project`, which is
    /// the request's).
    #[serde(default)]
    pub input: Value,
    /// Why, for the person: plain text, at most [`MAX_WHY`] characters.
    #[serde(default)]
    pub why: String,
    /// Who files it, as the audit log names them (set by the adapter,
    /// never by the agent).
    #[serde(default)]
    pub requested_by: String,
}

/// What `approvals.request` returns.
#[derive(Debug, Clone, Serialize)]
pub struct Filed {
    /// The request as stored.
    pub request: Request,
    /// It replaced a pending request for the same command and target.
    pub replaced: bool,
    /// Where the person approves it: send them there.
    pub approve_at: String,
}

/// `approvals.request`: file a request for a person to approve. Refused
/// for a command off the list, an input its own checks refuse, or an
/// input holding a secret.
pub struct File;

impl Command for File {
    const NAME: &'static str = "approvals.request";
    const ACCESS: Access = Access::Write;
    type Input = RequestInput;
    type Output = Filed;

    async fn run<H: Host>(host: &H, _: &Caller, i: RequestInput) -> Result<Filed, Error> {
        let p = host.project(&i.project).await.ok_or(Error::NotFound)?;
        let command = i.command.trim();
        if !ALLOWED.contains(&command) {
            return Err(Error::Invalid(format!(
                "`{}` cannot be requested: a request holds one of {}",
                command.chars().take(64).collect::<String>(),
                ALLOWED.join(", ")
            )));
        }
        if !i.input.is_object() {
            return Err(Error::Invalid(
                "input: a JSON object, the command's own input".into(),
            ));
        }
        if serde_json::to_string(&i.input).map_or(usize::MAX, |s| s.len()) > MAX_INPUT {
            return Err(Error::Invalid("input: at most 8 KB".into()));
        }
        if let Some(k) = allowed::secret_in(&i.input) {
            return Err(Error::Invalid(format!(
                "`{}` is a secret: a person sets it on the dashboard. File the request without it",
                k.chars().take(64).collect::<String>()
            )));
        }
        let why = check_why(&i.why)?;
        let ready = allowed::prepare(host, &p, command, &i.input)?;
        let now = chrono::Utc::now().timestamp();
        let by = match i.requested_by.trim() {
            "" => "an agent",
            by => by,
        };
        let request = Request {
            id: host.random_hex(8),
            command: command.to_owned(),
            target: ready.target,
            input: ready.input,
            description: ready.description,
            why,
            requested_by: by.chars().take(200).collect(),
            requested_at: now,
            expires_at: now + EXPIRY_DAYS * 86_400,
        };
        let replaced = file(host.meta(), &p.id, request.clone(), now)?;
        Ok(Filed {
            request,
            replaced,
            approve_at: approve_at(&p.id),
        })
    }
}

/// The input of `approvals.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
}

/// What `approvals.list` returns.
#[derive(Debug, Clone, Serialize)]
pub struct Listing {
    /// The pending requests, oldest first.
    pub requests: Vec<Request>,
    /// Where a person approves them.
    pub approve_at: String,
}

/// `approvals.list`: the project's pending requests, oldest first. An
/// instance admin's (an admin of every project, or the admin token):
/// project-limited admins and viewers see no request.
pub struct List;

impl Command for List {
    const NAME: &'static str = "approvals.list";
    const ACCESS: Access = Access::Admin;
    type Input = ListInput;
    type Output = Listing;

    async fn run<H: Host>(host: &H, _: &Caller, i: ListInput) -> Result<Listing, Error> {
        let p = host.project(&i.project).await.ok_or(Error::NotFound)?;
        Ok(Listing {
            requests: pending(host.meta(), &p.id, chrono::Utc::now().timestamp())?,
            approve_at: approve_at(&p.id),
        })
    }
}

/// A person's decision on a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    /// Run the command.
    Approve,
    /// Drop the request; nothing changes.
    Decline,
}

/// The input of `approvals.decide`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecideInput {
    /// Project id.
    pub project: String,
    /// The request's id.
    pub id: String,
    /// Approve or decline.
    pub decision: Decision,
}

/// What `approvals.decide` returns.
#[derive(Debug, Clone, Serialize)]
pub struct Decided {
    /// The request, now gone.
    pub request: Request,
    /// The decision.
    pub decision: Decision,
    /// What was done, in one sentence.
    pub outcome: String,
}

/// `approvals.decide`: a person approves (the command runs, as them,
/// after its input is checked again) or declines a pending request. A
/// request that no longer applies is removed, and the answer says why.
pub struct Decide;

impl Command for Decide {
    const NAME: &'static str = "approvals.decide";
    const ACCESS: Access = Access::Admin;
    type Input = DecideInput;
    type Output = Decided;

    async fn run<H: Host>(host: &H, caller: &Caller, i: DecideInput) -> Result<Decided, Error> {
        let p = host.project(&i.project).await.ok_or(Error::NotFound)?;
        let meta = host.meta();
        let now = chrono::Utc::now().timestamp();
        let request = pending(meta, &p.id, now)?
            .into_iter()
            .find(|r| r.id == i.id)
            .ok_or_else(|| {
                Error::Invalid(
                    "no such request waits: it was decided, replaced by a newer one or it expired"
                        .into(),
                )
            })?;
        if i.decision == Decision::Decline {
            take(meta, &p.id, &request.id, now)?;
            return Ok(Decided {
                request,
                decision: i.decision,
                outcome: "Declined: nothing was changed.".into(),
            });
        }
        // Before the request is taken: a refused caller spends nothing.
        allowed::may_approve(caller, &request.command)?;
        // The state may have changed since it was filed.
        if let Err(e) = allowed::prepare(host, &p, &request.command, &request.input) {
            take(meta, &p.id, &request.id, now)?;
            return Err(Error::Invalid(format!(
                "this request no longer applies ({e}), so it was removed. Your agent can file a new one"
            )));
        }
        take(meta, &p.id, &request.id, now)?;
        let outcome = allowed::run(host, caller, &request.command, &request.input).await?;
        Ok(Decided {
            request,
            decision: i.decision,
            outcome,
        })
    }
}

/// A pending request as `onboarding` lists it (#804): the project, and
/// where the person approves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Waiting {
    /// The project.
    pub project: String,
    /// The request's id.
    pub id: String,
    /// The command.
    pub command: String,
    /// What approving does.
    pub description: String,
    /// When it is gone if nobody decides (Unix seconds).
    pub expires_at: i64,
    /// Where the person approves it.
    pub approve_at: String,
}

/// The pending requests of `projects` at `now`, oldest first per project,
/// at most 50 in all, and the projects whose requests cannot be read
/// (`approvals.list` says why).
#[must_use]
pub fn waiting(meta: &Meta, projects: &[&str], now: i64) -> (Vec<Waiting>, Vec<String>) {
    let (mut out, mut unread) = (Vec::new(), Vec::new());
    for p in projects {
        match pending(meta, p, now) {
            Ok(list) => out.extend(list.into_iter().map(|r| Waiting {
                project: (*p).to_owned(),
                id: r.id,
                command: r.command,
                description: r.description,
                expires_at: r.expires_at,
                approve_at: approve_at(p),
            })),
            Err(_) => unread.push((*p).to_owned()),
        }
    }
    out.truncate(MAX_WAITING);
    (out, unread)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(id: &str) -> Request {
        Request {
            id: id.into(),
            command: "mood.set".into(),
            target: id.into(),
            input: Value::Null,
            description: String::new(),
            why: String::new(),
            requested_by: "an agent".into(),
            requested_at: 1,
            expires_at: 100,
        }
    }

    /// A list that cannot be read is not an empty one: a new request does
    /// not replace those waiting.
    #[test]
    fn unreadable_requests_are_not_replaced() {
        let meta = Meta::in_memory().unwrap();
        let p = meta.create_project("shop", None).unwrap().id;
        file(&meta, &p, request("a"), 10).unwrap();
        file(&meta, &p, request("b"), 10).unwrap();
        take(&meta, &p, "a", 10).unwrap();
        assert!(matches!(take(&meta, &p, "a", 10), Err(Error::Invalid(_))));
        assert_eq!(pending(&meta, &p, 10).unwrap().len(), 1);

        meta.set_project_setting(&p, SETTING, "[{").unwrap();
        let refused = file(&meta, &p, request("c"), 10);
        assert!(matches!(refused, Err(Error::Storage(_))));
        assert!(pending(&meta, &p, 10).is_err());
        let left = meta.project_setting(&p, SETTING).unwrap();
        assert_eq!(left.as_deref(), Some("[{"));
    }

    #[test]
    fn a_project_that_cannot_be_read_is_named_not_left_out() {
        let meta = Meta::in_memory().unwrap();
        let shop = meta.create_project("shop", None).unwrap().id;
        let blog = meta.create_project("blog", None).unwrap().id;
        file(&meta, &shop, request("a"), 10).unwrap();
        let ids = [blog.as_str(), shop.as_str()];
        assert!(waiting(&meta, &ids, 10).1.is_empty());
        meta.set_project_setting(&blog, SETTING, "[{").unwrap();
        let (list, unread) = waiting(&meta, &ids, 10);
        assert_eq!(list.len(), 1, "the other project's requests still show");
        assert_eq!(unread, [blog]);
    }

    #[test]
    fn the_reason_is_one_bounded_line() {
        assert_eq!(check_why(" two\nlines ").unwrap(), "two lines");
        assert!(check_why(&"x".repeat(MAX_WHY)).is_ok());
        assert!(check_why(&"x".repeat(MAX_WHY + 1)).is_err());
    }
}
