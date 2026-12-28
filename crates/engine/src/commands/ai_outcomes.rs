//! `ai.outcomes` (#1101, D-221): what becomes of the answers of each AI
//! feature, per prompt version and per model. Counts and shares only: the
//! event holds no content. The rules are in [`crate::ai_outcomes`].

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host, input};
use crate::ai_outcomes::{self, AiOutcomes, DEFAULT_DAYS, MAX_DAYS};

/// The input of `ai.outcomes`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutcomesInput {
    /// Project id.
    pub project: String,
    /// One feature key of the map; none: every AI feature.
    #[serde(default)]
    pub feature: Option<String>,
    /// Days of the period, 1 to 90 (30 when absent).
    #[serde(default)]
    pub days: Option<i64>,
    /// Environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
}

/// `ai.outcomes`: what becomes of the AI features' answers.
pub struct Outcomes;

impl Command for Outcomes {
    const NAME: &'static str = "ai.outcomes";
    const ACCESS: Access = Access::Read;
    type Input = OutcomesInput;
    type Output = AiOutcomes;

    async fn run<H: Host>(host: &H, _: &Caller, input: OutcomesInput) -> Result<AiOutcomes, Error> {
        let days = input::bounded("days", input.days, DEFAULT_DAYS, MAX_DAYS)?;
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        let feature = input::feature(map.as_ref(), input.feature.as_deref());
        let f = crate::Filters {
            environment: input::environment(input.environment.as_deref()),
            ..crate::Filters::default()
        };
        ai_outcomes::outcomes(
            host.query(),
            &p.id,
            map.as_ref(),
            &f,
            feature.as_deref(),
            days,
        )
        .await
        .map_err(input::unreadable)
    }
}
