//! The people and data explorer as commands (#222, #507): a person's
//! profile, the breakdown, acquisition, forms, churn, audience, flows,
//! live and Web Vitals reports, read-only SQL for admins, and the win-back
//! flag made from the quiet users (#269). Moved out of the server as is;
//! the pages, exports and REST answers are adapters over these.

use std::collections::{BTreeSet, HashSet};

use openlens_featuremap::FeatureMap;
use openlens_meta::{Person, Project};
use openlens_query::QueryEngine;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::json;

use super::{Access, Caller, Command, Error, Host};
use crate::churn::Quiet;
use crate::first_success::{FirstSuccess, first_success};
use crate::forms::FormStats;
use crate::keylist::held;
use crate::{
    AcquisitionReport, Audience, BreakdownRow, ChurnReport, EngineError, EventRow, Filters, Flow,
    FlowQuery, Live, PagePeriod, QuietUser, Touch, VitalReport,
};

/// The query the SQL page opens with.
pub const DEFAULT_SQL: &str = "SELECT event, count(*) AS n FROM events\nWHERE date >= current_date - INTERVAL '7 days'\nGROUP BY event ORDER BY n DESC";

async fn project<H: Host>(host: &H, id: &str) -> Result<Project, Error> {
    host.project(id).await.ok_or(Error::NotFound)
}

async fn map<H: Host>(host: &H, project: &str) -> Option<FeatureMap> {
    host.feature_map(project).await.map(|(m, _)| m)
}

fn unavailable(e: EngineError) -> Error {
    Error::Unavailable(e.to_string())
}

/// A project and the filters a report honours.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FilteredInput {
    /// Project id.
    pub project: String,
    /// The board filters, with the time zone to count days in.
    pub filters: Filters,
}

/// The input of `explore.person`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PersonInput {
    /// Project id.
    pub project: String,
    /// The app's user id.
    pub distinct_id: String,
}

/// A person's profile: what is known of them, their roles over time,
/// their recordings and their last 100 events.
pub struct Profile {
    /// As last identified, when they were.
    pub person: Option<Person>,
    /// (role, since), oldest first.
    pub roles: Vec<(String, String)>,
    /// (raw plan, since), oldest first (#712, D-113).
    pub plans: Vec<(String, String)>,
    /// Their session recordings.
    pub replays: Vec<openlens_replay::Summary>,
    /// Their latest events.
    pub events: Vec<EventRow>,
    /// At risk and why, stage, first touch, account health, latest
    /// session and features (#1063); none when it could not be read.
    pub story: Option<crate::person_story::Story>,
    /// Their answers to the mood check, newest first (#1120): only for a
    /// caller who may read what users wrote (an admin, D-116), else empty.
    pub mood: Vec<crate::mood_score::PersonAnswer>,
}

impl Serialize for Profile {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        json!({
            "person": self.person.as_ref().map(|p| json!({
                "distinct_id": p.distinct_id, "role": p.role, "account": p.account,
                "plan": p.plan, "first_seen": p.first_seen, "last_seen": p.last_seen,
                "signed_up": p.signed_up,
            })),
            "roles": self.roles,
            "plans": self.plans,
            "replays": self.replays,
            "events": self.events,
            "story": self.story,
            "mood": self.mood,
        })
        .serialize(s)
    }
}

/// The id of a person and the anonymous ones linked to it by `identify`: a
/// session that began before the sign-in was recorded under one of these,
/// and is theirs. Their own id alone when the links cannot be read.
#[must_use]
pub fn ids_of(meta: &openlens_meta::Meta, project: &str, who: &str) -> Vec<String> {
    let mut ids = meta.aliases_of(project, who).unwrap_or_default();
    ids.push(who.to_owned());
    ids
}

/// `explore.person`: a person's profile.
pub struct GetPerson;

impl Command for GetPerson {
    const NAME: &'static str = "explore.person";
    const ACCESS: Access = Access::Read;
    type Input = PersonInput;
    type Output = Profile;

    async fn run<H: Host>(host: &H, caller: &Caller, input: PersonInput) -> Result<Profile, Error> {
        let p = project(host, &input.project).await?;
        let who = input.distinct_id;
        if who.is_empty() || who.len() > 200 {
            return Err(Error::Invalid("No such person.".into()));
        }
        let with_version = host.feature_map(&p.id).await;
        let map = with_version.as_ref().map(|(m, _)| m);
        let person = host.meta().person(&p.id, &who).ok().flatten();
        let roles = host.meta().role_history(&p.id, &who).unwrap_or_default();
        let plans = host.meta().plan_history(&p.id, &who).unwrap_or_default();
        let replays = openlens_replay::list(
            host.data_dir(),
            &p.id,
            Some(&ids_of(host.meta(), &p.id, &who)),
        )
        .unwrap_or_default();
        let events = crate::person_events(host.query(), &p.id, map, &who, 100)
            .await
            .unwrap_or_default();
        if person.is_none() && events.is_empty() {
            return Err(Error::Invalid(
                "Nobody with this id in the last 90 days.".into(),
            ));
        }
        let story = crate::person_story::build(
            host,
            &p.id,
            with_version.as_ref(),
            crate::person_story::Known {
                who: &who,
                person: person.as_ref(),
                plans: &plans,
                replays: &replays,
                seen: !events.is_empty(),
            },
        )
        .await
        .ok();
        // Their answers to the mood check (#1120): only for who may read
        // what users wrote (an admin, D-116).
        let mood = if caller.detail {
            crate::mood_score::person(host.query(), &p.id, &crate::source(map), &who)
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(Profile {
            person,
            roles,
            plans,
            replays,
            events,
            story,
            mood,
        })
    }
}

/// The input of `explore.breakdown`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BreakdownInput {
    /// Project id.
    pub project: String,
    /// The board filters.
    pub filters: Filters,
    /// `role`, `plan`, `account`, `environment`, `release`, `page` or
    /// `feature`.
    pub by: String,
}

/// `explore.breakdown`: the KPIs per value of a dimension.
pub struct Breakdown;

impl Command for Breakdown {
    const NAME: &'static str = "explore.breakdown";
    const ACCESS: Access = Access::Read;
    type Input = BreakdownInput;
    type Output = Vec<BreakdownRow>;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: BreakdownInput,
    ) -> Result<Vec<BreakdownRow>, Error> {
        let p = project(host, &input.project).await?;
        let map = map(host, &p.id).await;
        crate::breakdown(host.query(), &p.id, map.as_ref(), &input.filters, &input.by)
            .await
            .map_err(unavailable)
    }
}

/// The breakdown as `GET /api/projects/{id}/breakdown` answers it: the
/// rows of `explore.breakdown` by `by`, with their window and role rule.
#[must_use]
pub fn breakdown_report(by: &str, rows: &[BreakdownRow]) -> serde_json::Value {
    json!({
        "by": by,
        "window_days": 30,
        "role_rule": "role at event time: each event keeps the role the user had when it was sent",
        "rows": rows,
    })
}

/// The input of `explore.sql`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SqlInput {
    /// Project id.
    pub project: String,
    /// One read-only statement.
    pub sql: String,
}

/// `explore.sql`: run a read-only query on the project's events (the
/// API's limits).
pub struct Sql;

impl Command for Sql {
    const NAME: &'static str = "explore.sql";
    const ACCESS: Access = Access::Write;
    type Input = SqlInput;
    type Output = openlens_query::QueryResult;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: SqlInput,
    ) -> Result<openlens_query::QueryResult, Error> {
        let p = project(host, &input.project).await?;
        host.query()
            .cold()
            .sql(&p.id, &input.sql)
            .await
            .map_err(|e| Error::Invalid(e.to_string()))
    }
}

/// The input of `explore.acquisition`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AcquisitionInput {
    /// Project id.
    pub project: String,
    /// The board filters.
    pub filters: Filters,
    /// `channel` (default), `source`, `campaign`, `referrer` or `page` (the
    /// first page).
    #[serde(default)]
    pub by: Option<String>,
    /// `first` (default) or `last`.
    #[serde(default)]
    pub touch: Option<String>,
}

/// The acquisition table, with what it is grouped by.
#[derive(Debug, Clone, Serialize)]
pub struct Acquisition {
    /// `channel`, `source`, `campaign`, `referrer` or `page`.
    pub by: &'static str,
    /// Grouped by the last touch rather than the first.
    pub last: bool,
    /// The rows, and the steps of the whole project.
    #[serde(flatten)]
    pub report: AcquisitionReport,
}

/// What an acquisition table is grouped by: `source`, `campaign`, `referrer`
/// or `page` when asked, `channel` otherwise.
#[must_use]
pub fn acquisition_by(by: Option<&str>) -> &'static str {
    ["source", "campaign", "referrer", "page"]
        .into_iter()
        .find(|b| by == Some(*b))
        .unwrap_or("channel")
}

/// `explore.acquisition`: users per channel, source, campaign, referrer
/// or first page (#226), and the steps from a visit to a habit (#1354).
pub struct GetAcquisition;

impl Command for GetAcquisition {
    const NAME: &'static str = "explore.acquisition";
    const ACCESS: Access = Access::Read;
    type Input = AcquisitionInput;
    type Output = Acquisition;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: AcquisitionInput,
    ) -> Result<Acquisition, Error> {
        let p = project(host, &input.project).await?;
        let by = acquisition_by(input.by.as_deref());
        let last = input.touch.as_deref() == Some("last");
        let touch = if last { Touch::Last } else { Touch::First };
        let map = map(host, &p.id).await;
        let report =
            crate::acquisition_report(host.query(), &p.id, map.as_ref(), &input.filters, by, touch)
                .await
                .map_err(unavailable)?;
        Ok(Acquisition { by, last, report })
    }
}

/// The input of `explore.lifecycle`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LifecycleInput {
    /// Project id.
    pub project: String,
    /// The board filters (and their window).
    pub filters: Filters,
    /// `channel`, `role`, `plan` or `release`; none: everyone.
    #[serde(default)]
    pub by: Option<String>,
}

/// `explore.lifecycle`: visitor → account created → activated → paid →
/// retained, the stages with data only (#708, D-111).
pub struct GetLifecycle;

impl Command for GetLifecycle {
    const NAME: &'static str = "explore.lifecycle";
    const ACCESS: Access = Access::Read;
    type Input = LifecycleInput;
    type Output = crate::lifecycle::Lifecycle;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: LifecycleInput,
    ) -> Result<crate::lifecycle::Lifecycle, Error> {
        let p = project(host, &input.project).await?;
        let map = host.feature_map(&p.id).await;
        let by = crate::lifecycle::By::parse(input.by.as_deref());
        crate::lifecycle::lifecycle(
            host.query(),
            &p.id,
            map.as_ref().map(|(m, v)| (m, *v)),
            &input.filters,
            by,
        )
        .await
        .map_err(unavailable)
    }
}

/// `explore.forms`: the forms and where people give up (#232).
pub struct Forms;

impl Command for Forms {
    const NAME: &'static str = "explore.forms";
    const ACCESS: Access = Access::Read;
    type Input = FilteredInput;
    type Output = Vec<FormStats>;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: FilteredInput,
    ) -> Result<Vec<FormStats>, Error> {
        let p = project(host, &input.project).await?;
        let map = map(host, &p.id).await;
        crate::forms::forms(host.query(), &p.id, map.as_ref(), &input.filters)
            .await
            .map_err(unavailable)
    }
}

/// The input of `explore.churn`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChurnInput {
    /// Project id.
    pub project: String,
    /// The board filters; the defaults (UTC days, D-137) when
    /// absent.
    #[serde(default)]
    pub filters: Option<Filters>,
    /// Which users who have not churned to list (all of them, capped, when
    /// absent).
    #[serde(default)]
    pub quiet: Quiet,
}

/// The report of `explore.churn` for its page, which does not wait for the
/// numbers that take long: also whether the caller has to start counting
/// them ([`crate::churn::count_reasons`]).
///
/// # Errors
/// As [`Churn`].
pub async fn churn_at_once<H: Host>(
    host: &H,
    input: ChurnInput,
) -> Result<(ChurnReport, bool), Error> {
    input.quiet.check().map_err(Error::Invalid)?;
    let p = project(host, &input.project).await?;
    let f = input.filters.unwrap_or_default();
    let map = map(host, &p.id).await;
    crate::churn::churn_at_once(host.query(), &p.id, map.as_ref(), &f, input.quiet)
        .await
        .map_err(unavailable)
}

/// The people of `explore.churn` who pass its limits, without the rest of
/// the report.
///
/// # Errors
/// As [`Churn`].
pub async fn quiet_people<H: Host>(host: &H, input: ChurnInput) -> Result<Vec<QuietUser>, Error> {
    input.quiet.check().map_err(Error::Invalid)?;
    let p = project(host, &input.project).await?;
    let f = input.filters.unwrap_or_default();
    let map = map(host, &p.id).await;
    crate::churn::quiet_people(host.query(), &p.id, map.as_ref(), &f, input.quiet)
        .await
        .map_err(unavailable)
}

/// `explore.churn`: who left, what differs from those who stayed, and who is
/// quiet now (#247).
pub struct Churn;

impl Command for Churn {
    const NAME: &'static str = "explore.churn";
    const ACCESS: Access = Access::Read;
    type Input = ChurnInput;
    type Output = ChurnReport;

    async fn run<H: Host>(host: &H, _: &Caller, input: ChurnInput) -> Result<ChurnReport, Error> {
        input.quiet.check().map_err(Error::Invalid)?;
        let p = project(host, &input.project).await?;
        let f = input.filters.unwrap_or_default();
        let map = map(host, &p.id).await;
        crate::churn(host.query(), &p.id, map.as_ref(), &f, input.quiet)
            .await
            .map_err(unavailable)
    }
}

/// A flag made from a list of users (#269): how many of the treated and
/// of the held-out users were active in the last 7 days.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FlagAudience {
    /// Flag key.
    pub flag: String,
    /// Switched on.
    pub enabled: bool,
    /// Listed users who get it.
    pub treated: i64,
    /// Of them, active in the last 7 days.
    pub treated_active: i64,
    /// Listed users held out (control).
    pub held: i64,
    /// Of them, active in the last 7 days.
    pub held_active: i64,
}

/// Count the treated and held-out users of `f`, and those of them in
/// `active`, by the rule that gives them the flag: the users of an
/// always-on account (`accounts`, [`accounts_of`]) are treated, and those
/// the rollout has not reached are in neither group.
#[must_use]
pub fn flag_audience(
    f: &openlens_flags::Flag,
    active: &std::collections::HashSet<String>,
    accounts: &std::collections::HashMap<String, String>,
) -> FlagAudience {
    let (mut t, mut ta, mut h, mut ha) = (0i64, 0i64, 0i64, 0i64);
    for u in &f.users {
        let a = i64::from(active.contains(u));
        let account = accounts.get(u).map(String::as_str);
        if f.reaches(u, account) {
            t += 1;
            ta += a;
        } else if f.held_out(u, account) {
            h += 1;
            ha += a;
        }
    }
    FlagAudience {
        flag: f.key.clone(),
        enabled: f.enabled,
        treated: t,
        treated_active: ta,
        held: h,
        held_active: ha,
    }
}

/// The accounts of the listed users of `f` that only an always-on account
/// can give the flag to: for the others it changes nothing.
fn accounts_of(
    meta: &openlens_meta::Meta,
    project: &str,
    f: &openlens_flags::Flag,
) -> Result<std::collections::HashMap<String, String>, Error> {
    let mut out = std::collections::HashMap::new();
    if f.accounts.is_empty() {
        return Ok(out);
    }
    for u in f.users.iter().filter(|u| !f.reaches(u, None)) {
        let person = meta
            .person(project, u)
            .map_err(|e| Error::Storage(e.to_string()))?;
        if let Some(account) = person.and_then(|p| p.account) {
            out.insert(u.clone(), account);
        }
    }
    Ok(out)
}

/// The input of `explore.flag_audiences`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FlagAudiencesInput {
    /// Project id.
    pub project: String,
    /// Count only the activity under these filters; any activity when
    /// absent.
    #[serde(default)]
    pub filters: Option<Filters>,
}

/// Who of `ids` was active over the last 7 days, under the filters `f` when
/// there are some: in every environment without them, the team included.
/// One read whatever the length of the lists, of the daily tables for the
/// days that are over (AGENTS.md, rule 18).
async fn active_among(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: Option<&Filters>,
    ids: &BTreeSet<&str>,
) -> Result<HashSet<String>, EngineError> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    // The filters' values and the columns they are compared with: the role
    // as the map names it.
    let (mut params, mut only) = (openlens_sqlgen::Params::new(), String::new());
    let (mut only_daily, mut src) = (String::new(), crate::source(None));
    if let Some(f) = f {
        params = f.params()?;
        only.push_str(" AND environment = $env");
        if f.release.is_some() {
            only.push_str(" AND release = $release");
        }
        only_daily.clone_from(&only);
        if f.role.is_some() {
            only.push_str(" AND role = $role");
            src = crate::source(map);
            let role = crate::board_detail::role_of(map);
            only_daily.push_str(&format!(" AND {role} = $role"));
        }
    }
    let q = &q.with_params(&params);
    let now = chrono::Utc::now();
    let since = (now - chrono::Duration::days(7)).date_naive();
    let closed = crate::releases::rolled_days(q, project, now).await?;
    let (closed, open): (Vec<_>, Vec<_>) = since
        .iter_days()
        .take_while(|d| *d <= now.date_naive())
        .partition(|d| closed.contains(d));
    let days = |days: Vec<chrono::NaiveDate>| {
        let days: Vec<String> = days.iter().map(|d| format!("'{d}'")).collect();
        days.join(", ")
    };
    let mut seen = format!(
        "SELECT distinct_id FROM {src} WHERE date IN ({}){only} AND {}",
        days(open),
        held("distinct_id", ids)
    );
    if !closed.is_empty() {
        seen.push_str(&format!(
            " UNION ALL SELECT person AS distinct_id FROM person_day \
             WHERE date IN ({}){only_daily} AND {}",
            days(closed),
            held("person", ids)
        ));
    }
    // In one row: the lists hold more people than a query returns rows.
    let sql = format!(
        "SELECT array_agg(distinct_id) AS ids FROM (SELECT DISTINCT distinct_id FROM ({seen}) s) a"
    );
    let r = q.sql(project, &sql).await?;
    let ids = r.rows.first().and_then(|r| r.get("ids")?.as_array());
    Ok(ids
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().map(str::to_owned))
        .collect())
}

/// `explore.flag_audiences`: the first five flags made from a list of
/// users (the quiet users, #269), with how many were active lately.
///
/// Errors: [`Error::Storage`] or [`Error::Unavailable`] when the flags or
/// the activity cannot be read, which is not nobody active.
pub struct FlagAudiences;

impl Command for FlagAudiences {
    const NAME: &'static str = "explore.flag_audiences";
    const ACCESS: Access = Access::Read;
    type Input = FlagAudiencesInput;
    type Output = Vec<FlagAudience>;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: FlagAudiencesInput,
    ) -> Result<Vec<FlagAudience>, Error> {
        let project = input.project.as_str();
        let flags: Vec<openlens_flags::Flag> = super::flags::read(host.meta(), project)?
            .into_iter()
            .filter(|f| !f.users.is_empty())
            .take(5)
            .collect();
        let f = input.filters.as_ref();
        let map = match f {
            Some(f) if f.role.is_some() => map(host, project).await,
            _ => None,
        };
        let ids = flags.iter().flat_map(|f| &f.users).map(String::as_str);
        let active = active_among(host.query(), project, map.as_ref(), f, &ids.collect())
            .await
            .map_err(unavailable)?;
        flags
            .iter()
            .map(|f| {
                let accounts = accounts_of(host.meta(), project, f)?;
                Ok(flag_audience(f, &active, &accounts))
            })
            .collect()
    }
}

/// The input of `explore.make_audience`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MakeAudienceInput {
    /// Project id.
    pub project: String,
    /// Share of the users kept off as a control group (default 20, at
    /// most 50).
    #[serde(default)]
    pub holdout: Option<u8>,
    /// Which users to list: at least one limit is needed, since OpenLens
    /// has no rule of its own for who is about to leave (D-217).
    #[serde(default)]
    pub quiet: Quiet,
    /// The filters of the list the caller saw; the defaults when absent.
    #[serde(default)]
    pub filters: Option<Filters>,
}

/// `win-back-<day>`, or the next one free that day: a flag made earlier
/// may be on, and is never replaced.
fn free_key(taken: &[String], day: &str) -> String {
    let first = format!("win-back-{day}");
    (2..=taken.len() + 1)
        .map(|n| format!("{first}-{n}"))
        .fold(
            first.clone(),
            |key, next| {
                if taken.contains(&key) { next } else { key }
            },
        )
}

/// The flag made.
#[derive(Debug, Clone, Serialize)]
pub struct MadeFlag {
    /// Its key.
    pub key: String,
    /// What the change history says of it.
    #[serde(skip)]
    pub said: String,
}

/// `explore.make_audience`: a flag, off, listing the quiet users the
/// caller's limits keep, with a control group, for a win-back nudge behind
/// `openlens.isEnabled(key)` (#269).
///
/// Errors: [`Error::Unavailable`] when the churn report cannot be
/// computed, [`Error::Invalid`] when no limit is given or nobody passes them, [`Error::Storage`]
/// when the flag is refused or cannot be stored.
pub struct MakeAudience;

impl Command for MakeAudience {
    const NAME: &'static str = "explore.make_audience";
    const ACCESS: Access = Access::Write;
    type Input = MakeAudienceInput;
    type Output = MadeFlag;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: MakeAudienceInput,
    ) -> Result<MadeFlag, Error> {
        input.quiet.check().map_err(Error::Invalid)?;
        if input.quiet == Quiet::default() {
            return Err(Error::Invalid(
                "Say who to list: idle_days (days without activity), min_drop (active days lost against the window before), or both.".into(),
            ));
        }
        let p = project(host, &input.project).await?;
        let list = ChurnInput {
            project: p.id.clone(),
            filters: input.filters,
            quiet: input.quiet,
        };
        let Ok(quiet) = quiet_people(host, list).await else {
            return Err(Error::Unavailable(
                "The churn report is unavailable.".into(),
            ));
        };
        if quiet.is_empty() {
            return Err(Error::Invalid(
                "No user passes these limits right now.".into(),
            ));
        }
        let taken: Vec<String> = host
            .meta()
            .flags(&p.id)
            .map_err(|e| Error::Storage(e.to_string()))?
            .iter()
            .filter_map(|j| serde_json::from_str::<openlens_flags::Flag>(j).ok())
            .map(|f| f.key)
            .collect();
        let key = free_key(&taken, &chrono::Utc::now().format("%y%m%d").to_string());
        let flag = openlens_flags::Flag {
            key: key.clone(),
            description: format!("Win-back nudge for {} quiet users", quiet.len()),
            enabled: false,
            rollout: 100,
            roles: Vec::new(),
            accounts: Vec::new(),
            variants: Vec::new(),
            rules: Vec::new(),
            users: quiet.into_iter().map(|a| a.distinct_id).collect(),
            holdout: input.holdout.unwrap_or(20).min(50),
        };
        // Never in the place of a flag made meanwhile.
        let none = Some(crate::commands::flags::NO_FLAG);
        let saved = crate::commands::flags::save(host.meta(), &p.id, &flag, none)?;
        Ok(MadeFlag {
            key,
            said: saved.said,
        })
    }
}

/// `explore.vitals`: every Web Vital explained (#408), for agents.
pub struct Vitals;

impl Command for Vitals {
    const NAME: &'static str = "explore.vitals";
    const ACCESS: Access = Access::Admin;
    type Input = FilteredInput;
    type Output = Vec<VitalReport>;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: FilteredInput,
    ) -> Result<Vec<VitalReport>, Error> {
        let p = project(host, &input.project).await?;
        let map = map(host, &p.id).await;
        crate::vitals(host.query(), &p.id, &input.filters, map.as_ref())
            .await
            .map_err(unavailable)
    }
}

/// `explore.audience`: devices, browsers, countries and languages (#225).
pub struct GetAudience;

impl Command for GetAudience {
    const NAME: &'static str = "explore.audience";
    const ACCESS: Access = Access::Read;
    type Input = FilteredInput;
    type Output = Audience;

    async fn run<H: Host>(host: &H, _: &Caller, input: FilteredInput) -> Result<Audience, Error> {
        let p = project(host, &input.project).await?;
        let map = map(host, &p.id).await;
        crate::audience(host.query(), &p.id, map.as_ref(), &input.filters)
            .await
            .map_err(unavailable)
    }
}

/// The input of `explore.flows`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FlowsInput {
    /// Project id.
    pub project: String,
    /// The board filters.
    pub filters: Filters,
    /// Start at the first use of this feature.
    #[serde(default)]
    pub from: Option<String>,
    /// `success`: only sessions that reached a success event.
    #[serde(default)]
    pub to: Option<String>,
    /// Leave `first_success` out, for a page that does not show it.
    #[serde(default)]
    pub flow_only: bool,
}

/// How sessions move between features, and how people get to a first success.
#[derive(Debug, Clone, Serialize)]
pub struct FlowReport {
    /// The steps, the links and the starts of the sessions of the period.
    #[serde(flatten)]
    pub flow: Flow,
    /// The days of the flow, 30 at most: it is read from the events.
    pub period: PagePeriod,
    /// The people who finished a feature for the first time, over 90 days
    /// whatever the period, and what they did just before.
    pub first_success: Option<FirstSuccess>,
    /// Why there is no `first_success`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_success_note: Option<String>,
}

/// The most days a flow reads: more is cut, and `period` says so.
const FLOW_DAYS: i64 = 30;

/// The flow query of `from` (blank: none) and `to` (`success` or not).
#[must_use]
pub fn flow_query(from: Option<&str>, to: Option<&str>) -> FlowQuery {
    FlowQuery {
        from: from.filter(|s| !s.trim().is_empty()).map(str::to_owned),
        to_success: to == Some("success"),
    }
}

/// `explore.flows`: how sessions move between features (#224), and the way
/// to a first success (#1440).
pub struct Flows;

impl Command for Flows {
    const NAME: &'static str = "explore.flows";
    const ACCESS: Access = Access::Read;
    type Input = FlowsInput;
    type Output = FlowReport;

    async fn run<H: Host>(host: &H, _: &Caller, input: FlowsInput) -> Result<FlowReport, Error> {
        let p = project(host, &input.project).await?;
        let fq = flow_query(input.from.as_deref(), input.to.as_deref());
        let map = host.feature_map(&p.id).await;
        let (q, f) = (host.query(), &input.filters);
        let period = f.period(q, &p.id, FLOW_DAYS).await.map_err(unavailable)?;
        let period = period.at_most(FLOW_DAYS);
        // The days of the period: those of UTC with anonymous users.
        let daily = q.daily(&p.id).await.map_err(|e| unavailable(e.into()))?;
        let on_days = f.on_days_of(daily);
        let first = async {
            let (map, version) = map.as_ref().filter(|_| !input.flow_only)?;
            Some(first_success(q, &p.id, (map, *version), f).await)
        };
        let (flow, first) = futures::join!(
            crate::flows(
                q,
                &p.id,
                map.as_ref().map(|(m, _)| m),
                (&on_days, &period),
                &fq
            ),
            first,
        );
        let (first_success, why) = match first {
            Some(Ok(Some(first))) => (Some(first), None),
            Some(Err(_)) => (None, Some("The way to a first success could not be read.")),
            Some(Ok(None)) | None => (None, Some("The feature map declares no success event.")),
        };
        Ok(FlowReport {
            flow: flow.map_err(unavailable)?,
            period,
            first_success,
            first_success_note: why.filter(|_| !input.flow_only).map(str::to_owned),
        })
    }
}

/// `explore.live`: what is happening now (#228).
pub struct GetLive;

impl Command for GetLive {
    const NAME: &'static str = "explore.live";
    const ACCESS: Access = Access::Read;
    type Input = FilteredInput;
    type Output = Live;

    async fn run<H: Host>(host: &H, _: &Caller, input: FilteredInput) -> Result<Live, Error> {
        let p = project(host, &input.project).await?;
        let map = map(host, &p.id).await;
        crate::live(host.query(), &p.id, map.as_ref(), &input.filters)
            .await
            .map_err(unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_flag_of_the_day_does_not_replace_the_first() {
        let mut taken: Vec<String> = Vec::new();
        for want in ["win-back-261228", "win-back-261228-2", "win-back-261228-3"] {
            let key = free_key(&taken, "261228");
            assert_eq!(key, want);
            taken.push(key);
        }
        assert_eq!(free_key(&taken, "261229"), "win-back-261229");
    }

    #[test]
    fn acquisition_groups_by_channel_unless_asked() {
        assert_eq!(acquisition_by(None), "channel");
        assert_eq!(acquisition_by(Some("source")), "source");
        assert_eq!(acquisition_by(Some("referrer")), "referrer");
        assert_eq!(acquisition_by(Some("page")), "page");
        assert_eq!(acquisition_by(Some("nope")), "channel");
    }

    #[test]
    fn flow_query_ignores_a_blank_start() {
        let q = flow_query(Some("  "), Some("success"));
        assert!(q.from.is_none() && q.to_success);
        let q = flow_query(Some("editor"), None);
        assert_eq!(q.from.as_deref(), Some("editor"));
        assert!(!q.to_success);
    }

    #[test]
    fn flag_audience_splits_treated_and_held_out() {
        let f = openlens_flags::Flag {
            key: "win-back".into(),
            description: String::new(),
            enabled: true,
            rollout: 100,
            roles: Vec::new(),
            accounts: Vec::new(),
            variants: Vec::new(),
            rules: Vec::new(),
            users: (0..20).map(|i| format!("u{i}")).collect(),
            holdout: 50,
        };
        let active: std::collections::HashSet<String> = f.users.iter().take(10).cloned().collect();
        let a = flag_audience(&f, &active, &Default::default());
        assert_eq!(a.treated + a.held, 20);
        assert_eq!(a.treated_active + a.held_active, 10);
        let held = f.users.iter().filter(|u| f.held_out(u, None)).count();
        assert_eq!(a.held, i64::try_from(held).unwrap_or_default());
        assert!(a.held > 1, "{a:?}");

        // Everyone of an always-on account gets the flag.
        let f = openlens_flags::Flag {
            accounts: vec!["acme".into()],
            ..f
        };
        let one = f.users.iter().find(|u| f.held_out(u, None)).cloned();
        let accounts: std::collections::HashMap<String, String> =
            one.into_iter().map(|u| (u, "acme".to_owned())).collect();
        let b = flag_audience(&f, &active, &accounts);
        assert_eq!((b.treated, b.held), (a.treated + 1, a.held - 1));

        // One the rollout has not reached is in neither group.
        let f = openlens_flags::Flag { rollout: 0, ..f };
        let c = flag_audience(&f, &active, &accounts);
        assert_eq!((c.treated, c.held), (1, b.held));
    }
}
