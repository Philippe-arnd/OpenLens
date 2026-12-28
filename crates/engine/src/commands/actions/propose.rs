//! `actions.propose` (#715, #1091): the agent makes the case for an action,
//! so that a person can decide in a minute: what it plans, the options
//! with what each costs, what it advises, what it expects, and what the
//! change would touch. Its ticket is drafted, never posted.

use super::*;
use crate::commands::impact::{GetImpact, ImpactInput};

/// Options a proposal gives at most.
pub const MAX_OPTIONS: usize = 4;
/// Features and guardrails a proposal keeps at most, of each.
const MAX_TOUCHED: usize = 5;

/// One way to act, in the agent's words.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    /// What would be done: ship it, a cheaper test, wait.
    pub what: String,
    /// What it costs.
    #[serde(default)]
    pub cost: String,
}

/// What the change would touch, read by OpenLens when it was proposed
/// (#1089, D-247).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Touches {
    /// In a sentence.
    pub summary: String,
    /// The features, with their people over the days read.
    pub features: Vec<(String, i64)>,
    /// The measures to watch, with their value then.
    pub guardrails: Vec<String>,
}

/// What a proposal gives to decide on; all of it is optional.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Case {
    /// The options, in the agent's order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Offer>,
    /// What the agent advises, and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommendation: Option<String>,
    /// What the change would touch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub touches: Option<Touches>,
    /// What the person had asked, when this proposal answers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<String>,
}

/// The options, checked and bounded.
fn options(given: &[Offer]) -> Result<Vec<Offer>, Error> {
    if given.len() > MAX_OPTIONS {
        return Err(Error::Invalid(format!(
            "options: at most {MAX_OPTIONS}, the ones worth choosing between."
        )));
    }
    let all: Vec<Offer> = given
        .iter()
        .map(|o| Offer {
            what: bounded(&o.what),
            cost: bounded(&o.cost),
        })
        .collect();
    if all.iter().any(|o| o.what.is_empty()) {
        return Err(Error::Invalid("options: say what each one is.".into()));
    }
    Ok(all)
}

/// What a change to `paths` would touch; none without paths, or when it
/// cannot be read now.
async fn touches<H: Host>(
    host: &H,
    p: &Project,
    paths: Vec<String>,
) -> Result<Option<Touches>, Error> {
    if paths.is_empty() {
        return Ok(None);
    }
    let input = ImpactInput {
        project: p.id.clone(),
        paths,
        environment: None,
    };
    match Box::pin(GetImpact::run(host, &Caller::default(), input)).await {
        Ok(i) => Ok(Some(Touches {
            summary: i.summary,
            features: i
                .features
                .into_iter()
                .take(MAX_TOUCHED)
                .map(|f| (f.name, f.users))
                .collect(),
            guardrails: i
                .guardrails
                .iter()
                .take(MAX_TOUCHED)
                .map(|g| format!("{} ({}): {}", g.label, g.feature, g.value()))
                .collect(),
        })),
        Err(e @ Error::Invalid(_)) => Err(e),
        Err(_) => Ok(None),
    }
}

/// The input of `actions.propose`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProposeInput {
    /// Project id.
    pub project: String,
    /// The action's id.
    pub id: String,
    /// What the agent plans to do.
    #[serde(default)]
    pub note: Option<String>,
    /// What the agent expects of the change (#1092, D-235).
    #[serde(default)]
    pub prediction: Option<predictions::Prediction>,
    /// The options to choose between, with what each costs (at most
    /// [`MAX_OPTIONS`]).
    #[serde(default)]
    pub options: Vec<Offer>,
    /// What the agent advises, and why.
    #[serde(default)]
    pub recommendation: Option<String>,
    /// The files the change would touch, from the repository root:
    /// OpenLens says which features and people that is.
    #[serde(default)]
    pub paths: Vec<String>,
    /// The app's public address, for the links of the drafted ticket.
    #[serde(default)]
    pub host: String,
}

/// `actions.propose`: an agent proposes to work on an action. Its ticket
/// is drafted and kept with the action, never posted. One a person asked
/// more about (`needs_evidence`) is proposed again, with the answer. An
/// action already proposed or further is given back unchanged; a dismissed one, or one
/// not on the list, is [`Error::Invalid`].
pub struct Propose;

impl Command for Propose {
    const NAME: &'static str = "actions.propose";
    const ACCESS: Access = Access::Read;
    type Input = ProposeInput;
    type Output = Action;

    async fn run<H: Host>(host: &H, _: &Caller, input: ProposeInput) -> Result<Action, Error> {
        let options = options(&input.options)?;
        let p = project(host, &input.project).await?;
        let (all, tracked, _) = everything(host, &p).await?;
        let a = find(all, &input.id)?;
        if a.state == State::Dismissed {
            return Err(Error::Invalid(
                "A person dismissed this action; it comes back when the dismissal ends.".into(),
            ));
        }
        let expected = predictions::ready(
            host.meta(),
            &p.id,
            &a.id,
            predictions::Author::Agent,
            input.prediction.as_ref(),
        )?;
        if !matches!(a.state, State::New | State::NeedsEvidence) {
            predictions::keep(host.meta(), &p.id, expected.as_ref())?;
            return Ok(a);
        }
        let mut t = record(&a, &tracked);
        let draft = tickets::draft(
            host,
            &p,
            &a.finding.kind,
            &a.finding.subject,
            &input.host,
            None,
        )
        .await;
        let draft = match (draft, &t.proposed) {
            (Ok(d), _) => d,
            // The finding left while the person waited for the answer.
            (Err(_), Some(earlier)) => earlier.draft.clone(),
            (Err(e), None) => return Err(Error::Invalid(e)),
        };
        let case = Case {
            options,
            recommendation: input
                .recommendation
                .as_deref()
                .map(bounded)
                .filter(|r| !r.is_empty()),
            touches: touches(host, &p, input.paths).await?,
            answers: t.asked.take().map(|q| q.note),
        };
        t.finding = a.finding.clone();
        t.proposed = Some(Proposal {
            day: ymd(today()),
            note: bounded(input.note.as_deref().unwrap_or("")),
            draft,
            case,
        });
        let out = action(
            a.id.clone(),
            a.finding.clone(),
            a.current,
            Some(&t),
            None,
            today(),
        );
        predictions::keep(host.meta(), &p.id, expected.as_ref())?;
        store(host, &p.id, tracked, t)?;
        Ok(out)
    }
}
