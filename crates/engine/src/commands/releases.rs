//! Releases as commands (#500, D-049): each release per environment with
//! its state (rolling out, live, superseded, rolled back), first and last
//! seen, users and time in staging, and the deploys the deploy hook
//! recorded (#504). The rules are in [`crate::releases`].
//!
//! `releases.report` compares one release with what the caller names (#522,
//! #1145, D-210): numbers, their samples and their intervals
//! ([`crate::verdict`]), and no verdict. `releases.list` carries the newest
//! release's comparison, and each release's open finding (#1144): what the
//! owner or their agent concluded. It also counts what is clearly better and
//! worse on each of the newest releases ([`crate::release_changes`]).
//!
//! Both carry the release notes the git host gave (#574, D-093):
//! `releases.list` those of the newest releases recorded with a range,
//! `releases.report` the release's own, or why they are not there. The
//! notes carry the features each release touched (#576), which the
//! comparison lists first.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::Long;
use crate::board_verdict::LatestRelease;
use crate::findings::{self, Finding, Kind};
use crate::release_changes;
use crate::releases::{self, Releases};
use crate::verdict::Report;
use crate::verdict_read::{self, Against, MAX_BASELINE_DAYS, Scope};

/// The input of `releases.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// One environment only; every environment when absent.
    #[serde(default)]
    pub environment: Option<String>,
}

/// `releases.list`: the project's releases over the last 90 days.
pub struct List;

fn engine_err(e: crate::EngineError) -> Error {
    match e {
        crate::EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
        _ => Error::Unavailable(e.to_string()),
    }
}

/// The releases of `input`, without findings, and the time zone of their
/// times.
async fn list<H: Host>(
    host: &H,
    caller: &Caller,
    input: &ListInput,
) -> Result<(Releases, openlens_meta::Project), Error> {
    let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
    let tz = caller.tz.clone().unwrap_or_else(|| "UTC".to_owned());
    let builds = host
        .meta()
        .release_builds(&p.id)
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    let env = input
        .environment
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty());
    let since = chrono::Utc::now().timestamp() - (releases::WINDOW_DAYS + 1) * 86_400;
    let deploys = host
        .meta()
        .deploys(&p.id, since)
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    let hook = host
        .meta()
        .deploy_hook_since(&p.id)
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    let mut r = releases::releases(host.query(), &p.id, &tz, env, &builds, &deploys)
        .await
        .map_err(engine_err)?;
    r.deploy_hook = hook.map(|t| releases::local(t as f64, &tz));
    Ok((r, p))
}

/// The releases of `environment` over the last 90 days, by name and first
/// event (in the caller's zone, else UTC): what a finding can be about,
/// and what tells how old one is (#1144).
///
/// # Errors
/// The project is unknown, or its releases could not be read.
pub(crate) async fn names<H: Host>(
    host: &H,
    caller: &Caller,
    project: &str,
    environment: &str,
) -> Result<Vec<(String, String)>, Error> {
    let input = ListInput {
        project: project.to_owned(),
        environment: Some(environment.to_owned()),
    };
    let (r, _) = list(host, caller, &input).await?;
    Ok(r.releases
        .into_iter()
        .filter(|x| x.environment == environment)
        .map(|x| (x.release, x.first_seen))
        .collect())
}

/// Releases on the timeline at most, the newest ones: anyone can send a
/// release name with the public key.
const MAX_SHIPPED: usize = 100;

/// What the timeline shows of the releases of production.
#[derive(Debug, Clone, Default)]
pub struct Shipped {
    /// Each with the time it was first seen (`YYYY-MM-DD HH:MM`), newest
    /// first.
    pub releases: Vec<(String, String)>,
    /// Those that were rolled back, with the day.
    pub rollbacks: Vec<releases::Rollback>,
    /// How many measures are clearly better, and clearly worse, in those
    /// whose counts are kept (#1367).
    pub changes: HashMap<String, (usize, usize)>,
}

/// The releases of production over the last 90 days and their rollbacks,
/// days in `tz` (#1380). The traffic of the releases is the one the board
/// keeps (D-266).
///
/// # Errors
/// The project is unknown, or its releases could not be read.
pub async fn shipped<H: Host>(host: &H, project: &str, tz: &str) -> Result<Shipped, Error> {
    let p = host.project(project).await.ok_or(Error::NotFound)?;
    let map = host.feature_map(&p.id).await;
    let version = map.as_ref().map(|(_, v)| *v);
    let f = crate::Filters::default();
    let long = Long::of(host.query(), &p.id, &f, version).await;
    let traffic = long.releases(releases::PRODUCTION, tz);
    let traffic = traffic.await.map_err(engine_err)?;
    let since = chrono::Utc::now().timestamp() - (releases::WINDOW_DAYS + 1) * 86_400;
    let deploys = host
        .meta()
        .deploys(&p.id, since)
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    let mut r = traffic.releases(&[], &deploys);
    let rollbacks = releases::rollbacks(&r, releases::PRODUCTION);
    // The counts that are kept, and the others behind the pages. They are
    // only a detail here: without them, the releases still come.
    let touched = HashMap::new();
    let scope = counts_scope(releases::PRODUCTION, tz, map.as_ref(), &touched);
    let now = chrono::Utc::now();
    if let Ok(true) = release_changes::put(host.query(), &p.id, &scope, &mut r, now).await {
        host.compare_releases(&p.id, releases::PRODUCTION);
    }
    let counts = |x: &releases::Release| {
        let c = x.changes.as_ref()?;
        Some((x.release.clone(), (c.better?, c.worse?)))
    };
    let ours = r.releases.iter();
    let changes = ours
        .filter(|x| x.environment == releases::PRODUCTION)
        .filter_map(counts)
        .collect();
    let releases = r.releases.into_iter();
    Ok(Shipped {
        releases: releases
            .filter(|x| x.environment == releases::PRODUCTION && x.events > 0)
            .take(MAX_SHIPPED)
            .map(|x| (x.release, x.first_seen))
            .collect(),
        rollbacks,
        changes,
    })
}

/// What [`compare`] compares.
#[derive(Clone, Copy)]
enum Asked<'a> {
    /// The newest release with the days before it, as the board reads it
    /// (kept a few minutes, #748).
    Newest,
    /// This release with this, read now.
    Now(&'a str, &'a Against),
    /// The same, kept a few minutes: for a page.
    Kept(&'a str, &'a Against),
}

/// The comparison `asked` among the releases `r` of `environment`.
async fn compare<H: Host>(
    host: &H,
    project: &str,
    environment: &str,
    r: &Releases,
    asked: Asked<'_>,
) -> Result<Option<Report>, Error> {
    let map = host.feature_map(project).await;
    let goals = super::goals::open(host.meta(), project)?;
    // Keys as the current map names them (a feature renamed since keeps
    // its place).
    let current_key = |k: String| match &map {
        Some((m, _)) => m.current_key(&k).map_or_else(|| k.clone(), str::to_owned),
        None => k,
    };
    // What the deploy step recorded (#1089), then what the git host's list
    // of files says (#576): the latter wins.
    let touched: HashMap<String, Vec<String>> =
        crate::impact::armed_features(host.meta(), project, environment)
            .into_iter()
            .chain(
                crate::release_features::by_release(host.meta(), project, environment)
                    .into_iter()
                    .map(|(release, fs)| (release, fs.into_iter().map(|f| f.key).collect())),
            )
            .map(|(release, keys)| (release, keys.into_iter().map(&current_key).collect()))
            .collect();
    let scope = Scope {
        environment,
        tz: &r.timezone,
        map: map.as_ref().map(|(m, v)| (m, *v)),
        goals: &goals,
        touched: &touched,
    };
    let now = chrono::Utc::now();
    let q = host.query();
    let all = &r.releases;
    match asked {
        Asked::Newest => verdict_read::compare_latest(q, project, scope, all, now).await,
        Asked::Now(name, against) => {
            verdict_read::compare_release(q, project, scope, all, name, against, now).await
        }
        Asked::Kept(name, against) => {
            verdict_read::compare_release_kept(q, project, scope, all, name, against, now).await
        }
    }
    .map_err(engine_err)
}

/// What the better and worse counts are read with: neither the goals nor the
/// features a release touched change them.
fn counts_scope<'a>(
    environment: &'a str,
    tz: &'a str,
    map: Option<&'a (openlens_featuremap::FeatureMap, i64)>,
    touched: &'a HashMap<String, Vec<String>>,
) -> Scope<'a> {
    Scope {
        environment,
        tz,
        map: map.map(|(m, v)| (m, *v)),
        goals: &[],
        touched,
    }
}

/// Compare the releases of `environment` whose better and worse counts
/// `releases.list` lacks, and keep them (#1367): what the server runs behind
/// the pages. Returns how many were compared.
///
/// # Errors
/// The project is unknown, or a query failed.
pub async fn compare_listed<H: Host>(
    host: &H,
    project: &str,
    environment: &str,
) -> Result<usize, Error> {
    let input = ListInput {
        project: project.to_owned(),
        environment: Some(environment.to_owned()),
    };
    // Before anything is read: an erasure since then drops the counts.
    let now = chrono::Utc::now();
    let (r, p) = list(host, &Caller::default(), &input).await?;
    let map = host.feature_map(&p.id).await;
    let touched = HashMap::new();
    let scope = counts_scope(environment, &r.timezone, map.as_ref(), &touched);
    release_changes::compare(host.query(), &p.id, scope, &r, now)
        .await
        .map_err(engine_err)
}

/// The project's open findings on releases, each saying the newer release
/// that came out since, when `r` holds one.
fn on_releases<H: Host>(host: &H, project: &str, r: &Releases) -> Result<Vec<Finding>, Error> {
    let mut all = findings::open(host.meta(), project).map_err(Error::Unavailable)?;
    all.retain(|f| f.kind == Kind::Release);
    let environments: std::collections::BTreeSet<String> =
        all.iter().map(|f| f.environment.clone()).collect();
    for e in environments {
        let seen: Vec<(String, String)> = r
            .releases
            .iter()
            .filter(|x| x.environment == e && !x.first_seen.is_empty())
            .map(|x| (x.release.clone(), x.first_seen.clone()))
            .collect();
        findings::set_changed(&mut all, &e, &seen, &r.timezone);
    }
    Ok(all)
}

impl Command for List {
    const NAME: &'static str = "releases.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Releases;

    async fn run<H: Host>(host: &H, caller: &Caller, input: ListInput) -> Result<Releases, Error> {
        let mut l = listed(host, caller, &input).await?;
        let compared = newest(host, &l.project, &l.environment, &mut l.releases).await;
        if l.uncounted {
            host.compare_releases(&l.project, &l.environment);
        }
        compared?;
        match l.failed {
            Some(e) => Err(e),
            None => Ok(l.releases),
        }
    }
}

/// `releases.list` before its newest release is compared: what the page
/// shows first (D-481).
#[derive(Debug, Clone)]
pub struct Listed {
    /// The releases, without [`Releases::latest`].
    pub releases: Releases,
    /// The project's id.
    pub project: String,
    /// The environment whose newest release is compared.
    pub environment: String,
    /// Better and worse counts are missing: [`Host::compare_releases`] adds
    /// them for the next list. It is heavy, so it goes after what a reader
    /// waits for.
    pub uncounted: bool,
    /// Why the counts could not be read, when they could not.
    failed: Option<Error>,
}

/// The list, without the comparison of its newest release
/// ([`newest_for_page`]).
///
/// # Errors
/// The project is unknown, or its releases could not be read.
pub async fn listed<H: Host>(
    host: &H,
    caller: &Caller,
    input: &ListInput,
) -> Result<Listed, Error> {
    let (mut r, p) = list(host, caller, input).await?;
    let asked = input.environment.as_deref().map(str::trim);
    let asked = asked.filter(|e| !e.is_empty());
    r.notes = crate::release_git::listed(host, &p.id, asked);
    // One environment's newest release is compared: the one asked for,
    // or production.
    let environment = asked.unwrap_or(releases::PRODUCTION).to_owned();
    r.armed = crate::impact::armed(host.meta(), &p.id, &environment);
    let found = on_releases(host, &p.id, &r)?;
    // The better and worse counts: those that are kept, and the others
    // behind the pages (#1367).
    let map = host.feature_map(&p.id).await;
    let (tz, touched) = (r.timezone.clone(), HashMap::new());
    let scope = counts_scope(&environment, &tz, map.as_ref(), &touched);
    let now = chrono::Utc::now();
    let (uncounted, failed) =
        match release_changes::put(host.query(), &p.id, &scope, &mut r, now).await {
            Ok(missing) => (missing, None),
            Err(e) => (false, Some(engine_err(e))),
        };
    for x in r.releases.iter_mut().filter(|x| x.events > 0) {
        x.finding = findings::on(&found, Kind::Release, &x.release, &x.environment).cloned();
    }
    Ok(Listed {
        releases: r,
        project: p.id,
        environment,
        uncounted,
        failed,
    })
}

/// `read`, a comparison of the page, unless it failed in the last minutes
/// ([`release_changes::RESTS`]): the page may have stopped waiting for it, so
/// the next one says it, and does not try again each time (D-481).
async fn resting<T>(
    q: &openlens_query::QueryEngine,
    project: &str,
    key: String,
    read: impl Future<Output = Result<T, Error>>,
) -> Result<T, Error> {
    const FAILED: &str = "releases page failed";
    let kept = q.kept();
    if let Some(failed) = kept.peek::<Error>(project, FAILED, key.clone()) {
        return Err(failed.value);
    }
    let read = read.await;
    if let Err(e @ Error::Unavailable(_)) = &read {
        let failed = async { Ok::<_, std::convert::Infallible>(e.clone()) };
        let rests = |_| release_changes::RESTS;
        let _ = kept.get(project, FAILED, key, rests, failed).await;
    }
    read
}

/// [`newest`], for the page: a failure is told again for a while instead of
/// tried again.
///
/// # Errors
/// The comparison could not be read: `r` is as it was.
pub async fn newest_for_page<H: Host>(
    host: &H,
    project: &str,
    environment: &str,
    r: &mut Releases,
) -> Result<(), Error> {
    let key = format!("newest {environment:?}");
    let read = newest(host, project, environment, r);
    resting(host.query(), project, key, read).await
}

/// Compare the newest release of `environment` with the days before it, and
/// put it in the list `r`.
async fn newest<H: Host>(
    host: &H,
    project: &str,
    environment: &str,
    r: &mut Releases,
) -> Result<(), Error> {
    let Some(mut newest) = compare(host, project, environment, r, Asked::Newest).await? else {
        return Ok(());
    };
    let found = on_releases(host, project, r)?;
    newest.finding = findings::on(&found, Kind::Release, &newest.release, environment).cloned();
    r.audience = Some(newest.audience);
    if let Some(x) = r
        .releases
        .iter_mut()
        .find(|x| x.environment == environment && x.release == newest.release)
    {
        x.runtime.clone_from(&newest.runtime);
    }
    // By layer, with its routes, their top server error and sessions (#623).
    let (q, dir) = (host.query(), host.data_dir());
    let latest = crate::verdict_backend::latest(q, dir, project, environment, &newest);
    r.latest = Some(latest.await);
    Ok(())
}

/// The input of `releases.report`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReportInput {
    /// Project id.
    pub project: String,
    /// Release name, as `releases.list` shows it.
    pub release: String,
    /// Environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
    /// Compare it with this many days before its first event: 1 to
    /// [`MAX_BASELINE_DAYS`], [`crate::verdict::BASELINE_DAYS`] when absent.
    #[serde(default)]
    pub before_days: Option<i64>,
    /// Compare it with this other release instead.
    #[serde(default)]
    pub with: Option<String>,
}

impl ReportInput {
    /// What the release is compared with, checked.
    fn against(&self) -> Result<Against, Error> {
        let with = self
            .with
            .as_deref()
            .map(str::trim)
            .filter(|w| !w.is_empty());
        match (with, self.before_days) {
            (Some(_), Some(_)) => Err(Error::Invalid(
                "Name either before_days or with, not both.".into(),
            )),
            (Some(w), None) if w.len() > 200 => Err(Error::Invalid(
                "Name a release (200 characters at most).".into(),
            )),
            (Some(w), None) if w == self.release.trim() => Err(Error::Invalid(
                "Name another release than itself in with.".into(),
            )),
            (Some(w), None) => Ok(Against::Release(w.to_owned())),
            (None, Some(d)) if !(1..=MAX_BASELINE_DAYS).contains(&d) => Err(Error::Invalid(
                format!("before_days is 1 to {MAX_BASELINE_DAYS}."),
            )),
            (None, Some(d)) => Ok(Against::Days(d)),
            (None, None) => Ok(Against::default()),
        }
    }
}

/// `releases.report`: one release compared with the days before it, or
/// with another release, in its environment (#1145, D-210): every number
/// before and after, the difference, its interval and both samples, with
/// the release's open finding. No verdict.
pub struct ReleaseReport;

impl Command for ReleaseReport {
    const NAME: &'static str = "releases.report";
    const ACCESS: Access = Access::Read;
    type Input = ReportInput;
    type Output = Report;

    async fn run<H: Host>(host: &H, caller: &Caller, input: ReportInput) -> Result<Report, Error> {
        let env = input
            .environment
            .as_deref()
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .unwrap_or(releases::PRODUCTION)
            .to_owned();
        let release = input.release.trim().to_owned();
        if release.is_empty() || release.len() > 200 {
            return Err(Error::Invalid(
                "Name a release (200 characters at most).".into(),
            ));
        }
        let against = input.against()?;
        let list_input = ListInput {
            project: input.project,
            environment: Some(env.clone()),
        };
        let (r, p) = list(host, caller, &list_input).await?;
        report(host, &p.id, &env, &r, Asked::Now(&release, &against)).await
    }
}

/// `releases.report` for the Releases page (#1368), among the releases `r`
/// that the page lists: `release` against `with`, or against the days before
/// it. The numbers are kept a few minutes, as those of the newest release, and
/// so is a failure.
///
/// # Errors
/// One of the two has no traffic in the environment, or a query failed.
pub async fn report_for_page<H: Host>(
    host: &H,
    project: &str,
    environment: &str,
    r: &Releases,
    release: &str,
    with: Option<&str>,
) -> Result<Report, Error> {
    let input = ReportInput {
        release: release.to_owned(),
        with: with.map(str::to_owned),
        ..ReportInput::default()
    };
    let against = input.against()?;
    let asked = Asked::Kept(release.trim(), &against);
    let key = format!("{environment:?} {release:?} {with:?}");
    let read = report(host, project, environment, r, asked);
    resting(host.query(), project, key, read).await
}

/// The comparison `asked`, with the finding on the release and what is
/// recorded about it.
async fn report<H: Host>(
    host: &H,
    project: &str,
    env: &str,
    r: &Releases,
    asked: Asked<'_>,
) -> Result<Report, Error> {
    let (Asked::Now(release, against) | Asked::Kept(release, against)) = asked else {
        return Err(Error::Invalid("Name a release.".into()));
    };
    let known = |name: &str| {
        r.releases
            .iter()
            .any(|x| x.release == name && x.environment == env && x.events > 0)
    };
    let named = match against {
        Against::Release(w) => Some(w.as_str()),
        Against::Days(_) => None,
    };
    for name in std::iter::once(release).chain(named) {
        if !known(name) {
            return Err(Error::Invalid(format!(
                "No release {name} with traffic in {env} over the last {} days.",
                releases::WINDOW_DAYS
            )));
        }
    }
    let mut report = compare(host, project, env, r, asked)
        .await?
        .ok_or_else(|| Error::Invalid(format!("No release {release} in {env}.")))?;
    report.armed = crate::impact::armed(host.meta(), project, env)
        .into_iter()
        .find(|x| x.release == release)
        .map(|x| x.armed);
    let found = on_releases(host, project, r)?;
    report.finding = findings::on(&found, Kind::Release, release, env).cloned();
    report.notes = Some(crate::release_git::notes(host, project, env, release));
    // The app outcomes behind the features it touched (#1077, D-171).
    let touched: Vec<String> = report
        .notes
        .as_ref()
        .and_then(|n| n.touched.as_ref())
        .map(|t| t.features.iter().map(|f| f.key.clone()).collect())
        .unwrap_or_default();
    if !touched.is_empty()
        && let Some((m, _)) = host.feature_map(project).await
    {
        report.app_outcomes = crate::outcomes::served_by(&m, &touched);
    }
    Ok(report)
}

/// The open findings on the releases of `environment` with traffic, for
/// the write-back pass (#575).
///
/// # Errors
/// The project is unknown, or its releases or findings could not be read.
pub(crate) async fn concluded<H: Host>(
    host: &H,
    project: &str,
    environment: &str,
) -> Result<Vec<Finding>, Error> {
    let input = ListInput {
        project: project.to_owned(),
        environment: Some(environment.to_owned()),
    };
    let (r, p) = list(host, &Caller::default(), &input).await?;
    let mut all = on_releases(host, &p.id, &r)?;
    all.retain(|f| {
        f.environment == environment
            && r.releases
                .iter()
                .any(|x| x.environment == environment && x.release == f.subject && x.events > 0)
    });
    Ok(all)
}

/// The newest release of `environment` with traffic compared with the days
/// before it (#614): what stands beside the finding on it. The
/// server reads it next to the board, with the releases that `long` keeps
/// (D-266), and caches it with it; its finding is put on when the board is
/// served ([`attach_finding`]). A failure is said, not hidden.
pub async fn latest<H: Host>(
    host: &H,
    project: &str,
    environment: &str,
    long: &Long<'_>,
) -> LatestRelease {
    let env = Some(environment.trim())
        .filter(|e| !e.is_empty())
        .unwrap_or(releases::PRODUCTION);
    let compared = async {
        let p = host.project(project).await.ok_or(Error::NotFound)?;
        // The comparison reads nothing of their builds and deploys.
        let r = long.releases(env, "UTC").await.map_err(engine_err)?;
        compare(host, &p.id, env, &r.releases(&[], &[]), Asked::Newest).await
    }
    .await;
    match compared {
        Ok(Some(r)) => LatestRelease::Compared(Box::new(r)),
        Ok(None) => LatestRelease::NoRelease,
        Err(e) => LatestRelease::Unavailable {
            reason: e.to_string(),
        },
    }
}

/// Put the open finding on the board's newest release, or none: read at
/// each serving, so a finding shows without waiting for the next board.
pub fn attach_finding(meta: &openlens_meta::Meta, project: &str, latest: &mut LatestRelease) {
    if let LatestRelease::Compared(r) = latest {
        let found = findings::open(meta, project).unwrap_or_default();
        r.finding = findings::on(&found, Kind::Release, &r.release, &r.environment).cloned();
    }
}
