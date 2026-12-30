//! `openlens-cli change-goal` (D-380): change a goal that runs
//! (`goals.change`), through the REST API.

use clap::Args;
use openlens_agentkit::{Body, query_value};
use serde_json::{Value, json};

use crate::{Client, out};

/// What to change; an option left out keeps its value.
#[derive(Args)]
pub(crate) struct ChangeGoal {
    /// The goal's id, as `goals` lists it.
    goal: String,
    /// The new target, in the units of its KPI (a share as 0 to 1).
    #[arg(long)]
    target: Option<f64>,
    /// The new last day, YYYY-MM-DD.
    #[arg(long, conflicts_with = "releases")]
    deadline: Option<String>,
    /// Or a number of releases, counted from today.
    #[arg(long)]
    releases: Option<u32>,
    /// Who owns it; "" for nobody.
    #[arg(long)]
    owner: Option<String>,
    /// A KPI that must not get worse, with its limit or not: `error_rate`
    /// or `error_rate=0.02`. Repeat it, up to three. They take the place of
    /// those the goal has.
    #[arg(long = "guardrail")]
    guardrails: Vec<String>,
    /// Remove its guardrails.
    #[arg(long, conflicts_with = "guardrails")]
    no_guardrails: bool,
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
}

/// `error_rate=0.02` as the API takes it.
fn guardrail(given: &str) -> Result<Value, String> {
    let Some((kpi, limit)) = given.rsplit_once('=') else {
        return Ok(json!({ "kpi": given }));
    };
    let limit: f64 = limit
        .parse()
        .map_err(|_| format!("--guardrail {given}: the limit is a number, such as 0.02"))?;
    Ok(json!({ "kpi": kpi, "limit": limit }))
}

fn body(g: &ChangeGoal) -> Result<Value, String> {
    let mut b = json!({});
    if let Some(t) = g.target {
        b["target"] = json!(t);
    }
    if let Some(d) = &g.deadline {
        b["deadline"] = json!(d);
    }
    if let Some(n) = g.releases {
        b["releases"] = json!(n);
    }
    if let Some(o) = &g.owner {
        b["owner"] = json!(o);
    }
    if g.no_guardrails || !g.guardrails.is_empty() {
        let all: Result<Vec<Value>, String> = g.guardrails.iter().map(|x| guardrail(x)).collect();
        b["guardrails"] = Value::Array(all?);
    }
    Ok(b)
}

/// `PATCH /api/projects/{project}/goals/{goal}`: true when it was changed.
pub(crate) fn change(c: &Client, g: &ChangeGoal) -> Result<bool, String> {
    let path = format!(
        "/api/projects/{}/goals/{}",
        query_value(&g.project),
        query_value(&g.goal)
    );
    let (status, v) = c.call("PATCH", &path, Some(Body::Json(body(g)?)))?;
    out(&v);
    Ok(status == 200)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_given_is_sent() {
        let mut g = ChangeGoal {
            goal: "g1".into(),
            target: Some(0.02),
            deadline: None,
            releases: None,
            owner: None,
            guardrails: vec!["success:pay=0.8".into(), "error_rate".into()],
            no_guardrails: false,
            project: "default".into(),
        };
        assert_eq!(
            body(&g).unwrap(),
            json!({"target": 0.02, "guardrails": [
                {"kpi": "success:pay", "limit": 0.8}, {"kpi": "error_rate"},
            ]})
        );
        g.guardrails = vec!["error_rate=low".into()];
        assert!(body(&g).unwrap_err().contains("is a number"));
        g.guardrails.clear();
        g.no_guardrails = true;
        g.target = None;
        assert_eq!(body(&g).unwrap(), json!({"guardrails": []}));
    }
}
