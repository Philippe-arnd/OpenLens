//! The goals' status (`ask.goals`) as the model reads it.

use openlens_engine::commands::ask::{Goals, GoalsStatus, ProjectInput};
use openlens_engine::commands::{Caller, Command, Error};

use crate::AppState;

async fn status(state: &AppState, project: &str) -> Result<GoalsStatus, Error> {
    let input = ProjectInput {
        project: project.to_owned(),
    };
    Goals::run(state, &Caller::default(), input).await
}

/// The section of the project brief; empty without a goal.
pub(super) async fn section(state: &AppState, project: &str) -> Result<String, Error> {
    let GoalsStatus { missed, goals } = status(state, project).await?;
    if goals.is_empty() {
        return Ok(String::new());
    }
    let mut s = String::from("\n## Goals\n");
    for (line, st) in goals.iter().take(10) {
        s.push_str(&format!("- {line}: {st}\n"));
    }
    for o in missed {
        s.push_str(&format!("- objective missed: {o}\n"));
    }
    Ok(s)
}

/// The result of the `goals` tool.
pub(super) async fn table(state: &AppState, project: &str) -> Result<String, Error> {
    let GoalsStatus { missed, goals } = status(state, project).await?;
    let mut t = String::from("goal\tstatus");
    for (l, s) in goals {
        t.push_str(&format!("\n{l}\t{s}"));
    }
    for o in missed {
        t.push_str(&format!("\nobjective missed: {o}\t"));
    }
    Ok(t)
}
