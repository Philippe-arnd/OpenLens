//! `GET /p/{id}/releases` (#1368): the live release against the one before,
//! or the two asked for (`?release=&with=`), and every release. The list
//! shows whatever happens to the comparison, and does not wait for a long
//! one (D-481).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use openlens_engine::commands::delivery::{DeliveryInput, with_releases};
use openlens_engine::commands::releases::{
    ListInput, Listed, listed, newest_for_page, report_for_page,
};
use openlens_engine::commands::{Caller, Error, Host, actions};
use openlens_engine::releases::{PRODUCTION, Release, Releases, State as Stands};
use openlens_engine::verdict::Report;
use openlens_ui::{ReleasesView, TopRelease};
use serde::Deserialize;

use crate::AppState;
use crate::web::html_page;

/// How long the page waits for the comparison once it has the list. A longer
/// one goes on behind the page and is kept, so the page has it when it is
/// opened again.
const WAIT: Duration = Duration::from_secs(1);

/// What the page is asked: an environment, and the two releases to compare.
#[derive(Deserialize)]
pub(crate) struct Asked {
    #[serde(default)]
    env: Option<String>,
    #[serde(default)]
    release: Option<String>,
    #[serde(default)]
    with: Option<String>,
}

/// `asked`, trimmed; none when empty.
fn named(asked: Option<&String>) -> Option<&str> {
    asked.map(|a| a.trim()).filter(|a| !a.is_empty())
}

/// The releases of `env` with traffic, newest first.
fn with_traffic<'a>(r: &'a Releases, env: &str) -> Vec<&'a Release> {
    let all = r.releases.iter();
    all.filter(|x| x.environment == env && x.events > 0)
        .collect()
}

/// The environment whose releases are compared: the one asked for, else
/// production, else the first one that has traffic. The list has production
/// first.
fn compared_in<'a>(asked: Option<&'a str>, r: &'a Releases) -> &'a str {
    asked.unwrap_or_else(|| {
        let mut all = r.releases.iter();
        all.find(|x| x.events > 0)
            .map_or(PRODUCTION, |x| x.environment.as_str())
    })
}

/// The two releases to compare: those asked for, else the live one (the
/// newest one without a live one) and the one before it.
fn pair<'a>(q: &'a Asked, ours: &[&'a Release]) -> Option<(&'a str, Option<&'a str>)> {
    let live = ours.iter().find(|x| x.state == Stands::Live);
    let release = named(q.release.as_ref())
        .or_else(|| Some(live.or_else(|| ours.first())?.release.as_str()))?;
    let with = named(q.with.as_ref()).or_else(|| {
        let at = ours.iter().position(|x| x.release == release)?;
        let this = ours.get(at)?;
        let before = this.changes.as_ref().and_then(|c| c.with.as_deref());
        before.or_else(|| Some(ours.get(at + 1)?.release.as_str()))
    });
    Some((release, with))
}

/// `GET /p/{id}/releases`.
pub(crate) async fn page(
    _: crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<Asked>,
) -> Response {
    let Some(p) = state.project(&id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let caller = crate::commands::caller(&state, &headers);
    let shell = openlens_ui::waiting_page("Releases", &info(&p), "Reading the releases…");
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, content(state, p, q, caller)).await
}

fn info(p: &openlens_meta::Project) -> openlens_ui::ProjectInfo<'_> {
    openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    }
}

/// The releases `l` with their newest one compared, and the two of `pair`:
/// a release of `environment` and the one it is compared with. It goes on
/// when nobody waits for it any more.
async fn compare(
    state: AppState,
    l: Listed,
    environment: String,
    pair: Option<(String, Option<String>)>,
) -> (Releases, Option<Result<Report, Error>>) {
    let (state, project) = (&state, &l.project);
    let mut r = l.releases;
    let compared = match &pair {
        Some((release, with)) => {
            let with = with.as_deref();
            Some(report_for_page(state, project, &environment, &r, release, with).await)
        }
        None => None,
    };
    if let Err(err) = newest_for_page(state, project, &l.environment, &mut r).await {
        tracing::warn!(project, %err, "the newest release was not compared");
    }
    // Last: it is the heaviest, and nobody waits for it.
    if l.uncounted {
        state.compare_releases(project, &l.environment);
    }
    (r, compared)
}

/// The page, computed now.
async fn content(state: AppState, p: openlens_meta::Project, q: Asked, caller: Caller) -> Response {
    let (state, q) = (&state, &q);
    let asked = named(q.env.as_ref());
    let input = ListInput {
        project: p.id.clone(),
        environment: asked.map(str::to_owned),
    };
    let l = match listed(state, &caller, &input).await {
        Ok(l) => l,
        Err(e) => {
            return html_page(
                StatusCode::BAD_REQUEST,
                openlens_ui::message("Can't show that", &e.to_string()),
            );
        }
    };
    let r = &l.releases;
    let environment = compared_in(asked, r);
    let ours = with_traffic(r, environment);
    let two = pair(q, &ours).map(|(a, b)| (a.to_owned(), b.map(str::to_owned)));
    let nothing = two.is_none();
    let comparing = tokio::spawn(compare(
        state.clone(),
        l.clone(),
        environment.to_owned(),
        two,
    ));
    // The delivery card (#523), read from the same list so the findings
    // that fail its changes (#611) are read once.
    let delivery = DeliveryInput {
        project: p.id.clone(),
        environment: asked.map(str::to_owned),
        days: None,
    };
    let (compared, known, delivery) = tokio::join!(
        tokio::time::timeout(WAIT, comparing),
        crate::explore::environments(state, &p.id, environment),
        with_releases(state, delivery, r),
    );
    let delivery = delivery
        .inspect_err(|err| tracing::warn!(project = %p.id, %err, "the delivery was not read"))
        .ok();
    let (list, compared, late) = match &compared {
        Ok(Ok((list, compared))) => (list, compared.as_ref(), false),
        Ok(Err(err)) => {
            tracing::warn!(project = %p.id, %err, "the comparison of the releases stopped");
            (r, None, false)
        }
        Err(_) => (r, None, true),
    };
    let refused = match compared {
        Some(Err(Error::Invalid(why))) => Some(why.as_str()),
        _ => None,
    };
    let top = match compared {
        None if nothing => TopRelease::Nothing,
        None if late => TopRelease::BeingCompared,
        None => TopRelease::Unread,
        Some(Ok(report)) => TopRelease::Compared(report),
        Some(Err(Error::Invalid(why))) => TopRelease::Refused(why),
        Some(Err(err)) => {
            tracing::warn!(project = %p.id, %err, "two releases were not compared");
            TopRelease::Unread
        }
    };
    let notes = match compared {
        Some(Ok(report)) => notes(state, &p.id, report, &ours),
        _ => Some(Vec::new()),
    };
    let waiting = actions::waiting_on_releases(&state.meta, &p.id, environment)
        .inspect_err(
            |err| tracing::warn!(project = %p.id, %err, "the decisions on releases were not read"),
        )
        .ok();
    // The environments to choose from: those of the filter bars, and those
    // of the releases when they cannot be read.
    let known = known.unwrap_or_default();
    let listed = r.releases.iter().map(|x| x.environment.clone());
    let environments: BTreeSet<String> = known
        .into_iter()
        .chain(listed)
        .chain(asked.map(str::to_owned))
        .collect();
    let environments: Vec<String> = environments.into_iter().collect();
    let map = state.feature_map(&p.id).await;
    let names: BTreeMap<String, String> = map
        .into_iter()
        .flat_map(|(m, _)| m.features)
        .map(|f| (f.key, f.name))
        .collect();
    let status = if refused.is_some() {
        StatusCode::BAD_REQUEST
    } else {
        StatusCode::OK
    };
    html_page(
        status,
        openlens_ui::releases(
            &info(&p),
            &ReleasesView {
                list,
                asked,
                environments: &environments,
                environment,
                top,
                notes: notes.as_deref(),
                waiting: waiting.as_ref(),
                names: &names,
                delivery: delivery.as_ref(),
            },
        ),
    )
}

/// The notes of the timeline in one of the two periods compared, oldest
/// first: what somebody wrote about these days; none when they cannot be
/// read.
fn notes(
    state: &AppState,
    project: &str,
    report: &Report,
    ours: &[&Release],
) -> Option<Vec<(String, String)>> {
    let day = |at: &str| at.get(..10).unwrap_or(at).to_owned();
    let this = ours.iter().find(|x| x.release == report.release);
    let this = this.map(|x| (day(&x.first_seen), day(&x.last_seen)));
    let before = report.baseline.as_ref();
    let before = before.map(|b| (day(&b.from), day(&b.to)));
    let periods: Vec<(String, String)> = this.into_iter().chain(before).collect();
    let Some(since) = periods.iter().map(|(from, _)| from).min() else {
        return Some(Vec::new());
    };
    let all = state
        .meta
        .notes(project, since)
        .inspect_err(|err| tracing::warn!(project, %err, "the notes were not read"))
        .ok()?;
    let mut out: Vec<(String, String)> = all
        .into_iter()
        .map(|(_, day, _, _, text)| (day, text))
        .filter(|(day, _)| periods.iter().any(|(from, to)| from <= day && day <= to))
        .collect();
    out.reverse();
    Some(out)
}
