//! `visitors.agents` (#1094, D-233): the sessions browsing agents made,
//! apart from people, and the controls they cannot name. Written in
//! [`crate::agent_visitors`].

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::agent_visitors::{self, AgentVisitors, MAX_DAYS};

/// The input of `visitors.agents`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Input {
    /// Project id.
    pub project: String,
    /// Days read, 1 to 30 (30 when absent).
    #[serde(default)]
    pub days: Option<i64>,
}

/// The answer of `visitors.agents`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Output {
    /// Days read.
    pub days: i64,
    /// The sessions and the controls.
    #[serde(flatten)]
    pub visitors: AgentVisitors,
    /// What the numbers do not say.
    pub notes: Vec<String>,
}

/// `visitors.agents`: the sessions by agents.
pub struct Agents;

impl Command for Agents {
    const NAME: &'static str = "visitors.agents";
    const ACCESS: Access = Access::Read;
    type Input = Input;
    type Output = Output;

    async fn run<H: Host>(host: &H, _: &Caller, input: Input) -> Result<Output, Error> {
        let days = input.days.unwrap_or(MAX_DAYS);
        if !(1..=MAX_DAYS).contains(&days) {
            return Err(Error::Invalid(format!("days must be 1 to {MAX_DAYS}")));
        }
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        let visitors =
            agent_visitors::read(host.query(), &p.id, map.as_ref(), days, chrono::Utc::now())
                .await
                .map_err(|e| Error::Unavailable(e.to_string()))?;
        Ok(Output {
            days,
            visitors,
            notes: vec![
                "An agent that neither signs its requests nor says its browser is automated still counts as a person.".to_owned(),
                "Automated tests that open the production app count as agents.".to_owned(),
            ],
        })
    }
}
