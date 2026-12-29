//! What the data allow to say, as reads an agent asks for with its own
//! period and its own accepted error (D-200). OpenLens gives the numbers;
//! the agent concludes.
//!
//! - `evidence.compare` (#1095, D-243): two shares and the range of their
//!   true difference, valid at whatever moment it is read. Written in
//!   [`crate::evidence::compare`].
//! - `evidence.chart` (#1096, D-244): a measure period by period, with the
//!   limits of its normal variation and what the rules asked for cost in
//!   false alarms. Written in [`crate::evidence::chart`].
//! - `evidence.budget` (#1100, D-245): what the traffic can teach about a
//!   change before it ships. Written in [`crate::evidence::budget`].

use chrono::{Datelike, NaiveDate};
use openlens_featuremap::FeatureMap;
use openlens_meta::Project;
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::control_chart::Rules;
use crate::evidence::budget;
use crate::evidence::chart::{self, Series};
use crate::evidence::compare::{Basis, Comparison, Request};
use crate::evidence::{Measure, Scope};
use crate::{EngineError, Filters, anytime};

/// The longest key, release or environment taken, in bytes.
const MAX_TEXT: usize = 200;

/// A text the caller gave, trimmed; none when empty.
fn given(v: Option<&str>) -> Result<Option<&str>, Error> {
    match v.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) if v.len() > MAX_TEXT => Err(Error::Invalid(format!(
            "a name is {MAX_TEXT} bytes at most"
        ))),
        v => Ok(v),
    }
}

/// A day the caller gave.
pub(super) fn day(name: &str, v: Option<&str>) -> Result<Option<NaiveDate>, Error> {
    given(v)?
        .map(|v| {
            NaiveDate::parse_from_str(v, "%Y-%m-%d")
                .ok()
                .filter(|d| (1970..=9999).contains(&d.year()))
                .ok_or_else(|| Error::Invalid(format!("`{name}` is a day, as 2026-12-28")))
        })
        .transpose()
}

/// A number the caller gave between `low` and `high`, else `default`.
pub(super) fn number(
    name: &str,
    v: Option<f64>,
    default: f64,
    low: f64,
    high: f64,
) -> Result<f64, Error> {
    match v {
        None => Ok(default),
        Some(v) if (low..=high).contains(&v) => Ok(v),
        Some(_) => Err(Error::Invalid(format!(
            "`{name}` is between {low} and {high}"
        ))),
    }
}

/// The measure named `v`.
fn measure(v: &str) -> Result<Measure, Error> {
    Measure::of(v.trim()).ok_or_else(|| {
        let keys: Vec<&str> = Measure::ALL.iter().map(|m| m.key()).collect();
        Error::Invalid(format!("`measure` is one of {}", keys.join(", ")))
    })
}

fn failed(e: EngineError) -> Error {
    match e {
        EngineError::InvalidFilter(m) => Error::Invalid(m.to_owned()),
        e @ (EngineError::Query(_) | EngineError::Unread(_)) => Error::Unavailable(e.to_string()),
    }
}

/// What every read here starts from.
struct Open {
    project: Project,
    map: Option<(FeatureMap, i64)>,
    f: Filters,
    feature: Option<String>,
}

impl Open {
    async fn new<H: Host>(
        host: &H,
        caller: &Caller,
        project: &str,
        environment: Option<&str>,
        feature: Option<&str>,
    ) -> Result<Self, Error> {
        let environment = given(environment)?
            .unwrap_or(crate::releases::PRODUCTION)
            .to_owned();
        let feature = given(feature)?;
        let project = host.project(project).await.ok_or(Error::NotFound)?;
        let map = host.feature_map(&project.id).await;
        // A former key counts as the feature renamed from it.
        let feature = match feature {
            None => None,
            Some(k) => Some(
                map.as_ref()
                    .and_then(|(m, _)| {
                        m.features
                            .iter()
                            .find(|x| x.key == k)
                            .or_else(|| {
                                m.features
                                    .iter()
                                    .find(|x| x.renamed_from.iter().any(|old| old == k))
                            })
                            .map(|x| x.key.clone())
                    })
                    .ok_or_else(|| Error::Invalid(format!("no feature `{k}` in the map")))?,
            ),
        };
        let f = Filters {
            environment,
            tz: caller.tz.clone().unwrap_or_else(|| "UTC".to_owned()),
            ..Filters::default()
        };
        Ok(Self {
            project,
            map,
            f,
            feature,
        })
    }

    fn scope<'a, H: Host>(&'a self, host: &'a H, measure: Measure) -> Scope<'a> {
        Scope {
            q: host.query(),
            project: &self.project.id,
            map: self.map.as_ref().map(|(m, _)| m),
            f: &self.f,
            measure,
            feature: self.feature.as_deref(),
        }
    }
}

/// The input of `evidence.compare`. Give `release`, `flag` or neither (two
/// periods).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CompareInput {
    /// Project id.
    pub project: String,
    /// What is compared: a [`Measure`]'s key.
    pub measure: String,
    /// A feature's key: only what happens on it.
    #[serde(default)]
    pub feature: Option<String>,
    /// A release, against the days before it.
    #[serde(default)]
    pub release: Option<String>,
    /// A flag: the sessions with it on against the others.
    #[serde(default)]
    pub flag: Option<String>,
    /// First day of the later side (for a release, its first day).
    #[serde(default)]
    pub from: Option<String>,
    /// Its last day (today).
    #[serde(default)]
    pub to: Option<String>,
    /// First day of the earlier side.
    #[serde(default)]
    pub base_from: Option<String>,
    /// Its last day (the day before the change).
    #[serde(default)]
    pub base_to: Option<String>,
    /// The size of change that matters to the caller, as a share.
    #[serde(default)]
    pub effect: Option<f64>,
    /// The rate of false alarms accepted.
    #[serde(default)]
    pub false_alarm: Option<f64>,
    /// The environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
}

/// `evidence.compare`: a comparison readable at any time (#1095, D-243).
pub struct Compare;

impl Command for Compare {
    const NAME: &'static str = "evidence.compare";
    const ACCESS: Access = Access::Read;
    type Input = CompareInput;
    type Output = Comparison;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: CompareInput,
    ) -> Result<Comparison, Error> {
        let measure = measure(&input.measure)?;
        let basis = match (
            given(input.release.as_deref())?,
            given(input.flag.as_deref())?,
        ) {
            (Some(_), Some(_)) => {
                return Err(Error::Invalid(
                    "give a release or a flag, not both".to_owned(),
                ));
            }
            (Some(r), None) => Basis::Release(r.to_owned()),
            (None, Some(f)) => Basis::Flag(f.to_owned()),
            (None, None) => Basis::Periods,
        };
        let request = Request {
            basis,
            from: day("from", input.from.as_deref())?,
            to: day("to", input.to.as_deref())?,
            base_from: day("base_from", input.base_from.as_deref())?,
            base_to: day("base_to", input.base_to.as_deref())?,
            effect: number("effect", input.effect, anytime::DEFAULT_EFFECT, 0.001, 1.0)?,
            false_alarm: number(
                "false_alarm",
                input.false_alarm,
                anytime::DEFAULT_FALSE_ALARM,
                0.001,
                0.5,
            )?,
        };
        let open = Open::new(
            host,
            caller,
            &input.project,
            input.environment.as_deref(),
            input.feature.as_deref(),
        )
        .await?;
        crate::evidence::compare::read(&open.scope(host, measure), &request)
            .await
            .map_err(failed)
    }
}

/// The input of `evidence.chart`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChartInput {
    /// Project id.
    pub project: String,
    /// What is charted: a [`Measure`]'s key, or `active_users`.
    pub measure: String,
    /// A feature's key: only what happens on it.
    #[serde(default)]
    pub feature: Option<String>,
    /// Days in a period (the app's rhythm's when absent, #1098).
    #[serde(default)]
    pub period_days: Option<i64>,
    /// First day watched; the baseline is the periods before it.
    #[serde(default)]
    pub from: Option<String>,
    /// Last day read (yesterday).
    #[serde(default)]
    pub to: Option<String>,
    /// Periods of the baseline.
    #[serde(default)]
    pub baseline: Option<i64>,
    /// The distance of the limits, in standard deviations.
    #[serde(default)]
    pub sigmas: Option<f64>,
    /// Points in a row on one side of the centre (0: not looked for).
    #[serde(default)]
    pub run: Option<i64>,
    /// Points in a row rising, or falling (0: not looked for).
    #[serde(default)]
    pub trend: Option<i64>,
    /// The environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
}

/// A rule's number of points: 0, or 2 to 30.
fn in_a_row(name: &str, v: Option<i64>, default: usize) -> Result<usize, Error> {
    match v {
        None => Ok(default),
        Some(v) => usize::try_from(v)
            .ok()
            .filter(|v| *v == 0 || (2..=30).contains(v))
            .ok_or_else(|| Error::Invalid(format!("`{name}` is 0 (not looked for), or 2 to 30"))),
    }
}

/// `evidence.chart`: a control chart (#1096, D-244).
pub struct Chart;

impl Command for Chart {
    const NAME: &'static str = "evidence.chart";
    const ACCESS: Access = Access::Read;
    type Input = ChartInput;
    type Output = chart::Chart;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: ChartInput,
    ) -> Result<chart::Chart, Error> {
        let series = Series::of(input.measure.trim());
        // The measure of a scope that reads no share is not used.
        let (series, of) = match series {
            Some(s @ Series::Share(m)) => (s, m),
            Some(s @ Series::ActiveUsers) => (s, Measure::Errors),
            None => {
                return Err(Error::Invalid(format!(
                    "{}, or {}",
                    measure(&input.measure)
                        .err()
                        .map(|e| e.to_string())
                        .unwrap_or_default(),
                    Series::ACTIVE_USERS
                )));
            }
        };
        let usual = Rules::default();
        let rules = Rules {
            sigmas: number("sigmas", input.sigmas, usual.sigmas, 1.0, 6.0)?,
            run: in_a_row("run", input.run, usual.run)?,
            trend: in_a_row("trend", input.trend, usual.trend)?,
        };
        let (from, to) = (
            day("from", input.from.as_deref())?,
            day("to", input.to.as_deref())?,
        );
        let open = Open::new(
            host,
            caller,
            &input.project,
            input.environment.as_deref(),
            input.feature.as_deref(),
        )
        .await?;
        let period_days = match input.period_days {
            Some(n) => n,
            // The period that fits the app's rhythm (#1098, D-226), kept
            // short enough for a baseline within the events kept.
            None => {
                let map = open.map.as_ref().map(|(m, v)| (m, *v));
                crate::rhythm::read(host.query(), &open.project.id, map, &open.f, false)
                    .await
                    .map_err(failed)?
                    .windows
                    .period_days
                    .min(chart::MAX_PERIOD_DAYS)
            }
        };
        let request = chart::Request {
            series,
            period_days,
            from,
            to,
            baseline: input.baseline,
            rules,
        };
        chart::read(&open.scope(host, of), &request)
            .await
            .map_err(failed)
    }
}

/// The input of `evidence.budget`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BudgetInput {
    /// Project id.
    pub project: String,
    /// The measure the change should move: a [`Measure`]'s key.
    pub measure: String,
    /// A feature's key: the change touches those who reach it.
    #[serde(default)]
    pub feature: Option<String>,
    /// The size of change expected, as a share.
    #[serde(default)]
    pub effect: Option<f64>,
    /// The days the caller has.
    #[serde(default)]
    pub days: Option<i64>,
    /// The rate of false alarms accepted.
    #[serde(default)]
    pub false_alarm: Option<f64>,
    /// The chance to see a real change of that size.
    #[serde(default)]
    pub power: Option<f64>,
    /// The share of people who would get the flag.
    #[serde(default)]
    pub rollout: Option<f64>,
    /// The environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
}

/// `evidence.budget`: what the traffic can teach (#1100, D-245).
pub struct Budget;

impl Command for Budget {
    const NAME: &'static str = "evidence.budget";
    const ACCESS: Access = Access::Read;
    type Input = BudgetInput;
    type Output = budget::Budget;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: BudgetInput,
    ) -> Result<budget::Budget, Error> {
        let measure = measure(&input.measure)?;
        let days = input.days.unwrap_or(budget::DEFAULT_DAYS);
        if !(1..=budget::HORIZON).contains(&days) {
            return Err(Error::Invalid(format!(
                "`days` is between 1 and {}",
                budget::HORIZON
            )));
        }
        let usual = anytime::DEFAULT_FALSE_ALARM;
        let request = budget::Request {
            effect: number("effect", input.effect, anytime::DEFAULT_EFFECT, 0.001, 1.0)?,
            days,
            false_alarm: number("false_alarm", input.false_alarm, usual, 0.001, 0.5)?,
            power: number("power", input.power, budget::DEFAULT_POWER, 0.5, 0.99)?,
            rollout: number("rollout", input.rollout, 0.5, 0.01, 0.99)?,
        };
        let open = Open::new(
            host,
            caller,
            &input.project,
            input.environment.as_deref(),
            input.feature.as_deref(),
        )
        .await?;
        budget::read(&open.scope(host, measure), &request)
            .await
            .map_err(failed)
    }
}
