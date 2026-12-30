//! The form that sets or changes a goal (#1338): what is typed becomes the
//! input of `goals.set` or `goals.change`. A refusal gives the page back
//! with the dialog open and what was typed.

use axum::extract::{Form, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use openlens_engine::commands::goals::{self as cmd, GoalChange, NewGoal, NewGuardrail};
use openlens_engine::commands::{Command, Error, Host};
use openlens_engine::goals::{Goal, kpi_info};
use openlens_ui::{FormErrors, GUARDS, GoalForm, RowActions, goal_number, goal_suggested};
use serde::Deserialize;

use super::shown;
use crate::AppState;
use crate::web::html_page;

/// As typed: a share and its limits are in percent.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Typed {
    kpi: String,
    target: String,
    /// The measure and the target the form came with. Without a script, a
    /// target left as it was after another measure was picked is not one
    /// that somebody chose.
    offered: String,
    deadline: String,
    /// Or a number of releases (#272).
    releases: String,
    owner: String,
    /// Guardrails (#272): KPI keys, and limits (empty: 5% worse than now).
    guard1: String,
    guard1_limit: String,
    guard2: String,
    guard2_limit: String,
    guard3: String,
    guard3_limit: String,
}

/// A number as typed, in the units of `kpi`.
fn number(kpi: &str, typed: &str) -> Option<f64> {
    let v = typed.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
    Some(if kpi_info(kpi).2 { v / 100.0 } else { v })
}

impl Typed {
    fn guards(&self) -> [(&str, &str); GUARDS] {
        [
            (&self.guard1, &self.guard1_limit),
            (&self.guard2, &self.guard2_limit),
            (&self.guard3, &self.guard3_limit),
        ]
        .map(|(k, l)| (k.as_str(), l.trim()))
    }

    /// The errors `e` with what was typed, to show the form again.
    fn kept(&self, e: FormErrors) -> FormErrors {
        let mut e = e
            .keep("goal-kpi", &self.kpi)
            .keep("goal-target", &self.target)
            .keep("goal-by", &self.deadline)
            .keep("goal-releases", &self.releases)
            .keep("goal-owner", &self.owner);
        for (i, (kpi, limit)) in (1..).zip(self.guards()) {
            e = e
                .keep(&format!("goal-guard{i}"), kpi)
                .keep(&format!("goal-limit{i}"), limit);
        }
        e
    }

    /// The target of a goal on `kpi`.
    fn target(&self, kpi: &str) -> Result<f64, FormErrors> {
        number(kpi, &self.target).ok_or_else(|| {
            let typed = &self.target;
            let said = format!("The target is a number, such as 2.5, and `{typed}` is not one.");
            FormErrors::field("goal-target", &said)
        })
    }

    /// The number of releases; only an empty box is no number: the date was
    /// taken instead.
    fn releases(&self) -> Result<Option<u32>, FormErrors> {
        match self.releases.trim() {
            "" => Ok(None),
            typed => typed.parse().map(Some).map_err(|_| {
                let said = format!("A deadline in releases is a whole number, such as 3, and `{typed}` is not one. Leave it empty to use the date.");
                FormErrors::field("goal-releases", &said)
            }),
        }
    }

    /// The guardrails. Only an empty limit is the suggested one: another,
    /// taken for it, would watch what nobody chose.
    fn guardrails(&self) -> Result<Vec<NewGuardrail>, FormErrors> {
        let mut out = Vec::new();
        for (i, (kpi, typed)) in (1..).zip(self.guards()) {
            if kpi.is_empty() {
                continue;
            }
            let limit = number(kpi, typed);
            if limit.is_none() && !typed.is_empty() {
                let said = format!(
                    "The limit of a guardrail is a number, such as 2.5, and `{typed}` is not one. Leave it empty for the suggested limit."
                );
                return Err(FormErrors::field(&format!("goal-limit{i}"), &said));
            }
            out.push(NewGuardrail {
                kpi: kpi.to_owned(),
                limit,
            });
        }
        Ok(out)
    }

    /// A new goal. A target that nobody chose is the one we suggest.
    fn new_goal(&self, ev: &cmd::Evaluated) -> Result<NewGoal, FormErrors> {
        let left = self
            .offered
            .split_once(' ')
            .is_some_and(|(kpi, target)| kpi != self.kpi && target == self.target.trim());
        let choice = ev.choices.iter().find(|c| c.kpi == self.kpi);
        let target = match choice {
            Some(c) if left || self.target.trim().is_empty() => goal_suggested(c),
            _ => self.target(&self.kpi)?,
        };
        Ok(NewGoal {
            kpi: self.kpi.clone(),
            target,
            deadline: Some(self.deadline.clone()),
            releases: self.releases()?,
            owner: self.owner.clone(),
            guardrails: self.guardrails()?,
        })
    }

    /// What is not as `g` has it; the rest is left out, so that a deadline
    /// counted in releases is not counted again from today.
    fn change_of(&self, g: &Goal) -> Result<GoalChange, FormErrors> {
        let target = self.target(&g.kpi)?;
        let share = kpi_info(&g.kpi).2;
        let releases = self.releases()?.filter(|n| *n > 0);
        let guardrails = self.guardrails()?;
        let limit = |kpi: &str, v: f64| goal_number(v, kpi_info(kpi).2);
        let had: Vec<(&str, String)> = g
            .guardrails
            .iter()
            .map(|x| (x.kpi.as_str(), limit(&x.kpi, x.limit)))
            .collect();
        let has: Vec<(&str, String)> = guardrails
            .iter()
            .map(|x| {
                let written = x.limit.map(|v| limit(&x.kpi, v));
                (x.kpi.as_str(), written.unwrap_or_default())
            })
            .collect();
        let same = had == has;
        // A limit shown rounded and left as it was keeps its value.
        let guardrails = guardrails
            .iter()
            .map(|x| NewGuardrail {
                kpi: x.kpi.clone(),
                limit: g
                    .guardrails
                    .iter()
                    .find(|o| {
                        o.kpi == x.kpi
                            && x.limit
                                .is_some_and(|v| limit(&x.kpi, v) == limit(&o.kpi, o.limit))
                    })
                    .map(|o| o.limit)
                    .or(x.limit),
            })
            .collect();
        // Another date wins over the number of releases left as it was.
        let day = self.deadline.trim();
        let moved = day != g.deadline && !(day.is_empty() && releases.is_some());
        let counted = releases.is_some() && releases != g.releases;
        Ok(GoalChange {
            target: (goal_number(target, share) != goal_number(g.target, share)).then_some(target),
            deadline: (!counted && (moved || (releases.is_none() && g.releases.is_some())))
                .then(|| day.to_owned()),
            releases: releases.filter(|_| counted),
            owner: (self.owner.trim() != g.owner).then(|| self.owner.clone()),
            guardrails: (!same).then_some(guardrails),
        })
    }
}

/// The field that a refusal of the engine is about, as far as its words
/// say it.
fn about(e: &Error) -> FormErrors {
    let said = e.to_string();
    let id = if said.starts_with("The target") {
        "goal-target"
    } else if said.starts_with("A deadline in releases") {
        "goal-releases"
    } else if said.starts_with("The deadline") || said.starts_with("Give a deadline") {
        "goal-by"
    } else {
        ""
    };
    FormErrors::field(id, &said)
}

/// The page of `project` with the form that was refused, also when the
/// numbers or the goals cannot be read. None without such a project.
pub(super) async fn refused(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    (status, form): (StatusCode, &GoalForm),
) -> Option<Response> {
    let p = state.project(project).await?;
    let tz = crate::auth::tz_for(state, headers);
    let ev = cmd::evaluate(state, &p, &tz)
        .await
        .unwrap_or_else(|e| cmd::unmeasured(&state.meta, &p.id, &e.to_string()));
    Some(again(&p, &ev, status, form))
}

/// What a post reads first: the project, and its goals now. When the numbers
/// or the goals cannot be read, the page comes back with what was typed, `f`,
/// for a new goal or for the one to `change`.
async fn read(
    state: &AppState,
    headers: &HeaderMap,
    id: &str,
    f: &Typed,
    change: Option<&str>,
) -> Result<(openlens_meta::Project, cmd::Evaluated), Box<Response>> {
    let oops = |m: &str| {
        Box::new(html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't set that goal", m),
        ))
    };
    let Some(p) = state.project(id).await else {
        return Err(oops("No such project."));
    };
    let tz = crate::auth::tz_for(state, headers);
    match cmd::evaluate(state, &p, &tz).await {
        Ok(ev) => Ok((p, ev)),
        Err(e) => {
            let ev = cmd::unmeasured(&state.meta, &p.id, &e.to_string());
            let what = if ev.goals_unread.is_some() {
                "goals"
            } else {
                "numbers"
            };
            let said = format!(
                "The {what} could not be read now, so nothing was saved. Try again in a moment."
            );
            let form = GoalForm {
                change: change.map(str::to_owned),
                errors: f.kept(FormErrors::form(&said)),
                ..GoalForm::default()
            };
            Err(Box::new(again(
                &p,
                &ev,
                StatusCode::SERVICE_UNAVAILABLE,
                &form,
            )))
        }
    }
}

/// The page again, with the dialog open on what was refused. Only an admin
/// posts here.
fn again(
    p: &openlens_meta::Project,
    ev: &cmd::Evaluated,
    status: StatusCode,
    form: &GoalForm,
) -> Response {
    let reader = RowActions {
        me: Some(("", true)),
        pending: None,
    };
    html_page(status, shown(p, ev, Some(form), reader))
}

/// `POST /p/{id}/goals` (admins): `goals.set`.
pub(crate) async fn create(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<Typed>,
) -> Response {
    let (p, ev) = match read(&state, &headers, &id, &f, None).await {
        Ok(found) => found,
        Err(r) => return *r,
    };
    let set = f
        .new_goal(&ev)
        .and_then(|g| cmd::set_evaluated(&state.meta, &p.id, &ev, g).map_err(|e| about(&e)));
    match set {
        Ok(goal) => {
            let said = crate::audit_log::goal(&goal);
            crate::privacy::audit(&state, &headers, Some(&p.id), "goal.set", &said);
            Redirect::to(&format!("/p/{}/goals", p.id)).into_response()
        }
        Err(e) => {
            let form = GoalForm {
                errors: f.kept(e),
                ..GoalForm::default()
            };
            again(&p, &ev, StatusCode::BAD_REQUEST, &form)
        }
    }
}

/// `POST /p/{id}/goals/{gid}/change` (admins): `goals.change`, with what is
/// not as it was.
pub(crate) async fn change(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, gid)): Path<(String, String)>,
    Form(f): Form<Typed>,
) -> Response {
    let (p, ev) = match read(&state, &headers, &id, &f, Some(&gid)).await {
        Ok(found) => found,
        Err(r) => return *r,
    };
    let back = || Redirect::to(&format!("/p/{}/goals", p.id)).into_response();
    let Some(row) = ev.rows.iter().find(|r| r.goal.id == gid) else {
        return html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::message(
                "Can't change that goal",
                "It was removed, or its time is over.",
            ),
        );
    };
    let refused = |e: FormErrors| {
        let form = GoalForm {
            change: Some(gid.clone()),
            errors: f.kept(e),
            ..GoalForm::default()
        };
        again(&p, &ev, StatusCode::BAD_REQUEST, &form)
    };
    let change = match f.change_of(&row.goal) {
        Ok(c) if c.is_empty() => return back(),
        Ok(c) => c,
        Err(e) => return refused(e),
    };
    let input = cmd::ChangeGoalInput {
        project: p.id.clone(),
        goal: gid.clone(),
        change,
    };
    let caller = crate::commands::caller(&state, &headers);
    match cmd::ChangeGoal::run(&state, &caller, input).await {
        Ok(c) => {
            crate::privacy::audit(&state, &headers, Some(&p.id), "goal.change", &c.said);
            back()
        }
        Err(e) => refused(about(&e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn goal() -> Goal {
        serde_json::from_value(serde_json::json!({
            "id": "g1", "kpi": "bounce_rate", "target": 0.2, "up": false, "deadline": "2099-01-01",
            "owner": "Ana", "baseline": 0.4, "created": "2026-01-01", "releases": 3,
            "guardrails": [{"kpi": "error_rate", "limit": 0.123_456_7, "up": false}],
        }))
        .unwrap()
    }

    /// The form as the dialog fills it for [`goal`].
    fn typed() -> Typed {
        Typed {
            target: "20".into(),
            deadline: "2099-01-01".into(),
            releases: "3".into(),
            owner: "Ana".into(),
            guard1: "error_rate".into(),
            guard1_limit: "12.346".into(),
            ..Typed::default()
        }
    }

    #[test]
    fn a_form_left_as_it_was_changes_nothing() {
        assert!(typed().change_of(&goal()).unwrap().is_empty());
    }

    #[test]
    fn only_what_is_typed_anew_changes() {
        let of = |f: Typed| f.change_of(&goal()).unwrap();
        let c = of(Typed {
            target: "15".into(),
            ..typed()
        });
        assert_eq!(c.target, Some(0.15));
        assert!(c.releases.is_none() && c.deadline.is_none() && c.guardrails.is_none());
        // Another date takes the place of the releases, and so does an empty
        // number of them.
        let c = of(Typed {
            deadline: "2099-06-30".into(),
            ..typed()
        });
        assert_eq!(
            (c.deadline.as_deref(), c.releases),
            (Some("2099-06-30"), None)
        );
        let c = of(Typed {
            releases: String::new(),
            ..typed()
        });
        assert_eq!(
            (c.deadline.as_deref(), c.releases),
            (Some("2099-01-01"), None)
        );
        let c = of(Typed {
            releases: "5".into(),
            ..typed()
        });
        assert_eq!((c.deadline, c.releases), (None, Some(5)));
        // One more guardrail: the limit that nobody touched keeps its value.
        let c = of(Typed {
            guard2: "avg_secs".into(),
            ..typed()
        });
        let guards: Vec<_> = c.guardrails.unwrap();
        assert_eq!(guards[0].limit, Some(0.123_456_7));
        assert_eq!(
            (guards[1].kpi.as_str(), guards[1].limit),
            ("avg_secs", None)
        );
        let c = of(Typed {
            guard1: String::new(),
            ..typed()
        });
        assert_eq!(c.guardrails.unwrap().len(), 0);
    }

    /// Without a script, picking another measure leaves the target of the
    /// first one in its box.
    #[test]
    fn a_target_that_nobody_chose_is_the_suggested_one() {
        let mut ev = cmd::Evaluated::default();
        ev.choices = vec![cmd::GoalChoice {
            kpi: "churn".into(),
            suggested: 0.072,
            share: true,
            ..cmd::GoalChoice::default()
        }];
        let on = |target: &str, offered: &str| {
            let f = Typed {
                kpi: "churn".into(),
                target: target.into(),
                offered: offered.into(),
                ..Typed::default()
            };
            // To a hundredth of a point: 7.2 / 100 is not 0.072 to the last bit.
            f.new_goal(&ev).map(|g| (g.target * 1e4).round() / 1e4)
        };
        assert_eq!(on("84", "success:reports 84"), Ok(0.072));
        assert_eq!(on("", "churn 7.2"), Ok(0.072));
        assert_eq!(on("8", "success:reports 84"), Ok(0.08));
        assert_eq!(on("7.2", "churn 7.2"), Ok(0.072));
        assert!(on("eight", "").is_err());
    }
}
