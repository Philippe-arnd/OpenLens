//! The changes that Ask proposed: applied by an admin's click, once.

use std::time::Duration;

use axum::extract::{Form, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use openlens_engine::commands::flags as flags_cmd;
use openlens_engine::commands::{Caller, Command};
use openlens_engine::goals::{Goal, kpi_info};
use openlens_engine::shares::limit;
use openlens_flags::Flag;
use openlens_ui::{NOT_APPLIED, days_read};

use super::{Pending, change_history, project, view};
use crate::AppState;
use crate::auth;
use crate::web::html_page;

#[derive(Deserialize)]
pub(crate) struct ConfirmForm {
    token: String,
}

/// How long a proposal waits for its click.
const WAITS: Duration = Duration::from_secs(30 * 60);

/// Take the proposal of this token, so that it works once. One of somebody
/// else, or of another project, stays theirs.
fn take(state: &AppState, project: &str, user: &str, token: &str) -> Result<Pending, String> {
    let theirs = |x: &Pending| x.project != project || x.user != user;
    let taken = state
        .caches
        .ask_pending
        .update(token.to_owned(), |now| match now {
            Some(x) if theirs(&x) => (Some(x), None),
            now => (None, now),
        })
        .flatten();
    taken
        .filter(|x| x.at.elapsed() <= WAITS)
        .ok_or_else(|| "This proposal has ended, or it is not yours.".to_owned())
}

/// Apply a proposed change (admins; single use, same project and person).
async fn apply(state: &AppState, project: &str, user: &str, token: &str) -> Result<String, String> {
    let pending = take(state, project, user, token)?;
    let p = project_blocking(state, project).ok_or("No such project.")?;
    let a = &pending.action;
    match a["kind"].as_str() {
        Some("goal") => {
            let g = crate::goals::set_confirmed(
                state,
                &p,
                a["kpi"].as_str().unwrap_or(""),
                a["target"].as_f64().unwrap_or(-1.0),
                a["deadline"].as_str().unwrap_or(""),
            )
            .await?;
            Ok(format!("Goal set on {}.", g.kpi))
        }
        Some("flag") => {
            let key = a["key"].as_str().unwrap_or("");
            let input = flags_cmd::UpdateInput {
                project: project.to_owned(),
                key: key.to_owned(),
                enabled: a["enabled"].as_bool(),
                rollout: a["rollout"].as_u64().and_then(|r| u8::try_from(r).ok()),
                seen: a["seen"].as_str().map(str::to_owned),
                ..Default::default()
            };
            flags_cmd::Update::run(state, &Caller::default(), input)
                .await
                .map_err(|e| e.to_string())?;
            Ok(format!("Flag {key} updated."))
        }
        _ => Err("Unknown change.".into()),
    }
}

fn project_blocking(state: &AppState, id: &str) -> Option<openlens_meta::Project> {
    state.meta.project(id).ok().flatten()
}

/// `POST /p/{id}/ask/confirm` (admins).
pub(crate) async fn confirm(
    crate::access::Signed(v): crate::access::Signed,
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<ConfirmForm>,
) -> Response {
    if !v.admin {
        return html_page(
            StatusCode::FORBIDDEN,
            openlens_ui::message("Refused", "Only admins apply changes."),
        );
    }
    let Some(p) = project(&state, &id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let res = apply(&state, &p.id, &v.id, &f.token).await;
    let noted = change_history(&state, &p.id, &v.id, |turns| {
        let (t, done) = turns
            .iter_mut()
            .rev()
            .find_map(|t| t.take_proposal(&f.token).map(|done| (t, done)))?;
        match &res {
            Ok(m) => t
                .answer
                .push_str(&format!("\n\n✓ Applied: {}. {m}", what(&done))),
            Err(e) => t.answer.push_str(&format!("\n\n{NOT_APPLIED}: {e}")),
        }
        Some(done)
    })
    .unwrap_or_else(|err| {
        tracing::warn!(project = %p.id, %err, "a proposal's outcome is not in its conversation");
        None
    });
    if let Ok(m) = &res {
        // Applied, whether the conversation says it or not.
        let done = noted.as_deref().map_or(m.as_str(), what);
        crate::privacy::audit(&state, &headers, Some(&p.id), "ask.apply", done);
    }
    match res {
        Ok(_) => Redirect::to(&format!("/p/{}/ask#last", p.id)).into_response(),
        Err(e) => {
            let tz = auth::tz_for(&state, &headers);
            view(&state, &p, &v, &tz, None, Some(e))
        }
    }
}

/// `POST /p/{id}/ask/decline`: no thanks. The proposal leaves my
/// conversation and its token works no more; the others still wait.
pub(crate) async fn decline(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<ConfirmForm>,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let ended = take(&state, &p.id, &v.id, &f.token).map(|_| ());
    // An old one waits in the conversation only: it goes the same way.
    let shown = change_history(&state, &p.id, &v.id, |turns| {
        turns
            .iter_mut()
            .any(|t| t.take_proposal(&f.token).is_some())
    });
    match shown.and_then(|shown| if shown { Ok(()) } else { ended }) {
        Ok(()) => Redirect::to(&format!("/p/{}/ask#last", p.id)).into_response(),
        Err(e) => {
            let tz = auth::tz_for(&state, &headers);
            view(&state, &p, &v, &tz, None, Some(e))
        }
    }
}

/// The change itself, without what is said about it on the next line.
fn what(desc: &str) -> &str {
    desc.lines().next().unwrap_or(desc)
}

/// A goal in words: "Finished, 84% or more by 31 March 2027".
fn goal_words(kpi: &str, target: f64, deadline: &str) -> String {
    let (name, up, share) = kpi_info(kpi);
    let value = if share {
        limit(target)
    } else {
        target.to_string()
    };
    let side = if up { "more" } else { "less" };
    format!(
        "{name}, {value} or {side} by {}",
        days_read(deadline, deadline)
    )
}

/// The proposal of a goal, and the ones of the same measure that it leaves
/// as they are.
pub(super) fn goal_said(kpi: &str, target: f64, deadline: &str, others: &[Goal]) -> String {
    let mut said = format!("Goal: {}", goal_words(kpi, target, deadline));
    if !others.is_empty() {
        let names: Vec<String> = others
            .iter()
            .map(|g| goal_words(&g.kpi, g.target, &g.deadline))
            .collect();
        said.push_str(&format!(
            "\nIt adds a goal and replaces none. Already set on this measure: {}.",
            names.join("; ")
        ));
    }
    said
}

/// The proposal of a flag: what it is now, and what it would be. The digest
/// reads the flag's key back from it.
pub(super) fn flag_said(now: &Flag, enabled: Option<bool>, rollout: Option<u8>) -> String {
    let (on, share) = (
        enabled.unwrap_or(now.enabled),
        rollout.unwrap_or(now.rollout),
    );
    let state = |on: bool, share: u8| match (on, now.enabled || enabled == Some(true)) {
        (true, _) => format!("on for {share}% of people"),
        (false, true) => "off".to_owned(),
        // Off before and after: only the share it would have changes.
        (false, false) => format!("off, {share}% of people once on"),
    };
    format!(
        "Flag {}: {} → {}",
        now.key,
        state(now.enabled, now.rollout),
        state(on, share)
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_goal_is_said_with_its_measure_its_side_and_its_day() {
        let said = goal_said("task_completion", 0.84, "2020-03-31", &[]);
        assert_eq!(said, "Goal: Finished, 84% or more by 31 March 2020");
        let set: Goal = serde_json::from_value(serde_json::json!({
            "id": "g1", "kpi": "lcp_p75", "target": 2500.0, "up": false,
            "deadline": "2020-01-31", "baseline": 3000.0, "created": "2020-01-01",
        }))
        .unwrap();
        let said = goal_said("lcp_p75", 2000.0, "2020-03-31", &[set]);
        assert!(said.contains("2000 or less by 31 March 2020\n"), "{said}");
        assert!(said.contains("adds a goal and replaces none"), "{said}");
        assert!(said.contains("2500 or less by 31 January 2020"), "{said}");
        assert_eq!(what(&said).lines().count(), 1);
    }

    #[test]
    fn a_flag_is_said_with_its_state_now_and_the_one_proposed() {
        let flag = |enabled: bool, rollout: u8| -> Flag {
            serde_json::from_value(serde_json::json!({
                "key": "beta", "enabled": enabled, "rollout": rollout,
            }))
            .unwrap()
        };
        for (now, enabled, rollout, said) in [
            (
                flag(true, 10),
                None,
                Some(50),
                "on for 10% of people → on for 50% of people",
            ),
            (
                flag(false, 0),
                Some(true),
                Some(100),
                "off → on for 100% of people",
            ),
            (
                flag(true, 30),
                Some(false),
                None,
                "on for 30% of people → off",
            ),
            (
                flag(false, 5),
                None,
                Some(20),
                "off, 5% of people once on → off, 20% of people once on",
            ),
        ] {
            assert_eq!(
                flag_said(&now, enabled, rollout),
                format!("Flag beta: {said}")
            );
        }
    }
}
