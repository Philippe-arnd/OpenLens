//! Feature flags as commands (#508): the list Ask reads to propose a
//! change, and the switch it applies once an admin confirms. The flag
//! rules themselves are in `openlens_flags`.

use std::collections::HashSet;

use openlens_flags::{Flag, Rule};
use openlens_meta::Meta;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Access, Caller, Command, Error, Host};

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

/// Check and store one flag: why it was refused or not stored.
pub fn save(meta: &Meta, project: &str, f: &Flag) -> Result<(), String> {
    f.validate()?;
    let json = serde_json::to_string(f).map_err(|e| e.to_string())?;
    meta.save_flag(project, &f.key, &json)
        .map_err(|e| e.to_string())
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
    meta.edit_flags(project, |key, json| {
        let (json, emptied) = without(json, ids, &any_case)?;
        lost.push(Shortened {
            key: key.to_owned(),
            emptied,
        });
        Some(json)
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

/// `flags.list`: the project's flags.
pub struct List;

impl Command for List {
    const NAME: &'static str = "flags.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Vec<Flag>;

    async fn run<H: Host>(host: &H, _: &Caller, input: ListInput) -> Result<Vec<Flag>, Error> {
        read(host.meta(), &input.project)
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
}

/// `flags.update`: change the given fields of an existing flag. Every
/// field left out keeps its value, including those this input cannot
/// set (variants, users, holdout), so widening a rollout never drops an
/// experiment's control group (#665).
pub struct Update;

impl Command for Update {
    const NAME: &'static str = "flags.update";
    const ACCESS: Access = Access::Write;
    type Input = UpdateInput;
    type Output = Flag;

    async fn run<H: Host>(host: &H, _: &Caller, input: UpdateInput) -> Result<Flag, Error> {
        let mut f = load(host.meta(), &input.project)
            .into_iter()
            .find(|x| x.key == input.key)
            .ok_or_else(|| Error::Invalid("The flag is gone.".into()))?;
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
        save(host.meta(), &input.project, &f).map_err(Error::Invalid)?;
        Ok(f)
    }
}
