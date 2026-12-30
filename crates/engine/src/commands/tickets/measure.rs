//! `tickets.measure` (#1146, D-211): what a ticket's metric did, whenever
//! someone asks and over the days they choose: before and after the
//! release, on its flag, and period by period, each with its range and its
//! samples. It judges nothing: whoever reads it concludes with a finding.

use chrono::{Duration, NaiveDate, Utc};
use openlens_meta::{Meta, Project};
use serde::{Deserialize, Serialize};

use super::plan::share_of;
use super::{Concluded, Ticket, load, project};
use crate::commands::evidence::{self, Chart, ChartInput, Compare, CompareInput};
use crate::commands::{Access, Caller, Command, Error, Host, subscriptions};
use crate::control_chart::{Kind, Rules, Sample, fit};
use crate::evidence::chart::{self, BASELINE};
use crate::evidence::compare::Comparison;
use crate::findings::Number;
use crate::{Filters, anytime, goals};

/// The input of `tickets.measure`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MeasureInput {
    /// Project id.
    pub project: String,
    /// The ticket, by the `fp` that `tickets.list` gives.
    pub ticket: String,
    /// First day after the change (the day of the release that shipped it
    /// when absent).
    #[serde(default)]
    pub from: Option<String>,
    /// The last day read (today).
    #[serde(default)]
    pub to: Option<String>,
    /// First day compared with (28 days before `base_to`).
    #[serde(default)]
    pub base_from: Option<String>,
    /// Last day compared with (the day before `from`).
    #[serde(default)]
    pub base_to: Option<String>,
    /// Days in a period of the chart: 1 for a daily series (7 when absent).
    #[serde(default)]
    pub period_days: Option<i64>,
    /// The size of change that matters to the caller, as a share.
    #[serde(default)]
    pub effect: Option<f64>,
    /// The rate of false alarms accepted.
    #[serde(default)]
    pub false_alarm: Option<f64>,
}

/// One week of a metric that is no share.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Week {
    /// Its Monday.
    pub from: NaiveDate,
    /// The metric.
    pub value: f64,
    /// `before` the change, `during` (the week that holds it) or `after`.
    pub side: &'static str,
    /// After the change and outside the normal variation of the weeks
    /// before.
    pub outside: bool,
}

/// A metric that is no share, week by week: whole weeks only.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Weeks {
    /// The weeks, oldest first.
    pub points: Vec<Week>,
    /// The mean of the weeks before (the last 12).
    pub centre: Option<f64>,
    /// The lower limit of their normal variation, three standard
    /// deviations away.
    pub low: Option<f64>,
    /// The upper limit.
    pub high: Option<f64>,
    /// Why there are no limits.
    pub why: Option<&'static str>,
}

/// What a ticket's metric did.
#[derive(Debug, Clone, Default, Serialize)]
pub struct TicketMeasure {
    /// The ticket's `fp`.
    pub ticket: String,
    /// Its title.
    pub title: String,
    /// The metric's key; none for a ticket without one.
    pub metric: Option<String>,
    /// The metric in words.
    pub label: Option<String>,
    /// Whether higher is better.
    pub higher_is_better: bool,
    /// The metric when the ticket was drafted.
    pub baseline: Option<f64>,
    /// The sample behind it.
    pub baseline_n: i64,
    /// What the change aims for.
    pub target: Option<f64>,
    /// The flag it ships behind.
    pub flag: Option<String>,
    /// The release that shipped it.
    pub release: Option<String>,
    /// First day after the change: the caller's, else the release's.
    pub from: Option<NaiveDate>,
    /// The days since `from` against the days before it.
    pub before_after: Option<Comparison>,
    /// The sessions with the flag on against the others since `from`.
    pub with_flag: Option<Comparison>,
    /// The metric per period, with the limits of its normal variation
    /// before the change.
    pub chart: Option<chart::Chart>,
    /// The same for a metric that is no share, by week.
    pub weeks: Option<Weeks>,
    /// What could not be measured, with why.
    pub missing: Vec<String>,
    /// What the numbers leave out.
    pub notes: Vec<String>,
    /// What the finding on it says, with its reason (an author's text).
    pub outcome: Option<(String, String)>,
    /// Who said so, and when.
    pub concluded: Option<Concluded>,
}

/// The ticket `fp`, the latest recorded.
fn find(meta: &Meta, project: &str, fp: &str) -> Result<Ticket, Error> {
    load(meta, project)
        .into_iter()
        .rfind(|t| t.fp == fp.trim())
        .ok_or_else(|| {
            Error::Invalid("No such ticket: `tickets` lists them with their `fp`.".into())
        })
}

/// The release that shipped `t` and its first day.
pub(super) fn shipped(t: &Ticket) -> (Option<String>, Option<NaiveDate>) {
    let Some(s) = t.shipped_in.as_deref() else {
        return (None, None);
    };
    let (release, day) = s.split_once('|').unwrap_or((s, ""));
    let day = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok();
    (Some(release.to_owned()), day)
}

/// `caller` counting in UTC, like the day kept with a release: that day in
/// another zone would put hours of one side of the change on the other.
fn in_utc(caller: &Caller) -> Caller {
    Caller {
        tz: None,
        ..caller.clone()
    }
}

/// A read that may have nothing to say: what it refuses goes to `missing`.
fn part<T>(r: Result<T, Error>, what: &str, missing: &mut Vec<String>) -> Result<Option<T>, Error> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(Error::Invalid(why)) => {
            missing.push(format!("{what}: {why}"));
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// The whole weeks of `series` (Monday, value) around the change of `from`,
/// with the limits the weeks before it give (pure).
pub(super) fn weeks(series: &[(String, f64)], from: Option<NaiveDate>, to: NaiveDate) -> Weeks {
    let week = Duration::days(6);
    let mut points: Vec<Week> = series
        .iter()
        .filter(|(_, v)| v.is_finite())
        .filter_map(|(d, value)| {
            let monday = NaiveDate::parse_from_str(d.get(..10)?, "%Y-%m-%d").ok()?;
            let side = match from {
                Some(f) if monday >= f => "after",
                Some(f) if monday + week >= f => "during",
                _ => "before",
            };
            (monday + week <= to).then_some(Week {
                from: monday,
                value: *value,
                side,
                outside: false,
            })
        })
        .collect();
    points.sort_by_key(|w| w.from);
    let before: Vec<Sample> = points
        .iter()
        .filter(|w| w.side == "before")
        .map(|w| Sample {
            value: w.value,
            n: 1.0,
        })
        .collect();
    let kept = usize::try_from(BASELINE).unwrap_or(usize::MAX);
    let before = before
        .get(before.len().saturating_sub(kept)..)
        .unwrap_or(&[]);
    let Some(learnt) = fit(Kind::Individuals, before) else {
        return Weeks {
            why: Some(if before.len() < crate::control_chart::MIN_BASELINE {
                "fewer than 4 whole weeks before the change"
            } else {
                "nothing varied in the weeks before, so they have no normal variation"
            }),
            points,
            ..Weeks::default()
        };
    };
    let any = Sample { value: 0.0, n: 1.0 };
    let (low, high) = learnt.limits(&any, Rules::default().sigmas);
    for w in points.iter_mut().filter(|w| w.side == "after") {
        w.outside = w.value < low || w.value > high;
    }
    Weeks {
        points,
        centre: Some(learnt.centre),
        low: Some(low),
        high: Some(high),
        why: None,
    }
}

/// `tickets.measure`: the ticket's metric before and after, on the days
/// the caller chooses. An unknown ticket or a malformed day is
/// [`Error::Invalid`]; what cannot be measured yet is in `missing`.
pub struct Measure;

impl Command for Measure {
    const NAME: &'static str = "tickets.measure";
    const ACCESS: Access = Access::Read;
    type Input = MeasureInput;
    type Output = TicketMeasure;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: MeasureInput,
    ) -> Result<TicketMeasure, Error> {
        let from = evidence::day("from", input.from.as_deref())?;
        let to = evidence::day("to", input.to.as_deref())?;
        evidence::day("base_from", input.base_from.as_deref())?;
        evidence::day("base_to", input.base_to.as_deref())?;
        evidence::number("effect", input.effect, anytime::DEFAULT_EFFECT, 0.001, 1.0)?;
        evidence::number(
            "false_alarm",
            input.false_alarm,
            anytime::DEFAULT_FALSE_ALARM,
            0.001,
            0.5,
        )?;
        let p = project(host, &input.project).await?;
        let t = find(host.meta(), &p.id, &input.ticket)?;
        let (release, day) = shipped(&t);
        let utc = in_utc(caller);
        let own_zone = caller.tz.as_deref().is_some_and(|z| z != "UTC");
        let (caller, shifted) = match from {
            Some(_) => (caller, false),
            None => (&utc, own_zone && day.is_some()),
        };
        let from = from.or(day);
        let mut out = TicketMeasure {
            ticket: t.fp.clone(),
            title: t.title.clone(),
            metric: t.metric.clone(),
            label: t.metric.as_deref().map(|m| goals::kpi_info(m).0),
            higher_is_better: t.up,
            baseline: t.baseline,
            baseline_n: t.baseline_n,
            target: t.target,
            flag: t.flag.clone(),
            release,
            from,
            outcome: t.outcome.clone(),
            concluded: t.concluded.clone(),
            ..TicketMeasure::default()
        };
        let Some(metric) = t.metric.as_deref() else {
            out.missing.push("this ticket has no metric".into());
            return Ok(out);
        };
        let Some(first) = from else {
            out.missing.push(
                "no release has shipped it yet: give `from`, the first day of the change".into(),
            );
            return Ok(out);
        };
        if shifted {
            out.notes.push(
                "The days are UTC days, like the day of the release: give `from` to count them in \
                 your own time zone."
                    .into(),
            );
        }
        let Some((measure, feature)) = share_of(metric) else {
            let f = Filters {
                tz: caller.tz.clone().unwrap_or_else(|| "UTC".to_owned()),
                ..Filters::default()
            };
            let map = host.feature_map(&p.id).await;
            let m = map.as_ref().map(|(m, _)| m);
            let read = subscriptions::weekly(host, &p.id, m, &f).await;
            let series = read
                .as_ref()
                .map(|w| goals::weekly_series(w, metric))
                .unwrap_or_default();
            if let Err(e) = &read {
                out.missing
                    .push(format!("the weeks could not be read now: {e}"));
            } else if series.is_empty() {
                out.missing
                    .push("this metric has no weekly series: read `kpi_report`".into());
            } else {
                let yesterday = Utc::now().date_naive() - Duration::days(1);
                let last = to.map_or(yesterday, |d| d.min(yesterday));
                out.weeks = Some(weeks(&series, Some(first), last));
            }
            out.notes.push(
                "This metric is no share: it is read by whole weeks, and only a flag or a share \
                 gets a comparison."
                    .into(),
            );
            return Ok(out);
        };
        let ask = |flag: Option<String>| CompareInput {
            project: p.id.clone(),
            measure: measure.key().to_owned(),
            feature: feature.map(str::to_owned),
            from: Some(first.to_string()),
            to: input.to.clone(),
            base_from: input.base_from.clone().filter(|_| flag.is_none()),
            base_to: input.base_to.clone().filter(|_| flag.is_none()),
            effect: input.effect,
            false_alarm: input.false_alarm,
            flag,
            ..CompareInput::default()
        };
        let charted = ChartInput {
            project: p.id.clone(),
            measure: measure.key().to_owned(),
            feature: feature.map(str::to_owned),
            period_days: Some(input.period_days.unwrap_or(7)),
            from: Some(first.to_string()),
            to: input.to.clone(),
            ..ChartInput::default()
        };
        let flagged = async {
            match &t.flag {
                Some(f) => Some(Compare::run(host, caller, ask(Some(f.clone()))).await),
                None => None,
            }
        };
        let (before_after, with_flag, chart) = futures::join!(
            Box::pin(Compare::run(host, caller, ask(None))),
            Box::pin(flagged),
            Box::pin(Chart::run(host, caller, charted)),
        );
        out.before_after = part(before_after, "before and after", &mut out.missing)?;
        if let Some(r) = with_flag {
            out.with_flag = part(r, "with the flag", &mut out.missing)?;
        }
        out.chart = part(chart, "chart", &mut out.missing)?;
        // A retirement (#1082, D-176): say what the comparison leaves out.
        if let Some(gone) = t.flag.as_deref().and_then(crate::subtraction::retired_by) {
            out.notes.push(format!(
                "`{gone}` is hidden with the flag and left out of task completion on both sides. \
                 Retention and feedback are not measured: read what users say too. No clear \
                 change does not prove that removing it is safe."
            ));
        }
        Ok(out)
    }
}

/// A comparison as a number a finding keeps, with the days of each side.
fn number(read: &str, flag: Option<&str>, c: &Comparison) -> Option<Number> {
    let label = match flag {
        Some(f) => format!("{}, with `{f}` against without", c.label),
        None => c.label.to_owned(),
    };
    let days = |s: &crate::evidence::compare::Side| format!("{} to {}", s.days.from, s.days.to);
    Some(Number {
        before: c.before.rate,
        n: Some(c.after.of),
        n_before: Some(c.before.of),
        share: true,
        days: Some(days(&c.after)),
        days_before: Some(days(&c.before)),
        ..Number::of(read, label, c.after.rate?)
    })
}

/// The numbers a finding on the ticket `fp` keeps (#1144): its comparisons
/// since the release that shipped it, else the metric when it was drafted
/// and now; none for a ticket without a metric. In UTC, like the release's
/// day.
pub(in crate::commands) async fn numbers<H: Host>(
    host: &H,
    caller: &Caller,
    p: &Project,
    fp: &str,
    read: &str,
) -> Result<Vec<Number>, Error> {
    let t = find(host.meta(), &p.id, fp)?;
    let Some(metric) = t.metric.as_deref() else {
        return Ok(Vec::new());
    };
    if let (Some((measure, feature)), Some(day)) = (share_of(metric), shipped(&t).1) {
        let utc = in_utc(caller);
        let mut out = Vec::new();
        let flags = t.flag.as_deref().map(Some).into_iter().chain([None]);
        for flag in flags {
            let input = CompareInput {
                project: p.id.clone(),
                measure: measure.key().to_owned(),
                feature: feature.map(str::to_owned),
                flag: flag.map(str::to_owned),
                from: Some(day.to_string()),
                ..CompareInput::default()
            };
            match Box::pin(Compare::run(host, &utc, input)).await {
                Ok(c) => out.extend(number(read, flag, &c)),
                // Not comparable (nothing before it, a feature gone): the
                // metric now is still a number.
                Err(Error::Invalid(_)) => {}
                Err(e) => return Err(e),
            }
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }
    let f = Filters::default();
    let map = host.feature_map(&p.id).await;
    let m = map.as_ref().map(|(m, _)| m);
    let b = host
        .full_board(&p.id, &f, map.as_ref().map(|(m, v)| (m, *v)))
        .await
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    let w = goals::weekly(host.query(), &p.id, m, &f)
        .await
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    let w = subscriptions::with_recurring(host, &p.id, m, &f, w);
    let (label, _, share) = goals::kpi_info(metric);
    let Some(now) = goals::kpi_values_with(&b, &w, metric).0 else {
        return Ok(Vec::new());
    };
    Ok(vec![Number {
        before: t.baseline,
        n: Some(crate::not_great::answers(&w.not_great, metric).unwrap_or(b.sessions.count)),
        n_before: Some(t.baseline_n),
        share,
        ..Number::of(read, label, now)
    }])
}
