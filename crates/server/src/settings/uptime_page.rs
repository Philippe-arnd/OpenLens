//! The Uptime page.

use super::*;

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn when(t: i64, tz: &str) -> String {
    chrono::DateTime::from_timestamp(t, 0).map_or_else(String::new, |d| {
        openlens_ui::local_time(&d.format("%Y-%m-%d %H:%M:%S").to_string(), tz, false)
    })
}

/// The query of the Uptime page: the page of incidents (#559).
#[derive(Debug, Deserialize)]
pub(crate) struct UptimeQuery {
    before: Option<i64>,
    /// The period of the response time chart (#1154).
    range: Option<String>,
    /// *More* is open (#1373): `1`. The page loads again every minute, so
    /// it is in the address.
    more: Option<String>,
}

/// `GET /p/{id}/uptime` (#256): with the last 90 days and every incident,
/// page by page (#559). `?confirm=remove&item=<slug>`: the dialog that
/// removes that job (#681).
pub(crate) async fn uptime(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<UptimeQuery>,
    Query(c): Query<crate::explore::ConfirmQuery>,
) -> Response {
    let Some(p) = load(&state, &id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let tz = crate::auth::tz_for(&state, &headers);
    let u = match alerts::GetUptime::run(&state, &Caller::default(), project_input(&p.id)).await {
        Ok(u) => u,
        Err(e) => return oops(&e.to_string()),
    };
    let days_input = uptime::DaysInput {
        project: p.id.clone(),
        from: None,
        to: None,
        environment: None,
    };
    let days = match uptime::GetDays::run(&state, &Caller::default(), days_input).await {
        Ok(d) => d,
        Err(e) => return oops(&e.to_string()),
    };
    let clock = chrono::Utc::now();
    let production = openlens_engine::maintenance::PRODUCTION;
    // An older page of incidents is in *More*.
    let open = q.more.as_deref() == Some("1");
    let more = if open || q.before.is_some() {
        let slots = match views::last_day(&state.meta, &p.id, production, clock) {
            Ok(s) => s,
            Err(e) => return oops(&e.to_string()),
        };
        let calendar = match views::calendar(&state.meta, &p.id, production, clock) {
            Ok(c) => c,
            Err(e) => return oops(&e.to_string()),
        };
        Some(openlens_ui::UptimeMore { slots, calendar })
    } else {
        None
    };
    let range = views::range(q.range.as_deref());
    let response = match views::response_times(&state.meta, &p.id, production, range, clock) {
        Ok(r) => r,
        Err(e) => return oops(&e.to_string()),
    };
    let page_input = uptime::IncidentsInput {
        project: p.id.clone(),
        before: q.before,
        limit: None,
    };
    let page = match uptime::GetIncidents::run(&state, &Caller::default(), page_input).await {
        Ok(i) => i,
        Err(e) => return oops(&e.to_string()),
    };
    let maintenance = openlens_ui::MaintenanceView {
        rows: openlens_engine::commands::maintenance::list(&state, &p.id, &tz, now())
            .into_iter()
            .map(|w| openlens_ui::MaintenanceRow {
                id: w.id,
                when: w.when,
                length: w.length,
                state: w.state.to_owned(),
                components: w.components.join(", "),
                text: w.text,
                announced: w.announced,
            })
            .collect(),
        admin: crate::auth::viewer(&state, &headers).is_some_and(|v| v.admin),
        tz: tz.clone(),
    };
    // Up since the end of the last outage; an open alert says nothing of it.
    let since = if u.status.state == "up" {
        u.up_since()
    } else {
        u.status.since
    };
    let outages = page
        .incidents
        .iter()
        .filter_map(|i| {
            let env = openlens_engine::environments::split_incident_rule(&i.rule);
            match env {
                Some((env, "down")) => Some((i, format!("{env}: {}", i.cause))),
                None if i.rule == "down" => Some((i, i.cause.clone())),
                _ => None,
            }
        })
        .map(|(i, cause)| openlens_ui::OutageRow {
            cause: if i.planned {
                format!("{cause}, during planned maintenance")
            } else {
                cause
            },
            start: when(i.start, &tz),
            minutes: i.minutes,
            open: i.end.is_none(),
            told: i.told.clone(),
        })
        .collect();
    let view = openlens_ui::UptimeView {
        state: u.status.state,
        since: since.map(|t| when(t, &tz)),
        last_event: u.status.last_event.map(|t| when(t, &tz)),
        url: u.url,
        maintenance,
        ms: u.ms,
        incidents: page
            .incidents
            .into_iter()
            .map(|i| {
                let end = i.end.map(|e| when(e, &tz));
                let cause = if i.planned {
                    format!("{} · during planned maintenance, not announced", i.cause)
                } else {
                    i.cause
                };
                (i.rule, when(i.start, &tz), end, i.minutes, cause)
            })
            .collect(),
        outages,
        told_unread: page.told_unread,
        older: page.next,
        before: q.before,
        range: q.range.is_some().then_some(range),
        last: u
            .last
            .into_iter()
            .map(|c| (when(c.0, &tz), c.1, c.2, c.3, c.4))
            .collect(),
        response: Some(response),
        more,
        tz: tz.clone(),
        days_avail: days.availability,
        days_measured: days.measured_seconds,
        days: days.days,
        notices: crate::announcements::section(&state, &p, &tz).await,
        availability: crate::slo::section(&state, &headers, &p).await,
        jobs: crate::check_ins::section(&state, &headers, &p, &tz, c.pending()).await,
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let mut r = html_page(StatusCode::OK, openlens_ui::uptime(&info, &view));
    // The header would load the page again over a form being filled in: the
    // page of who has forms does it by itself, at the right time.
    if view.has_forms() {
        return r;
    }
    // The refresh stays on the page of incidents being read (#1040), on the
    // period chosen (#1154) and with *More* as it is.
    let kept: Vec<String> = [
        q.range.is_some().then(|| format!("range={range}")),
        q.before.map(|b| format!("before={b}")),
        open.then(|| "more=1".to_owned()),
    ]
    .into_iter()
    .flatten()
    .collect();
    let page_q = if kept.is_empty() {
        String::new()
    } else {
        format!("?{}", kept.join("&"))
    };
    if let Ok(v) = axum::http::HeaderValue::from_str(&format!("60;url=/p/{}/uptime{page_q}", p.id))
    {
        r.headers_mut().insert(axum::http::header::REFRESH, v);
    }
    r
}
