//! `GET /p/{id}/releases` (#1368): the live release against the one before,
//! or the two asked for (`?release=&with=`), and every release. The list
//! shows whatever happens to the comparison, and does not wait for a long
//! one (D-481).

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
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
/// one goes on without the page ([`crate::boards::finish_comparison`]) and is
/// kept, so the page has it when it is opened again.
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

/// What two reads gave in time, one after the other.
struct Soon<A, B> {
    first: Option<A>,
    second: Option<B>,
    /// What is left to do for the next page.
    rest: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
}

/// What `first`, then `second`, give within `wait`. The first is handed over
/// as soon as it is there, even when the second is late.
async fn soon<A, B>(
    wait: Duration,
    first: impl Future<Output = A> + Send + 'static,
    second: impl Future<Output = B> + Send + 'static,
) -> Soon<A, B>
where
    A: Send + 'static,
    B: Send + 'static,
{
    let end = tokio::time::Instant::now() + wait;
    let (mut first, mut second) = (Box::pin(first), Box::pin(second));
    let Ok(a) = tokio::time::timeout_at(end, &mut first).await else {
        return Soon {
            first: None,
            second: None,
            rest: Some(Box::pin(async move {
                first.await;
                second.await;
            })),
        };
    };
    match tokio::time::timeout_at(end, &mut second).await {
        Ok(b) => Soon {
            first: Some(a),
            second: Some(b),
            rest: None,
        },
        Err(_) => Soon {
            first: Some(a),
            second: None,
            rest: Some(Box::pin(async move {
                second.await;
            })),
        },
    }
}

/// The two releases of `pair` compared: a release of `environment`, and the
/// one it is compared with.
async fn two_compared(
    state: AppState,
    l: Listed,
    environment: String,
    pair: Option<(String, Option<String>)>,
) -> Option<Result<Report, Error>> {
    let (release, with) = pair?;
    let (r, with) = (&l.releases, with.as_deref());
    Some(report_for_page(&state, &l.project, &environment, r, &release, with).await)
}

/// The releases `l`, with their newest one compared.
async fn newest_compared(state: AppState, l: Listed) -> Releases {
    let (project, mut r) = (&l.project, l.releases);
    if let Err(err) = newest_for_page(&state, project, &l.environment, &mut r).await {
        tracing::warn!(project, %err, "the newest release was not compared");
    }
    // Last: it is the heaviest, and nobody waits for it.
    if l.uncounted {
        state.compare_releases(project, &l.environment);
    }
    r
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
    let comparing = soon(
        WAIT,
        two_compared(state.clone(), l.clone(), environment.to_owned(), two),
        newest_compared(state.clone(), l.clone()),
    );
    // The delivery card (#523), read from the same list so the findings
    // that fail its changes (#611) are read once.
    let delivery = DeliveryInput {
        project: p.id.clone(),
        environment: asked.map(str::to_owned),
        days: None,
    };
    let (compared, known, delivery) = tokio::join!(
        comparing,
        crate::explore::environments(state, &p.id, environment),
        with_releases(state, delivery, r),
    );
    let delivery = delivery
        .inspect_err(|err| tracing::warn!(project = %p.id, %err, "the delivery was not read"))
        .ok();
    if let Some(rest) = compared.rest {
        // None when another one of the project runs: the next page tries.
        let _ = crate::boards::finish_comparison(&state.boards, &p.id, rest);
    }
    let latest_late = compared.second.is_none();
    let list = compared.second.as_ref().unwrap_or(r);
    let late = compared.first.is_none();
    let compared = compared.first.as_ref().and_then(Option::as_ref);
    let refused = match compared {
        Some(Err(Error::Invalid(why))) => Some(why.as_str()),
        _ => None,
    };
    let top = match compared {
        None if !late || nothing => TopRelease::Nothing,
        None => TopRelease::BeingCompared,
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
                latest_late,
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// D-481: a comparison that is there is shown, though the page does not
    /// wait for what comes after it.
    #[tokio::test]
    async fn what_is_ready_does_not_wait_for_the_rest() {
        let wait = Duration::from_millis(20);
        let both = soon(wait, async { 1 }, async { 2 }).await;
        assert_eq!((both.first, both.second), (Some(1), Some(2)));
        assert!(both.rest.is_none());

        let (go, gone) = tokio::sync::oneshot::channel::<()>();
        let one = soon(wait, async { 1 }, gone).await;
        assert_eq!(one.first, Some(1));
        assert!(one.second.is_none());
        assert!(go.send(()).is_ok(), "the second one still runs");
        one.rest.unwrap().await;

        let none = soon(wait, std::future::pending::<()>(), async { 2 }).await;
        assert!(none.first.is_none() && none.second.is_none());
        assert!(none.rest.is_some());
    }
}
