//! `POST /p/{id}/settings/environments` (#410, #484, #485, #802): the
//! form of the *Environments* tab and its handler, moved out of
//! `settings.rs` as is.

use axum::extract::{Form, Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::{Notice, form_days, load, oops, page_at};
use crate::AppState;

/// The form of `POST /p/{id}/settings/environments`: `action` is `rule`
/// (the default: set a host's rule, or remove it when `remove` is sent),
/// `remove`, `alias`, `unalias`, `hide`, `show`, `monitor`, `unmonitor`, or
/// `relabel` (re-label a host's past events, after the dry run of the
/// page's preview, #484), or `allow` (save the host allow-list, #485).
#[derive(Debug, Deserialize)]
pub(crate) struct EnvironmentForm {
    #[serde(default)]
    action: String,
    #[serde(default)]
    host: String,
    #[serde(default)]
    env: String,
    #[serde(default)]
    remove: Option<String>,
    #[serde(default)]
    from: String,
    #[serde(default)]
    to: String,
    /// The free fields of the environment pickers (#799): read only when
    /// the picker sends `""` (*Other…*).
    #[serde(default)]
    env_other: String,
    #[serde(default)]
    to_other: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    level: String,
    #[serde(default)]
    days: String,
    #[serde(default)]
    hosts: String,
    /// With a rule: the checkbox "also re-classify the events already
    /// received" (#802), ticked by default; a form sends it only ticked.
    #[serde(default)]
    relabel: Option<String>,
    /// `setup`: posted from *Setup progress* (#799), which it returns to.
    #[serde(default)]
    back: String,
}

impl EnvironmentForm {
    /// The page to return to, with what was done.
    fn done_url(&self, id: &str, done: &str) -> String {
        if self.back == "setup" {
            format!("/p/{id}/setup?done={done}")
        } else {
            format!("/p/{id}/settings/environments?done={done}")
        }
    }

    /// The page to return to, with how many past events moved.
    fn moved_url(&self, id: &str, events: usize) -> String {
        format!("{}&moved={events}", self.done_url(id, "relabelled"))
    }

    /// The change this form asks for, and what the audit log records.
    fn change(&self) -> Option<(crate::environments::RuleChange, String)> {
        use crate::environments::{MonitorChange, RuleChange};
        let t = |s: &str| s.trim().to_owned();
        let env = pick(&self.env, &self.env_other);
        let to = pick(&self.to, &self.to_other);
        let c = match (self.action.as_str(), self.remove.is_some()) {
            ("" | "rule", true) | ("remove", _) => RuleChange {
                remove_environment_rule: Some(t(&self.host)),
                ..Default::default()
            },
            ("" | "rule", false) => RuleChange {
                environment_rule: Some(openlens_engine::environments::Rule {
                    host: t(&self.host),
                    env: env.clone(),
                }),
                relabel: Some(self.relabel.is_some()),
                ..Default::default()
            },
            ("alias", _) => RuleChange {
                environment_alias: Some(openlens_engine::environments::Alias {
                    from: t(&self.from),
                    to,
                }),
                ..Default::default()
            },
            ("unalias", _) => RuleChange {
                remove_environment_alias: Some(t(&self.from)),
                ..Default::default()
            },
            ("hide", _) => RuleChange {
                hide_environment: Some(t(&self.env)),
                ..Default::default()
            },
            ("show", _) => RuleChange {
                show_environment: Some(t(&self.env)),
                ..Default::default()
            },
            ("monitor", _) => RuleChange {
                environment_monitor: Some(MonitorChange {
                    env: env.clone(),
                    url: t(&self.url),
                    level: t(&self.level),
                }),
                ..Default::default()
            },
            ("unmonitor", _) => RuleChange {
                remove_environment_monitor: Some(t(&self.env)),
                ..Default::default()
            },
            _ => return None,
        };
        let subject = [self.host.as_str(), self.from.as_str(), env.as_str()]
            .into_iter()
            .map(str::trim)
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        let action = if self.action.is_empty() {
            "rule"
        } else {
            &self.action
        };
        Some((c, format!("{action} {subject}").chars().take(200).collect()))
    }
}

/// What the page says after past events moved (#1422).
pub(super) fn moved_words(n: u64) -> String {
    let events = match n {
        1 => "1 event already sent moved too".to_owned(),
        n => format!("{n} events already sent moved too"),
    };
    format!("Saved, and {events}. Past days are counted again within a few minutes.")
}

/// Whether production and each environment checked answer now (#1422).
/// Without them the page says that nothing is checked, and logs why.
pub(super) async fn states(
    state: &AppState,
    project: &str,
    rules: &openlens_engine::environments::Rules,
) -> Vec<openlens_engine::commands::status_page::EnvironmentState> {
    let (meta, id, rules) = (state.meta.clone(), project.to_owned(), rules.clone());
    let read = tokio::task::spawn_blocking(move || {
        let now = chrono::Utc::now();
        openlens_engine::commands::status_page::environment_states(&meta, &id, &rules, &[], now)
    })
    .await;
    match read {
        Ok(Ok(all)) => all,
        Ok(Err(e)) => {
            tracing::warn!(project, ?e, "the state of the environments was not read");
            Vec::new()
        }
        Err(_) => Vec::new(),
    }
}

/// An environment picker's value (#799): the chosen name, or the free
/// field when *Other…* (`""`) is chosen.
fn pick(chosen: &str, other: &str) -> String {
    match chosen.trim() {
        "" => other.trim().to_owned(),
        c => c.to_owned(),
    }
}

/// `POST /p/{id}/settings/environments` (#410): the engine commands of
/// the environment settings (rules, aliases, hidden, monitors), as the
/// API's `PATCH /api/projects/{id}` runs them.
pub(crate) async fn environments(
    _: crate::access::ProjectWire,
    viewer: crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<EnvironmentForm>,
) -> Response {
    if load(&state, &id).await.is_none() {
        return oops("No such project.");
    }
    if f.action == "relabel" {
        let req = crate::environments::RelabelRequest {
            host: f.host.clone(),
            days: form_days(Some(&f.days)),
            dry_run: false,
        };
        let (st, pid) = (state.clone(), id.clone());
        let done =
            tokio::task::spawn_blocking(move || crate::environments::relabel(&st, &pid, &req))
                .await;
        return match done {
            Ok(Ok(r)) => {
                crate::environments::audit_relabel(&state, &headers, &id, &r);
                Redirect::to(&f.moved_url(&id, r.events)).into_response()
            }
            Ok(Err((_, msg))) => oops(&msg),
            Err(_) => oops("The events could not be re-labelled."),
        };
    }
    if f.action == "allow" {
        let hosts = crate::allowlist::split_hosts(&f.hosts);
        return match crate::allowlist::preview_and_save(&state, &id, &hosts, true).await {
            Ok((p, _)) => {
                crate::allowlist::audit(&state, &headers, &id, &p);
                Redirect::to(&format!("/p/{id}/settings/environments?done=allow")).into_response()
            }
            Err((_, msg)) => oops(&msg),
        };
    }
    // The host rule form (#683): its errors come back on the tab, on their
    // fields, with what was typed. The engine's own checks say which field.
    let rule_form = matches!(f.action.as_str(), "" | "rule") && f.remove.is_none();
    // The environment as picked: the list's value, or *Other…*'s field.
    let env = pick(&f.env, &f.env_other);
    let typed = openlens_ui::FormErrors::new()
        .keep("rule-host", &f.host)
        .keep("rule-env", &env);
    if rule_form {
        let mut errors = typed.clone();
        if let Err(m) = openlens_engine::environments::check_pattern(&f.host) {
            errors = errors.with_field("rule-host", m);
        }
        if let Err(m) = openlens_engine::environments::check_target(&env) {
            errors = errors.with_field("rule-env", m);
        }
        if !errors.is_empty() {
            return environments_failed(viewer, state, headers, id, errors).await;
        }
    }
    let Some((change, detail)) = f.change() else {
        return oops("Unknown action.");
    };
    let (st, pid) = (state.clone(), id.clone());
    let done = tokio::task::spawn_blocking(move || {
        crate::environments::change_and_relabel(&st, &pid, &change)
    })
    .await;
    match done {
        Ok(Ok((_, relabelled))) => {
            crate::privacy::audit(&state, &headers, Some(&id), "environments.update", &detail);
            match relabelled {
                Some(Ok(r)) if r.events > 0 => {
                    crate::environments::audit_relabel(&state, &headers, &id, &r);
                    Redirect::to(&f.moved_url(&id, r.events)).into_response()
                }
                Some(Err(msg)) => oops(&format!(
                    "The rule is saved, but its past events could not be re-classified: {msg}"
                )),
                _ => Redirect::to(&f.done_url(&id, "environments")).into_response(),
            }
        }
        Ok(Err((_, msg))) if rule_form => {
            environments_failed(viewer, state, headers, id, typed.with_form(&msg)).await
        }
        Ok(Err((_, msg))) => oops(&msg),
        Err(_) => oops("The rules could not be saved."),
    }
}

/// The *Environments* tab again after a failed form (#683).
async fn environments_failed(
    viewer: crate::access::Signed,
    state: AppState,
    headers: HeaderMap,
    id: String,
    errors: openlens_ui::FormErrors,
) -> Response {
    page_at(
        viewer,
        State(state),
        headers,
        id,
        Query(Notice::default()),
        openlens_ui::SettingsTab::Environments,
        errors,
    )
    .await
}
