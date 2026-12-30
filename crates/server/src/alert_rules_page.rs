//! The *Alert rules* page (#1140): its forms run the same `rules.*`
//! commands as the API, with the signed-in person as the author. Admins
//! change rules; anyone who may see the project reads them.

use std::collections::HashMap;

use axum::Router;
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use openlens_engine::commands::rules::{
    self as cmd, DeclineInput, HistoryInput, ListInput, MAX_REASON, PauseInput, RemoveInput,
    ReplayInput, RestoreInput, SetInput,
};
use openlens_engine::commands::{Command, Error, Host};
use openlens_engine::rules::Rule;
use openlens_engine::rules::hours::DAYS;
use openlens_meta::Project;
use openlens_ui::{AlwaysOn, ProjectInfo, RuleForm, RulesPage};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::AppState;
use crate::alert_rules::{MAX_FIELDS, audit};
use crate::web::html_page;

/// The fields of a posted form, or of the same form tried with GET.
type Fields = HashMap<String, String>;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/p/{project}/rules", get(page).post(save))
        .route("/p/{project}/rules/edit", get(edit))
        .route("/p/{project}/rules/decline", post(decline))
        .route("/p/{project}/rules/{key}/{action}", post(change))
}

fn info(p: &Project) -> ProjectInfo<'_> {
    ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    }
}

fn zone(tz: &str) -> chrono_tz::Tz {
    tz.parse().unwrap_or(chrono_tz::UTC)
}

fn missing() -> Response {
    html_page(
        StatusCode::NOT_FOUND,
        openlens_ui::message("Not found", "No such project."),
    )
}

fn oops(e: &Error) -> Response {
    html_page(
        StatusCode::UNPROCESSABLE_ENTITY,
        openlens_ui::message("Can't do that", &e.to_string()),
    )
}

fn back(id: &str, done: &str) -> Response {
    Redirect::to(&format!(
        "/p/{}/rules?done={done}",
        openlens_ui::url_enc(id)
    ))
    .into_response()
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PageQuery {
    /// Look for drafts although the project wants no rule.
    drafts: Option<String>,
    /// The dismissed ones too.
    dismissed: Option<String>,
    done: Option<String>,
}

/// Which facts are told without a rule, as the alert settings say; none
/// when they cannot be read.
fn always(state: &AppState, project: &str) -> Option<AlwaysOn> {
    let s = openlens_engine::commands::alerts::Settings::read(&state.meta, project).ok()?;
    Some(AlwaysOn {
        down: s.down,
        cert: s.cert,
        budget_spent: s.budget_spent,
    })
}

/// `GET /p/{id}/rules[?drafts=1][&dismissed=1]`.
async fn page(
    _: crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<PageQuery>,
) -> Response {
    let Some(p) = Host::project(&state, &id).await else {
        return missing();
    };
    let caller = crate::commands::caller(&state, &headers);
    let list = ListInput {
        project: p.id.clone(),
    };
    let (rules, unreadable, declined) = match cmd::List::run(&state, &caller, list).await {
        Ok(r) => (r.rules, r.unreadable, r.declined),
        Err(e) => return oops(&e),
    };
    // Each rule's own changes, then those of the rules removed.
    let mut changes = Vec::new();
    let mut changes_lost = false;
    for key in rules.iter().map(|r| Some(r.key.clone())).chain([None]) {
        let all = key.is_none();
        let input = HistoryInput {
            project: p.id.clone(),
            key,
        };
        match cmd::GetHistory::run(&state, &caller, input).await {
            Ok(c) => changes.extend(
                c.into_iter()
                    .filter(|c| !all || rules.iter().all(|r| r.key != c.key))
                    .take(20),
            ),
            Err(e) => {
                tracing::warn!(project = %p.id, "the history of the rules is not read: {e}");
                changes_lost = true;
                break;
            }
        }
    }
    let stopped = openlens_engine::rules::upgrade::to_review(&state.meta, &p.id);
    let tz = crate::auth::tz_for(&state, &headers);
    let (mut reading, mut drafts_lost) = (false, false);
    // They are looked for unless the project said that it wants no rule.
    let wanted = q.drafts.is_some() || declined.is_none() || stopped > 0;
    let drafts = if wanted {
        let (kept, runs) = crate::rule_drafts::get(&state, &p, zone(&tz));
        reading = runs;
        let now = chrono::Utc::now().timestamp();
        // Before the first read, the stored ones alone.
        let kept = kept.unwrap_or_default();
        match kept.shown(&state, &p.id, q.dismissed.is_some(), now) {
            Ok(d) => Some(d),
            Err(e) => {
                tracing::warn!(project = %p.id, "the drafts of rules are not read: {e}");
                drafts_lost = true;
                None
            }
        }
    } else {
        None
    };
    let view = RulesPage {
        rules: &rules,
        unreadable: &unreadable,
        changes: &changes,
        changes_lost,
        drafts: drafts.as_ref(),
        drafts_lost,
        reading,
        declined: declined.as_ref(),
        stopped,
        dismissed: q.dismissed.is_some(),
        always: always(&state, &p.id),
        admin: crate::auth::viewer(&state, &headers).is_some_and(|v| v.admin),
        tz: &tz,
        done: q.done.as_deref(),
    };
    html_page(StatusCode::OK, openlens_ui::rules_page(&info(&p), &view))
}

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
    let days: Vec<&str> = DAYS
        .iter()
        .copied()
        .filter(|d| f.contains_key(&format!("day_{d}")))
        .collect();
    // The zone means something with hours or days only.
    let timed = !days.is_empty() || text("from_hour").is_some() || text("to_hour").is_some();
    let tz = text("tz").filter(|_| timed);
    out.insert("tz".into(), tz.map_or(Value::Null, Value::String));
    out.insert("days".into(), json!(days));
    out.insert("urgent".into(), json!(f.contains_key("urgent")));
    out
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
async fn edit(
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
                html_page(StatusCode::OK, openlens_ui::rule_form(&info(&p), &form))
            }
            Err(e) => refused(&p, form, &e),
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
            Some(r) => form.rule = r.rule,
            None => return oops(&Error::Invalid("There is no such rule.".into())),
        }
    }
    html_page(StatusCode::OK, openlens_ui::rule_form(&info(&p), &form))
}

/// The form again, with what was typed and why it was refused.
fn refused(p: &Project, form: RuleForm<'_>, e: &Error) -> Response {
    let why = e.to_string();
    let form = RuleForm {
        error: Some(&why),
        ..form
    };
    html_page(
        StatusCode::UNPROCESSABLE_ENTITY,
        openlens_ui::rule_form(&info(p), &form),
    )
}

/// `POST /p/{id}/rules`: `rules.set` with every field of the form.
async fn save(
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
        reason: get("reason"),
        tz: &tz,
        ..RuleForm::default()
    };
    if !form.known {
        // A name already taken would change that rule without a word.
        let taken = match state.meta.alert_rules(&p.id) {
            Ok(all) => all.iter().any(|r| r.key == form.key.trim()),
            Err(err) => {
                let e = Error::Unavailable(format!(
                    "The rules could not be read now, so nothing was saved: {err}"
                ));
                return refused(&p, form, &e);
            }
        };
        if taken {
            let e =
                Error::Invalid("A rule already has this short name: choose another one.".into());
            return refused(&p, form, &e);
        }
    }
    let input = SetInput {
        project: p.id.clone(),
        key: form.key.to_owned(),
        fields,
        reason: form.reason.to_owned(),
        by: crate::findings::author(&state, &headers),
    };
    match set(&state, &headers, &p.id, input).await {
        Ok(()) => back(&p.id, "saved"),
        Err(e) => refused(&p, form, &e),
    }
}

/// `rules.set` with its audit entry.
async fn set(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    input: SetInput,
) -> Result<(), Error> {
    let caller = crate::commands::caller(state, headers);
    let r = cmd::Set::run(state, &caller, input).await?;
    let detail = format!("{} ({}): {}", r.key, r.state.as_str(), r.words);
    audit(state, headers, project, "rules.set", &detail);
    Ok(())
}

/// `POST /p/{id}/rules/decline`: `rules.decline`.
async fn decline(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<Fields>,
) -> Response {
    let input = DeclineInput {
        project: id.clone(),
        undo: false,
        reason: f.get("reason").cloned().unwrap_or_default(),
        by: crate::findings::author(&state, &headers),
    };
    let caller = crate::commands::caller(&state, &headers);
    match cmd::Decline::run(&state, &caller, input).await {
        Ok(_) => {
            audit(&state, &headers, &id, "rules.decline", "");
            back(&id, "declined")
        }
        Err(Error::NotFound) => missing(),
        Err(e) => oops(&e),
    }
}

/// One line of at most the longest reason, from text made elsewhere.
fn as_reason(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_REASON)
        .collect()
}

/// `POST /p/{id}/rules/{key}/{pause|resume|remove|restore|accept|dismiss}`.
async fn change(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key, action)): Path<(String, String, String)>,
    Form(f): Form<Fields>,
) -> Response {
    let Some(p) = Host::project(&state, &id).await else {
        return missing();
    };
    let caller = crate::commands::caller(&state, &headers);
    let by = crate::findings::author(&state, &headers);
    let given = |k: &str| {
        f.get(k)
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    let reason = |none: &str| given("reason").unwrap_or_else(|| none.to_owned());
    let remove = |reason: String| RemoveInput {
        project: p.id.clone(),
        key: key.clone(),
        reason,
        by: by.clone(),
    };
    let done = match action.as_str() {
        "pause" => {
            let minutes = match given("minutes").map(|m| m.parse::<u32>()) {
                None => None,
                Some(Ok(m)) => Some(m),
                Some(Err(_)) => {
                    return oops(&Error::Invalid("The pause is a number of minutes.".into()));
                }
            };
            let input = PauseInput {
                project: p.id.clone(),
                key: key.clone(),
                until: None,
                minutes,
                reason: reason(""),
                by,
            };
            cmd::Pause::run(&state, &caller, input).await.map(|_| {
                audit(&state, &headers, &p.id, "rules.pause", &key);
                "paused"
            })
        }
        "resume" | "accept" => {
            let raw = given("fields").unwrap_or_default();
            let mut fields = if raw.is_empty() {
                Map::new()
            } else {
                match serde_json::from_str::<Map<String, Value>>(&raw) {
                    Ok(m) if raw.len() <= MAX_FIELDS => m,
                    _ => return oops(&Error::Invalid("This draft cannot be read.".into())),
                }
            };
            fields.insert("state".into(), json!("active"));
            let (why, word) = if action == "accept" {
                let why = given("evidence").unwrap_or_else(|| "draft accepted".into());
                (as_reason(&why), "saved")
            } else {
                ("resumed from the page".to_owned(), "resumed")
            };
            let input = SetInput {
                project: p.id.clone(),
                key: key.clone(),
                fields,
                reason: reason(&why),
                by,
            };
            set(&state, &headers, &p.id, input).await.map(|()| word)
        }
        "remove" => cmd::Remove::run(&state, &caller, remove(reason("")))
            .await
            .map(|()| {
                audit(&state, &headers, &p.id, "rules.remove", &key);
                "removed"
            }),
        "dismiss" => {
            let input = remove(reason("not needed here"));
            let tz = zone(&crate::auth::tz_for(&state, &headers));
            // The draft that was shown: its history is not read again.
            let shown = crate::rule_drafts::proposed(&state, &p.id, tz, &key);
            let done = if shown.is_some() {
                cmd::dismiss(&state, &p.id, &input, shown)
            } else {
                cmd::Dismiss::run(&state, &caller, input).await
            };
            done.map(|_| {
                audit(&state, &headers, &p.id, "rules.dismiss", &key);
                "dismissed"
            })
        }
        "restore" => {
            // Only an empty one is the latest change.
            let undone = match given("change").map(|c| c.parse()) {
                None => None,
                Some(Ok(c)) => Some(c),
                Some(Err(_)) => {
                    return oops(&Error::Invalid("There is no such change.".into()));
                }
            };
            let input = RestoreInput {
                project: p.id.clone(),
                key: key.clone(),
                change: undone,
                reason: reason("undo"),
                by,
            };
            cmd::Restore::run(&state, &caller, input).await.map(|_| {
                audit(&state, &headers, &p.id, "rules.restore", &key);
                "restored"
            })
        }
        _ => return oops(&Error::Invalid("Unknown action.".into())),
    };
    match done {
        Ok(word) => back(&p.id, word),
        Err(e) => oops(&e),
    }
}
