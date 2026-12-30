//! The *Alerts* tab: what it shows, and its forms (#1420). A form sends the
//! settings of its line only; the others are left as they are now.

use serde_json::{Map, Value, json};

use super::*;

/// *Where alerts go*: email, then the channels that serve the project.
async fn channels(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    admin: bool,
    nq: &Notice,
    email: &openlens_ui::EmailLine,
) -> Option<maud::Markup> {
    use openlens_engine::commands::alert_channels::{List, ListInput};
    let caller = crate::commands::caller(state, headers);
    let input = ListInput {
        project: Some(project.to_owned()),
    };
    let listing = List::run(state, &caller, input).await.ok()?;
    // `?confirm=remove&item=<id>`: a channel's removal dialog (#681).
    let pending = openlens_ui::Pending::parse(nq.confirm.as_deref(), nq.item.as_deref());
    Some(openlens_ui::alert_channels_card(
        &openlens_ui::ChannelsCard {
            listing: &listing,
            action: format!("/p/{project}/settings/alerts/channels"),
            project: Some(project),
            admin,
            pending: pending.as_ref(),
            projects: &[],
            failed: nq.failed.as_ref(),
            open: crate::alert_channels::opened(nq.item.as_deref()),
            timezone: &crate::auth::tz_for(state, headers),
            email: Some(email),
            edit: nq.edit.as_deref(),
        },
    ))
}

/// The alert settings as the tab shows them, with the card of the channels.
pub(super) async fn view(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    admin: bool,
    nq: &Notice,
) -> Result<openlens_ui::AlertsView, Error> {
    let read = alerts::GetSettings::run(state, &Caller::default(), project_input(project)).await?;
    let a = read.settings;
    let to = crate::alerts::recipients(state, project);
    let email = openlens_ui::EmailLine {
        on: a.email,
        last: read.email_delivery,
        people: to.len(),
        // Only admins see the addresses.
        to: admin.then_some(to),
    };
    let channels = channels(state, headers, project, admin, nq, &email).await;
    let address = state.meta.project_setting(project, "app_url");
    Ok(openlens_ui::AlertsView {
        down: a.down,
        down_wait: a.down_wait,
        cert: a.cert,
        budget_spent: a.budget_spent,
        stopped: openlens_engine::rules::upgrade::to_review(&state.meta, project),
        quiet: a.quiet,
        health_detected: alerts::health::is_unset(&a.health_path)
            .then(|| alerts::health::probe_path(&state.meta, project, &a))
            .filter(|d| d != "/"),
        health_path: a.health_path,
        // Not read is not missing.
        address: !matches!(address, Ok(None)) && !matches!(&address, Ok(Some(u)) if u.is_empty()),
        uptime_goal: openlens_engine::slo::read_targets(&state.meta, project)
            .ok()
            .map(|t| !t.is_empty()),
        rules: state.meta.alert_rules(project).ok().map(|r| r.len()),
        channels,
    })
}

/// The fields of a line; those of the others are absent.
#[derive(Deserialize)]
pub(crate) struct AlertsForm {
    down: Option<String>,
    down_wait: Option<String>,
    cert: Option<String>,
    budget_spent: Option<String>,
    quiet_start: Option<String>,
    quiet_end: Option<String>,
    health_path: Option<String>,
    email: Option<String>,
    /// What a page opened before the upgrade also sends.
    #[serde(flatten)]
    other: std::collections::HashMap<String, String>,
}

/// Why a form is refused: the field, if one is wrong, and what to say.
type Refusal = (&'static str, String);

impl AlertsForm {
    /// The settings that the form changes.
    fn change(&self) -> Result<Map<String, Value>, Refusal> {
        if let Some(why) = self.other.keys().find_map(|k| alerts::replaced(k)) {
            return Err(("", why));
        }
        let mut all = Map::new();
        for (name, value) in [
            ("down", &self.down),
            ("cert", &self.cert),
            ("budget_spent", &self.budget_spent),
            ("email", &self.email),
        ] {
            if let Some(v) = value {
                all.insert(name.into(), json!(v == "on"));
            }
        }
        if let Some(wait) = &self.down_wait {
            let wait: u32 = wait
                .trim()
                .parse()
                .map_err(|_| ("alerts-down_wait", "wait 1 to 60 minutes".to_owned()))?;
            all.insert("down_wait".into(), json!(wait));
        }
        if let Some(path) = &self.health_path {
            let path = Some(path.trim()).filter(|p| !p.is_empty());
            all.insert("health_path".into(), json!(path.unwrap_or("/")));
        }
        if self.quiet_start.is_some() || self.quiet_end.is_some() {
            all.insert("quiet".into(), self.quiet()?);
        }
        Ok(all)
    }

    /// Both hours, or none.
    fn quiet(&self) -> Result<Value, Refusal> {
        let hour = |h: &Option<String>| h.as_deref().unwrap_or_default().trim().parse::<u8>().ok();
        match (hour(&self.quiet_start), hour(&self.quiet_end)) {
            (Some(from), Some(to)) => Ok(json!([from, to])),
            (None, None) => Ok(Value::Null),
            _ => {
                let why = "quiet hours need a start and an end, or neither";
                Err(("", why.to_owned()))
            }
        }
    }

    /// The line this form is on.
    fn line(&self) -> Option<&'static str> {
        if self.quiet_start.is_some() || self.quiet_end.is_some() {
            Some("quiet")
        } else if self.down_wait.is_some() || self.health_path.is_some() {
            Some("down")
        } else {
            None
        }
    }

    /// What was typed, for the form that comes back.
    fn kept(&self, (field, why): &Refusal) -> openlens_ui::FormErrors {
        let mut errors = if field.is_empty() {
            openlens_ui::FormErrors::form(why)
        } else {
            openlens_ui::FormErrors::field(field, why)
        };
        for (name, value) in [
            ("alerts-down_wait", &self.down_wait),
            ("alerts-health_path", &self.health_path),
            ("alerts-quiet_start", &self.quiet_start),
            ("alerts-quiet_end", &self.quiet_end),
        ] {
            if let Some(v) = value {
                errors = errors.keep(name, v.trim());
            }
        }
        errors
    }
}

/// `POST /p/{id}/settings/alerts` (#256): the settings of one line.
pub(crate) async fn alerts(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<AlertsForm>,
) -> Response {
    let done = match f.change() {
        Err(why) => Err(why),
        Ok(change) => {
            let input = alerts::SetSettingsInput {
                project: id.clone(),
                change,
            };
            match alerts::SetSettings::run(&state, &Caller::default(), input).await {
                Ok(set) => Ok(set),
                Err(Error::NotFound) => return oops("No such project."),
                Err(e) => {
                    let why = e.to_string();
                    let field = if why.contains("health path") {
                        "alerts-health_path"
                    } else if why.contains("60 minutes") {
                        "alerts-down_wait"
                    } else {
                        ""
                    };
                    Err((field, why))
                }
            }
        }
    };
    match done {
        Ok(set) => {
            let said = crate::audit_log::alerts(&set);
            crate::privacy::audit(&state, &headers, Some(&id), "alerts.update", &said);
            Redirect::to(&format!("/p/{id}/settings/alerts?done=alerts")).into_response()
        }
        // Refused: the line comes back open with what was typed.
        Err(why) => {
            let nq = Notice {
                edit: f.line().map(str::to_owned),
                ..Notice::default()
            };
            let tab = openlens_ui::SettingsTab::Alerts;
            tab_failed_at(state, headers, id, nq, tab, f.kept(&why)).await
        }
    }
}

/// `POST /p/{id}/settings/alerts/test`: one message on every channel. The
/// tab then names each one that did not take it.
pub(crate) async fn alerts_test(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let sent = match alerts::Test::run(&state, &Caller::default(), project_input(&id)).await {
        Ok(sent) => sent,
        Err(Error::NotFound) => return oops("No such project."),
        Err(e) => return oops(&e.to_string()),
    };
    let done = if sent.is_empty() {
        "test-none"
    } else {
        crate::audit_log::tested_all(&state, &headers, &id, sent.len());
        if sent.iter().all(|d| d.error.is_none()) {
            "test"
        } else {
            "channel-failed"
        }
    };
    Redirect::to(&format!("/p/{id}/settings/alerts?done={done}")).into_response()
}
