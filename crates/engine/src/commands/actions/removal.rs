//! A proposal to remove a feature (D-385): "Remove X?" is a decision like
//! any other. Its ticket is the one of kind `retire` (#1082, D-176), under
//! the action's own id, so that the approval, the issue and what the removal
//! did are one line and not two.

use super::*;
use crate::subtraction::{self, EFFORT_DAYS, Effort, VALUE_DAYS};

/// The kind of ticket that removes a feature.
const RETIRE: &str = "retire";

/// What a feature cost and what it gave, when its removal was proposed. The
/// two are read over different days, those of `features.subtraction`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removal {
    /// The feature's key.
    pub feature: String,
    /// Its name.
    pub name: String,
    /// Its events over the last `value_days` days.
    pub uses: i64,
    /// Its users over the same days.
    pub users: i64,
    /// The days its value is read over.
    pub value_days: i64,
    /// The releases that changed it, and their files, over the last
    /// `effort_days` days; none when it is not known.
    pub effort: Option<Effort>,
    /// Why its effort is not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort_unknown: Option<String>,
    /// The days its effort is read over.
    pub effort_days: i64,
}

/// The feature that the finding of `a` is about: only a finding about one can
/// ask to remove it.
pub(super) fn feature(meta: &Meta, project: &str, a: &Action) -> Result<String, Error> {
    Some(&a.finding)
        .filter(|f| f.kind == noted::KIND)
        .and_then(|f| noted::feature(meta, project, &f.subject))
        .ok_or_else(|| {
            Error::Invalid(
                "retire: only for an action whose finding is about a feature (`record_finding` with kind `feature`)."
                    .into(),
            )
        })
}

/// The ticket that removes the feature `key`, under the id of the action
/// `id`, and what the feature costs and gives now.
pub(super) async fn drafted<H: Host>(
    host: &H,
    p: &Project,
    id: &str,
    key: &str,
    url: &str,
) -> Result<(Draft, Removal), Error> {
    let gone = || {
        Error::Invalid(
            "retire: the feature of this finding is not in the feature map any more.".into(),
        )
    };
    let (m, v) = host.feature_map(&p.id).await.ok_or_else(gone)?;
    let key = m.current_key(key).ok_or_else(gone)?;
    let cost = subtraction::read(host, &p.id, PRODUCTION, &m, v, EFFORT_DAYS)
        .await
        .map_err(|e| Error::Unavailable(e.to_string()))?
        .features
        .into_iter()
        .find(|x| x.key == key)
        .ok_or_else(gone)?;
    let mut d = tickets::draft(host, p, RETIRE, key, url, None)
        .await
        .map_err(Error::Invalid)?;
    d.markdown = d.markdown.replace(&d.ticket.fp, id);
    id.clone_into(&mut d.ticket.fp);
    let removal = Removal {
        feature: cost.key,
        name: cost.name,
        uses: cost.uses,
        users: cost.users,
        value_days: VALUE_DAYS,
        effort: cost.effort,
        effort_unknown: cost.effort_unknown,
        effort_days: EFFORT_DAYS,
    };
    Ok((d, removal))
}

/// The ticket that a person approved to remove a feature, for the finding
/// `kind` and `subject` as `tickets.draft` takes them: the finding of the
/// action, or `retire` and the key of the feature, as the steps of a removal
/// name it. None for any other, and before the approval.
pub(crate) fn approved(
    tracked: &[Tracked],
    project: &str,
    kind: &str,
    subject: &str,
) -> Option<Draft> {
    let id = id_of(project, kind, subject);
    tracked.iter().rev().find_map(|t| {
        t.approved.as_ref()?;
        let p = t.proposed.as_ref()?;
        let r = p.removes.as_ref()?;
        (t.id == id || (kind == RETIRE && r.feature == subject)).then(|| p.draft.clone())
    })
}
