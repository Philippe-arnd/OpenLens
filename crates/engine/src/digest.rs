//! The weekly digest: this week against last week, in a few lines, for the
//! PM's inbox and for agents (`digest` MCP tool).

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use openlens_featuremap::{Feature, FeatureMap};
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::inforce::MapAt;

use crate::{ERROR_COUNT, Filters, NOT_SERVER, Result, USER, int, lit, source, text};

/// One number, this week and last week.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Delta {
    /// Last 7 days.
    pub now: i64,
    /// The 7 days before.
    pub before: i64,
}

impl Delta {
    /// Relative change, or `None` when last week was 0.
    pub fn change(&self) -> Option<f64> {
        (self.before > 0).then(|| (self.now - self.before) as f64 / self.before as f64)
    }
}

/// The digest of one project.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Digest {
    /// The decisions waiting for a person now (#1091; set by the host).
    /// None when there is none, or when they could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decisions: Option<crate::digest_week::DecisionsWeek>,
    /// Active users: the people identified, as on the board (#950,
    /// D-150), unless the project never identified anyone.
    pub users: Delta,
    /// Visitors: everyone who came, logged in or not (#950, D-150). Users
    /// are the identified ones among them; robots and the team are in
    /// neither.
    pub visitors: Delta,
    /// Sessions.
    pub sessions: Delta,
    /// Error events.
    pub errors: Delta,
    /// Failed requests in the last 7 days (#1010): not errors, but the
    /// digest names them so "0 errors" does not read as "all went well".
    pub failed_requests: i64,
    /// Completed tasks (success events of the feature map), per feature key.
    pub tasks: Vec<(String, Delta)>,
    /// The top insight cards of the board right now.
    pub insights: Vec<crate::Insight>,
    /// Goals, one line each with its status (#272; set by the server from
    /// the hourly goals pass).
    pub goals: Vec<(String, String)>,
    /// Objectives with a key result missed at its deadline (#272).
    pub objectives_missed: Vec<String>,
    /// The production releases first seen in the last 7 days, newest
    /// first: (release, the finding on it) (#522, D-067, D-210; set by
    /// the server from `releases.list`).
    pub releases: Vec<(String, String)>,
    /// The week's releases counted by finding, all of them (#1064; set by
    /// the server from `releases.list`): `releases` lists at most
    /// [`RELEASE_LINES`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_week: Option<crate::digest_week::ReleasesWeek>,
    /// The feature map was pushed inside the 14 days compared (#1001):
    /// from which version to which, and the latest push's date. Absent
    /// when no completed task's feature was added or changed by a push in
    /// the span.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_change: Option<MapChange>,
    /// Per completed task's feature key, how a map push inside the span
    /// touched it (#1001). Features the pushes left alone are not listed.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub map_status: BTreeMap<String, MapStatus>,
    /// Where people struggled this week (#1064): the top friction groups
    /// of the recorded sessions (`frictions.list`; set by the host).
    pub frictions: Vec<crate::digest_week::FrictionLine>,
    /// The features that missed one of their targets in the map this week
    /// (#1112, D-205; set by the host). Absent when none did, or when no
    /// feature has targets.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub below_target: Vec<crate::rules::features::BelowTarget>,
    /// The Web Vitals worse than the week before (#1064).
    pub vitals: Vec<crate::digest_week::VitalChange>,
    /// The accounts (#1064; set by the host). None when the app
    /// sends no account.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accounts: Option<crate::digest_week::AccountsWeek>,
    /// The week's feedback, in numbers (#1064; set by the host). None
    /// when there was none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback: Option<crate::digest_week::FeedbackWeek>,
    /// How people feel this week against the week before (#1118, D-178):
    /// the mood check's net score with its range, counts only. None when
    /// nobody was asked and nobody answered in the two weeks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mood: Option<crate::mood_score::MoodScore>,
    /// The shape of use (#1105, D-227): who came and who left, over the
    /// period that fits the app's rhythm (set by the host). None when
    /// nobody was active, or when it could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_shape: Option<crate::use_shape::Short>,
}

/// A feature map push inside the digest's 14 days (#1001).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MapChange {
    /// The version in force when the span began (`None`: there was no
    /// map yet).
    pub from: Option<i64>,
    /// The version the digest is counted with.
    pub to: i64,
    /// The latest push inside the span that added or changed a task's
    /// feature (`YYYY-MM-DD`, UTC).
    pub on: String,
}

/// How map pushes inside the digest's span touched one feature (#1001).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum MapStatus {
    /// Not in the map when the span began: its trend means nothing.
    Added {
        /// The push that added it (`YYYY-MM-DD`, UTC).
        on: String,
    },
    /// Its success event, entry (selectors, routes, calls) or steps
    /// changed: the two weeks are not counted the same way.
    Changed {
        /// The latest push that changed it (`YYYY-MM-DD`, UTC).
        on: String,
    },
}

/// The days the digest compares: this week and the one before.
const SPAN_DAYS: i64 = 14;

/// Versions `meta.feature_map_versions` keeps (the newest).
const KEPT_VERSIONS: usize = 50;

/// What decides which events a feature counts: a change to any of these
/// makes its two weeks not comparable (#1001).
fn same_counting(a: &Feature, b: &Feature) -> bool {
    a.success == b.success
        && a.entry.selectors == b.entry.selectors
        && a.entry.routes == b.entry.routes
        && a.entry.calls == b.entry.calls
        && a.steps == b.steps
}

/// Mark the completed tasks whose feature a map push inside the 14 days
/// before `now` added or changed (#1001), and the push itself, so a map
/// change is not read as a change in use. `map` is the version the digest
/// was counted with, `history` the stored versions with when each was
/// saved ([`crate::inforce::history`]). Pushes older than the span change
/// nothing: both weeks were counted the same way.
pub fn mark_map_changes(
    d: &mut Digest,
    map: Option<(&FeatureMap, i64)>,
    history: &[MapAt],
    now: DateTime<Utc>,
) {
    let Some((current, version)) = map else {
        return;
    };
    let start = now - chrono::Duration::days(SPAN_DAYS);
    let mut pushed: Vec<&MapAt> = history
        .iter()
        .filter(|v| v.saved > start && v.saved <= now && v.version <= version)
        .collect();
    pushed.sort_by_key(|v| v.version);
    let mut base = history
        .iter()
        .filter(|v| v.saved <= start)
        .max_by_key(|v| v.version);
    if base.is_none() && history.len() >= KEPT_VERSIONS && !pushed.is_empty() {
        // Older versions were dropped: the oldest kept one stands for the
        // map at the start, rather than calling every feature new.
        base = Some(pushed.remove(0));
    }
    if pushed.is_empty() {
        return;
    }
    let day = |v: &MapAt| v.saved.format("%Y-%m-%d").to_string();
    for (key, _) in &d.tasks {
        let def = current.features.iter().find(|f| &f.key == key);
        let mut prev = base.and_then(|b| crate::inforce::key_in(&b.map, key, def));
        let mut status: Option<MapStatus> = None;
        for &v in &pushed {
            let here = crate::inforce::key_in(&v.map, key, def);
            match (prev, here) {
                (None, Some(_)) if status.is_none() => {
                    status = Some(MapStatus::Added { on: day(v) });
                }
                (Some(a), Some(b))
                    if !same_counting(a, b) && !matches!(status, Some(MapStatus::Added { .. })) =>
                {
                    status = Some(MapStatus::Changed { on: day(v) });
                }
                _ => {}
            }
            prev = here;
        }
        if let Some(s) = status {
            d.map_status.insert(key.clone(), s);
        }
    }
    // The latest push that touched a task (`YYYY-MM-DD` sorts as dates).
    let on = d
        .map_status
        .values()
        .map(|s| match s {
            MapStatus::Added { on } | MapStatus::Changed { on } => on,
        })
        .max()
        .cloned();
    if let Some(on) = on {
        d.map_change = Some(MapChange {
            from: base.map(|b| b.version),
            to: version,
            on,
        });
    }
}

/// The production releases with traffic first seen in the 7 days before
/// `now`, newest first, all of them.
fn week_releases(
    r: &crate::releases::Releases,
    now: chrono::DateTime<chrono::Utc>,
) -> Vec<&crate::releases::Release> {
    let since = now - chrono::Duration::days(7);
    let mut rows: Vec<(chrono::DateTime<chrono::Utc>, &crate::releases::Release)> = r
        .releases
        .iter()
        .filter(|x| x.environment == crate::releases::PRODUCTION && x.events > 0)
        .filter_map(|x| {
            let at = crate::board_window::parse_local(&x.first_seen, &r.timezone)?;
            (at >= since).then_some((at, x))
        })
        .collect();
    rows.sort_by_key(|a| std::cmp::Reverse(a.0));
    rows.into_iter().map(|(_, x)| x).collect()
}

/// The release lines the digest lists.
pub const RELEASE_LINES: usize = 5;

/// The digest's release lines from `releases.list` (#522): the
/// production releases with traffic first seen in the 7 days before
/// `now`, newest first, at most [`RELEASE_LINES`], each with the finding on
/// it (#1144), or *Not analysed yet*.
#[must_use]
pub fn release_lines(
    r: &crate::releases::Releases,
    now: chrono::DateTime<chrono::Utc>,
) -> Vec<(String, String)> {
    week_releases(r, now)
        .into_iter()
        .take(RELEASE_LINES)
        .map(|x| {
            // The finding's conclusion, or that nobody analysed it.
            let line = x.finding.as_ref().map_or_else(
                || crate::verdict::NOT_ANALYSED.to_owned(),
                |f| {
                    let why = crate::digest_week::clean(&f.latest.said.reason);
                    format!("{}: {why} ({})", f.latest.said.conclusion, f.byline())
                },
            );
            (x.release.clone(), line)
        })
        .collect()
}

/// The week's releases counted by finding (#1064, #1145), all of them and not
/// only the listed ones: none when none shipped.
#[must_use]
pub fn release_week(
    r: &crate::releases::Releases,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<crate::digest_week::ReleasesWeek> {
    crate::digest_week::releases_week(
        week_releases(r, now)
            .into_iter()
            .map(|x| (x.release.as_str(), x.verdict.as_deref())),
    )
}

/// Compute the digest (production environment, all roles).
pub async fn digest(
    q: &QueryEngine,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
) -> Result<Digest> {
    let f = Filters::default();
    let q = &q.with_params(&f.params()?);
    let src = source(map.map(|(m, _)| m));
    let w = f.clause(14)?;
    let now = "timestamp >= now() - INTERVAL '7 days'";
    // Users are people (#950, D-150): the board's rule, in a query of
    // their own.
    let users_sql = format!(
        "SELECT count(DISTINCT CASE WHEN {now} THEN distinct_id END) AS u1, \
                count(DISTINCT CASE WHEN NOT ({now}) THEN distinct_id END) AS u0 \
         FROM {src} WHERE {w} AND {USER}"
    );
    let sql = format!(
        "SELECT count(DISTINCT CASE WHEN {now} AND {NOT_SERVER} THEN distinct_id END) AS v1, \
                count(DISTINCT CASE WHEN NOT ({now}) AND {NOT_SERVER} THEN distinct_id END) AS v0, \
                count(DISTINCT CASE WHEN {now} THEN session_id END) AS s1, \
                count(DISTINCT CASE WHEN NOT ({now}) THEN session_id END) AS s0, \
                sum(CASE WHEN {now} THEN {ERROR_COUNT} ELSE 0 END) AS e1, \
                sum(CASE WHEN NOT ({now}) THEN {ERROR_COUNT} ELSE 0 END) AS e0, \
                sum(CASE WHEN {now} AND event = '$request_failed' THEN 1 ELSE 0 END) AS f1 \
         FROM {src} WHERE {w}"
    );
    let successes: Vec<(String, String)> = map
        .map(|(m, _)| {
            m.features
                .iter()
                .filter_map(|x| Some((x.key.clone(), x.success.clone()?)))
                .collect()
        })
        .unwrap_or_default();
    let tasks_sql = if successes.is_empty() {
        None
    } else {
        let list = successes
            .iter()
            .map(|(_, e)| lit(e))
            .collect::<Result<Vec<_>>>()?
            .join(", ");
        Some(format!(
            "SELECT event, sum(CASE WHEN {now} THEN 1 ELSE 0 END) AS n1, \
                    sum(CASE WHEN NOT ({now}) THEN 1 ELSE 0 END) AS n0 \
             FROM {src} WHERE {w} AND event IN ({list}) GROUP BY event"
        ))
    };
    let p75s = |rows: &[serde_json::Map<String, serde_json::Value>]| -> Vec<crate::Vital> {
        rows.iter()
            .filter_map(|r| {
                let name = text(r, "name")?;
                let p75 = crate::float(r, "p75");
                Some(crate::Vital {
                    rating: crate::vitals::rating(&name, p75).into(),
                    name,
                    p75,
                    samples: int(r, "samples"),
                })
            })
            .collect()
    };
    // Web Vitals this week and the week before (#1064), apart from the
    // totals: when they cannot be read they are left out and the digest
    // still goes out.
    let vitals = async {
        let now_sql = crate::vitals::p75_sql(&src, &f.clause(7)?);
        let week_before = crate::Span {
            start: 14 * 86_400,
            end: 7 * 86_400,
        };
        let before_sql =
            crate::vitals::p75_sql(&src, &f.clause_span(week_before, chrono::Utc::now())?);
        let (v1, v0) = futures::try_join!(q.sql(project, &now_sql), q.sql(project, &before_sql))?;
        Ok::<_, crate::EngineError>(crate::digest_week::vital_changes(
            &p75s(&v1.rows[..]),
            &p75s(&v0.rows[..]),
        ))
    };
    let (core, vitals) = futures::join!(
        async { futures::try_join!(q.sql(project, &sql), q.sql(project, &users_sql)) },
        vitals
    );
    let (totals, users) = core?;
    let mut d = Digest {
        vitals: vitals.unwrap_or_default(),
        ..Digest::default()
    };
    if let Some(r) = users.rows.first() {
        d.users = Delta {
            now: int(r, "u1"),
            before: int(r, "u0"),
        };
    }
    if let Some(r) = totals.rows.first() {
        d.visitors = Delta {
            now: int(r, "v1"),
            before: int(r, "v0"),
        };
        d.sessions = Delta {
            now: int(r, "s1"),
            before: int(r, "s0"),
        };
        d.errors = Delta {
            now: int(r, "e1"),
            before: int(r, "e0"),
        };
        d.failed_requests = int(r, "f1");
    }
    if let Some(sql) = tasks_sql {
        let rows = q.sql(project, &sql).await?.rows;
        for (key, ev) in &successes {
            let r = rows
                .iter()
                .find(|r| text(r, "event").as_deref() == Some(ev.as_str()));
            d.tasks.push((
                key.clone(),
                Delta {
                    now: r.map_or(0, |r| int(r, "n1")),
                    before: r.map_or(0, |r| int(r, "n0")),
                },
            ));
        }
        d.tasks.sort_by_key(|t| std::cmp::Reverse(t.1.now));
    }
    let board = crate::board(q, project, &f, map).await?;
    // How people feel (#1118): the board's own read, over its last 7 days
    // and the 7 before, as every number of the digest.
    d.mood = board.mood;
    d.insights = board.insights.into_iter().take(3).collect();
    Ok(d)
}

fn trend(d: &Delta) -> String {
    match d.change() {
        Some(c) if c.abs() < 0.005 => "→ same as last week".into(),
        Some(c) => format!(
            "{} {:+.0}% vs last week ({})",
            if c > 0.0 { "↗" } else { "↘" },
            c * 100.0,
            d.before
        ),
        None if d.now > 0 => "new this week".into(),
        None => "—".into(),
    }
}

/// A completed task's trend, unless a map push inside the span makes it
/// meaningless (#1001): an added feature has no trend, a changed one keeps
/// it with the date of the change.
pub(crate) fn task_trend(d: &Digest, key: &str, t: &Delta) -> String {
    match d.map_status.get(key) {
        Some(MapStatus::Added { .. }) => "new in the map".into(),
        Some(MapStatus::Changed { on }) => format!("{}, map changed on {on}", trend(t)),
        None => trend(t),
    }
}

/// What follows the error count when requests failed (#1010): failed
/// requests are not errors, so a week with 0 errors still says them.
fn failed_requests(d: &Digest) -> String {
    let n = d.failed_requests;
    let what = if n == 1 {
        "1 request failed".to_owned()
    } else {
        format!("{n} requests failed")
    };
    if n <= 0 {
        String::new()
    } else if d.errors.now == 0 {
        format!(" (but {what})")
    } else {
        format!(" (and {what})")
    }
}

/// The digest as Markdown (email body, agents).
pub fn digest_markdown(project_name: &str, board_url: &str, d: &Digest) -> String {
    let mut s = format!("# {project_name}: your week\n\n");
    // What waits for the reader first (#1091), then the week as a short
    // story (#1064).
    if let Some(w) = &d.decisions {
        s.push_str(&format!(
            "**{}** {}. Decide: {board_url}/actions\n\n",
            w.headline(),
            w.titles.join("; ")
        ));
    }
    s.push_str(&crate::digest_week::story(d).join(" "));
    s.push_str("\n\n");
    if let Some(c) = &d.map_change {
        let from = c
            .from
            .map_or_else(|| "no map".to_owned(), |v| format!("v{v}"));
        s.push_str(&format!(
            "Feature map updated on {} ({from} → v{}): trends of the changed features are not comparable\n\n",
            c.on, c.to
        ));
    }
    s.push_str(&format!(
        "- **Active users:** {} {}\n",
        d.users.now,
        trend(&d.users)
    ));
    s.push_str(&format!(
        "- **All visitors:** {} {}\n",
        d.visitors.now,
        trend(&d.visitors)
    ));
    s.push_str(&format!(
        "- **Sessions:** {} {}\n",
        d.sessions.now,
        trend(&d.sessions)
    ));
    s.push_str(&format!(
        "- **Errors:** {} {}{}\n",
        d.errors.now,
        trend(&d.errors),
        failed_requests(d)
    ));
    if !d.tasks.is_empty() {
        s.push_str("\n## Completed tasks\n\n");
        for (k, t) in &d.tasks {
            s.push_str(&format!("- **{k}:** {} {}\n", t.now, task_trend(d, k, t)));
        }
    }
    if !d.insights.is_empty() {
        s.push_str("\n## What to focus on\n\n");
        for i in &d.insights {
            s.push_str(&format!(
                "- **{}** ({}). Next step: {}\n",
                i.title, i.evidence, i.next_step
            ));
        }
    }
    if !d.releases.is_empty() {
        s.push_str("\n## Releases\n\n");
        for (name, line) in &d.releases {
            s.push_str(&format!("- **{name}:** {line}\n"));
        }
        if let Some(more) = d
            .release_week
            .as_ref()
            .map(|w| w.shipped.saturating_sub(d.releases.len()))
            .filter(|n| *n > 0)
        {
            s.push_str(&format!("- and {more} more\n"));
        }
    }
    if !d.below_target.is_empty() {
        s.push_str("\n## Below target\n\n");
        for b in &d.below_target {
            s.push_str(&format!(
                "- **{}:** {}\n",
                crate::digest_week::clean(&b.name),
                b.words()
            ));
        }
    }
    if !d.frictions.is_empty() {
        s.push_str("\n## Where people struggled\n\n");
        for f in &d.frictions {
            let page = f
                .page
                .as_deref()
                .map_or_else(String::new, |p| format!(" on {p}"));
            let on = f
                .element
                .as_deref()
                .map_or_else(String::new, |e| format!(", on “{e}”"));
            s.push_str(&format!(
                "- **{}{page}**{on}: {} recorded sessions ({:.0}% of the page's), {} the week before\n",
                f.what,
                f.sessions,
                f.share * 100.0,
                f.before
            ));
        }
    }
    if !d.vitals.is_empty() {
        s.push_str("\n## Web Vitals that got worse\n\n");
        for v in &d.vitals {
            s.push_str(&format!(
                "- **{}:** {} → {} ({})\n",
                v.name,
                crate::vitals::show(&v.name, v.before),
                crate::vitals::show(&v.name, v.now),
                v.rating.replace('-', " ")
            ));
        }
    }
    if let Some(a) = d.accounts.as_ref() {
        s.push_str("\n## Accounts\n\n");
        s.push_str(&format!(
            "- **{} of {}** had an active user in the last 30 days\n",
            a.active, a.listed
        ));
        for (name, points) in &a.falls {
            s.push_str(&format!(
                "- {name}: {points} points of active users against the 30 days before\n"
            ));
        }
    }
    if let Some(f) = &d.feedback {
        s.push_str("\n## Feedback\n\n");
        let mean = f
            .mean
            .map_or_else(String::new, |m| format!(", {m:.1} of 5 on average"));
        s.push_str(&format!(
            "- **{} this week**{mean}, {} rated 1 or 2\n",
            f.total, f.low
        ));
        if let Some((k, n)) = &f.top {
            s.push_str(&format!("- Most about **{k}** ({n})\n"));
        }
    }
    if !d.goals.is_empty() {
        s.push_str("\n## Goals\n\n");
        for o in &d.objectives_missed {
            s.push_str(&format!("- **Objective missed:** {o}\n"));
        }
        for (line, st) in &d.goals {
            s.push_str(&format!("- {line} — **{st}**\n"));
        }
    }
    s.push_str(&format!("\nOpen the board: {board_url}\n"));
    s
}

/// One project's section of the digest across projects (#717): its name,
/// its board's address, and its digest or why it could not be computed.
pub struct DigestSection<'a> {
    /// Project name.
    pub name: &'a str,
    /// Its board.
    pub board_url: &'a str,
    /// Its digest, or what failed.
    pub digest: std::result::Result<&'a Digest, String>,
}

/// The digest across projects as Markdown (#717, D-118): one section per
/// project, in the order given (the portfolio's: what needs attention
/// first), each the project's own digest one heading level down.
pub fn digests_markdown(portfolio_url: &str, sections: &[DigestSection<'_>]) -> String {
    let mut s = format!("# Your week across {} projects\n", sections.len());
    for sec in sections {
        s.push('\n');
        match &sec.digest {
            Ok(d) => {
                for line in digest_markdown(sec.name, sec.board_url, d).lines() {
                    if line.starts_with('#') {
                        s.push('#');
                    }
                    s.push_str(line);
                    s.push('\n');
                }
            }
            Err(why) => s.push_str(&format!(
                "## {}: your week\n\nNot available now: {why}\n\nOpen the board: {}\n",
                sec.name, sec.board_url
            )),
        }
    }
    s.push_str(&format!("\nAll projects at once: {portfolio_url}\n"));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Errors line of the digest of `d`.
    fn errors_line(d: &Digest) -> String {
        digest_markdown("App", "https://x", d)
            .lines()
            .find(|l| l.starts_with("- **Errors:**"))
            .map(str::to_owned)
            .unwrap_or_default()
    }

    #[test]
    fn the_errors_line_names_failed_requests() {
        let mut d = Digest::default();
        assert!(!errors_line(&d).contains("failed"), "{}", errors_line(&d));
        d.failed_requests = 2;
        let none = errors_line(&d);
        assert!(none.contains("2 requests failed"), "{none}");
        d.failed_requests = 1;
        let one = errors_line(&d);
        assert!(one.contains("1 request failed"), "{one}");
        d.errors.now = 3;
        let both = errors_line(&d);
        assert!(both.contains("1 request failed") && both != one, "{both}");
    }
}
