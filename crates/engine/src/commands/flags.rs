//! Feature flags as commands (#508): the list Ask reads to propose a
//! change, and the switch it applies once an admin confirms. The flag
//! rules themselves are in `openlens_flags`.

use std::collections::HashSet;

use openlens_flags::{Flag, Rule};
use openlens_meta::{FlagDates, Meta};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Access, Caller, Command, Error, Host, short_hash};

mod dates;
mod effects;

pub use dates::Dates;
pub use effects::{Difference, Effect, Effects, EffectsInput, GetEffects, NoEffect, Side};

/// The project's flags, by key; unreadable rows are left out.
///
/// # Errors
/// [`Error::Storage`] when the store cannot be read: that is not a project
/// without flags.
pub fn read(meta: &Meta, project: &str) -> Result<Vec<Flag>, Error> {
    let rows = meta
        .flags(project)
        .map_err(|e| Error::Storage(e.to_string()))?;
    Ok(rows
        .iter()
        .filter_map(|j| serde_json::from_str(j).ok())
        .collect())
}

/// [`read`], for what has no way to say that the flags could not be read:
/// none then.
#[must_use]
pub fn load(meta: &Meta, project: &str) -> Vec<Flag> {
    read(meta, project).unwrap_or_default()
}

/// The mark of a flag that does not exist: who creates one sends it, so as
/// not to replace the one somebody else created meanwhile.
pub const NO_FLAG: &str = "none";

/// The mark of what a flag says (D-351): `flags.list` gives it with each
/// flag, and a change sends back the one of the flag it was made on.
#[must_use]
pub fn mark(f: &Flag) -> String {
    short_hash(&serde_json::to_string(f).unwrap_or_default())
}

/// Refuse a change made on something else than what the flag says `now`. A
/// caller that sends no mark, as those from before 0.21, changes the flag
/// as it is.
///
/// # Errors
/// [`Error::Invalid`], for the person.
pub fn same(seen: Option<&str>, now: Option<&Flag>) -> Result<(), Error> {
    let Some(seen) = seen.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let is = now.map_or_else(|| NO_FLAG.to_owned(), mark);
    if seen == is {
        return Ok(());
    }
    Err(Error::Invalid(if seen == NO_FLAG {
        "Somebody created this flag meanwhile, so nothing was saved. Read it, then change it."
            .into()
    } else {
        "The flag changed since you read it, so nothing was saved. Read it again, then change it."
            .into()
    }))
}

/// Change the flag `key` as it is stored now, with no other change in
/// between: `edit` gets it (none when there is no such flag that can be
/// read) and gives the one to check and store. `seen`: as in [`same`]. Every
/// change goes through here, which keeps the flag's dates (#1396).
pub(crate) fn change(
    meta: &Meta,
    project: &str,
    key: &str,
    seen: Option<&str>,
    edit: impl FnOnce(Option<Flag>) -> Result<Flag, Error>,
) -> Result<Saved, Error> {
    let at = chrono::Utc::now().timestamp();
    let edited = |stored: Option<(String, FlagDates)>| -> Result<_, Error> {
        let kept = stored.as_ref().map(|(_, d)| *d);
        let now: Option<Flag> = stored.and_then(|(j, _)| serde_json::from_str(&j).ok());
        same(seen, now.as_ref())?;
        let f = edit(now.clone())?;
        f.validate().map_err(Error::Invalid)?;
        let json = serde_json::to_string(&f).map_err(|e| Error::Storage(e.to_string()))?;
        let kept = dates::next(kept.map(|d| (now.as_ref(), d)), &f, at);
        let said = dates::said(now.as_ref(), &f);
        let flag = Listed::new(f, kept);
        Ok((json, kept, Saved { flag, said }))
    };
    meta.edit_flag(project, key, edited)
        .map_err(|e| Error::Storage(e.to_string()))?
}

/// Check and store one flag, whole, in the place of the one there is.
/// `seen`: the mark of the flag it was made from, [`NO_FLAG`] for a new
/// one, or none.
///
/// # Errors
/// Why it was refused or not stored.
pub fn save(meta: &Meta, project: &str, f: &Flag, seen: Option<&str>) -> Result<Saved, Error> {
    change(meta, project, &f.key, seen, |_| Ok(f.clone()))
}

/// What stands for a person who is erased where an empty list would be
/// everyone: nobody has it as an id.
pub const ERASED: &str = "(erased)";

/// A flag that lost someone who is erased.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortened {
    /// The flag's key.
    pub key: String,
    /// Nobody is left in the list of users. The flag is off, and
    /// [`ERASED`] is in the list: when it is on again, it is still for nobody.
    pub emptied: bool,
}

/// Take `ids`, those of people who are erased, out of the lists of users and
/// of accounts of every flag of the project, and out of their rules.
/// Returns the flags that lost someone.
///
/// # Errors
/// [`Error::Storage`] when the flags cannot be read or written: none is
/// changed then.
pub fn forget(meta: &Meta, project: &str, ids: &HashSet<String>) -> Result<Vec<Shortened>, Error> {
    let mut lost = Vec::new();
    let any_case: HashSet<String> = ids.iter().map(|id| id.to_ascii_lowercase()).collect();
    let at = chrono::Utc::now().timestamp();
    meta.edit_flags(project, |key, was, kept| {
        let (json, emptied) = without(was, ids, &any_case)?;
        // One this version cannot read keeps its dates.
        let read = |j: &str| serde_json::from_str::<Flag>(j).ok();
        let kept = match (read(was), read(&json)) {
            (Some(was), Some(now)) => dates::next(Some((Some(&was), kept)), &now, at),
            _ => kept,
        };
        lost.push(Shortened {
            key: key.to_owned(),
            emptied,
        });
        Some((json, kept))
    })
    .map_err(|e| Error::Storage(e.to_string()))?;
    Ok(lost)
}

/// The flag `json` without `ids`, and whether nobody is left in its list of
/// users; `None` when it has none of them. Read as plain JSON: a flag this
/// version cannot read loses them too, and no field is lost.
///
/// It is on for nobody more than before. An account in the list only adds
/// people, so it goes. A value of a rule becomes [`ERASED`]: without it, a rule
/// with no value left would have to go, and the flag would reach the others.
fn without(
    json: &str,
    ids: &HashSet<String>,
    any_case: &HashSet<String>,
) -> Option<(String, bool)> {
    let mut flag: Value = serde_json::from_str(json).ok()?;
    let fields = flag.as_object_mut()?;
    let is_theirs = |v: &Value| v.as_str().is_some_and(|v| ids.contains(v.trim()));
    let mut lose = |list: &str| -> Option<bool> {
        let list = fields.get_mut(list)?.as_array_mut()?;
        let before = list.len();
        list.retain(|v| !is_theirs(v));
        (list.len() < before).then_some(list.is_empty())
    };
    let (users, accounts) = (lose("users"), lose("accounts"));
    let rules = fields.get_mut("rules").and_then(Value::as_array_mut);
    let mut in_rules = false;
    for rule in rules.into_iter().flatten() {
        in_rules |= leave_rule(rule, any_case);
    }
    if users.is_none() && accounts.is_none() && !in_rules {
        return None;
    }
    let emptied = users == Some(true);
    if emptied {
        fields.insert("enabled".to_owned(), Value::Bool(false));
        fields.insert("users".to_owned(), serde_json::json!([ERASED]));
    }
    Some((flag.to_string(), emptied))
}

/// Put [`ERASED`] for `ids`, in lowercase, in the values of `rule`: whether one
/// was there. A rule compares without regard to case, and so does
/// this. The properties below never hold a person's id.
fn leave_rule(rule: &mut Value, ids: &HashSet<String>) -> bool {
    let property = rule.get("property").and_then(Value::as_str);
    if matches!(property, Some("role" | "plan" | "country")) {
        return false;
    }
    let Some(values) = rule.get_mut("values").and_then(Value::as_array_mut) else {
        return false;
    };
    let is_theirs = |v: &Value| {
        let value = v.as_str().map(|v| v.trim().to_ascii_lowercase());
        value.is_some_and(|v| ids.contains(&v))
    };
    let before = values.len();
    values.retain(|v| !is_theirs(v));
    if values.len() == before {
        return false;
    }
    values.retain(|v| v.as_str() != Some(ERASED));
    values.push(ERASED.into());
    true
}

/// The input of `flags.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
}

/// A flag as it is listed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    /// The flag.
    #[serde(flatten)]
    pub flag: Flag,
    /// The mark of what it says: a change sends it back as `seen` (D-351).
    pub mark: String,
    /// When it was first on, last switched, and since when everyone gets it.
    #[serde(flatten)]
    pub dates: Dates,
}

impl Listed {
    /// The flag with its mark and the dates kept of it.
    #[must_use]
    pub fn new(flag: Flag, kept: FlagDates) -> Self {
        Self {
            mark: mark(&flag),
            dates: Dates::of(&flag, kept),
            flag,
        }
    }
}

/// A flag that was just stored.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Saved {
    /// The flag, as it is listed.
    #[serde(flatten)]
    pub flag: Listed,
    /// What changed, for the change history: its key, then its state and
    /// its percentage when they are new.
    #[serde(skip)]
    pub said: String,
}

/// `flags.list`: the project's flags, each with its mark and its dates.
pub struct List;

impl Command for List {
    const NAME: &'static str = "flags.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Vec<Listed>;

    async fn run<H: Host>(host: &H, _: &Caller, input: ListInput) -> Result<Vec<Listed>, Error> {
        let rows = host
            .meta()
            .flags_dated(&input.project)
            .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(rows
            .into_iter()
            .filter_map(|(json, kept)| Some(Listed::new(serde_json::from_str(&json).ok()?, kept)))
            .collect())
    }
}

/// The input of `flags.update`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateInput {
    /// Project id.
    pub project: String,
    /// The flag's key.
    pub key: String,
    /// On or off; unchanged when absent.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Rollout percentage; unchanged when absent.
    #[serde(default)]
    pub rollout: Option<u8>,
    /// What it is for; unchanged when absent.
    #[serde(default)]
    pub description: Option<String>,
    /// Target roles (empty: every role); unchanged when absent.
    #[serde(default)]
    pub roles: Option<Vec<String>>,
    /// Accounts that always get it; unchanged when absent.
    #[serde(default)]
    pub accounts: Option<Vec<String>>,
    /// Property rules, all must match; unchanged when absent.
    #[serde(default)]
    pub rules: Option<Vec<Rule>>,
    /// The mark of the flag they read ([`Listed::mark`]): refused when it
    /// changed since. None changes the flag as it is now.
    #[serde(default)]
    pub seen: Option<String>,
}

/// `flags.update`: change the given fields of an existing flag. Every
/// field left out keeps its value, including those this input cannot
/// set (variants, users, holdout), so widening a rollout never drops an
/// experiment's control group (#665). A flag that changed since the caller
/// read it is [`Error::Invalid`] (D-351).
pub struct Update;

impl Command for Update {
    const NAME: &'static str = "flags.update";
    const ACCESS: Access = Access::Write;
    type Input = UpdateInput;
    type Output = Saved;

    async fn run<H: Host>(host: &H, _: &Caller, input: UpdateInput) -> Result<Saved, Error> {
        let seen = input.seen.as_deref();
        change(host.meta(), &input.project, &input.key, seen, |now| {
            let mut f = now.ok_or_else(|| Error::Invalid("The flag is gone.".into()))?;
            f.enabled = input.enabled.unwrap_or(f.enabled);
            f.rollout = input.rollout.unwrap_or(f.rollout);
            if let Some(d) = input.description {
                f.description = d;
            }
            if let Some(r) = input.roles {
                f.roles = r;
            }
            if let Some(a) = input.accounts {
                f.accounts = a;
            }
            if let Some(r) = input.rules {
                f.rules = r;
            }
            Ok(f)
        })
    }
}
