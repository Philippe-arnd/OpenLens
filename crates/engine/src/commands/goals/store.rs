//! A project's goals and objectives as stored: read, and changed one
//! write at a time.

use openlens_meta::Meta;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::Error;
use crate::goals::{Goal, Objective};

/// The setting of the goals.
pub(super) const GOALS: &str = "goals";
/// The setting of the objectives.
pub(super) const OBJECTIVES: &str = "objectives";

fn parse<L: DeserializeOwned>(json: Option<&str>) -> Result<Vec<L>, Error> {
    json.filter(|j| !j.is_empty()).map_or_else(
        || Ok(Vec::new()),
        |j| {
            serde_json::from_str(j)
                .map_err(|e| Error::Storage(format!("the stored list cannot be read: {e}")))
        },
    )
}

/// The list stored under `setting`.
///
/// # Errors
/// It cannot be read: that is not an empty list.
pub(super) fn read<L: DeserializeOwned>(
    meta: &Meta,
    project: &str,
    setting: &str,
) -> Result<Vec<L>, Error> {
    let json = meta
        .project_setting(project, setting)
        .map_err(|e| Error::Storage(e.to_string()))?;
    parse(json.as_deref())
}

/// Change the list as it is now and store it, with no other write in
/// between. One that cannot be read is left as it is.
///
/// # Errors
/// `change`'s own, or what cannot be read or stored.
pub(super) fn edit<L: Serialize + DeserializeOwned, T>(
    meta: &Meta,
    project: &str,
    setting: &str,
    change: impl FnOnce(&mut Vec<L>) -> Result<T, Error>,
) -> Result<T, Error> {
    let edited = |json: Option<String>| -> Result<(String, T), Error> {
        let mut all = parse(json.as_deref())?;
        let out = change(&mut all)?;
        let json = serde_json::to_string(&all).map_err(|e| Error::Storage(e.to_string()))?;
        Ok((json, out))
    };
    meta.edit_project_setting(project, setting, edited)
        .map_err(|e| Error::Storage(e.to_string()))?
}

/// The goals.
///
/// # Errors
/// They cannot be read: that is not a project without goals.
pub(crate) fn stored(meta: &Meta, project: &str) -> Result<Vec<Goal>, Error> {
    read(meta, project, GOALS)
}

/// The goals that still run: those that ended are measured no more (D-381).
///
/// # Errors
/// As [`stored`].
pub(crate) fn open(meta: &Meta, project: &str) -> Result<Vec<Goal>, Error> {
    let mut all = stored(meta, project)?;
    all.retain(Goal::open);
    Ok(all)
}

/// The goals of the measure `kpi` that still run.
///
/// # Errors
/// As [`stored`].
pub fn open_on(meta: &Meta, project: &str, kpi: &str) -> Result<Vec<Goal>, Error> {
    let mut all = open(meta, project)?;
    all.retain(|g| g.kpi == kpi);
    Ok(all)
}

/// The open objectives whose period ended before `today`: whether there
/// is one to archive.
pub(super) fn ended(meta: &Meta, project: &str, today: &str) -> bool {
    read::<Objective>(meta, project, OBJECTIVES)
        .is_ok_and(|all| all.iter().any(|o| o.archived.is_none() && *o.end < *today))
}
