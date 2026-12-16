//! Frictions as a command (#961, part 3, D-155): `frictions.list`, the
//! friction moments of the recorded sessions of a window grouped by
//! (kind, page, element). `GET /api/projects/{id}/frictions`,
//! `openlens-cli frictions` and the MCP `frictions` tool run it; the
//! insights and the tickets read its top groups as `friction` cards. The
//! rules are in [`crate::frictions`].

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Duration, Utc};
use openlens_meta::Project;
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::frictions::{self, Filter, Group, Sample, Session, derive};

/// The longest `feature`, `path` or `release` taken, in bytes.
const MAX_FILTER: usize = 2048;
/// Sessions whose events one query reads.
const BATCH: usize = 25;

/// The input of `frictions.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// The window, in days ending now: 1 to 14, 7 when absent.
    #[serde(default)]
    pub days: Option<i64>,
    /// Only the moments on this feature.
    #[serde(default)]
    pub feature: Option<String>,
    /// Only the moments on this page.
    #[serde(default)]
    pub path: Option<String>,
    /// Only the sessions of this release.
    #[serde(default)]
    pub release: Option<String>,
    /// `errors`: only the sessions with an error or a failed request.
    #[serde(default)]
    pub segment: Option<String>,
}

/// Where people struggle across recorded sessions.
#[derive(Debug, Clone, Serialize)]
pub struct Frictions {
    /// What the result was computed over.
    pub sample: Sample,
    /// The groups, ranked by sessions touched × share, at most 20.
    pub groups: Vec<Group>,
    /// Groups left out to stay within the bounds.
    pub truncated: usize,
    /// The sample, in words, and how to read the result.
    pub note: String,
}

/// `s` trimmed, none when empty; refused when longer than [`MAX_FILTER`].
fn opt(s: Option<&str>, name: &str) -> Result<Option<String>, Error> {
    match s.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(v) if v.len() > MAX_FILTER => Err(Error::Invalid(format!(
            "{name} is longer than {MAX_FILTER} bytes"
        ))),
        Some(v) => Ok(Some(v.to_owned())),
    }
}

/// A blocking task's result, or why it failed.
fn joined<T>(r: Result<T, impl std::fmt::Display>) -> Result<T, Error> {
    r.map_err(|e| Error::Unavailable(format!("the recordings cannot be read: {e}")))
}

/// Every session in `[now - days, now)`, recorded or not, and with an
/// error or a failed request when `errors`, of `release` when given.
async fn all_sessions<H: Host>(
    host: &H,
    project: &str,
    src: &str,
    days: i64,
    release: Option<&str>,
    errors: bool,
) -> Option<i64> {
    let now = Utc::now();
    let since = (now - Duration::days(days)).format("%Y-%m-%d");
    let mut params = openlens_sqlgen::Params::new();
    let mut w = format!(
        "date >= '{since}' AND timestamp >= {} AND session_id IS NOT NULL",
        crate::before(now, days * 86_400)
    );
    if let Some(r) = release {
        params.set("release", r).ok()?;
        w.push_str(" AND release = $release");
    }
    let interrupted = crate::errors::INTERRUPTED;
    let count = if errors {
        format!(
            "count(DISTINCT CASE WHEN event = '$error' OR (event = '$request_failed' \
             AND NOT {interrupted}) THEN session_id END)"
        )
    } else {
        "count(DISTINCT session_id)".to_owned()
    };
    let sql = format!("SELECT {count} AS n FROM {src} WHERE {w}");
    let r = host
        .query()
        .with_params(&params)
        .sql(project, &sql)
        .await
        .ok()?;
    r.rows
        .first()
        .and_then(|r| r.get("n"))
        .and_then(serde_json::Value::as_i64)
}

/// The frictions of project `p` over the last `days` (checked by the
/// caller), kept by `f`; with `count_all`, every session of the window
/// is counted too, for the sample.
pub(crate) async fn compute<H: Host>(
    host: &H,
    p: &Project,
    days: i64,
    f: &Filter,
    count_all: bool,
) -> Result<Frictions, Error> {
    let map = host.feature_map(&p.id).await;
    let version = map.as_ref().map_or(0, |(_, v)| *v);
    let src = crate::source(map.as_ref().map(|(m, _)| m));
    let now = Utc::now();
    let (start, middle) = (now - Duration::days(days), now - Duration::days(2 * days));
    let root = host.data_dir().to_path_buf();

    // The recordings of both windows, and the frictions cached with them.
    let (r, pid) = (root.clone(), p.id.clone());
    let all =
        joined(tokio::task::spawn_blocking(move || openlens_replay::list_all(&r, &pid)).await)?;
    let all = joined(all)?;
    let (current, recorded) = derive::pick(&all, start, now);
    let (previous, before_recorded) = derive::pick(&all, middle, start);
    drop(all);
    let ids: BTreeSet<String> = current.iter().map(|s| s.session_id.clone()).collect();
    let (scanned, before_scanned) = (current.len(), previous.len());
    let list: Vec<_> = current.into_iter().chain(previous).collect();
    let (r, pid) = (root.clone(), p.id.clone());
    let (mut sessions, missing) =
        joined(tokio::task::spawn_blocking(move || derive::cached(&r, &pid, list, version)).await)?;

    // The others, derived again from their recordings and events.
    let mut unread = 0;
    if !missing.is_empty() {
        let mut events = BTreeMap::new();
        for batch in missing.chunks(BATCH) {
            let names: Vec<String> = batch.iter().map(|s| s.session_id.clone()).collect();
            let (Some(lo), Some(hi)) = (
                batch.iter().map(|s| s.started).min(),
                batch.iter().map(|s| s.started).max(),
            ) else {
                continue;
            };
            let got =
                crate::session_digest::tracked_many(host.query(), &p.id, &src, &names, lo, hi)
                    .await
                    .map_err(|e| Error::Unavailable(e.to_string()))?;
            events.extend(got);
        }
        let (r, pid) = (root, p.id.clone());
        let (more, bad) = joined(
            tokio::task::spawn_blocking(move || {
                derive::derive_all(&r, &pid, &missing, &events, version, now)
            })
            .await,
        )?;
        sessions.extend(more);
        unread = bad;
    }
    sessions.sort_by_key(|s| std::cmp::Reverse(s.started));
    let (now_s, then_s): (Vec<Session>, Vec<Session>) =
        sessions.into_iter().partition(|s| ids.contains(&s.id));

    let counted = frictions::count(&now_s, f);
    let before = frictions::count(&then_s, f);
    let base = host.public_url().unwrap_or_default();
    let replays = format!("{}/p/{}/replays", base.trim_end_matches('/'), p.id);
    let (groups, truncated) = frictions::rank(&counted, &before, &replays);
    let all = if count_all {
        all_sessions(host, &p.id, &src, days, f.release.as_deref(), f.errors).await
    } else {
        None
    };
    let sample = Sample {
        days,
        scanned,
        recorded,
        sessions: all,
        kept: counted.kept,
        unread,
        capped: recorded > scanned,
        before_scanned,
        before_recorded,
    };
    let note = frictions::note(&sample);
    Ok(Frictions {
        sample,
        groups,
        truncated,
        note,
    })
}

/// The `friction` insight cards of project `p` (#961): the top groups of
/// the default window, of `release` when given. None when they cannot be
/// computed: the cards are extra, never a reason to fail.
pub(crate) async fn cards<H: Host>(
    host: &H,
    p: &Project,
    release: Option<&str>,
) -> Vec<crate::Insight> {
    try_cards(host, p, release).await.unwrap_or_default()
}

/// [`cards`], or why they cannot be computed (#1000).
pub(crate) async fn try_cards<H: Host>(
    host: &H,
    p: &Project,
    release: Option<&str>,
) -> Result<Vec<crate::Insight>, Error> {
    let f = Filter {
        release: release.map(str::to_owned),
        ..Filter::default()
    };
    let r = compute(host, p, frictions::DEFAULT_DAYS, &f, false).await?;
    Ok(frictions::cards(&r.groups, frictions::DEFAULT_DAYS))
}

/// `frictions.list`: where people struggle across recorded sessions.
pub struct List;

impl Command for List {
    const NAME: &'static str = "frictions.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Frictions;

    async fn run<H: Host>(host: &H, _: &Caller, input: ListInput) -> Result<Frictions, Error> {
        let days = input.days.unwrap_or(frictions::DEFAULT_DAYS);
        if !(1..=frictions::MAX_DAYS).contains(&days) {
            return Err(Error::Invalid(format!(
                "days must be between 1 and {}",
                frictions::MAX_DAYS
            )));
        }
        let errors = match opt(input.segment.as_deref(), "segment")?.as_deref() {
            None => false,
            Some("errors") => true,
            Some(_) => {
                return Err(Error::Invalid(
                    "segment must be errors (sessions with an error or a failed request)"
                        .to_owned(),
                ));
            }
        };
        let f = Filter {
            feature: opt(input.feature.as_deref(), "feature")?,
            path: opt(input.path.as_deref(), "path")?,
            release: opt(input.release.as_deref(), "release")?,
            errors,
        };
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        compute(host, &p, days, &f, true).await
    }
}
