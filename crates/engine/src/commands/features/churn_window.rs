//! `features.set_churn_window` (D-420): change after how many days without
//! use a person counts as gone. The value stays in the feature map, its
//! only place: this saves a new version with that one line changed.

use openlens_featuremap::{DEFAULT_CHURN_DAYS, stored, with_churn_days};
use serde::{Deserialize, Serialize};

use crate::commands::{Access, Caller, Command, Error, Host};

/// The input of `features.set_churn_window`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChurnWindowInput {
    /// Project id.
    pub project: String,
    /// Days without use, within the map's own limits (1 to 365).
    pub days: u32,
    /// The version of the map the caller read: refused when there is a
    /// newer one. The latest when absent.
    #[serde(default)]
    pub seen: Option<i64>,
    /// Who changes it, kept with the version.
    #[serde(default)]
    pub by: String,
}

/// What `features.set_churn_window` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChurnWindow {
    /// The version of the map in force.
    pub version: i64,
    /// The churn window now, in days.
    pub days: u32,
    /// The value the map had; none when it had no such line, which means
    /// the default.
    pub before: Option<u32>,
    /// A new version was saved: false when the map already said so.
    pub changed: bool,
}

impl ChurnWindow {
    /// The change in one line, for the audit log and the map's history.
    #[must_use]
    pub fn said(&self) -> String {
        let before = self.before.map_or_else(
            || format!("{DEFAULT_CHURN_DAYS} (default)"),
            |d| d.to_string(),
        );
        format!("churn_after_days {before} → {}", self.days)
    }
}

/// `features.set_churn_window`.
pub struct SetChurnWindow;

fn unread(e: &openlens_meta::MetaError) -> Error {
    Error::Storage(format!("the feature map could not be read or saved: {e}"))
}

fn newer() -> Error {
    Error::Invalid(
        "somebody saved another version of the feature map since: read it again, nothing was saved"
            .to_owned(),
    )
}

impl Command for SetChurnWindow {
    const NAME: &'static str = "features.set_churn_window";
    const ACCESS: Access = Access::Write;
    type Input = ChurnWindowInput;
    type Output = ChurnWindow;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: ChurnWindowInput,
    ) -> Result<ChurnWindow, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let latest = host.meta().feature_map(&p.id).map_err(|e| unread(&e))?;
        let Some((version, yaml)) = latest else {
            return Err(Error::Invalid(
                "no feature map yet: push one first (`openlens-cli features push`)".to_owned(),
            ));
        };
        if input.seen.is_some_and(|v| v != version) {
            return Err(newer());
        }
        let text = with_churn_days(&yaml, input.days).map_err(Error::Invalid)?;
        let mut done = ChurnWindow {
            version,
            days: input.days,
            before: stored(&yaml).and_then(|m| m.churn_after_days),
            changed: false,
        };
        if done.before == Some(input.days) {
            return Ok(done);
        }
        let by = if input.by.is_empty() {
            "unknown"
        } else {
            &input.by
        };
        let saved = host
            .meta()
            .save_feature_map_over(&p.id, version, &text, by, &done.said())
            .map_err(|e| unread(&e))?;
        done.version = saved.ok_or_else(newer)?;
        done.changed = true;
        Ok(done)
    }
}
