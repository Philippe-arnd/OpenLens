//! The audit log as a command (#1414): who did what, found by text, project
//! or person, page by page. It only reads: nothing changes or removes an
//! entry.

use std::collections::HashMap;

use openlens_meta::AuditFind;
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};

/// The most entries of one page.
pub const PAGE_MAX: usize = 1000;

/// The input of `audit.list`: every part narrows the list, none is needed.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ListInput {
    /// In the code, the detail, the project, or who did it.
    pub text: String,
    /// One project's id.
    pub project: String,
    /// A part of a name, an email or a token's label.
    pub actor: String,
    /// The entries older than this one (an `id`).
    pub before: Option<i64>,
    /// How many, 1 to [`PAGE_MAX`], which is also the default.
    pub limit: Option<usize>,
}

/// What did it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ActorKind {
    /// Someone signed in.
    Person,
    /// An API token.
    Token,
    /// OpenLens itself.
    Server,
    /// Nobody who is known, such as a sign-in that failed.
    Unknown,
}

/// Who did it, in parts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Actor {
    /// A person's name, or their email without one; a token's label.
    pub name: String,
    /// What it is.
    pub kind: ActorKind,
    /// Whose token it is, by name or email.
    pub owner: Option<String>,
}

/// One entry.
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    /// Its id: larger is newer.
    pub id: i64,
    /// When (Unix seconds).
    pub at: i64,
    /// Who, as stored.
    pub actor: String,
    /// Who, in parts.
    pub by: Actor,
    /// The project it is about, if one.
    pub project: Option<String>,
    /// The code of what was done, such as `goal.set`.
    pub action: String,
    /// What was set, as stored.
    pub detail: String,
}

/// The answer of `audit.list`, newest first.
#[derive(Debug, Clone, Serialize)]
pub struct Page {
    /// The entries.
    pub audit: Vec<Entry>,
    /// Give it as `before` for the next page; none on the last one.
    pub before: Option<i64>,
}

/// Who `actor` is, as the log stores it; `names` gives the name of an email.
fn who(actor: &str, names: &HashMap<String, String>) -> Actor {
    let named = |who: &str| names.get(who).cloned().unwrap_or_else(|| who.to_owned());
    let is = |name: &str, kind, owner| Actor {
        name: name.to_owned(),
        kind,
        owner,
    };
    if let Some(rest) = actor.strip_prefix("api token ") {
        // `"label" (id) of owner`: a label can hold anything, so the end is
        // read first. A token that is gone has no label, one made before
        // owners has no owner.
        let (label, tail) = match rest.rfind("\" (") {
            Some(at) if rest.starts_with('"') && at > 0 => (Some(&rest[1..at]), &rest[at + 3..]),
            _ => (None, rest.trim_start_matches('(')),
        };
        let (id, after) = tail.split_once(')').unwrap_or((tail, ""));
        let owner = after.strip_prefix(" of ").map(named);
        return is(label.unwrap_or(id), ActorKind::Token, owner);
    }
    match actor {
        "api (admin token)" => is("admin token", ActorKind::Token, None),
        "api (scoped token)" => is("API token", ActorKind::Token, None),
        "openlens" | super::orders::pass::ACTOR => is("OpenLens", ActorKind::Server, None),
        "anonymous" | "unknown" => is(actor, ActorKind::Unknown, None),
        _ => is(&named(actor), ActorKind::Person, None),
    }
}

/// `audit.list`: the audit log, newest first.
pub struct List;

impl Command for List {
    const NAME: &'static str = "audit.list";
    // It spans every project, and names the team.
    const ACCESS: Access = Access::Admin;
    type Input = ListInput;
    type Output = Page;

    async fn run<H: Host>(host: &H, _: &Caller, input: ListInput) -> Result<Page, Error> {
        let limit = input.limit.unwrap_or(PAGE_MAX);
        if !(1..=PAGE_MAX).contains(&limit) {
            return Err(Error::Invalid(format!("limit: 1 to {PAGE_MAX}")));
        }
        let unread = |e: openlens_meta::MetaError| Error::Storage(e.to_string());
        let rows = host
            .meta()
            .audit_find(&AuditFind {
                text: input.text.trim(),
                project: input.project.trim(),
                actor: input.actor.trim(),
                before: input.before,
                limit,
            })
            .map_err(unread)?;
        let names: HashMap<String, String> = host
            .meta()
            .users()
            .map_err(unread)?
            .into_iter()
            .filter_map(|u| Some((u.email, u.name.filter(|n| !n.is_empty())?)))
            .collect();
        // A full page may be the last one: the next is then empty.
        let before = (rows.len() == limit)
            .then(|| rows.last().map(|r| r.id))
            .flatten();
        let audit = rows
            .into_iter()
            .map(|r| Entry {
                id: r.id,
                at: r.at,
                by: who(&r.actor, &names),
                actor: r.actor,
                project: r.project,
                action: r.action,
                detail: r.detail,
            })
            .collect();
        Ok(Page { audit, before })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_actor_is_split_in_its_parts() {
        let ann = format!("ann{}example.com", '\u{40}');
        let names = HashMap::from([(ann.clone(), "Ann Lee".to_owned())]);
        let token = |label: &str| format!("api token \"{label}\" (t1) of {ann}");
        let ann_name = Some("Ann Lee".to_owned());
        for (stored, name, kind, owner) in [
            (ann.clone(), "Ann Lee", ActorKind::Person, None),
            ("owner".to_owned(), "owner", ActorKind::Person, None),
            (token("ci"), "ci", ActorKind::Token, ann_name.clone()),
            (
                token("a\" (b) of c"),
                "a\" (b) of c",
                ActorKind::Token,
                ann_name.clone(),
            ),
            (
                "api token \"old\" (t2)".to_owned(),
                "old",
                ActorKind::Token,
                None,
            ),
            (
                format!("api token (t3) of {ann}"),
                "t3",
                ActorKind::Token,
                ann_name.clone(),
            ),
            (
                "api (admin token)".to_owned(),
                "admin token",
                ActorKind::Token,
                None,
            ),
            ("openlens".to_owned(), "OpenLens", ActorKind::Server, None),
            (
                super::super::orders::pass::ACTOR.to_owned(),
                "OpenLens",
                ActorKind::Server,
                None,
            ),
            (
                "anonymous".to_owned(),
                "anonymous",
                ActorKind::Unknown,
                None,
            ),
        ] {
            let got = who(&stored, &names);
            assert_eq!(
                (got.name.as_str(), got.kind, got.owner),
                (name, kind, owner),
                "{stored}"
            );
        }
    }
}
