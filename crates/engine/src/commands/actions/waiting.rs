//! How many decisions wait for a person (#1323), for the menu of every page.
//! It reads what is stored and no analytics: the goals are those that the
//! hourly pass saw missed. The rest is the inbox's own rule.

use openlens_featuremap::FeatureMap;

use super::*;
use crate::commands::goals;

/// The actions of the Next actions page that wait for a decision: all of
/// them, not only those it shows. A goal that is missed since the last hourly
/// pass is counted at the next one.
///
/// # Errors
/// Something stored cannot be read: the number is then not known, and not 0.
pub fn waiting(meta: &Meta, project: &str) -> Result<usize, Error> {
    Ok(stored(meta, project, None)?.len())
}

/// Those actions, from what is stored.
pub(super) fn stored(
    meta: &Meta,
    project: &str,
    map: Option<&FeatureMap>,
) -> Result<Vec<Action>, Error> {
    let tracked = read(meta, project)?;
    let tickets = tickets::read(meta, project)?;
    let settled = Settled::of(project, &tracked, &tickets);
    let mut now = noted::all(meta, project, map).map_err(Error::Storage)?;
    let missed = goals::missed(meta, project)?;
    now.extend(
        missed
            .into_iter()
            .filter(|(id, over)| !(*over && settled.over(id)))
            .map(|(id, _)| Finding {
                kind: "goal".into(),
                subject: id,
                title: String::new(),
                evidence: Vec::new(),
                numbers: Vec::new(),
                links: Vec::new(),
                priority: None,
                written: None,
                app_outcomes: Vec::new(),
            }),
    );
    let all = assemble(project, now, &tracked, &tickets, today());
    Ok(inbox::split(all, false).0)
}
