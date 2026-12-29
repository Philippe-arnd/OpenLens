//! The journeys people really take, as a command (#1093, D-248).
//! `journeys.export` gives the spec an agent turns into end-to-end tests.
//! Written in [`crate::real_journeys`].

use serde::{Deserialize, Serialize};

use super::features::environment;
use super::{Access, Caller, Command, Error, Host};
use crate::real_journeys::{self, Export as Spec};

/// The input of `journeys.export`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExportInput {
    /// Project id (the REST route takes it from the path).
    #[serde(default)]
    pub project: String,
    /// The environment read (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
}

/// `journeys.export`: the most frequent paths into each success event.
pub struct Export;

impl Command for Export {
    const NAME: &'static str = "journeys.export";
    const ACCESS: Access = Access::Read;
    type Input = ExportInput;
    type Output = Spec;

    async fn run<H: Host>(host: &H, _: &Caller, input: ExportInput) -> Result<Spec, Error> {
        let environment = environment(input.environment.as_deref())?;
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        let f = crate::Filters {
            environment,
            ..crate::Filters::default()
        };
        real_journeys::export(host.query(), &p.id, map.as_ref(), &f)
            .await
            .map_err(|e| match e {
                crate::EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
                crate::EngineError::Query(_) | crate::EngineError::Unread(_) => {
                    Error::Unavailable(e.to_string())
                }
            })
    }
}
