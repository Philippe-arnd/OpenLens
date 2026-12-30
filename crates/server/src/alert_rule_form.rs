//! The form of one alert rule (#1378), in a dialog over the *Alert rules*
//! page: a new rule, a stored one or a draft, tried on the history with GET
//! and saved with the same `rules.set` as the API.

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use openlens_engine::commands::rules::{self as cmd, ListInput, ReplayInput, SetInput};
use openlens_engine::commands::{Command, Error, Host};
use openlens_engine::rules::hours::DAYS;
use openlens_engine::rules::{MAX_KEY, Rule, State as RuleState};
use openlens_meta::Project;
use openlens_ui::{RuleForm, Watch};
use serde_json::{Map, Value, json};

use crate::AppState;
use crate::alert_rules::MAX_FIELDS;
use crate::alert_rules_page::{Fields, back, missing, oops, set, with_form};

/// The rule's fields as `rules.set` takes them, from the form: every one
/// is sent, an empty one clears it.
fn fields_of(f: &Fields) -> Map<String, Value> {
    let text = |k: &str| {
        f.get(k)
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    // What is not a number is sent as typed: the command says what is
    // wrong with it.
    let number = |k: &str| {
        text(k).map_or(Value::Null, |v| {
            serde_json::from_str::<serde_json::Number>(&v).map_or(json!(v), Value::Number)
        })
    };
    let mut out = Map::new();
    for k in ["measure", "subject", "condition", "against", "state"] {
        out.insert(k.into(), text(k).map_or(Value::Null, Value::String));
    }
    for k in [
        "value",
        "window_minutes",
        "min_sample",
        "wait_minutes",
        "from_hour",
        "to_hour",
    ] {
        out.insert(k.into(), number(k));
    }
    let mut days: Vec<&str> = DAYS
        .iter()
        .copied()
        .filter(|d| f.contains_key(&format!("day_{d}")))
        .collect();
    // A choice just made replaces the days and the hours; else those typed
    // are the truth, whatever the choice beside them says.
    let chosen = f.get("watch").filter(|w| f.get("watched") != Some(*w));
    if let Some((on, hours)) = chosen.and_then(|w| Watch::parse(w)).and_then(Watch::sets) {
        days = on.to_vec();
        let at = |h: Option<u8>| h.map_or(Value::Null, |h| json!(h));
        out.insert("from_hour".into(), at(hours.map(|h| h.0)));
        out.insert("to_hour".into(), at(hours.map(|h| h.1)));
    }
    // The zone means something with hours or days only.
    let set = |k: &str| out.get(k).is_some_and(|v: &Value| !v.is_null());
    let timed = !days.is_empty() || set("from_hour") || set("to_hour");
    let tz = text("tz").filter(|_| timed);
    out.insert("tz".into(), tz.map_or(Value::Null, Value::String));
    out.insert("days".into(), json!(days));
    out.insert("urgent".into(), json!(f.contains_key("urgent")));
    if f.contains_key("draft") {
        out.insert("state".into(), json!("draft"));
    }
    out
}

/// A free short name for `rule`, made from what it measures, with a number
/// when it is taken.
fn name_of(rule: &Rule, taken: &[String]) -> String {
    let mut name = String::new();
    let of = rule.subject.as_deref().unwrap_or_default();
    for c in format!("{} {of}", rule.measure.as_str()).chars() {
        if c.is_ascii_alphanumeric() {
            name.push(c.to_ascii_lowercase());
        } else if !name.ends_with('-') {
            name.push('-');
        }
    }
    // Room for the number.
    let name: String = name.chars().take(MAX_KEY - 4).collect();
    let name = name.trim_end_matches('-');
    if taken.iter().all(|k| k != name) {
        return name.to_owned();
    }
    let mut n = 2;
    while taken.iter().any(|k| *k == format!("{name}-{n}")) {
        n += 1;
    }
    format!("{name}-{n}")
}

/// The rule of `fields`, leaving out what cannot be read, to fill the form
/// again.
fn lenient(fields: &Map<String, Value>) -> Rule {
    let mut rule = Rule::default();
    for (k, x) in fields.iter().filter(|(_, x)| !x.is_null()) {
        let Ok(Value::Object(mut v)) = serde_json::to_value(&rule) else {
            continue;
        };
        v.insert(k.clone(), x.clone());
        if let Ok(r) = serde_json::from_value(Value::Object(v)) {
            rule = r;
        }
    }
    rule
}

/// `GET /p/{id}/rules/edit`: a new rule; `?key=` a stored one, `?fields=`
/// a draft's (JSON); with `?try=1`, the form's own fields and how often
/// the rule would have fired.
pub(crate) async fn edit(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(f): Query<Fields>,
) -> Response {
    let Some(p) = Host::project(&state, &id).await else {
        return missing();
    };
    let caller = crate::commands::caller(&state, &headers);
    let tz = crate::auth::tz_for(&state, &headers);
    let get = |k: &str| f.get(k).map(String::as_str).unwrap_or_default();
    let mut form = RuleForm {
        key: get("key"),
        known: !get("key").is_empty(),
        reason: get("reason"),
        draft: f.contains_key("draft"),
        tz: &tz,
        ..RuleForm::default()
    };
    if get("try") == "1" {
        form.known = f.contains_key("known");
        let mut fields = fields_of(&f);
        fields.remove("state");
        form.rule = lenient(&fields);
        let input = ReplayInput {
            project: p.id.clone(),
            key: None,
            fields,
            tz: None,
        };
        return match cmd::GetReplay::run(&state, &caller, input).await {
            Ok(r) => {
                form.tried = Some(&r);
                with_form(&state, &headers, &p, StatusCode::OK, &form).await
            }
            Err(e) => refused(&state, &headers, &p, form, &e).await,
        };
    }
    if !get("fields").is_empty() {
        let raw = get("fields");
        match serde_json::from_str::<Rule>(raw) {
            Ok(r) if raw.len() <= MAX_FIELDS => form.rule = r,
            _ => return oops(&Error::Invalid("This draft cannot be read.".into())),
        }
    } else if form.known {
        let list = ListInput {
            project: p.id.clone(),
        };
        let stored = match cmd::List::run(&state, &caller, list).await {
            Ok(r) => r.rules.into_iter().find(|r| r.key == form.key),
            Err(e) => return oops(&e),
        };
        match stored {
            Some(r) => {
                form.draft = r.state == RuleState::Draft;
                form.rule = r.rule;
            }
            None => return oops(&Error::Invalid("There is no such rule.".into())),
        }
    }
    with_form(&state, &headers, &p, StatusCode::OK, &form).await
}

/// The form again, with what was typed and why it was refused.
async fn refused(
    state: &AppState,
    headers: &HeaderMap,
    p: &Project,
    form: RuleForm<'_>,
    e: &Error,
) -> Response {
    let why = e.to_string();
    let form = RuleForm {
        error: Some(&why),
        ..form
    };
    with_form(state, headers, p, StatusCode::UNPROCESSABLE_ENTITY, &form).await
}

/// `POST /p/{id}/rules`: `rules.set` with every field of the form.
pub(crate) async fn save(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<Fields>,
) -> Response {
    let Some(p) = Host::project(&state, &id).await else {
        return missing();
    };
    let get = |k: &str| f.get(k).map(String::as_str).unwrap_or_default();
    let fields = fields_of(&f);
    let tz = crate::auth::tz_for(&state, &headers);
    let form = RuleForm {
        key: get("key"),
        known: f.contains_key("known"),
        rule: lenient(&fields),
        draft: f.contains_key("draft"),
        reason: get("reason"),
        tz: &tz,
        ..RuleForm::default()
    };
    let mut key = form.key.trim().to_owned();
    if !form.known {
        // A name already taken would change that rule without a word.
        let taken: Vec<String> = match state.meta.alert_rules(&p.id) {
            Ok(all) => all.into_iter().map(|r| r.key).collect(),
            Err(err) => {
                let e = Error::Unavailable(format!(
                    "The rules could not be read now, so nothing was saved: {err}"
                ));
                return refused(&state, &headers, &p, form, &e).await;
            }
        };
        if key.is_empty() {
            key = name_of(&form.rule, &taken);
        } else if taken.contains(&key) {
            let e =
                Error::Invalid("A rule already has this short name: choose another one.".into());
            return refused(&state, &headers, &p, form, &e).await;
        }
    }
    let reason = match form.reason.trim() {
        "" if form.known => "changed from the page",
        "" => "added from the page",
        why => why,
    };
    let input = SetInput {
        project: p.id.clone(),
        key,
        fields,
        reason: reason.to_owned(),
        by: crate::findings::author(&state, &headers),
    };
    match set(&state, &headers, &p.id, input).await {
        Ok(()) => back(&p.id, "saved"),
        Err(e) => refused(&state, &headers, &p, form, &e).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_made_from_what_the_rule_watches_and_is_always_free() {
        let rule = Rule {
            measure: openlens_engine::rules::Measure::RouteP95,
            subject: Some("POST /api/orders/{id}".into()),
            ..Rule::default()
        };
        let mut taken = Vec::new();
        for _ in 0..3 {
            let name = name_of(&rule, &taken);
            assert!(name.starts_with("route-p95-post-api-orders"), "{name}");
            assert!(openlens_engine::rules::check_key(&name).is_ok(), "{name}");
            assert!(!taken.contains(&name), "{name}");
            taken.push(name);
        }
        let long = Rule {
            subject: Some("é/".repeat(200)),
            ..rule
        };
        assert!(openlens_engine::rules::check_key(&name_of(&long, &[])).is_ok());
    }
}
