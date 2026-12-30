//! MCP tools over the `rules.*` commands (#1139, D-201): read a project's
//! alert rules and their history, and change them. Both are in the
//! product profile: the agent that wires an app also sets its rules. Like
//! every tool, they call the REST API (D-020).

use openlens_mcp::{Effect, ToolSpec};
use serde_json::{Map, Value, json};

use crate::{Api, Body, query_value};

fn s<'a>(args: &'a Value, k: &str) -> Option<&'a str> {
    args.get(k)
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
}

fn at(args: &Value, tail: &str) -> String {
    format!(
        "/api/projects/{}/{tail}",
        query_value(s(args, "project").unwrap_or("default"))
    )
}

fn send(c: &dyn Api, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let (st, v) = c.call(method, path, body.map(Body::Json))?;
    if (200..300).contains(&st) {
        Ok(v)
    } else {
        Err(crate::api_error(st, &v))
    }
}

fn key(args: &Value) -> Result<String, String> {
    s(args, "key")
        .map(query_value)
        .ok_or_else(|| "key (of a rule, from `alert_rules`) is required".to_owned())
}

/// The tools of this module.
pub(crate) fn specs() -> Vec<ToolSpec> {
    let with = crate::mcp_schema::with;
    let mut fields = json!({
            "state":{"description":"active (the default of a new rule) or draft, which never sends","type":"string","enum":["active","draft"]},
            "measure":{"description":"What is measured, in production","type":"string","enum":["events","active_users","error_sessions","failed_requests","route_5xx","route_p95","route_requests","dependency_failures","success_event","web_vital","error_budget","new_error","job_gap","job_time","completion","error_free_sessions","feature_lcp_p75","feature_inp_p75","rating"]},
            "subject":{"description":"A route (`POST /api/orders`), a host, a feature key (success_event, completion, error_free_sessions, feature_lcp_p75, feature_inp_p75, rating) or LCP, INP, CLS, FCP, TTFB (web_vital), or a job; none on route_5xx, route_p95, dependency_failures and the job measures: the worst of all","type":["string","null"]},
            "condition":{"description":"above or below value; nothing during the window; rises or falls by more than value percent","type":"string","enum":["above","below","nothing","rises","falls"]},
            "value":{"description":"Percent for shares, ms for times, days for error_budget; for job_gap, percent of the usual gap since the last check-in; for job_time, percent of the usual run time; for rating, 1 to 5; else a count","type":["number","null"]},
            "against":{"description":"What rises and falls compare with (default: week)","type":"string","enum":["previous","day","week"]},
            "window_minutes":{"description":"The window measured, or how long nothing lasts (default: 60)","type":"integer","minimum":5,"maximum":10080}
    });
    let when = json!({
            "min_sample":{"description":"No verdict under this many sessions, requests, calls…","type":"integer","minimum":0},
            "from_hour":{"description":"First hour watched, 0 to 23","type":["integer","null"]},
            "to_hour":{"description":"End of the hours watched, 1 to 24","type":["integer","null"]},
            "days":{"description":"Days watched (default: all)","type":"array","items":{"type":"string","enum":["mon","tue","wed","thu","fri","sat","sun"]}},
            "tz":{"description":"Time zone of the hours and days, required with them (Europe/Paris)","type":["string","null"]},
            "wait_minutes":{"description":"Minutes it keeps firing before it is announced","type":"integer","minimum":0,"maximum":1440},
            "urgent":{"description":"Quiet hours never hold it","type":"boolean"}
    });
    if let (Some(all), Some(more)) = (fields.as_object_mut(), when.as_object()) {
        all.extend(more.clone());
    }
    vec![
        ToolSpec {
            name: "alert_rules",
            effect: Effect::ReadOnly,
            description: "The alert rules of a project. OpenLens holds no threshold of its own: it measures, and warns on these rules. view=list (default): each rule with its key, state (draft, active, paused, dismissed), words, fields, author, reason, last check (outcome, value, sample), gauge (value and limit in words, and where each stands on one scale from 0 to 1; no_gauge says why there is none) and when it last fired; `unreadable` names stored rules that cannot be read and watch nothing: remove and set them again. view=history: who changed what, when, why, and the value before; of one rule with key, else of all. view=drafts: rules to choose from, made from the app's last 28 days, each with the numbers behind it and how many times it would have fired; values are empty when there is too little history: ask the owner. view=replay: how often a rule would have fired, with `fields` tried over the rule or draft `key`, and the worst value of each day beside the limit (`points`, `limit`); do it before you set a value.",
            input_schema: json!({"type":"object","properties":with(json!({
                "view":{"description":"What to read (default: list)","type":"string","enum":["list","history","drafts","replay"]},
                "key":{"description":"A rule's key: its history only, or the rule or draft to replay","type":"string"},
                "fields":{"description":"view=replay: the fields to try, as set_alert_rule takes them","type":"object"},
                "dismissed":{"description":"view=drafts: the refused ones too","type":"boolean"},
                "tz":{"description":"view=drafts and replay: time zone of the hours and dates (Europe/Paris; default: UTC)","type":"string"}
            }))}),
        },
        ToolSpec {
            name: "set_alert_rule",
            effect: Effect::Destructive,
            description: "Change an alert rule; you may do it alone with a write token, and the owner sees who, why and the value before. Always give a reason. action=set creates the rule `key` or changes the fields given (`fields`: null clears one, except state). action=pause: until or minutes, else until resumed (resume: action=set with fields {\"state\":\"active\"}). action=remove. action=dismiss: refuses a draft, which is not proposed again. action=restore: undoes the last change, or `change` (an id from the history). action=decline: your user wants no rule at all; the reason is their words, and nobody asks again (undo: true forgets it). Take the values from the app's own numbers and its owner, never from a general rule. Example: {\"key\":\"silence\",\"fields\":{\"measure\":\"events\",\"condition\":\"nothing\",\"window_minutes\":120,\"days\":[\"mon\",\"tue\",\"wed\",\"thu\",\"fri\"],\"from_hour\":8,\"to_hour\":19,\"tz\":\"Europe/Paris\"},\"reason\":\"office hours app\"}.",
            input_schema: json!({"type":"object","properties":with(json!({
                "action":{"description":"What to do (default: set)","type":"string","enum":["set","pause","remove","dismiss","restore","decline"]},
                "key":{"description":"The rule's key, required except to decline: a-z, 0-9, -, _ and .","type":"string","maxLength":80},
                "reason":{"description":"Why, in one line, for whoever reads the history","type":"string","maxLength":500},
                "fields":{"description":"The fields to set (action=set)","type":"object","additionalProperties":false,"properties":fields},
                "until":{"description":"End of the pause: RFC 3339, or YYYY-MM-DD HH:MM in UTC","type":"string"},
                "minutes":{"description":"Length of the pause, instead of until","type":"integer","minimum":1},
                "undo":{"description":"action=decline: forget the answer","type":"boolean"},
                "change":{"description":"The change to undo, by its id in the history (default: the last one)","type":"integer"}
            })),"required":["reason"]}),
        },
    ]
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    match name {
        "alert_rules" => Some(read(c, args)),
        "set_alert_rule" => Some(write(c, args)),
        _ => None,
    }
}

fn tz(args: &Value) -> String {
    s(args, "tz").map_or_else(String::new, |t| format!("&tz={}", query_value(t)))
}

fn read(c: &dyn Api, args: &Value) -> Result<Value, String> {
    match s(args, "view").unwrap_or("list") {
        "list" => send(c, "GET", &at(args, "alert-rules"), None),
        "history" => {
            let q = s(args, "key").map_or_else(String::new, |k| format!("?key={}", query_value(k)));
            send(c, "GET", &at(args, &format!("alert-rule-history{q}")), None)
        }
        "drafts" => {
            let dismissed = args.get("dismissed").and_then(Value::as_bool) == Some(true);
            let q = format!("alert-rule-drafts?dismissed={dismissed}{}", tz(args));
            send(c, "GET", &at(args, &q), None)
        }
        "replay" => {
            let fields = match args.get("fields") {
                Some(v @ Value::Object(_)) => v.to_string(),
                None => String::new(),
                Some(_) => return Err("fields: an object of the fields to try".into()),
            };
            let q = format!(
                "alert-rule-replay?key={}&fields={}{}",
                query_value(s(args, "key").unwrap_or_default()),
                query_value(&fields),
                tz(args)
            );
            send(c, "GET", &at(args, &q), None)
        }
        other => Err(format!(
            "unknown view {other}: list, history, drafts or replay"
        )),
    }
}

fn write(c: &dyn Api, args: &Value) -> Result<Value, String> {
    let reason = s(args, "reason").unwrap_or_default();
    if s(args, "action") == Some("decline") {
        let undo = args.get("undo").and_then(Value::as_bool) == Some(true);
        let body = json!({ "reason": reason, "undo": undo });
        return send(c, "PUT", &at(args, "alert-rules-declined"), Some(body));
    }
    let k = key(args)?;
    let rule = format!("alert-rules/{k}");
    let pick = |names: &[&str]| -> Value {
        let mut m: Map<String, Value> = names
            .iter()
            .filter_map(|n| args.get(*n).map(|v| ((*n).to_owned(), v.clone())))
            .collect();
        m.insert("reason".into(), json!(reason));
        Value::Object(m)
    };
    match s(args, "action").unwrap_or("set") {
        "set" => {
            let mut body = match args.get("fields") {
                Some(Value::Object(m)) => m.clone(),
                None => Map::new(),
                Some(_) => return Err("fields: an object of the fields to set".into()),
            };
            body.insert("reason".into(), json!(reason));
            send(c, "PUT", &at(args, &rule), Some(Value::Object(body)))
        }
        "pause" => send(
            c,
            "POST",
            &at(args, &format!("{rule}/pause")),
            Some(pick(&["until", "minutes"])),
        ),
        "remove" => send(
            c,
            "DELETE",
            &at(args, &format!("{rule}?reason={}", query_value(reason))),
            None,
        ),
        "dismiss" => send(
            c,
            "POST",
            &at(args, &format!("{rule}/dismiss")),
            Some(pick(&[])),
        ),
        "restore" => send(
            c,
            "POST",
            &at(args, &format!("{rule}/restore")),
            Some(pick(&["change"])),
        ),
        other => Err(format!(
            "unknown action {other}: set, pause, remove, dismiss, restore or decline"
        )),
    }
}
