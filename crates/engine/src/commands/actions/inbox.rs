//! The decisions inbox (#1091, D-236): the few actions a person has to
//! decide on now, and what was already decided.

use super::*;

/// Decisions shown at most; the rest are counted.
pub const INBOX: usize = 5;

/// One decision waiting for a person.
#[derive(Debug, Clone, Serialize)]
pub struct Decision {
    /// The finding, and what the agent proposes.
    #[serde(flatten)]
    pub action: Action,
    /// What is predicted of the change (#1092).
    pub predictions: Vec<predictions::PredictionView>,
}

/// What the Next actions page shows.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Inbox {
    /// When the app was last analysed, and by whom; none when nobody did
    /// yet: an empty inbox then says nothing about the app.
    pub last_analysis: Option<LastAnalysis>,
    /// The decisions waiting, the proposed ones first (at most [`INBOX`]).
    pub waiting: Vec<Decision>,
    /// Decisions left out by the limit.
    pub more: usize,
    /// The actions that wait for no person: those an agent was asked more
    /// about, then the approved, shipped and learned ones (at most
    /// [`MAX_LISTED`]).
    pub decided: Vec<Action>,
    /// Actions left out of `decided` by the limit.
    pub decided_more: usize,
    /// Actions hidden by a dismissal now.
    pub dismissed: usize,
    /// Sources that could not be read, with why.
    pub unavailable: Vec<String>,
}

/// Is the finding of `a` gone, with nothing left to decide? See [`split`].
fn gone(a: &Action, unread: bool) -> bool {
    !unread
        && !a.current
        && (a.state == State::New || (a.state == State::Proposed && a.finding.kind == noted::KIND))
}

/// Does `a` wait for a person's decision?
pub(super) fn waits(a: &Action, unread: bool) -> bool {
    matches!(a.state, State::New | State::Proposed) && !gone(a, unread)
}

/// The actions waiting for a decision, the proposed ones first, and the
/// others but the dismissed ones, the ones an agent was asked about first
/// (pure). Both keep the order of `all` otherwise.
///
/// An action whose finding left the findings comes after the others. It is
/// left out when nothing is proposed for it, or when it is about a recorded
/// finding: that one was closed, or asks for nothing any more. With
/// `unread`, a source could not be read, so a missing finding is not gone.
pub(super) fn split(all: Vec<Action>, unread: bool) -> (Vec<Action>, Vec<Action>) {
    let (mut waiting, mut decided): (Vec<Action>, Vec<Action>) = all
        .into_iter()
        .filter(|a| a.state != State::Dismissed && !gone(a, unread))
        .partition(|a| waits(a, unread));
    waiting.sort_by_key(|a| (!a.current, a.state != State::Proposed));
    decided.sort_by_key(|a| match a.state {
        State::NeedsEvidence => 0,
        State::Approved => 1,
        State::Shipped => 2,
        _ => 3,
    });
    (waiting, decided)
}

/// The inbox of a project.
///
/// # Errors
/// As `actions.next`.
pub async fn inbox<H: Host>(host: &H, project_id: &str) -> Result<Inbox, Error> {
    let p = project(host, project_id).await?;
    let Everything {
        all,
        analysed,
        unavailable,
        ..
    } = everything(host, &p).await?;
    let dismissed = all.iter().filter(|a| a.state == State::Dismissed).count();
    let (mut waiting, mut decided) = split(all, !unavailable.is_empty());
    let more = waiting.len().saturating_sub(INBOX);
    waiting.truncate(INBOX);
    let decided_more = decided.len().saturating_sub(MAX_LISTED);
    decided.truncate(MAX_LISTED);
    let judged = predictions::Judged::load(host.meta(), &p.id)?;
    Ok(Inbox {
        last_analysis: analysed.last_analysis,
        waiting: waiting
            .into_iter()
            .map(|action| Decision {
                predictions: judged.waiting(&action.id),
                action,
            })
            .collect(),
        more,
        decided,
        decided_more,
        dismissed,
        unavailable,
    })
}
