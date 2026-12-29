//! The session digest (#961, part 2, D-154): one recorded session as a
//! short list of *moments* an agent can read instead of watching it.
//!
//! Computed on read, deterministically and without any model, from two
//! sources: the analytics events the SDK sent with the session (page
//! views, clicks with their label and feature, rage clicks, errors,
//! failed requests, scroll depth) and the recording itself (dead clicks,
//! fields typed in or corrected, idle time). Labels come from the
//! analytics events only, never from the recording: the recorder masks
//! text and this module keeps it that way ([`rrweb`]).
//!
//! Fixed thresholds (D-014): a dead click is a click on something
//! clickable that nothing answers within [`DEAD_MS`]; a U-turn is a
//! return to the previous page within [`UTURN_MS`]; idle is
//! [`IDLE_MS`] or more without input, followed by an action.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use openlens_query::QueryEngine;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::whole::{ASK, whole};
use crate::{EngineError, Result};

pub mod around;
pub(crate) mod rrweb;
pub mod story;
#[cfg(test)]
mod tests;

pub(crate) use rrweb::{Recording, parse};

/// A click nothing answers within this many ms is dead.
pub const DEAD_MS: i64 = 1_000;
/// Back to the previous page within this many ms is a U-turn.
pub const UTURN_MS: i64 = 10_000;
/// This many ms or more without input before an action is idle.
pub const IDLE_MS: i64 = 10_000;
/// The most moments returned.
pub const MAX_MOMENTS: usize = 200;
/// The most bytes of moments returned (as JSON), well under the MCP
/// result bound (50 KiB) with the rest of the answer.
pub const MAX_BYTES: usize = 40 * 1024;
/// The most analytics events read for one session.
pub const MAX_TRACKED: usize = 5_000;
/// Clicks of the same element closer than this many ms are one moment.
const REPEAT_MS: i64 = 2_000;
/// The longest error message shown, in characters.
const MESSAGE: usize = 120;

/// What happened at a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A page was opened.
    Page,
    /// Back to the page before within [`UTURN_MS`] (`from`: the page left).
    UTurn,
    /// Idle for `secs` before an action.
    Idle,
    /// A click (`count` when repeated).
    Click,
    /// A click nothing answered within [`DEAD_MS`].
    DeadClick,
    /// Rage clicks: `count` fast clicks on the same element.
    Rage,
    /// A field typed in.
    Input,
    /// A field typed in and corrected (its value got shorter).
    Correction,
    /// An error in the page.
    Error,
    /// A request that failed (`interrupted`: the visitor hid the page or
    /// the request was aborted).
    FailedRequest,
    /// The deepest scroll on a page, in %.
    Scroll,
    /// The session's last event.
    End,
    /// A search in the app that gave no result (#1104). Its text is never
    /// part of the moment.
    SearchNoResult,
    /// A click on the app's help: an element it marks, or a link to its
    /// docs (#1104).
    Help,
}

/// One moment of the session.
#[derive(Debug, Clone, Serialize)]
pub struct Moment {
    /// Position in the recording, `m:ss` (or `h:mm:ss`).
    pub at: String,
    /// Position in the recording, in ms (the player's position).
    pub ms: i64,
    /// What happened.
    pub kind: Kind,
    /// The page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// U-turn: the page left.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// A click's label: the feature its element names (`data-feature`),
    /// else the element itself (#988): its author label (`aria-label`,
    /// `title`), else its visible text as the SDK sent it, else
    /// `<tag> (no label) in <where>` from the recording, else its tag. The
    /// selector of a dead click no analytics click names. Data from the
    /// app's pages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The feature of a click.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// `page` when the click's feature is its page's (a route of the map)
    /// and no `data-feature` of its element: the feature is context, not
    /// what was clicked (#988).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature_from: Option<&'static str>,
    /// A field's name or selector (never its value).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// Clicks in a repeated click or a rage burst.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    /// Idle: seconds without input. U-turn: seconds on the page left.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secs: Option<i64>,
    /// Scroll: the deepest point reached, % of the page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth: Option<i64>,
    /// A failed request's method.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// A failed request's path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    /// A failed request's HTTP status (0: no answer).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<i64>,
    /// A failed request the visitor interrupted (#971).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub interrupted: bool,
    /// An error's message, cut at 120 characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The dashboard player at this moment.
    pub link: String,
}

/// One analytics event of the session.
#[derive(Debug, Clone, Default)]
pub(crate) struct Tracked {
    /// `$pageview`, `$click`, `$error`, `$request_failed`, `$scroll` or
    /// `$search`.
    pub event: String,
    /// When (ms since the epoch).
    pub ms: i64,
    /// The page.
    pub path: Option<String>,
    /// The feature that claims it.
    pub feature: Option<String>,
    /// A click's feature is its page's, not its element's (#988).
    pub page_feature: bool,
    /// A click's label: the feature its element names, else its author
    /// label, else its text; none when the element has neither.
    pub label: Option<String>,
    /// A click's tag.
    pub tag: Option<String>,
    /// A rage click.
    pub rage: bool,
    /// A scroll's depth, %.
    pub depth: Option<i64>,
    /// A failed request's status, method and path.
    pub status: Option<i64>,
    /// See `status`.
    pub method: Option<String>,
    /// See `status`.
    pub target: Option<String>,
    /// An error's message.
    pub message: Option<String>,
    /// A failed request the visitor interrupted.
    pub interrupted: bool,
    /// The release the event came from (read across sessions only).
    pub release: Option<String>,
    /// A search that gave no result (#1104).
    pub no_result: bool,
    /// A click on the app's help (#1104).
    pub help: bool,
}

/// The moments of a session, cut to the bounds.
#[derive(Debug, Clone, Default)]
pub(crate) struct Built {
    /// The moments kept, in time order.
    pub moments: Vec<Moment>,
    /// Moments of each kind in the window, before the cut.
    pub counts: BTreeMap<Kind, usize>,
    /// Moments left out by the cut.
    pub cut: usize,
    /// The first moment left out, in seconds (to call again `from` it).
    pub next_from: Option<i64>,
    /// The session's length, in seconds.
    pub secs: i64,
    /// Frictions and errors in the window, before the cut (#1061).
    pub tally: story::Tally,
    /// The window's story, told before the cut (#1061).
    pub story: Vec<story::Part>,
    /// The window's friction markers for the player, before the cut.
    pub markers: Vec<story::Marker>,
}

/// `ms` as `m:ss`, or `h:mm:ss` from an hour.
pub(crate) fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A moment of `kind` at `t` (ms since the epoch); the rest empty.
fn moment(kind: Kind, t: i64) -> Moment {
    Moment {
        at: String::new(),
        ms: t,
        kind,
        page: None,
        from: None,
        label: None,
        feature: None,
        feature_from: None,
        field: None,
        count: None,
        secs: None,
        depth: None,
        method: None,
        request: None,
        status: None,
        interrupted: false,
        message: None,
        link: String::new(),
    }
}

/// Is there a time of `sorted` in `[t, t + ms]`? An answer stamped at
/// the click's own ms counts (#998).
fn any_within(sorted: &[i64], t: i64, ms: i64) -> bool {
    let i = sorted.partition_point(|x| *x < t);
    sorted.get(i).is_some_and(|x| *x <= t + ms)
}

/// The recording's clicks nothing answered within [`DEAD_MS`]: no DOM
/// change, scroll, field change, new page, focus moved elsewhere or
/// failed request. Only clicks on something clickable count, or clicks
/// the SDK reported (it reports only clickable elements). A double-click
/// is one gesture (#998): answered when either click is, and dead at its
/// 1st click only. A click in a field (#1045) is never dead: it puts the
/// focus there, or the focus already was, and typing may start seconds
/// later. It is told by the clicked element itself, not by the
/// `data-feature` ancestor the SDK names (a form around the field).
fn dead_clicks(rec: &Recording, events: &[Tracked]) -> Vec<usize> {
    let mut answers: Vec<i64> = events
        .iter()
        .filter(|e| e.event == "$pageview" || e.event == "$request_failed")
        .map(|e| e.ms)
        .chain(rec.responses.iter().copied())
        .collect();
    answers.sort_unstable();
    let reported: Vec<i64> = events
        .iter()
        .filter(|e| e.event == "$click")
        .map(|e| e.ms)
        .collect();
    let counts =
        |c: &rrweb::Click| c.clickable || reported.iter().any(|t| (t - c.t).abs() <= DEAD_MS);
    let answered = |c: &rrweb::Click| {
        c.field
            || any_within(&answers, c.t, DEAD_MS)
            // A focus moved to another element answers the click.
            || rec
                .focuses
                .iter()
                .any(|(t, n)| *t >= c.t && *t <= c.t + DEAD_MS && !c.chain.contains(n))
    };
    let mut out = Vec::new();
    let mut start = 0;
    while start < rec.clicks.len() {
        let end = rec
            .clicks
            .get(start + 1..)
            .unwrap_or_default()
            .iter()
            .position(|c| !c.follows)
            .map_or(rec.clicks.len(), |p| start + 1 + p);
        let gesture = rec.clicks.get(start..end).unwrap_or_default();
        if gesture.iter().any(counts) && !gesture.iter().any(answered) {
            out.push(start);
        }
        start = end;
    }
    out
}

/// What an analytics click is called (#988): its label (the feature its
/// element names, else its author label, else its text); else its tag
/// and where the recording's click at the same time sits, as
/// `button (no label) in dialog > div`; else its tag.
fn click_label(rec: &Recording, e: &Tracked) -> Option<String> {
    if e.label.is_some() {
        return e.label.clone();
    }
    let tag = e.tag.as_ref()?;
    let within = rec
        .clicks
        .iter()
        .filter(|c| (c.t - e.ms).abs() <= DEAD_MS)
        .min_by_key(|c| (c.t - e.ms).abs())
        .and_then(|c| c.within.as_deref());
    Some(match within {
        Some(w) => format!("{tag} (no label) in {w}"),
        None => tag.clone(),
    })
}

/// Idle stretches: a gap of [`IDLE_MS`] or more in the person's input,
/// kept when an action (a click or a field change) follows before the
/// next gap. (time the gap ended, its length in ms).
fn idles(rec: &Recording, events: &[Tracked]) -> Vec<(i64, i64)> {
    let mut acts: Vec<(i64, bool)> = rec.activity.iter().map(|t| (*t, false)).collect();
    acts.extend(rec.clicks.iter().map(|c| (c.t, true)));
    acts.extend(rec.inputs.iter().map(|i| (i.t, true)));
    acts.extend(
        events
            .iter()
            .filter(|e| e.event == "$click")
            .map(|e| (e.ms, true)),
    );
    acts.sort_unstable();
    let mut out = Vec::new();
    let mut pending: Option<(i64, i64)> = None;
    let mut last: Option<i64> = None;
    for (t, action) in acts {
        if let Some(l) = last
            && t - l >= IDLE_MS
        {
            pending = Some((t, t - l));
        }
        if action && let Some(p) = pending.take() {
            out.push(p);
        }
        last = Some(t);
    }
    out
}

/// The moments of one session, in time order, from its recording and its
/// analytics events, kept between `from` and `to` (seconds into the
/// recording) and cut to [`MAX_MOMENTS`] and [`MAX_BYTES`]. `link` is the
/// player's address; each moment links to it at its time.
pub(crate) fn build(
    rec: &Recording,
    events: &[Tracked],
    from: Option<i64>,
    to: Option<i64>,
    link: &str,
) -> Built {
    let (mut all, length) = moments(rec, events);
    if all.is_empty() {
        return Built::default();
    }
    let lo = from.map_or(i64::MIN, |s| s.saturating_mul(1000));
    let hi = to.map_or(i64::MAX, |s| s.saturating_mul(1000).saturating_add(999));
    all.retain(|m| m.ms >= lo && m.ms <= hi);
    for m in &mut all {
        m.at = clock(m.ms);
    }
    // Told from every moment of the window, so the story, the markers and
    // the tally agree on a long session the cut shortens (#1061).
    let tally = story::Tally::of(&all);
    let told = story::story(&all);
    let markers = story::markers(&all);
    let mut counts = BTreeMap::new();
    for m in &all {
        *counts.entry(m.kind).or_insert(0) += 1;
    }
    let total = all.len();
    let mut kept = Vec::new();
    let mut bytes = 0usize;
    let mut next_from = None;
    for mut m in all {
        m.link = format!("{link}?t={}", m.ms);
        let size = serde_json::to_string(&m).map_or(0, |s| s.len()) + 1;
        if kept.len() >= MAX_MOMENTS || bytes + size > MAX_BYTES {
            next_from = Some(m.ms / 1000);
            break;
        }
        bytes += size;
        kept.push(m);
    }
    Built {
        cut: total - kept.len(),
        moments: kept,
        counts,
        next_from,
        secs: length / 1000,
        tally,
        story: told,
        markers,
    }
}

/// Every moment of one session, in time order, positioned in ms from the
/// recording's start (no `at`, no `link`), and the session's length in
/// ms: what [`build`] windows and cuts, and what `frictions` groups
/// across sessions (#961, part 3). Empty when nothing can be placed.
pub(crate) fn moments(rec: &Recording, events: &[Tracked]) -> (Vec<Moment>, i64) {
    let first_event = events.iter().map(|e| e.ms).min();
    let Some(origin) = rec.start.or(first_event) else {
        return (Vec::new(), 0);
    };
    let end = rec
        .end
        .into_iter()
        .chain(events.iter().map(|e| e.ms))
        .max()
        .unwrap_or(origin);
    let mut all: Vec<Moment> = Vec::new();

    // Pages and U-turns.
    let views: Vec<&Tracked> = events.iter().filter(|e| e.event == "$pageview").collect();
    for (i, v) in views.iter().enumerate() {
        let mut m = moment(Kind::Page, v.ms);
        m.page.clone_from(&v.path);
        if i >= 2
            && let (Some(a), Some(b)) = (views.get(i - 2), views.get(i - 1))
            && a.path == v.path
            && b.path != v.path
            && v.ms - b.ms <= UTURN_MS
        {
            m.kind = Kind::UTurn;
            m.from.clone_from(&b.path);
            m.secs = Some((v.ms - b.ms) / 1000);
        }
        all.push(m);
    }

    // Clicks, rage bursts and dead clicks.
    let dead = dead_clicks(rec, events);
    let mut matched = vec![false; dead.len()];
    let mut clicks: Vec<Moment> = Vec::new();
    for e in events.iter().filter(|e| e.event == "$click") {
        // The recording's click at the same time, when nothing answered it:
        // used once, by a click merged into the one before too.
        let hit = dead.iter().zip(matched.iter_mut()).find(|(i, used)| {
            !**used
                && rec
                    .clicks
                    .get(**i)
                    .is_some_and(|c| (c.t - e.ms).abs() <= DEAD_MS)
        });
        let unanswered = hit.is_some();
        if let Some((_, used)) = hit {
            *used = true;
        }
        let label = click_label(rec, e);
        let same = |m: &Moment| {
            m.label == label
                && m.feature == e.feature
                && m.page == e.path
                && e.ms - m.ms <= REPEAT_MS * i64::from(m.count.unwrap_or(1))
        };
        if let Some(prev) = clicks.last_mut().filter(|m| same(m)) {
            prev.count = Some(prev.count.unwrap_or(1) + 1);
            if e.rage {
                prev.kind = Kind::Rage;
            } else if unanswered && prev.kind == Kind::Click {
                prev.kind = Kind::DeadClick;
            }
            continue;
        }
        let kind = match (e.rage, e.help, unanswered) {
            (true, _, _) => Kind::Rage,
            // Never a dead click: help often opens in another tab (#1104).
            (false, true, _) => Kind::Help,
            (false, false, true) => Kind::DeadClick,
            (false, false, false) => Kind::Click,
        };
        let mut m = moment(kind, e.ms);
        m.page.clone_from(&e.path);
        m.label = label;
        m.feature.clone_from(&e.feature);
        m.feature_from = e.page_feature.then_some("page");
        clicks.push(m);
    }
    for (i, used) in dead.iter().zip(&matched) {
        if *used {
            continue;
        }
        let Some(c) = rec.clicks.get(*i) else {
            continue;
        };
        let mut m = moment(Kind::DeadClick, c.t);
        m.label.clone_from(&c.selector);
        clicks.push(m);
    }
    all.extend(clicks);

    // Fields: one moment per stretch of changes to the same field, a
    // correction when its value got shorter.
    let mut stretch: Option<(usize, i64, usize)> = None; // (moment, node, length)
    for input in &rec.inputs {
        match stretch.as_mut() {
            Some((at, node, len)) if *node == input.node => {
                if input.len < *len
                    && let Some(m) = all.get_mut(*at)
                {
                    m.kind = Kind::Correction;
                }
                *len = input.len;
            }
            _ => {
                let mut m = moment(Kind::Input, input.t);
                m.field.clone_from(&input.field);
                all.push(m);
                stretch = Some((all.len() - 1, input.node, input.len));
            }
        }
    }

    // Idle before an action.
    for (t, gap) in idles(rec, events) {
        let mut m = moment(Kind::Idle, t);
        m.secs = Some(gap / 1000);
        all.push(m);
    }

    // Errors, failed requests, scroll depth, searches with no result.
    for e in events {
        let mut m = match e.event.as_str() {
            "$error" => {
                let mut m = moment(Kind::Error, e.ms);
                m.message = e
                    .message
                    .as_ref()
                    .map(|s| s.chars().take(MESSAGE).collect());
                m
            }
            "$request_failed" => {
                let mut m = moment(Kind::FailedRequest, e.ms);
                m.method.clone_from(&e.method);
                m.request.clone_from(&e.target);
                m.status = e.status;
                m.interrupted = e.interrupted;
                m
            }
            "$scroll" => {
                let mut m = moment(Kind::Scroll, e.ms);
                m.depth = e.depth;
                m
            }
            "$search" if e.no_result => {
                let mut m = moment(Kind::SearchNoResult, e.ms);
                m.feature.clone_from(&e.feature);
                m.feature_from = e.page_feature.then_some("page");
                m
            }
            _ => continue,
        };
        m.page.clone_from(&e.path);
        all.push(m);
    }

    // The end, on the last page.
    let mut m = moment(Kind::End, end);
    m.page = views.last().and_then(|v| v.path.clone());
    all.push(m);

    // Positions, in time order.
    for m in &mut all {
        m.ms = (m.ms - origin).max(0);
    }
    all.sort_by_key(|m| (m.ms, m.kind == Kind::End));
    (all, (end - origin).max(0))
}

fn opt_text(r: &Map<String, Value>, k: &str) -> Option<String> {
    r.get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// The analytics events of `session` that make moments, oldest first, at
/// most [`MAX_TRACKED`], read from `src` around `started` (the day before
/// to two days after: a recording is at most about a day long). `help` is
/// the condition of a click on the app's help
/// ([`crate::searches::help_sql`]).
pub(crate) async fn tracked(
    q: &QueryEngine,
    project: &str,
    src: &str,
    session: &str,
    started: DateTime<Utc>,
    help: &str,
) -> Result<Vec<Tracked>> {
    let since = (started - Duration::days(1)).format("%Y-%m-%d");
    let until = (started + Duration::days(2)).format("%Y-%m-%d");
    let sql = format!(
        "SELECT {} FROM {src} WHERE date >= '{since}' AND date <= '{until}' \
         AND session_id = $session AND {EVENTS} ORDER BY timestamp LIMIT {MAX_TRACKED}",
        columns(src, help)
    );
    let mut params = openlens_sqlgen::Params::new();
    params
        .set("session", session)
        .map_err(|_| EngineError::InvalidFilter("session"))?;
    let rows = q.with_params(&params).sql(project, &sql).await?.rows;
    Ok(rows.iter().map(|r| row(r).1).collect())
}

/// [`tracked`] for several sessions together (#961, part 3): the events
/// of each, oldest first, at most [`MAX_TRACKED`] each, read from `src`
/// from the day before `since` to two days after `until`. A read cut at
/// the engine's rows goes on with the sessions it did not hold whole, so
/// none is ever told from part of its events. Ids that are not valid
/// recording ids are skipped.
pub(crate) async fn tracked_many(
    q: &QueryEngine,
    project: &str,
    src: &str,
    sessions: &[String],
    since: DateTime<Utc>,
    until: DateTime<Utc>,
    help: &str,
) -> Result<BTreeMap<String, Vec<Tracked>>> {
    let mut out: BTreeMap<String, Vec<Tracked>> = BTreeMap::new();
    // Recording ids are `[A-Za-z0-9_-]{1,64}` (checked): safe as literals.
    let mut ids: Vec<&str> = sessions
        .iter()
        .map(String::as_str)
        .filter(|s| openlens_replay::valid_id(s))
        .collect();
    ids.sort_unstable();
    let from = (since - Duration::days(1)).format("%Y-%m-%d");
    let to = (until + Duration::days(2)).format("%Y-%m-%d");
    let columns = columns(src, help);
    while !ids.is_empty() {
        let list: Vec<String> = ids.iter().map(|s| format!("'{s}'")).collect();
        let sql = format!(
            "SELECT {columns} FROM {src} WHERE date >= '{from}' AND date <= '{to}' \
             AND session_id IN ({}) AND {EVENTS} ORDER BY session_id, timestamp LIMIT {ASK}",
            list.join(", ")
        );
        let (rows, cut) = whole(q.sql(project, &sql).await?, "session_id");
        let mut last = None;
        for r in &rows {
            let (session, t) = row(r);
            let list = out.entry(session.clone()).or_default();
            if list.len() < MAX_TRACKED {
                list.push(t);
            }
            last = Some(session);
        }
        // The rows are in the order of the ids: each read takes one session
        // at least off the list, so this ends.
        match last.filter(|_| cut) {
            Some(last) => ids.retain(|s| *s > last.as_str()),
            None => break,
        }
    }
    Ok(out)
}

/// The events that make moments.
const EVENTS: &str =
    "event IN ('$pageview', '$click', '$error', '$request_failed', '$scroll', '$search')";

/// The columns read of an event that makes moments, from `src` (a
/// [`crate::source`]); `help` as for [`tracked`].
fn columns(src: &str, help: &str) -> String {
    use crate::pages::{AUTHOR_LABEL, TAG, TEXT};
    let own = crate::own_feature(src);
    let interrupted = crate::errors::INTERRUPTED;
    let no_result = crate::searches::NO_RESULT;
    format!(
        "session_id, release, event, CAST(date_part('epoch', timestamp) * 1000 AS BIGINT) AS ms, \
         path, feature, \
         CASE WHEN event = '$click' THEN \
           CASE WHEN {own} IS NOT NULL THEN feature ELSE coalesce({AUTHOR_LABEL}, {TEXT}) END END AS label, \
         CASE WHEN event = '$click' THEN {TAG} END AS tag, \
         (event IN ('$click', '$search') AND {own} IS NULL AND feature IS NOT NULL) AS page_feature, \
         {no_result} AS no_result, {help} AS help, \
         properties LIKE '%\"$rage\":true%' AS rage, \
         TRY_CAST(regexp_match(properties, '\"\\$depth\":([0-9]+)')[1] AS BIGINT) AS depth, \
         TRY_CAST(regexp_match(properties, '\"\\$status\":([0-9]+)')[1] AS BIGINT) AS status, \
         regexp_match(properties, '\"\\$method\":\"([A-Za-z]{{1,10}})\"')[1] AS method, \
         regexp_match(properties, '\"\\$path\":\"([^\"]{{1,300}})\"')[1] AS target, \
         regexp_match(properties, '\"\\$message\":\"([^\"]{{0,{MESSAGE}}})')[1] AS message, \
         {interrupted} AS intr"
    )
}

/// One row of [`columns`]: its session id, and the event.
fn row(r: &Map<String, Value>) -> (String, Tracked) {
    let t = Tracked {
        event: opt_text(r, "event").unwrap_or_default(),
        ms: r.get("ms").and_then(Value::as_i64).unwrap_or(0),
        path: opt_text(r, "path"),
        feature: opt_text(r, "feature"),
        page_feature: r
            .get("page_feature")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        label: opt_text(r, "label"),
        tag: opt_text(r, "tag"),
        rage: r.get("rage").and_then(Value::as_bool).unwrap_or(false),
        depth: r.get("depth").and_then(Value::as_i64),
        status: r.get("status").and_then(Value::as_i64),
        method: opt_text(r, "method"),
        target: opt_text(r, "target"),
        message: opt_text(r, "message"),
        interrupted: r.get("intr").and_then(Value::as_bool).unwrap_or(false),
        release: opt_text(r, "release"),
        no_result: r.get("no_result").and_then(Value::as_bool).unwrap_or(false),
        help: r.get("help").and_then(Value::as_bool).unwrap_or(false),
    };
    (opt_text(r, "session_id").unwrap_or_default(), t)
}
