//! The numbers of a finding (#1144, D-209): OpenLens reads them itself,
//! when the finding is written, from the reads its author names. An author
//! sends no figure, so a finding cannot quote one OpenLens never gave.

use openlens_meta::Project;
use serde_json::Value;

use super::Subject;
use crate::commands::{Caller, Command, Error, Host};
use crate::feature_health::MeasuresOut;
use crate::findings::{Kind, MAX_NUMBERS, MAX_READS, MAX_SUBJECT, Number};
use crate::goals::{self, Weekly};
use crate::{Filters, FullBoard};

/// The reads a finding may name, for the messages.
pub const READS: &str = "kpis, kpi:<key>, release_report, ticket, feature_health, \
     feature_health:<key>, account, error:<fingerprint> or goal:<id>";

/// One read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Read {
    /// The KPIs of the last 7 days.
    Kpis,
    /// One KPI, against the week before when it has a weekly series.
    Kpi(String),
    /// The comparison of the release the finding is about.
    Release,
    /// The metric of the ticket the finding is about, since the release
    /// that shipped it.
    Ticket,
    /// The measures of a feature (the finding's own when none is named).
    Feature(Option<String>),
    /// The numbers of the account the finding is about.
    Account,
    /// An error group.
    ErrorGroup(String),
    /// A goal.
    Goal(String),
}

impl Read {
    /// As its author names it.
    fn name(&self) -> String {
        match self {
            Self::Kpis => "kpis".into(),
            Self::Kpi(k) => format!("kpi:{k}"),
            Self::Release => "release_report".into(),
            Self::Ticket => "ticket".into(),
            Self::Feature(None) => "feature_health".into(),
            Self::Feature(Some(k)) => format!("feature_health:{k}"),
            Self::Account => "account".into(),
            Self::ErrorGroup(f) => format!("error:{f}"),
            Self::Goal(g) => format!("goal:{g}"),
        }
    }

    /// The read named `s`, for a finding on `kind`.
    fn parse(s: &str, kind: Kind) -> Result<Self, String> {
        if s.len() > 2 * MAX_SUBJECT {
            return Err("A read's name is too long.".into());
        }
        let only = |k: Kind, r: Self| {
            if kind == k {
                Ok(r)
            } else {
                Err(format!("`{s}` is read for a finding about {} only.", k.a()))
            }
        };
        let of = |v: &str| Some(v.trim().to_owned()).filter(|v| !v.is_empty());
        let named = match s.split_once(':') {
            Some(("kpi", k)) => of(k).map(Self::Kpi),
            Some(("feature_health", k)) => of(k).map(|k| Self::Feature(Some(k))),
            Some(("error", f)) => of(f).map(Self::ErrorGroup),
            Some(("goal", g)) => of(g).map(Self::Goal),
            _ => None,
        };
        if let Some(r) = named {
            return Ok(r);
        }
        match s {
            "kpis" => Ok(Self::Kpis),
            "release_report" => only(Kind::Release, Self::Release),
            "ticket" => only(Kind::Ticket, Self::Ticket),
            "feature_health" => only(Kind::Feature, Self::Feature(None)),
            "account" => only(Kind::Account, Self::Account),
            _ => Err(format!("Unknown read `{s}`: a read is {READS}.")),
        }
    }
}

/// The reads named, once each; without any, the one that says the most
/// about the subject.
pub(super) fn parse(names: &[String], kind: Kind) -> Result<Vec<Read>, Error> {
    if names.len() > MAX_READS {
        return Err(Error::Invalid(format!(
            "Name {MAX_READS} reads at most: {READS}."
        )));
    }
    let mut out: Vec<Read> = Vec::new();
    for n in names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
        let r = Read::parse(n, kind).map_err(Error::Invalid)?;
        if !out.contains(&r) {
            out.push(r);
        }
    }
    if out.is_empty() {
        out.push(match kind {
            Kind::Release => Read::Release,
            Kind::Ticket => Read::Ticket,
            Kind::Feature => Read::Feature(None),
            Kind::Account => Read::Account,
            Kind::App => Read::Kpis,
        });
    }
    Ok(out)
}

fn unavailable(e: impl std::fmt::Display) -> Error {
    Error::Unavailable(format!(
        "The numbers could not be read, nothing was kept: {e}"
    ))
}

/// The board and the weekly series, read once for every KPI asked.
async fn kpis<H: Host>(host: &H, p: &Project, f: &Filters) -> Result<(FullBoard, Weekly), Error> {
    let map = host.feature_map(&p.id).await;
    let b = host
        .full_board(&p.id, f, map.as_ref().map(|(m, v)| (m, *v)))
        .await
        .map_err(unavailable)?;
    let w = goals::weekly(host.query(), &p.id, map.as_ref().map(|(m, _)| m), f)
        .await
        .map_err(unavailable)?;
    let m = map.as_ref().map(|(m, _)| m);
    let w = crate::commands::subscriptions::with_recurring(host, &p.id, m, f, w);
    Ok((b, w))
}

/// A KPI now, with its sample when the board knows it; with `trend`, the
/// week before too.
fn kpi(b: &FullBoard, w: &Weekly, key: &str, read: &str, trend: bool) -> Option<Number> {
    let value = goals::kpi_values_with(b, w, key).0?;
    let (label, _, share) = goals::kpi_info(key);
    let vital = |name: &str| b.vitals.iter().find(|v| v.name == name).map(|v| v.samples);
    let n = crate::not_great::answers(&w.not_great, key).or(match key {
        "error_rate" | "bounce_rate" | "avg_secs" => Some(b.sessions.count),
        "task_completion" => Some(b.sessions.value.started),
        "lcp_p75" => vital("LCP"),
        "inp_p75" => vital("INP"),
        "cls_p75" => vital("CLS"),
        "churn" => b.churn.as_ref().map(|c| c.active_at_start),
        "performance" => Some(w.home.performance.visits),
        _ => None,
    });
    let series = goals::weekly_series(w, key);
    let before = series
        .len()
        .checked_sub(2)
        .filter(|_| trend)
        .and_then(|i| series.get(i))
        .map(|(_, v)| *v);
    Some(Number {
        n,
        before,
        share,
        ..Number::of(read, label, value)
    })
}

/// The numbers of a JSON object, each named by its path (`errors.sessions`
/// reads *errors sessions*). Lists are left out: their entries can name a
/// page or an element, and a finding keeps numbers only.
pub(super) fn leaves(read: &str, path: &str, v: &Value, out: &mut Vec<Number>) {
    match v {
        Value::Number(n) => {
            if let Some(x) = n.as_f64() {
                out.push(Number {
                    share: path.ends_with("share") || path.ends_with("retention"),
                    ..Number::of(read, path.replace('_', " "), x)
                });
            }
        }
        Value::Object(m) => {
            for (k, x) in m {
                let at = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path} {k}")
                };
                leaves(read, &at, x, out);
            }
        }
        _ => {}
    }
}

/// Whether a check holds a value: an error group is counted, and a changed
/// feature without a rate has only a note.
fn valued(c: &crate::verdict::Check) -> bool {
    c.kind != "errors" && (c.kind != "feature" || c.n.is_some())
}

/// The comparison of a release, as numbers.
pub(super) fn of_release(read: &str, r: &crate::verdict::Report) -> Vec<Number> {
    let before = r.previous.as_ref();
    let mut out = vec![
        Number {
            before: before.map(|p| p.sessions as f64),
            ..Number::of(read, "Sessions", r.current.sessions as f64)
        },
        Number {
            before: before.map(|p| p.users as f64),
            ..Number::of(read, "Users", r.current.users as f64)
        },
    ];
    out.extend(r.checks.iter().filter(|c| valued(c)).map(|c| Number {
        before: c.previous,
        n: c.n,
        n_before: c.n_previous,
        share: c.share,
        ..Number::of(read, c.label.clone(), c.current)
    }));
    out.push(Number::of(
        read,
        "New error groups",
        r.current.new_errors.len() as f64,
    ));
    out
}

/// The measures of a feature: first those people act on, each with the days
/// before and its sample, then the others.
pub(super) fn of_feature(read: &str, m: &MeasuresOut) -> Result<Vec<Number>, Error> {
    let part = |label: &str, now: (i64, i64), before: (i64, i64)| {
        let share = |(some, all): (i64, i64)| (all > 0).then(|| some.min(all) as f64 / all as f64);
        Some(Number {
            before: share(before),
            n: Some(now.1),
            n_before: Some(before.1),
            share: true,
            ..Number::of(read, label, share(now)?)
        })
    };
    let (u, e) = (&m.use_, &m.errors);
    let used = u.share.map(|value| Number {
        before: u.prev_share,
        n: Some(u.active),
        n_before: Some(u.prev_active),
        share: true,
        ..Number::of(read, "Active people who use it", value)
    });
    let finished = m.completion.as_ref().and_then(|c| {
        part(
            "Sessions that finish it",
            (c.completed, c.sessions),
            (c.prev_completed, c.prev_sessions),
        )
    });
    let failed = part(
        "Its sessions with an error",
        (e.with_errors, e.sessions),
        (e.prev_with_errors, e.prev_sessions),
    );
    let people = Number {
        before: Some(u.prev_users as f64),
        ..Number::of(read, "People who use it", u.users as f64)
    };
    let mut out: Vec<Number> = [used, finished, failed, Some(people)]
        .into_iter()
        .flatten()
        .collect();
    let mut rest = serde_json::to_value(m).map_err(unavailable)?;
    if let Some(all) = rest.as_object_mut() {
        for said in ["use", "completion", "errors"] {
            all.remove(said);
        }
    }
    leaves(read, "", &rest, &mut out);
    Ok(out)
}

/// Every number the reads give, and how many were left out.
pub(super) async fn numbers<H: Host>(
    host: &H,
    caller: &Caller,
    p: &Project,
    about: &Subject,
    reads: &[Read],
) -> Result<(Vec<Number>, usize), Error> {
    let f = Filters {
        environment: about.environment.clone(),
        ..Filters::default()
    };
    let wants_kpis = reads.iter().any(|r| matches!(r, Read::Kpis | Read::Kpi(_)));
    let board = if wants_kpis {
        Some(kpis(host, p, &f).await?)
    } else {
        None
    };
    let mut out: Vec<Number> = Vec::new();
    for r in reads {
        let name = r.name();
        match r {
            Read::Kpis => {
                let Some((b, w)) = &board else { continue };
                out.push(Number::of(&name, "Sessions", b.sessions.count as f64));
                out.extend(
                    goals::KPIS
                        .iter()
                        .filter(|k| !goals::RETIRED.contains(&k.0))
                        .filter_map(|k| kpi(b, w, k.0, &name, false)),
                );
            }
            Read::Kpi(k) => {
                let Some((b, w)) = &board else { continue };
                out.push(kpi(b, w, k, &name, true).ok_or_else(|| {
                    Error::Invalid(format!("The KPI `{k}` has no value to read now."))
                })?);
            }
            Read::Release => {
                let input = crate::commands::releases::ReportInput {
                    project: p.id.clone(),
                    release: about.subject.clone(),
                    environment: Some(about.environment.clone()),
                    ..Default::default()
                };
                let report =
                    crate::commands::releases::ReleaseReport::run(host, caller, input).await?;
                out.extend(of_release(&name, &report));
            }
            Read::Ticket => {
                out.extend(
                    crate::commands::tickets::numbers(host, caller, p, &about.subject, &name)
                        .await?,
                );
            }
            Read::Feature(k) => {
                let input = crate::commands::features::HealthInput {
                    project: p.id.clone(),
                    key: k.clone().unwrap_or_else(|| about.subject.clone()),
                    environment: Some(about.environment.clone()),
                };
                let h =
                    crate::commands::features::Health::run(host, &Caller::default(), input).await?;
                out.extend(of_feature(&name, &h.measures)?);
            }
            Read::Account => {
                let a = super::account(host, p, &about.subject, &about.environment).await?;
                let v = serde_json::to_value(&a).map_err(unavailable)?;
                leaves(&name, "", &v, &mut out);
            }
            Read::ErrorGroup(fp) => {
                let map = host.feature_map(&p.id).await;
                let src = crate::source(map.as_ref().map(|(m, _)| m));
                let groups = crate::error_groups(host.query(), &p.id, &src, &f)
                    .await
                    .map_err(unavailable)?;
                let g = groups
                    .iter()
                    .find(|g| g.fingerprint == *fp)
                    .ok_or_else(|| {
                        Error::Invalid("This error group has not been seen in 30 days.".into())
                    })?;
                for (label, n) in [
                    ("Users hit, 30 days", g.users),
                    ("Sessions hit, 30 days", g.sessions),
                    ("Occurrences, 30 days", g.count),
                ] {
                    out.push(Number::of(&name, label, n as f64));
                }
            }
            Read::Goal(id) => {
                let ev = crate::commands::goals::evaluate(host, p, "UTC").await?;
                let g = ev
                    .rows
                    .iter()
                    .chain(&ev.past)
                    .find(|g| g.goal.id == *id)
                    .ok_or_else(|| Error::Invalid("No such goal.".into()))?;
                let value = |label: String, v: f64| Number {
                    share: g.share,
                    ..Number::of(&name, label, v)
                };
                if let Some(v) = g.current {
                    out.push(value(g.label.clone(), v));
                }
                out.push(value(format!("Target of {}", g.label), g.goal.target));
                out.push(Number::of(&name, "Days left", g.days_left as f64));
            }
        }
    }
    // JSON holds no NaN: a measure without a value is left out.
    out.retain(|n| n.value.is_finite());
    for n in &mut out {
        n.before = n.before.filter(|b| b.is_finite());
        n.label = n.label.chars().take(MAX_SUBJECT).collect();
    }
    let more = out.len().saturating_sub(MAX_NUMBERS);
    out.truncate(MAX_NUMBERS);
    Ok((out, more))
}
