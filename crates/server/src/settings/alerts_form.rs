//! The *Alerts* tab: what it shows, and its forms.

use super::*;

/// The alert settings as the tab shows them, with the card of the channels.
pub(super) async fn view(
    state: &AppState,
    project: &str,
    channels: Option<maud::Markup>,
) -> Result<openlens_ui::AlertsView, Error> {
    let a = alerts::GetSettings::run(state, &Caller::default(), project_input(project))
        .await?
        .settings;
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
        email: a.email,
        smtp: crate::digest::login_mail().is_some(),
        channels,
    })
}

#[derive(Deserialize)]
pub(crate) struct AlertsForm {
    #[serde(default)]
    down: Option<String>,
    #[serde(default)]
    down_wait: Option<u32>,
    #[serde(default)]
    cert: Option<String>,
    #[serde(default)]
    budget_spent: Option<String>,
    #[serde(default)]
    quiet_start: String,
    #[serde(default)]
    quiet_end: String,
    #[serde(default)]
    health_path: String,
    #[serde(default)]
    email: Option<String>,
    /// What a page opened before the upgrade also sends.
    #[serde(flatten)]
    other: std::collections::HashMap<String, String>,
}

/// `POST /p/{id}/settings/alerts` (#256).
pub(crate) async fn alerts(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<AlertsForm>,
) -> Response {
    let path = f.health_path.trim();
    let a = alerts::Settings {
        down: f.down.as_deref() == Some("on"),
        down_wait: f.down_wait.unwrap_or(2),
        cert: f.cert.as_deref() == Some("on"),
        budget_spent: f.budget_spent.as_deref() == Some("on"),
        quiet: match (
            f.quiet_start.trim().parse::<u8>(),
            f.quiet_end.trim().parse::<u8>(),
        ) {
            (Ok(a), Ok(b)) => Some((a, b)),
            _ => None,
        },
        health_path: if path.is_empty() {
            "/".into()
        } else {
            path.to_owned()
        },
        email: f.email.as_deref() == Some("on"),
    };
    let set = a.clone();
    let input = alerts::SetSettingsInput {
        project: id.clone(),
        settings: a,
    };
    let half = f.quiet_start.trim().is_empty() != f.quiet_end.trim().is_empty();
    let done = match f.other.keys().find_map(|k| alerts::replaced(k)) {
        Some(why) => Err(Error::Invalid(why)),
        None if half => Err(Error::Invalid(
            "quiet hours need a start and an end, or neither".into(),
        )),
        None => alerts::SetSettings::run(&state, &Caller::default(), input).await,
    };
    match done {
        Ok(()) => {
            let said = crate::audit_log::alerts(&set);
            crate::privacy::audit(&state, &headers, Some(&id), "alerts.update", &said);
            Redirect::to(&format!("/p/{id}/settings/alerts?done=alerts")).into_response()
        }
        Err(Error::NotFound) => oops("No such project."),
        // Refused (v3 B6): the dialog comes back open with what was typed,
        // kept as `alerts-<field>`.
        Err(e) => {
            let on = |x: &Option<String>| if x.as_deref() == Some("on") { "on" } else { "" };
            let wait = f.down_wait.map(|w| w.to_string()).unwrap_or_default();
            let errors = openlens_ui::FormErrors::form(&e.to_string())
                .keep("alerts-down", on(&f.down))
                .keep("alerts-down_wait", &wait)
                .keep("alerts-cert", on(&f.cert))
                .keep("alerts-budget_spent", on(&f.budget_spent))
                .keep("alerts-quiet_start", f.quiet_start.trim())
                .keep("alerts-quiet_end", f.quiet_end.trim())
                .keep("alerts-health_path", path)
                .keep("alerts-email", on(&f.email));
            tab_failed(state, headers, id, openlens_ui::SettingsTab::Alerts, errors).await
        }
    }
}

/// `POST /p/{id}/settings/alerts/test`: one message on every channel.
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
    if sent.is_empty() {
        return Redirect::to(&format!("/p/{id}/settings/alerts?done=test-none")).into_response();
    }
    crate::audit_log::tested_all(&state, &headers, &id, sent.len());
    let failed: Vec<String> = sent
        .iter()
        .filter_map(|d| d.error.as_ref().map(|e| format!("{}: {e}", d.channel)))
        .collect();
    if failed.is_empty() {
        Redirect::to(&format!("/p/{id}/settings/alerts?done=test")).into_response()
    } else {
        oops(&format!("Not delivered: {}", failed.join("; ")))
    }
}
