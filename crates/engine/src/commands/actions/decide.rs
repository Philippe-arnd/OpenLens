//! What a person decides on an action: `actions.approve` and
//! `actions.dismiss` (#715, D-114).

use super::*;

/// What a stored decision could not keep beside it ([`Action::unkept`]):
/// the decision holds, so this is no error of it (#1277).
pub(super) fn unkept(memory: Result<(), Error>, prediction: Result<(), Error>) -> Option<String> {
    lost([
        ("The product memory could not keep the decision", memory),
        ("What you expect of it could not be kept", prediction),
    ])
}

/// What failed of `done`, each with its reason.
pub(super) fn lost(done: [(&str, Result<(), Error>); 2]) -> Option<String> {
    let lost: Vec<String> = done
        .into_iter()
        .filter_map(|(what, r)| r.err().map(|e| format!("{what} ({e}).")))
        .collect();
    (!lost.is_empty()).then(|| lost.join(" "))
}

/// The input of `actions.approve`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApproveInput {
    /// Project id.
    pub project: String,
    /// The action's id.
    pub id: String,
    /// Accepted and unused since D-166 (it gave the links of the ticket
    /// OpenLens filed); kept so older callers still work.
    #[serde(default)]
    pub host: String,
    /// What the person expects of the change (#1092, D-235).
    #[serde(default)]
    pub prediction: Option<predictions::Prediction>,
    /// The [`Action::mark`] they read: refused when it changed since. None
    /// approves the action as it is now.
    #[serde(default)]
    pub seen: Option<String>,
}

/// `actions.approve`: a person approves an action, so the agent may file
/// its issue. OpenLens files nothing (D-166): the agent files the issue
/// with its own tools and records its link with `tickets.record`. An
/// action already approved or further is given back unchanged; one that
/// changed since the person read it is [`Error::Invalid`] (D-325).
pub struct Approve;

impl Command for Approve {
    const NAME: &'static str = "actions.approve";
    const ACCESS: Access = Access::Write;
    type Input = ApproveInput;
    type Output = Action;

    async fn run<H: Host>(host: &H, _: &Caller, input: ApproveInput) -> Result<Action, Error> {
        let p = project(host, &input.project).await?;
        let Everything { all, .. } = everything(host, &p).await?;
        let mut a = find(all, &input.id)?;
        let read = input.seen.as_deref();
        seen::same(read, &a.mark)?;
        // Before what they expect of it, which goes with it (D-382).
        let at = chrono::Utc::now().timestamp();
        let expected = predictions::ready(
            host.meta(),
            &p.id,
            &a.id,
            predictions::Author::Person,
            input.prediction.as_ref(),
        )?;
        if matches!(a.state, State::Approved | State::Shipped | State::Learned) {
            let kept = predictions::keep(host.meta(), &p.id, expected.as_ref());
            a.unkept = unkept(Ok(()), kept);
            return Ok(a);
        }
        let (was, t) = change(host, &p.id, &a, |t| {
            // Proposed again while the findings were read.
            seen::same(read, &seen::mark(&a.finding, t.proposed.as_ref()))?;
            t.last = Some(Last::of(t, Choice::Approved, at));
            t.approved = Some(ymd(today()));
            t.dismissed = None;
            t.asked = None;
            Ok(())
        })?;
        let k = tickets::load(host.meta(), &p.id);
        let recorded = tickets_by_fp(&k).get(a.id.as_str()).copied();
        let mut out = action(
            a.id.clone(),
            a.finding.clone(),
            a.current,
            Some(&t),
            recorded,
            today(),
        );
        // It is approved from here on, whatever fails.
        let memory = learnings::journal(host, &p, &was, &out, Choice::Approved, "").await;
        // Last: a refused approval keeps no prediction.
        let kept = predictions::keep(host.meta(), &p.id, expected.as_ref());
        out.unkept = unkept(memory, kept);
        Ok(out)
    }
}

/// The input of `actions.dismiss`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DismissInput {
    /// Project id.
    pub project: String,
    /// The action's id.
    pub id: String,
    /// Why it is dismissed (required).
    pub reason: String,
    /// The [`Action::mark`] they read, as in [`ApproveInput::seen`].
    #[serde(default)]
    pub seen: Option<String>,
}

/// `actions.dismiss`: a person hides an action for [`DISMISS_DAYS`] days.
/// No reason, no such action, or one that changed since the person read it
/// (D-325), is [`Error::Invalid`].
pub struct Dismiss;

impl Command for Dismiss {
    const NAME: &'static str = "actions.dismiss";
    const ACCESS: Access = Access::Write;
    type Input = DismissInput;
    type Output = Action;

    async fn run<H: Host>(host: &H, _: &Caller, input: DismissInput) -> Result<Action, Error> {
        let reason = bounded(&input.reason);
        if reason.is_empty() {
            return Err(Error::Invalid("Say why it is dismissed.".into()));
        }
        let p = project(host, &input.project).await?;
        let Everything { all, .. } = everything(host, &p).await?;
        let a = find(all, &input.id)?;
        let read = input.seen.as_deref();
        seen::same(read, &a.mark)?;
        let today = today();
        let (was, t) = change(host, &p.id, &a, |t| {
            seen::same(read, &seen::mark(&a.finding, t.proposed.as_ref()))?;
            let at = chrono::Utc::now().timestamp();
            t.last = Some(Last::of(t, Choice::Dismissed, at));
            t.dismissed = Some(Dismissal {
                until: ymd(today + chrono::Duration::days(DISMISS_DAYS)),
                reason: reason.clone(),
            });
            // The last word is no: an approval before it does not come back
            // when the dismissal ends (the product memory keeps it).
            t.approved = None;
            t.asked = None;
            Ok(())
        })?;
        let k = tickets::load(host.meta(), &p.id);
        let ticket = tickets_by_fp(&k).get(a.id.as_str()).copied().cloned();
        let mut out = action(
            a.id.clone(),
            a.finding.clone(),
            a.current,
            Some(&t),
            ticket.as_ref(),
            today,
        );
        let memory = learnings::journal(host, &p, &was, &out, Choice::Dismissed, &reason).await;
        out.unkept = unkept(memory, Ok(()));
        Ok(out)
    }
}
