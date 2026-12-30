//! `goals.change` (D-380): a goal's target, deadline, owner and guardrails
//! change, and it stays the same goal: its id, baseline and day of creation
//! are what objectives, tickets and next actions refer to.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::store::{GOALS, edit, stored};
use super::{
    Access, Caller, Command, Error, Evaluated, Host, NewGuardrail, checks, evaluate, project,
};
use crate::goals::{self, Goal, Guardrail};

/// What to change of a goal; a field left out keeps its value. Its KPI and
/// its direction cannot change: that is another goal.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalChange {
    /// The new target, in KPI units: a share as 0 to 1.
    #[serde(default)]
    pub target: Option<f64>,
    /// The new last day (YYYY-MM-DD), or ...
    #[serde(default)]
    pub deadline: Option<String>,
    /// ... a number of releases from today.
    #[serde(default)]
    pub releases: Option<u32>,
    /// Who owns it; empty for nobody.
    #[serde(default)]
    pub owner: Option<String>,
    /// Its guardrails, in place of those it has; empty for none.
    #[serde(default)]
    pub guardrails: Option<Vec<NewGuardrail>>,
}

impl GoalChange {
    /// Nothing to change.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.target.is_none()
            && self.deadline.is_none()
            && self.releases.is_none()
            && self.owner.is_none()
            && self.guardrails.is_none()
    }
}

/// The input of `goals.change`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChangeGoalInput {
    /// Project id.
    pub project: String,
    /// Goal id.
    pub goal: String,
    /// What to change.
    pub change: GoalChange,
}

/// A goal once changed.
#[derive(Debug, Clone, Serialize)]
pub struct ChangedGoal {
    /// As it is now.
    pub goal: Goal,
    /// Its id, and what changed from what to what, for the audit log. An
    /// owner is not named: it may be a person.
    #[serde(skip)]
    pub said: String,
}

/// `goals.change`: change a goal that runs. No such goal, one whose time is
/// over, nothing to change, or a value that `goals.set` would refuse is
/// [`Error::Invalid`].
pub struct ChangeGoal;

impl Command for ChangeGoal {
    const NAME: &'static str = "goals.change";
    const ACCESS: Access = Access::Write;
    type Input = ChangeGoalInput;
    type Output = ChangedGoal;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: ChangeGoalInput,
    ) -> Result<ChangedGoal, Error> {
        let ChangeGoalInput { change, goal, .. } = input;
        let p = project(host, &input.project).await?;
        if change.is_empty() {
            return Err(Error::Invalid(
                "Give what to change: target, deadline, releases, owner or guardrails.".into(),
            ));
        }
        let today = chrono::Utc::now().date_naive();
        running(&stored(host.meta(), &p.id)?, &goal, today)?;
        // Only a guardrail needs the value of its KPI now.
        let ev = if change.guardrails.as_ref().is_some_and(|g| !g.is_empty()) {
            let tz = caller.tz.clone().unwrap_or_else(|| "UTC".to_owned());
            Some(Box::pin(evaluate(host, &p, &tz)).await?)
        } else {
            None
        };
        let seen: Vec<String> = if change.releases.is_some() {
            crate::board_filters::releases_seen(host.query(), &p.id)
                .await
                .map_err(|e| Error::Unavailable(e.to_string()))?
                .into_iter()
                .map(|r| r.first_seen)
                .collect()
        } else {
            Vec::new()
        };
        edit(host.meta(), &p.id, GOALS, |all: &mut Vec<Goal>| {
            let i = running(all, &goal, today)?;
            let now =
                changed(&all[i], change, ev.as_ref(), &seen, today).map_err(Error::Invalid)?;
            let said = said(&all[i], &now);
            all[i] = now.clone();
            Ok(ChangedGoal { goal: now, said })
        })
    }
}

/// Where the goal `id` is among `all`, when it still runs.
fn running(all: &[Goal], id: &str, today: NaiveDate) -> Result<usize, Error> {
    let i = all
        .iter()
        .position(|g| g.id == id)
        .ok_or_else(|| Error::Invalid("No such goal.".into()))?;
    let g = &all[i];
    let past = NaiveDate::parse_from_str(&g.deadline, "%Y-%m-%d").is_ok_and(|d| d < today);
    if !g.open() || (g.releases.is_none() && past) {
        return Err(Error::Invalid(
            "The time of this goal is over, so it stays as it ended. Set a new goal.".into(),
        ));
    }
    Ok(i)
}

/// `was` with `c`. `ev` is there when `c` gives guardrails, `seen` holds the
/// first-seen days of the releases when it gives a number of them.
pub(super) fn changed(
    was: &Goal,
    c: GoalChange,
    ev: Option<&Evaluated>,
    seen: &[String],
    today: NaiveDate,
) -> Result<Goal, String> {
    let mut g = was.clone();
    if let Some(t) = c.target {
        checks::target(t, goals::kpi_info(&g.kpi).2)?;
        g.target = t;
    }
    if c.deadline.is_some() || c.releases.is_some() {
        let day = checks::deadline(c.releases, c.deadline.as_deref(), seen, today)?;
        g.deadline = day.format("%Y-%m-%d").to_string();
        g.releases = c.releases.filter(|n| *n > 0);
        g.releases_from = g.releases.map(|_| today.format("%Y-%m-%d").to_string());
    }
    if let Some(o) = c.owner {
        g.owner = super::owner(&o);
    }
    if let Some(given) = c.guardrails {
        g.guardrails = match ev {
            Some(ev) => checks::guardrails(ev, &g.kpi, given)?,
            None => Vec::new(),
        };
    }
    Ok(g)
}

/// What changed between `was` and `now`, for the audit log.
fn said(was: &Goal, now: &Goal) -> String {
    let guards = |all: &[Guardrail]| {
        let one = |g: &Guardrail| format!("{} {}", g.kpi, g.limit);
        let all: Vec<String> = all.iter().map(one).collect();
        if all.is_empty() {
            "none".to_owned()
        } else {
            all.join(", ")
        }
    };
    let by = |g: &Goal| match g.releases {
        Some(n) => format!("{} ({n} releases)", g.deadline),
        None => g.deadline.clone(),
    };
    let pairs = [
        ("target", was.target.to_string(), now.target.to_string()),
        ("deadline", by(was), by(now)),
        (
            "guardrails",
            guards(&was.guardrails),
            guards(&now.guardrails),
        ),
    ];
    let mut parts: Vec<String> = pairs
        .into_iter()
        .filter(|(_, a, b)| a != b)
        .map(|(what, a, b)| format!("{what} {a} → {b}"))
        .collect();
    if was.owner != now.owner {
        parts.push("another owner".into());
    }
    if parts.is_empty() {
        parts.push("nothing new".into());
    }
    format!("{}: {}", now.id, parts.join("; "))
}
