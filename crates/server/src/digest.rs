//! Weekly digest: `GET /api/projects/{id}/digest` (JSON + Markdown), the
//! dashboard page, and the optional Monday email (D-016).
//!
//! Email is sent only when `OPENLENS_SMTP_URL` is set, `smtps://` with a
//! user and port 465 or `smtp://` with port 587 (STARTTLS), and an address
//! to send from: `OPENLENS_DIGEST_FROM`, else the first of
//! `OPENLENS_DIGEST_TO`. It goes to that list, for every project, and to
//! each person who asked for a project on its Digest page (#1446, D-436).
//! On Mondays from 07:00 UTC, at most once a week: one email when one
//! project had users in the last two weeks, and one email with a section
//! per project, in the portfolio's order, when several did (#717, D-118).
//! A recipient who owns features gets their own copy, which opens with them
//! (#1113, D-206). An email that fails is tried again over the next hours,
//! a few times at most.
//!
//! A digest covers a calendar week, Monday to Sunday in UTC (D-435): the
//! last full one, or the one `?week=` names by its Monday. The email of a
//! Monday covers the week that ended the day before.
//!
//! `GET /api/digest` is the digest of every project the caller may see:
//! one project's digest when they see one, a section per project when
//! they see several.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Datelike, Timelike, Utc};
use openlens_engine::Week;
use openlens_engine::commands::releases::{List, ListInput};
use openlens_engine::commands::{Caller, Command};
use openlens_meta::{Meta, MetaError};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{AppState, auth};

/// The digest of a project over `week`, else over its latest one, computed
/// now.
pub(crate) async fn compute(
    state: &AppState,
    project: &openlens_meta::Project,
    base: &str,
    week: Option<Week>,
) -> Result<(openlens_engine::Digest, String), openlens_engine::EngineError> {
    let week = match week {
        Some(week) => week,
        None => Week::latest(&state.query, &project.id).await?,
    };
    let map = crate::load_map(state, &project.id).await;
    let mut d = openlens_engine::digest(
        &state.query,
        &project.id,
        map.as_ref().map(|(m, v)| (m, *v)),
        &week,
    )
    .await?;
    // A map push inside the two weeks compared is not a change in use
    // (#1001): the stored versions say which tasks it added or changed.
    let meta = state.meta.clone();
    let id = project.id.clone();
    let history =
        tokio::task::spawn_blocking(move || openlens_engine::inforce::history(&meta, &id))
            .await
            .unwrap_or_default();
    openlens_engine::mark_map_changes(
        &mut d,
        map.as_ref().map(|(m, v)| (m, *v)),
        &history,
        week.whole_end(),
    );
    // Where the goals stand is known for now only.
    if !week.past() {
        match openlens_engine::commands::goals::snapshot(&state.meta, &project.id) {
            Ok((missed, goals)) => {
                d.goals = goals;
                d.objectives_missed = missed;
            }
            Err(_) => d.goals_unread = true,
        }
    }
    // The week's production releases with the findings on them (#522, #1145);
    // the digest still goes out when they cannot be read.
    let input = ListInput {
        project: project.id.clone(),
        environment: Some("production".into()),
    };
    let releases = List::run(state, &Caller::default(), input).await.ok();
    if let Some(r) = &releases {
        d.releases = openlens_engine::release_lines(r, week.whole_end());
        d.release_week = openlens_engine::release_week(r, week.whole_end());
    } else {
        d.unread.push("the releases".to_owned());
    }
    // What the owner and their agent concluded (#1148, D-212), with what
    // changed since when the releases could be read.
    let (meta, id) = (state.meta.clone(), project.id.clone());
    let production = openlens_engine::releases::PRODUCTION;
    let mut said = tokio::task::spawn_blocking(move || {
        openlens_engine::analysed::read(&meta, &id, production)
    })
    .await
    .unwrap_or_else(|e| openlens_engine::analysed::Analysed {
        unavailable: Some(e.to_string()),
        ..Default::default()
    });
    if let Some(r) = &releases {
        let seen: Vec<(String, String)> = r
            .releases
            .iter()
            .filter(|x| x.environment == production && x.events > 0)
            .map(|x| (x.release.clone(), x.first_seen.clone()))
            .collect();
        openlens_engine::findings::set_changed(&mut said.findings, production, &seen, &r.timezone);
    }
    d.set_findings(said, week.whole_end());
    // The measures (#1444), the frictions, accounts and feedback (#1064).
    openlens_engine::digest_week::add_week(state, &project.id, &mut d).await;
    let md =
        openlens_engine::digest_markdown(&project.name, &format!("{base}/p/{}", project.id), &d);
    Ok((d, md))
}

/// The caller's projects in the portfolio's order (#717).
pub(crate) async fn ordered(
    state: &AppState,
    caller: &Caller,
) -> Result<Vec<openlens_meta::Project>, String> {
    use openlens_engine::commands::portfolio::{Get, GetInput};
    let rows = Get::run(state, caller, GetInput::default())
        .await
        .map_err(|e| e.to_string())?;
    let meta = state.meta.clone();
    let all = tokio::task::spawn_blocking(move || meta.projects())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    Ok(rows
        .projects
        .iter()
        .filter_map(|r| all.iter().find(|p| p.id == r.project).cloned())
        .collect())
}

/// The digest of several projects (#717), one section each in the order
/// given; a project whose digest fails says why in its section.
pub(crate) async fn compute_many(
    state: &AppState,
    projects: &[openlens_meta::Project],
    base: &str,
    week: Option<Week>,
) -> (Vec<(String, openlens_engine::Digest)>, String) {
    let mut done = Vec::new();
    for p in projects {
        let d = compute(state, p, base, week).await.map(|(d, _)| d);
        done.push((p, d));
    }
    let urls: Vec<String> = done
        .iter()
        .map(|(p, _)| format!("{base}/p/{}", p.id))
        .collect();
    let sections: Vec<openlens_engine::DigestSection<'_>> = done
        .iter()
        .zip(&urls)
        .map(|((p, d), url)| openlens_engine::DigestSection {
            name: &p.name,
            board_url: url,
            digest: d.as_ref().map_err(ToString::to_string),
        })
        .collect();
    let md = openlens_engine::digests_markdown(&format!("{base}/portfolio"), &sections);
    let digests = done
        .into_iter()
        .filter_map(|(p, d)| Some((p.id.clone(), d.ok()?)))
        .collect();
    (digests, md)
}

/// The query of a digest.
#[derive(Deserialize)]
pub(crate) struct DigestQuery {
    /// The week, by its Monday.
    pub(crate) week: Option<String>,
}

impl DigestQuery {
    /// The week asked for, if any; else why it is refused.
    pub(crate) fn week(&self) -> Result<Option<Week>, String> {
        let asked = self.week.as_deref().filter(|w| !w.trim().is_empty());
        asked.map(Week::asked).transpose()
    }
}

/// `GET /api/digest` (#717): the digest of every project the caller may
/// see, one section per project in the portfolio's order; the project's
/// own digest when they see only one.
pub(crate) async fn api_all(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<DigestQuery>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let week = match q.week() {
        Ok(week) => week,
        Err(why) => return crate::apierr::json(StatusCode::BAD_REQUEST, why),
    };
    let caller = crate::commands::caller(&state, &headers);
    let projects = match ordered(&state, &caller).await {
        Ok(p) => p,
        Err(e) => return crate::apierr::json(StatusCode::SERVICE_UNAVAILABLE, e),
    };
    let base = crate::public_url(&headers);
    match projects.as_slice() {
        [] => crate::apierr::json(StatusCode::NOT_FOUND, "no project"),
        [p] => match compute(&state, p, &base, week).await {
            Ok((d, md)) => {
                Json(json!({ "project": p.id, "digest": d, "markdown": md })).into_response()
            }
            Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
        },
        many => {
            let (digests, md) = compute_many(&state, many, &base, week).await;
            let sections: Vec<serde_json::Value> = many
                .iter()
                .map(|p| {
                    let d = digests.iter().find(|(id, _)| *id == p.id).map(|(_, d)| d);
                    json!({
                        "project": p.id,
                        "name": p.name,
                        "digest": d,
                        "available": d.is_some(),
                    })
                })
                .collect();
            Json(json!({ "projects": sections, "markdown": md })).into_response()
        }
    }
}

/// `GET /api/projects/{id}/digest[?week=]`.
pub(crate) async fn api(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<DigestQuery>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let week = match q.week() {
        Ok(week) => week,
        Err(why) => return crate::apierr::json(StatusCode::BAD_REQUEST, why),
    };
    let meta = state.meta.clone();
    let Ok(Ok(Some(p))) = tokio::task::spawn_blocking(move || meta.project(&id)).await else {
        return crate::apierr::json(StatusCode::NOT_FOUND, "unknown project");
    };
    match compute(&state, &p, &crate::public_url(&headers), week).await {
        Ok((d, md)) => Json(json!({ "digest": d, "markdown": md })).into_response(),
        Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

/// Email settings, read from the environment (all optional).
pub(crate) struct Mail {
    pub(crate) url: String,
    pub(crate) to: Vec<String>,
    pub(crate) from: String,
}

/// What the audit log says of a person's choice; its actor says whose.
pub(crate) const OWN: &str = "the weekly digest by email, for themselves";

/// The settings, when the server can send: a mail server and an address to
/// send from. The list may be empty.
fn mail_settings() -> Option<Mail> {
    let url = smtp_url()?;
    let to: Vec<String> = std::env::var("OPENLENS_DIGEST_TO")
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_owned())
        .filter(|s| s.contains('@'))
        .collect();
    let from = std::env::var("OPENLENS_DIGEST_FROM")
        .ok()
        .filter(|s| s.contains('@'))
        .or_else(|| to.first().cloned())?;
    Some(Mail { url, to, from })
}

fn smtp_url() -> Option<String> {
    let url = std::env::var("OPENLENS_SMTP_URL").ok();
    url.filter(|s| !s.is_empty())
}

/// The addresses the settings send the weekly digest to; nobody when it is
/// not sent.
pub(crate) fn recipients() -> Vec<String> {
    mail_settings().map(|m| m.to).unwrap_or_default()
}

/// Whether the weekly digest can be emailed.
pub(crate) fn readiness() -> openlens_engine::commands::digest::Mail {
    use openlens_engine::commands::digest::Mail;
    match (smtp_url(), mail_settings()) {
        (None, _) => Mail::NoServer,
        (Some(_), None) => Mail::NoSender,
        (Some(_), Some(_)) => Mail::Ready,
    }
}

/// Called by the background loop: send this week's digests when it is time.
pub(crate) async fn maybe_send(state: &AppState) {
    if let Some(mail) = mail_settings() {
        Box::pin(send_week(state, &mail, Utc::now())).await;
    }
}

/// The setting naming the last week whose digest is done.
const SENT: &str = "digest_sent_week";
/// The setting holding the [`Turn`] of the week under way.
const TURN: &str = "digest_turn";
/// Times a week's digest is tried. With [`Turn::due`] the last one is about
/// five hours after the first: a mail server that is down for the morning
/// loses nothing, and one that takes an email and answers an error cannot
/// make us send it all day.
const TRIES: u32 = 6;

/// The tries at one week's digest, stored before each one.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Turn {
    week: String,
    tries: u32,
    /// When the last try started (Unix seconds).
    at: i64,
    /// Who got it already, as short hashes: a new try leaves them out.
    got: Vec<String>,
}

impl Turn {
    /// Whether a new try is due: 10 minutes after the first, then twice as
    /// long each time (a minute less, since the job runs every 10 minutes).
    fn due(&self, now: i64) -> bool {
        self.tries == 0 || now - self.at >= (600_i64 << (self.tries - 1).min(TRIES)) - 60
    }

    /// Start a try at `week`'s digest and store it; none when the week is
    /// done, given up, or not due yet.
    ///
    /// # Errors
    /// The store: then nothing may be sent, since what was sent could not
    /// be known the next time.
    fn begin(meta: &Meta, week: &str, now: i64) -> Result<Option<Self>, MetaError> {
        if meta.setting(SENT)?.as_deref() == Some(week) {
            return Ok(None);
        }
        let mut turn = meta
            .setting(TURN)?
            .and_then(|j| serde_json::from_str::<Self>(&j).ok())
            .filter(|t| t.week == week)
            .unwrap_or_else(|| Self {
                week: week.to_owned(),
                ..Self::default()
            });
        if turn.tries >= TRIES || !turn.due(now) {
            return Ok(None);
        }
        turn.tries += 1;
        turn.at = now;
        meta.set_setting(TURN, &turn.json())?;
        Ok(Some(turn))
    }

    fn json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// Store a setting off the async threads; a failure is logged.
async fn store(state: &AppState, key: &'static str, value: String) {
    let meta = state.meta.clone();
    match tokio::task::spawn_blocking(move || meta.set_setting(key, &value)).await {
        Ok(Ok(())) => {}
        Ok(Err(err)) => tracing::warn!(key, %err, "weekly digest: progress not stored"),
        Err(err) => tracing::warn!(key, %err, "weekly digest: progress not stored"),
    }
}

/// A project of the email, with its digest and that digest's Markdown;
/// none when it could not be computed.
type Row = (
    openlens_meta::Project,
    Option<(openlens_engine::Digest, String)>,
);

/// The active users of `digests`, for a subject: of the week, or of a day of
/// it with anonymous users (D-322). Nothing when some projects count one and
/// some the other: their sum is neither. The averages are added up before
/// they are rounded: three projects with half a user a day each have two, and
/// not three.
fn active(digests: &[&openlens_engine::Digest]) -> String {
    let each = |d: &&openlens_engine::Digest| d.users.average.unwrap_or(d.users.now as f64);
    let users = openlens_engine::population::whole(digests.iter().map(each).sum());
    let daily = digests.iter().filter(|d| d.population.is_some()).count();
    match daily {
        0 => format!(" ({users} active people)"),
        n if n == digests.len() => format!(" ({users} active people a day)"),
        _ => String::new(),
    }
}

/// The subject, with the day `week` starts on, and body of the week's email;
/// none without a project. A project whose digest could not be computed is
/// named.
fn letter(rows: &[&Row], base: &str, week: &str) -> Option<(String, String)> {
    match rows {
        [] => None,
        [(p, Some((d, md)))] => Some((
            format!("{}: your week of {week}{}", p.name, active(&[d])),
            md.clone(),
        )),
        [(p, None)] => Some((
            format!("{}: your week of {week} could not be computed", p.name),
            format!(
                "# {}: your week\n\nIt could not be computed.\n\nOpen the board: {base}/p/{}\n",
                p.name, p.id
            ),
        )),
        many => {
            // One email, a section per project, in the portfolio's order
            // (#717, D-118).
            let urls: Vec<String> = many
                .iter()
                .map(|(p, _)| format!("{base}/p/{}", p.id))
                .collect();
            let sections: Vec<openlens_engine::DigestSection<'_>> = many
                .iter()
                .zip(&urls)
                .map(|((p, got), url)| openlens_engine::DigestSection {
                    name: &p.name,
                    board_url: url,
                    digest: got
                        .as_ref()
                        .map(|(d, _)| d)
                        .ok_or_else(|| "its digest could not be computed".to_owned()),
                })
                .collect();
            let md = openlens_engine::digests_markdown(&format!("{base}/portfolio"), &sections);
            let read: Vec<&openlens_engine::Digest> = many
                .iter()
                .filter_map(|(_, got)| got.as_ref().map(|(d, _)| d))
                .collect();
            let subject = format!(
                "Your week of {week} across {} projects{}",
                many.len(),
                active(&read)
            );
            Some((subject, md))
        }
    }
}

/// Who asked for the digest of each project of `ids` and may read it now.
/// None when it cannot be read and a later pass can still try; the last
/// pass goes on with the settings' list alone.
async fn readers(
    state: &AppState,
    ids: Vec<String>,
    last: bool,
) -> Option<Vec<Vec<openlens_meta::User>>> {
    use openlens_engine::commands::digest::readers;
    let (meta, n) = (state.meta.clone(), ids.len());
    let read = tokio::task::spawn_blocking(move || {
        let each = ids.iter().map(|id| readers(&meta, id));
        each.collect::<Result<Vec<_>, _>>()
    });
    let why = match read.await {
        Ok(Ok(all)) => return Some(all),
        Ok(Err(err)) => err.to_string(),
        Err(err) => err.to_string(),
    };
    tracing::warn!(last, %why, "weekly digest: who asked for it cannot be read");
    last.then(|| vec![Vec::new(); n])
}

/// An email to write: who gets it, and which of the projects it is about.
#[derive(Debug, PartialEq, Eq)]
struct Parcel {
    to: Vec<String>,
    rows: Vec<usize>,
}

/// The emails of the week: one to the settings' list `to`, about every
/// project, and one to each other person, about those they asked for
/// (`asked`, per project). Nobody gets two, and no person reads the address
/// of another.
fn parcels(to: &[String], asked: &[Vec<openlens_meta::User>]) -> Vec<Parcel> {
    let mut out = Vec::new();
    if !to.is_empty() {
        out.push(Parcel {
            to: to.to_vec(),
            rows: (0..asked.len()).collect(),
        });
    }
    let mut each: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (k, who) in asked.iter().enumerate() {
        for u in who {
            if !openlens_engine::owners::receives(u, to) {
                each.entry(&u.email).or_default().push(k);
            }
        }
    }
    out.extend(each.into_iter().map(|(email, rows)| Parcel {
        to: vec![email.to_owned()],
        rows,
    }));
    out
}

/// Send the digest of `now`'s week when it is due. What fails is tried
/// again by a later pass, [`TRIES`] times at most, for the recipients who
/// did not get it.
pub(crate) async fn send_week(state: &AppState, mail: &Mail, now: DateTime<Utc>) {
    if now.weekday() != chrono::Weekday::Mon || now.hour() < 7 {
        return;
    }
    let week = format!("{}-W{:02}", now.iso_week().year(), now.iso_week().week());
    let (meta, w) = (state.meta.clone(), week.clone());
    let begun = tokio::task::spawn_blocking(move || Turn::begin(&meta, &w, now.timestamp())).await;
    let mut turn = match begun {
        Ok(Ok(Some(turn))) => turn,
        Ok(Ok(None)) => return,
        Ok(Err(err)) => {
            tracing::warn!(%err, "weekly digest not sent: the store does not answer; will retry");
            return;
        }
        Err(err) => {
            tracing::warn!(%err, "weekly digest not sent; will retry");
            return;
        }
    };
    let last = turn.tries >= TRIES;
    let meta = state.meta.clone();
    let Ok(Ok(projects)) = tokio::task::spawn_blocking(move || meta.projects()).await else {
        tracing::warn!(last, "weekly digest not sent: the projects cannot be read");
        return;
    };
    let base = crate::fixed_public_url().unwrap_or_else(|| "http://localhost:8686".into());
    // In the portfolio's order. The install's recipients
    // (`OPENLENS_DIGEST_TO`) get every project, a person the ones they chose.
    let mut projects = ordered(state, &Caller::default()).await.unwrap_or(projects);
    if mail.to.is_empty() {
        let ids = projects.iter().map(|p| p.id.clone()).collect();
        let Some(asked) = readers(state, ids, last).await else {
            return;
        };
        let mut asked = asked.iter();
        projects.retain(|_| asked.next().is_some_and(|who| !who.is_empty()));
    }
    let mut rows: Vec<Row> = Vec::new();
    for p in projects {
        match compute(state, &p, &base, Some(Week::last_full(now))).await {
            Ok((d, _)) if d.users.now == 0 && d.users.before == 0 => {}
            Ok(got) => rows.push((p, Some(got))),
            Err(err) => {
                tracing::warn!(project = %p.id, %err, "weekly digest: a project not computed");
                rows.push((p, None));
            }
        }
    }
    if !last && !rows.is_empty() && rows.iter().all(|(_, got)| got.is_none()) {
        tracing::warn!("weekly digest not sent: no project could be computed; will retry");
        return;
    }
    // Who may read each project is read here, once the digests are computed,
    // since that takes a while.
    let ids = rows.iter().map(|(p, _)| p.id.clone()).collect();
    let Some(asked) = readers(state, ids, last).await else {
        return;
    };
    let mut parcels = parcels(&mail.to, &asked);
    for x in &mut parcels {
        x.to.retain(|t| !turn.got.contains(&crate::short_hash(t)));
    }
    // The features each recipient owns come first in their copy.
    let mut news = Vec::new();
    for (k, (p, got)) in rows.iter().enumerate() {
        let of = parcels.iter().filter(|x| x.rows.contains(&k));
        let to: Vec<String> = of.flat_map(|x| x.to.iter().cloned()).collect();
        news.push(match got {
            Some((d, _)) => {
                let yours = openlens_engine::owners::news(state, &p.id, &to, d, &base);
                Box::pin(yours).await
            }
            None => BTreeMap::new(),
        });
    }
    let (mut sent, mut failed) = (0, 0);
    let monday = openlens_ui::day_words(Week::last_full(now).days().0);
    for x in parcels.iter().filter(|x| !x.to.is_empty()) {
        let about: Vec<&Row> = x.rows.iter().filter_map(|k| rows.get(*k)).collect();
        let Some((subject, md)) = letter(&about, &base, &monday) else {
            continue;
        };
        let news: Vec<_> = x
            .rows
            .iter()
            .filter_map(|k| Some((rows.get(*k)?.0.name.clone(), news.get(*k)?.clone())))
            .collect();
        for (to, body) in openlens_engine::owners::copies(&x.to, &md, &news) {
            // The settings' list comes first, and only when there is one.
            let why = why(to.iter().any(|t| mail.to.contains(t)));
            let parts: Vec<openlens_ui::EmailPart<'_>> = about
                .iter()
                .zip(&news)
                .map(|((p, got), (_, by))| openlens_ui::EmailPart {
                    id: &p.id,
                    name: &p.name,
                    digest: got.as_ref().map(|(d, _)| d),
                    // Who owns nothing shares an email, and is not in `by`.
                    yours: to.first().and_then(|t| by.get(t)),
                })
                .collect();
            let html = openlens_ui::email_html(&openlens_ui::EmailView {
                base: &base,
                parts: &parts,
                why,
            });
            let pages: String = parts
                .iter()
                .map(|x| format!("{base}/p/{}/digest\n", x.id))
                .collect();
            let body = format!("{body}\n{why}\n{pages}");
            let done = send_mail(&mail.url, &mail.from, &to, &subject, &body, Some(html)).await;
            if let Err(err) = done {
                tracing::warn!(%err, "digest email failed");
                failed += 1;
            } else {
                sent += 1;
                turn.got.extend(to.iter().map(|t| crate::short_hash(t)));
                store(state, TURN, turn.json()).await;
            }
        }
    }
    if failed == 0 {
        store(state, SENT, week).await;
        tracing::info!(sent, "weekly digests sent");
    } else if last {
        tracing::error!(sent, failed, "weekly digest given up for this week");
    } else {
        tracing::warn!(
            sent,
            failed,
            "weekly digest not sent to everyone; will retry"
        );
    }
}

/// Why somebody gets the email, and where it stops.
const fn why(by_settings: bool) -> &'static str {
    if by_settings {
        "You get this email because your address is in the settings of the server (OPENLENS_DIGEST_TO). Whoever runs the server can take it out."
    } else {
        "You get this email because you asked for it. You can turn it off on the Digest page of each project."
    }
}

/// SMTP URL and sender for sign-in emails, when email is configured: the
/// sender is `OPENLENS_DIGEST_FROM`, or the first digest recipient.
pub(crate) fn login_mail() -> Option<(String, String)> {
    mail_settings().map(|m| (m.url, m.from))
}

/// Why an email was not sent.
#[derive(Debug)]
pub(crate) struct MailError {
    /// Why, in words that hold no address: what can be stored and shown.
    pub(crate) reason: String,
    /// What the mail server answered.
    pub(crate) status: Option<u16>,
    /// The whole error, for the server's own output. It can name an address.
    full: String,
}

impl MailError {
    fn new(reason: &str, full: impl std::fmt::Display) -> Self {
        Self {
            reason: reason.to_owned(),
            status: None,
            full: full.to_string(),
        }
    }

    fn sending(e: &lettre::transport::smtp::Error) -> Self {
        let status = e.status().and_then(|c| c.to_string().parse().ok());
        let reason = if let Some(code) = status {
            format!("The mail server refused it ({code}).")
        } else if e.is_timeout() {
            "The mail server did not answer in time.".to_owned()
        } else if e.is_tls() {
            "The secure connection to the mail server failed.".to_owned()
        } else {
            "The mail server could not be reached, or its answer was not understood.".to_owned()
        };
        Self {
            reason,
            status,
            full: e.to_string(),
        }
    }
}

impl std::fmt::Display for MailError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.full)
    }
}

/// Send an email: `body` as plain text, and beside it `html` when given,
/// for the mail programs that show it.
pub(crate) async fn send_mail(
    url: &str,
    from: &str,
    to: &[String],
    subject: &str,
    body: &str,
    html: Option<String>,
) -> Result<(), MailError> {
    use lettre::message::{Mailbox, MultiPart, header::ContentType};
    use lettre::{Message, SmtpTransport, Transport};
    let from = from
        .parse::<Mailbox>()
        .map_err(|e| MailError::new("The sender's address is not valid.", format!("from: {e}")))?;
    let mut b = Message::builder().from(from).subject(subject);
    for t in to {
        b = b.to(t.parse::<Mailbox>().map_err(|e| {
            MailError::new(
                "The address of a recipient is not valid.",
                format!("to: {e}"),
            )
        })?);
    }
    let body = body.to_owned();
    let msg = match html {
        Some(html) => b.multipart(MultiPart::alternative_plain_html(body, html)),
        None => b.header(ContentType::TEXT_PLAIN).body(body),
    };
    let msg = msg.map_err(|e| MailError::new("The email could not be written.", e))?;
    let url = url.to_owned();
    tokio::task::spawn_blocking(move || {
        // A server that accepts and never answers gives up after 30 s,
        // instead of holding a blocking thread for lettre's default (#311).
        let transport = SmtpTransport::from_url(&url)
            .map_err(|e| MailError::new("The address of the mail server is not valid.", e))?
            .timeout(Some(std::time::Duration::from_secs(30)))
            .build();
        transport
            .send(&msg)
            .map(|_| ())
            .map_err(|e| MailError::sending(&e))
    })
    .await
    .map_err(|e| MailError::new("The server stopped while it sent the email.", e))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str) -> openlens_meta::Project {
        openlens_meta::Project {
            id: name.to_lowercase(),
            name: name.to_owned(),
            api_key: "pk".into(),
        }
    }

    #[test]
    fn a_project_whose_digest_failed_is_named_in_the_email() {
        let got = Some((openlens_engine::Digest::default(), "# Shop".to_owned()));
        let (shop, blog) = ((project("Shop"), got), (project("Blog"), None));
        let (_, md) = letter(&[&shop, &blog], "https://x", "21 December").unwrap();
        assert!(md.contains("## Blog") && md.contains("could not be computed"));
        let (subject, _) = letter(&[&blog], "https://x", "21 December").unwrap();
        assert!(subject.contains("Blog"));
        assert!(letter(&[], "https://x", "21 December").is_none());
    }

    /// Three apps with 3 or 4 users a week are three half users a day: 2 in
    /// all, and not the 3 that their rounded averages add up to.
    #[test]
    fn the_subject_adds_up_the_averages_before_they_are_rounded() {
        let row = || {
            let mut d = openlens_engine::Digest::default();
            (d.users.now, d.users.average) = (1, Some(0.5));
            d.population = Some(openlens_engine::population::Population {
                people: Some(0),
                share_of_daily_users: None,
                note: String::new(),
            });
            (project("Shop"), Some((d, String::new())))
        };
        let (subject, _) = letter(&[&row(), &row(), &row()], "https://x", "21 December").unwrap();
        assert_eq!(
            subject,
            "Your week of 21 December across 3 projects (2 active people a day)"
        );
    }

    /// With anonymous users, the number of the week is one of a day (D-322):
    /// the subject says it, as the text does.
    #[test]
    fn the_subject_says_whether_its_users_are_those_of_a_day() {
        let shop = |daily: bool| {
            let mut d = openlens_engine::Digest::default();
            d.users.now = 7;
            d.population = daily.then(|| openlens_engine::population::Population {
                people: Some(0),
                share_of_daily_users: None,
                note: String::new(),
            });
            (project("Shop"), Some((d, String::new())))
        };
        let subject = |rows: &[Row]| {
            let rows: Vec<&Row> = rows.iter().collect();
            letter(&rows, "https://x", "21 December").unwrap().0
        };
        assert_eq!(
            subject(&[shop(false)]),
            "Shop: your week of 21 December (7 active people)"
        );
        assert_eq!(
            subject(&[shop(true)]),
            "Shop: your week of 21 December (7 active people a day)"
        );
        assert_eq!(
            subject(&[shop(true), shop(true)]),
            "Your week of 21 December across 2 projects (14 active people a day)"
        );
        assert_eq!(
            subject(&[shop(true), shop(false)]),
            "Your week of 21 December across 2 projects",
            "no sum of a day and a week"
        );
    }

    #[test]
    fn a_person_gets_one_email_about_the_projects_they_chose() {
        let meta = Meta::in_memory().unwrap();
        let person = |name: &str| {
            let email = format!("{name}\u{40}example.com");
            meta.upsert_user(&email, "viewer", None).unwrap()
        };
        let (ana, bo) = (person("ana"), person("bo"));
        let asked = [vec![ana.clone(), bo.clone()], vec![], vec![ana.clone()]];
        let mail = |to: &[&String], rows: &[usize]| Parcel {
            to: to.iter().map(|t| (*t).clone()).collect(),
            rows: rows.to_vec(),
        };
        assert_eq!(
            parcels(&[], &asked),
            [mail(&[&ana.email], &[0, 2]), mail(&[&bo.email], &[0])]
        );
        // Ana is in the server's list too: one email, about every project.
        let list = format!("Ana <{}>", ana.email.to_uppercase());
        assert_eq!(
            parcels(std::slice::from_ref(&list), &asked),
            [mail(&[&list], &[0, 1, 2]), mail(&[&bo.email], &[0])]
        );
        assert!(parcels(&[], &[vec![]]).is_empty());
    }

    #[test]
    fn a_week_is_tried_a_few_times_and_never_without_its_mark() {
        let meta = Meta::in_memory().unwrap();
        let start = 1_800_000_000;
        // Every 10 minutes from 7:00 to midnight.
        let tries = (0..102)
            .filter(|k| Turn::begin(&meta, "w1", start + k * 600).unwrap().is_some())
            .count();
        assert_eq!(tries, TRIES as usize);
        assert!(Turn::begin(&meta, "w2", start).unwrap().is_some());
        meta.set_setting(SENT, "w3").unwrap();
        assert!(Turn::begin(&meta, "w3", start).unwrap().is_none());
        meta.lose_table_for_tests("settings").unwrap();
        assert!(Turn::begin(&meta, "w4", start).is_err());
    }
}
