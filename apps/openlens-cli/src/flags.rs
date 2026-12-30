//! `openlens-cli flags` and `openlens-cli surveys`. Moved out of `main.rs`
//! (file length, #307). `set` changes only what is given, as the MCP tools
//! do (#665, D-282).

use openlens_agentkit::{Body, query_value};
use serde_json::{Map, Value, json};

use crate::commands::{FlagsCmd, SurveysCmd};
use crate::{Client, out};

/// The settings given on the command line, without the others.
fn given<const N: usize>(settings: [(&str, Option<Value>); N]) -> Map<String, Value> {
    settings
        .into_iter()
        .filter_map(|(k, v)| Some((k.to_owned(), v?)))
        .collect()
}

/// `--on`, `--off`, or neither.
fn switch(on: bool, off: bool) -> Option<Value> {
    (on || off).then_some(Value::Bool(on))
}

/// A comma-separated list, when it is given: `""` is an empty one.
fn list(items: Option<&[String]>) -> Option<Value> {
    let kept = |i: &[String]| -> Vec<String> {
        i.iter()
            .map(|x| x.trim().to_owned())
            .filter(|x| !x.is_empty())
            .collect()
    };
    items.map(|i| json!(kept(i)))
}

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
            on,
            off,
            roles,
            accounts,
            description,
            rules,
            seen,
        } => {
            let parsed = rules
                .iter()
                .filter(|r| !r.trim().is_empty())
                .map(|r| openlens_flags::Rule::parse(r))
                .collect::<Result<Vec<_>, String>>()?;
            let change = given([
                ("enabled", switch(*on, *off)),
                ("rollout", rollout.map(Value::from)),
                ("roles", list(roles.as_deref())),
                ("accounts", list(accounts.as_deref())),
                ("description", description.as_deref().map(Value::from)),
                ("rules", (!rules.is_empty()).then(|| json!(parsed))),
                ("seen", seen.as_deref().map(Value::from)),
            ]);
            let path = format!(
                "/api/projects/{}/flags/{}",
                query_value(project),
                query_value(key)
            );
            // An existing flag keeps the rest: its targeting, its variants,
            // its users and its holdout.
            let body = Body::Json(Value::Object(change.clone()));
            let (status, v) = c.call("PATCH", &path, Some(body))?;
            if status == 404 && v["error"] == "no such flag" {
                let mut flag = json!({
                    "key": key, "enabled": true, "rollout": 0, "roles": [],
                    "accounts": [], "description": "", "rules": [],
                    // Not in the place of one created meanwhile (D-351).
                    "seen": "none",
                });
                for (k, v) in change {
                    flag[k.as_str()] = v;
                }
                c.call("PUT", &path, Some(Body::Json(flag)))?
            } else {
                (status, v)
            }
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
        SurveysCmd::List { project, days } => {
            let mut path = format!("/api/projects/{}/surveys", query_value(project));
            if let Some(n) = days {
                path.push_str(&format!("?days={n}"));
            }
            c.call("GET", &path, None)?
        }
        SurveysCmd::Set {
            key,
            project,
            question,
            kind,
            choices,
            trigger,
            sample,
            roles,
            on,
            off,
        } => {
            let all = format!("/api/projects/{}/surveys", query_value(project));
            let (status, v) = c.call("GET", &all, None)?;
            if status != 200 {
                out(&v);
                return Ok(false);
            }
            let stored = v["surveys"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|s| s["key"] == key.as_str());
            let change = given([
                ("question", question.as_deref().map(Value::from)),
                ("kind", kind.as_deref().map(Value::from)),
                ("choices", list(choices.as_deref())),
                ("trigger", trigger.as_deref().map(Value::from)),
                ("sample", sample.map(Value::from)),
                ("roles", list(roles.as_deref())),
                ("enabled", switch(*on, *off)),
            ]);
            let mut survey = if let Some(s) = stored {
                s.clone()
            } else {
                for k in ["question", "kind", "trigger"] {
                    if !change.contains_key(k) {
                        return Err(format!("no survey `{key}` yet: a new one needs --{k}"));
                    }
                }
                json!({ "key": key, "choices": [], "sample": 10, "roles": [], "enabled": true })
            };
            for (k, v) in change {
                survey[k.as_str()] = v;
            }
            let path = format!("{all}/{}", query_value(key));
            c.call("PUT", &path, Some(Body::Json(survey)))?
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cli;
    use crate::commands::Command;
    use crate::http_tests::scripted;

    /// Its method, its path after `/api`, and its body.
    type Request = (String, String, Value);

    /// Run a command line on `answers`: its result, and the requests made.
    fn sent(line: &[&str], answers: &[(u16, Value)]) -> (Result<bool, String>, Vec<Request>) {
        let answers = answers.iter().map(|(s, v)| Some((*s, v.to_string())));
        let (c, seen) = scripted(answers.collect());
        let line = [&["openlens-cli"][..], line].concat();
        let ok = match <Cli as clap::Parser>::parse_from(line).command {
            Command::Flags { action } => run(&c, &action),
            Command::Surveys { action } => surveys(&c, &action),
            _ => Err("another command".into()),
        };
        let seen = seen.lock().unwrap();
        let requests = seen.iter().map(|r| {
            let mut parts = r.splitn(4, ' ');
            let mut next = || parts.next().unwrap_or("").to_owned();
            let (method, path, _) = (next(), next(), next());
            let path = path.trim_start_matches("/api").to_owned();
            let body = serde_json::from_str(&next()).unwrap_or(Value::Null);
            (method, path, body)
        });
        (ok, requests.collect())
    }

    fn no_flag() -> (u16, Value) {
        (404, json!({ "error": "no such flag" }))
    }

    /// Widening a flag says nothing of its roles, its rules or its switch:
    /// they stay, with what the command line cannot give (users, holdout).
    #[test]
    fn a_flag_that_exists_keeps_what_is_not_given() {
        let done = (200, json!({ "flag": {} }));
        let path = "/projects/default/flags/winback";
        for (options, change) in [
            (vec!["--rollout", "100"], json!({ "rollout": 100 })),
            (vec!["--off"], json!({ "enabled": false })),
            (
                vec!["--on", "--roles", "admin,owner", "--rule", "plan in pro"],
                json!({ "enabled": true, "roles": ["admin", "owner"],
                    "rules": [openlens_flags::Rule::parse("plan in pro").unwrap()] }),
            ),
            (
                vec!["--on", "--seen", "0a1b2c"],
                json!({ "enabled": true, "seen": "0a1b2c" }),
            ),
            (
                vec!["--roles", "", "--accounts", "", "--rule", ""],
                json!({ "roles": [], "accounts": [], "rules": [] }),
            ),
        ] {
            let line = [&["flags", "set", "winback"][..], &options].concat();
            let (ok, seen) = sent(&line, std::slice::from_ref(&done));
            assert!(ok.unwrap());
            assert_eq!(seen, [("PATCH".to_owned(), path.to_owned(), change)]);
        }
    }

    #[test]
    fn a_new_flag_is_created_with_the_defaults() {
        let line = ["flags", "set", "new-editor", "--rollout", "10"];
        let created = (200, json!({ "flag": {} }));
        let (ok, seen) = sent(&line, &[no_flag(), created]);
        assert!(ok.unwrap());
        assert_eq!((seen.len(), seen[1].0.as_str()), (2, "PUT"));
        assert_eq!(
            seen[1].2,
            json!({ "key": "new-editor", "enabled": true, "rollout": 10, "roles": [],
                "accounts": [], "description": "", "rules": [], "seen": "none" })
        );
        // Another refusal is said, and creates nothing.
        let unknown = (404, json!({ "error": "unknown project" }));
        let (ok, seen) = sent(&line, &[unknown]);
        assert!(!ok.unwrap());
        assert_eq!(seen.len(), 1);
    }

    #[test]
    fn a_survey_that_exists_keeps_what_is_not_given() {
        let stored = json!({ "key": "nps", "question": "Easy?", "kind": "rating", "choices": [],
            "trigger": "entry_saved", "sample": 50, "roles": ["admin"], "enabled": false,
            "target": { "cohort": "churned" } });
        let all = (200, json!({ "surveys": [stored], "results": [] }));
        let saved = (200, json!({ "survey": {} }));
        let line = ["surveys", "set", "nps", "--question", "Was it easy?"];
        let (ok, seen) = sent(&line, &[all.clone(), saved.clone()]);
        assert!(ok.unwrap());
        let mut expected = stored.clone();
        expected["question"] = json!("Was it easy?");
        assert_eq!((seen[1].0.as_str(), &seen[1].2), ("PUT", &expected));
        assert_eq!(seen[1].1, "/projects/default/surveys/nps");

        // A new one needs its question, its kind and its event.
        let line = ["surveys", "set", "other", "--question", "Easy?"];
        let (failed, seen) = sent(&line, std::slice::from_ref(&all));
        assert!(failed.unwrap_err().contains("--kind"));
        assert_eq!(seen.len(), 1, "nothing is written");
        let line = [&line[..], &["--kind", "rating", "--trigger", "saved"]].concat();
        let (ok, seen) = sent(&line, &[all, saved]);
        assert!(ok.unwrap());
        assert_eq!(
            seen[1].2,
            json!({ "key": "other", "question": "Easy?", "kind": "rating", "choices": [],
                "trigger": "saved", "sample": 10, "roles": [], "enabled": true })
        );
    }
}
