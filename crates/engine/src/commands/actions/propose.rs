//! `actions.propose` (#715, #1091): the agent makes the case for an action,
//! so that a person can decide in a minute: what it plans, the options
//! with what each costs, what it advises, what it expects, and what the
//! change would touch. Its ticket is drafted, never posted.

use super::*;
use crate::app_text::{inert, one_line};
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

/// The ticket of a finding that left the findings, from what was stored of
/// it when the person asked: no metric can be read for it any more.
fn last_seen(pid: &str, f: &Finding, host: &str) -> Draft {
    let fp = id_of(pid, &f.kind, &f.subject);
    let mut md = format!(
        "## Problem\n\n{}\n\n## Evidence (OpenLens, when it was last seen)\n\n",
        inert(&f.title)
    );
    for e in &f.evidence {
        md.push_str(&format!("- {}\n", inert(e)));
    }
    md.push_str("\n## Links\n\n");
    for l in &f.links {
        md.push_str(&format!("- {host}{l}\n"));
    }
    md.push_str(&format!(
        "\n## Acceptance criteria\n\n- [ ] This issue's link is recorded in OpenLens (`record_ticket`).\n\n<sub>Drafted by OpenLens. Fingerprint `{fp}`.</sub>\n"
    ));
    Draft {
        ticket: Ticket {
            fp,
            kind: f.kind.clone(),
            subject: f.subject.clone(),
            title: one_line(&f.title).chars().take(200).collect(),
            metric: None,
            baseline: None,
            baseline_n: 0,
            target: None,
            up: false,
            created: ymd(today()),
            issue: None,
            closed: None,
            closed_at: None,
            dropped: None,
            shipped_in: None,
            outcome: None,
            concluded: None,
            seen_finding: None,
            commented: None,
            flag: None,
            method: None,
            recorded: false,
            after: None,
        },
        markdown: md,
        app_outcomes: f.app_outcomes.clone(),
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
    /// A short question that a person can answer with yes (D-383).
    #[serde(default)]
    pub title: Option<String>,
    /// The amount of work, in a few words.
    #[serde(default)]
    pub work: Option<String>,
    /// The value expected of a measure, by a day.
    #[serde(default)]
    pub expected: Option<Expected>,
    /// The change is to remove the feature that the finding is about: the
    /// ticket then holds the steps of a removal (D-385).
    #[serde(default)]
    pub retire: bool,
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
    /// The caller's token only reads (set by the adapter, never by the
    /// agent).
    #[serde(default)]
    pub reader: bool,
}

/// Whether a proposal may be kept on an action in `state` (D-255): on a new
/// one, whoever proposes. What a person asked for, and the place of a
/// reader's proposal, are for a caller that writes.
fn open_to(reader: bool, state: State, proposed: Option<&Proposal>) -> bool {
    match state {
        State::New => true,
        State::NeedsEvidence => !reader,
        State::Proposed => !reader && proposed.is_some_and(|p| p.reader),
        _ => false,
    }
}

/// `actions.propose`: an agent proposes to work on an action. Its ticket
/// is drafted and kept with the action, never posted. One a person asked
/// more about (`needs_evidence`) is proposed again, with the answer, by a
/// caller that writes. An action already proposed or further is given back
/// unchanged, but for a reader's proposal, which a caller that writes
/// replaces (D-255); a dismissed one, or one not on the list, is
/// [`Error::Invalid`].
pub struct Propose;

impl Command for Propose {
    const NAME: &'static str = "actions.propose";
    const ACCESS: Access = Access::Read;
    type Input = ProposeInput;
    type Output = Action;

    async fn run<H: Host>(host: &H, _: &Caller, input: ProposeInput) -> Result<Action, Error> {
        let options = options(&input.options)?;
        let title = terms::title(input.title.as_deref())?;
        let work = terms::work(input.work.as_deref())?;
        let p = project(host, &input.project).await?;
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        let value = terms::expected(input.expected, map.as_ref(), today())?;
        let Everything { all, tracked, .. } = everything(host, &p).await?;
        let a = find(all, &input.id)?;
        if a.state == State::Dismissed {
            return Err(Error::Invalid(
                "A person dismissed this action; it comes back when the dismissal ends.".into(),
            ));
        }
        if input.reader && a.state == State::NeedsEvidence {
            return Err(Error::Invalid(
                "A person asked for more about this action: answer with a token that has the write scope."
                    .into(),
            ));
        }
        let leaving = if input.retire {
            Some(removal::feature(host.meta(), &p.id, &a)?)
        } else {
            None
        };
        let read = record(&a, &tracked);
        let expected = predictions::ready(
            host.meta(),
            &p.id,
            &a.id,
            predictions::Author::Agent,
            input.prediction.as_ref(),
        )?;
        if !open_to(input.reader, a.state, read.proposed.as_ref()) {
            predictions::keep(host.meta(), &p.id, expected.as_ref())?;
            return Ok(a);
        }
        let of = (a.finding.kind.as_str(), a.finding.subject.as_str());
        let (draft, removes) = match &leaving {
            Some(key) => {
                let (d, r) = removal::drafted(host, &p, &a.id, key, &input.host).await?;
                (Ok(d), Some(r))
            }
            None => {
                let d = tickets::draft(host, &p, of.0, of.1, &input.host, None).await;
                (d, None)
            }
        };
        let (draft, removes) = match (draft, &read.proposed) {
            (Ok(d), _) => (d, removes),
            // The finding left while the person waited for the answer.
            (Err(_), Some(earlier)) => (earlier.draft.clone(), earlier.removes.clone()),
            // It left before any proposal: the answer still reaches them.
            (Err(_), None) if read.asked.is_some() => {
                (last_seen(&p.id, &a.finding, &input.host), None)
            }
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
            answers: read.asked.as_ref().map(|q| q.note.clone()),
        };
        let proposal = Proposal {
            day: ymd(today()),
            note: bounded(input.note.as_deref().unwrap_or("")),
            title,
            work,
            expected: value,
            removes,
            draft,
            reader: input.reader,
            case,
        };
        predictions::keep(host.meta(), &p.id, expected.as_ref())?;
        let (_, t) = change(host, &p.id, &a, |t| {
            // Decided, proposed or asked about again while this was
            // written: what is stored stands, and is given back.
            let state = state_of(Some(&*t), None, today());
            let open = open_to(input.reader, state, t.proposed.as_ref());
            if open && t.asked == read.asked {
                t.finding = a.finding.clone();
                t.asked = None;
                t.proposed = Some(proposal);
            }
            Ok(())
        })?;
        let out = action(
            a.id.clone(),
            a.finding.clone(),
            a.current,
            Some(&t),
            None,
            today(),
        );
        Ok(out)
    }
}
