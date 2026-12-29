//! What a feature's page, or the health of the map, could not read: the
//! rest still answers, and says which part is missing and why, as a board
//! does with its blocks (D-281). A large app on a small server can reach
//! the time limit of a query on one of them.

use serde::Serialize;

use crate::{EngineError, Result, UnreadReason};

/// A part that could not be read, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnreadPart {
    /// Which one: the field that is empty for that reason, or `map` for
    /// everything that comes from the health of the map.
    pub part: &'static str,
    /// Why.
    pub reason: UnreadReason,
    /// The error itself, for the server's log.
    #[serde(skip)]
    pub error: String,
}

impl UnreadPart {
    /// It in a sentence, without its full stop.
    #[must_use]
    pub fn words(&self) -> String {
        let what = match self.part {
            "map" => "The findings, relations and suggestions of the map",
            "candidates" => "The features to split, merge or reorder",
            "drift" => "The new pages of the current release",
            "relations" => "The relations between features",
            "roles" => "Its users per role",
            "pages" => "Its pages",
            "releases" => "Its use per release",
            "errors" => "The errors of its sessions",
            "sessions" => "Its latest sessions",
            "flags" => "The flags on while it was used",
            "users" => "How many people use it",
            other => other,
        };
        format!("{what} could not be read: {}", self.reason.words())
    }
}

/// What was read of `part`; its empty value, noted in `unread`, when that
/// failed.
///
/// # Errors
/// A filter that is not acceptable: it is wrong for every part.
pub(super) fn take<T: Default, E: Into<EngineError>>(
    unread: &mut Vec<UnreadPart>,
    part: &'static str,
    read: std::result::Result<T, E>,
) -> Result<T> {
    let err = match read {
        Ok(v) => return Ok(v),
        Err(e) => e.into(),
    };
    if matches!(err, EngineError::InvalidFilter(_)) {
        return Err(err);
    }
    unread.push(UnreadPart {
        part,
        reason: UnreadReason::of(&err),
        error: err.to_string(),
    });
    Ok(T::default())
}
