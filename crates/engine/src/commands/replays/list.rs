//! `replays.list` (#1388, #1389): the recorded sessions of the last days,
//! each with its moments. `GET /api/projects/{id}/recordings`,
//! `openlens-cli replays` and the MCP `replays` tool run it.
//!
//! A listing never opens a chunk of a recording: it reads the small file
//! kept beside each one ([`crate::frictions::derive`], D-155). A recording
//! without that file is listed as not read yet, never as a session without a
//! problem. The background pass writes it: [`waiting`], then [`read_moments`].

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use chrono::{DateTime, Duration, Utc};
use openlens_replay::Summary;
use serde::{Deserialize, Serialize};

use super::context::{self, Used};
use crate::commands::{Access, Caller, Command, Error, Host};
use crate::frictions::{Derived, derive};
use crate::session_digest::Kind;
use crate::session_digest::story::{Tally, is_friction};

/// Days read when none are asked.
pub const DEFAULT_DAYS: i64 = 28;
/// Recordings of one answer, at most.
pub const MAX_LIMIT: usize = 50;
/// Moments given of one recording, at most.
pub const MAX_MOMENTS: usize = 100;
/// The longest search, in bytes.
const MAX_SEARCH: usize = 200;

/// The input of `replays.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// The last days read, 1 to 30 (28 when absent).
    #[serde(default)]
    pub days: Option<i64>,
    /// `all` (when absent), `troubled` (a friction or an error) or
    /// `errors`.
    #[serde(default)]
    pub show: Option<String>,
    /// Only the sessions of a person (their id, or a part of it) or that
    /// saw a page whose address holds this text.
    #[serde(default)]
    pub search: Option<String>,
    /// Only the sessions of this person, by their exact id; those of their
    /// visits before they signed in included.
    #[serde(default)]
    pub person: Option<String>,
    /// Only the sessions with more than this many minutes of activity, among
    /// the 200 latest: the time without anything done is not in them.
    #[serde(default)]
    pub active: Option<u64>,
    /// `recent` (when absent), or `active`: the most active first, among the
    /// 200 latest and without a `next`.
    #[serde(default)]
    pub sort: Option<String>,
    /// Only the sessions with an event in this environment; every
    /// environment when absent.
    #[serde(default)]
    pub environment: Option<String>,
    /// Recordings of the answer, 1 to 50 (50 when absent).
    #[serde(default)]
    pub limit: Option<usize>,
    /// `next` of the answer before, for the ones after it.
    #[serde(default)]
    pub cursor: Option<String>,
}

/// Which recordings are listed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Show {
    /// Every one.
    #[default]
    All,
    /// Those with a friction or an error.
    Troubled,
    /// Those with an error.
    Errors,
}

impl Show {
    /// The one named `s`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "all" => Some(Self::All),
            "troubled" => Some(Self::Troubled),
            "errors" => Some(Self::Errors),
            _ => None,
        }
    }

    fn keeps(self, tally: Option<&Tally>) -> bool {
        match self {
            Self::All => true,
            Self::Troubled => tally.is_some_and(|t| t.errors + t.frictions > 0),
            Self::Errors => tally.is_some_and(|t| t.errors > 0),
        }
    }
}

/// How many recordings each choice of `show` lists, over the whole period
/// and with the other filters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    /// Every one, read or not.
    pub all: usize,
    /// Those with a friction or an error.
    pub troubled: usize,
    /// Those with an error.
    pub errors: usize,
}

/// One moment of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Mark {
    /// Position in the recording, in ms.
    pub ms: i64,
    /// What happened.
    pub kind: Kind,
    /// An error or a failed request; otherwise a sign that the person
    /// struggled.
    pub error: bool,
}

/// One recorded session.
#[derive(Debug, Clone, Serialize)]
pub struct Recording {
    /// The session.
    pub session: String,
    /// The person, as the app names them; an anonymous id linked to nobody
    /// is given as it is.
    pub person: String,
    /// When its recording started (UTC).
    pub started: DateTime<Utc>,
    /// Its length, in seconds.
    pub secs: i64,
    /// The browser its page views name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<String>,
    /// Its moments were read. While false, nothing is known of them: it is
    /// not a session without a problem.
    pub read: bool,
    /// Its frictions and errors, those that `moments` leaves out included.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tally: Option<Tally>,
    /// Its moments in time order, [`MAX_MOMENTS`] at most, the errors kept
    /// first. A pause is not one.
    pub moments: Vec<Mark>,
    /// The features it used, in the order it came to them.
    pub used: Vec<Used>,
    /// The dashboard player.
    pub replay: String,
}

/// The recorded sessions of a period, newest first.
#[derive(Debug, Clone, Serialize)]
pub struct Replays {
    /// The days read.
    pub days: i64,
    /// Which ones are listed.
    pub show: Show,
    /// How many there are for each choice of `show`.
    pub counts: Counts,
    /// Recordings of the period whose moments are not read yet. A choice of
    /// `show` leaves them out, and a search only finds them by person.
    pub unread: usize,
    /// The recordings.
    pub recordings: Vec<Recording>,
    /// The `cursor` for the ones after these; absent at the end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// What could not be read of these recordings now. Empty when nothing is
    /// missing.
    pub missing: Vec<&'static str>,
}

/// Where a page of the list starts: after the recording that started at
/// this time (microseconds) with this session id.
type Cursor = (i64, String);

fn cursor_of(s: &Summary) -> Cursor {
    (s.started.timestamp_micros(), s.session_id.clone())
}

fn parse_cursor(s: &str) -> Option<Cursor> {
    let (at, session) = s.split_once('-')?;
    openlens_replay::valid_id(session).then_some((at.parse().ok()?, session.to_owned()))
}

/// `s` trimmed, none when empty; refused past [`MAX_SEARCH`] bytes.
fn text(s: Option<&str>, name: &str) -> Result<Option<String>, Error> {
    match s.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) if v.len() > MAX_SEARCH => Err(Error::Invalid(format!(
            "{name} is longer than {MAX_SEARCH} bytes"
        ))),
        v => Ok(v.map(str::to_owned)),
    }
}

/// What a search looks for.
struct Search {
    /// The text, in lower case.
    text: String,
    /// The ids of the person it names in full, those of their visits before
    /// they signed in included.
    ids: Vec<String>,
}

impl Search {
    fn finds(&self, s: &Summary, kept: Option<&Derived>) -> bool {
        self.ids.contains(&s.distinct_id)
            || s.distinct_id.to_lowercase().contains(&self.text)
            || kept.is_some_and(|d| {
                d.pages
                    .iter()
                    .any(|p| p.to_lowercase().contains(&self.text))
            })
    }
}

/// What the files beside the recordings give.
#[derive(Default)]
struct Scan {
    counts: Counts,
    unread: usize,
    /// The recordings of the page, with what is kept of each.
    page: Vec<(Summary, Option<Derived>)>,
    more: bool,
}

/// Look at each recording of `list`, newest first, one file at a time: only
/// those of the page stay in memory. Blocking file work.
fn scan(
    root: &std::path::Path,
    project: &str,
    list: Vec<Summary>,
    search: Option<&Search>,
    show: Show,
    (after, limit): (Option<&Cursor>, usize),
) -> Scan {
    let mut out = Scan::default();
    for s in list {
        let kept = derive::kept(root, project, &s);
        if kept.is_none() {
            out.unread += 1;
        }
        if search.is_some_and(|q| !q.finds(&s, kept.as_ref())) {
            continue;
        }
        let tally = kept.as_ref().map(derive::tally);
        out.counts.all += 1;
        out.counts.troubled += usize::from(Show::Troubled.keeps(tally.as_ref()));
        out.counts.errors += usize::from(Show::Errors.keeps(tally.as_ref()));
        if !show.keeps(tally.as_ref()) || after.is_some_and(|c| cursor_of(&s) >= *c) {
            continue;
        }
        if out.page.len() < limit {
            out.page.push((s, kept));
        } else {
            out.more = true;
        }
    }
    out
}

/// The moments of a recording: errors and signs of struggle, never a pause
/// (#1009).
fn marks(d: &Derived) -> Vec<Mark> {
    let mut all: Vec<Mark> = d
        .spots
        .iter()
        .filter_map(|s| {
            let error = matches!(s.kind, Kind::Error | Kind::FailedRequest);
            (error || is_friction(s.kind)).then_some(Mark {
                ms: s.ms.max(0),
                kind: s.kind,
                error,
            })
        })
        .collect();
    if all.len() > MAX_MOMENTS {
        all.sort_by_key(|m| (!m.error, m.ms));
        all.truncate(MAX_MOMENTS);
    }
    all.sort_by_key(|m| m.ms);
    all
}

/// Which recordings are looked at, before their moments.
#[derive(Debug, Clone, Default)]
struct Among {
    /// The ids of one person; everyone when absent.
    who: Option<Vec<String>>,
    /// The order and the least activity, `replays.list`'s own.
    view: openlens_replay::View,
}

/// Those of `among` started in the last `days`, in the order of the list.
/// How long each was active is only kept of the latest: asked for it, the
/// list is made of those. Blocking file work.
fn chosen(
    root: &std::path::Path,
    project: &str,
    days: i64,
    now: DateTime<Utc>,
    among: &Among,
) -> openlens_replay::Result<Vec<Summary>> {
    if among.view == openlens_replay::View::default() {
        let mut list = recorded(root, project, days, now)?;
        if let Some(ids) = &among.who {
            list.retain(|s| ids.contains(&s.distinct_id));
        }
        return Ok(list);
    }
    let mut list = openlens_replay::list_view(root, project, among.who.as_deref(), among.view)?;
    list.retain(|s| s.started >= now - Duration::days(days));
    if !among.view.by_active {
        list.sort_by_key(|s| std::cmp::Reverse(cursor_of(s)));
    }
    Ok(list)
}

/// The recordings started in the last `days`, newest first. Blocking file
/// work.
fn recorded(
    root: &std::path::Path,
    project: &str,
    days: i64,
    now: DateTime<Utc>,
) -> openlens_replay::Result<Vec<Summary>> {
    let mut list = openlens_replay::list_since(root, project, now - Duration::days(days))?;
    list.sort_by_key(|s| std::cmp::Reverse(cursor_of(s)));
    Ok(list)
}

fn unavailable(e: impl std::fmt::Display) -> Error {
    Error::Unavailable(format!("the recordings cannot be read: {e}"))
}

async fn recordings<H: Host>(
    host: &H,
    project: &str,
    days: i64,
    now: DateTime<Utc>,
    among: Among,
) -> Result<Vec<Summary>, Error> {
    let (root, pid) = (host.data_dir().to_path_buf(), project.to_owned());
    tokio::task::spawn_blocking(move || chosen(&root, &pid, days, now, &among))
        .await
        .map_err(unavailable)?
        .map_err(unavailable)
}

/// `replays.list`: the recorded sessions, with their moments.
pub struct List;

impl Command for List {
    const NAME: &'static str = "replays.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Replays;

    async fn run<H: Host>(host: &H, _: &Caller, input: ListInput) -> Result<Replays, Error> {
        let days = input.days.unwrap_or(DEFAULT_DAYS);
        if !(1..=openlens_replay::RETENTION_DAYS).contains(&days) {
            return Err(Error::Invalid(format!(
                "days must be between 1 and {}",
                openlens_replay::RETENTION_DAYS
            )));
        }
        let limit = input.limit.unwrap_or(MAX_LIMIT);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(Error::Invalid(format!(
                "limit must be between 1 and {MAX_LIMIT}"
            )));
        }
        let show = match text(input.show.as_deref(), "show")? {
            None => Show::All,
            Some(s) => Show::parse(&s)
                .ok_or_else(|| Error::Invalid("show must be all, troubled or errors".to_owned()))?,
        };
        let after = match text(input.cursor.as_deref(), "cursor")? {
            None => None,
            Some(c) => Some(parse_cursor(&c).ok_or_else(|| {
                Error::Invalid("cursor must be the `next` of an answer".to_owned())
            })?),
        };
        let search = text(input.search.as_deref(), "search")?;
        let person = text(input.person.as_deref(), "person")?;
        let by_active = match text(input.sort.as_deref(), "sort")?.as_deref() {
            None | Some("recent") => false,
            Some("active") => true,
            Some(_) => return Err(Error::Invalid("sort must be recent or active".to_owned())),
        };
        // A cursor is a place in time.
        let after = after.filter(|_| !by_active);
        let environment = text(input.environment.as_deref(), "environment")?;
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let now = Utc::now();
        let ids = |who: &str| crate::commands::explore::ids_of(host.meta(), &p.id, who);
        let among = Among {
            who: person.as_deref().map(ids),
            view: openlens_replay::View {
                by_active,
                min_active_secs: input.active.unwrap_or(0).saturating_mul(60),
            },
        };
        let mut list = recordings(host, &p.id, days, now, among).await?;
        if let Some(env) = &environment {
            // Another environment's sessions never show instead.
            let kept: BTreeSet<String> =
                context::in_environment(host.query(), &p.id, env, &list, now)
                    .await
                    .map_err(|e| match e {
                        crate::EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
                        e => Error::Unavailable(format!("the sessions cannot be read: {e}")),
                    })?;
            list.retain(|s| kept.contains(&s.session_id));
        }
        let search = search.map(|s| Search {
            text: s.to_lowercase(),
            ids: ids(&s),
        });
        let (root, pid): (PathBuf, _) = (host.data_dir().to_path_buf(), p.id.clone());
        let found = tokio::task::spawn_blocking(move || {
            scan(
                &root,
                &pid,
                list,
                search.as_ref(),
                show,
                (after.as_ref(), limit),
            )
        })
        .await
        .map_err(unavailable)?;
        let next = found
            .page
            .last()
            .filter(|_| found.more && !by_active)
            .map(|(s, _)| cursor_of(s))
            .map(|(at, session)| format!("{at}-{session}"));

        let mut missing = Vec::new();
        let anon: Vec<&str> = found
            .page
            .iter()
            .map(|(s, _)| s.distinct_id.as_str())
            .collect();
        let people = host.meta().people_of(&p.id, &anon).unwrap_or_else(|_| {
            missing.push("who the anonymous ids are");
            HashMap::new()
        });
        let person = |s: &Summary| people.get(&s.distinct_id).unwrap_or(&s.distinct_id).clone();
        let map = host.feature_map(&p.id).await;
        let sessions: Vec<(&Summary, String)> =
            found.page.iter().map(|(s, _)| (s, person(s))).collect();
        let mut around = context::read(
            host.query(),
            &p.id,
            map.as_ref().map(|(m, _)| m),
            &sessions,
            now,
        )
        .await
        .unwrap_or_else(|_| {
            missing.push("the browser and the features used");
            HashMap::new()
        });
        let base = host.public_url().unwrap_or_default();
        let player = format!("{}/p/{}/replays", base.trim_end_matches('/'), p.id);
        let recordings = found
            .page
            .iter()
            .map(|(s, kept)| {
                let context = around.remove(&s.session_id).unwrap_or_default();
                let moments = kept.as_ref().map(marks).unwrap_or_default();
                let last = moments.last().map_or(0, |m| m.ms / 1000);
                Recording {
                    session: s.session_id.clone(),
                    person: person(s),
                    started: s.started,
                    // Chunks arrive a little after what they hold.
                    secs: (s.updated - s.started).num_seconds().max(last),
                    browser: context.browser,
                    read: kept.is_some(),
                    tally: kept.as_ref().map(derive::tally),
                    moments,
                    used: context.used,
                    replay: format!("{player}/{}", s.session_id),
                }
            })
            .collect();
        Ok(Replays {
            days,
            show,
            counts: found.counts,
            unread: found.unread,
            recordings,
            next,
            missing,
        })
    }
}

/// The recordings kept whose moments are not read yet, newest first: those
/// whose last chunk is over half an hour old, since the events
/// of a session under way may still arrive.
///
/// # Errors
/// When the recordings cannot be listed.
pub async fn waiting<H: Host>(host: &H, project: &str) -> Result<Vec<Summary>, Error> {
    let now = Utc::now();
    // A recording is kept for days after its last chunk, not its first.
    let days = openlens_replay::RETENTION_DAYS + 1;
    let list = recordings(host, project, days, now, Among::default()).await?;
    let settled = now - Duration::minutes(derive::SETTLE_MINUTES);
    let (root, pid) = (host.data_dir().to_path_buf(), project.to_owned());
    tokio::task::spawn_blocking(move || {
        list.into_iter()
            .filter(|s| s.updated < settled && derive::kept(&root, &pid, s).is_none())
            .collect()
    })
    .await
    .map_err(unavailable)
}

/// Read the moments of the recordings of `batch` and keep them beside each.
/// One that cannot be read is passed over.
///
/// # Errors
/// When the events cannot be read.
pub async fn read_moments<H: Host>(
    host: &H,
    project: &str,
    batch: &[Summary],
) -> Result<(), Error> {
    let map = host.feature_map(project).await;
    let version = map.as_ref().map_or(0, |(_, v)| *v);
    let src = crate::source(map.as_ref().map(|(m, _)| m));
    let help = crate::searches::help_sql(map.as_ref().map(|(m, _)| m));
    crate::commands::frictions::derive_missing(host, project, (&src, &help), version, batch)
        .await
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frictions::{RULES, Spot};

    fn spot(kind: Kind, ms: i64) -> Spot {
        Spot {
            kind,
            ms,
            page: None,
            element: None,
            feature: None,
            page_feature: false,
        }
    }

    /// Record `session`, `mins` minutes ago, with a chunk that no reader can
    /// open, and keep `spots` beside it (none: not read yet).
    fn record(root: &std::path::Path, session: &str, who: &str, mins: i64, spots: Option<&[Spot]>) {
        let at = Utc::now() - Duration::minutes(mins);
        let events = serde_json::value::RawValue::from_string("[]".into()).unwrap();
        openlens_replay::append(root, "p", session, who, 0, &events, at).unwrap();
        let chunk = root.join(format!("replay/project=p/{session}/00000.zst"));
        std::fs::write(chunk, b"not a chunk").unwrap();
        let s = openlens_replay::one(root, "p", session).unwrap().unwrap();
        let Some(spots) = spots else { return };
        let kept = Derived {
            rules: RULES,
            chunks: s.chunks,
            bytes: s.bytes,
            // Not the map in force: the moments are the same.
            map: 41,
            pages: vec!["/Checkout".into()],
            spots: spots.to_vec(),
            ..Derived::default()
        };
        let kept = serde_json::to_vec(&kept).unwrap();
        openlens_replay::write_derived(root, "p", session, derive::NAME, &kept).unwrap();
    }

    fn ids(s: &Scan) -> Vec<&str> {
        s.page.iter().map(|(s, _)| s.session_id.as_str()).collect()
    }

    #[test]
    fn a_listing_never_opens_a_recording_and_says_which_ones_are_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        record(root, "fine", "ann", 50, Some(&[spot(Kind::Idle, 9)]));
        record(root, "stuck", "bob", 40, Some(&[spot(Kind::DeadClick, 9)]));
        record(root, "broken", "ann", 30, Some(&[spot(Kind::Error, 9)]));
        record(root, "new", "cat", 20, None);
        let list = || recorded(root, "p", 28, Utc::now()).unwrap();
        let of = |show, search: Option<&Search>| {
            scan(root, "p", list(), search, show, (None, MAX_LIMIT))
        };
        let all = of(Show::All, None);
        assert_eq!(
            ids(&all),
            ["new", "broken", "stuck", "fine"],
            "newest first"
        );
        assert!(all.page[0].1.is_none(), "not read is not without a problem");
        assert_eq!(all.unread, 1);
        // A pause is no problem, and the counts are those of every choice.
        assert_eq!(ids(&of(Show::Troubled, None)), ["broken", "stuck"]);
        let errors = of(Show::Errors, None);
        assert_eq!(ids(&errors), ["broken"]);
        assert_eq!(errors.counts, all.counts);
        assert_eq!((all.counts.all, all.counts.troubled), (4, 2));

        let search = |text: &str, ids: &[&str]| Search {
            text: text.into(),
            ids: ids.iter().map(|s| (*s).to_owned()).collect(),
        };
        let page = of(Show::All, Some(&search("checkout", &[])));
        assert_eq!(ids(&page), ["broken", "stuck", "fine"], "by page");
        assert_eq!(page.unread, 1, "the ones it could not look into");
        // By person, with the visits before they signed in.
        let person = of(Show::All, Some(&search("dora", &["cat", "dora"])));
        assert_eq!(ids(&person), ["new"]);
    }

    #[test]
    fn a_person_and_an_order_choose_among_the_recordings() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        record(root, "one", "ann", 50, None);
        record(root, "two", "bob", 40, None);
        let of = |among: Among| -> Vec<String> {
            let list = chosen(root, "p", 28, Utc::now(), &among).unwrap();
            list.into_iter().map(|s| s.session_id).collect()
        };
        let who = Some(vec!["ann".to_owned()]);
        let ann = Among {
            who: who.clone(),
            ..Among::default()
        };
        assert_eq!(of(ann), ["one"]);
        let view = |by_active, min_active_secs| openlens_replay::View {
            by_active,
            min_active_secs,
        };
        let active = |view| Among { who: None, view };
        assert_eq!(of(active(view(true, 0))).len(), 2);
        assert!(of(active(view(false, 60))).is_empty(), "none that long");
        let both = Among {
            who,
            view: view(true, 0),
        };
        assert_eq!(of(both), ["one"]);
    }

    #[test]
    fn a_cursor_goes_on_where_the_page_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for i in 0..5 {
            record(root, &format!("s-{i}"), "ann", 60 - i, None);
        }
        let mut after = None;
        let mut seen = Vec::new();
        loop {
            let list = recorded(root, "p", 28, Utc::now()).unwrap();
            let page = scan(root, "p", list, None, Show::All, (after.as_ref(), 2));
            assert_eq!(page.counts.all, 5, "the counts do not follow the page");
            seen.extend(page.page.iter().map(|(s, _)| s.session_id.clone()));
            let Some((last, _)) = page.page.last().filter(|_| page.more) else {
                break;
            };
            let (at, session) = cursor_of(last);
            after = parse_cursor(&format!("{at}-{session}"));
            assert!(after.is_some());
        }
        assert_eq!(seen, ["s-4", "s-3", "s-2", "s-1", "s-0"]);
        assert_eq!(parse_cursor("12-../x"), None);
        assert_eq!(parse_cursor("x"), None);
    }

    #[test]
    fn moments_cut_short_keep_the_errors_and_never_hold_a_pause() {
        let mut spots: Vec<Spot> = (0..200).map(|i| spot(Kind::Rage, i * 10)).collect();
        spots.push(spot(Kind::Idle, 5_000));
        spots.push(spot(Kind::Error, 9_000));
        let d = Derived {
            spots,
            ..Derived::default()
        };
        let marks = marks(&d);
        assert_eq!(marks.len(), MAX_MOMENTS);
        assert!(marks.last().is_some_and(|m| m.error && m.ms == 9_000));
        assert!(marks.iter().all(|m| m.kind != Kind::Idle));
        assert!(marks.is_sorted_by_key(|m| m.ms));
        assert!(derive::tally(&d).frictions > MAX_MOMENTS, "all are counted");
    }
}
