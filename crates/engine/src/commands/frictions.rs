//! Frictions as a command (#961, part 3, D-155): `frictions.list`, the
//! friction moments of the recorded sessions of a window grouped by
//! (kind, page, element). `GET /api/projects/{id}/frictions`,
//! `openlens-cli frictions` and the MCP `frictions` tool run it; the
//! insights and the tickets read its groups as `friction` comparisons. The
//! rules are in [`crate::frictions`].

use std::collections::BTreeSet;

use chrono::{DateTime, Duration, Utc};
use openlens_meta::Project;
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::frictions::{self, Filter, Group, Pick, Sample, Session, derive};

/// The longest `feature`, `path` or `release` taken, in bytes.
const MAX_FILTER: usize = 2048;
/// Sessions whose events one query reads.
const BATCH: usize = 25;
/// Recorded session ids one query looks up among the events.
const ID_BATCH: usize = 1000;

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
    /// Only the sessions with an event in this environment (#1062); every
    /// environment when absent.
    #[serde(default)]
    pub environment: Option<String>,
    /// Only the groups of this kind ([`frictions::KINDS`]).
    #[serde(default)]
    pub kind: Option<String>,
    /// Only the groups that touched this many sessions (#1149).
    #[serde(default)]
    pub min_sessions: Option<usize>,
    /// Only the groups with this share of their page's sessions, 0 to 1.
    #[serde(default)]
    pub min_share: Option<f64>,
    /// Only the groups whose share moved by this much, 0 to 1, up or down.
    #[serde(default)]
    pub min_difference: Option<f64>,
    /// The order, one of [`frictions::Sort::NAMES`]. When absent, the most
    /// sessions first, the long pauses after the others.
    #[serde(default)]
    pub sort: Option<String>,
    /// Groups listed, 1 to [`frictions::MAX_LIMIT`]
    /// ([`frictions::MAX_GROUPS`]).
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The groups `input` keeps, checked.
fn pick_of(input: &ListInput) -> Result<Pick, Error> {
    let bad = |m: String| Err(Error::Invalid(m));
    let share = |v: Option<f64>, name: &str| match v {
        Some(x) if !(0.0..=1.0).contains(&x) => {
            Err(Error::Invalid(format!("{name} must be between 0 and 1")))
        }
        x => Ok(x),
    };
    let kind = match opt(input.kind.as_deref(), "kind")? {
        None => None,
        Some(k) => {
            let found: Option<crate::session_digest::Kind> =
                serde_json::from_value(serde_json::Value::String(k)).ok();
            match found.filter(|k| frictions::KINDS.contains(k)) {
                Some(k) => Some(k),
                None => {
                    return bad(
                        "kind must be one of dead_click, rage, u_turn, correction, idle, \
                         error, failed_request, search_no_result, help"
                            .to_owned(),
                    );
                }
            }
        }
    };
    let sort = match opt(input.sort.as_deref(), "sort")? {
        None => frictions::Sort::Default,
        Some(s) => match frictions::Sort::parse(&s) {
            Some(s) => s,
            None => {
                return bad(format!(
                    "sort must be one of {}",
                    frictions::Sort::NAMES.join(", ")
                ));
            }
        },
    };
    let limit = input.limit.unwrap_or(frictions::MAX_GROUPS);
    if !(1..=frictions::MAX_LIMIT).contains(&limit) {
        return bad(format!(
            "limit must be between 1 and {}",
            frictions::MAX_LIMIT
        ));
    }
    Ok(Pick {
        kind,
        min_sessions: input.min_sessions,
        min_share: share(input.min_share, "min_share")?,
        min_difference: share(input.min_difference, "min_difference")?,
        sort,
        limit,
        ..Pick::default()
    })
}

/// Where people struggle across recorded sessions.
#[derive(Debug, Clone, Serialize)]
pub struct Frictions {
    /// What the result was computed over.
    pub sample: Sample,
    /// The limits applied.
    #[serde(rename = "limits")]
    pub filters: Pick,
    /// Groups found, before any limit: that many comparisons.
    pub compared: usize,
    /// The groups the limits keep, in the order asked.
    pub groups: Vec<Group>,
    /// Groups the limits keep, not listed to stay within the bounds.
    pub truncated: usize,
    /// The sample, in words, and how to read the result.
    pub note: String,
    /// Kept sessions that saw what the filters are about (their page, or
    /// the feature's pages): the base of `touched`. For the feature
    /// health (#1062), not part of the answer.
    #[serde(skip)]
    pub seen: usize,
    /// Kept sessions with a friction other than a long pause.
    #[serde(skip)]
    pub touched: usize,
    /// The same, in the window before.
    #[serde(skip)]
    pub touched_before: usize,
    /// The frictions of `touched` per kind, most first.
    #[serde(skip)]
    pub kinds: Vec<(crate::session_digest::Kind, usize)>,
    /// Recordings of both windows left out because their frictions were
    /// not cached yet (the board's path, #1060); 0 otherwise.
    #[serde(skip)]
    pub underived: usize,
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

/// The sessions of `ids` with an event in `environment` in `[start, now)`
/// (#1062); refused when the events cannot be read, so another
/// environment's frictions never show instead.
async fn in_environment<H: Host>(
    host: &H,
    project: &str,
    src: &str,
    (start, now): (DateTime<Utc>, DateTime<Utc>),
    environment: &str,
    ids: &BTreeSet<String>,
) -> Result<BTreeSet<String>, Error> {
    let (since, until) = (start.format("%Y-%m-%d"), now.format("%Y-%m-%d"));
    let secs = (now - start).num_seconds();
    let mut params = openlens_sqlgen::Params::new();
    params
        .set("env", environment)
        .map_err(|_| Error::Invalid("environment is not a valid value".to_owned()))?;
    let w = format!(
        "date >= '{since}' AND date <= '{until}' AND timestamp >= {} AND timestamp < {} \
         AND environment = $env",
        crate::before(now, secs),
        crate::before(now, 0)
    );
    // Recording ids are `[A-Za-z0-9_-]{1,64}` (checked): safe as literals.
    let ids: Vec<String> = ids
        .iter()
        .filter(|s| openlens_replay::valid_id(s))
        .map(|s| format!("'{s}'"))
        .collect();
    let mut out = BTreeSet::new();
    for batch in ids.chunks(ID_BATCH) {
        let sql = format!(
            "SELECT DISTINCT session_id AS s FROM {src} WHERE {w} AND session_id IN ({})",
            batch.join(", ")
        );
        let r = host
            .query()
            .with_params(&params)
            .sql(project, &sql)
            .await
            .map_err(|e| Error::Unavailable(format!("the sessions cannot be read: {e}")))?;
        out.extend(
            r.rows
                .iter()
                .filter_map(|r| r.get("s").and_then(serde_json::Value::as_str))
                .map(str::to_owned),
        );
    }
    Ok(out)
}

/// Every session in `[start, now)`, recorded or not, and with an error
/// or a failed request when `errors`, of `release` when given (#1004):
/// the sessions with events in the window, and those of `recorded` (the
/// recordings of the window the same filters keep) without one, each
/// counted once. Also how many of `recorded` had no event. None when the
/// events cannot be read.
async fn all_sessions<H: Host>(
    host: &H,
    project: &str,
    src: &str,
    (start, now): (DateTime<Utc>, DateTime<Utc>),
    (release, environment): (Option<&str>, Option<&str>),
    errors: bool,
    recorded: &BTreeSet<String>,
) -> Option<(i64, usize)> {
    // The days and the instants of the window, from the same two instants.
    let (since, until) = (start.format("%Y-%m-%d"), now.format("%Y-%m-%d"));
    let secs = (now - start).num_seconds();
    let mut params = openlens_sqlgen::Params::new();
    let mut w = format!(
        "date >= '{since}' AND date <= '{until}' AND timestamp >= {} AND timestamp < {} \
         AND session_id IS NOT NULL",
        crate::before(now, secs),
        crate::before(now, 0)
    );
    if let Some(r) = release {
        params.set("release", r).ok()?;
        w.push_str(" AND release = $release");
    }
    if let Some(e) = environment {
        params.set("env", e).ok()?;
        w.push_str(" AND environment = $env");
    }
    let interrupted = crate::errors::INTERRUPTED;
    let troubled =
        format!("(event = '$error' OR (event = '$request_failed' AND NOT {interrupted}))");
    let count = if errors {
        format!("count(DISTINCT CASE WHEN {troubled} THEN session_id END)")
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
    let events = r
        .rows
        .first()
        .and_then(|r| r.get("n"))
        .and_then(serde_json::Value::as_i64)?;

    // The recorded sessions with an event in the window. Recording ids
    // are `[A-Za-z0-9_-]{1,64}` (checked): safe as literals; one that is
    // not stays without events.
    let ids: Vec<String> = recorded
        .iter()
        .filter(|s| openlens_replay::valid_id(s))
        .map(|s| format!("'{s}'"))
        .collect();
    let mut matched = BTreeSet::new();
    for batch in ids.chunks(ID_BATCH) {
        let mut sql = format!(
            "SELECT DISTINCT session_id AS s FROM {src} WHERE {w} AND session_id IN ({})",
            batch.join(", ")
        );
        if errors {
            sql.push_str(&format!(" AND {troubled}"));
        }
        let r = host
            .query()
            .with_params(&params)
            .sql(project, &sql)
            .await
            .ok()?;
        matched.extend(
            r.rows
                .iter()
                .filter_map(|r| r.get("s").and_then(serde_json::Value::as_str))
                .map(str::to_owned),
        );
    }
    Some(frictions::union(events, recorded, &matched))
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
    compute_with(host, p, days, f, count_all, true, Utc::now()).await
}

/// The friction groups of the 7 days that ended at `until`, against the 7
/// before, as `frictions.list` gives them without a filter (the digest of a
/// calendar week, #1444).
pub(crate) async fn of_week<H: Host>(
    host: &H,
    p: &Project,
    until: DateTime<Utc>,
) -> Result<Vec<Group>, Error> {
    let f = Filter {
        pick: pick_of(&ListInput::default())?,
        ..Filter::default()
    };
    let r = compute_with(host, p, 7, &f, false, true, until).await?;
    Ok(r.groups)
}

/// The sessions of `missing` derived again from their recordings and their
/// events, [`BATCH`] at a time, so that the events of one batch only are in
/// memory; also how many recordings could not be read. `src` is the event
/// source, `help` the condition of a click on the app's help.
pub(crate) async fn derive_missing<H: Host>(
    host: &H,
    project: &str,
    (src, help): (&str, &str),
    version: i64,
    missing: &[openlens_replay::Summary],
) -> Result<(Vec<Session>, usize), Error> {
    let now = Utc::now();
    let mut sessions = Vec::new();
    let mut unread = 0;
    for batch in missing.chunks(BATCH) {
        let names: Vec<String> = batch.iter().map(|s| s.session_id.clone()).collect();
        let (Some(lo), Some(hi)) = (
            batch.iter().map(|s| s.started).min(),
            batch.iter().map(|s| s.started).max(),
        ) else {
            continue;
        };
        let events =
            crate::session_digest::tracked_many(host.query(), project, src, &names, lo, hi, help)
                .await
                .map_err(|e| Error::Unavailable(e.to_string()))?;
        let (root, pid) = (host.data_dir().to_path_buf(), project.to_owned());
        let batch = batch.to_vec();
        let (more, bad) = joined(
            tokio::task::spawn_blocking(move || {
                derive::derive_all(&root, &pid, &batch, &events, version, now)
            })
            .await,
        )?;
        sessions.extend(more);
        unread += bad;
    }
    Ok((sessions, unread))
}

/// [`compute`]; without `derive`, from the cached frictions alone: the
/// recordings not derived yet are left out and counted in
/// [`Frictions::underived`] (the board's path, #1060, never held back
/// by reading recordings). The window ends at `now`.
async fn compute_with<H: Host>(
    host: &H,
    p: &Project,
    days: i64,
    f: &Filter,
    count_all: bool,
    derive: bool,
    now: DateTime<Utc>,
) -> Result<Frictions, Error> {
    let map = host.feature_map(&p.id).await;
    let version = map.as_ref().map_or(0, |(_, v)| *v);
    let src = crate::source(map.as_ref().map(|(m, _)| m));
    let help = crate::searches::help_sql(map.as_ref().map(|(m, _)| m));
    let (start, middle) = (now - Duration::days(days), now - Duration::days(2 * days));
    let root = host.data_dir().to_path_buf();

    // The recordings of both windows, and the frictions cached with them.
    let (r, pid) = (root.clone(), p.id.clone());
    let all =
        joined(tokio::task::spawn_blocking(move || openlens_replay::list_all(&r, &pid)).await)?;
    let all = joined(all)?;
    let (current, recorded) = derive::pick(&all, start, now);
    let (previous, before_recorded) = derive::pick(&all, middle, start);
    // Every recording of the window, scanned or not: counted among all
    // sessions (#1004).
    let window: BTreeSet<String> = if count_all {
        all.iter()
            .filter(|s| s.started >= start && s.started < now)
            .map(|s| s.session_id.clone())
            .collect()
    } else {
        BTreeSet::new()
    };
    drop(all);
    let ids: BTreeSet<String> = current.iter().map(|s| s.session_id.clone()).collect();
    let (scanned, before_scanned) = (current.len(), previous.len());
    let list: Vec<_> = current.into_iter().chain(previous).collect();
    let (r, pid) = (root, p.id.clone());
    let (mut sessions, mut missing) =
        joined(tokio::task::spawn_blocking(move || derive::cached(&r, &pid, list, version)).await)?;
    let underived = if derive {
        0
    } else {
        std::mem::take(&mut missing).len()
    };

    // The others, derived again from their recordings and events.
    let (more, unread) = derive_missing(host, &p.id, (&src, &help), version, &missing).await?;
    sessions.extend(more);
    sessions.sort_by_key(|s| std::cmp::Reverse(s.started));
    // The sessions of the environment asked for, read once for both
    // windows.
    let mut f = f.clone();
    if let Some(env) = f.environment.clone() {
        let all_ids: BTreeSet<String> = sessions.iter().map(|s| s.id.clone()).collect();
        f.in_environment =
            Some(in_environment(host, &p.id, &src, (middle, now), &env, &all_ids).await?);
    }
    let f = &f;
    let (now_s, then_s): (Vec<Session>, Vec<Session>) =
        sessions.into_iter().partition(|s| ids.contains(&s.id));

    let counted = frictions::count(&now_s, f);
    let before = frictions::count(&then_s, f);
    let base = host.public_url().unwrap_or_default();
    let replays = format!("{}/p/{}/replays", base.trim_end_matches('/'), p.id);
    let ranked = frictions::rank(&counted, &before, &replays, &f.pick);
    let all = if count_all {
        // With release or segment, the recordings they keep: only the
        // scanned ones can be checked.
        let kept: BTreeSet<String> = if f.narrows() {
            now_s
                .iter()
                .filter(|s| f.session(s))
                .map(|s| s.id.clone())
                .collect()
        } else {
            window
        };
        all_sessions(
            host,
            &p.id,
            &src,
            (start, now),
            (f.release.as_deref(), f.environment.as_deref()),
            f.errors,
            &kept,
        )
        .await
    } else {
        None
    };
    let sample = Sample {
        days,
        scanned,
        recorded,
        sessions: all.map(|(n, _)| n),
        recorded_without_events: all.map(|(_, n)| n),
        filtered: f.narrows(),
        kept: counted.kept,
        unread,
        capped: recorded > scanned,
        before_scanned,
        before_recorded,
    };
    let note = frictions::note(&sample);
    let mut kinds: Vec<_> = counted.kinds.into_iter().collect();
    kinds.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(Frictions {
        sample,
        filters: f.pick.clone(),
        compared: ranked.found,
        groups: ranked.groups,
        truncated: ranked.left_out,
        note,
        seen: counted.seen,
        touched: counted.touched,
        touched_before: before.touched,
        kinds,
        underived,
    })
}

/// Every friction group of the default window as a candidate (#1149), in
/// `environment`, of `release` when given.
pub(crate) async fn candidates<H: Host>(
    host: &H,
    p: &Project,
    environment: &str,
    release: Option<&str>,
) -> Result<Vec<crate::candidates::Candidate>, Error> {
    let f = Filter {
        environment: Some(environment.to_owned()),
        release: release.map(str::to_owned),
        pick: Pick {
            compared: true,
            ..Pick::default()
        },
        ..Filter::default()
    };
    let days = frictions::DEFAULT_DAYS;
    let r = compute(host, p, days, &f, false).await?;
    Ok(frictions::candidates(&r.groups, days))
}

/// The friction groups the board shows (#1060).
pub struct BoardFrictions {
    /// The [`frictions::CARDS`] that touched the most sessions
    /// ([`frictions::element_groups`]).
    pub groups: Vec<Group>,
    /// Recordings whose frictions were not cached yet, left out: the
    /// caller derives them apart ([`derive_board`]).
    pub underived: usize,
}

/// The filter of the board's frictions: `environment`, `release` when
/// given.
fn board_filter(environment: &str, release: Option<&str>) -> Filter {
    Filter {
        release: release.map(str::to_owned),
        environment: Some(environment.to_owned()),
        pick: Pick {
            sort: frictions::Sort::Sessions,
            limit: frictions::MAX_LIMIT,
            ..Pick::default()
        },
        ..Filter::default()
    }
}

/// The board's friction groups over the last [`frictions::MAX_DAYS`]
/// days in `environment`, of `release` when given, read with the board
/// in its background job from the cached frictions only: reading
/// recordings never holds the board back. None when they cannot be read
/// (not the same as none found).
pub async fn board_groups<H: Host>(
    host: &H,
    project: &str,
    environment: &str,
    release: Option<&str>,
) -> Option<BoardFrictions> {
    let p = host.project(project).await?;
    let f = board_filter(environment, release);
    let r = compute_with(host, &p, frictions::MAX_DAYS, &f, false, false, Utc::now())
        .await
        .ok()?;
    Some(BoardFrictions {
        groups: frictions::element_groups(&r.groups)
            .into_iter()
            .take(frictions::CARDS)
            .cloned()
            .collect(),
        underived: r.underived,
    })
}

/// Derive and cache the frictions [`board_groups`] left out, apart from
/// the board: the next board reads them. Best effort.
pub async fn derive_board<H: Host>(
    host: &H,
    project: &str,
    environment: &str,
    release: Option<&str>,
) {
    if let Some(p) = host.project(project).await {
        let f = board_filter(environment, release);
        let _ = compute(host, &p, frictions::MAX_DAYS, &f, false).await;
    }
}

/// Said in the note when a feature's pages could not be read: its
/// frictions are then the clicks naming it only.
pub(crate) const PAGES_UNREAD: &str = " The feature's pages could not be read right now: only \
     the clicks naming it are counted, not every moment on its pages.";

/// `f` with its feature's current key and pages (#1062, D-169): a
/// feature's frictions are the clicks naming it and every moment on one of
/// its pages, since the digest gives a feature to clicks only. Its pages
/// are read over the environments the frictions count: `f`'s, or every
/// one without it. When they cannot be read, `f` keeps the clicks only
/// and the flag says so, for the note.
async fn with_pages<H: Host>(host: &H, p: &Project, mut f: Filter) -> (Filter, bool) {
    let Some(asked) = f.feature.clone() else {
        return (f, false);
    };
    let Some((map, _)) = host.feature_map(&p.id).await else {
        return (f, false);
    };
    let key = map
        .current_key(&asked)
        .map_or_else(|| asked.clone(), str::to_owned);
    let filters = crate::Filters {
        environment: f
            .environment
            .clone()
            .unwrap_or_else(|| crate::releases::PRODUCTION.to_owned()),
        ..crate::Filters::default()
    };
    let every_env = f.environment.is_none();
    let src = crate::source(Some(&map));
    let read =
        crate::feature_health::read::pages(host.query(), &p.id, &src, &filters, &key, every_env)
            .await;
    f.feature = Some(key);
    match read {
        Ok(pages) => {
            f.pages = pages.into_iter().map(|(x, _)| x).collect();
            (f, false)
        }
        Err(_) => (f, true),
    }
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
            pick: pick_of(&input)?,
            feature: opt(input.feature.as_deref(), "feature")?,
            path: opt(input.path.as_deref(), "path")?,
            release: opt(input.release.as_deref(), "release")?,
            errors,
            environment: opt(input.environment.as_deref(), "environment")?,
            ..Filter::default()
        };
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let (f, unread) = with_pages(host, &p, f).await;
        let mut r = compute(host, &p, days, &f, true).await?;
        if unread {
            r.note.push_str(PAGES_UNREAD);
        }
        Ok(r)
    }
}
