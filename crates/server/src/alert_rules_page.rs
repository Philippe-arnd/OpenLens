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
    RestoreInput, SetInput,
};
use openlens_engine::commands::{Command, Error, Host};
use openlens_engine::rules::drafts::Drafts;
use openlens_meta::Project;
use openlens_ui::{AlwaysOn, OrdersView, ProjectInfo, RuleForm, RulesPage};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::AppState;
use crate::alert_rule_form as form;
use crate::alert_rules::{MAX_FIELDS, audit};
use crate::web::html_page;

/// The fields of a posted form, or of the same form tried with GET.
pub(crate) type Fields = HashMap<String, String>;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/p/{project}/rules", get(page).post(form::save))
        .route("/p/{project}/rules/edit", get(form::edit))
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

pub(crate) fn missing() -> Response {
    html_page(
        StatusCode::NOT_FOUND,
        openlens_ui::message("Not found", "No such project."),
    )
}

pub(crate) fn oops(e: &Error) -> Response {
    html_page(
        StatusCode::UNPROCESSABLE_ENTITY,
        openlens_ui::message("Can't do that", &e.to_string()),
    )
}

pub(crate) fn back(id: &str, done: &str) -> Response {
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

/// What OpenLens may do by itself; the rules stay when it cannot be read.
fn orders(state: &AppState, headers: &HeaderMap, project: &str) -> OrdersView {
    crate::orders::view(state, headers, project).unwrap_or_else(|e| OrdersView {
        unavailable: Some(e.to_string()),
        ..OrdersView::default()
    })
}

/// What the page shows, read once.
#[derive(Default)]
struct Loaded {
    rules: Vec<cmd::RuleView>,
    unreadable: Vec<String>,
    declined: Option<cmd::Declined>,
    changes: Vec<cmd::ChangeView>,
    changes_lost: bool,
    drafts: Option<Drafts>,
    drafts_lost: bool,
    reading: bool,
    stopped: usize,
    dismissed: bool,
    always: Option<AlwaysOn>,
    admin: bool,
    tz: String,
    orders: Option<OrdersView>,
    /// Why the rules cannot be read.
    lost: Option<String>,
}

impl Loaded {
    /// Everything but the rules says in its place that it cannot be read.
    ///
    /// # Errors
    /// The rules cannot be read.
    async fn read(
        state: &AppState,
        headers: &HeaderMap,
        p: &Project,
        q: &PageQuery,
    ) -> Result<Self, Error> {
        let caller = crate::commands::caller(state, headers);
        let list = ListInput {
            project: p.id.clone(),
        };
        let r = cmd::List::run(state, &caller, list).await?;
        let mut out = Self {
            rules: r.rules,
            unreadable: r.unreadable,
            declined: r.declined,
            stopped: openlens_engine::rules::upgrade::to_review(&state.meta, &p.id),
            dismissed: q.dismissed.is_some(),
            always: always(state, &p.id),
            admin: crate::auth::viewer(state, headers).is_some_and(|v| v.admin),
            tz: crate::auth::tz_for(state, headers),
            orders: Some(orders(state, headers, &p.id)),
            ..Self::default()
        };
        // Each rule's own changes, then those of the rules removed.
        let keys: Vec<String> = out.rules.iter().map(|r| r.key.clone()).collect();
        for key in keys.iter().cloned().map(Some).chain([None]) {
            let all = key.is_none();
            let input = HistoryInput {
                project: p.id.clone(),
                key,
            };
            match cmd::GetHistory::run(state, &caller, input).await {
                Ok(c) => out.changes.extend(
                    c.into_iter()
                        .filter(|c| !all || !keys.contains(&c.key))
                        .take(20),
                ),
                Err(e) => {
                    tracing::warn!(project = %p.id, "the history of the rules is not read: {e}");
                    out.changes_lost = true;
                    break;
                }
            }
        }
        // Drafts are looked for unless the project wants no rule.
        if q.drafts.is_some() || out.declined.is_none() || out.stopped > 0 {
            let (kept, runs) = crate::rule_drafts::get(state, p, zone(&out.tz));
            out.reading = runs;
            let now = chrono::Utc::now().timestamp();
            // Before the first read, the stored ones alone.
            let kept = kept.unwrap_or_default();
            match kept.shown(state, &p.id, out.dismissed, now) {
                Ok(d) => out.drafts = Some(d),
                Err(e) => {
                    tracing::warn!(project = %p.id, "the drafts of rules are not read: {e}");
                    out.drafts_lost = true;
                }
            }
        }
        Ok(out)
    }

    fn view(&self) -> RulesPage<'_> {
        RulesPage {
            rules: &self.rules,
            unreadable: &self.unreadable,
            changes: &self.changes,
            changes_lost: self.changes_lost,
            drafts: self.drafts.as_ref(),
            drafts_lost: self.drafts_lost,
            reading: self.reading,
            declined: self.declined.as_ref(),
            stopped: self.stopped,
            dismissed: self.dismissed,
            always: self.always,
            admin: self.admin,
            tz: &self.tz,
            orders: self.orders.as_ref(),
            rules_lost: self.lost.as_deref(),
            ..RulesPage::default()
        }
    }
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
    let read = match Loaded::read(&state, &headers, &p, &q).await {
        Ok(r) => r,
        Err(e) => return oops(&e),
    };
    let view = RulesPage {
        done: q.done.as_deref(),
        ..read.view()
    };
    html_page(StatusCode::OK, openlens_ui::rules_page(&info(&p), &view))
}

/// The page with the dialog of a rule open. What was typed shows whatever
/// cannot be read behind it.
pub(crate) async fn with_form(
    state: &AppState,
    headers: &HeaderMap,
    p: &Project,
    status: StatusCode,
    form: &RuleForm<'_>,
) -> Response {
    let read = Loaded::read(state, headers, p, &PageQuery::default()).await;
    let read = read.unwrap_or_else(|e| Loaded {
        lost: Some(e.to_string()),
        ..Loaded::default()
    });
    let view = RulesPage {
        form: Some(form),
        ..read.view()
    };
    html_page(status, openlens_ui::rules_page(&info(p), &view))
}

/// `rules.set` with its audit entry.
pub(crate) async fn set(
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
