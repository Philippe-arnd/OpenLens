//! `openlens-cli flags` and `openlens-cli surveys`. Moved out of `main.rs`
//! as is (file length, #307).

use openlens_agentkit::{Body, query_value};
use serde_json::json;

use crate::commands::{FlagsCmd, SurveysCmd};
use crate::{Client, out};

/// Run one `flags` subcommand: true when the server agreed.
pub(crate) fn run(c: &Client, action: &FlagsCmd) -> Result<bool, String> {
    let (status, v) = match action {
        FlagsCmd::List { project } => c.call(
            "GET",
            &format!("/api/projects/{}/flags", query_value(project)),
            None,
        )?,
        FlagsCmd::Set {
            key,
            project,
            rollout,
            off,
            roles,
            accounts,
            description,
            rules,
        } => {
            let rules = rules
                .iter()
                .map(|r| openlens_flags::Rule::parse(r))
                .collect::<Result<Vec<_>, String>>()?;
            c.call(
                "PUT",
                &format!(
                    "/api/projects/{}/flags/{}",
                    query_value(project),
                    query_value(key)
                ),
                Some(Body::Json(json!({
                    "key": key, "enabled": !off, "rollout": rollout, "roles": roles,
                    "accounts": accounts, "description": description, "rules": rules,
                }))),
            )?
        }
        FlagsCmd::Delete { key, project } => c.call(
            "DELETE",
            &format!(
                "/api/projects/{}/flags/{}",
                query_value(project),
                query_value(key)
            ),
            None,
        )?,
    };
    out(&v);
    Ok(status == 200)
}

/// Run one `surveys` subcommand: true when the server agreed.
pub(crate) fn surveys(c: &Client, action: &SurveysCmd) -> Result<bool, String> {
    let (status, v) = match action {
        SurveysCmd::List { project } => c.call(
            "GET",
            &format!("/api/projects/{}/surveys", query_value(project)),
            None,
        )?,
        SurveysCmd::Set {
            key,
            project,
            question,
            kind,
            choices,
            trigger,
            sample,
            roles,
            off,
        } => c.call(
            "PUT",
            &format!(
                "/api/projects/{}/surveys/{}",
                query_value(project),
                query_value(key)
            ),
            Some(Body::Json(json!({
                "key": key, "question": question, "kind": kind, "choices": choices,
                "trigger": trigger, "sample": sample, "roles": roles, "enabled": !off,
            }))),
        )?,
        SurveysCmd::Delete { key, project } => c.call(
            "DELETE",
            &format!(
                "/api/projects/{}/surveys/{}",
                query_value(project),
                query_value(key)
            ),
            None,
        )?,
    };
    out(&v);
    Ok(status == 200)
}
