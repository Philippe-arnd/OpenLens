//! `actions.predict` (#1325): a person says what they expect of a change,
//! after they approved it. The approval can still carry it
//! ([`ApproveInput::prediction`]): it is the same line, under the same rules
//! (D-235).

use super::*;
use predictions::{Author, Prediction, PredictionView};

/// The input of `actions.predict`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PredictInput {
    /// Project id.
    pub project: String,
    /// The action's id.
    pub id: String,
    /// What they expect.
    pub prediction: Prediction,
}

/// What `actions.predict` gives.
#[derive(Debug, Clone, Serialize)]
pub struct Predicted {
    /// The action's title.
    pub title: String,
    /// What is predicted of the change, by anybody.
    pub predictions: Vec<PredictionView>,
}

/// `actions.predict`: the prediction of a person on an action that is
/// approved. A second one that says something else, one by a caller that is
/// not a person on the dashboard, one before the approval, and one after the
/// change shipped, was closed or was concluded, are [`Error::Invalid`].
pub struct Predict;

impl Command for Predict {
    const NAME: &'static str = "actions.predict";
    const ACCESS: Access = Access::Write;
    type Input = PredictInput;
    type Output = Predicted;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: PredictInput,
    ) -> Result<Predicted, Error> {
        if !caller.session {
            return Err(Error::Invalid(
                "This is the prediction of a person, made on the dashboard. An agent gives its own with `propose_action` or `record_ticket`."
                    .into(),
            ));
        }
        let p = project(host, &input.project).await?;
        let meta = host.meta();
        let tracked = read(meta, &p.id)?;
        let recorded = tickets::read(meta, &p.id)?;
        let t = tracked.iter().find(|t| t.id == input.id);
        let ticket = tickets_by_fp(&recorded).get(input.id.as_str()).copied();
        // An undone approval takes their prediction with it (D-382), so none
        // is made without one.
        let state = state_of(t, ticket, today());
        if !matches!(state, State::Approved | State::Shipped | State::Learned) {
            return Err(Error::Invalid(
                "Approve this action before you say what you expect of it.".into(),
            ));
        }
        let expected = predictions::ready(
            meta,
            &p.id,
            &input.id,
            Author::Person,
            Some(&input.prediction),
        )?;
        predictions::keep(meta, &p.id, expected.as_ref())?;
        let title = t
            .map(|t| t.finding.title.clone())
            .or_else(|| ticket.map(|k| k.title.clone()));
        Ok(Predicted {
            title: title.unwrap_or_default(),
            predictions: predictions::Judged::load(meta, &p.id)?.waiting(&input.id),
        })
    }
}
