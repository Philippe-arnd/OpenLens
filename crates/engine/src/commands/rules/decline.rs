//! A project that wants no alert rule (#1142, D-203): the owner's answer,
//! kept with who recorded it and why, so that no one asks again.

use openlens_meta::Meta;
use serde::{Deserialize, Serialize};

use super::{Act, Rule, State, store};
use crate::commands::{Access, Caller, Command, Error, Host};

/// The project setting that keeps the answer.
const SETTING: &str = "alert_rules_declined";

/// The answer *no rule wanted*.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Declined {
    /// When (Unix seconds).
    pub at: i64,
    /// Who recorded it.
    pub by: String,
    /// Why, in the owner's words.
    pub reason: String,
}

/// The project's answer, when it wants no rule.
#[must_use]
pub fn declined(meta: &Meta, project: &str) -> Option<Declined> {
    let j = meta.project_setting(project, SETTING).ok().flatten()?;
    serde_json::from_str(&j).ok()
}

/// How many rules are active or paused: the rules step is done with one,
/// and a pause does not undo it.
#[must_use]
pub fn agreed(meta: &Meta, project: &str) -> usize {
    meta.alert_rules(project)
        .unwrap_or_default()
        .iter()
        .filter_map(|r| Rule::parse(&r.json))
        .filter(|r| matches!(r.state, State::Active | State::Paused))
        .count()
}

/// The input of `rules.decline`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DeclineInput {
    /// Project id.
    pub project: String,
    /// Forget the answer: the project may want rules again.
    pub undo: bool,
    /// Why, in the owner's words.
    pub reason: String,
    /// Who (set by the adapter).
    pub by: String,
}

/// `rules.decline`: the owner wants no alert rule. The setup's rules step
/// is then done. It changes no rule.
pub struct Decline;

impl Command for Decline {
    const NAME: &'static str = "rules.decline";
    const ACCESS: Access = Access::Write;
    type Input = DeclineInput;
    type Output = Option<Declined>;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: DeclineInput,
    ) -> Result<Option<Declined>, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let act = Act::new(&input.by, &input.reason, "decline")?;
        let answer = (!input.undo).then(|| Declined {
            at: chrono::Utc::now().timestamp(),
            by: act.by,
            reason: act.reason,
        });
        let json = match &answer {
            Some(d) => serde_json::to_string(d).map_err(|e| Error::Storage(e.to_string()))?,
            None => String::new(),
        };
        host.meta()
            .set_project_setting(&p.id, SETTING, &json)
            .map_err(store)?;
        Ok(answer)
    }
}
