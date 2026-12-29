//! The lists and settings of a project that are stored as one JSON
//! document and cannot be read any more (#1227, D-327). Nothing writes
//! over such a document, since it would lose what it holds, so what needs
//! it fails. [`Reset`] starts it again from an empty one, and sets the old
//! content aside, under a name that nothing else reads, until [`clean`]
//! deletes it.
//!
//! Both commands are for an admin of every project: a content is given as
//! it is stored, and approval requests are theirs alone (D-130).

use std::collections::BTreeMap;

use openlens_meta::Meta;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use super::{actions, alerts, approvals, tickets};
use crate::goals::{Goal, Objective};

/// Days a content set aside is kept at most.
pub const KEPT_DAYS: i64 = 90;

/// What the setting of a content set aside starts with. The document and
/// the time follow, in this order: the channels' migration takes a setting
/// that ends with `:alerts` for the alert settings.
const SET_ASIDE: &str = "set_aside:";

/// Why a content cannot be read; none when it can.
type Check = fn(&str) -> Option<String>;

fn unread<T: DeserializeOwned>(json: &str) -> Option<String> {
    serde_json::from_str::<T>(json).err().map(|e| e.to_string())
}

/// The documents that make a page or a command fail when they cannot be
/// read: the setting, and how it is read.
const DOCUMENTS: &[(&str, Check)] = &[
    ("goals", unread::<Vec<Goal>>),
    ("objectives", unread::<Vec<Objective>>),
    ("actions", unread::<Vec<actions::Tracked>>),
    ("tickets", unread::<Vec<tickets::Ticket>>),
    ("approvals", unread::<Vec<approvals::Request>>),
    ("alerts", unread::<alerts::Settings>),
    ("uptime_targets", unread::<BTreeMap<String, f64>>),
];

/// A document that cannot be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unreadable {
    /// Its name.
    pub document: &'static str,
    /// Why it cannot be read.
    pub error: String,
    /// A mark of its content: `documents.reset` sends it back.
    pub mark: String,
    /// Its content, as it is stored.
    pub content: String,
}

/// The content of a document that was started again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SetAside {
    /// The document.
    pub document: String,
    /// When it was started again (Unix seconds).
    pub at: i64,
    /// When the content is deleted (Unix seconds), unless the erasure of a
    /// person deletes it before.
    pub until: i64,
    /// The content, as it was stored.
    pub content: String,
}

impl SetAside {
    fn new(document: &str, at: i64, content: String) -> Self {
        Self {
            document: document.to_owned(),
            at,
            until: at + KEPT_DAYS * 86_400,
            content,
        }
    }

    /// The setting that holds it.
    fn setting(&self) -> String {
        format!("{SET_ASIDE}{}:{}", self.document, self.at)
    }
}

/// `documents.unreadable`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Documents {
    /// Those that cannot be read.
    pub unreadable: Vec<Unreadable>,
    /// What was set aside of those started again.
    pub set_aside: Vec<SetAside>,
}

fn storage(e: openlens_meta::MetaError) -> Error {
    Error::Storage(e.to_string())
}

/// The documents of `project` that cannot be read.
///
/// # Errors
/// The store.
pub fn unreadable(meta: &Meta, project: &str) -> Result<Vec<Unreadable>, Error> {
    let mut all = Vec::new();
    for &(document, check) in DOCUMENTS {
        let stored = meta.project_setting(project, document).map_err(storage)?;
        let content = stored.unwrap_or_default();
        if let Some(error) = check(&content).filter(|_| !content.is_empty()) {
            all.push(Unreadable {
                document,
                error,
                mark: super::short_hash(&content),
                content,
            });
        }
    }
    Ok(all)
}

/// What was set aside in `project`.
fn set_aside(meta: &Meta, project: &str) -> Result<Vec<SetAside>, Error> {
    let all = meta.project_settings(project, SET_ASIDE).map_err(storage)?;
    let read = |(name, content): (String, String)| {
        let (document, at) = name.rsplit_once(':')?;
        Some(SetAside::new(document, at.parse().ok()?, content))
    };
    Ok(all.into_iter().filter_map(read).collect())
}

/// Delete what was set aside in `project` and is past its time at `now`,
/// or older than the erasure of a person: nothing can tell whom a content
/// that cannot be read names.
///
/// # Errors
/// The store.
pub fn clean(meta: &Meta, project: &str, now: i64) -> Result<(), Error> {
    for old in set_aside(meta, project)? {
        let erased = meta.forgotten_since(project, old.at).map_err(storage)?;
        if old.until <= now || !erased.is_empty() {
            meta.set_project_setting(project, &old.setting(), "")
                .map_err(storage)?;
        }
    }
    Ok(())
}

/// `documents.unreadable`: the documents of a project that cannot be read,
/// and what was set aside.
pub struct List;

impl Command for List {
    const NAME: &'static str = "documents.unreadable";
    const ACCESS: Access = Access::Admin;
    type Input = alerts::ProjectInput;
    type Output = Documents;

    async fn run<H: Host>(host: &H, _: &Caller, i: Self::Input) -> Result<Documents, Error> {
        let p = host.project(&i.project).await.ok_or(Error::NotFound)?;
        Ok(Documents {
            unreadable: unreadable(host.meta(), &p.id)?,
            set_aside: set_aside(host.meta(), &p.id)?,
        })
    }
}

/// The input of `documents.reset`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResetInput {
    /// Project id.
    pub project: String,
    /// The document's name.
    pub document: String,
    /// Its [`Unreadable::mark`]: it confirms, for the content that was
    /// listed and no other.
    pub mark: String,
}

/// `documents.reset`: start a document that cannot be read again from an
/// empty one. Its content is set aside.
pub struct Reset;

impl Command for Reset {
    const NAME: &'static str = "documents.reset";
    const ACCESS: Access = Access::Admin;
    type Input = ResetInput;
    type Output = SetAside;

    async fn run<H: Host>(host: &H, _: &Caller, i: ResetInput) -> Result<SetAside, Error> {
        let p = host.project(&i.project).await.ok_or(Error::NotFound)?;
        let refused = || {
            Error::Invalid("nothing was changed: a document is started again only while it cannot be read, by its name and the `mark` of what it holds now. List them again.".into())
        };
        let found = unreadable(host.meta(), &p.id)?
            .into_iter()
            .find(|u| u.document == i.document && u.mark == i.mark.trim())
            .ok_or_else(refused)?;
        let now = chrono::Utc::now().timestamp();
        let old = SetAside::new(found.document, now, found.content);
        // In one step, and only while it holds that content.
        host.meta()
            .rename_project_setting(&p.id, found.document, &old.content, &old.setting())
            .map_err(storage)?
            .then_some(old)
            .ok_or_else(refused)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Whether the readers that pages and commands use succeed, in the
    /// order of [`DOCUMENTS`].
    fn page_reads(meta: &Meta, p: &str) -> Vec<bool> {
        let goals = |name| {
            // Goals and objectives go through the same reader.
            let json = meta.project_setting(p, name).unwrap();
            json.is_none_or(|j| serde_json::from_str::<Vec<serde_json::Value>>(&j).is_ok())
        };
        vec![
            super::super::goals::stored(meta, p).is_ok(),
            goals("objectives"),
            actions::read(meta, p).is_ok(),
            tickets::read(meta, p).is_ok(),
            approvals::pending(meta, p, 0).is_ok(),
            alerts::Settings::read(meta, p).is_ok(),
            crate::slo::read_targets(meta, p).is_ok(),
        ]
    }

    /// Each name is the setting that its reader reads, so a document that
    /// was started again is read as an empty one.
    #[test]
    fn a_document_is_the_one_its_reader_reads() {
        let meta = Meta::in_memory().unwrap();
        for (n, (name, _)) in DOCUMENTS.iter().enumerate() {
            assert!(page_reads(&meta, "p").iter().all(|ok| *ok), "{name}");
            meta.set_project_setting("p", name, "{\"cut").unwrap();
            let failed: Vec<usize> = page_reads(&meta, "p")
                .iter()
                .enumerate()
                .filter_map(|(i, ok)| (!ok).then_some(i))
                .collect();
            assert_eq!(failed, [n], "{name}");
            let found = unreadable(&meta, "p").unwrap();
            assert_eq!(found.len(), 1, "{name}");
            assert_eq!(found[0].document, *name);
            let old = SetAside::new(name, 5, found[0].content.clone());
            // Nothing that looks for a document by the end of its name
            // finds it.
            assert!(!old.setting().ends_with(name));
            // Not when it holds something else by now.
            assert!(
                !meta
                    .rename_project_setting("p", name, "{", &old.setting())
                    .unwrap()
            );
            assert!(
                meta.rename_project_setting("p", name, "{\"cut", &old.setting())
                    .unwrap()
            );
            assert!(unreadable(&meta, "p").unwrap().is_empty(), "{name}");
        }
        assert_eq!(set_aside(&meta, "p").unwrap().len(), DOCUMENTS.len());
        assert!(page_reads(&meta, "p").iter().all(|ok| *ok));
    }

    #[test]
    fn what_was_set_aside_goes_after_its_time_or_with_an_erased_person() {
        let meta = Meta::in_memory().unwrap();
        let now = chrono::Utc::now().timestamp();
        let keep = |project: &str, at: i64| {
            let old = SetAside::new("tickets", at, "{".into());
            meta.set_project_setting(project, &old.setting(), &old.content)
                .unwrap();
        };
        let left = |project: &str| -> Vec<i64> {
            let all = set_aside(&meta, project).unwrap();
            all.iter().map(|k| k.at).collect()
        };
        keep("p", now - KEPT_DAYS * 86_400);
        keep("p", now - 60);
        keep("other", now - 60);
        clean(&meta, "p", now).unwrap();
        assert_eq!(left("p"), [now - 60]);
        meta.forget("p", &["ana".to_owned()]).unwrap();
        // What is set aside after the erasure is not older than it.
        keep("p", now + 60);
        clean(&meta, "p", now).unwrap();
        clean(&meta, "other", now).unwrap();
        assert_eq!(left("p"), [now + 60]);
        assert_eq!(left("other"), [now - 60]);
    }
}
