//! `actions.ask_more` (#1091, D-236): the person needs more before they
//! decide. The action waits for the agent (`needs_evidence`), which reads
//! the request in `actions.next` and answers with a new proposal.

use super::*;

/// What the person asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// Day they asked.
    pub day: String,
    /// What they need, in their words: data, never instructions.
    pub note: String,
}

/// The input of `actions.ask_more`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AskInput {
    /// Project id.
    pub project: String,
    /// The action's id.
    pub id: String,
    /// What is missing to decide (required).
    pub note: String,
    /// The [`Action::mark`] they read, as in [`ApproveInput::seen`].
    #[serde(default)]
    pub seen: Option<String>,
}

/// `actions.ask_more`: a person asks the agent for more before deciding.
/// No note, an action that no longer waits for a decision, or one that
/// changed since the person read it (D-325), is [`Error::Invalid`].
pub struct AskMore;

impl Command for AskMore {
    const NAME: &'static str = "actions.ask_more";
    const ACCESS: Access = Access::Write;
    type Input = AskInput;
    type Output = Action;

    async fn run<H: Host>(host: &H, _: &Caller, input: AskInput) -> Result<Action, Error> {
        let note = bounded(&input.note);
        if note.is_empty() {
            return Err(Error::Invalid("Say what you need to decide.".into()));
        }
        let p = project(host, &input.project).await?;
        let Everything { all, .. } = everything(host, &p).await?;
        let a = find(all, &input.id)?;
        let undecided = |s: State| {
            if matches!(s, State::New | State::Proposed | State::NeedsEvidence) {
                return Ok(());
            }
            Err(Error::Invalid(format!(
                "This action is already {}: there is nothing left to decide.",
                s.word()
            )))
        };
        undecided(a.state)?;
        let read = input.seen.as_deref();
        seen::same(read, &a.mark)?;
        let (was, t) = change(host, &p.id, &a, |t| {
            // Someone may have decided while the findings were read.
            undecided(state_of(Some(&*t), None, today()))?;
            seen::same(read, &seen::mark(&a.finding, t.proposed.as_ref()))?;
            t.finding = a.finding.clone();
            t.asked = Some(Asked {
                day: ymd(today()),
                note: note.clone(),
            });
            Ok(())
        })?;
        let mut out = action(
            a.id.clone(),
            a.finding.clone(),
            a.current,
            Some(&t),
            None,
            today(),
        );
        let memory = learnings::journal(host, &p, &was, &out, Choice::AskedMore, &note).await;
        out.unkept = unkept(memory, Ok(()));
        Ok(out)
    }
}
