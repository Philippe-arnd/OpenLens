//! Goals and objectives as commands (#235, #272), moved out of the server
//! as is (#494): listing them with where they stand, setting and deleting
//! them, and the hourly pass. Stored per project as `project:<id>:goals`
//! and `project:<id>:objectives` (JSON); admins change them.

use openlens_meta::{Meta, Project};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::json;

use super::{Access, Caller, Change, Command, Error, Host, short_hash};
use crate::Filters;
use crate::goals::{self, Behind, Goal, GoalStanding, Move, Objective, Spread, Standing, Status};
use crate::ranges::Range;

mod change;
mod checks;
mod ended;
mod hourly;
mod now;
mod shown;
mod store;
pub use self::change::{ChangeGoal, ChangeGoalInput, ChangedGoal, GoalChange};
pub use self::hourly::{
    GuardCheck, Measured, MeasuredGoal, Snapshot, hourly, measured, ranges, snapshot,
};
pub(crate) use self::hourly::{guard_rules, missed};
pub(crate) use self::now::values;
pub use self::shown::{Best, HOME};
pub use self::store::open_on;
use self::store::{GOALS, OBJECTIVES, edit, read};
pub(crate) use self::store::{open, stored};

async fn project<H: Host>(host: &H, id: &str) -> Result<Project, Error> {
    host.project(id).await.ok_or(Error::NotFound)
}

/// The goal of `project` that gives `kpi` its colour on `today`, and how
/// `value`, with its 95% range, stands against it; none without a goal. For a
/// page that measured the value itself, over its own period.
///
/// # Errors
/// The goals cannot be read.
pub fn against(
    meta: &Meta,
    project: &str,
    kpi: &str,
    (value, range): (f64, Option<Range>),
    today: chrono::NaiveDate,
) -> Result<Option<GoalStanding>, Error> {
    let all = stored(meta, project)?;
    let spread = range.map_or(Spread::Unknown, Spread::Range);
    Ok(goals::goal_of(&all, kpi, today).map(|g| GoalStanding {
        kpi: kpi.to_owned(),
        label: goals::kpi_info(kpi).0,
        goal: g.id.clone(),
        value,
        range,
        target: g.target,
        higher_is_better: g.up,
        deadline: g.deadline.clone(),
        standing: goals::standing(Some(value), spread, g.target, g.up),
    }))
}

/// A goal with where it stands (#235).
pub struct GoalRow {
    /// The stored goal.
    pub goal: Goal,
    /// KPI label.
    pub label: String,
    /// The KPI as people say it: a feature by its name of the map.
    pub name: String,
    /// A share (shown as %).
    pub share: bool,
    /// Value now.
    pub current: Option<f64>,
    /// How sure that value is, and what a share is out of (D-376).
    pub behind: Behind,
    /// How it stands against the target.
    pub standing: Standing,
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
    /// Its key results.
    pub results: Vec<KeyResult>,
}

/// A goal inside an objective.
pub struct KeyResult {
    /// The KPI as people say it.
    pub name: String,
    /// A share.
    pub share: bool,
    /// Higher is better.
    pub up: bool,
    /// Value now, or on its last day.
    pub current: Option<f64>,
    /// The target.
    pub target: f64,
    /// How sure that value is.
    pub behind: Behind,
    /// How it stands against the target.
    pub standing: Standing,
    /// Status label.
    pub status: String,
    /// Its last day, once its time is over.
    pub ended: Option<String>,
}

/// A KPI a goal can be set on, with its suggested target.
#[derive(Debug, Clone, Default)]
pub struct GoalChoice {
    /// Key.
    pub kpi: String,
    /// Label.
    pub label: String,
    /// The KPI as people say it: a feature by its name of the map.
    pub name: String,
    /// Higher is better.
    pub up: bool,
    /// A share.
    pub share: bool,
    /// Value now.
    pub current: f64,
    /// How sure that value is, and what a share is out of.
    pub behind: Behind,
    /// Its best value so far, when it has a series.
    pub best: Option<Best>,
    /// Suggested target.
    pub suggested: f64,
}

/// Goals, objectives and suggestions, evaluated now. Serialised as the
/// REST API returns them.
#[derive(Default)]
pub struct Evaluated {
    /// Every goal that runs.
    pub rows: Vec<GoalRow>,
    /// Those whose time is over, as they ended, the latest first (D-381).
    pub past: Vec<GoalRow>,
    /// A suggestion per KPI with a value.
    pub choices: Vec<GoalChoice>,
    /// Why the goals could not be read, when they could not: there is then no
    /// row and no objective here, which is not a project without any. Only
    /// [`unmeasured`] gives it: [`evaluate`] fails instead.
    pub goals_unread: Option<String>,
    /// Every objective.
    pub objectives: Vec<ObjectiveRow>,
    /// Why the objectives could not be read, when they could not: the goals
    /// do not depend on them.
    pub objectives_unread: Option<String>,
    /// The KPIs that need data of their own (#714) and that this project
    /// cannot set a goal on now:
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
        let mut all = json!({
            "goals": self.rows.iter().map(|r| {
                let mut v = json!({
                    "goal": r.goal, "label": r.label, "name": r.name, "current": r.current,
                    "gap": r.gap, "projected": r.projected, "status": r.status, "days_left": r.days_left,
                    "guardrails": r.guards.iter().map(|g| json!({
                        "label": g.label, "current": g.current, "limit": g.limit, "breached": g.breached,
                    })).collect::<Vec<_>>(),
                    "moved_by": { "releases": r.moves, "changes": r.marks.iter().map(|m| json!({
                        "day": m.day, "kind": m.kind, "text": m.text,
                    })).collect::<Vec<_>>() },
                });
                // Better, too close to call or worse (D-376); none without a
                // value, or a range for one that is not exact.
                v["standing"] = json!(r.standing);
                v["wanted"] = json!(goals::wanted(r.goal.target, r.goal.up, r.share));
                if let Some(range) = r.behind.spread.range() {
                    v["range"] = json!(range);
                }
                if let Some(n) = r.behind.n {
                    v["n"] = json!(n);
                }
                // Its time is over, and the value of its last day is not read yet.
                if r.days_left < 0 && r.goal.releases.is_none() {
                    v["last_value_pending"] = json!(true);
                }
                // The app outcomes behind its KPI (#1077, D-171).
                if !r.app_outcomes.is_empty() {
                    v["app_outcomes"] = json!(r.app_outcomes);
                }
                v
            }).collect::<Vec<_>>(),
            "past_goals": self.past.iter().map(|r| json!({
                "goal": r.goal, "label": r.label, "name": r.name, "value": r.current,
                "range": r.behind.spread.range(), "n": r.behind.n,
                "status": r.status, "standing": r.standing,
            })).collect::<Vec<_>>(),
            "objectives": self.objectives.iter().map(|o| json!({
                "objective": o.objective, "status": o.status,
            })).collect::<Vec<_>>(),
            "suggestions": self.choices.iter().map(|c| json!({
                "kpi": c.kpi, "label": c.label, "name": c.name, "current": c.current,
                "suggested_target": c.suggested, "higher_is_better": c.up, "share": c.share,
                "best": c.best,
            })).collect::<Vec<_>>(),
            "not_available": self.unavailable.iter().map(|(kpi, label, why)| json!({
                "kpi": kpi, "label": label, "why": why,
            })).collect::<Vec<_>>(),
        });
        if let Some(why) = &self.objectives_unread {
            all["objectives_unread"] = json!(why);
        }
        all.serialize(s)
    }
}

/// Every goal with where it stands, its guardrails and what moved it, the
/// objectives, and a suggestion per KPI, with days counted in `tz`.
///
/// # Errors
/// [`Error::Unavailable`] when the board cannot be computed,
/// [`Error::Storage`] when the goals cannot be read. The objectives that
/// cannot be are said in what it returns.
pub async fn evaluate<H: Host>(host: &H, p: &Project, tz: &str) -> Result<Evaluated, Error> {
    let (running, over): (Vec<Goal>, Vec<Goal>) = stored(host.meta(), &p.id)?
        .into_iter()
        .partition(Goal::open);
    let (planned, objectives_unread): (Vec<Objective>, _) =
        match read(host.meta(), &p.id, OBJECTIVES) {
            Ok(all) => (all, None),
            Err(e) => (Vec::new(), Some(e.to_string())),
        };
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
    let outcomes = |kpi: &str| {
        map.as_ref()
            .map(|(m, _)| crate::outcomes::of_kpi(m, kpi))
            .unwrap_or_default()
    };
    let name = |kpi: &str| shown::name(kpi, map.as_ref().map(|(m, _)| m));
    let mut past: Vec<GoalRow> = over
        .into_iter()
        .map(|g| GoalRow {
            app_outcomes: outcomes(&g.kpi),
            name: name(&g.kpi),
            ..ended::past_row(g, today)
        })
        .collect();
    past.sort_by(|a, b| {
        let day = |r: &GoalRow| r.goal.ended.as_ref().map(|e| e.day.clone());
        day(b).cmp(&day(a))
    });
    let rows: Vec<GoalRow> = running
        .into_iter()
        .map(|g| {
            let moves = goals::movers(&b, &g);
            let during: Vec<Change> = marks
                .iter()
                .filter(|m| m.day >= g.created)
                .take(5)
                .cloned()
                .collect();
            let app_outcomes = outcomes(&g.kpi);
            GoalRow {
                name: name(&g.kpi),
                moves,
                marks: during,
                app_outcomes,
                ..goal_row(
                    g,
                    today,
                    &|kpi| goals::kpi_values_with(&b, &w, kpi),
                    &|kpi| goals::behind(&b, &w, kpi),
                )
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
            let mut c = choice(k, current?, &series);
            c.name = name(&c.kpi);
            c.behind = goals::behind(&b, &w, &c.kpi);
            c.best = shown::best(c.up, &series, &goals::release_points(&b, &w, &c.kpi));
            Some(c)
        })
        .collect();
    let choices = shown::in_order(choices, |key| {
        let f = b.home.features.iter().find(|f| f.key == key);
        f.map_or(0, |f| f.uses)
    });
    let objectives = objective_rows(planned, &rows, &past);
    Ok(Evaluated {
        goals_unread: None,
        rows,
        past,
        choices,
        objectives,
        objectives_unread,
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

/// The goals and the objectives as they are stored, without a number: what a
/// form that was refused is shown on when [`evaluate`] fails with `why`.
/// Goals that cannot be read are said in what it returns: the form still
/// comes back with what was typed (#1519).
#[must_use]
pub fn unmeasured(meta: &Meta, project: &str, why: &str) -> Evaluated {
    let today = chrono::Utc::now().date_naive();
    let all = match stored(meta, project) {
        Ok(all) => all,
        // The objectives are made of the goals: without them they would all
        // read as ones without a key result.
        Err(e) => {
            return Evaluated {
                goals_unread: Some(e.to_string()),
                unread: Some(why.to_owned()),
                ..Evaluated::default()
            };
        }
    };
    let (running, over): (Vec<Goal>, Vec<Goal>) = all.into_iter().partition(Goal::open);
    let (planned, objectives_unread) = match read(meta, project, OBJECTIVES) {
        Ok(all) => (all, None),
        Err(e) => (Vec::new(), Some(e.to_string())),
    };
    let none = |g| goal_row(g, today, &|_| (None, Vec::new()), &|_| Behind::default());
    let rows: Vec<GoalRow> = running.into_iter().map(none).collect();
    let past: Vec<GoalRow> = over
        .into_iter()
        .map(|g| ended::past_row(g, today))
        .collect();
    Evaluated {
        objectives: objective_rows(planned, &rows, &past),
        rows,
        past,
        objectives_unread,
        unread: Some(why.to_owned()),
        ..Evaluated::default()
    }
}

/// The value now of a KPI and its series, oldest first.
type Values = (Option<f64>, Vec<(String, f64)>);

/// `g` and its guardrails with what `values` says of their KPIs, and `behind`
/// of what its own is made from: where it stands, without what happened in
/// the period.
fn goal_row(
    g: Goal,
    today: chrono::NaiveDate,
    values: &dyn Fn(&str) -> Values,
    behind: &dyn Fn(&str) -> Behind,
) -> GoalRow {
    let (current, series) = values(&g.kpi);
    let behind = behind(&g.kpi);
    let (st, projected) = goals::status(&g, current, &series, today);
    let (label, _, share) = goals::kpi_info(&g.kpi);
    let days_left = chrono::NaiveDate::parse_from_str(&g.deadline, "%Y-%m-%d")
        .map_or(0, |d| (d - today).num_days());
    let guards = g
        .guardrails
        .iter()
        .map(|gr| {
            let (cur, _) = values(&gr.kpi);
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
    GoalRow {
        status: st.label().to_owned(),
        state: st,
        good: st == Status::Reached,
        bad: st == Status::Missed,
        gap: current.map(|c| g.target - c),
        name: label.clone(),
        label,
        share,
        current,
        standing: goals::standing(current, behind.spread, g.target, g.up),
        behind,
        projected,
        series,
        days_left,
        guards,
        moves: Vec::new(),
        marks: Vec::new(),
        app_outcomes: Vec::new(),
        goal: g,
    }
}

/// A target to suggest on `kpi`, from its value now and its series.
fn choice(kpi: String, current: f64, series: &[(String, f64)]) -> GoalChoice {
    let (label, up, share) = goals::kpi_info(&kpi);
    let (_, suggested) = goals::suggest(current, series, up, share);
    GoalChoice {
        kpi,
        name: label.clone(),
        label,
        up,
        share,
        current,
        behind: Behind::default(),
        best: None,
        suggested,
    }
}

/// The objectives with their key results, among the goals `rows` and those
/// that ended.
fn objective_rows(
    planned: Vec<Objective>,
    rows: &[GoalRow],
    past: &[GoalRow],
) -> Vec<ObjectiveRow> {
    planned
        .into_iter()
        .map(|o| {
            let krs: Vec<&GoalRow> = rows
                .iter()
                .chain(past)
                .filter(|r| o.goals.contains(&r.goal.id))
                .collect();
            let st = goals::objective_status(&krs.iter().map(|r| r.state).collect::<Vec<_>>());
            ObjectiveRow {
                status: st.label().to_owned(),
                good: st == Status::Reached,
                bad: st == Status::Missed,
                results: krs
                    .iter()
                    .map(|r| KeyResult {
                        name: r.name.clone(),
                        share: r.share,
                        up: r.goal.up,
                        current: r.current,
                        target: r.goal.target,
                        behind: r.behind,
                        standing: r.standing,
                        status: r.status.clone(),
                        ended: r.goal.ended.as_ref().map(|e| e.day.clone()),
                    })
                    .collect(),
                objective: o,
            }
        })
        .collect()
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
    checks::target(i.target, c.share)?;
    let today = chrono::Utc::now().date_naive();
    let deadline = checks::deadline(i.releases, i.deadline.as_deref(), &ev.release_days, today)?;
    if existing >= 50 {
        return Err("At most 50 goals per project. Those that ended do not count.".into());
    }
    let guardrails = checks::guardrails(ev, &i.kpi, i.guardrails)?;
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
        owner: owner(&i.owner),
        baseline: c.current,
        created: today.format("%Y-%m-%d").to_string(),
        guardrails,
        releases: i.releases.filter(|n| *n > 0),
        releases_from: None,
        ended: None,
    })
}

/// The owner of a goal, as it is kept.
fn owner(given: &str) -> String {
    given.trim().chars().take(80).collect()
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
    edit(meta, project, GOALS, |all: &mut Vec<Goal>| {
        let running = all.iter().filter(|g| g.open()).count();
        let goal = build_goal(ev, running, goal).map_err(Error::Invalid)?;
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
        // One that ended has its result already.
        let known = open(host.meta(), &p.id)?;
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

#[cfg(test)]
mod tests;
