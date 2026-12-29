//! Goals and objectives as commands (#235, #272), moved out of the server
//! as is (#494): listing them with where they stand, setting and deleting
//! them, and the hourly pass. Stored per project as `project:<id>:goals`
//! and `project:<id>:objectives` (JSON); admins change them.

use openlens_meta::{Meta, Project};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::json;

use super::{Access, Caller, Change, Command, Error, Host, short_hash};
use crate::Filters;
use crate::goals::{self, Goal, Move, Objective, Status};

mod store;
pub(crate) use self::store::stored;
use self::store::{GOALS, OBJECTIVES, edit, read};

async fn project<H: Host>(host: &H, id: &str) -> Result<Project, Error> {
    host.project(id).await.ok_or(Error::NotFound)
}

/// A goal with where it stands (#235).
pub struct GoalRow {
    /// The stored goal.
    pub goal: Goal,
    /// KPI label.
    pub label: String,
    /// A share (shown as %).
    pub share: bool,
    /// Value now.
    pub current: Option<f64>,
    /// The target less the value now, in KPI units.
    pub gap: Option<f64>,
    /// Projected value at the deadline: a straight line, not a promise.
    pub projected: Option<f64>,
    /// Per release (oldest first).
    pub series: Vec<(String, f64)>,
    /// Status label.
    pub status: String,
    /// Reached.
    pub good: bool,
    /// Missed.
    pub bad: bool,
    /// Days to the deadline.
    pub days_left: i64,
    /// The status itself.
    pub state: Status,
    /// Its guardrails now (#272).
    pub guards: Vec<GuardRow>,
    /// Releases that moved the KPI most since the goal was set.
    pub moves: Vec<Move>,
    /// Changes in the period (flags, surveys, map, notes, alerts).
    pub marks: Vec<Change>,
    /// The app outcomes its KPI measures or its feature serves (#1077,
    /// D-171): a goal on an outcome's measure is shown with its name.
    pub app_outcomes: Vec<crate::outcomes::Named>,
}

/// A guardrail as shown.
pub struct GuardRow {
    /// KPI label.
    pub label: String,
    /// A share.
    pub share: bool,
    /// Value now.
    pub current: Option<f64>,
    /// The limit.
    pub limit: f64,
    /// Worse than the limit.
    pub breached: bool,
}

/// An objective as shown (#272).
pub struct ObjectiveRow {
    /// As stored.
    pub objective: Objective,
    /// Its status (the worst key result).
    pub status: String,
    /// Every key result reached.
    pub good: bool,
    /// A key result missed.
    pub bad: bool,
    /// Key results: (label, now, target, share, status).
    pub results: Vec<(String, Option<f64>, f64, bool, String)>,
}

/// A KPI a goal can be set on, with its suggested target.
pub struct GoalChoice {
    /// Key.
    pub kpi: String,
    /// Label.
    pub label: String,
    /// Higher is better.
    pub up: bool,
    /// A share.
    pub share: bool,
    /// Value now.
    pub current: f64,
    /// Suggested target.
    pub suggested: f64,
}

/// Goals, objectives and suggestions, evaluated now. Serialised as the
/// REST API returns them.
pub struct Evaluated {
    /// Every goal.
    pub rows: Vec<GoalRow>,
    /// A suggestion per KPI with a value.
    pub choices: Vec<GoalChoice>,
    /// Every objective.
    pub objectives: Vec<ObjectiveRow>,
    /// The business KPIs (#714) this project cannot set a goal on now:
    /// (key, label, why), so a refusal says why (rule 11).
    pub unavailable: Vec<(String, String, String)>,
    /// Why the weekly values could not be read, when they could not: a
    /// KPI without a value then says nothing about it.
    pub unread: Option<String>,
    /// First-seen days of the releases (for deadlines in releases).
    release_days: Vec<String>,
}

impl Serialize for Evaluated {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        json!({
            "goals": self.rows.iter().map(|r| {
                let mut v = json!({
                    "goal": r.goal, "label": r.label, "current": r.current,
                    "gap": r.gap, "projected": r.projected, "status": r.status, "days_left": r.days_left,
                    "guardrails": r.guards.iter().map(|g| json!({
                        "label": g.label, "current": g.current, "limit": g.limit, "breached": g.breached,
                    })).collect::<Vec<_>>(),
                    "moved_by": { "releases": r.moves, "changes": r.marks.iter().map(|m| json!({
                        "day": m.day, "kind": m.kind, "text": m.text,
                    })).collect::<Vec<_>>() },
                });
                // The app outcomes behind its KPI (#1077, D-171).
                if !r.app_outcomes.is_empty() {
                    v["app_outcomes"] = json!(r.app_outcomes);
                }
                v
            }).collect::<Vec<_>>(),
            "objectives": self.objectives.iter().map(|o| json!({
                "objective": o.objective, "status": o.status,
            })).collect::<Vec<_>>(),
            "suggestions": self.choices.iter().map(|c| json!({
                "kpi": c.kpi, "label": c.label, "current": c.current, "suggested_target": c.suggested,
                "higher_is_better": c.up, "share": c.share,
            })).collect::<Vec<_>>(),
            "not_available": self.unavailable.iter().map(|(kpi, label, why)| json!({
                "kpi": kpi, "label": label, "why": why,
            })).collect::<Vec<_>>(),
        })
        .serialize(s)
    }
}

/// Every goal with where it stands, its guardrails and what moved it, the
/// objectives, and a suggestion per KPI, with days counted in `tz`.
///
/// # Errors
/// [`Error::Unavailable`] when the board cannot be computed,
/// [`Error::Storage`] when the goals cannot be read.
pub async fn evaluate<H: Host>(host: &H, p: &Project, tz: &str) -> Result<Evaluated, Error> {
    let stored: Vec<Goal> = read(host.meta(), &p.id, GOALS)?;
    let planned: Vec<Objective> = read(host.meta(), &p.id, OBJECTIVES)?;
    let map = host.feature_map(&p.id).await;
    let f = Filters {
        tz: tz.to_owned(),
        ..Filters::default()
    };
    let b = host
        .full_board(&p.id, &f, map.as_ref().map(|(m, v)| (m, *v)))
        .await
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    let (w, unread) =
        match super::subscriptions::weekly(host, &p.id, map.as_ref().map(|(m, _)| m), &f).await {
            Ok(w) => (w, None),
            Err(e) => (goals::Weekly::default(), Some(e.to_string())),
        };
    let today = chrono::Utc::now().date_naive();
    let releases: Vec<(String, String)> = b
        .detail
        .releases
        .iter()
        .map(|r| (r.release.clone(), r.first_seen.clone()))
        .collect();
    let marks: Vec<Change> = host
        .changes(&p.id, &releases, 365)
        .into_iter()
        .filter(|m| m.kind != "release")
        .collect();
    let rows: Vec<GoalRow> = stored
        .into_iter()
        .map(|g| {
            let (current, series) = goals::kpi_values_with(&b, &w, &g.kpi);
            let (st, projected) = goals::status(&g, current, &series, today);
            let (label, _, share) = goals::kpi_info(&g.kpi);
            let days_left = chrono::NaiveDate::parse_from_str(&g.deadline, "%Y-%m-%d")
                .map_or(0, |d| (d - today).num_days());
            let guards = g
                .guardrails
                .iter()
                .map(|gr| {
                    let (cur, _) = goals::kpi_values_with(&b, &w, &gr.kpi);
                    let (label, _, share) = goals::kpi_info(&gr.kpi);
                    GuardRow {
                        label,
                        share,
                        current: cur,
                        limit: gr.limit,
                        breached: cur.is_some_and(|c| gr.breached(c)),
                    }
                })
                .collect();
            let moves = goals::movers(&b, &g);
            let during: Vec<Change> = marks
                .iter()
                .filter(|m| m.day >= g.created)
                .take(5)
                .cloned()
                .collect();
            GoalRow {
                status: st.label().to_owned(),
                state: st,
                good: st == Status::Reached,
                bad: st == Status::Missed,
                gap: current.map(|c| g.target - c),
                label,
                share,
                current,
                projected,
                series,
                days_left,
                guards,
                moves,
                marks: during,
                app_outcomes: map
                    .as_ref()
                    .map(|(m, _)| crate::outcomes::of_kpi(m, &g.kpi))
                    .unwrap_or_default(),
                goal: g,
            }
        })
        .collect();
    let mut keys: Vec<String> = goals::KPIS
        .iter()
        .map(|k| k.0)
        .filter(|k| !goals::RETIRED.contains(k))
        .map(str::to_owned)
        .collect();
    if let Some((m, _)) = &map {
        keys.extend(
            m.features
                .iter()
                .filter(|x| x.success.is_some())
                .map(|x| format!("success:{}", x.key)),
        );
        keys.extend(
            m.features
                .iter()
                .map(|x| format!("feature_adoption:{}", x.key)),
        );
        // Offered once its pages got answers: no value, no choice (#1124).
        keys.extend(m.features.iter().map(|x| format!("not_great:{}", x.key)));
    }
    let unavailable = match &unread {
        Some(why) => vec![(
            "weekly".to_owned(),
            "The KPIs read by week".to_owned(),
            format!("they could not be read now ({why}), so a goal on one shows no value"),
        )],
        None => unavailable(map.as_ref().map(|(m, _)| m), &b, &w),
    };
    let choices = keys
        .into_iter()
        .filter_map(|k| {
            let (current, series) = goals::kpi_values_with(&b, &w, &k);
            let current = current?;
            let (label, up, share) = goals::kpi_info(&k);
            let (_, target) = goals::suggest(current, &series, up, share);
            Some(GoalChoice {
                kpi: k,
                label,
                up,
                share,
                current,
                suggested: target,
            })
        })
        .collect();
    let objectives = planned
        .into_iter()
        .map(|o| {
            let krs: Vec<&GoalRow> = rows
                .iter()
                .filter(|r| o.goals.contains(&r.goal.id))
                .collect();
            let st = goals::objective_status(&krs.iter().map(|r| r.state).collect::<Vec<_>>());
            ObjectiveRow {
                status: st.label().to_owned(),
                good: st == Status::Reached,
                bad: st == Status::Missed,
                results: krs
                    .iter()
                    .map(|r| {
                        (
                            r.label.clone(),
                            r.current,
                            r.goal.target,
                            r.share,
                            r.status.clone(),
                        )
                    })
                    .collect(),
                objective: o,
            }
        })
        .collect();
    Ok(Evaluated {
        rows,
        choices,
        objectives,
        unavailable,
        unread,
        release_days: b
            .detail
            .releases
            .iter()
            .map(|r| r.first_seen.clone())
            .collect(),
    })
}

/// What a new goal is made of.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewGoal {
    /// KPI key (`bounce_rate`, `success:<feature>`).
    pub kpi: String,
    /// In KPI units: a share as 0–1 (as `goals.list` returns them).
    pub target: f64,
    /// Deadline (YYYY-MM-DD), or ...
    #[serde(default)]
    pub deadline: Option<String>,
    /// ... a number of releases (#272).
    #[serde(default)]
    pub releases: Option<u32>,
    /// Who owns it.
    #[serde(default)]
    pub owner: String,
    /// Up to three guardrails.
    #[serde(default)]
    pub guardrails: Vec<NewGuardrail>,
}

/// A guardrail of a new goal: `{ "kpi": "bounce_rate", "limit": 0.4 }`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewGuardrail {
    /// KPI key.
    pub kpi: String,
    /// In KPI units; none: the suggested 5% worse than now.
    #[serde(default)]
    pub limit: Option<f64>,
}

/// The business KPIs (#714) the project cannot set a goal on now, with
/// their label and why.
fn unavailable(
    map: Option<&openlens_featuremap::FeatureMap>,
    b: &crate::FullBoard,
    w: &goals::Weekly,
) -> Vec<(String, String, String)> {
    goals::business_kpis(map)
        .into_iter()
        .filter_map(|k| {
            let why = goals::why_not(&k, map, b, w)?;
            let label = goals::kpi_info(&k).0;
            Some((k, label, why))
        })
        .collect()
}

/// Why a KPI that is not among the choices cannot be a goal, in words.
fn refusal(ev: &Evaluated, kpi: &str) -> String {
    if let Some(why) = &ev.unread {
        return format!(
            "`{kpi}` has no value to set a goal from: the KPIs read by week could not be read now ({why}). Try again."
        );
    }
    if let Some((_, label, why)) = ev.unavailable.iter().find(|u| u.0 == kpi) {
        return format!("{label} (`{kpi}`) is not available for this project: {why}.");
    }
    if let Some(f) = kpi.strip_prefix("feature_adoption:") {
        return format!(
            "There is no feature `{f}` in the feature map: `feature_adoption:` takes the key of one of its features."
        );
    }
    if goals::RETIRED.contains(&kpi) {
        return format!(
            "`{kpi}` is shown, not a goal any more (D-165): target `task_completion` instead."
        );
    }
    if crate::not_great::is_kpi(kpi) {
        return format!(
            "`{kpi}` has no value yet: it needs an answer to the mood check{} (#1124).",
            if kpi.contains(':') {
                ", on the pages of a feature of the map"
            } else {
                ""
            }
        );
    }
    if kpi.strip_prefix("success:").is_none() && !goals::KPIS.iter().any(|k| k.0 == kpi) {
        return format!("`{kpi}` is not a KPI a goal can target: pick one from the suggestions.");
    }
    format!("`{kpi}` has no value yet.")
}

/// Validate and build a goal against what the board shows now.
fn build_goal(ev: &Evaluated, existing: usize, i: NewGoal) -> Result<Goal, String> {
    let Some(c) = ev.choices.iter().find(|c| c.kpi == i.kpi) else {
        return Err(refusal(ev, &i.kpi));
    };
    if !i.target.is_finite() || i.target < 0.0 || (c.share && i.target > 1.0) {
        return Err("The target is out of range.".into());
    }
    let today = chrono::Utc::now().date_naive();
    let deadline = match (
        i.releases.filter(|n| *n > 0),
        i.deadline.as_deref().filter(|d| !d.is_empty()),
    ) {
        (Some(n), _) => goals::deadline_in_releases(&ev.release_days, n.min(50), today)
            .ok_or("A deadline in releases needs at least two releases seen.")?,
        (None, Some(d)) => chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d")
            .map_err(|_| "The deadline is a date (YYYY-MM-DD).")?,
        (None, None) => return Err("Give a deadline, or a number of releases.".into()),
    };
    if deadline <= today || deadline > today + chrono::Duration::days(3 * 366) {
        return Err("The deadline is a date in the next three years.".into());
    }
    if existing >= 50 {
        return Err("At most 50 goals per project.".into());
    }
    let mut guardrails: Vec<goals::Guardrail> = Vec::new();
    for NewGuardrail { kpi: k, limit } in i.guardrails.into_iter().take(3) {
        if k.is_empty() || k == i.kpi {
            continue;
        }
        if guardrails.iter().any(|g| g.kpi == k) {
            return Err(format!("Give one guardrail on `{k}`, with one limit."));
        }
        let Some(gc) = ev.choices.iter().find(|x| x.kpi == k) else {
            return Err(format!("The guardrail: {}", refusal(ev, &k)));
        };
        let limit =
            limit.unwrap_or_else(|| goals::Guardrail::suggested(gc.current, gc.up, gc.share));
        if !limit.is_finite() || limit < 0.0 || (gc.share && limit > 1.0) {
            return Err(format!("The limit of `{k}` is out of range."));
        }
        guardrails.push(goals::Guardrail {
            kpi: k,
            limit,
            up: gc.up,
        });
    }
    let deadline = deadline.format("%Y-%m-%d").to_string();
    Ok(Goal {
        id: short_hash(&format!(
            "{}{}{}",
            i.kpi,
            deadline,
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        )),
        kpi: i.kpi,
        target: i.target,
        up: c.up,
        deadline,
        owner: i.owner.trim().chars().take(80).collect(),
        baseline: c.current,
        created: today.format("%Y-%m-%d").to_string(),
        guardrails,
        releases: i.releases.filter(|n| *n > 0),
    })
}

/// A project, for the commands that only name it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectInput {
    /// Project id.
    pub project: String,
}

/// `goals.list`: every goal with its current value, projection and status,
/// the objectives, and the suggested targets.
pub struct List;

impl Command for List {
    const NAME: &'static str = "goals.list";
    const ACCESS: Access = Access::Read;
    type Input = ProjectInput;
    type Output = Evaluated;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: ProjectInput,
    ) -> Result<Evaluated, Error> {
        let p = project(host, &input.project).await?;
        let tz = caller.tz.clone().unwrap_or_else(|| "UTC".to_owned());
        evaluate(host, &p, &tz).await
    }
}

/// The input of `goals.set`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetGoalInput {
    /// Project id.
    pub project: String,
    /// The goal.
    #[serde(flatten)]
    pub goal: NewGoal,
}

/// `goals.set`: set a goal, checked against what the board shows now.
pub struct Set;

impl Command for Set {
    const NAME: &'static str = "goals.set";
    const ACCESS: Access = Access::Write;
    type Input = SetGoalInput;
    type Output = Goal;

    async fn run<H: Host>(host: &H, caller: &Caller, input: SetGoalInput) -> Result<Goal, Error> {
        let p = project(host, &input.project).await?;
        let tz = caller.tz.clone().unwrap_or_else(|| "UTC".to_owned());
        let ev = Box::pin(evaluate(host, &p, &tz)).await?;
        set_evaluated(host.meta(), &p.id, &ev, input.goal)
    }
}

/// `goals.set` once the caller has evaluated the goals (the page, which
/// reads the KPIs' units from them first).
///
/// # Errors
/// [`Error::Invalid`] when the goal is refused, [`Error::Storage`] when it
/// cannot be stored.
pub fn set_evaluated(
    meta: &Meta,
    project: &str,
    ev: &Evaluated,
    goal: NewGoal,
) -> Result<Goal, Error> {
    edit(meta, project, GOALS, |all| {
        let goal = build_goal(ev, all.len(), goal).map_err(Error::Invalid)?;
        all.push(goal.clone());
        Ok(goal)
    })
}

/// The input of `goals.delete`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteGoalInput {
    /// Project id.
    pub project: String,
    /// Goal id.
    pub goal: String,
}

/// `goals.delete`: remove a goal (nothing happens if it is not there).
pub struct Delete;

impl Command for Delete {
    const NAME: &'static str = "goals.delete";
    const ACCESS: Access = Access::Write;
    type Input = DeleteGoalInput;
    type Output = ();

    async fn run<H: Host>(host: &H, _: &Caller, input: DeleteGoalInput) -> Result<(), Error> {
        edit(host.meta(), &input.project, GOALS, |all: &mut Vec<Goal>| {
            all.retain(|g| g.id != input.goal);
            Ok(())
        })
    }
}

/// The input of `goals.set_objective`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetObjectiveInput {
    /// Project id.
    pub project: String,
    /// The objective, in a sentence.
    pub title: String,
    /// One to three existing goal ids, its key results (empty ones are
    /// ignored).
    pub goals: Vec<String>,
    /// Last day of the period (YYYY-MM-DD), within a year.
    pub end: String,
}

/// `goals.set_objective` (#272): an objective with 1–3 goals as key
/// results, from today to its end.
pub struct SetObjective;

impl Command for SetObjective {
    const NAME: &'static str = "goals.set_objective";
    const ACCESS: Access = Access::Write;
    type Input = SetObjectiveInput;
    type Output = Objective;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: SetObjectiveInput,
    ) -> Result<Objective, Error> {
        let bad = |m: &str| Error::Invalid(m.to_owned());
        let p = project(host, &input.project).await?;
        let title: String = input.title.trim().chars().take(140).collect();
        if title.is_empty() {
            return Err(bad("Say what the objective is, in a sentence."));
        }
        let known: Vec<Goal> = read(host.meta(), &p.id, GOALS)?;
        let mut ids: Vec<String> = input.goals.into_iter().filter(|g| !g.is_empty()).collect();
        ids.dedup();
        if ids.is_empty() || ids.len() > 3 || ids.iter().any(|g| !known.iter().any(|k| &k.id == g))
        {
            return Err(bad("Pick one to three existing goals as key results."));
        }
        let today = chrono::Utc::now().date_naive();
        match chrono::NaiveDate::parse_from_str(&input.end, "%Y-%m-%d") {
            Ok(d) if d > today && d <= today + chrono::Duration::days(366) => {}
            _ => return Err(bad("The period ends on a date within a year.")),
        }
        let objective = Objective {
            id: short_hash(&format!(
                "{title}{}",
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
            )),
            title,
            goals: ids,
            start: today.format("%Y-%m-%d").to_string(),
            end: input.end,
            archived: None,
        };
        edit(
            host.meta(),
            &p.id,
            OBJECTIVES,
            |all: &mut Vec<Objective>| {
                if all.iter().filter(|o| o.archived.is_none()).count() >= 10 {
                    return Err(bad("At most 10 open objectives per project."));
                }
                all.push(objective.clone());
                Ok(objective)
            },
        )
    }
}

/// The input of `goals.delete_objective`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteObjectiveInput {
    /// Project id.
    pub project: String,
    /// Objective id.
    pub objective: String,
}

/// `goals.delete_objective`: remove an objective (nothing happens if it
/// is not there).
pub struct DeleteObjective;

impl Command for DeleteObjective {
    const NAME: &'static str = "goals.delete_objective";
    const ACCESS: Access = Access::Write;
    type Input = DeleteObjectiveInput;
    type Output = ();

    async fn run<H: Host>(host: &H, _: &Caller, input: DeleteObjectiveInput) -> Result<(), Error> {
        edit(
            host.meta(),
            &input.project,
            OBJECTIVES,
            |all: &mut Vec<Objective>| {
                all.retain(|o| o.id != input.objective);
                Ok(())
            },
        )
    }
}

/// A guardrail as the hourly pass checks it (#272).
pub struct GuardCheck {
    /// Incident rule: `guardrail:<goal>:<kpi>`.
    pub rule: String,
    /// Worse than its limit now.
    pub breached: bool,
    /// What the incident says.
    pub text: String,
}

/// The incident rule of a goal's guardrail.
fn guard_rule(goal: &str, kpi: &str) -> String {
    format!("guardrail:{goal}:{kpi}")
}

/// The incident rules of every guardrail of the project's goals.
///
/// # Errors
/// The goals cannot be read.
pub(crate) fn guard_rules(meta: &Meta, project: &str) -> Result<Vec<String>, Error> {
    Ok(stored(meta, project)?
        .iter()
        .flat_map(|g| g.guardrails.iter().map(|gr| guard_rule(&g.id, &gr.kpi)))
        .collect())
}

/// Every guardrail with a value now, for incidents that open when it is
/// breached and close when it recovers. One check per incident: a goal
/// stored with two limits on a KPI breaches it past either.
#[must_use]
pub fn guard_checks(ev: &Evaluated) -> Vec<GuardCheck> {
    let mut out: Vec<GuardCheck> = Vec::new();
    for r in &ev.rows {
        for (gr, row) in r.goal.guardrails.iter().zip(&r.guards) {
            let Some(cur) = row.current else { continue };
            let (now, limit) = beside(cur, gr.limit, row.share);
            let check = GuardCheck {
                rule: guard_rule(&r.goal.id, &gr.kpi),
                breached: row.breached,
                text: format!(
                    "While pursuing \"{}\", {} is {now} (limit {limit})",
                    r.label, row.label
                ),
            };
            match out.iter().position(|c| c.rule == check.rule) {
                None => out.push(check),
                Some(i) if check.breached && !out[i].breached => out[i] = check,
                Some(_) => {}
            }
        }
    }
    out
}

/// `o` at the end of its period: its key results with their last values.
fn archived(o: &Objective, ev: &Evaluated, today: &str) -> goals::Archived {
    let results: Vec<(String, String, Option<f64>, f64, bool)> = ev
        .rows
        .iter()
        .filter(|r| o.goals.contains(&r.goal.id))
        .map(|r| {
            let reached = r.current.is_some_and(|c| {
                if r.goal.up {
                    c >= r.goal.target
                } else {
                    c <= r.goal.target
                }
            });
            (
                r.goal.id.clone(),
                r.label.clone(),
                r.current,
                r.goal.target,
                reached,
            )
        })
        .collect();
    goals::Archived {
        at: today.to_owned(),
        achieved: !results.is_empty() && results.iter().all(|x| x.4),
        results,
    }
}

/// The rest of the hourly pass (#272): objectives past their period are
/// archived with the final values, and a snapshot feeds the board banner
/// and the digest. Nothing is done without the weekly values: an archived
/// objective is final, and would be kept as missed.
pub fn close_periods(meta: &Meta, project: &str, ev: &Evaluated) {
    if ev.unread.is_some() {
        return;
    }
    let today = chrono::Utc::now()
        .date_naive()
        .format("%Y-%m-%d")
        .to_string();
    if store::ended(meta, project, &today) {
        let _ = edit(meta, project, OBJECTIVES, |all: &mut Vec<Objective>| {
            for o in all
                .iter_mut()
                .filter(|o| o.archived.is_none() && o.end < today)
            {
                o.archived = Some(archived(o, ev, &today));
            }
            Ok(())
        });
    }
    let missed: Vec<String> = ev
        .objectives
        .iter()
        .filter(|o| o.objective.archived.is_none() && o.objective.end >= today && o.bad)
        .map(|o| format!("{} ({})", o.objective.title, o.status))
        .collect();
    let snapshot: Vec<(String, String)> = ev
        .rows
        .iter()
        .map(|r| {
            (
                format!(
                    "{}: {} now, target {} by {}",
                    r.label,
                    r.current
                        .map_or_else(|| "—".into(), |c| beside(c, r.goal.target, r.share).0),
                    beside(r.goal.target, r.goal.target, r.share).1,
                    r.goal.deadline
                ),
                r.status.clone(),
            )
        })
        .collect();
    // The numbers behind the lines, for the board's In flight card
    // (#617): each goal's value and status, and the first suggested
    // target, as the Goals page shows them.
    let rows: Vec<MeasuredGoal> = ev
        .rows
        .iter()
        .map(|r| (r.goal.id.clone(), r.current, r.status.clone()))
        .collect();
    let suggestion = ev.choices.first().map(|c| super::in_flight::Suggestion {
        kpi: c.kpi.clone(),
        label: c.label.clone(),
        share: c.share,
        current: c.current,
        target: c.suggested,
    });
    if let Ok(j) = serde_json::to_string(&json!({
        "day": today, "missed": missed, "goals": snapshot, "rows": rows,
        "suggestion": suggestion,
    })) {
        let _ = meta.set_project_setting(project, "goals_snapshot", &j);
    }
}

/// The last hourly snapshot as stored; null before the first pass.
fn last_pass(meta: &Meta, project: &str) -> Result<serde_json::Value, Error> {
    let json = meta
        .project_setting(project, "goals_snapshot")
        .map_err(|e| Error::Storage(e.to_string()))?;
    json.filter(|j| !j.is_empty())
        .map_or(Ok(serde_json::Value::Null), |j| {
            serde_json::from_str(&j)
                .map_err(|e| Error::Storage(format!("the goals' last values cannot be read: {e}")))
        })
}

/// Whether the hourly pass has nothing left to do today: no goal nor
/// objective to follow, none in the last snapshot either, and a target
/// already suggested today.
#[must_use]
pub fn nothing_to_follow(meta: &Meta, project: &str) -> bool {
    let (Ok(goals), Ok(planned), Ok(last)) = (
        stored(meta, project),
        read::<Objective>(meta, project, OBJECTIVES),
        last_pass(meta, project),
    ) else {
        return false;
    };
    let none = |key: &str| last[key].as_array().is_some_and(Vec::is_empty);
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    goals.is_empty()
        && planned.iter().all(|o| o.archived.is_some())
        && none("goals")
        && none("missed")
        && last["suggestion"].is_object()
        && last["day"].as_str() == Some(today.as_str())
}

/// What a snapshot says: (objectives with a missed key result, goal lines
/// with status).
pub type Snapshot = (Vec<String>, Vec<(String, String)>);

/// The last hourly snapshot; empty before the first pass.
///
/// # Errors
/// It cannot be read: that is not a project without goals.
pub fn snapshot(meta: &Meta, project: &str) -> Result<Snapshot, Error> {
    let v = last_pass(meta, project)?;
    Ok((
        serde_json::from_value(v["missed"].clone()).unwrap_or_default(),
        serde_json::from_value(v["goals"].clone()).unwrap_or_default(),
    ))
}

/// A goal as the hourly pass measured it: (goal id, value, status).
pub type MeasuredGoal = (String, Option<f64>, String);

/// The goals as measured, and the first suggested target.
pub type Measured = (Vec<MeasuredGoal>, Option<super::in_flight::Suggestion>);

/// The last hourly snapshot's numbers (#617). Empty before the first pass
/// that stored them.
///
/// # Errors
/// It cannot be read: that is not a pass still to come.
pub fn measured(meta: &Meta, project: &str) -> Result<Measured, Error> {
    let v = last_pass(meta, project)?;
    Ok((
        serde_json::from_value(v["rows"].clone()).unwrap_or_default(),
        serde_json::from_value(v["suggestion"].clone()).ok(),
    ))
}

/// A KPI's `now` and its limit (a target, a guardrail) as people read them.
fn beside(now: f64, limit: f64, share: bool) -> (String, String) {
    if share {
        (
            crate::shares::beside(now, limit),
            crate::shares::limit(limit),
        )
    } else {
        (fmt(now, false), fmt(limit, false))
    }
}

fn fmt(v: f64, share: bool) -> String {
    if share {
        crate::shares::words(v)
    } else if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
    }
}

#[cfg(test)]
mod tests;
