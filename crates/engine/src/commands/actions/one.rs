//! One recommendation (#1331): what it says now, or what the journal kept of
//! it once its finding is gone, every decision taken on it, and what a person
//! can still do.

use super::*;
use predictions::{Author, PredictionView};

/// Everything the page of one action shows.
#[derive(Debug, Clone, Serialize)]
pub struct One {
    /// The action; none when it left the list, and only the journal has it.
    pub action: Option<Action>,
    /// What is predicted of it, that nothing judged yet.
    pub predictions: Vec<PredictionView>,
    /// What was predicted of it before somebody concluded, with whether it
    /// was right.
    pub judged: Vec<PredictionView>,
    /// The decisions taken on it, newest first.
    pub past: Vec<Past>,
    /// A person may still say what they expect of the change.
    pub can_predict: bool,
    /// Why the last decision cannot be undone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stands: Option<String>,
    /// Sources that could not be read, with why.
    pub unavailable: Vec<String>,
}

/// The action `id` of a project; none when nothing is known of it.
///
/// # Errors
/// As `actions.next`.
pub async fn one<H: Host>(host: &H, project_id: &str, id: &str) -> Result<Option<One>, Error> {
    let p = project(host, project_id).await?;
    let past = history::of_action(host.meta(), &p.id, id)?;
    let Everything {
        all,
        tracked,
        unavailable,
        ..
    } = everything(host, &p).await?;
    let action = all.into_iter().find(|a| a.id == id);
    if action.is_none() && past.is_empty() {
        return Ok(None);
    }
    let recorded = tickets::read(host.meta(), &p.id)?;
    let ticket = tickets_by_fp(&recorded).get(id).copied();
    let t = tracked.iter().find(|t| t.id == id);
    let predictions = predictions::Judged::load(host.meta(), &p.id)?.waiting(id);
    let judged = learnings::on_tickets(host.meta(), &p.id)?
        .0
        .into_iter()
        .filter(|t| t.id == id && t.conclusion.is_some())
        .flat_map(|t| t.predictions)
        .collect();
    let approved = action.as_ref().is_some_and(|a| a.state == State::Approved);
    let open = ticket.is_none_or(|k| k.closed.is_none() && k.dropped.is_none());
    let said = predictions.iter().any(|x| x.author == Author::Person);
    Ok(Some(One {
        can_predict: approved && open && !said,
        stands: t.and_then(|t| undo::stands(t, ticket, today())),
        action,
        predictions,
        judged,
        past,
        unavailable,
    }))
}
